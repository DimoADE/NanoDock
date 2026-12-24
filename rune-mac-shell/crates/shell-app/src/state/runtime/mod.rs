//! Core `ShellRuntime` definition, initialization, settings/motion hot-reload, foreground
//! tracking, own-HWND registry, and OS services / UWP catalog integration.

mod appmgr;
mod archive;
mod callbacks;
mod compartments;
mod foreground;
mod init;
mod island;
mod motion;
mod os_sync;
mod settings_commit;
mod types;
mod workers;

pub use callbacks::register_updater_hooks;
pub use compartments::{LegacyLateHooks, OsTelemetryStore, PersistenceStores, WindowRegistry};
#[cfg(test)]
pub(super) use init::quit_confirm_prompt_for_locale;
pub use init::{system_to_ui_locale, ui_to_system_locale};
pub use island::IslandRuntimeHooks;
pub use motion::{
    compute_window_animations_disabled, default_motion_config_path, load_or_init_motion_config_at,
    persist_motion_config_at,
};
pub(crate) use types::ClosedAppPreview;
pub(crate) use workers::{detected_low_cost_igpu, record_detected_low_cost_igpu};
#[allow(unused_imports)]
pub(super) use types::{
    AppsLauncherToggleFn, DockAttentionState, DockClickGuardState, DockDragRuntimeState,
    DockSurfaceMetricsState, HomeIndicatorRuntimeState, MonitorTrackingState, MotionRuntimeState,
    PendingDockUiItems, RuntimeCoreCallbacks, RuntimeCoreFlags, SecondaryMenuBarHandleEntry,
    WindowFanRuntimeState, WorkareaRuntimeState,
};
#[allow(unused_imports)]
pub use types::{
    AppMgrFocusTarget, DockAutoHideSyncFn, DockLayoutReconfigureFn, HomeIndicatorWakeRequest,
    RefreshTrackerFn, ShellRuntime, ShotTriggerAction, SurfaceWakeFn, WidgetRuntimeSummary,
};
