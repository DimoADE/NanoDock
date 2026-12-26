//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] to the self-contained
//! `feat-sysmon` vertical feature crate (`SysmonHostBridge`, `SysmonFeature`, strongly-typed
//! `MonitorServiceController`, `MenuBarClusterProvider`, `TelemetrySnapshot` pub/sub, and the
//! lazy `"monitor"` Rune `WindowSpec`).
//!
//! Provides symmetric `#[cfg(feature = "feat-sysmon")]` and `#[cfg(not(feature = "feat-sysmon"))]`
//! entry points so disabling `feat-sysmon` compiles cleanly with graceful no-ops and hides the
//! MenuBar telemetry capsule automatically. Never stores type-erased `dyn Any` inside
//! `ShellRuntime.hooks.monitor_service_ctrl`.

fn try_launch_sysmon_external(tab_index: Option<usize>) -> bool {
    crate::features::tool_launcher::try_launch_for_active_runtime(
        nano_shell_api::OutOfProcessToolKind::Sysmon,
        |req| {
            req.tab_index = tab_index;
        },
    )
}

#[cfg(feature = "feat-sysmon")]
mod enabled {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use feat_sysmon::host::{
        MonitorServiceController, MonitorWindows, SysmonHostBridge, SysmonHostHandle,
        SysmonPowerSample, SysmonWindowBuildOptions, build_monitor_window as crate_build_monitor,
        dispatch_inspection_helper as crate_dispatch_inspection_helper, tab_from_pref_index,
    };
    use feat_sysmon::ui::{AdminAuthorization, MonitorLabel, NanoMonitorState};
    pub use feat_sysmon::ui::MonitorTab;
    use feat_sysmon::{SYSMON_FEATURE_ID, SysmonFeature};
    use nano_config::NanoMonitorPreferences;
    use nano_i18n::UiLocale;
    use nano_shell_api::{
        FeatureRegistry, MenuBarClusterProvider, SettingsContributor, ShellFeature,
        TelemetrySnapshot,
    };
    use rune::{AnyWindowSpec, App, AppHandle, WindowOptions};
    use shell_ui::settings_window::PAGE_MONITOR_GENERAL;

    use crate::app::standalone;
    use crate::state::ShellRuntime;

    static ACTIVE_SYSMON_HOST: Mutex<Option<SysmonHostHandle>> = Mutex::new(None);
    static ACTIVE_SYSMON_FEATURE: Mutex<Option<Arc<SysmonFeature>>> = Mutex::new(None);

    /// Adapts `Arc<ShellRuntime>` to [`SysmonHostBridge`] for in-shell NanoMonitor windows.
    #[derive(Clone)]
    pub struct ShellRuntimeSysmonBridge(pub Arc<ShellRuntime>);

    impl ShellRuntimeSysmonBridge {
        /// Wraps `runtime` in a bridge suitable for mounting `feat-sysmon`.
        #[must_use]
        pub fn new(runtime: Arc<ShellRuntime>) -> Self {
            Self(runtime)
        }
    }

    impl SysmonHostBridge for ShellRuntimeSysmonBridge {
        fn preferences(&self) -> NanoMonitorPreferences {
            self.0
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .nano_monitor
                .clone()
        }

