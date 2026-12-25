#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical self-contained feature crate for NanoMonitor.
//!
//! Owns the pure declarative Liquid Glass UI (`ui`), decoupled Win32/DirectComposition host
//! controller & strongly-typed tiered telemetry/Governor service (`host`), Layer 2 microkernel
//! integration (`feature`: [`ShellFeature`], [`SettingsContributor`], [`MenuBarClusterProvider`],
//! and [`TelemetrySnapshot`] pub/sub), and re-exports the lower-layer `shell_sysmon` engine.

pub mod feature;
pub mod host;
mod menubar_pill;
mod settings_view;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    SYSMON_FEATURE_ID, SYSMON_MENUBAR_SLOT_ID, SYSMON_SETTINGS_PAGE_GENERAL,
    SYSMON_SETTINGS_PAGE_GOVERNOR, SYSMON_VERB_EXPORT_AUDIT, SYSMON_VERB_LAUNCH_NATIVE_TASKMGR,
    SYSMON_VERB_OPEN_NEW, SYSMON_VERB_REFRESH, SYSMON_VERB_RESTORE_TASKMGR,
    SYSMON_VERB_SET_ADMIN_AUTH, SYSMON_VERB_SET_IFEO, SYSMON_VERB_SET_MENUBAR_TELEMETRY,
    SYSMON_VERB_TOGGLE_MENUBAR_TELEMETRY, SysmonFeature, SysmonHandledCommand,
};
pub use host::{
    HeadlessSysmonBridge, MonitorService, MonitorServiceController, MonitorWindows,
    SysmonHostBridge, SysmonHostHandle, SysmonPowerSample, SysmonWindowBuildOptions, TelemetryBus,
    TelemetrySubscriber, build_monitor_window, compute_takeover_badge, dispatch_inspection_helper,
    extract_win32_hwnd, map_governor_view, map_inspector_data, map_ports, map_processes,
    map_startup_apps, map_system_metrics, map_system_services, monitor_priority_to_sysmon,
    parse_monitor_tab, present_window_handle, query_live_takeover_state, resolve_affinity_mask,
    rule_action_to_slug, run_authorized_inspection_if_requested, slug_to_rule_action,
    spawn_launch_native_taskmgr_bypass, spawn_restore_native_taskmgr, spawn_set_ifeo_takeover,
    tab_from_pref_index, telemetry_snapshot_from_system,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use host::{MONITOR_SCENES, MonitorScene, apply_initial_monitor_scene};
pub use menubar_pill::SYSMON_MENUBAR_PILL_KEY;
pub use shell_sysmon;
pub use ui::{
    AdminAuthorization, AffinityPreset, InspectorAccess, InspectorRequest, MonitorAccessLevel,
    MonitorAction, MonitorConfirmDialog, MonitorContextMenuState, MonitorCoreLoad,
    MonitorDiskHealth, MonitorDiskItem, MonitorGovernorAuditItem, MonitorGovernorRule,
    MonitorGovernorViewData, MonitorInspectorState, MonitorInspectorTab, MonitorLabel,
    MonitorMemoryPressure, MonitorNicItem, MonitorPortItem, MonitorPriority, MonitorProcessItem,
    MonitorServiceItem, MonitorSortColumn, MonitorStartupItem, MonitorSystemMetrics, MonitorTab,
    NanoMonitorState, ProcessFilterChip, ProcessViewMode, SIZE, SortDir, TakeoverBadgeStatus,
    format_bytes, format_percent, format_rate_bps, format_sample_interval, format_uptime, view,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use ui::demo_state;
