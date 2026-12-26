//! Thin adapter bridging `shell-app`'s [`ShellRuntime`] and [`ShellCliArgs`] onto the Layer 3
//! `feat-archive` vertical feature crate.
//!
//! All NanoArchive UI views, host controller logic, single-instance IPC, headless CLI, and
//! Standalone Tool Mode live inside `crates/feat-archive`. This adapter provides the
//! [`feat_archive::ArchiveHostBridge`] implementation and feature-gated entry points so
//! `shell-app` stays thin and compiles cleanly both with and without `--features feat-archive`.

fn try_launch_archive_external(initial_path: &Option<std::path::PathBuf>) -> bool {
    crate::features::tool_launcher::try_launch_for_active_runtime(
        nano_shell_api::OutOfProcessToolKind::Archive,
        |req| {
            req.initial_path = initial_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned());
        },
    )
}

#[cfg(feature = "feat-archive")]
mod enabled {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use feat_archive::host::{
        ArchiveCliCommand, ArchiveCliRequest, ArchiveHostBridge, ArchiveHostDisplayMetrics,
        ArchiveHostHandle, ArchiveIpcCommand, ArchiveWindowBuildOptions, build_archive_windows,
        run_headless_archive_cli as crate_run_headless_archive_cli,
        run_standalone_archive_mode_with_bridge, try_forward_to_running_instance,
    };
    use feat_archive::ui::{CompressWizardWindowState, NanoArchiveState, ProgressHudState};
    use feat_archive::{ARCHIVE_FEATURE_ID, ArchiveFeature};
    use nano_config::NanoArchivePreferences;
    use nano_i18n::UiLocale;
    use nano_shell_api::{SettingsContributor, ShellFeature};
    use rune::{AnyWindowSpec, App};
    use shell_ui::settings_window::PAGE_ARCHIVE_GENERAL;

    use crate::cli::{ArchiveCliAction, ShellCliArgs};
    use crate::state::ShellRuntime;

    static ACTIVE_ARCHIVE_HOST: Mutex<Option<ArchiveHostHandle>> = Mutex::new(None);
    static ACTIVE_ARCHIVE_FEATURE: Mutex<Option<Arc<ArchiveFeature>>> = Mutex::new(None);

    /// Adapts `Arc<ShellRuntime>` to [`ArchiveHostBridge`] for in-shell NanoArchive windows.
    pub struct ShellRuntimeArchiveBridge(pub Arc<ShellRuntime>);

    impl ArchiveHostBridge for ShellRuntimeArchiveBridge {
        fn archive_preferences(&self) -> NanoArchivePreferences {
            self.0.archive_preferences()
        }

        fn locale(&self) -> UiLocale {
            self.0.locale()
        }

        fn effective_dark_theme(&self) -> bool {
            self.0.effective_dark_theme()
        }

        fn effective_reduce_transparency(&self) -> bool {
            self.0.effective_reduce_transparency()
        }

        fn tiled_sidebar(&self) -> bool {
            self.0
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .tiled_sidebar
        }

        fn is_headless(&self) -> bool {
            self.0.is_headless
        }

        fn display_metrics(&self) -> ArchiveHostDisplayMetrics {
            let layout = self.0.current_layout();
            ArchiveHostDisplayMetrics {
                monitor_origin: layout.monitor_origin,
                monitor_size_px: layout.monitor_size_px,
                scale: layout.scale as f32,
            }
        }

        fn open_folder_in_nanofiles(&self, dir: PathBuf) -> bool {
            if self.0.files_preferences().enabled {
                self.0.open_files(Some(dir));
                true
            } else {
                false
            }
        }

        fn open_archive_settings(&self) {
            self.0.open_settings_page(PAGE_ARCHIVE_GENERAL);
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

        fn register_own_hwnd(&self, hwnd: isize) {
            self.0.register_own_hwnd(hwnd);
        }

        fn unregister_own_hwnd(&self, hwnd: isize) {
            self.0.unregister_own_hwnd(hwnd);
        }

        fn attach_archive_compositor(&self, app: App<NanoArchiveState>) -> App<NanoArchiveState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_wizard_compositor(
            &self,
            app: App<CompressWizardWindowState>,
        ) -> App<CompressWizardWindowState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_hud_compositor(&self, app: App<ProgressHudState>) -> App<ProgressHudState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn prepare_standalone_window(&self, hwnd: isize) -> bool {
            crate::app::standalone::prepare_window(hwnd);
            true
        }
    }

    struct StandaloneOpticalBridge;

