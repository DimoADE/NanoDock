//! Standalone NanoSearch Rune `WindowSpec` host, background `SearchEngine` lifecycle,
//! async query dispatch, viewport hydration, and appearance synchronization.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use nano_config::NanoSearchPreferences;
use nano_i18n::UiLocale;
use rune::{AnyWindowSpec, App, AppHandle, AppSpec, WindowSpec};
use shell_search::service::SearchEngine;

use crate::ui::{
    NANOSEARCH_DEFAULT_HEIGHT_DIP, NANOSEARCH_DEFAULT_WIDTH_DIP, NanoSearchCallbacks,
    NanoSearchOption, NanoSearchState, SearchContextAction, handle_search_key_preview,
    nanosearch_view,
};

use super::actions::{
    copy_result_path, install_or_start_service_elevated, load_quicklook_text, open_result_path,
    open_terminal_at, reveal_result_path, trash_result_path,
};
use super::adapter::{NanoFilesSearchAdapter, build_engine_config};
use super::bridge::{SearchHostBridge, extract_win32_hwnd, submit_mta};
use super::query::{
    CachedRows, CachedRowsSnapshot, LiveQueryParams, QueryCoordinator, SharedEngine,
    dispatch_async_query, dispatch_load_more_page, request_viewport_hydrate,
    sync_status_and_requery,
};
#[cfg(any(test, feature = "dev-tooling"))]
use super::scenes::SEARCH_SCENES;

const INDEX_CHANGE_COALESCE_MS: u64 = 120;

#[derive(Clone, PartialEq, Eq)]
struct IndexPrefsFingerprint {
    enabled: bool,
    prefer_ntfs_service: bool,
    index_removable_ntfs: bool,
    match_pinyin_initials: bool,
    excluded_volumes: Vec<String>,
    excluded_patterns: Vec<String>,
    fallback_roots: Vec<String>,
}

impl IndexPrefsFingerprint {
    fn from_prefs(p: &NanoSearchPreferences) -> Self {
        Self {
            enabled: p.enabled,
            prefer_ntfs_service: p.prefer_ntfs_service,
            index_removable_ntfs: p.index_removable_ntfs,
            match_pinyin_initials: p.match_pinyin_initials,
            excluded_volumes: p.excluded_volumes.clone(),
            excluded_patterns: p.excluded_patterns.clone(),
            fallback_roots: p.fallback_roots.clone(),
        }
    }
}

struct SearchHostInner {
    bridge: Arc<dyn SearchHostBridge>,
    engine: SharedEngine,
    accelerate_files: Arc<AtomicBool>,
    handle: AppHandle<NanoSearchState>,
    tracked_hwnd: Arc<AtomicIsize>,
    query_params: Arc<Mutex<LiveQueryParams>>,
    cached_rows: CachedRows,
    coord: Arc<QueryCoordinator>,
    last_index_fp: Mutex<IndexPrefsFingerprint>,
}

/// Cloneable thread-safe controller handle for a mounted NanoSearch window and its `SearchEngine`.
#[derive(Clone)]
pub struct SearchHostHandle {
    inner: Arc<SearchHostInner>,
}

impl SearchHostHandle {
    /// Returns the underlying host bridge.
    #[must_use]
    pub fn bridge(&self) -> &Arc<dyn SearchHostBridge> {
        &self.inner.bridge
    }

    /// Returns the shared `OnceLock` engine slot.
    #[must_use]
    pub fn engine_slot(&self) -> SharedEngine {
        Arc::clone(&self.inner.engine)
    }

    /// Returns the live [`SearchEngine`] once initialized.
    #[must_use]
    pub fn engine(&self) -> Option<Arc<SearchEngine>> {
        OnceLock::get(&self.inner.engine).cloned()
    }

