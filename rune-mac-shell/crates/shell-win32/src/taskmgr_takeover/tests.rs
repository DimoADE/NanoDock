use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG};

use super::ifeo::{IfeoAction, classify_debugger_value, decode_helper_exit, parse_ifeo_helper_request};
use super::wake::signal_named_event;
use super::*;

static GLOBAL_WAKE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn format_ifeo_debugger_value_quotes_path_with_open_monitor_flag() {
    let exe = Path::new(r"C:\Program Files\NanoDock\shell-app.exe");
    assert_eq!(
        format_ifeo_debugger_value(exe),
        r#""C:\Program Files\NanoDock\shell-app.exe" --open-monitor"#
    );
}

#[test]
fn is_debugger_pointing_to_exe_handles_case_quotes_and_flag_boundaries() {
    let exe = Path::new(r"C:\Program Files\NanoDock\shell-app.exe");
    let formatted = format_ifeo_debugger_value(exe);
    assert!(is_debugger_pointing_to_exe(&formatted, exe));
    assert!(is_debugger_pointing_to_exe(
        r#"  "c:\program files\nanodock\SHELL-APP.EXE" --OPEN-MONITOR  "#,
        exe
    ));
    assert!(is_debugger_pointing_to_exe(
        r#""\\?\C:\Program Files\NanoDock\shell-app.exe" --open-monitor --extra"#,
        exe
    ));
    assert!(is_debugger_pointing_to_exe(
        r"C:\NanoDock\shell-app.exe --open-monitor",
        Path::new(r"C:\NanoDock\shell-app.exe")
    ));

    // Missing flag, wrong flag prefix, wrong exe, or empty value must be rejected.
    assert!(!is_debugger_pointing_to_exe(
        r#""C:\Program Files\NanoDock\shell-app.exe""#,
        exe
    ));
    assert!(!is_debugger_pointing_to_exe(
        r#""C:\Program Files\NanoDock\shell-app.exe" --open-monitor-other"#,
        exe
    ));
    assert!(!is_debugger_pointing_to_exe(
        r#""C:\Tools\ProcessExplorer\procexp64.exe" --open-monitor"#,
        exe
    ));
    assert!(!is_debugger_pointing_to_exe("", exe));
}

#[test]
fn classify_debugger_value_and_live_query_return_expected_variants() {
    let exe = Path::new(r"C:\NanoDock\shell-app.exe");
    assert_eq!(classify_debugger_value(None, exe), TaskMgrTakeoverStatus::Inactive);
    assert_eq!(classify_debugger_value(Some("   "), exe), TaskMgrTakeoverStatus::Inactive);
    assert_eq!(
        classify_debugger_value(Some(&format_ifeo_debugger_value(exe)), exe),
        TaskMgrTakeoverStatus::ActiveOurs
    );
    assert_eq!(
        classify_debugger_value(Some(r#""C:\Tools\procexp64.exe""#), exe),
        TaskMgrTakeoverStatus::TakenByOther(r#""C:\Tools\procexp64.exe""#.into())
    );

    // Live read-only HKLM query never panics regardless of privilege level.
    let live = query_taskmgr_ifeo_status();
    match live {
        TaskMgrTakeoverStatus::Inactive
        | TaskMgrTakeoverStatus::ActiveOurs
        | TaskMgrTakeoverStatus::TakenByOther(_) => {}
    }
}

#[test]
fn ifeo_helper_argument_parsing_and_commit_magic_validation() {
    for (action, name) in [
        (IfeoAction::Install, "install"),
        (IfeoAction::Uninstall, "uninstall"),
        (IfeoAction::Bypass, "bypass"),
    ] {
        let args = [
            OsString::from("--nanodock-taskmgr-ifeo"),
            OsString::from(name),
            OsString::from("4242"),
        ];
        assert_eq!(
            parse_ifeo_helper_request(&args).unwrap().unwrap(),
            (action, 4242)
        );
        assert!(decode_helper_exit(0x4E4D_0000 + action as u32, action).is_ok());
    }
    assert!(parse_ifeo_helper_request(&[OsString::from("--open-monitor")]).is_none());
    for bad in [
        vec!["--nanodock-taskmgr-ifeo", "install"],
        vec!["--nanodock-taskmgr-ifeo", "install", "0"],
        vec!["--nanodock-taskmgr-ifeo", "drop-table", "123"],
        vec!["--nanodock-taskmgr-ifeo", "install", "123", "extra"],
    ] {
        let args: Vec<OsString> = bad.into_iter().map(OsString::from).collect();
        assert_eq!(
            parse_ifeo_helper_request(&args).unwrap().unwrap_err().code(),
            E_INVALIDARG
        );
    }
    assert!(decode_helper_exit(0, IfeoAction::Install).is_err());
    assert!(decode_helper_exit(0x4E4D_0001, IfeoAction::Install).is_err());
    assert_eq!(
        decode_helper_exit(E_ACCESSDENIED.0 as u32, IfeoAction::Install)
            .unwrap_err()
            .code(),
        E_ACCESSDENIED
    );
}

#[test]
fn monitor_wake_listener_receives_multiple_signals_and_cleans_up_on_drop() {
    let _guard = GLOBAL_WAKE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    // End-to-end test using the real production Named Event `Local\NanoDock_OpenMonitor_v1`.
    let (tx, rx) = mpsc::sync_channel::<usize>(8);
    let count = Arc::new(AtomicUsize::new(0));
    let count_cb = Arc::clone(&count);

    let listener = MonitorWakeListener::start(move || {
        let n = count_cb.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = tx.try_send(n);
    })
    .expect("start MonitorWakeListener");

    assert!(
        signal_open_monitor_in_running_instance(),
        "signaling running listener must return true"
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2))
            .expect("first wake callback"),
        1
    );

    assert!(
        signal_open_monitor_in_running_instance(),
        "second signal must also wake the running listener"
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2))
            .expect("second wake callback"),
        2
    );
    assert_eq!(count.load(Ordering::Acquire), 2);

    // Drop must signal stop event, join worker cleanly, and close kernel event handles.
    drop(listener);
    assert!(
        !signal_open_monitor_in_running_instance(),
        "named event handle must be closed after listener drop (zero leak)"
    );
}

#[test]
fn isolated_named_event_signal_returns_false_without_listener() {
    let unique = format!(
        r"Local\NanoDock_OpenMonitor_Test_{}_NoListener",
        std::process::id()
    );
    assert!(!signal_named_event(&unique));
}