        fn mutate_preferences(
            &self,
            edit: Box<dyn FnOnce(&mut NanoMonitorPreferences) + Send>,
        ) -> bool {
            let Ok(commit) = self.0.commit_settings(|cfg| {
                edit(&mut cfg.preferences.nano_monitor);
            }) else {
                return false;
            };
            if commit.changed {
                self.0.sync_monitor_preferences();
                self.0.refresh_settings_window();
            }
            commit.changed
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

        fn font_id(&self) -> u32 {
            self.0
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .font
        }

        fn is_headless(&self) -> bool {
            self.0.is_headless
        }

        fn prefer_existing_window(&self) -> bool {
            self.0.nano_window_open_behavior() == shell_win32::NanoWindowOpenBehavior::PreferExisting
        }

        fn last_power_sample(&self) -> Option<SysmonPowerSample> {
            self.0
                .telemetry
                .last_battery_sample
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .map(|sample| SysmonPowerSample {
                    cpu_w: sample.cpu_w,
                    gpu_w: sample.gpu_w,
                    total_w: sample.total_w,
                    total_measured: sample.total_measured,
                })
        }

        fn admin_authorization(&self) -> AdminAuthorization {
            let current = *self
                .0
                .monitor_authorization
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            AdminAuthorization {
                enabled: current.enabled,
                pending: current.pending,
            }
        }

        fn set_admin_authorization(&self, status: AdminAuthorization) {
            let mut guard = self
                .0
                .monitor_authorization
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.enabled = status.enabled;
            guard.pending = status.pending;
        }

        fn notify_settings_admin_error(&self, label: MonitorLabel) {
            for window in self
                .0
                .windows
                .settings_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
            {
                window.update(move |state, _| {
                    state.error = Some(label.text(state.data.locale).to_owned());
                });
            }
        }

        fn refresh_settings_window(&self) {
            self.0.refresh_settings_window();
        }

        fn open_monitor_settings(&self) {
            self.0.open_settings_page(PAGE_MONITOR_GENERAL);
        }

        fn open_in_files(&self, dir: PathBuf) -> bool {
            if self.0.files_preferences().enabled {
                self.0.open_files(Some(dir));
                true
            } else {
                false
            }
        }

        fn request_open_monitor(&self, tab: Option<MonitorTab>) {
            if let Some(host) = active_sysmon_host() {
                host.open_window(tab);
            }
        }

        fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            let mut task_slot = Some(task);
            self.0.windows.menubar_handle.update(move |_, _| {
                if let Some(f) = task_slot.take() {
                    f();
                }
            });
        }

        fn on_telemetry_snapshot(&self, _snapshot: &TelemetrySnapshot) {
            if active_sysmon_feature().is_some_and(|f| f.is_menubar_telemetry_enabled()) {
                self.0.wake_menubar_surface();
            }
        }

        fn window_options(
            &self,
            size: (f32, f32),
            min_size: (f32, f32),
            visible: bool,
        ) -> WindowOptions {
            standalone::options(&self.0, size, min_size, visible, 0)
        }

        fn next_window_key(
            &self,
            primary: bool,
            existing_count: usize,
            opts: &mut WindowOptions,
        ) -> String {
            crate::settings_window::window_key("monitor", primary, existing_count, opts)
        }

        fn attach_compositor(&self, app: App<NanoMonitorState>) -> App<NanoMonitorState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn prepare_window(&self, hwnd: isize) {
            standalone::prepare_window(hwnd);
        }

        fn record_focus_window(&self, key: &str) {
            standalone::record_focus_window(key);
        }

        fn register_focus_window(&self, key: &str, hwnd: isize) {
            standalone::register_focus_window(key, hwnd);
        }

        fn unregister_focus_window(&self, key: &str, hwnd: isize) {
            standalone::unregister_focus_window(key, hwnd);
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

        fn pick_existing_window(
            &self,
            windows: &MonitorWindows,
        ) -> Option<(isize, AppHandle<NanoMonitorState>)> {
            let preferred = crate::state::window_focus::last_focused_hwnd("monitor");
            let map = windows.lock().unwrap_or_else(|e| e.into_inner());
            if preferred != 0
                && let Some(handle) = map.get(&preferred)
            {
                return Some((preferred, handle.clone()));
            }
            map.iter().next().map(|(&hwnd, handle)| (hwnd, handle.clone()))
        }
    }

    /// Registers [`SysmonFeature`] onto `registry` as [`ShellFeature`], [`SettingsContributor`],
    /// and [`MenuBarClusterProvider`].
    pub fn register_sysmon_feature(
        registry: &FeatureRegistry,
        feature: &Arc<SysmonFeature>,
    ) {
        let _ = registry.register_feature(Arc::clone(feature) as Arc<dyn ShellFeature>);
        let _ = registry.register_settings_contributor(
            SYSMON_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn SettingsContributor>,
        );
        let _ = registry.register_menubar_provider(
            SYSMON_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn MenuBarClusterProvider>,
        );
    }