    /// Returns the shared atomic flag controlling NanoFiles instant search acceleration.
    #[must_use]
    pub fn accelerate_files_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.inner.accelerate_files)
    }

    /// Constructs a [`NanoFilesSearchAdapter`] backed by this host's engine and toggle flag.
    #[must_use]
    pub fn files_search_adapter(&self) -> NanoFilesSearchAdapter {
        NanoFilesSearchAdapter::new(self.engine_slot(), self.accelerate_files_flag())
    }

    /// Returns a clone of the Rune [`AppHandle`] backing the standalone `"search"` window.
    #[must_use]
    pub fn window_handle(&self) -> AppHandle<NanoSearchState> {
        self.inner.handle.clone()
    }

    /// Returns `true` when the standalone NanoSearch window currently has a live Win32 HWND.
    #[must_use]
    pub fn is_window_open(&self) -> bool {
        let hwnd = self.inner.tracked_hwnd.load(Ordering::Acquire);
        hwnd != 0 && shell_win32::is_live_window(hwnd)
    }

    /// Initializes the `SearchEngine` (if needed), binds change coalescing, and starts background
    /// indexing (skipped in headless mode after initial snapshot load).
    pub fn start_indexing(&self) {
        let prefs = self.inner.bridge.search_preferences();
        let is_headless = self.inner.bridge.is_headless();
        if !prefs.enabled && !is_headless {
            return;
        }
        let engine = Arc::clone(self.inner.engine.get_or_init(|| {
            SearchEngine::new(build_engine_config(&prefs, is_headless))
        }));
        self.bind_engine_change_notifier(&engine);
        engine.update_config(build_engine_config(&prefs, is_headless));
        if !is_headless {
            engine.start_background_indexing();
        }
        self.inner.bridge.notify_search_ready();
        self.on_engine_ready();
    }

    /// Lazily starts background indexing on an MTA worker when not yet initialized.
    pub fn ensure_indexing_started(&self) {
        if OnceLock::get(&self.inner.engine).is_none()
            && (self.inner.bridge.search_preferences().enabled || self.inner.bridge.is_headless())
        {
            let host = self.clone();
            submit_mta(&self.inner.bridge, move || {
                host.start_indexing();
            });
        }
    }

    /// Opens or focuses the standalone NanoSearch window with an optional pre-filled query.
    pub fn open_window(&self, initial_query: Option<String>) {
        if let Some(q) = initial_query {
            self.inner
                .query_params
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .set_query(q.clone());
            self.inner.handle.update(move |st, _| {
                st.set_query(&q);
                st.dismiss_popups();
            });
        }
        let dark = self.inner.bridge.effective_dark_theme();
        let rt_flag = self.inner.bridge.effective_reduce_transparency();
        let locale = self.inner.bridge.locale();
        let prefs = self.inner.bridge.search_preferences();
        self.inner.handle.update(move |st, _| {
            st.dark = dark;
            st.reduce_transparency = rt_flag;
            st.locale = locale;
            st.compact_rows = prefs.compact_rows;
            st.active = true;
        });
        let hwnd = self.inner.tracked_hwnd.load(Ordering::Acquire);
        self.inner.bridge.present_window(&self.inner.handle, hwnd);
        self.ensure_indexing_started();
        self.sync_status_and_requery();
    }

    /// Hides the standalone NanoSearch window without tearing down the background index.
    pub fn hide_window(&self) {
        self.inner.handle.hide();
    }

    /// Toggles standalone NanoSearch window visibility.
    pub fn toggle_window(&self, initial_query: Option<String>) {
        if self.is_window_open() {
            self.hide_window();
        } else {
            self.open_window(initial_query);
        }
    }

    /// Applies updated [`NanoSearchPreferences`] to the acceleration flag, live engine, and UI.
    pub fn apply_preferences(&self, prefs: &NanoSearchPreferences) {
        self.inner.accelerate_files.store(
            prefs.enabled && prefs.accelerate_nanofiles_search,
            Ordering::Release,
        );
        let is_headless = self.inner.bridge.is_headless();
        let next_fp = IndexPrefsFingerprint::from_prefs(prefs);
        let index_changed = {
            let mut guard = self
                .inner
                .last_index_fp
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let changed = *guard != next_fp;
            *guard = next_fp;
            changed
        };
        if let Some(engine) = OnceLock::get(&self.inner.engine) {
            engine.update_config(build_engine_config(prefs, is_headless));
            if prefs.enabled && !is_headless {
                if index_changed {
                    engine.rebuild_index();
                } else {
                    engine.start_background_indexing();
                }
            } else {
                engine.stop_background_indexing();
            }
        } else if prefs.enabled && !is_headless {
            let host = self.clone();
            submit_mta(&self.inner.bridge, move || {
                host.start_indexing();
            });
        }
        let compact = prefs.compact_rows;
        let show_preview = prefs.show_preview_pane;
        self.inner.handle.update(move |st, _| {
            st.compact_rows = compact;
            st.inspector_open = show_preview;
        });
    }

    /// Synchronizes global appearance (`dark`, `reduce_transparency`, `locale`) into the window.
    pub fn sync_appearance(&self, dark: bool, reduce_transparency: bool, locale: UiLocale) {
        self.inner.handle.update(move |st, _| {
            st.dark = dark;
            st.reduce_transparency = reduce_transparency;
            st.locale = locale;
        });
    }

    /// Refreshes index status & active query results when the window is currently mounted.
    pub fn on_engine_ready(&self) {
        if self.inner.tracked_hwnd.load(Ordering::Acquire) != 0 {
            self.sync_status_and_requery();
        }
    }

    /// Forces a clean index rebuild on the live `SearchEngine` when initialized.
    pub fn rebuild_index(&self) {
        if let Some(engine) = OnceLock::get(&self.inner.engine) {
            engine.rebuild_index();
        }
    }

    /// Clears persisted frecency scores and on-disk index snapshots.
    pub fn clear_frecency_and_snapshot(&self) {
        if let Some(engine) = OnceLock::get(&self.inner.engine) {
            engine.clear_frecency_and_snapshot();
        }
    }

    /// Orderly teardown: stops background indexing workers, flushes snapshot & frecency, and
    /// releases transient UI caches.
    pub fn shutdown(&self) {
        if let Some(engine) = OnceLock::get(&self.inner.engine) {
            engine.shutdown();
        }
        release_window_caches(
            &self.inner.handle,
            &self.inner.cached_rows,
            &self.inner.coord,
        );
        self.inner.handle.hide();
    }

    fn sync_status_and_requery(&self) {
        sync_status_and_requery(
            &self.inner.bridge,
            &self.inner.engine,
            &self.inner.handle,
            &self.inner.query_params,
            &self.inner.cached_rows,
            &self.inner.coord,
        );
    }

    fn bind_engine_change_notifier(&self, engine: &SearchEngine) {
        let pending = Arc::new(AtomicBool::new(false));
        let host = self.clone();
        engine.set_on_change(move || {
            if pending.swap(true, Ordering::AcqRel) {
                return;
            }
            let flag = Arc::clone(&pending);
            let h = host.clone();
            let bridge = Arc::clone(&h.inner.bridge);
            submit_mta(&bridge, move || {
                std::thread::sleep(std::time::Duration::from_millis(INDEX_CHANGE_COALESCE_MS));
                flag.store(false, Ordering::Release);
                h.on_engine_ready();
            });
        });
    }
}

