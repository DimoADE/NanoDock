//! Unit tests for elevated UAC exchange protocol serialization, security validation,
//! and in-process elevated operation execution.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::elevated::{
    ELEVATED_CLI_FLAG, ELEVATED_PIPE_FLAG, ELEVATED_WORKER_FLAG, ElevatedExchangeFiles,
    ElevatedWorkerPipeServer, MAX_WORKER_PIPE_MESSAGE_BYTES, WorkerPipeEnvelope, constant_time_eq,
    decode_pipe_frame, dispatch_elevated_worker_cli, elevated_pipe_name, encode_pipe_frame,
    execute_elevated_op, format_elevated_helper_args, format_elevated_worker_args,
    generate_worker_pipe_id, generate_worker_session_token, is_process_elevated,
    parse_elevated_worker_args, read_request_file, read_result_file, run_elevated_helper_files,
    run_elevated_worker_pipe_with_context, validate_elevated_request, validate_helper_exe_path,
    validate_pipe_id, validate_session_token, verify_parent_process, write_request_file,
    write_result_file,
};
use crate::model::{
    AppMgrError, ElevatedOpRequest, ElevatedOpResult, LeftoverConfidence, LeftoverItem,
    LeftoverKind,
};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "appmgr_elevated_ut_{}_{}_{label}",
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn protocol_json_roundtrip_all_request_variants_and_results() {
    let scratch = ScratchDir::new("roundtrip");
    let cases = [
        ElevatedOpRequest::ToggleMachineStartup {
            entry_id: "hklm_acme".into(),
            backing_location: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run\AcmeUpdater"
                .into(),
            enabled: false,
        },
        ElevatedOpRequest::SetFirewallBlock {
            rule_name: "NanoAppMgr Block Acme".into(),
            executable_path: PathBuf::from(r"C:\Program Files\Acme\acme.exe"),
            blocked: true,
        },
        ElevatedOpRequest::CleanLeftovers {
            app_id: "acme-studio".into(),
            app_name: "Acme Studio".into(),
            items: vec![LeftoverItem {
                id: "leftover_0".into(),
                kind: LeftoverKind::Directory,
                path: r"C:\Program Files\Acme Studio".into(),
                size_bytes: 1024,
                confidence: LeftoverConfidence::High,
                reason: "Install dir".into(),
                default_selected: true,
                auto_skipped: false,
            }],
            quarantine_dir: scratch.0.join("quarantine"),
        },
        ElevatedOpRequest::RestoreQuarantine {
            batch_dir: scratch.0.join("quarantine").join("1700000000_1_acme"),
        },
        ElevatedOpRequest::ForceRemoveRegistryEntry {
            registry_key_path: r"HKCU\Software\Acme Studio".into(),
        },
    ];

    for (idx, req) in cases.iter().enumerate() {
        let files = ElevatedExchangeFiles::allocate_in(&scratch.0).expect("allocate exchange");
        write_request_file(&files.request_path, req).expect("write request");
        let parsed = read_request_file(&files.request_path).expect("read request");
        assert_eq!(&parsed, req, "mismatch for request variant {idx}");

        let res = ElevatedOpResult {
            ok: true,
            message: format!("completed op {idx}"),
            details: vec!["detail-1".into()],
        };
        write_result_file(&files.result_path, &res).expect("write result");
        let parsed_res = read_result_file(&files.result_path).expect("read result");
        assert_eq!(parsed_res, res);

        let args = format_elevated_helper_args(&files.request_path, &files.result_path)
            .expect("format args");
        assert!(args.starts_with(ELEVATED_CLI_FLAG));
        files.cleanup();
        assert!(!files.request_path.exists());
        assert!(!files.result_path.exists());
    }
}

