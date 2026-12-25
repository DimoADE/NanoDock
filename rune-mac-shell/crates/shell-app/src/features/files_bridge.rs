//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] to the self-contained
//! `feat-files` vertical feature crate (`FilesHostBridge`, `FilesFeature`, `FilesHostHandle`,
//! and the lazy `"files"` Rune `WindowSpec`).
//!
//! Provides symmetric `#[cfg(feature = "feat-files")]` and `#[cfg(not(feature = "feat-files"))]`
//! entry points so disabling `feat-files` compiles cleanly with 0 errors: Explorer/folder actions
//! fall back to native Windows File Explorer.

#[cfg(feature = "feat-files")]
mod enabled {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use feat_files::{
        FILES_FEATURE_ID, FilesFeature, FilesHostBridge, FilesHostHandle,
        FilesWindowBuildOptions, TARGET_ARCHIVE_FEATURE_ID, build_files_window as crate_build_files,
    };
    use nano_config::{NanoFilesPreferences, NanoWindowOpenBehavior};
    use nano_i18n::UiLocale;
    use nano_shell_api::{
        AppCommand, DirectorySearchService, FeatureError, FeatureRegistry, SettingsContributor,
        ShellFeature, WindowSurfaceKind,
    };
    use rune::{AnyWindowSpec, App, AppHandle, WindowOptions};
    use shell_archive::ExtractMode;
    use shell_files::fs_listing::IndexSearchProvider;

    const PAGE_FILES_GENERAL: usize = 18;

    use crate::app::standalone;
    use crate::features::search_bridge;
    use crate::os_services::thread_pool::submit_mta;
    use crate::state::ShellRuntime;

    static ACTIVE_FILES_HOST: Mutex<Option<FilesHostHandle>> = Mutex::new(None);
    static ACTIVE_FILES_FEATURE: Mutex<Option<Arc<FilesFeature>>> = Mutex::new(None);

    /// Adapts `Arc<ShellRuntime>` onto [`FilesHostBridge`] without coupling `feat-files`
    /// directly to `shell-app`, `feat-archive`, or `feat-search`.
    #[derive(Clone)]
    pub struct ShellRuntimeFilesBridge(pub Arc<ShellRuntime>);

    impl ShellRuntimeFilesBridge {
        #[must_use]
        pub fn new(runtime: Arc<ShellRuntime>) -> Self {
            Self(runtime)
        }
    }

    impl FilesHostBridge for ShellRuntimeFilesBridge {
        fn files_preferences(&self) -> NanoFilesPreferences {
            self.0.files_preferences()
        }

        fn archive_enabled(&self) -> bool {
            self.0.archive_preferences().enabled
        }

        fn archive_double_click_opens_app(&self) -> bool {
            let prefs = self.0.archive_preferences();
            prefs.enabled && prefs.nanofiles_double_click_mode == 1
        }

        fn nano_window_open_behavior(&self) -> NanoWindowOpenBehavior {
            self.0.nano_window_open_behavior()
        }

        fn commit_files_preferences(
            &self,
            mutate: Box<dyn FnOnce(&mut NanoFilesPreferences) + Send>,
        ) -> Result<(NanoFilesPreferences, bool), String> {
            let commit = self
                .0
                .commit_settings(|cfg| mutate(&mut cfg.preferences.files))?;
            Ok((commit.saved.preferences.files, commit.changed))
        }

        fn broadcast_files_preferences(&self, prefs: &NanoFilesPreferences) {
            if let Some(cb) = std::sync::OnceLock::get(&self.0.hooks.files_prefs_sync_cb) {
                cb(prefs);
            }
        }

        fn refresh_settings_window(&self) {
            self.0.refresh_settings_window();
        }

        fn open_files_settings(&self) {
            self.0.open_settings_page(PAGE_FILES_GENERAL);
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
            self.0.settings_arc().preferences.tiled_sidebar
        }

        fn is_headless(&self) -> bool {
            self.0.is_headless
        }

        fn dpi_scale(&self) -> f32 {
            self.0.current_layout().scale as f32
        }

        fn load_or_init_visits(&self, fallback: &[String]) -> Vec<String> {
            self.0
                .stores
                .files_visits
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(|| fallback.to_vec())
                .clone()
        }

        fn record_visit(&self, path: String) -> Vec<String> {
            let mut guard = self
                .0
                .stores
                .files_visits
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let history = guard.get_or_insert_default();
            history.insert(0, path);
            history.truncate(64);
            history.clone()
        }

        fn snapshot_visits(&self) -> Option<Vec<String>> {
            self.0
                .stores
                .files_visits
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }

        fn window_options(
            &self,
            logical: (f32, f32),
            minimum: (f32, f32),
            visible: bool,
            cascade: usize,
        ) -> WindowOptions {
            standalone::options(&self.0, logical, minimum, visible, cascade)
        }

