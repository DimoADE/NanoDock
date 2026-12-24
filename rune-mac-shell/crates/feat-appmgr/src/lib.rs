#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical self-contained feature crate for NanoAppManager.
//!
//! Owns the pure declarative UI (`ui`), decoupled Win32/DirectComposition host controller
//! (`host`), Layer 2 microkernel integration (`feature`), and re-exports the lower-layer domain
//! engine (`shell_appmgr`).

pub mod feature;
pub mod host;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    APPMGR_FEATURE_ID, APPMGR_SETTINGS_PAGE_ID, APPMGR_VERB_REFRESH, APPMGR_VERB_UNINSTALL,
    AppMgrFeature, AppMgrHandledCommand,
};
pub use host::{
    AppMgrFocusRequest, AppMgrHostBridge, AppMgrLaunchConfig, AppMgrWindowController,
    build_app_and_controller, build_window_spec, extract_win32_hwnd, present_window_handle,
    strip_aumid_prefix, submit_mta,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use host::{APPMGR_SCENES, AppMgrSceneEntry, apply_initial_appmgr_scene};
pub use shell_appmgr;
pub use ui::{
    APPMGR_LIST_MAX_WIDTH_DIP, APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_WIDTH_DIP,
    APPMGR_SIDEBAR_WIDTH_DIP, APPMGR_TITLEBAR_HEIGHT_DIP, AppBrandTone, AppDataPath, AppDetailTab,
    AppEntry, AppFilter, AppMgrAction, AppMgrActionCallback, AppMgrNav, AppMgrPopupMenu,
    AppMgrPreferences, AppMgrSheet, AppMgrStrings, AppMgrWindowControl,
    AppMgrWindowControlCallback, AppPermissionRecord, AppProcessEntry, AppSortMode, DataPathKind,
    LeftoverConfidence, LeftoverItem, MigrateSheetState, MigrationDriveOption,
    NANOAPPMGR_DEFAULT_SIZE, NANOAPPMGR_MIN_SIZE, NanoAppManagerState, PermissionKind,
    PrivacyPageFilter, QuarantineBatch, QuarantineItem, StartupEntry, StartupImpact, StartupSource,
    UninstallMode, UninstallStep, UninstallWizardState, app_manager_view, app_mgr_strings,
    format_mb, handle_app_manager_key_shortcut,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use ui::{
    sample_filter_menu_open_state, sample_main_state, sample_migrate_state,
    sample_permissions_tab_state, sample_privacy_state, sample_quarantine_state,
    sample_startup_state, sample_uninstall_wizard_state,
};
