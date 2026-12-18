//! Deterministic `--snap` offline visual verification scenes for NanoAppManager
//! (`"app_manager"`).

use shell_ui::app_manager::{
    NanoAppManagerState, sample_filter_menu_open_state, sample_main_state, sample_migrate_state,
    sample_permissions_tab_state, sample_privacy_state, sample_quarantine_state,
    sample_startup_state, sample_uninstall_wizard_state,
};

pub(super) type AppMgrSceneEntry = (&'static str, fn(&mut NanoAppManagerState));

/// Named offline snapshot scenes registered on the `"app_manager"` Rune `AppSpec`.
pub(super) const APPMGR_SCENES: &[AppMgrSceneEntry] = &[
    ("appmgr-main-light", |s| *s = sample_main_state(false, false)),
    ("appmgr-main-dark", |s| *s = sample_main_state(true, false)),
    ("appmgr-main-rt", |s| *s = sample_main_state(true, true)),
    ("appmgr-perms-light", |s| *s = sample_permissions_tab_state(false, false)),
    ("appmgr-perms-dark", |s| *s = sample_permissions_tab_state(true, false)),
    ("appmgr-perms-rt", |s| *s = sample_permissions_tab_state(true, true)),
    ("appmgr-filter-light", |s| *s = sample_filter_menu_open_state(false, false)),
    ("appmgr-filter-dark", |s| *s = sample_filter_menu_open_state(true, false)),
    ("appmgr-filter-rt", |s| *s = sample_filter_menu_open_state(true, true)),
    ("appmgr-wizard-light", |s| *s = sample_uninstall_wizard_state(false, false)),
    ("appmgr-wizard-dark", |s| *s = sample_uninstall_wizard_state(true, false)),
    ("appmgr-wizard-rt", |s| *s = sample_uninstall_wizard_state(true, true)),
    ("appmgr-migrate-light", |s| *s = sample_migrate_state(false, false)),
    ("appmgr-migrate-dark", |s| *s = sample_migrate_state(true, false)),
    ("appmgr-migrate-rt", |s| *s = sample_migrate_state(true, true)),
    ("appmgr-startup-dark", |s| *s = sample_startup_state(true, false)),
    ("appmgr-privacy-dark", |s| *s = sample_privacy_state(true, false)),
    ("appmgr-quarantine-dark", |s| *s = sample_quarantine_state(true, false)),
];

/// Applies a named `--scene` preset onto `NanoAppManagerState` when running headless.
pub(super) fn apply_initial_appmgr_scene(state: &mut NanoAppManagerState, scene_name: &str) {
    for &(name, apply) in APPMGR_SCENES {
        if name == scene_name {
            apply(state);
            return;
        }
    }
}