/// Builds the lazy standalone `"search"` Rune [`AnyWindowSpec`] and its decoupled
/// [`SearchHostHandle`].
pub fn build_search_window(
    bridge: Arc<dyn SearchHostBridge>,
    visible: bool,
) -> (AnyWindowSpec, SearchHostHandle) {
    let prefs = bridge.search_preferences();
    let engine = bridge
        .shared_engine_slot()
        .unwrap_or_else(|| Arc::new(OnceLock::new()));
    let accelerate_files = bridge.accelerate_files_flag().unwrap_or_else(|| {
        Arc::new(AtomicBool::new(
            prefs.enabled && prefs.accelerate_nanofiles_search,
        ))
    });

    let logical = (NANOSEARCH_DEFAULT_WIDTH_DIP, NANOSEARCH_DEFAULT_HEIGHT_DIP);
    let spec = build_app_spec(logical);
    let opts = bridge.window_options(logical, (720.0, 480.0), visible);

    let tracked_hwnd = Arc::new(AtomicIsize::new(0));
    let query_params = Arc::new(Mutex::new(LiveQueryParams {
        match_case: prefs.match_case_default,
        match_path: prefs.match_path_default,
        ..LiveQueryParams::default()
    }));
    let cached_rows: CachedRows = Arc::new(Mutex::new(CachedRowsSnapshot::default()));
    let coord = Arc::new(QueryCoordinator::default());

    let mut app = bridge
        .attach_compositor(App::new(spec))
        .init({
            let br = Arc::clone(&bridge);
            let p = prefs.clone();
            move || NanoSearchState {
                dark: br.effective_dark_theme(),
                reduce_transparency: br.effective_reduce_transparency(),
                locale: br.locale(),
                dpi_scale: br.dpi_scale(),
                match_case: p.match_case_default,
                match_path: p.match_path_default,
                compact_rows: p.compact_rows,
                inspector_open: p.show_preview_pane,
                ..NanoSearchState::default()
            }
        })
        .on_key_capture(handle_search_key_preview);

    let handle = app.handle();
    bridge.register_search_window(handle.clone());

    let host = SearchHostHandle {
        inner: Arc::new(SearchHostInner {
            bridge: Arc::clone(&bridge),
            engine: Arc::clone(&engine),
            accelerate_files,
            handle: handle.clone(),
            tracked_hwnd: Arc::clone(&tracked_hwnd),
            query_params: Arc::clone(&query_params),
            cached_rows: Arc::clone(&cached_rows),
            coord: Arc::clone(&coord),
            last_index_fp: Mutex::new(IndexPrefsFingerprint::from_prefs(&prefs)),
        }),
    };

    if bridge.is_headless() {
        host.start_indexing();
    } else if let Some(eng_now) = OnceLock::get(&engine) {
        host.bind_engine_change_notifier(eng_now);
    }

    let callbacks = build_callbacks(&host);
    handle.update(move |st, _| {
        st.callbacks = callbacks;
    });

    if !bridge.is_headless() {
        app = attach_live_window_lifecycle(app, &host);
    }

    let window_spec = WindowSpec::from_app("search", app).options(opts).boxed();
    (window_spec, host)
}

