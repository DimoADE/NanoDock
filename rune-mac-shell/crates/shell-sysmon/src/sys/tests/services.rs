use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SERVICE_DOES_NOT_EXIST};
use windows::Win32::System::Services::{
    SERVICE_AUTO_START, SERVICE_BOOT_START, SERVICE_CONTINUE_PENDING, SERVICE_DEMAND_START,
    SERVICE_DISABLED, SERVICE_PAUSE_PENDING, SERVICE_PAUSED, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_SYSTEM_START,
};

use super::*;

#[test]
fn decode_service_status_maps_all_windows_states() {
    let cases = [
        (SERVICE_RUNNING.0, WindowsServiceStatus::Running),
        (SERVICE_STOPPED.0, WindowsServiceStatus::Stopped),
        (SERVICE_START_PENDING.0, WindowsServiceStatus::Starting),
        (SERVICE_STOP_PENDING.0, WindowsServiceStatus::Stopping),
        (SERVICE_PAUSED.0, WindowsServiceStatus::Paused),
        (SERVICE_PAUSE_PENDING.0, WindowsServiceStatus::Paused),
        (SERVICE_CONTINUE_PENDING.0, WindowsServiceStatus::Paused),
        (0, WindowsServiceStatus::Unknown),
        (999, WindowsServiceStatus::Unknown),
    ];
    for (raw, expected) in cases {
        assert_eq!(decode_service_status(raw), expected, "raw={raw}");
    }
}

#[test]
fn decode_start_type_maps_all_start_modes() {
    let cases = [
        (SERVICE_AUTO_START.0, "自动"),
        (SERVICE_DEMAND_START.0, "手动"),
        (SERVICE_DISABLED.0, "已禁用"),
        (SERVICE_BOOT_START.0, "引导"),
        (SERVICE_SYSTEM_START.0, "系统"),
        (999, "未知"),
    ];
    for (raw, expected) in cases {
        assert_eq!(decode_start_type(raw), expected, "raw={raw}");
    }
}

#[test]
fn format_scm_error_distinguishes_access_denied_and_other_errors() {
    let denied = windows::core::Error::from(ERROR_ACCESS_DENIED);
    let denied_msg = format_scm_error("启动服务", "Spooler", &denied);
    assert!(denied_msg.contains("权限不足"));
    assert!(denied_msg.contains("Spooler"));

    let missing = windows::core::Error::from(ERROR_SERVICE_DOES_NOT_EXIST);
    let missing_msg = format_scm_error("停止服务", "NoSuchSvc", &missing);
    assert!(missing_msg.contains("NoSuchSvc"));
    assert!(missing_msg.contains("失败"));
}

#[test]
fn blank_service_names_are_rejected_without_touching_scm() {
    assert!(start_windows_service("").is_err());
    assert!(start_windows_service("   \t").is_err());
    assert!(stop_windows_service("").is_err());
    assert!(stop_windows_service("   ").is_err());
}
