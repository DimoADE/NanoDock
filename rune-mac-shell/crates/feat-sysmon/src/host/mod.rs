//! Decoupled NanoMonitor window host, strongly-typed tiered on-demand telemetry/Governor
//! service, [`TelemetryBus`] publisher, pure view-model mappers, action dispatcher, live
//! takeover controller, elevated inspection helpers, and `--snap` scenes.

pub mod actions;
pub mod authorization;
pub mod bridge;
mod inspection;
mod inspection_elevation;
mod inspection_task;
pub mod mapper;
#[cfg(any(test, feature = "dev-tooling"))]
pub mod scenes;
pub mod service;
mod service_worker;
pub mod takeover;
pub mod telemetry;
pub mod window;

#[cfg(test)]
mod tests;

pub use actions::{
    resolve_affinity_mask, spawn_launch_native_taskmgr_bypass, spawn_restore_native_taskmgr,
    spawn_set_ifeo_takeover,
};
pub use bridge::{
    HeadlessSysmonBridge, MonitorWindows, SysmonHostBridge, SysmonPowerSample, extract_win32_hwnd,
    present_window_handle,
};
pub use inspection_elevation::{
    dispatch_inspection_helper, run_authorized_inspection_if_requested,
};
pub use mapper::{
    map_governor_view, map_inspector_data, map_ports, map_processes, map_startup_apps,
    map_system_metrics, map_system_services, monitor_priority_to_sysmon, parse_monitor_tab,
    rule_action_to_slug, slug_to_rule_action, tab_from_pref_index,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use scenes::{MONITOR_SCENES, MonitorScene, apply_initial_monitor_scene};
pub use service::{MonitorService, MonitorServiceController};
pub use takeover::{
    MonitorTakeoverController, compute_takeover_badge, query_live_takeover_state,
};
pub use telemetry::{TelemetryBus, TelemetrySubscriber, telemetry_snapshot_from_system};
pub use window::{SysmonHostHandle, SysmonWindowBuildOptions, build_monitor_window};
