//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] to the self-contained
//! `feat-appmgr` vertical feature crate (`AppMgrHostBridge`, `AppMgrFeature`, and the lazy
//! `"app_manager"` Rune `WindowSpec`).

fn try_launch_appmgr_external(target: &Option<crate::state::AppMgrFocusTarget>) -> bool {
    crate::features::tool_launcher::try_launch_for_active_runtime(
        nano_shell_api::OutOfProcessToolKind::AppMgr,
        |req| {
            req.query = target.as_ref().and_then(|t| {
                let title = t.title.trim();
                if !title.is_empty() {
                    Some(title.to_owned())
                } else {
                    t.app_id
                        .as_deref()
                        .or(t.aumid.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                }
            });
        },
    )
}

#[cfg(feature = "feat-appmgr")]
mod imp {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, Weak};

    use feat_appmgr::host::{
        AppMgrFocusRequest, AppMgrHostBridge, AppMgrLaunchConfig, AppMgrWindowController,
        build_app_and_controller,
    };
    use feat_appmgr::ui::{NANOAPPMGR_DEFAULT_SIZE, NANOAPPMGR_MIN_SIZE};
    use feat_appmgr::{APPMGR_FEATURE_ID, AppMgrFeature};
    use nano_config::NanoAppManagerPreferences;
    use nano_i18n::UiLocale;
    use nano_shell_api::{FeatureRegistry, SettingsContributor, ShellFeature};
    use rune::{AnyWindowSpec, WindowSpec};
    use shell_ui::settings_window::{Change, Label, PAGE_APPMGR_GENERAL};

    use crate::app::standalone;
    use crate::os_services::thread_pool::submit_mta;
    use crate::state::{AppMgrFocusTarget, ShellRuntime};

    static ACTIVE_APPMGR_CONTROLLER: Mutex<Option<Weak<Mutex<AppMgrWindowController>>>> =
        Mutex::new(None);

    /// Thin adapter exposing [`ShellRuntime`] to `feat-appmgr` via [`AppMgrHostBridge`].
    #[derive(Clone)]
    pub struct ShellRuntimeAppMgrBridge(pub Arc<ShellRuntime>);

    impl ShellRuntimeAppMgrBridge {
        /// Wraps `runtime` in a bridge suitable for mounting `feat-appmgr`.
        #[must_use]
        pub fn new(runtime: Arc<ShellRuntime>) -> Self {
            Self(runtime)
        }
    }

    impl AppMgrHostBridge for ShellRuntimeAppMgrBridge {
        fn preferences(&self) -> NanoAppManagerPreferences {
            self.0.appmgr_preferences()
        }

        fn locale(&self) -> UiLocale {
            self.0.locale()
        }

        fn appearance(&self) -> (bool, bool, bool, bool) {
            let tiled = self
                .0
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .tiled_sidebar;
            (
                self.0.effective_dark_theme(),
                self.0.effective_reduce_transparency(),
                self.0.effective_reduce_motion(),
                tiled,
            )
        }

        fn prepare_window(&self, hwnd: isize) {
            standalone::prepare_window(hwnd);
        }

        fn request_tracker_refresh(&self, reload_pinned: bool) {
            self.0.request_tracker_refresh(reload_pinned);
        }

        fn notify_own_app_shown(&self, hwnd: isize) {
            self.0.notify_stage_manager_own_app_shown(hwnd);
        }

        fn notify_own_app_closed(&self, hwnd: isize) {
            self.0.notify_stage_manager_own_app_closed(hwnd);
        }

        fn open_monitor_processes(&self) {
            self.0.open_monitor_window(Some(1));
        }

        fn open_appmgr_settings_page(&self) {
            self.0.open_settings_page(PAGE_APPMGR_GENERAL);
        }

        fn open_in_files(&self, dir: PathBuf) -> bool {
            if self.0.files_preferences().enabled {
                self.0.open_files(Some(dir));
                true
            } else {
                false
            }
        }

        fn is_archive_enabled(&self) -> bool {
            self.0.archive_preferences().enabled
        }

        fn open_archive_compress_wizard(&self, sources: Vec<PathBuf>) {
            self.0.open_archive_compress_wizard(sources);
        }

        fn persist_bool_preference(&self, key: &str, value: bool) {
            let label = match key {
                "auto_scan_leftovers" => Label::AppMgrScanLeftovers,
                "use_quarantine" => Label::AppMgrAutoQuarantine,
                _ => return,
            };
            let _ = self.0.change_preference(Change::Set(label, u32::from(value)));
        }

        fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            submit_mta(task);
        }
    }

    /// Converts a shell-app [`AppMgrFocusTarget`] into a decoupled [`AppMgrFocusRequest`].
    #[must_use]
    pub fn focus_request_from_target(target: AppMgrFocusTarget) -> AppMgrFocusRequest {
        AppMgrFocusRequest {
            title: target.title,
            app_id: target.app_id,
            exe_path: target.exe_path,
            aumid: target.aumid,
        }
    }

    impl From<AppMgrFocusTarget> for AppMgrFocusRequest {
        fn from(target: AppMgrFocusTarget) -> Self {
            focus_request_from_target(target)
        }
    }

    /// Registers [`AppMgrFeature`] as both [`ShellFeature`] and [`SettingsContributor`] on
    /// `registry`, returning the mounted handle.
    pub fn register_appmgr_feature(
        registry: &FeatureRegistry,
        controller: Option<Weak<Mutex<AppMgrWindowController>>>,
    ) -> Arc<AppMgrFeature> {
        let feature = match controller {
            Some(weak) => Arc::new(AppMgrFeature::with_controller(weak)),
            None => Arc::new(AppMgrFeature::new()),
        };
        let _ = registry.register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>);
        let _ = registry.register_settings_contributor(
            APPMGR_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        );
        feature
    }

    /// Builds the lazy `"app_manager"` Rune [`AnyWindowSpec`], wires legacy `ShellRuntime`
    /// callbacks, and registers [`AppMgrFeature`] onto `runtime.feature_registry`.
    pub fn build_appmgr_window(
        runtime: &Arc<ShellRuntime>,
        visible: bool,
        headless: bool,
        initial_scene: Option<&str>,
    ) -> AnyWindowSpec {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        let bridge: Arc<dyn AppMgrHostBridge> =
            Arc::new(ShellRuntimeAppMgrBridge::new(Arc::clone(runtime)));
        let config = AppMgrLaunchConfig::from_bridge(bridge.as_ref(), headless, initial_scene);
        let (app, controller) = build_app_and_controller(Some(bridge), config);
        let app = app.compositor(macos_optical::OpticalCompositor::new());

        *ACTIVE_APPMGR_CONTROLLER
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(&controller));
        let _ = register_appmgr_feature(&runtime.feature_registry, Some(Arc::downgrade(&controller)));

        WindowSpec::from_app("app_manager", app)
            .options(standalone::options(
                runtime,
                NANOAPPMGR_DEFAULT_SIZE,
                NANOAPPMGR_MIN_SIZE,
                visible,
                0,
            ))
            .boxed()
    }

    /// Drop-in compatibility alias matching the previous `crate::appmgr_window::window_spec`
    /// signature.
    pub fn window_spec(
        runtime: &Arc<ShellRuntime>,
        visible: bool,
        headless: bool,
        initial_scene: Option<&str>,
    ) -> AnyWindowSpec {
        build_appmgr_window(runtime, visible, headless, initial_scene)
    }

    fn active_controller_weak() -> Option<Weak<Mutex<AppMgrWindowController>>> {
        ACTIVE_APPMGR_CONTROLLER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Opens or focuses NanoAppManager, returning `true` when the controller is mounted.
    pub fn open_app_manager(target: Option<AppMgrFocusTarget>, start_uninstall: bool) -> bool {
        if super::try_launch_appmgr_external(&target) {
            return true;
        }
        let Some(weak) = active_controller_weak() else {
            return false;
        };
        let Some(arc) = weak.upgrade() else {
            return false;
        };
        let focus_req = target.map(focus_request_from_target);
        if let Ok(mut ctrl) = arc.lock() {
            ctrl.open_window(focus_req, start_uninstall, &weak);
        }
        true
    }

    /// Pushes updated [`NanoAppManagerPreferences`] into the mounted NanoAppManager controller.
    pub fn sync_appmgr_prefs(prefs: &NanoAppManagerPreferences) {
        if let Some(weak) = active_controller_weak()
            && let Some(arc) = weak.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            ctrl.apply_preferences(prefs, &weak);
        }
    }

    /// Synchronizes theme, Reduce Transparency, Reduce Motion, locale, and sidebar layout.
    pub fn sync_appmgr_appearance(
        dark: bool,
        reduce_tp: bool,
        reduce_motion: bool,
        locale: UiLocale,
        tiled: bool,
    ) {
        if let Some(weak) = active_controller_weak()
            && let Some(arc) = weak.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            ctrl.sync_appearance(dark, reduce_tp, reduce_motion, locale, tiled);
        }
    }

    /// Stops any active NanoAppManager backdrop/resources cleanly on shell shutdown.
    pub fn shutdown_appmgr_services() {
        #[cfg(test)]
        super::test_hooks::notify_shutdown();
        let weak = ACTIVE_APPMGR_CONTROLLER
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(weak) = weak
            && let Some(arc) = weak.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            ctrl.shutdown();
        }
    }
}