#[test]
fn protocol_security_validation_rejects_injection_and_protected_targets() {
    // Command injection in firewall rule name
    let bad_fw = ElevatedOpRequest::SetFirewallBlock {
        rule_name: "Rule & calc.exe".into(),
        executable_path: PathBuf::from(r"C:\Program Files\Acme\acme.exe"),
        blocked: true,
    };
    assert!(matches!(
        validate_elevated_request(&bad_fw),
        Err(AppMgrError::InvalidInput(_))
    ));

    // Non-exe firewall target
    let bad_fw_ext = ElevatedOpRequest::SetFirewallBlock {
        rule_name: "ValidRule".into(),
        executable_path: PathBuf::from(r"C:\Program Files\Acme\script.bat"),
        blocked: true,
    };
    assert!(matches!(
        validate_elevated_request(&bad_fw_ext),
        Err(AppMgrError::InvalidInput(_))
    ));

    // Command injection in machine startup backing location
    let bad_startup = ElevatedOpRequest::ToggleMachineStartup {
        entry_id: "task1".into(),
        backing_location: "task:Foo && shutdown /s".into(),
        enabled: false,
    };
    assert!(matches!(
        validate_elevated_request(&bad_startup),
        Err(AppMgrError::InvalidInput(_))
    ));

    // Protected system path in CleanLeftovers
    let bad_leftovers = ElevatedOpRequest::CleanLeftovers {
        app_id: "acme".into(),
        app_name: "Acme".into(),
        items: vec![LeftoverItem {
            id: "0".into(),
            kind: LeftoverKind::Directory,
            path: r"C:\Windows\System32".into(),
            size_bytes: 0,
            confidence: LeftoverConfidence::High,
            reason: "bad".into(),
            default_selected: true,
            auto_skipped: false,
        }],
        quarantine_dir: PathBuf::from(r"C:\Temp\Quarantine"),
    };
    assert!(matches!(
        validate_elevated_request(&bad_leftovers),
        Err(AppMgrError::ProtectedTarget(_))
    ));

    // Protected registry path in ForceRemoveRegistryEntry
    let bad_reg = ElevatedOpRequest::ForceRemoveRegistryEntry {
        registry_key_path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall".into(),
    };
    assert!(matches!(
        validate_elevated_request(&bad_reg),
        Err(AppMgrError::ProtectedTarget(_))
    ));

    // Relative / non-exe helper path rejected
    assert!(validate_helper_exe_path(Path::new("relative.exe")).is_err());
    assert!(validate_helper_exe_path(Path::new(r"C:\Windows\notepad.txt")).is_err());
}

#[test]
fn execute_elevated_clean_and_restore_roundtrip_via_helper_files() {
    let scratch = ScratchDir::new("exec_clean_restore");
    let quarantine_root = scratch.0.join("quarantine");
    let leftover_dir = scratch.0.join("DemoLeftover");
    std::fs::create_dir_all(&leftover_dir).expect("create leftover dir");
    std::fs::write(leftover_dir.join("data.txt"), b"hello-elevated").expect("write data");

    let clean_req = ElevatedOpRequest::CleanLeftovers {
        app_id: "demo-app".into(),
        app_name: "Demo App".into(),
        items: vec![LeftoverItem {
            id: "l0".into(),
            kind: LeftoverKind::Directory,
            path: leftover_dir.to_string_lossy().into_owned(),
            size_bytes: 14,
            confidence: LeftoverConfidence::High,
            reason: "Demo dir".into(),
            default_selected: true,
            auto_skipped: false,
        }],
        quarantine_dir: quarantine_root.clone(),
    };

    let files = ElevatedExchangeFiles::allocate_in(&scratch.0).expect("allocate exchange");
    write_request_file(&files.request_path, &clean_req).expect("write req");
    let exit_code = run_elevated_helper_files(&files.request_path, &files.result_path);
    assert_eq!(exit_code, 0);

    let clean_res = read_result_file(&files.result_path).expect("read res");
    assert!(clean_res.ok, "clean failed: {}", clean_res.message);
    assert!(!leftover_dir.exists());
    let batch_id = clean_res.details.first().expect("batch id in details");

    let restore_req = ElevatedOpRequest::RestoreQuarantine {
        batch_dir: quarantine_root.join(batch_id),
    };
    let restore_res = execute_elevated_op(&restore_req);
    assert!(restore_res.ok, "restore failed: {}", restore_res.message);
    assert_eq!(
        std::fs::read(leftover_dir.join("data.txt")).expect("read restored data"),
        b"hello-elevated"
    );

    // Ensure elevation probe is callable without panicking.
    let _ = is_process_elevated();
}

