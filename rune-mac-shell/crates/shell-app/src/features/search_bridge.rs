//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] to the self-contained
//! `feat-search` vertical feature crate (`SearchHostBridge`, `SearchFeature`,
//! `NanoFilesSearchAdapter`, `SpotlightProvider`, `DirectorySearchService`, and the lazy
//! `"search"` Rune `WindowSpec`).
//!
//! Provides symmetric `#[cfg(feature = "feat-search")]` and `#[cfg(not(feature = "feat-search"))]`
//! entry points so disabling `feat-search` compiles cleanly with 0 errors: Spotlight continues
//! searching apps, windows, settings, and calculator, while NanoFiles falls back to local
//! directory enumeration.

fn try_launch_search_external(initial_query: &Option<String>) -> bool {
    crate::features::tool_launcher::try_launch_for_active_runtime(
        nano_shell_api::OutOfProcessToolKind::Search,
        |req| {
            req.query = initial_query
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        },
    )
}

#[cfg(feature = "feat-search")]
mod enabled {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::sync::{Arc, Mutex, OnceLock};

    use feat_search::host::{
        NanoFilesSearchAdapter, SearchHostBridge, SearchHostHandle, build_engine_config,
        build_search_window as crate_build_search_window,
    };
    use feat_search::ui::NanoSearchState;
    use feat_search::{SEARCH_FEATURE_ID, SearchFeature};
    use nano_config::NanoSearchPreferences;
    use nano_i18n::UiLocale;
    use nano_shell_api::{
        DirectorySearchService, FeatureRegistry, SettingsContributor, ShellFeature, SpotlightHit,
        SpotlightProvider, SpotlightQuery,
    };
    use rune::{AnyWindowSpec, App, AppHandle, WindowOptions};
    use shell_files::fs_listing::IndexSearchProvider;
    use shell_search::service::SearchEngine;
    use shell_ui::settings_window::PAGE_SEARCH_GENERAL;

    use crate::app::standalone;
    use crate::os_services::thread_pool::submit_mta;
    use crate::state::ShellRuntime;

    static ACTIVE_SEARCH_HOST: Mutex<Option<SearchHostHandle>> = Mutex::new(None);
    static ACTIVE_SEARCH_FEATURE: Mutex<Option<Arc<SearchFeature>>> = Mutex::new(None);

    /// Thin adapter exposing [`ShellRuntime`] to `feat-search` via [`SearchHostBridge`].
    #[derive(Clone)]
    pub struct ShellRuntimeSearchBridge(pub Arc<ShellRuntime>);

    impl ShellRuntimeSearchBridge {
        /// Wraps `runtime` in a bridge suitable for mounting `feat-search`.
        #[must_use]
        pub fn new(runtime: Arc<ShellRuntime>) -> Self {
            Self(runtime)
        }
    }

    impl SearchHostBridge for ShellRuntimeSearchBridge {
        fn search_preferences(&self) -> NanoSearchPreferences {
            self.0.search_preferences()
        }

        fn is_files_enabled(&self) -> bool {
            self.0.files_preferences().enabled
        }

        fn is_headless(&self) -> bool {
            self.0.is_headless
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

        fn dpi_scale(&self) -> f32 {
            self.0.current_layout().scale as f32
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

        fn open_in_files(&self, path: PathBuf) -> bool {
            if self.0.files_preferences().enabled {
                self.0.open_files(Some(path));
                true
            } else {
                false
            }
        }

        fn reveal_in_files(&self, dir: PathBuf, select: Option<PathBuf>) -> bool {
            self.0.reveal_in_files(dir, select)
        }

        fn open_search_settings(&self) {
            self.0.open_settings_page(PAGE_SEARCH_GENERAL);
        }

        fn refresh_settings_window(&self) {
            self.0.refresh_settings_window();
        }

        fn present_window(&self, handle: &AppHandle<NanoSearchState>, _hwnd: isize) {
            crate::state::window_focus::present_own_app_window(
                handle,
                shell_win32::OWN_APP_ID_SEARCH,
            );
        }

        fn attach_compositor(&self, app: App<NanoSearchState>) -> App<NanoSearchState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn window_options(
            &self,
            logical: (f32, f32),
            minimum: (f32, f32),
            visible: bool,
        ) -> WindowOptions {
            standalone::options(&self.0, logical, minimum, visible, 0)
        }

        fn shared_engine_slot(&self) -> Option<Arc<OnceLock<Arc<SearchEngine>>>> {
            Some(self.0.search_engine_slot())
        }

        fn accelerate_files_flag(&self) -> Option<Arc<AtomicBool>> {
            Some(self.0.search_accelerate_files_flag())
        }

        fn notify_search_ready(&self) {
            self.0.notify_search_ready();
        }

        fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            submit_mta(task);
        }
    }

