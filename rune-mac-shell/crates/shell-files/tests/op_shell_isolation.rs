//! Integration tests for Module 3 (`OP`): hardened STA worker, Windows Restart Manager,
//! taskbar progress, isolated shell extension host, UAC/ACL takeover guards, and custom commands.

use std::fs::{self, OpenOptions};
use std::io::{self, Cursor, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use shell_files::model::{ContextMenuPinConfig, CustomExternalCommand, ShellMenuItem, TerminalKind};
use shell_files::portable::{
    FILES_PORTABLE_HOST_FLAG, JobObjectGuard, dispatch_files_portable_host_cli,
};
use shell_files::win_shell::{
    CustomCommandsStore, ElevatedOpRequest, ElevatedOpResponse, FILES_ELEVATED_FLAG,
    FILES_SHELL_HOST_FLAG, IsolatedShellHostClient, ShellHostConfig, ShellHostRequest,
    ShellHostResponse, StaShellWorker, TaskbarProgressState, apply_shell_menu_pins_and_order,
    apply_taskbar_progress, decode_shell_host_request, decode_shell_host_response,
    dispatch_files_elevated_cli, dispatch_files_shell_host_cli, encode_shell_host_request,
    encode_shell_host_response, execute_custom_command, execute_elevated_op_request,
    expand_command_args, grant_current_user_dir_access, is_access_denied,
    is_sharing_or_lock_violation, matching_commands_for_entry, query_locking_processes,
    read_elevated_request_file, read_elevated_response_file, run_shell_host_loop,
    validate_acl_takeover_target, write_elevated_request_file, write_elevated_response_file,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-op-m3-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_menu_item(id: &str, label: &str, cmd_id: Option<u32>) -> ShellMenuItem {
    ShellMenuItem {
        id: id.to_owned(),
        label: label.to_owned(),
        command_id: cmd_id,
        is_separator: false,
        enabled: true,
        is_system_extension: true,
        submenu_path: Vec::new(),
        children: Vec::new(),
    }
}

fn make_separator(id: &str) -> ShellMenuItem {
    ShellMenuItem {
        id: id.to_owned(),
        label: String::new(),
        command_id: None,
        is_separator: true,
        enabled: false,
        is_system_extension: true,
        submenu_path: Vec::new(),
        children: Vec::new(),
    }
}

#[test]
fn sta_worker_spawn_health_check_respawn_and_taskbar_noop() {
    let worker = StaShellWorker::spawn().expect("spawn STA worker");
    assert_eq!(worker.stats().respawn_count, 0);
    assert_eq!(worker.stats().timeout_count, 0);

    worker.health_check().expect("initial health check");

    worker
        .set_taskbar_progress(0, TaskbarProgressState::None)
        .expect("headless taskbar clear");
    worker
        .set_taskbar_progress(
            0,
            TaskbarProgressState::Normal {
                completed: 40,
                total: 100,
            },
        )
        .expect("headless taskbar normal");

    worker.respawn().expect("explicit STA respawn");
    assert_eq!(worker.stats().respawn_count, 1);
    worker
        .health_check()
        .expect("health check after STA respawn");

    let temp = TempDirGuard::new("sta-open-with");
    let txt = temp.path().join("sample.txt");
    fs::write(&txt, b"hello").expect("write txt");
    let apps = worker
        .query_open_with_apps(txt)
        .expect("query open-with apps on STA");
    for app in &apps {
        assert!(!app.id.is_empty());
        assert!(!app.name.is_empty());
    }
}

#[test]
fn restart_manager_classifies_errors_and_queries_live_locked_file() {
    assert!(is_sharing_or_lock_violation(&io::Error::from_raw_os_error(
        32
    )));
    assert!(is_sharing_or_lock_violation(&io::Error::from_raw_os_error(
        33
    )));
    assert!(!is_sharing_or_lock_violation(&io::Error::from_raw_os_error(
        5
    )));
    assert!(!is_sharing_or_lock_violation(&io::Error::new(
        io::ErrorKind::NotFound,
        "missing"
    )));

    assert!(is_access_denied(&io::Error::from_raw_os_error(5)));
    assert!(is_access_denied(&io::Error::new(
        io::ErrorKind::PermissionDenied,
        "denied"
    )));
    assert!(!is_access_denied(&io::Error::from_raw_os_error(32)));

    let temp = TempDirGuard::new("rm-lock");
    let missing = temp.path().join("does-not-exist.bin");
    assert!(query_locking_processes(&missing).is_empty());

    let locked_path = temp.path().join("locked.dat");
    let mut locked_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&locked_path)
        .expect("open exclusively locked file");
    locked_file.write_all(b"lock-test").expect("write locked");
    locked_file.flush().expect("flush locked");

    // Verify sharing violation triggers when opening the exclusively locked file.
    let second_open = OpenOptions::new()
        .read(true)
        .open(&locked_path)
        .expect_err("exclusive handle blocks second open");
    assert!(is_sharing_or_lock_violation(&second_open));

    let procs = query_locking_processes(&locked_path);
    assert!(
        procs.iter().any(|p| p.pid == std::process::id()),
        "expected Restart Manager to report current test process (pid={}), got: {procs:?}",
        std::process::id()
    );
    for proc_info in &procs {
        assert!(!proc_info.name.is_empty());
        assert!(!proc_info.app_type.is_empty());
    }

    drop(locked_file);
    let after_close = query_locking_processes(&locked_path);
    assert!(
        !after_close.iter().any(|p| p.pid == std::process::id()),
        "expected lock to clear after handle drop: {after_close:?}"
    );
}

#[test]
fn taskbar_progress_headless_hwnd_zero_is_safe_noop() {
    let states = [
        TaskbarProgressState::None,
        TaskbarProgressState::Indeterminate,
        TaskbarProgressState::Normal {
            completed: 0,
            total: 0,
        },
        TaskbarProgressState::Normal {
            completed: 75,
            total: 100,
        },
        TaskbarProgressState::Normal {
            completed: 250,
            total: 100,
        },
        TaskbarProgressState::Paused {
            completed: 42,
            total: 100,
        },
        TaskbarProgressState::Error {
            completed: 12,
            total: 100,
        },
    ];
    for state in states {
        apply_taskbar_progress(0, state).expect("hwnd 0 must be no-op");
    }
}

#[test]
fn shell_host_codec_and_in_memory_stdio_loop_round_trip() {
    let requests = [
        ShellHostRequest::Ping,
        ShellHostRequest::QueryContextMenu {
            path: PathBuf::from(r"C:\Work\demo.txt"),
        },
        ShellHostRequest::InvokeContextMenu {
            path: PathBuf::from(r"C:\Work\demo.txt"),
            command_id: 42,
        },
        ShellHostRequest::Shutdown,
    ];
    for req in &requests {
        let encoded = encode_shell_host_request(req).expect("encode request");
        assert!(encoded.ends_with('\n'));
        let decoded = decode_shell_host_request(&encoded).expect("decode request");
        assert_eq!(&decoded, req);
    }

    let responses = [
        ShellHostResponse::Pong,
        ShellHostResponse::ContextMenu(vec![make_menu_item("sys-1", "Open with Code", Some(7))]),
        ShellHostResponse::Invoked,
        ShellHostResponse::Error("boom".to_owned()),
    ];
    for resp in &responses {
        let encoded = encode_shell_host_response(resp).expect("encode response");
        assert!(encoded.ends_with('\n'));
        let decoded = decode_shell_host_response(&encoded).expect("decode response");
        assert_eq!(&decoded, resp);
    }

    assert!(decode_shell_host_request("not-json").is_err());
    assert!(decode_shell_host_response("{invalid").is_err());
    assert!(dispatch_files_shell_host_cli(&["app.exe".to_owned()]).is_none());

    // Drive the stdio loop in-memory with Ping + bad frame + Shutdown.
    let mut input = String::new();
    input.push_str(&encode_shell_host_request(&ShellHostRequest::Ping).unwrap());
    input.push_str("corrupted-json\n");
    input.push_str(&encode_shell_host_request(&ShellHostRequest::Shutdown).unwrap());
    let mut output = Vec::new();
    run_shell_host_loop(Cursor::new(input.as_bytes()), &mut output).expect("run host loop");

    let text = String::from_utf8(output).expect("utf8 response lines");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(
        decode_shell_host_response(lines[0]).unwrap(),
        ShellHostResponse::Pong
    );
    assert!(matches!(
        decode_shell_host_response(lines[1]).unwrap(),
        ShellHostResponse::Error(_)
    ));
    assert_eq!(
        decode_shell_host_response(lines[2]).unwrap(),
        ShellHostResponse::Invoked
    );
}

#[test]
fn shell_host_timeout_job_object_kill_and_circuit_breaker_degradation() {
    // Verify in-process fallback handles Ping cleanly.
    let in_proc = IsolatedShellHostClient::default();
    in_proc.ping().expect("in-process shell host ping");
    assert!(!in_proc.circuit_state().is_open);

    // Verify JobObjectGuard binds and terminates a child process immediately.
    let job = JobObjectGuard::new_kill_on_close().expect("create job object");
    let mut child = Command::new("cmd.exe")
        .args(["/C", "ping -n 30 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sleeping child");
    job.assign_child(&child).expect("assign child to job");
    job.terminate();
    let status = child.wait().expect("wait terminated child");
    assert!(!status.success());

    // Verify IsolatedShellHostClient enforces timeout, kills wedged host, trips circuit breaker,
    // and degrades query_context_menu to Ok(Vec::new()).
    let temp = TempDirGuard::new("shell-host-hang");
    let hang_script = temp.path().join("hang_host.cmd");
    fs::write(&hang_script, "@echo off\r\nping -n 30 127.0.0.1 >nul\r\n")
        .expect("write hanging host script");

    let client = IsolatedShellHostClient::new(ShellHostConfig {
        host_exe: Some(hang_script),
        request_timeout: Duration::from_millis(220),
        max_consecutive_failures: 2,
        circuit_cooldown: Duration::from_secs(30),
    });

    let err = client.ping().expect_err("hanging child must time out");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);

    let state = client.circuit_state();
    assert!(state.is_open, "circuit should open after 2 consecutive timeouts");
    assert_eq!(state.timeout_count, 2);
    assert!(state.spawn_count >= 2);

    // While circuit is open, query_context_menu must degrade cleanly to empty vec immediately.
    let items = client
        .query_context_menu(temp.path())
        .expect("open circuit must degrade cleanly");
    assert!(items.is_empty());
    assert_eq!(
        client.circuit_state().spawn_count,
        state.spawn_count,
        "open circuit must not respawn child"
    );

    client.reset_circuit();
    let reset = client.circuit_state();
    assert!(!reset.is_open);
    assert_eq!(reset.consecutive_failures, 0);
    assert_eq!(FILES_SHELL_HOST_FLAG, "--files-shell-host");
}

#[test]
fn acl_takeover_rejects_system_critical_paths_and_grants_temp_dir_access() {
    let forbidden = [
        "",
        r"relative\folder",
        r"C:\",
        r"D:\",
        r"\\fileserver\share\dir",
        r"\\?\UNC\fileserver\share\dir",
        r"C:\Windows",
        r"C:\Windows\",
        r"c:/windows/System32",
        r"C:\Windows\System32\drivers",
        r"C:\Windows\SysWOW64",
        r"C:\Windows\WinSxS",
        r"C:\Program Files\WindowsApps",
        r"C:\Program Files\WindowsApps\Vendor.App",
        r"C:\Users\Alice\..\..\Windows\System32",
    ];
    for path_str in forbidden {
        assert!(
            validate_acl_takeover_target(Path::new(path_str)).is_err(),
            "expected validate_acl_takeover_target to reject '{path_str}'"
        );
    }

    let temp = TempDirGuard::new("acl-safe");
    validate_acl_takeover_target(temp.path()).expect("temp dir should pass validation");
    grant_current_user_dir_access(temp.path())
        .expect("granting current user access on user-owned temp dir must succeed");

    // Verify protected path is rejected before any Win32 security mutation.
    let blocked = grant_current_user_dir_access(Path::new(r"C:\Windows\System32"))
        .expect_err("system32 ACL takeover must be blocked");
    assert_eq!(blocked.kind(), io::ErrorKind::PermissionDenied);
}

#[test]
fn elevated_op_json_ipc_and_cli_dispatch_round_trip() {
    assert!(dispatch_files_elevated_cli(&["app.exe".to_owned()]).is_none());

    let temp = TempDirGuard::new("elevated-ipc");
    let src_dir = temp.path().join("src");
    let dst_dir = temp.path().join("dst");
    fs::create_dir_all(&src_dir).expect("create src");
    let file_a = src_dir.join("a.txt");
    fs::write(&file_a, b"alpha").expect("write a.txt");

    let req_path = temp.path().join("req.json");
    let resp_path = temp.path().join("resp.json");

    // 1. CopyItems round-trip through CLI dispatcher.
    let copy_req = ElevatedOpRequest::CopyItems {
        sources: vec![file_a.clone()],
        dest_dir: dst_dir.clone(),
        overwrite: true,
    };
    write_elevated_request_file(&req_path, &copy_req).expect("write copy req");
    assert_eq!(read_elevated_request_file(&req_path).unwrap(), copy_req);

    let args = vec![
        "nanodock.exe".to_owned(),
        FILES_ELEVATED_FLAG.to_owned(),
        req_path.to_string_lossy().into_owned(),
        resp_path.to_string_lossy().into_owned(),
    ];
    assert_eq!(dispatch_files_elevated_cli(&args), Some(0));
    let copy_resp = read_elevated_response_file(&resp_path).expect("read copy resp");
    assert!(copy_resp.succeeded);
    assert_eq!(copy_resp.completed_count, 1);
    assert_eq!(fs::read(dst_dir.join("a.txt")).unwrap(), b"alpha");

    // 2. PermanentDelete via CLI dispatcher.
    let del_req = ElevatedOpRequest::PermanentDelete {
        paths: vec![dst_dir.join("a.txt")],
    };
    write_elevated_request_file(&req_path, &del_req).expect("write delete req");
    assert_eq!(dispatch_files_elevated_cli(&args), Some(0));
    assert!(!dst_dir.join("a.txt").exists());

    // 3. MoveItems via CLI dispatcher.
    let move_req = ElevatedOpRequest::MoveItems {
        sources: vec![file_a.clone()],
        dest_dir: dst_dir.clone(),
        overwrite: true,
    };
    write_elevated_request_file(&req_path, &move_req).expect("write move req");
    assert_eq!(dispatch_files_elevated_cli(&args), Some(0));
    assert!(!file_a.exists());
    assert!(dst_dir.join("a.txt").exists());

    // 4. TakeOwnershipAndGrantAccess on forbidden system path returns exit code 1 + error JSON.
    let bad_acl_req = ElevatedOpRequest::TakeOwnershipAndGrantAccess {
        dir: PathBuf::from(r"C:\Windows\System32"),
    };
    write_elevated_request_file(&req_path, &bad_acl_req).expect("write bad acl req");
    assert_eq!(dispatch_files_elevated_cli(&args), Some(1));
    let bad_resp = read_elevated_response_file(&resp_path).expect("read bad acl resp");
    assert!(!bad_resp.succeeded);
    assert!(bad_resp.error.is_some());

    // Explicit response file codec round-trip.
    let sample_resp = ElevatedOpResponse {
        succeeded: true,
        completed_count: 3,
        failed: Vec::new(),
        error: None,
    };
    write_elevated_response_file(&resp_path, &sample_resp).expect("write sample resp");
    assert_eq!(
        read_elevated_response_file(&resp_path).unwrap(),
        sample_resp
    );
}

#[test]
fn custom_commands_store_expansion_matching_and_shell_menu_pins() {
    let temp = TempDirGuard::new("custom-cmds");
    let store_path = temp.path().join("custom_commands.json");

    let mut store = CustomCommandsStore::load(store_path.clone()).expect("load missing store");
    assert!(store.commands().is_empty());

    let cmd_rust_pinned = CustomExternalCommand {
        id: "open-rust".to_owned(),
        label: "Open Rust".to_owned(),
        executable: "code.exe".to_owned(),
        args_template: vec![
            "--goto".to_owned(),
            "{path}".to_owned(),
            "{dir}|{name}|{stem}|{ext}|{unknown}".to_owned(),
        ],
        extensions: vec!["rs".to_owned(), ".TOML".to_owned()],
        allow_dirs: false,
        pinned: true,
        sort_order: 20,
    };
    let cmd_all_unpinned = CustomExternalCommand {
        id: "inspect-any".to_owned(),
        label: "Alpha Tool".to_owned(),
        executable: "tool.exe".to_owned(),
        args_template: vec!["{path}".to_owned()],
        extensions: Vec::new(),
        allow_dirs: true,
        pinned: false,
        sort_order: 5,
    };
    let cmd_pinned_first = CustomExternalCommand {
        id: "rust-first".to_owned(),
        label: "Zebra First".to_owned(),
        executable: "analyzer.exe".to_owned(),
        args_template: vec!["{stem}".to_owned()],
        extensions: vec!["rs".to_owned()],
        allow_dirs: false,
        pinned: true,
        sort_order: 10,
    };

    store.upsert_command(cmd_rust_pinned.clone()).expect("upsert 1");
    store.upsert_command(cmd_all_unpinned.clone()).expect("upsert 2");
    store.upsert_command(cmd_pinned_first.clone()).expect("upsert 3");
    store
        .pin_shell_item("Open with Code".to_owned())
        .expect("pin item");
    store
        .set_pins(ContextMenuPinConfig {
            pinned_shell_items: vec!["Git Bash Here".to_owned(), "Open with Code".to_owned()],
            ordered_shell_items: vec!["WinRAR".to_owned(), "7-Zip".to_owned()],
        })
        .expect("set pins");

    // Reload from disk and verify persistence.
    let reloaded = CustomCommandsStore::load(store_path).expect("reload store");
    assert_eq!(reloaded.commands().len(), 3);
    assert_eq!(
        reloaded.pins().pinned_shell_items,
        vec!["Git Bash Here", "Open with Code"]
    );

    // Placeholder expansion (including resistance to recursive expansion).
    let sample_file = temp.path().join("{name}_demo.rs");
    fs::write(&sample_file, b"fn main() {}").expect("write sample rs");
    let args = expand_command_args(&cmd_rust_pinned, &sample_file);
    assert_eq!(args[0], "--goto");
    assert_eq!(args[1], sample_file.to_string_lossy());
    assert_eq!(
        args[2],
        format!(
            "{}|{{name}}_demo.rs|{{name}}_demo|rs|{{unknown}}",
            temp.path().display()
        )
    );

    // Matching & sorting: pinned desc -> sort_order asc -> label asc.
    let file_matches = matching_commands_for_entry(reloaded.commands(), &sample_file, false);
    let ids: Vec<&str> = file_matches.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec!["rust-first", "open-rust", "inspect-any"]);

    let dir_matches = matching_commands_for_entry(reloaded.commands(), temp.path(), true);
    assert_eq!(dir_matches.len(), 1);
    assert_eq!(dir_matches[0].id, "inspect-any");

    // Shell menu pin promotion and ordering.
    let menu = vec![
        make_separator("s0"),
        make_menu_item("sys-1", "7-Zip", Some(1)),
        make_menu_item("sys-2", "Open with Code", Some(2)),
        make_separator("s1"),
        make_menu_item("sys-3", "TortoiseSVN", Some(3)),
        make_menu_item("sys-4", "Git Bash Here", Some(4)),
        make_menu_item("sys-5", "WinRAR", Some(5)),
        make_separator("s2"),
    ];
    let (pinned, remaining) = apply_shell_menu_pins_and_order(&menu, reloaded.pins());
    let pinned_labels: Vec<&str> = pinned.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(pinned_labels, vec!["Git Bash Here", "Open with Code"]);

    let rem_labels: Vec<&str> = remaining
        .iter()
        .filter(|m| !m.is_separator)
        .map(|m| m.label.as_str())
        .collect();
    assert_eq!(rem_labels, vec!["WinRAR", "7-Zip", "TortoiseSVN"]);
    assert!(!remaining.first().is_some_and(|m| m.is_separator));
    assert!(!remaining.last().is_some_and(|m| m.is_separator));

    // Direct execution validation (rejects empty executable; launches direct argv safely).
    let empty_cmd = CustomExternalCommand {
        id: "empty".to_owned(),
        label: "Empty".to_owned(),
        executable: "   ".to_owned(),
        args_template: Vec::new(),
        extensions: Vec::new(),
        allow_dirs: true,
        pinned: false,
        sort_order: 0,
    };
    assert_eq!(
        execute_custom_command(&empty_cmd, temp.path())
            .expect_err("empty exe must fail")
            .kind(),
        io::ErrorKind::InvalidInput
    );

    let real_cmd = CustomExternalCommand {
        id: "where-test".to_owned(),
        label: "Where".to_owned(),
        executable: "where.exe".to_owned(),
        args_template: vec!["cmd.exe".to_owned()],
        extensions: Vec::new(),
        allow_dirs: true,
        pinned: false,
        sort_order: 0,
    };
    execute_custom_command(&real_cmd, temp.path()).expect("spawn direct executable");
}