    /// Builds the lazy `"monitor"` Rune [`AnyWindowSpec`], mounts [`SysmonFeature`] onto
    /// `runtime.feature_registry` (with strongly-typed [`MonitorServiceController`]), and returns
    /// `(spec, feature)`.
    pub fn build_monitor_window_with_feature(
        runtime: &Arc<ShellRuntime>,
        visible: bool,
        open_on_start: bool,
    ) -> (AnyWindowSpec, Arc<SysmonFeature>) {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        let bridge: Arc<dyn SysmonHostBridge> =
            Arc::new(ShellRuntimeSysmonBridge::new(Arc::clone(runtime)));
        let (spec, host) = crate_build_monitor(
            bridge,
            SysmonWindowBuildOptions {
                visible,
                open_on_start,
            },
        );
        let feature = Arc::new(SysmonFeature::new(host.clone()));
        let settings = runtime.settings_snapshot();
        feature.set_menubar_segments(settings.show_cpu, settings.show_memory);

        register_sysmon_feature(&runtime.feature_registry, &feature);

        if let Ok(mut slot) = ACTIVE_SYSMON_HOST.lock() {
            *slot = Some(host);
        }
        if let Ok(mut slot) = ACTIVE_SYSMON_FEATURE.lock() {
            *slot = Some(Arc::clone(&feature));
        }
        (spec, feature)
    }

    /// Builds the lazy `"monitor"` Rune [`AnyWindowSpec`] and wires `feat-sysmon` into `runtime`.
    pub fn build_monitor_window(
        runtime: &Arc<ShellRuntime>,
        visible: bool,
        open_on_start: bool,
    ) -> AnyWindowSpec {
        build_monitor_window_with_feature(runtime, visible, open_on_start).0
    }

    /// Feature-symmetric builder returning `Vec<AnyWindowSpec>` (`[spec]` when enabled, empty
    /// when `feat-sysmon` is disabled) so `window_specs.rs` can call `windows.extend(...)`.
    pub fn build_monitor_windows(
        runtime: &Arc<ShellRuntime>,
        visible: bool,
        open_on_start: bool,
    ) -> Vec<AnyWindowSpec> {
        vec![build_monitor_window(runtime, visible, open_on_start)]
    }

    /// Drop-in compatibility alias matching `crate::monitor_window::window_spec`.
    pub fn window_spec(
        runtime: &Arc<ShellRuntime>,
        visible: bool,
        open_on_start: bool,
    ) -> AnyWindowSpec {
        build_monitor_window(runtime, visible, open_on_start)
    }