    impl ArchiveHostBridge for StandaloneOpticalBridge {
        fn archive_preferences(&self) -> NanoArchivePreferences {
            NanoArchivePreferences::default()
        }

        fn attach_archive_compositor(&self, app: App<NanoArchiveState>) -> App<NanoArchiveState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_wizard_compositor(
            &self,
            app: App<CompressWizardWindowState>,
        ) -> App<CompressWizardWindowState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_hud_compositor(&self, app: App<ProgressHudState>) -> App<ProgressHudState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn prepare_standalone_window(&self, hwnd: isize) -> bool {
            crate::app::standalone::prepare_window(hwnd);
            true
        }
    }

    fn cli_action_to_command(action: ArchiveCliAction) -> ArchiveCliCommand {
        match action {
            ArchiveCliAction::Open(p) => ArchiveCliCommand::Open(p),
            ArchiveCliAction::Hub => ArchiveCliCommand::Hub,
            ArchiveCliAction::ExtractSmart { archive, to } => {
                ArchiveCliCommand::ExtractSmart { archive, to }
            }
            ArchiveCliAction::ExtractHere(p) => ArchiveCliCommand::ExtractHere(p),
            ArchiveCliAction::ExtractFolder(p) => ArchiveCliCommand::ExtractFolder(p),
            ArchiveCliAction::QuickZip(paths) => ArchiveCliCommand::QuickZip(paths),
            ArchiveCliAction::Quick7z(paths) => ArchiveCliCommand::Quick7z(paths),
            ArchiveCliAction::CompressUi(paths) => ArchiveCliCommand::CompressUi(paths),
            ArchiveCliAction::Test(p) => ArchiveCliCommand::Test(p),
        }
    }