    /// Registers [`SearchFeature`] onto `registry` as [`ShellFeature`], [`SettingsContributor`],
    /// and [`SpotlightProvider`].
    pub fn register_search_feature(
        registry: &FeatureRegistry,
        feature: &Arc<SearchFeature>,
    ) {
        let _ = registry.register_feature(Arc::clone(feature) as Arc<dyn ShellFeature>);
        let _ = registry.register_settings_contributor(
            SEARCH_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn SettingsContributor>,
        );
        let _ = registry.register_spotlight_provider(
            SEARCH_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn SpotlightProvider>,
        );
    }

    /// Builds the lazy `"search"` Rune [`AnyWindowSpec`], wires legacy `ShellRuntime` callbacks,
    /// and registers [`SearchFeature`] onto `runtime.feature_registry`.
    pub fn build_search_window(
        runtime: &Arc<ShellRuntime>,
        visible: bool,
    ) -> Option<AnyWindowSpec> {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        let bridge: Arc<dyn SearchHostBridge> =
            Arc::new(ShellRuntimeSearchBridge::new(Arc::clone(runtime)));
        let (spec, host) = crate_build_search_window(bridge, visible);
        let feature = Arc::new(SearchFeature::with_host(host.clone()));

        wire_legacy_runtime_hooks(runtime, &host);
        register_search_feature(&runtime.feature_registry, &feature);

        if let Ok(mut slot) = ACTIVE_SEARCH_HOST.lock() {
            *slot = Some(host);
        }
        if let Ok(mut slot) = ACTIVE_SEARCH_FEATURE.lock() {
            *slot = Some(feature);
        }
        Some(spec)
    }

    /// Starts background indexing on the mounted [`SearchHostHandle`] (or directly initializes the
    /// shared `SearchEngine` slot when called prior to window mounting).
    pub fn start_indexing(runtime: &ShellRuntime) {
        if let Some(host) = active_search_host() {
            host.start_indexing();
            return;
        }
        let prefs = runtime.search_preferences();
        if !prefs.enabled && !runtime.is_headless {
            return;
        }
        let engine = runtime.get_or_init_search_engine(|| {
            SearchEngine::new(build_engine_config(&prefs, runtime.is_headless))
        });
        engine.update_config(build_engine_config(&prefs, runtime.is_headless));
        if !runtime.is_headless {
            engine.start_background_indexing();
        }
        runtime.notify_search_ready();
    }

