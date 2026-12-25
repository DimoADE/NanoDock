use shell_win32::ShellWin32Error;

use super::*;

#[test]
fn control_error_display_formats_every_variant() {
    assert_eq!(ControlError::InvalidPid.to_string(), "invalid PID");
    assert_eq!(
        ControlError::ProtectedProcess("csrss.exe".into()).to_string(),
        "protected process: csrss.exe"
    );
    assert_eq!(
        ControlError::PidReused.to_string(),
        "PID reused: creation time mismatch"
    );
    assert_eq!(
        ControlError::AccessDenied("denied".into()).to_string(),
        "access denied: denied"
    );
    assert_eq!(
        ControlError::Win32("boom".into()).to_string(),
        "win32 error: boom"
    );
}

#[test]
fn map_win32_error_classifies_reuse_protected_access_denied_and_generic() {
    let win32_err = |msg: &str| ShellWin32Error::Win32 {
        context: "test",
        message: msg.to_string(),
    };

    assert_eq!(
        map_win32_error(win32_err("PID reused during verification")),
        ControlError::PidReused
    );
    assert_eq!(
        map_win32_error(win32_err("Creation Time Mismatch")),
        ControlError::PidReused
    );
    assert!(matches!(
        map_win32_error(win32_err("cannot kill Protected process")),
        ControlError::ProtectedProcess(_)
    ));
    assert!(matches!(
        map_win32_error(win32_err("current shell forbidden")),
        ControlError::ProtectedProcess(_)
    ));
    assert!(matches!(
        map_win32_error(win32_err("Access is denied (0x80070005)")),
        ControlError::AccessDenied(_)
    ));
    assert!(matches!(
        map_win32_error(win32_err("unexpected os failure")),
        ControlError::Win32(_)
    ));
}

#[test]
fn safety_guards_block_system_pids_self_pid_zero_affinity_and_unknown_priority() {
    for sys_pid in [0u32, 1, 2, 3, 4] {
        assert!(matches!(
            ensure_controllable_pid(sys_pid),
            Err(ControlError::ProtectedProcess(_))
        ));
    }

    let self_pid = std::process::id();
    assert!(matches!(
        ensure_controllable_pid(self_pid),
        Err(ControlError::ProtectedProcess(_))
    ));
    assert!(matches!(
        close_process_windows(self_pid),
        Err(ControlError::ProtectedProcess(_))
    ));
    assert!(matches!(
        resume_process(self_pid),
        Err(ControlError::ProtectedProcess(_))
    ));
    assert!(matches!(
        empty_target_working_set(self_pid),
        Err(ControlError::ProtectedProcess(_))
    ));
    assert!(matches!(
        set_process_affinity(self_pid, 0),
        Err(ControlError::Win32(_))
    ));
    assert!(matches!(
        set_process_affinity(u32::MAX - 5, 0),
        Err(ControlError::Win32(_))
    ));
    assert!(matches!(
        set_process_priority(u32::MAX - 5, ProcessPriority::Unknown),
        Err(ControlError::Win32(_))
    ));
}