fn build_app_spec(logical: (f32, f32)) -> AppSpec<NanoSearchState> {
    #[cfg(any(test, feature = "dev-tooling"))]
    {
        AppSpec {
            scenes: SEARCH_SCENES,
            ..AppSpec::new(
                "NanoSearch",
                logical,
                NanoSearchState::default,
                nanosearch_view,
            )
        }
    }
    #[cfg(not(any(test, feature = "dev-tooling")))]
    {
        AppSpec::new(
            "NanoSearch",
            logical,
            NanoSearchState::default,
            nanosearch_view,
        )
    }
}

fn attach_live_window_lifecycle(
    app: App<NanoSearchState>,
    host: &SearchHostHandle,
) -> App<NanoSearchState> {
    let host_open = host.clone();
    let host_closed = host.clone();
    app.windowless()
        .release_gpu_when_closed()
        .on_window(move |window| {
            if let Some(hwnd) = extract_win32_hwnd(window) {
                let prev = host_open.inner.tracked_hwnd.swap(hwnd, Ordering::AcqRel);
                if prev != 0 && prev != hwnd {
                    shell_win32::unregister_own_app_window(prev);
                    host_open.inner.bridge.notify_own_app_closed(prev);
                }
                host_open.inner.bridge.prepare_window(hwnd);
                shell_win32::register_own_app_window(
                    hwnd,
                    shell_win32::OwnAppWindowSpec::new(
                        shell_win32::OWN_APP_ID_SEARCH,
                        "NanoSearch",
                    ),
                );
                host_open.inner.bridge.request_tracker_refresh(false);
                host_open.inner.bridge.notify_own_app_shown(hwnd);
                host_open.ensure_indexing_started();
                host_open.sync_status_and_requery();
            }
        })
        .on_window_released(move |_| {
            let prev = host_closed.inner.tracked_hwnd.swap(0, Ordering::AcqRel);
            if prev != 0 {
                shell_win32::unregister_own_app_window(prev);
                host_closed.inner.bridge.request_tracker_refresh(false);
                host_closed.inner.bridge.notify_own_app_closed(prev);
            }
            release_window_caches(
                &host_closed.inner.handle,
                &host_closed.inner.cached_rows,
                &host_closed.inner.coord,
            );
        })
}

fn release_window_caches(
    handle: &AppHandle<NanoSearchState>,
    cached_rows: &CachedRows,
    coord: &QueryCoordinator,
) {
    coord.next_seq();
    {
        let mut guard = cached_rows.lock().unwrap_or_else(PoisonError::into_inner);
        guard.rows.clear();
        guard.rows.shrink_to_fit();
    }
    handle.update(|st, _| {
        st.rows.clear();
        st.rows.shrink_to_fit();
        st.rows_version = st.rows_version.wrapping_add(1);
        st.selected_index = None;
        st.quicklook_preview_text = None;
        st.loading_more = false;
        st.dismiss_popups();
    });
}