    /// Returns the currently mounted [`SysmonFeature`] if built for this shell session.
    #[must_use]
    pub fn active_sysmon_feature() -> Option<Arc<SysmonFeature>> {
        ACTIVE_SYSMON_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns the currently mounted [`SysmonHostHandle`] if built for this shell session.
    #[must_use]
    pub fn active_sysmon_host() -> Option<SysmonHostHandle> {
        ACTIVE_SYSMON_HOST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns the strongly-typed [`MonitorServiceController`] without any `dyn Any` downcasting.
    #[must_use]
    pub fn active_service_controller() -> Option<MonitorServiceController> {
        active_sysmon_feature().and_then(|feature| feature.service_controller())
    }

    /// Returns the currently mounted [`MenuBarClusterProvider`] for MenuBar telemetry rendering.
    #[must_use]
    pub fn menubar_telemetry_provider() -> Option<Arc<dyn MenuBarClusterProvider>> {
        active_sysmon_feature().map(|feature| feature as Arc<dyn MenuBarClusterProvider>)
    }

    /// Starts live `--open-monitor` wake listener, `Ctrl+Shift+Esc` takeover hook, persistent
    /// admin authorization probe, and cold `--open-monitor` auto-open.
    pub fn start_live_takeover_and_auto_open(_runtime: &Arc<ShellRuntime>) {
        if let Some(host) = active_sysmon_host() {
            host.start_live_takeover_and_auto_open();
        }
    }

    /// Dispatches the elevated/authorized inspection helper subcommands (`--nanomonitor-inspect`,
    /// `--nanomonitor-authorized-inspection`, `--nanomonitor-authorization`,
    /// `--nanomonitor-revoke-on-uninstall`).
    pub fn dispatch_inspection_helper() -> Option<i32> {
        crate_dispatch_inspection_helper()
    }

    /// Semantic alias for [`dispatch_inspection_helper`] handling
    /// `--nanomonitor-authorized-inspection` and companion helper flags on cold startup.
    pub fn run_authorized_inspection_if_requested() -> Option<i32> {
        dispatch_inspection_helper()
    }

    /// Returns the latest published [`TelemetrySnapshot`], if `feat-sysmon` is mounted.
    #[must_use]
    pub fn latest_telemetry_snapshot() -> Option<Arc<TelemetrySnapshot>> {
        active_sysmon_feature().map(|feature| feature.latest_telemetry())
    }

    /// Enables or disables the contributed MenuBar telemetry capsule at runtime.
    pub fn set_menubar_telemetry_enabled(enabled: bool) {
        if let Some(feature) = active_sysmon_feature() {
            feature.set_menubar_telemetry_enabled(enabled);
        }
    }

    /// Opens or focuses NanoMonitor using the configured open behavior.
    pub fn open_monitor_window(tab: Option<MonitorTab>) {
        let tab_idx = tab.and_then(|t| MonitorTab::ALL.iter().position(|&item| item == t));
        if super::try_launch_sysmon_external(tab_idx) {
            return;
        }
        if let Some(host) = active_sysmon_host() {
            host.open_window(tab);
        }
    }

    /// Explicitly opens a new standalone NanoMonitor window.
    pub fn open_new_monitor_window(tab: Option<MonitorTab>) {
        let tab_idx = tab.and_then(|t| MonitorTab::ALL.iter().position(|&item| item == t));
        if super::try_launch_sysmon_external(tab_idx) {
            return;
        }
        if let Some(host) = active_sysmon_host() {
            host.open_new_window(tab);
        }
    }

    /// Feature-symmetric window opener accepting an optional zero-based tab index (`0..=10`).
    pub fn open_monitor_window_by_index(tab_index: Option<u32>, force_new: bool) {
        if super::try_launch_sysmon_external(tab_index.map(|idx| idx as usize)) {
            return;
        }
        let tab = tab_index.map(tab_from_pref_index);
        if force_new {
            open_new_monitor_window(tab);
        } else {
            open_monitor_window(tab);
        }
    }

    /// Synchronizes appearance, accessibility, locale, and sidebar layout into all monitor windows.
    pub fn sync_monitor_appearance(
        dark: bool,
        reduce_transparency: bool,
        reduce_motion: bool,
        locale: UiLocale,
        tiled_sidebar: bool,
    ) {
        if let Some(host) = active_sysmon_host() {
            host.sync_appearance(dark, reduce_transparency, reduce_motion, locale, tiled_sidebar);
        }
    }

    /// Synchronizes persisted [`NanoMonitorPreferences`] into the mounted host & service.
    pub fn sync_monitor_preferences(prefs: &NanoMonitorPreferences) {
        if let Some(host) = active_sysmon_host() {
            host.apply_preferences(prefs);
        }
    }

    /// Returns `true` when at least one NanoMonitor window is currently open.
    #[must_use]
    pub fn has_open_monitor_windows() -> bool {
        active_sysmon_host().is_some_and(|host| host.has_open_windows())
    }

    /// Updates UI font families and sidebar layout across all open NanoMonitor windows.
    pub fn set_monitor_font_and_sidebar(font: &'static str, tiled_sidebar: bool) {
        if let Some(host) = active_sysmon_host() {
            host.set_font_and_sidebar(font, tiled_sidebar);
        }
    }

    /// Runs UAC-elevated HKLM IFEO install/uninstall off the UI thread.
    pub fn spawn_set_ifeo_takeover(enable: bool) {
        if let Some(host) = active_sysmon_host() {
            host.spawn_set_ifeo_takeover(enable);
        }
    }

    /// Restores native `taskmgr.exe` IFEO configuration off the UI thread.
    pub fn spawn_restore_native_taskmgr() {
        if let Some(host) = active_sysmon_host() {
            host.spawn_restore_native_taskmgr();
        }
    }

    /// Launches native Windows `taskmgr.exe` via the bypass escape hatch.
    pub fn spawn_launch_native_taskmgr_bypass() {
        if let Some(host) = active_sysmon_host() {
            host.spawn_launch_native_taskmgr_bypass();
        }
    }

    /// Asynchronously enables or disables persistent authorized process inspection.
    pub fn change_admin_authorization(enabled: bool) {
        if let Some(host) = active_sysmon_host() {
            host.change_admin_authorization(enabled);
        }
    }

    /// Drop-in compatibility alias matching `crate::monitor_window::authorization::change`.
    pub fn authorization_change(enabled: bool) {
        change_admin_authorization(enabled);
    }

    /// Deterministically shuts down the mounted `feat-sysmon` feature and releases its handles.
    pub fn shutdown_monitor_service() {
        let feature = ACTIVE_SYSMON_FEATURE
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        let host = ACTIVE_SYSMON_HOST
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(f) = feature {
            f.shutdown();
        } else if let Some(h) = host {
            h.shutdown();
        }
    }

    /// Concise teardown entry point matching the feature bridge shutdown contract.
    pub fn shutdown() {
        shutdown_monitor_service();
    }

    #[cfg(feature = "dev-tooling")]
    pub use feat_sysmon::host::{MONITOR_SCENES, MonitorScene, apply_initial_monitor_scene};
}

#[cfg(feature = "feat-sysmon")]
pub use enabled::{
    MonitorTab, ShellRuntimeSysmonBridge, active_service_controller, active_sysmon_feature,
    active_sysmon_host, authorization_change, build_monitor_window,
    build_monitor_window_with_feature, build_monitor_windows, change_admin_authorization,
    dispatch_inspection_helper, has_open_monitor_windows, latest_telemetry_snapshot,
    menubar_telemetry_provider, open_monitor_window, open_monitor_window_by_index,
    open_new_monitor_window, register_sysmon_feature, run_authorized_inspection_if_requested,
    set_menubar_telemetry_enabled, set_monitor_font_and_sidebar, shutdown,
    shutdown_monitor_service, spawn_launch_native_taskmgr_bypass, spawn_restore_native_taskmgr,
    spawn_set_ifeo_takeover, start_live_takeover_and_auto_open, sync_monitor_appearance,
    sync_monitor_preferences, window_spec,
};

#[cfg(all(feature = "feat-sysmon", feature = "dev-tooling"))]
pub use enabled::{MONITOR_SCENES, MonitorScene, apply_initial_monitor_scene};

#[cfg(not(feature = "feat-sysmon"))]
mod disabled {
    use std::sync::Arc;

    use nano_config::NanoMonitorPreferences;
    use nano_i18n::UiLocale;
    use nano_shell_api::{MenuBarClusterProvider, TelemetrySnapshot};
    use rune::AnyWindowSpec;

    use crate::state::ShellRuntime;

    pub fn build_monitor_windows(
        runtime: &Arc<ShellRuntime>,
        _visible: bool,
        _open_on_start: bool,
    ) -> Vec<AnyWindowSpec> {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        Vec::new()
    }

    #[must_use]
    pub fn menubar_telemetry_provider() -> Option<Arc<dyn MenuBarClusterProvider>> {
        None
    }

    pub fn start_live_takeover_and_auto_open(_runtime: &Arc<ShellRuntime>) {}

    pub fn dispatch_inspection_helper() -> Option<i32> {
        None
    }

    pub fn run_authorized_inspection_if_requested() -> Option<i32> {
        None
    }

    #[must_use]
    pub fn latest_telemetry_snapshot() -> Option<Arc<TelemetrySnapshot>> {
        None
    }

    pub fn set_menubar_telemetry_enabled(_enabled: bool) {}

    pub fn open_monitor_window_by_index(tab_index: Option<u32>, _force_new: bool) {
        let _ = super::try_launch_sysmon_external(tab_index.map(|idx| idx as usize));
    }

    pub fn sync_monitor_appearance(
        _dark: bool,
        _reduce_transparency: bool,
        _reduce_motion: bool,
        _locale: UiLocale,
        _tiled_sidebar: bool,
    ) {
    }

    pub fn sync_monitor_preferences(_prefs: &NanoMonitorPreferences) {}

    #[must_use]
    pub fn has_open_monitor_windows() -> bool {
        false
    }

    pub fn set_monitor_font_and_sidebar(_font: &'static str, _tiled_sidebar: bool) {}

    pub fn spawn_set_ifeo_takeover(_enable: bool) {}

    pub fn spawn_restore_native_taskmgr() {}

    pub fn spawn_launch_native_taskmgr_bypass() {}

    pub fn change_admin_authorization(_enabled: bool) {}

    pub fn authorization_change(_enabled: bool) {}

    pub fn shutdown_monitor_service() {}

    pub fn shutdown() {}
}

#[cfg(not(feature = "feat-sysmon"))]
pub use disabled::{
    authorization_change, build_monitor_windows, change_admin_authorization,
    dispatch_inspection_helper, has_open_monitor_windows, latest_telemetry_snapshot,
    menubar_telemetry_provider, open_monitor_window_by_index,
    run_authorized_inspection_if_requested, set_menubar_telemetry_enabled,
    set_monitor_font_and_sidebar, shutdown, shutdown_monitor_service,
    spawn_launch_native_taskmgr_bypass, spawn_restore_native_taskmgr, spawn_set_ifeo_takeover,
    start_live_takeover_and_auto_open, sync_monitor_appearance, sync_monitor_preferences,
};