    fn active_archive_host() -> Option<ArchiveHostHandle> {
        ACTIVE_ARCHIVE_HOST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Opens NanoArchive Hub (`None`) or a specific archive file (`Some`).
    pub fn open_archive_window(initial_path: Option<PathBuf>) {
        if super::try_launch_archive_external(&initial_path) {
            return;
        }
        if let Some(handle) = active_archive_host() {
            match initial_path {
                Some(p) => handle.open_archive(p),
                None => handle.open_hub(),
            }
        }
    }

    /// Opens NanoArchive loaded with `archive_path` and the Smart Extract drawer open.
    pub fn open_archive_smart_extract(archive_path: PathBuf) {
        let path_opt = Some(archive_path.clone());
        if super::try_launch_archive_external(&path_opt) {
            return;
        }
        if let Some(handle) = active_archive_host() {
            handle.open_archive_smart_extract(archive_path);
        }
    }

    /// Opens the NanoArchive Compress Wizard prefilled with `sources`.
    pub fn open_archive_compress_wizard(sources: Vec<PathBuf>) {
        if let Some(handle) = active_archive_host() {
            handle.open_compress_wizard(sources);
        }
    }

    /// Triggers archive extraction with an explicit [`shell_archive::ExtractMode`] and optional dest.
    pub fn trigger_archive_extract_mode(
        archive_path: PathBuf,
        mode: shell_archive::ExtractMode,
        dest: Option<PathBuf>,
    ) {
        if let Some(handle) = active_archive_host() {
            handle.start_extract(archive_path, mode, dest);
        }
    }

    /// Triggers quick one-click compression (`ZIP` or `7z`).
    pub fn trigger_archive_quick_compress(sources: Vec<PathBuf>, use_7z: bool) {
        if let Some(handle) = active_archive_host() {
            handle.start_quick_compress(sources, use_7z);
        }
    }

    /// Triggers full archive integrity verification.
    pub fn trigger_archive_test(archive_path: PathBuf) {
        if let Some(handle) = active_archive_host() {
            handle.start_test(archive_path);
        }
    }

    /// Pushes updated [`NanoArchivePreferences`] into the mounted NanoArchive controller.
    pub fn sync_archive_prefs(prefs: &NanoArchivePreferences) {
        if let Some(handle) = active_archive_host() {
            handle.apply_preferences(prefs);
        }
    }

    /// Synchronizes theme, Reduce Transparency, locale, and sidebar style into NanoArchive.
    pub fn sync_archive_appearance(dark: bool, reduce_tp: bool, locale: UiLocale, tiled: bool) {
        if let Some(handle) = active_archive_host() {
            handle.sync_appearance(dark, reduce_tp, locale, tiled);
        }
    }

    /// Stops NanoArchive background services and clears mounted static handles cleanly.
    pub fn shutdown_archive_services() {
        #[cfg(test)]
        super::test_hooks::notify_shutdown();
        ACTIVE_ARCHIVE_HOST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let feature = ACTIVE_ARCHIVE_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(feat) = feature {
            feat.shutdown();
        }
    }

    /// Builds the NanoArchive window trio and returns the mounted [`ArchiveFeature`] after
    /// registering it on `runtime.feature_registry` (as `ShellFeature` + `SettingsContributor`).
    pub fn build_archive_windows_with_feature(
        runtime: &Arc<ShellRuntime>,
        archive_visible: bool,
        wizard_visible: bool,
        hud_visible: bool,
        headless: bool,
        initial_scene: Option<&str>,
    ) -> ([AnyWindowSpec; 3], Arc<ArchiveFeature>) {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        let bridge: Arc<dyn ArchiveHostBridge> =
            Arc::new(ShellRuntimeArchiveBridge(Arc::clone(runtime)));
        let (specs, handle) = build_archive_windows(
            bridge,
            ArchiveWindowBuildOptions {
                archive_visible,
                wizard_visible,
                hud_visible,
                headless,
                initial_scene,
            },
        );
        let feature = Arc::new(ArchiveFeature::new(handle.clone()));
        let _ = runtime
            .feature_registry
            .register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>);
        let _ = runtime.feature_registry.register_settings_contributor(
            ARCHIVE_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        );
        *ACTIVE_ARCHIVE_HOST
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(handle);
        *ACTIVE_ARCHIVE_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&feature));
        (specs, feature)
    }

    /// Builds the lazy NanoArchive Rune window specs (`"archive"`, `"archive_wizard"`,
    /// `"archive_hud"`) and wires legacy `ShellRuntime` callbacks onto `feat-archive`.
    pub fn build_archive_windows_for_shell(
        runtime: &Arc<ShellRuntime>,
        archive_visible: bool,
        wizard_visible: bool,
        hud_visible: bool,
        headless: bool,
        initial_scene: Option<&str>,
    ) -> Vec<AnyWindowSpec> {
        let (specs, _feature) = build_archive_windows_with_feature(
            runtime,
            archive_visible,
            wizard_visible,
            hud_visible,
            headless,
            initial_scene,
        );
        specs.into_iter().collect()
    }

    /// Returns the currently mounted [`ArchiveFeature`] instance if built for this shell session.
    #[must_use]
    pub fn active_archive_feature() -> Option<Arc<ArchiveFeature>> {
        ACTIVE_ARCHIVE_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Starts the single-instance NanoArchive IPC receiver owned by [`ArchiveFeature`].
    pub fn start_live_ipc_server(runtime: &Arc<ShellRuntime>) {
        if runtime.is_headless {
            return;
        }
        if let Some(feature) = active_archive_feature()
            && let Err(err) = feature.start_live_ipc_server()
        {
            shell_win32::log_warn(format!("NanoArchive IPC server start failed: {err}"));
        }
    }

    /// Attempts fast single-instance IPC handoff for `--archive-*` GUI commands.
    pub fn try_forward_archive_gui_command(cli: &ShellCliArgs) -> bool {
        cli.has_archive_gui_command()
            && cli.archive_action.as_ref().is_some_and(|action| {
                let cmd = cli_action_to_command(action.clone());
                try_forward_to_running_instance(&ArchiveIpcCommand::from(cmd))
            })
    }

    /// Runs the zero-GPU headless `--archive-cli` subcommand.
    pub fn run_headless_archive_cli(args: &[String]) -> i32 {
        crate_run_headless_archive_cli(args)
    }

    /// Runs NanoArchive in Standalone Tool Mode without touching Explorer or the desktop shell.
    pub fn run_standalone_archive(action: ArchiveCliAction, cli: &ShellCliArgs) -> i32 {
        let locale_override = cli.parsed_locale().ok().flatten();
        let req = ArchiveCliRequest::new(cli_action_to_command(action), locale_override);
        run_standalone_archive_mode_with_bridge(req, Some(Arc::new(StandaloneOpticalBridge)))
    }

    #[cfg(feature = "dev-tooling")]
    pub use feat_archive::host::{
        ARCHIVE_SCENES, HUD_SCENES, WIZARD_SCENES, apply_initial_archive_scene,
        apply_initial_hud_scene, apply_initial_wizard_scene,
    };
}