fn build_callbacks(host: &SearchHostHandle) -> NanoSearchCallbacks {
    let mut cbs = NanoSearchCallbacks {
        on_query_change: Some({
            let h = host.clone();
            Arc::new(move |q: &str| {
                h.inner
                    .query_params
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_query(q.to_owned());
                dispatch_async_query(
                    &h.inner.bridge,
                    &h.inner.engine,
                    &h.inner.handle,
                    &h.inner.query_params,
                    &h.inner.cached_rows,
                    &h.inner.coord,
                );
            })
        }),
        on_toggle_option: Some({
            let h = host.clone();
            Arc::new(move |opt, enabled| {
                {
                    let mut g = h
                        .inner
                        .query_params
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    match opt {
                        NanoSearchOption::MatchCase => g.match_case = enabled,
                        NanoSearchOption::MatchPath => g.match_path = enabled,
                        NanoSearchOption::UseRegex => g.use_regex = enabled,
                    }
                }
                dispatch_async_query(
                    &h.inner.bridge,
                    &h.inner.engine,
                    &h.inner.handle,
                    &h.inner.query_params,
                    &h.inner.cached_rows,
                    &h.inner.coord,
                );
            })
        }),
        on_category_change: Some({
            let h = host.clone();
            Arc::new(move |cat| {
                h.inner
                    .query_params
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .category = cat;
                dispatch_async_query(
                    &h.inner.bridge,
                    &h.inner.engine,
                    &h.inner.handle,
                    &h.inner.query_params,
                    &h.inner.cached_rows,
                    &h.inner.coord,
                );
            })
        }),
        on_sort_change: Some({
            let h = host.clone();
            Arc::new(move |col, asc| {
                {
                    let mut g = h
                        .inner
                        .query_params
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    g.user_sort_override = true;
                    g.sort_by = col;
                    g.sort_asc = asc;
                }
                dispatch_async_query(
                    &h.inner.bridge,
                    &h.inner.engine,
                    &h.inner.handle,
                    &h.inner.query_params,
                    &h.inner.cached_rows,
                    &h.inner.coord,
                );
            })
        }),
        ..NanoSearchCallbacks::default()
    };

    bind_row_action_callbacks(&mut cbs, host);
    bind_window_and_service_callbacks(&mut cbs, host);
    cbs
}

fn bind_row_action_callbacks(cbs: &mut NanoSearchCallbacks, host: &SearchHostHandle) {
    bind_quicklook_callbacks(cbs, host);

    cbs.on_open_row = Some({
        let h = host.clone();
        Arc::new(move |idx| {
            let entry = h
                .inner
                .cached_rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(idx)
                .cloned();
            if let Some((_, path, is_dir)) = entry
                && let Some(engine) = OnceLock::get(&h.inner.engine)
            {
                open_result_path(&h.inner.bridge, engine, path, is_dir);
                if h.inner.bridge.search_preferences().close_on_open {
                    h.inner.handle.hide();
                }
            }
        })
    });

    cbs.on_reveal_row = Some({
        let h = host.clone();
        Arc::new(move |idx| {
            let entry = h
                .inner
                .cached_rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(idx)
                .cloned();
            if let Some((_, path, is_dir)) = entry {
                reveal_result_path(&h.inner.bridge, path, is_dir);
            }
        })
    });

    cbs.on_copy_path = Some({
        let h = host.clone();
        Arc::new(move |idx| {
            let entry = h
                .inner
                .cached_rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(idx)
                .cloned();
            if let Some((_, path, _)) = entry {
                copy_result_path(&path.to_string_lossy());
            }
        })
    });

    cbs.on_open_terminal = Some({
        let h = host.clone();
        Arc::new(move |idx| {
            let entry = h
                .inner
                .cached_rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(idx)
                .cloned();
            if let Some((_, path, is_dir)) = entry {
                open_terminal_at(&h.inner.bridge, &path, is_dir);
            }
        })
    });

    cbs.on_trash_row = Some({
        let h = host.clone();
        Arc::new(move |idx| {
            let entry = h
                .inner
                .cached_rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(idx)
                .cloned();
            if let Some((_, path, _)) = entry {
                let h_done = h.clone();
                trash_result_path(path, move |ok| {
                    if ok {
                        dispatch_async_query(
                            &h_done.inner.bridge,
                            &h_done.inner.engine,
                            &h_done.inner.handle,
                            &h_done.inner.query_params,
                            &h_done.inner.cached_rows,
                            &h_done.inner.coord,
                        );
                    }
                });
            }
        })
    });

    bind_context_action_callback(cbs, host);
}

fn spawn_quicklook_preview(host: &SearchHostHandle, idx: usize) {
    let entry = host
        .inner
        .cached_rows
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(idx)
        .cloned();
    if let Some((node_id, path, is_dir)) = entry {
        let h_ui = host.inner.handle.clone();
        submit_mta(&host.inner.bridge, move || {
            let preview = load_quicklook_text(&path, is_dir);
            h_ui.update(move |st, _| {
                if st.selected_row().is_some_and(|r| r.node_id == node_id) {
                    st.quicklook_preview_text = preview;
                }
            });
        });
    }
}

