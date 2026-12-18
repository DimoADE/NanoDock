//! Argus-style system Task Manager IFEO takeover, elevated helper dispatch, native bypass launch,
//! and single-instance fast Named Event wake protocol for NanoMonitor.

mod ifeo;
#[cfg(test)]
mod tests;
mod wake;

pub use ifeo::{
    OPEN_MONITOR_FLAG, RESTORE_TASKMGR_FLAG, TASKMGR_IFEO_BACKUP_VALUE, TASKMGR_IFEO_KEY,
    TaskMgrTakeoverStatus, dispatch_taskmgr_ifeo_helper, format_ifeo_debugger_value,
    install_taskmgr_ifeo_elevated, install_taskmgr_ifeo_local, is_debugger_pointing_to_exe,
    launch_native_taskmgr_bypass, query_taskmgr_ifeo_status, uninstall_taskmgr_ifeo_elevated,
    uninstall_taskmgr_ifeo_local,
};
pub use wake::{
    MONITOR_WAKE_EVENT_NAME, MonitorWakeListener, signal_open_monitor_in_running_instance,
};
