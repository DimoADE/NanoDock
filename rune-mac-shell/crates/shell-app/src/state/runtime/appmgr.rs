//! NanoAppManager runtime bridge: preferences snapshot, window open/focus dispatch,
//! appearance sync, and clean service teardown.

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
        let _ = crate::features::appmgr_bridge::open_app_manager(target, start_uninstall);
    }

    /// Opens or focuses NanoAppManager directly into the Uninstall Wizard using full Launchpad /
    /// Dock identity hints (`title`, `app_id`, resolved `exe_path`, `aumid`). Returns `true` when
    /// NanoAppManager handled the request.
    pub fn open_app_manager_for_uninstall(&self, target: AppMgrFocusTarget) -> bool {
        crate::features::appmgr_bridge::open_app_manager(Some(target), true)
    }

    /// Pushes updated `NanoAppManagerPreferences` to the mounted NanoAppManager controller.
    pub fn sync_appmgr_prefs(&self, prefs: &shell_win32::NanoAppManagerPreferences) {
        crate::features::appmgr_bridge::sync_appmgr_prefs(prefs);
    }

    /// Synchronizes theme, Reduce Transparency, Reduce Motion, locale, and sidebar style into
    /// NanoAppManager.
    pub fn sync_appmgr_appearance(&self) {
        let tiled = self
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .tiled_sidebar;
        crate::features::appmgr_bridge::sync_appmgr_appearance(
            self.effective_dark_theme(),
            self.effective_reduce_transparency(),
            self.effective_reduce_motion(),
            self.locale(),
            tiled,
        );
    }

    /// Stops any active NanoAppManager backdrop/resources cleanly on shell shutdown.
    pub fn shutdown_appmgr_services(&self) {
        crate::features::appmgr_bridge::shutdown_appmgr_services();
    }
}
