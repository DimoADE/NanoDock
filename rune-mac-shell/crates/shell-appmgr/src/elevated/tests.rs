//! Unit tests for elevated UAC exchange protocol serialization, security validation,
//! and in-process elevated operation execution.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::elevated::{
    ELEVATED_CLI_FLAG, ElevatedExchangeFiles, execute_elevated_op, format_elevated_helper_args,
    is_process_elevated, read_request_file, read_result_file, run_elevated_helper_files,
    validate_elevated_request, validate_helper_exe_path, write_request_file, write_result_file,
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
