//! Persistent preferences for the built-in NanoAppManager application lifecycle suite.

use serde::{Deserialize, Serialize};

/// Default migration target root directory on secondary volumes.
pub const DEFAULT_APPMGR_MIGRATION_ROOT: &str = r"D:\NanoAppData";

/// Minimum quarantine retention window in days.
pub const MIN_APPMGR_QUARANTINE_DAYS: u32 = 7;

/// Maximum quarantine retention window in days.
pub const MAX_APPMGR_QUARANTINE_DAYS: u32 = 90;

/// Persistent NanoAppManager preferences stored under `Preferences::app_manager`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoAppManagerPreferences {
    /// Master switch enabling the built-in NanoAppManager window & shortcuts (`true`).
    pub enabled: bool,
    /// Default list sort field: `0`=Size, `1`=Cache, `2`=Name, `3`=InstallDate (`0..=3`, default `0`).
    pub default_sort: u32,
    /// Automatically scan residual files & registry keys after standard uninstall (`true`).
    pub scan_leftovers_after_uninstall: bool,
    /// Move cleaned leftovers into reversible quarantine instead of permanent deletion (`true`).
    pub auto_quarantine_before_delete: bool,
    /// Number of days to retain quarantined batches before automatic pruning (`7..=90`, default `30`).
    pub quarantine_retention_days: u32,
    /// Always guard critical Windows system paths & processes from accidental removal (`true`).
    pub protect_system_paths: bool,
    /// Default target directory when migrating large app data folders off drive `C:`.
    pub default_migration_root: String,
    /// Show hidden Windows system components in the application list (`false`).
    pub show_system_components: bool,
    /// Route Launchpad / Dock uninstall actions to NanoAppManager (`true`).
    pub intercept_launchpad_uninstall: bool,
    /// Expose installed applications & actions to Spotlight search (`true`).
    pub index_for_spotlight: bool,
    /// Require explicit confirmation before launching force-uninstall cleanup (`true`).
    pub confirm_before_force_uninstall: bool,
}

/// Semantic short alias for [`NanoAppManagerPreferences`].
pub type NanoAppMgrPreferences = NanoAppManagerPreferences;

impl Default for NanoAppManagerPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            default_sort: 0,
            scan_leftovers_after_uninstall: true,
            auto_quarantine_before_delete: true,
            quarantine_retention_days: 30,
            protect_system_paths: true,
            default_migration_root: DEFAULT_APPMGR_MIGRATION_ROOT.to_owned(),
            show_system_components: false,
            intercept_launchpad_uninstall: true,
            index_for_spotlight: true,
            confirm_before_force_uninstall: true,
        }
    }
}

impl NanoAppManagerPreferences {
    /// Clamps numeric/enum preferences into valid bounds and enforces safety invariants.
    pub fn normalize(&mut self) {
        self.default_sort = self.default_sort.min(3);
        self.quarantine_retention_days = self
            .quarantine_retention_days
            .clamp(MIN_APPMGR_QUARANTINE_DAYS, MAX_APPMGR_QUARANTINE_DAYS);
        // Critical Windows path protection is non-negotiable.
        self.protect_system_paths = true;
        self.default_migration_root = self.default_migration_root.trim().to_owned();
        if self.default_migration_root.is_empty() {
            self.default_migration_root = DEFAULT_APPMGR_MIGRATION_ROOT.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_legacy_empty_json_match_spec() {
        let def = NanoAppManagerPreferences::default();
        assert!(def.enabled);
        assert_eq!(def.default_sort, 0);
        assert!(def.scan_leftovers_after_uninstall);
        assert!(def.auto_quarantine_before_delete);
        assert_eq!(def.quarantine_retention_days, 30);
        assert!(def.protect_system_paths);
        assert_eq!(def.default_migration_root, DEFAULT_APPMGR_MIGRATION_ROOT);
        assert!(!def.show_system_components);
        assert!(def.intercept_launchpad_uninstall);
        assert!(def.index_for_spotlight);
        assert!(def.confirm_before_force_uninstall);

        let legacy: NanoAppManagerPreferences =
            serde_json::from_str("{}").expect("empty legacy json must deserialize");
        assert_eq!(legacy, def);
    }

    #[test]
    fn normalize_clamps_bounds_and_enforces_system_protection() {
        let mut prefs = NanoAppManagerPreferences {
            default_sort: 99,
            quarantine_retention_days: 1,
            protect_system_paths: false,
            default_migration_root: "   ".into(),
            ..NanoAppManagerPreferences::default()
        };
        prefs.normalize();
        assert_eq!(prefs.default_sort, 3);
        assert_eq!(prefs.quarantine_retention_days, MIN_APPMGR_QUARANTINE_DAYS);
        assert!(prefs.protect_system_paths);
        assert_eq!(prefs.default_migration_root, DEFAULT_APPMGR_MIGRATION_ROOT);

        prefs.quarantine_retention_days = 365;
        prefs.default_migration_root = r"  E:\AppsData  ".into();
        prefs.normalize();
        assert_eq!(prefs.quarantine_retention_days, MAX_APPMGR_QUARANTINE_DAYS);
        assert_eq!(prefs.default_migration_root, r"E:\AppsData");
    }
}
