//! Pure declarative macOS Tahoe / Liquid Glass UI for NanoAppManager.

pub mod app_list;
pub mod detail_advanced;
pub mod detail_overview;
pub mod detail_storage;
pub mod i18n;
mod i18n_en;
mod i18n_zh;
pub mod model;
pub mod pages;
pub mod pages_recovery;
#[cfg(any(test, feature = "dev-tooling"))]
pub mod sample;
#[cfg(any(test, feature = "dev-tooling"))]
mod sample_catalog;
pub mod sheet_migrate;
pub mod sheets;
pub mod sidebar;
pub mod state;
pub mod view;
pub mod widgets;

#[cfg(test)]
mod tests;

pub use i18n::{AppMgrStrings, app_mgr_strings};
pub use model::{
    APPMGR_LIST_MAX_WIDTH_DIP, APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_WIDTH_DIP,
    APPMGR_SIDEBAR_WIDTH_DIP, APPMGR_TITLEBAR_HEIGHT_DIP, AppBrandTone, AppDataPath, AppDetailTab,
    AppEntry, AppFilter, AppMgrAction, AppMgrActionCallback, AppMgrNav, AppMgrPopupMenu,
    AppMgrPreferences, AppMgrSheet, AppMgrWindowControl, AppMgrWindowControlCallback,
    AppPermissionRecord, AppProcessEntry, AppSortMode, DataPathKind, LeftoverConfidence,
    LeftoverItem, MigrateSheetState, MigrationDriveOption, NANOAPPMGR_DEFAULT_SIZE,
    NANOAPPMGR_MIN_SIZE, PermissionKind, PrivacyPageFilter, QuarantineBatch, QuarantineItem,
    StartupEntry, StartupImpact, StartupSource, UninstallMode, UninstallStep, UninstallWizardState,
    format_mb,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use sample::{
    sample_filter_menu_open_state, sample_main_state, sample_migrate_state,
    sample_permissions_tab_state, sample_privacy_state, sample_quarantine_state,
    sample_startup_state, sample_uninstall_wizard_state,
};
pub use state::{NanoAppManagerState, handle_app_manager_key_shortcut};
pub use view::app_manager_view;