    /// Returns the currently mounted [`SearchHostHandle`], if built for this shell session.
    #[must_use]
    pub fn active_search_host() -> Option<SearchHostHandle> {
        ACTIVE_SEARCH_HOST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns the currently mounted [`SearchFeature`], if built for this shell session.
    #[must_use]
    pub fn active_search_feature() -> Option<Arc<SearchFeature>> {
        ACTIVE_SEARCH_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns the Layer 2 [`SpotlightProvider`] handle backed by `feat-search`.
    #[must_use]
    pub fn spotlight_provider() -> Option<Arc<dyn SpotlightProvider>> {
        active_search_feature().map(|f| f as Arc<dyn SpotlightProvider>)
    }

    /// Executes a cancellable Layer 2 Spotlight query through the mounted `feat-search` provider.
    #[must_use]
    pub fn query_spotlight(req: &SpotlightQuery, cancel: &AtomicU64) -> Vec<SpotlightHit> {
        let Some(provider) = spotlight_provider() else {
            return Vec::new();
        };
        provider.query(req, cancel)
    }

    /// Returns the Layer 2 [`DirectorySearchService`] handle backed by `feat-search`.
    #[must_use]
    pub fn directory_search_service() -> Option<Arc<dyn DirectorySearchService>> {
        active_search_feature().map(|f| f as Arc<dyn DirectorySearchService>)
    }

    /// Builds the `shell-files` [`IndexSearchProvider`] adapter for instant NanoFiles search.
    #[must_use]
    pub fn files_index_search_provider(
        runtime: &ShellRuntime,
    ) -> Option<Arc<dyn IndexSearchProvider>> {
        let adapter = NanoFilesSearchAdapter::new(
            runtime.search_engine_slot(),
            runtime.search_accelerate_files_flag(),
        );
        Some(Arc::new(adapter))
    }

    /// Tears down the mounted [`SearchFeature`] and releases cached static slots without
    /// requiring a [`ShellRuntime`] reference (safe for headless or early-exit teardown).
    pub fn shutdown_search_slots() {
        if let Some(feature) = ACTIVE_SEARCH_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            feature.shutdown();
        }
        ACTIVE_SEARCH_HOST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
    }

    /// Tears down the mounted [`SearchFeature`], releases cached static handles, and stops the
    /// runtime-owned `SearchEngine`.
    pub fn shutdown_search(runtime: &ShellRuntime) {
        shutdown_search_slots();
        runtime.shutdown_search_engine();
    }

    /// Opens or focuses NanoSearch (dispatching out-of-process when configured, else in-process).
    pub fn open_search_window(initial_query: Option<String>) {
        if super::try_launch_search_external(&initial_query) {
            return;
        }
        if let Some(host) = active_search_host() {
            host.open_window(initial_query);
        }
    }

    fn wire_legacy_runtime_hooks(runtime: &Arc<ShellRuntime>, host: &SearchHostHandle) {
        let h_open = host.clone();
        runtime.register_open_search_cb(Arc::new(move |initial_query| {
            if super::try_launch_search_external(&initial_query) {
                return;
            }
            h_open.open_window(initial_query);
        }));

        let h_prefs = host.clone();
        runtime.register_search_prefs_sync_cb(Arc::new(move |prefs| {
            h_prefs.apply_preferences(prefs);
        }));

        let h_app = host.clone();
        runtime.register_search_appearance_sync_cb(Arc::new(move |dark, rt_flag, locale| {
            h_app.sync_appearance(dark, rt_flag, locale);
        }));

        let h_ready = host.clone();
        runtime.register_search_ready_cb(Arc::new(move || {
            h_ready.on_engine_ready();
        }));
    }

    #[cfg(feature = "dev-tooling")]
    pub use feat_search::host::{SEARCH_SCENES, SearchSceneEntry, apply_initial_search_scene};
}

#[cfg(feature = "feat-search")]
pub use enabled::{
    ShellRuntimeSearchBridge, active_search_feature, active_search_host, build_search_window,
    directory_search_service, files_index_search_provider, open_search_window, query_spotlight,
    register_search_feature, shutdown_search, shutdown_search_slots, spotlight_provider,
    start_indexing,
};

#[cfg(all(feature = "feat-search", feature = "dev-tooling"))]
pub use enabled::{SEARCH_SCENES, SearchSceneEntry, apply_initial_search_scene};

#[cfg(not(feature = "feat-search"))]
mod disabled {
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    use nano_shell_api::{
        DirectorySearchService, SpotlightHit, SpotlightProvider, SpotlightQuery,
    };
    use rune::AnyWindowSpec;
    use shell_files::fs_listing::IndexSearchProvider;

    use crate::state::ShellRuntime;

    /// Registers out-of-process NanoSearch dispatch when `feat-search` is compiled out.
    #[must_use]
    pub fn build_search_window(
        runtime: &Arc<ShellRuntime>,
        _visible: bool,
    ) -> Option<AnyWindowSpec> {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        runtime.register_open_search_cb(Arc::new(open_search_window));
        None
    }

    /// Launches out-of-process NanoSearch when available.
    pub fn open_search_window(initial_query: Option<String>) {
        let _ = super::try_launch_search_external(&initial_query);
    }

    /// No-op indexing entry point when `feat-search` is compiled out.
    pub fn start_indexing(_runtime: &ShellRuntime) {}

    /// Returns `None` when `feat-search` is compiled out so Spotlight skips file index hits.
    #[must_use]
    pub fn spotlight_provider() -> Option<Arc<dyn SpotlightProvider>> {
        None
    }

    /// Returns an empty hit list when `feat-search` is compiled out.
    #[must_use]
    pub fn query_spotlight(_req: &SpotlightQuery, _cancel: &AtomicU64) -> Vec<SpotlightHit> {
        Vec::new()
    }

    /// Returns `None` when `feat-search` is compiled out so NanoFiles uses local enumeration.
    #[must_use]
    pub fn files_index_search_provider(
        _runtime: &ShellRuntime,
    ) -> Option<Arc<dyn IndexSearchProvider>> {
        None
    }

    /// Returns `None` when `feat-search` is compiled out.
    #[must_use]
    pub fn directory_search_service() -> Option<Arc<dyn DirectorySearchService>> {
        None
    }

    /// No-op static slot teardown when `feat-search` is compiled out.
    pub fn shutdown_search_slots() {}

    /// No-op teardown when `feat-search` is compiled out.
    pub fn shutdown_search(_runtime: &ShellRuntime) {}
}

#[cfg(not(feature = "feat-search"))]
pub use disabled::{
    build_search_window, directory_search_service, files_index_search_provider,
    open_search_window, query_spotlight, shutdown_search, shutdown_search_slots,
    spotlight_provider, start_indexing,
};