fn bind_quicklook_callbacks(cbs: &mut NanoSearchCallbacks, host: &SearchHostHandle) {
    cbs.on_select_row = Some({
        let h = host.clone();
        Arc::new(move |idx| spawn_quicklook_preview(&h, idx))
    });

    cbs.on_quicklook_toggle = Some({
        let h = host.clone();
        Arc::new(move |open| {
            if !open {
                return;
            }
            let h_ql = h.clone();
            h.inner.handle.update(move |st, _| {
                st.quicklook_preview_text = None;
                if let Some(idx) = st.selected_index {
                    spawn_quicklook_preview(&h_ql, idx);
                }
            });
        })
    });
}

fn bind_context_action_callback(cbs: &mut NanoSearchCallbacks, host: &SearchHostHandle) {
    cbs.on_context_action = Some({
        let h = host.clone();
        Arc::new(move |action, target| {
            let verified = h
                .inner
                .cached_rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .verify_context_target(&target);
            let Some((_, path, is_dir)) = verified else {
                shell_win32::log_warn(format!(
                    "[NanoSearch] dropped stale context-menu action {action:?} for {} (ver={})",
                    target.full_path, target.rows_version
                ));
                return;
            };
            match action {
                SearchContextAction::Open => {
                    if let Some(engine) = OnceLock::get(&h.inner.engine) {
                        open_result_path(&h.inner.bridge, engine, path, is_dir);
                        if h.inner.bridge.search_preferences().close_on_open {
                            h.inner.handle.hide();
                        }
                    }
                }
                SearchContextAction::Reveal => {
                    reveal_result_path(&h.inner.bridge, path, is_dir);
                }
                SearchContextAction::CopyPath => {
                    copy_result_path(&path.to_string_lossy());
                }
                SearchContextAction::OpenTerminal => {
                    open_terminal_at(&h.inner.bridge, &path, is_dir);
                }
                SearchContextAction::Trash => {
                    let h_done = h.clone();
                    trash_result_path(path, move |ok| {
                        if ok {
                            dispatch_async_query(
                                &h_done.inner.bridge,
                                &h_done.inner.engine,
                                &h_done.inner.handle,
                                &h_done.inner.query_params,
                                &h_done.inner.cached_rows,
                                &h_done.inner.coord,
                            );
                        }
                    });
                }
            }
        })
    });
}

fn bind_window_and_service_callbacks(cbs: &mut NanoSearchCallbacks, host: &SearchHostHandle) {
    cbs.on_request_viewport_hydrate = Some({
        let h = host.clone();
        Arc::new(move |start, end| {
            request_viewport_hydrate(
                &h.inner.bridge,
                &h.inner.engine,
                &h.inner.handle,
                &h.inner.cached_rows,
                &h.inner.coord,
                start,
                end,
            );
        })
    });

    cbs.on_load_more = Some({
        let h = host.clone();
        Arc::new(move || {
            dispatch_load_more_page(
                &h.inner.bridge,
                &h.inner.engine,
                &h.inner.handle,
                &h.inner.query_params,
                &h.inner.cached_rows,
                &h.inner.coord,
            );
        })
    });

    cbs.on_open_settings = Some({
        let h = host.clone();
        Arc::new(move || {
            h.inner.bridge.open_search_settings();
        })
    });

    cbs.on_upgrade_service = Some({
        let h = host.clone();
        Arc::new(move || {
            let h_svc = h.clone();
            submit_mta(&h.inner.bridge, move || {
                if install_or_start_service_elevated().is_ok() {
                    if let Some(engine) = OnceLock::get(&h_svc.inner.engine) {
                        engine.rebuild_index();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    h_svc.sync_status_and_requery();
                    h_svc.inner.bridge.refresh_settings_window();
                }
            });
        })
    });

    cbs.on_window_close = Some({
        let h = host.clone();
        Arc::new(move || {
            h.inner.handle.hide();
        })
    });

    cbs.on_window_minimize = Some({
        let hwnd = Arc::clone(&host.inner.tracked_hwnd);
        Arc::new(move || {
            let raw = hwnd.load(Ordering::Acquire);
            if raw != 0 {
                let _ = shell_win32::minimize_window(raw);
            }
        })
    });

    cbs.on_window_maximize = Some({
        let hwnd = Arc::clone(&host.inner.tracked_hwnd);
        Arc::new(move || {
            let raw = hwnd.load(Ordering::Acquire);
            if raw != 0 {
                let _ = shell_win32::maximize_window(raw);
            }
        })
    });
}