#[test]
fn acl_and_elevated_ops_block_dot_segments_double_slashes_junctions_and_system_delete() {
    // 1. CurDir (`.`), double slashes, and protected system paths must be rejected.
    let bypass_attempts = [
        r"C:\.\Windows\System32",
        r"C:\\Windows\\System32",
        r"C:\Windows\.\SysWOW64",
        r"C:\Temp\.\sub",
        r"C:///Windows///WinSxS",
    ];
    for candidate in bypass_attempts {
        let err = validate_acl_takeover_target(Path::new(candidate))
            .expect_err(&format!("must reject bypass candidate '{candidate}'"));
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    // 2. Real NTFS directory junction targeting a protected-like or system directory must be blocked.
    let temp = TempDirGuard::new("acl-junction-guard");
    let target_dir = temp.path().join("Windows").join("System32");
    fs::create_dir_all(&target_dir).expect("create target dir");
    let junction_path = temp.path().join("junc-to-target");
    let status = Command::new("cmd.exe")
        .args([
            "/C",
            "mklink",
            "/J",
            &junction_path.to_string_lossy(),
            &target_dir.to_string_lossy(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("invoke mklink /J");
    assert!(status.success(), "mklink /J should succeed for standard users");

    let junc_err = validate_acl_takeover_target(&junction_path)
        .expect_err("junction itself must be rejected");
    assert_eq!(junc_err.kind(), io::ErrorKind::PermissionDenied);

    let child_under_junc = junction_path.join("nested_new_dir");
    let child_err = validate_acl_takeover_target(&child_under_junc)
        .expect_err("descendant beneath junction must be rejected");
    assert_eq!(child_err.kind(), io::ErrorKind::PermissionDenied);

    // Clean up junction cleanly before TempDirGuard drops.
    fs::remove_dir(&junction_path).expect("remove test junction");

    // 3. Elevated PermanentDelete, MoveItems, and CopyItems must enforce target validation.
    let del_sys = execute_elevated_op_request(&ElevatedOpRequest::PermanentDelete {
        paths: vec![PathBuf::from(r"C:\Windows\System32")],
    });
    assert!(!del_sys.succeeded);
    assert_eq!(del_sys.completed_count, 0);
    assert_eq!(del_sys.failed.len(), 1);
    assert!(del_sys.error.is_some());

    let safe_file = temp.path().join("safe.txt");
    fs::write(&safe_file, b"ok").expect("write safe file");
    let copy_sys = execute_elevated_op_request(&ElevatedOpRequest::CopyItems {
        sources: vec![safe_file.clone()],
        dest_dir: PathBuf::from(r"C:\Windows\System32"),
        overwrite: true,
    });
    assert!(!copy_sys.succeeded);
    assert_eq!(copy_sys.completed_count, 0);

    let move_sys = execute_elevated_op_request(&ElevatedOpRequest::MoveItems {
        sources: vec![PathBuf::from(r"C:\.\Windows\System32\cmd.exe")],
        dest_dir: temp.path().to_path_buf(),
        overwrite: true,
    });
    assert!(!move_sys.succeeded);
    assert_eq!(move_sys.completed_count, 0);
}

#[test]
fn sta_worker_blocks_virtual_remote_archive_portable_and_wsl_paths() {
    let worker = StaShellWorker::spawn().expect("spawn STA worker");
    let blocked_paths = [
        PathBuf::from("mtp://Phone/DCIM/IMG_0001.jpg"),
        PathBuf::from("sftp://nas.local:22/home/file.txt"),
        PathBuf::from("webdav://cloud.example:443/docs/a.pdf"),
        PathBuf::from(r"\\wsl.localhost\Ubuntu\home\user\file.txt"),
        PathBuf::from(r"C:\Temp\demo.zip\inner\secret.txt"),
        PathBuf::from("nanofiles:network"),
    ];

    for bad in &blocked_paths {
        assert_eq!(
            worker.delete_to_trash(vec![bad.clone()]).expect_err("delete_to_trash").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.open_file(bad.clone()).expect_err("open_file").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.open_with_dialog(bad.clone()).expect_err("open_with_dialog").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.query_open_with_apps(bad.clone()).expect_err("query_open_with_apps").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.open_with_app(bad.clone(), "notepad.exe".to_owned()).expect_err("open_with_app").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.show_properties(bad.clone()).expect_err("show_properties").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.open_in_terminal(bad.clone(), TerminalKind::PowerShell).expect_err("open_in_terminal").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.query_system_context_menu(bad.clone()).expect_err("query_system_context_menu").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.invoke_system_context_menu(bad.clone(), 1).expect_err("invoke_system_context_menu").kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            worker.show_native_context_menu(bad.clone(), 0, 0).expect_err("show_native_context_menu").kind(),
            io::ErrorKind::InvalidInput
        );
    }

    assert_eq!(FILES_PORTABLE_HOST_FLAG, "--files-portable-host");
    assert!(dispatch_files_portable_host_cli(&["nanodock.exe".to_owned()]).is_none());
}