struct JunctionGuard(PathBuf);

impl Drop for JunctionGuard {
    fn drop(&mut self) {
        let _ = crate::data_mgr::remove_directory_junction(&self.0);
    }
}

#[test]
fn p0_clean_leftovers_rejects_traversal_short_names_reparse_points_and_sensitive_reg_keys() {
    use crate::data_mgr::create_directory_junction;
    use crate::system_tools::system32_dir;

    let scratch = ScratchDir::new("p0_clean_leftovers");
    let quarantine_dir = scratch.0.join("quarantine");

    let make_clean_req = |kind: LeftoverKind, path: String| ElevatedOpRequest::CleanLeftovers {
        app_id: "acme".into(),
        app_name: "Acme".into(),
        items: vec![LeftoverItem {
            id: "0".into(),
            kind,
            path,
            size_bytes: 0,
            confidence: LeftoverConfidence::High,
            reason: "test".into(),
            default_selected: true,
            auto_skipped: false,
        }],
        quarantine_dir: quarantine_dir.clone(),
    };

    // 1. Traversal, relative, device, and ADS paths -> InvalidInput
    for bad in [
        r"C:\Temp\..\Windows\System32",
        r"relative\leftover",
        r"\\.\C:\Windows\System32",
        r"C:\Temp\data.txt:ads",
    ] {
        let req = make_clean_req(LeftoverKind::Directory, bad.into());
        assert!(
            matches!(validate_elevated_request(&req), Err(AppMgrError::InvalidInput(_))),
            "expected InvalidInput for CleanLeftovers path '{bad}'"
        );
    }

    // 2. 8.3 short-name aliases targeting protected system roots -> ProtectedTarget
    for short_path in [r"C:\PROGRA~1", r"C:\PROGRA~2", r"C:\WINDOW~1\System32"] {
        let req = make_clean_req(LeftoverKind::Directory, short_path.into());
        assert!(
            matches!(
                validate_elevated_request(&req),
                Err(AppMgrError::ProtectedTarget(_))
            ),
            "expected ProtectedTarget for 8.3 short path '{short_path}'"
        );
    }

    // 3. NTFS Directory Junctions pointing to System32 or even benign targets -> ProtectedTarget
    let sys_link = scratch.0.join("link_to_sys32");
    create_directory_junction(&sys_link, system32_dir()).expect("create sys32 junction");
    let _sys_guard = JunctionGuard(sys_link.clone());

    let benign_dir = scratch.0.join("benign_dir");
    std::fs::create_dir_all(&benign_dir).expect("create benign dir");
    let benign_link = scratch.0.join("link_to_benign");
    create_directory_junction(&benign_link, &benign_dir).expect("create benign junction");
    let _benign_guard = JunctionGuard(benign_link.clone());

    for link_case in [
        sys_link.to_string_lossy().into_owned(),
        sys_link.join("notepad.exe").to_string_lossy().into_owned(),
        benign_link.to_string_lossy().into_owned(),
    ] {
        let req = make_clean_req(LeftoverKind::Directory, link_case.clone());
        assert!(
            matches!(
                validate_elevated_request(&req),
                Err(AppMgrError::ProtectedTarget(_))
            ),
            "expected ProtectedTarget for reparse-point target '{link_case}'"
        );
    }

    // 4. Sensitive registry keys in CleanLeftovers & ForceRemoveRegistryEntry -> ProtectedTarget
    for reg_key in [
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\sethc.exe",
        r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon",
        r"HKLM\SYSTEM\CurrentControlSet\Services\EvilSvc",
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run\Persist",
    ] {
        let clean_reg = make_clean_req(LeftoverKind::RegistryKey, reg_key.into());
        assert!(
            matches!(
                validate_elevated_request(&clean_reg),
                Err(AppMgrError::ProtectedTarget(_))
            ),
            "expected ProtectedTarget for CleanLeftovers registry key '{reg_key}'"
        );
        let force_reg = ElevatedOpRequest::ForceRemoveRegistryEntry {
            registry_key_path: reg_key.into(),
        };
        assert!(
            matches!(
                validate_elevated_request(&force_reg),
                Err(AppMgrError::ProtectedTarget(_))
            ),
            "expected ProtectedTarget for ForceRemoveRegistryEntry '{reg_key}'"
        );
    }
}

