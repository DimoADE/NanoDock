//! NanoMonitor v2 Liquid Glass UI — pure declarative Rune view (`#![forbid(unsafe_code)]`,
//! zero Win32 dependencies).

#[cfg(any(test, feature = "dev-tooling"))]
mod demo;
mod device_drawer;
mod format;
mod governor_view;
mod inspector;
mod model;
mod overlays;
mod overview_view;
mod ports_view;
mod process_table;
mod services_view;
mod sidebar;
mod startup_view;
mod state;
mod strings;
mod takeover_modal;
mod toolbar;
mod view;

#[cfg(test)]
mod tests;

/// Default standalone NanoMonitor window dimensions (`width`, `height`).
pub const SIZE: (f32, f32) = (1080.0, 700.0);

#[cfg(any(test, feature = "dev-tooling"))]
pub use demo::demo_state;
pub use format::{
    format_bytes, format_percent, format_rate_bps, format_sample_interval, format_uptime,
};
pub use model::{
    AdminAuthorization, AffinityPreset, InspectorAccess, InspectorRequest, MonitorAccessLevel,
    MonitorAction, MonitorConfirmDialog,
    MonitorContextMenuState, MonitorCoreLoad, MonitorDiskHealth, MonitorDiskItem,
    MonitorGovernorAuditItem, MonitorGovernorRule, MonitorGovernorViewData,
    MonitorInspectorState, MonitorInspectorTab, MonitorMemoryPressure, MonitorNicItem,
    MonitorPortItem, MonitorPriority, MonitorProcessItem, MonitorServiceItem, MonitorSortColumn,
    MonitorStartupItem, MonitorSystemMetrics, MonitorTab, ProcessFilterChip, ProcessViewMode,
    SortDir, TakeoverBadgeStatus,
};
pub use state::NanoMonitorState;
pub use strings::MonitorLabel;
pub use view::view;
