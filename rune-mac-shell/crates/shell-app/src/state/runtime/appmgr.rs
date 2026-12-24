//! NanoAppManager runtime bridge: preferences snapshot, window open/focus dispatch,
//! appearance sync, and clean service teardown.

use std::sync::OnceLock;

use super::types::{AppMgrFocusTarget, ShellRuntime};

impl ShellRuntime {
    /// Returns a cloned snapshot of persisted `NanoAppManagerPreferences`.
    pub fn appmgr_preferences(&self) -> shell_win32::NanoAppManagerPreferences {
        self.stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .app_manager
            .clone()
    }

    /// Opens or focuses NanoAppManager, optionally focusing `focus_app` and jumping directly
    /// into its Uninstall Wizard when `start_uninstall` is `true`.
    pub fn open_app_manager_window(&self, focus_app: Option<String>, start_uninstall: bool) {
        let target = focus_app.map(|title| AppMgrFocusTarget {
            title,
            ..Default::default()
        });
        if let Some(cb) = OnceLock::get(&self.hooks.appmgr_open_cb) {
            cb(target, start_uninstall);
        }
    }

    /// Opens or focuses NanoAppManager directly into the Uninstall Wizard using full Launchpad /
    /// Dock identity hints (`title`, `app_id`, resolved `exe_path`, `aumid`). Returns `true` when
    /// NanoAppManager handled the request.
    pub fn open_app_manager_for_uninstall(&self, target: AppMgrFocusTarget) -> bool {
        if let Some(cb) = OnceLock::get(&self.hooks.appmgr_open_cb) {
            cb(Some(target), true);
            true
        } else {
            false
        }
    }

    /// Pushes updated `NanoAppManagerPreferences` to the mounted NanoAppManager controller.
    pub fn sync_appmgr_prefs(&self, prefs: &shell_win32::NanoAppManagerPreferences) {
        if let Some(cb) = OnceLock::get(&self.hooks.appmgr_prefs_sync_cb) {
            cb(prefs);
        }
    }

    /// Synchronizes theme, Reduce Transparency, Reduce Motion, locale, and sidebar style into
    /// NanoAppManager.
    pub fn sync_appmgr_appearance(&self) {
        if let Some(cb) = OnceLock::get(&self.hooks.appmgr_appearance_sync_cb) {
            let tiled = self
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .tiled_sidebar;
            cb(
                self.effective_dark_theme(),
                self.effective_reduce_transparency(),
                self.effective_reduce_motion(),
                self.locale(),
                tiled,
            );
        }
    }

    /// Stops any active NanoAppManager backdrop/resources cleanly on shell shutdown.
    pub fn shutdown_appmgr_services(&self) {
        if let Some(cb) = OnceLock::get(&self.hooks.appmgr_shutdown_cb) {
            cb();
        }
    }
}