#[cfg(feature = "feat-appmgr")]
pub use imp::{
    ShellRuntimeAppMgrBridge, build_appmgr_window, focus_request_from_target, open_app_manager,
    register_appmgr_feature, shutdown_appmgr_services, sync_appmgr_appearance, sync_appmgr_prefs,
    window_spec,
};

#[cfg(not(feature = "feat-appmgr"))]
mod disabled {
    use shell_ui::UiLocale;
    use shell_win32::NanoAppManagerPreferences;

    use crate::state::AppMgrFocusTarget;

    pub fn open_app_manager(target: Option<AppMgrFocusTarget>, _start_uninstall: bool) -> bool {
        super::try_launch_appmgr_external(&target)
    }

    pub fn sync_appmgr_prefs(_prefs: &NanoAppManagerPreferences) {}

    pub fn sync_appmgr_appearance(
        _dark: bool,
        _reduce_tp: bool,
        _reduce_motion: bool,
        _locale: UiLocale,
        _tiled: bool,
    ) {
    }

    pub fn shutdown_appmgr_services() {
        #[cfg(test)]
        super::test_hooks::notify_shutdown();
    }
}

#[cfg(not(feature = "feat-appmgr"))]
pub use disabled::{
    open_app_manager, shutdown_appmgr_services, sync_appmgr_appearance, sync_appmgr_prefs,
};

#[cfg(test)]
pub(crate) mod test_hooks {
    use std::sync::{Arc, Mutex, MutexGuard, RwLock};

    type ShutdownFn = Arc<dyn Fn() + Send + Sync>;

    static TEST_MUTEX: Mutex<()> = Mutex::new(());
    static TEST_SHUTDOWN: RwLock<Option<ShutdownFn>> = RwLock::new(None);

    pub(crate) struct AppMgrTestShutdownGuard {
        _lock: MutexGuard<'static, ()>,
    }

    impl Drop for AppMgrTestShutdownGuard {
        fn drop(&mut self) {
            *TEST_SHUTDOWN.write().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    pub(crate) fn install_test_shutdown_hook(cb: ShutdownFn) -> AppMgrTestShutdownGuard {
        let lock = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        *TEST_SHUTDOWN.write().unwrap_or_else(|e| e.into_inner()) = Some(cb);
        AppMgrTestShutdownGuard { _lock: lock }
    }

    pub(super) fn notify_shutdown() {
        let cb = TEST_SHUTDOWN
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb();
        }
    }
}
