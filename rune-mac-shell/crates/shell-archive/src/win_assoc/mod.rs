//! Per-User Windows archive file associations, capabilities, context menus, and rollback backup.

pub mod backup;
pub mod capabilities;
pub mod context_menu;
pub mod progid;

pub use backup::{
    AssocBackupSnapshot, apply_associations, default_backup_path, load_backup_snapshot,
    notify_shell_associations_changed, restore_all_associations, save_backup_snapshot,
};
#[cfg(windows)]
pub use backup::{apply_associations_under, restore_all_associations_under};
pub use capabilities::{
    APPLICATION_DESCRIPTION, CAPABILITIES_SUBKEY, DEFAULT_APPS_SETTINGS_URI, DEFAULT_SOFTWARE_BASE,
    REGISTERED_APP_NAME, capabilities_subkey_under, open_windows_default_apps_page,
    query_association_status, registered_apps_subkey_under,
};
#[cfg(windows)]
pub use capabilities::{
    query_association_status_under, register_capabilities_under, unregister_capabilities_under,
};
#[cfg(windows)]
pub use context_menu::{register_context_menus_under, unregister_context_menus_under};
pub use progid::{
    AssocExtInfo, PROGID_PREFIX, SUPPORTED_ASSOC_EXTENSIONS, all_progid_names, lookup_ext_info,
    normalize_extension, resolve_default_icon,
};
#[cfg(windows)]
pub use progid::{register_progids_under, unregister_progids_under};
