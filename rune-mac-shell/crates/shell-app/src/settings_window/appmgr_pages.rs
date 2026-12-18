//! NanoAppManager settings page (`PAGE_APPMGR_GENERAL = 29`).

use shell_ui::settings_window::{
    Control::{Command, ConfirmAction, Detail, LockedSwitch, Section, Step, Switch},
    Label::{self, *},
    PAGE_APPMGR_GENERAL,
};
use shell_win32::{
    MAX_APPMGR_QUARANTINE_DAYS, MIN_APPMGR_QUARANTINE_DAYS, NanoAppManagerPreferences,
    ShellSettings,
};

use super::{Pages, choices};
use crate::state::ShellRuntime;

impl ShellRuntime {
    pub(super) fn appmgr_settings(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let locale = self.locale();
        let choice = choices(locale);
        let appmgr = &cfg.preferences.app_manager;

        pages[PAGE_APPMGR_GENERAL] = vec![
            (Common, Section),
            (AppMgrEnabled, Switch(appmgr.enabled)),
            (
                AppMgrDefaultSort,
                choice(
                    (appmgr.default_sort as usize).min(3),
                    &[AppMgrSortSize, AppMgrSortCache, AppMgrSortName, AppMgrSortDate],
                ),
            ),
            (AppMgrShowSystemComponents, Switch(appmgr.show_system_components)),
            (AppMgrOpenWindow, Command),
            (Data, Section),
            (AppMgrScanLeftovers, Switch(appmgr.scan_leftovers_after_uninstall)),
            (AppMgrAutoQuarantine, Switch(appmgr.auto_quarantine_before_delete)),
            (
                AppMgrRetentionDays,
                Step(
                    appmgr
                        .quarantine_retention_days
                        .clamp(MIN_APPMGR_QUARANTINE_DAYS, MAX_APPMGR_QUARANTINE_DAYS),
                    MIN_APPMGR_QUARANTINE_DAYS,
                    MAX_APPMGR_QUARANTINE_DAYS,
                    1,
                ),
            ),
            (AppMgrProtectSystemPaths, LockedSwitch(true)),
            (AppMgrConfirmForceUninstall, Switch(appmgr.confirm_before_force_uninstall)),
            (AppMgrMigrationRoot, Detail(appmgr.default_migration_root.clone())),
            (AppMgrEmptyQuarantine, ConfirmAction),
            (Behavior, Section),
            (AppMgrInterceptLaunchpad, Switch(appmgr.intercept_launchpad_uninstall)),
            (AppMgrIndexSpotlight, Switch(appmgr.index_for_spotlight)),
        ];
    }
}

/// Applies a numeric/toggle preference change onto [`NanoAppManagerPreferences`].
pub(crate) fn apply_appmgr_set_value(
    appmgr: &mut NanoAppManagerPreferences,
    label: Label,
    v: u32,
) -> bool {
    let on = v != 0;
    match label {
        AppMgrEnabled => appmgr.enabled = on,
        AppMgrDefaultSort => appmgr.default_sort = v.min(3),
        AppMgrScanLeftovers => appmgr.scan_leftovers_after_uninstall = on,
        AppMgrAutoQuarantine => appmgr.auto_quarantine_before_delete = on,
        AppMgrRetentionDays => {
            appmgr.quarantine_retention_days =
                v.clamp(MIN_APPMGR_QUARANTINE_DAYS, MAX_APPMGR_QUARANTINE_DAYS);
        }
        AppMgrProtectSystemPaths => appmgr.protect_system_paths = true,
        AppMgrShowSystemComponents => appmgr.show_system_components = on,
        AppMgrInterceptLaunchpad => appmgr.intercept_launchpad_uninstall = on,
        AppMgrIndexSpotlight => appmgr.index_for_spotlight = on,
        AppMgrConfirmForceUninstall => appmgr.confirm_before_force_uninstall = on,
        _ => return false,
    }
    true
}

/// Handles NanoAppManager command actions dispatched from Settings.
pub(crate) fn try_handle_appmgr_command(
    rt: &ShellRuntime,
    label: Label,
) -> Option<Result<(), String>> {
    match label {
        AppMgrEmptyQuarantine => {
            let res = shell_appmgr::uninstall::empty_quarantine()
                .map(|_| ())
                .map_err(|e| e.to_string());
            rt.refresh_settings_window();
            Some(res)
        }
        _ => None,
    }
}