fn to_args(slice: &[&str]) -> Vec<String> {
    slice.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn worker_pipe_parse_args_accepts_valid_and_rejects_malformed() {
    assert_eq!(
        parse_elevated_worker_args(&to_args(&[ELEVATED_WORKER_FLAG, ELEVATED_PIPE_FLAG, "abc12345"])),
        Some("abc12345".into())
    );
    assert_eq!(
        parse_elevated_worker_args(&to_args(&[ELEVATED_WORKER_FLAG, "--pipe=abc12345"])),
        Some("abc12345".into())
    );
    assert_eq!(
        parse_elevated_worker_args(&to_args(&[ELEVATED_PIPE_FLAG, "worker_01", ELEVATED_WORKER_FLAG])),
        Some("worker_01".into())
    );
    assert_eq!(
        parse_elevated_worker_args(&to_args(&["--pipe=worker-02", ELEVATED_WORKER_FLAG])),
        Some("worker-02".into())
    );

    let invalid_cases: [&[&str]; 11] = [
        &[],
        &[ELEVATED_WORKER_FLAG],
        &[ELEVATED_PIPE_FLAG, "abc12345"],
        &["--pipe=abc12345"],
        &[ELEVATED_WORKER_FLAG, ELEVATED_PIPE_FLAG],
        &[ELEVATED_WORKER_FLAG, "--pipe="],
        &[ELEVATED_WORKER_FLAG, ELEVATED_PIPE_FLAG, ""],
        &[ELEVATED_WORKER_FLAG, ELEVATED_PIPE_FLAG, "--other"],
        &[ELEVATED_WORKER_FLAG, ELEVATED_PIPE_FLAG, "a1234567", ELEVATED_PIPE_FLAG, "b1234567"],
        &[ELEVATED_WORKER_FLAG, ELEVATED_WORKER_FLAG, "--pipe=abc12345"],
        &[ELEVATED_WORKER_FLAG, "--pipe=abc12345", "--unexpected"],
    ];
    for case in invalid_cases {
        assert_eq!(
            parse_elevated_worker_args(&to_args(case)),
            None,
            "expected None for malformed worker args: {case:?}"
        );
    }

    assert_eq!(
        format_elevated_worker_args("pipe_1234").expect("format worker args"),
        format!("{ELEVATED_WORKER_FLAG} {ELEVATED_PIPE_FLAG} pipe_1234")
    );
    assert!(format_elevated_worker_args(r"..\bad").is_err());
}

#[test]
fn worker_pipe_validate_id_and_name_reject_injection_and_traversal() {
    let generated = generate_worker_pipe_id();
    assert!(validate_pipe_id(&generated).is_ok());
    assert!(validate_pipe_id("abcd1234").is_ok());
    assert!(validate_pipe_id(&"a".repeat(64)).is_ok());
    assert!(validate_pipe_id("Worker_01-ABC").is_ok());

    assert_eq!(
        elevated_pipe_name("Worker_01-ABC").expect("pipe name"),
        r"\\.\pipe\NanoDockElevatedWorker_Worker_01-ABC"
    );

    let too_long = "x".repeat(65);
    let bad_ids = [
        "",
        "short77",
        too_long.as_str(),
        r"bad\pipe123",
        "bad/pipe123",
        "bad..pipe12",
        "bad pipe123",
        "C:badpipe12",
        "bad\0pipe12",
        "bad;pipe123",
        "管道名称12345678",
    ];
    for bad in bad_ids {
        assert!(
            matches!(validate_pipe_id(bad), Err(AppMgrError::InvalidInput(_))),
            "expected InvalidInput for pipe id '{bad}'"
        );
        assert!(elevated_pipe_name(bad).is_err());
    }
}

#[test]
fn worker_pipe_session_token_generation_and_constant_time_eq() {
    let tok1 = generate_worker_session_token();
    let tok2 = generate_worker_session_token();
    assert_eq!(tok1.len(), 64);
    assert_eq!(tok2.len(), 64);
    assert_ne!(tok1, tok2);
    assert!(validate_session_token(&tok1).is_ok());
    assert!(validate_session_token(&tok2).is_ok());

    assert!(validate_session_token("").is_err());
    assert!(validate_session_token(&tok1[..63]).is_err());
    assert!(validate_session_token(&format!("{tok1}0")).is_err());
    assert!(validate_session_token(&format!("{}z", &tok1[..63])).is_err());

    assert!(constant_time_eq(b"", b""));
    assert!(constant_time_eq(tok1.as_bytes(), tok1.as_bytes()));
    assert!(!constant_time_eq(tok1.as_bytes(), tok2.as_bytes()));
    assert!(!constant_time_eq(b"abcdef", b"abcde"));
    assert!(!constant_time_eq(b"abcdef", b"bbcdef"));
    assert!(!constant_time_eq(b"abcdef", b"abcdeg"));
}

#[test]
fn worker_pipe_verify_parent_process_accepts_self_and_rejects_mismatch() {
    let self_pid = std::process::id();
    let self_exe = std::env::current_exe().expect("current_exe");
    verify_parent_process(self_pid, &self_exe).expect("self PID + self exe must verify");

    let wrong_exe = crate::system_tools::system32_tool_path("cmd.exe");
    assert!(
        matches!(
            verify_parent_process(self_pid, &wrong_exe),
            Err(AppMgrError::ProtectedTarget(_))
        ),
        "mismatched parent executable must be rejected"
    );

    assert!(matches!(
        verify_parent_process(0, &self_exe),
        Err(AppMgrError::InvalidInput(_))
    ));
    assert!(matches!(
        verify_parent_process(4, &self_exe),
        Err(AppMgrError::InvalidInput(_))
    ));
    assert!(verify_parent_process(self_pid, Path::new(r"C:\NonExistent\ghost.exe")).is_err());
}

#[test]
fn worker_pipe_dispatch_cli_handles_unrelated_malformed_and_legacy_modes() {
    // Normal GUI / CLI flags are untouched.
    assert_eq!(dispatch_elevated_worker_cli(&[]), None);
    assert_eq!(dispatch_elevated_worker_cli(&to_args(&["--snap", "dark"])), None);

    // Malformed elevated invocations fail closed with exit code 1.
    assert_eq!(
        dispatch_elevated_worker_cli(&to_args(&[ELEVATED_WORKER_FLAG])),
        Some(1)
    );
    assert_eq!(
        dispatch_elevated_worker_cli(&to_args(&[ELEVATED_WORKER_FLAG, ELEVATED_PIPE_FLAG])),
        Some(1)
    );
    assert_eq!(
        dispatch_elevated_worker_cli(&to_args(&[ELEVATED_CLI_FLAG, "only_one.json"])),
        Some(1)
    );

    // Legacy `--appmgr-elevated <req> <res>` still executes end-to-end through the unified entrypoint.
    let scratch = ScratchDir::new("dispatch_legacy");
    let quarantine_root = scratch.0.join("quarantine");
    let target_file = scratch.0.join("legacy.tmp");
    std::fs::write(&target_file, b"legacy-data").expect("write legacy target");
    let req = ElevatedOpRequest::CleanLeftovers {
        app_id: "legacy-app".into(),
        app_name: "Legacy App".into(),
        items: vec![LeftoverItem {
            id: "l0".into(),
            kind: LeftoverKind::File,
            path: target_file.to_string_lossy().into_owned(),
            size_bytes: 11,
            confidence: LeftoverConfidence::High,
            reason: "legacy".into(),
            default_selected: true,
            auto_skipped: false,
        }],
        quarantine_dir: quarantine_root,
    };
    let files = ElevatedExchangeFiles::allocate_in(&scratch.0).expect("allocate exchange");
    write_request_file(&files.request_path, &req).expect("write req");
    let args = vec![
        ELEVATED_CLI_FLAG.to_owned(),
        files.request_path.to_string_lossy().into_owned(),
        files.result_path.to_string_lossy().into_owned(),
    ];
    assert_eq!(dispatch_elevated_worker_cli(&args), Some(0));
    let res = read_result_file(&files.result_path).expect("read legacy result");
    assert!(res.ok, "legacy result failed: {}", res.message);
    assert!(!target_file.exists());
}

#[test]
fn worker_pipe_loopback_end_to_end_auth_validation_and_oversize_rejection() {
    let self_pid = std::process::id();
    let self_exe = std::env::current_exe().expect("current_exe");

    // 1. Valid token + valid parent + valid CleanLeftovers request succeeds over real Named Pipe.
    {
        let scratch = ScratchDir::new("pipe_e2e_ok");
        let quarantine_root = scratch.0.join("qroot");
        let leftover_dir = scratch.0.join("TargetApp");
        std::fs::create_dir_all(&leftover_dir).expect("create target dir");
        std::fs::write(leftover_dir.join("cache.dat"), b"pipe-payload").expect("write target");

        let server = ElevatedWorkerPipeServer::create().expect("create pipe server");
        let pipe_id = server.pipe_id().to_owned();
        let token = server.token().to_owned();
        let envelope = WorkerPipeEnvelope {
            token: token.clone(),
            parent_pid: self_pid,
            request: ElevatedOpRequest::CleanLeftovers {
                app_id: "pipe-demo".into(),
                app_name: "Pipe Demo".into(),
                items: vec![LeftoverItem {
                    id: "p0".into(),
                    kind: LeftoverKind::Directory,
                    path: leftover_dir.to_string_lossy().into_owned(),
                    size_bytes: 12,
                    confidence: LeftoverConfidence::High,
                    reason: "loopback test".into(),
                    default_selected: true,
                    auto_skipped: false,
                }],
                quarantine_dir: quarantine_root,
            },
        };

        let srv_thread = std::thread::spawn(move || server.accept_and_exchange(&envelope));
        let exit_code = run_elevated_worker_pipe_with_context(&pipe_id, &token, self_pid, &self_exe);
        let res = srv_thread
            .join()
            .expect("server thread join")
            .expect("pipe exchange");

        assert_eq!(exit_code, 0);
        assert!(res.ok, "expected ok result, got: {}", res.message);
        assert!(!leftover_dir.exists(), "target dir should be quarantined");
    }

    // 2. Invalid session token in envelope is rejected and target remains untouched.
    {
        let scratch = ScratchDir::new("pipe_e2e_bad_token");
        let keep_file = scratch.0.join("untouched.txt");
        std::fs::write(&keep_file, b"keep-me").expect("write keep_file");

        let server = ElevatedWorkerPipeServer::create().expect("create pipe server");
        let pipe_id = server.pipe_id().to_owned();
        let expected_token = server.token().to_owned();
        let wrong_token = generate_worker_session_token();
        let envelope = WorkerPipeEnvelope {
            token: wrong_token,
            parent_pid: self_pid,
            request: ElevatedOpRequest::CleanLeftovers {
                app_id: "bad-tok".into(),
                app_name: "Bad Tok".into(),
                items: vec![LeftoverItem {
                    id: "p1".into(),
                    kind: LeftoverKind::File,
                    path: keep_file.to_string_lossy().into_owned(),
                    size_bytes: 7,
                    confidence: LeftoverConfidence::High,
                    reason: "should not run".into(),
                    default_selected: true,
                    auto_skipped: false,
                }],
                quarantine_dir: scratch.0.join("qroot"),
            },
        };

        let srv_thread = std::thread::spawn(move || server.accept_and_exchange(&envelope));
        let exit_code =
            run_elevated_worker_pipe_with_context(&pipe_id, &expected_token, self_pid, &self_exe);
        let res = srv_thread
            .join()
            .expect("server thread join")
            .expect("pipe exchange");

        assert_eq!(exit_code, 1);
        assert!(!res.ok);
        assert!(res.message.contains("token"), "unexpected message: {}", res.message);
        assert_eq!(std::fs::read(&keep_file).expect("file untouched"), b"keep-me");
    }

    // 3. Valid token + protected / invalid request is rejected before execution.
    {
        let server = ElevatedWorkerPipeServer::create().expect("create pipe server");
        let pipe_id = server.pipe_id().to_owned();
        let token = server.token().to_owned();
        let envelope = WorkerPipeEnvelope {
            token: token.clone(),
            parent_pid: self_pid,
            request: ElevatedOpRequest::ForceRemoveRegistryEntry {
                registry_key_path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"
                    .into(),
            },
        };

        let srv_thread = std::thread::spawn(move || server.accept_and_exchange(&envelope));
        let exit_code = run_elevated_worker_pipe_with_context(&pipe_id, &token, self_pid, &self_exe);
        let res = srv_thread
            .join()
            .expect("server thread join")
            .expect("pipe exchange");

        assert_eq!(exit_code, 1);
        assert!(!res.ok);
        assert!(
            res.message.contains("protected") || res.message.contains("invalid"),
            "unexpected rejection message: {}",
            res.message
        );
    }

    // 4. Oversize wire header (> MAX_WORKER_PIPE_MESSAGE_BYTES) is rejected without allocating.
    {
        let server = ElevatedWorkerPipeServer::create().expect("create pipe server");
        let pipe_id = server.pipe_id().to_owned();
        let token = server.token().to_owned();
        let oversize_len = (MAX_WORKER_PIPE_MESSAGE_BYTES as u32) + 1;
        let raw_oversize_header = oversize_len.to_le_bytes().to_vec();

        let srv_thread =
            std::thread::spawn(move || server.accept_send_raw_and_read_result(&raw_oversize_header));
        let exit_code = run_elevated_worker_pipe_with_context(&pipe_id, &token, self_pid, &self_exe);
        let res = srv_thread
            .join()
            .expect("server thread join")
            .expect("pipe rejection result");

        assert_eq!(exit_code, 1);
        assert!(!res.ok);
        assert!(
            res.message.contains("exceeds limit"),
            "expected oversize limit error, got: {}",
            res.message
        );
    }

    // 5. Frame encoder/decoder rejects oversize payloads and zero-length headers.
    let huge_payload = "x".repeat(MAX_WORKER_PIPE_MESSAGE_BYTES + 16);
    assert!(matches!(
        encode_pipe_frame(&huge_payload),
        Err(AppMgrError::InvalidInput(_))
    ));
    assert!(matches!(
        decode_pipe_frame::<ElevatedOpResult>(&0u32.to_le_bytes()),
        Err(AppMgrError::InvalidInput(_))
    ));
    let sample_res = ElevatedOpResult {
        ok: true,
        message: "ok".into(),
        details: vec!["d".into()],
    };
    let encoded = encode_pipe_frame(&sample_res).expect("encode small frame");
    let decoded: ElevatedOpResult = decode_pipe_frame(&encoded).expect("decode small frame");
    assert_eq!(decoded, sample_res);
}