        fn attach_compositor(
            &self,
            app: App<feat_files::NanoFilesState>,
        ) -> App<feat_files::NanoFilesState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn prepare_window(&self, hwnd: isize) {
            standalone::prepare_window(hwnd);
        }

        fn present_window(&self, handle: &AppHandle<feat_files::NanoFilesState>, _hwnd: isize) {
            crate::state::window_focus::present_own_app_window(
                handle,
                shell_win32::OWN_APP_ID_FILES,
            );
        }

        fn dispatch_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            let task = Mutex::new(Some(task));
            self.0.windows.menubar_handle.update_if(move |_, _| {
                if let Ok(mut guard) = task.lock()
                    && let Some(run) = guard.take()
                {
                    run();
                }
                false
            });
        }

        fn request_tracker_refresh(&self, reload_pinned: bool) {
            self.0.request_tracker_refresh(reload_pinned);
        }

        fn notify_own_app_shown(&self, hwnd: isize) {
            self.0.notify_stage_manager_own_app_shown(hwnd);
        }

        fn notify_own_app_join_active_stage(&self, hwnd: isize) {
            self.0.notify_stage_manager_own_app_join_active_stage(hwnd);
        }

        fn notify_own_app_closed(&self, hwnd: isize) {
            self.0.notify_stage_manager_own_app_closed(hwnd);
        }

        fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            submit_mta(task);
        }

        fn emit_command(&self, cmd: AppCommand) -> Result<(), FeatureError> {
            dispatch_files_command(&self.0, cmd)
        }

        fn directory_search_service(&self) -> Option<Arc<dyn DirectorySearchService>> {
            search_bridge::directory_search_service()
        }

        fn index_search_provider(&self) -> Option<Arc<dyn IndexSearchProvider>> {
            search_bridge::files_index_search_provider(&self.0).or_else(|| {
                self.directory_search_service().map(|svc| {
                    Arc::new(feat_files::DirectorySearchServiceAdapter::new(svc))
                        as Arc<dyn IndexSearchProvider>
                })
            })
        }
    }

    fn dispatch_files_command(rt: &ShellRuntime, cmd: AppCommand) -> Result<(), FeatureError> {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::Archive { path }) => {
                rt.open_archive_window(path.map(PathBuf::from));
                Ok(())
            }
            AppCommand::OpenWindow(WindowSurfaceKind::Settings { page }) => {
                if page.as_deref() == Some("files.general") {
                    rt.open_settings_page(PAGE_FILES_GENERAL);
                } else {
                    rt.open_settings_window();
                }
                Ok(())
            }
            AppCommand::Custom {
                feature,
                verb,
                payload,
            } if feature == TARGET_ARCHIVE_FEATURE_ID => {
                dispatch_archive_custom_command(rt, &verb, &payload)
            }
            AppCommand::Notify { title, body, .. } => {
                if !body.is_empty() {
                    shell_win32::log_warn(format!("[NanoFiles] {title}: {body}"));
                }
                Ok(())
            }
            other => {
                let _ = rt.command_bus.sender().try_send(other);
                Ok(())
            }
        }
    }

    fn dispatch_archive_custom_command(
        rt: &ShellRuntime,
        verb: &str,
        payload: &str,
    ) -> Result<(), FeatureError> {
        let v: serde_json::Value = serde_json::from_str(payload).unwrap_or_default();
        match verb {
            "smart_extract" => {
                if let Some(p) = v.get("archive").and_then(|s| s.as_str()) {
                    rt.open_archive_smart_extract(PathBuf::from(p));
                }
                Ok(())
            }
            "compress" => {
                let sources: Vec<PathBuf> = v
                    .get("sources")
                    .and_then(|a| a.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|s| s.as_str().map(PathBuf::from))
                            .collect()
                    })
                    .unwrap_or_default();
                if sources.is_empty() {
                    return Ok(());
                }
                let wizard = v.get("wizard").and_then(|b| b.as_bool()).unwrap_or(false);
                if wizard {
                    rt.open_archive_compress_wizard(sources);
                } else {
                    let use_7z = v.get("use_7z").and_then(|b| b.as_bool()).unwrap_or(false);
                    rt.trigger_archive_quick_compress(sources, use_7z);
                }
                Ok(())
            }
            "extract" => {
                if let Some(p) = v.get("archive").and_then(|s| s.as_str()) {
                    let mode = match v.get("mode").and_then(|m| m.as_str()) {
                        Some("here") => ExtractMode::Here,
                        Some("subfolder") => ExtractMode::Subfolder,
                        _ => ExtractMode::Smart,
                    };
                    let dest = v
                        .get("dest")
                        .and_then(|d| d.as_str())
                        .map(PathBuf::from);
                    rt.trigger_archive_extract_mode(PathBuf::from(p), mode, dest);
                }
                Ok(())
            }
            "test" => {
                if let Some(p) = v.get("archive").and_then(|s| s.as_str()) {
                    rt.trigger_archive_test(PathBuf::from(p));
                }
                Ok(())
            }
            _ => Err(FeatureError::InvalidArgument(format!(
                "unsupported archive verb `{verb}`"
            ))),
        }
    }

    fn register_files_feature(registry: &FeatureRegistry, feature: &Arc<FilesFeature>) {
        let _ = registry.register_feature(Arc::clone(feature) as Arc<dyn ShellFeature>);
        let _ = registry.register_settings_contributor(
            FILES_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn SettingsContributor>,
        );
    }

    fn wire_legacy_runtime_hooks(runtime: &Arc<ShellRuntime>, host: &FilesHostHandle) {
        let h_open = host.clone();
        let _ = runtime.hooks.open_files_cb.set(Arc::new(move |path| {
            h_open.open_files(path);
        }));

        let h_new = host.clone();
        let _ = runtime.hooks.open_new_files_cb.set(Arc::new(move |path| {
            h_new.open_new_files(path);
        }));

        let h_reveal = host.clone();
        let _ = runtime
            .hooks
            .reveal_files_cb
            .set(Arc::new(move |dir, select| {
                h_reveal.reveal_in_files(dir, select);
            }));

        let h_folder = host.clone();
        let _ = runtime
            .hooks
            .open_shell_folder_cb
            .set(Arc::new(move |req| h_folder.open_shell_folder(req)));

        let h_prefs = host.clone();
        let _ = runtime
            .hooks
            .files_prefs_sync_cb
            .set(Arc::new(move |prefs| {
                h_prefs.apply_preferences(prefs);
            }));

        let h_arch = host.clone();
        let _ = runtime
            .hooks
            .files_archive_enabled_sync_cb
            .set(Arc::new(move |enabled| {
                h_arch.apply_archive_enabled(enabled);
            }));

        let h_app = host.clone();
        let _ = runtime.hooks.files_appearance_sync_cb.set(Arc::new(
            move |dark, reduce_tp, locale, tiled| {
                h_app.sync_appearance(dark, reduce_tp, locale, tiled);
            },
        ));
    }

    /// Builds the lazy `"files"` Rune [`AnyWindowSpec`], wires legacy `ShellRuntime` callbacks,
    /// and registers [`FilesFeature`] onto `runtime.feature_registry`.
    pub fn build_files_window(
        runtime: &Arc<ShellRuntime>,
        initially_visible: bool,
        initial_theme: (bool, bool),
        headless: bool,
        initial_scene: Option<&str>,
    ) -> Option<AnyWindowSpec> {
        let bridge: Arc<dyn FilesHostBridge> =
            Arc::new(ShellRuntimeFilesBridge::new(Arc::clone(runtime)));
        let (spec, host) = crate_build_files(
            bridge,
            FilesWindowBuildOptions {
                initially_visible,
                initial_theme,
                headless,
                initial_scene,
            },
        );
        let feature = Arc::new(FilesFeature::new(host.clone()));
        wire_legacy_runtime_hooks(runtime, &host);
        register_files_feature(&runtime.feature_registry, &feature);
        if let Ok(mut slot) = ACTIVE_FILES_HOST.lock() {
            *slot = Some(host);
        }
        if let Ok(mut slot) = ACTIVE_FILES_FEATURE.lock() {
            *slot = Some(feature);
        }
        Some(spec)
    }

    /// Tears down the mounted [`FilesFeature`] and releases cached static handles on shell exit.
    pub fn shutdown_files() {
        if let Some(feature) = ACTIVE_FILES_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            feature.shutdown();
        }
        if let Ok(mut slot) = ACTIVE_FILES_HOST.lock() {
            slot.take();
        }
    }
}

#[cfg(feature = "feat-files")]
pub use enabled::{ShellRuntimeFilesBridge, build_files_window, shutdown_files};

#[cfg(not(feature = "feat-files"))]
mod disabled {
    use std::sync::Arc;

    use rune::AnyWindowSpec;

    use crate::state::ShellRuntime;

    /// Returns `None` when `feat-files` is compiled out.
    #[must_use]
    pub fn build_files_window(
        _runtime: &Arc<ShellRuntime>,
        _initially_visible: bool,
        _initial_theme: (bool, bool),
        _headless: bool,
        _initial_scene: Option<&str>,
    ) -> Option<AnyWindowSpec> {
        None
    }

    /// No-op teardown when `feat-files` is compiled out.
    pub fn shutdown_files() {}
}

#[cfg(not(feature = "feat-files"))]
pub use disabled::{build_files_window, shutdown_files};