#[cfg(feature = "feat-archive")]
pub use enabled::{
    ShellRuntimeArchiveBridge, active_archive_feature,
    build_archive_windows_for_shell as build_archive_windows, build_archive_windows_with_feature,
    open_archive_compress_wizard, open_archive_smart_extract, open_archive_window,
    run_headless_archive_cli, run_standalone_archive, shutdown_archive_services,
    start_live_ipc_server, sync_archive_appearance, sync_archive_prefs,
    trigger_archive_extract_mode, trigger_archive_quick_compress, trigger_archive_test,
    try_forward_archive_gui_command,
};

#[cfg(all(feature = "feat-archive", feature = "dev-tooling"))]
pub use enabled::{
    ARCHIVE_SCENES, HUD_SCENES, WIZARD_SCENES, apply_initial_archive_scene,
    apply_initial_hud_scene, apply_initial_wizard_scene,
};

#[cfg(not(feature = "feat-archive"))]
mod disabled {
    use std::path::PathBuf;
    use std::sync::Arc;

    use rune::AnyWindowSpec;
    use shell_ui::UiLocale;
    use shell_win32::NanoArchivePreferences;

    use crate::cli::{ArchiveCliAction, ShellCliArgs};
    use crate::state::ShellRuntime;

    pub fn build_archive_windows(
        runtime: &Arc<ShellRuntime>,
        _archive_visible: bool,
        _wizard_visible: bool,
        _hud_visible: bool,
        _headless: bool,
        _initial_scene: Option<&str>,
    ) -> Vec<AnyWindowSpec> {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        Vec::new()
    }

    pub fn open_archive_window(initial_path: Option<PathBuf>) {
        let _ = super::try_launch_archive_external(&initial_path);
    }

    pub fn open_archive_smart_extract(archive_path: PathBuf) {
        let path_opt = Some(archive_path);
        let _ = super::try_launch_archive_external(&path_opt);
    }
    pub fn open_archive_compress_wizard(_sources: Vec<PathBuf>) {}
    pub fn trigger_archive_extract_mode(
        _archive_path: PathBuf,
        _mode: shell_archive::ExtractMode,
        _dest: Option<PathBuf>,
    ) {
    }
    pub fn trigger_archive_quick_compress(_sources: Vec<PathBuf>, _use_7z: bool) {}
    pub fn trigger_archive_test(_archive_path: PathBuf) {}
    pub fn sync_archive_prefs(_prefs: &NanoArchivePreferences) {}
    pub fn sync_archive_appearance(_dark: bool, _reduce_tp: bool, _locale: UiLocale, _tiled: bool) {}

    pub fn shutdown_archive_services() {
        #[cfg(test)]
        super::test_hooks::notify_shutdown();
    }

    pub fn start_live_ipc_server(_runtime: &Arc<ShellRuntime>) {}

    pub fn try_forward_archive_gui_command(_cli: &ShellCliArgs) -> bool {
        false
    }

    pub fn run_headless_archive_cli(_args: &[String]) -> i32 {
        eprintln!("[shell-app] NanoArchive feature (`feat-archive`) is disabled in this build.");
        1
    }

    pub fn run_standalone_archive(_action: ArchiveCliAction, _cli: &ShellCliArgs) -> i32 {
        eprintln!("[shell-app] NanoArchive feature (`feat-archive`) is disabled in this build.");
        1
    }
}

#[cfg(not(feature = "feat-archive"))]
pub use disabled::{
    build_archive_windows, open_archive_compress_wizard, open_archive_smart_extract,
    open_archive_window, run_headless_archive_cli, run_standalone_archive,
    shutdown_archive_services, start_live_ipc_server, sync_archive_appearance, sync_archive_prefs,
    trigger_archive_extract_mode, trigger_archive_quick_compress, trigger_archive_test,
    try_forward_archive_gui_command,
};

#[cfg(test)]
pub(crate) mod test_hooks {
    use std::sync::{Arc, Mutex, MutexGuard, RwLock};

    type ShutdownFn = Arc<dyn Fn() + Send + Sync>;

    static TEST_MUTEX: Mutex<()> = Mutex::new(());
    static TEST_SHUTDOWN: RwLock<Option<ShutdownFn>> = RwLock::new(None);

    pub(crate) struct ArchiveTestShutdownGuard {
        _lock: MutexGuard<'static, ()>,
    }

    impl Drop for ArchiveTestShutdownGuard {
        fn drop(&mut self) {
            *TEST_SHUTDOWN.write().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    pub(crate) fn install_test_shutdown_hook(cb: ShutdownFn) -> ArchiveTestShutdownGuard {
        let lock = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        *TEST_SHUTDOWN.write().unwrap_or_else(|e| e.into_inner()) = Some(cb);
        ArchiveTestShutdownGuard { _lock: lock }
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
