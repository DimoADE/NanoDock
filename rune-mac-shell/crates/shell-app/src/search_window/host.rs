//! Standalone NanoSearch Rune `WindowSpec` host, background `SearchEngine` lifecycle,
//! async query dispatch, viewport hydration, and appearance synchronization.

use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use rune::{AnyWindowSpec, AppHandle, AppSpec, WindowSpec};
use shell_search::service::{SearchEngine, SearchQueryRequest};
use shell_ui::search::{
    NANOSEARCH_DEFAULT_HEIGHT_DIP, NANOSEARCH_DEFAULT_WIDTH_DIP, NanoSearchCallbacks,
    NanoSearchCategory, NanoSearchOption, NanoSearchSortColumn, NanoSearchState,
    handle_search_key_preview, nanosearch_view,
};
use shell_ui::settings_window::PAGE_SEARCH_GENERAL;

use crate::app::bootstrap::extract_win32_hwnd;
use crate::app::standalone;
use crate::state::ShellRuntime;

use super::actions::{
    copy_result_path, install_or_start_service_elevated, load_quicklook_text, open_result_path,
    open_terminal_at, reveal_result_path, trash_result_path,
};
use super::adapter::{
    build_engine_config, format_modified_label, map_category, map_hits_to_rows, map_sort_column,
    map_tier,
};
use super::scenes::SCENES;

const MAX_UI_QUERY_RESULTS: usize = 2_000;

type CachedRows = Arc<Mutex<Vec<(u32, PathBuf, bool)>>>;
type SharedEngine = Arc<OnceLock<Arc<SearchEngine>>>;

#[derive(Clone)]
struct LiveQueryParams {
    query: String,
    category: NanoSearchCategory,
    match_case: bool,
    match_path: bool,
    use_regex: bool,
    sort_by: NanoSearchSortColumn,
    sort_asc: bool,
}

impl Default for LiveQueryParams {
    fn default() -> Self {
        Self {
            query: String::new(),
            category: NanoSearchCategory::All,
            match_case: false,
            match_path: false,
            use_regex: false,
            sort_by: NanoSearchSortColumn::Relevance,
            sort_asc: false,
        }
    }
}

/// Snapshot loading runs on the joined post-frame bootstrap worker.
pub(crate) fn start_indexing(runtime: &ShellRuntime) {
    let engine = runtime.search_engine.get_or_init(|| {
        SearchEngine::new(build_engine_config(&runtime.search_preferences(), runtime.is_headless))
    });
    let prefs = runtime.search_preferences();
    engine.update_config(build_engine_config(&prefs, runtime.is_headless));
    if prefs.enabled && !runtime.is_headless {
        engine.start_background_indexing();
    }
    if let Some(ready) = OnceLock::get(&runtime.search_ready_cb) {
        ready();
    }
}

pub fn window_spec(runtime: &Arc<ShellRuntime>, visible: bool) -> AnyWindowSpec {
    let prefs = runtime.search_preferences();
    let engine = Arc::clone(&runtime.search_engine);
    if runtime.is_headless {
        start_indexing(runtime);
    }

    let logical = (NANOSEARCH_DEFAULT_WIDTH_DIP, NANOSEARCH_DEFAULT_HEIGHT_DIP);
    let spec = AppSpec {
        scenes: SCENES,
        ..AppSpec::new("NanoSearch", logical, NanoSearchState::default, nanosearch_view)
    };
    let opts = standalone::options(runtime, logical, (720.0, 480.0), visible, 0);

    let tracked_hwnd = Arc::new(AtomicIsize::new(0));
    let query_params = Arc::new(Mutex::new(LiveQueryParams {
        match_case: prefs.match_case_default,
        match_path: prefs.match_path_default,
        ..LiveQueryParams::default()
    }));
    let cached_rows: CachedRows = Arc::new(Mutex::new(Vec::new()));

    let mut app = standalone::app(spec)
        .init({
            let rt = Arc::clone(runtime);
            let p = prefs.clone();
            move || NanoSearchState {
                dark: rt.effective_dark_theme(),
                reduce_transparency: rt.effective_reduce_transparency(),
                locale: rt.locale(),
                dpi_scale: rt.current_layout().scale as f32,
                match_case: p.match_case_default,
                match_path: p.match_path_default,
                compact_rows: p.compact_rows,
                inspector_open: p.show_preview_pane,
                ..NanoSearchState::default()
            }
        })
        .on_key_capture(handle_search_key_preview);

    let handle = app.handle();
    let _ = runtime.search_window.set(handle.clone());

    let callbacks = build_callbacks(
        runtime,
        &engine,
        &handle,
        &tracked_hwnd,
        &query_params,
        &cached_rows,
    );
    handle.update(move |st, _| {
        st.callbacks = callbacks;
    });

    register_runtime_hooks(runtime, &engine, &handle, &query_params, &cached_rows);

    let rt_ready = Arc::downgrade(runtime);
    let hwnd_ready = Arc::clone(&tracked_hwnd);
    let h_ready = handle.clone();
    let qp_ready = Arc::clone(&query_params);
    let rows_ready = Arc::clone(&cached_rows);
    let _ = runtime.search_ready_cb.set(Arc::new(move || {
        if hwnd_ready.load(Ordering::Acquire) != 0
            && let Some(rt) = rt_ready.upgrade()
        {
            sync_status_and_requery(&rt, &rt.search_engine, &h_ready, &qp_ready, &rows_ready);
        }
    }));

    if !runtime.is_headless {
        let rt_open = Arc::clone(runtime);
        let rt_closed = Arc::clone(runtime);
        let eng_open = Arc::clone(&engine);
        let h_open = handle.clone();
        let hwnd_open = Arc::clone(&tracked_hwnd);
        let hwnd_closed = Arc::clone(&tracked_hwnd);
        let qp_open = Arc::clone(&query_params);
        let rows_open = Arc::clone(&cached_rows);

        app = app
            .windowless()
            .release_gpu_when_closed()
            .on_window(move |window| {
                if let Some(hwnd) = extract_win32_hwnd(window) {
                    let prev = hwnd_open.swap(hwnd, Ordering::AcqRel);
                    if prev != 0 && prev != hwnd {
                        shell_win32::unregister_own_app_window(prev);
                    }
                    standalone::prepare_window(hwnd);
                    shell_win32::register_own_app_window(
                        hwnd,
                        shell_win32::OwnAppWindowSpec::new(
                            shell_win32::OWN_APP_ID_SEARCH,
                            "NanoSearch",
                        ),
                    );
                    rt_open.request_tracker_refresh(false);
                    sync_status_and_requery(&rt_open, &eng_open, &h_open, &qp_open, &rows_open);
                }
            })
            .on_window_released(move |_| {
                let prev = hwnd_closed.swap(0, Ordering::AcqRel);
                if prev != 0 {
                    shell_win32::unregister_own_app_window(prev);
                    rt_closed.request_tracker_refresh(false);
                }
            });
    }

    WindowSpec::from_app("search", app).options(opts).boxed()
}

fn register_runtime_hooks(
    runtime: &Arc<ShellRuntime>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
) {
    let rt_open = Arc::downgrade(runtime);
    let eng_open = Arc::clone(engine);
    let h_open = handle.clone();
    let qp_open = Arc::clone(query_params);
    let rows_open = Arc::clone(cached_rows);
    let _ = runtime.open_search_cb.set(Arc::new(move |initial_query| {
        let Some(rt) = rt_open.upgrade() else {
            return;
        };
        if let Some(q) = initial_query {
            qp_open.lock().unwrap_or_else(|e| e.into_inner()).query = q.clone();
            let q_ui = q;
            h_open.update(move |st, _| {
                st.set_query(&q_ui);
                st.dismiss_popups();
            });
        }
        let dark = rt.effective_dark_theme();
        let rt_flag = rt.effective_reduce_transparency();
        let locale = rt.locale();
        let prefs = rt.search_preferences();
        h_open.update(move |st, _| {
            st.dark = dark;
            st.reduce_transparency = rt_flag;
            st.locale = locale;
            st.compact_rows = prefs.compact_rows;
            st.active = true;
        });
        h_open.open();
        h_open.show();
        h_open.focus();
        sync_status_and_requery(&rt, &eng_open, &h_open, &qp_open, &rows_open);
    }));

    let eng_prefs = Arc::clone(engine);
    let h_prefs = handle.clone();
    let is_headless = runtime.is_headless;
    let _ = runtime.search_prefs_sync_cb.set(Arc::new(move |prefs| {
        if let Some(engine) = OnceLock::get(&eng_prefs) {
            engine.update_config(build_engine_config(prefs, is_headless));
            if prefs.enabled && !is_headless {
                engine.start_background_indexing();
            }
        }
        let compact = prefs.compact_rows;
        let show_preview = prefs.show_preview_pane;
        h_prefs.update(move |st, _| {
            st.compact_rows = compact;
            st.inspector_open = show_preview;
        });
    }));

    let h_app = handle.clone();
    let _ = runtime
        .search_appearance_sync_cb
        .set(Arc::new(move |dark, rt_flag, locale| {
            h_app.update(move |st, _| {
                st.dark = dark;
                st.reduce_transparency = rt_flag;
                st.locale = locale;
            });
        }));
}

fn build_callbacks(
    runtime: &Arc<ShellRuntime>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    tracked_hwnd: &Arc<AtomicIsize>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
) -> NanoSearchCallbacks {
    let mut cbs = NanoSearchCallbacks {
        on_query_change: Some({
            let rt = Arc::clone(runtime);
            let eng = Arc::clone(engine);
            let h = handle.clone();
            let qp = Arc::clone(query_params);
            let rows = Arc::clone(cached_rows);
            Arc::new(move |q: &str| {
                qp.lock().unwrap_or_else(|e| e.into_inner()).query = q.to_owned();
                dispatch_async_query(&rt, &eng, &h, &qp, &rows);
            })
        }),
        on_toggle_option: Some({
            let rt = Arc::clone(runtime);
            let eng = Arc::clone(engine);
            let h = handle.clone();
            let qp = Arc::clone(query_params);
            let rows = Arc::clone(cached_rows);
            Arc::new(move |opt, enabled| {
                {
                    let mut g = qp.lock().unwrap_or_else(|e| e.into_inner());
                    match opt {
                        NanoSearchOption::MatchCase => g.match_case = enabled,
                        NanoSearchOption::MatchPath => g.match_path = enabled,
                        NanoSearchOption::UseRegex => g.use_regex = enabled,
                    }
                }
                dispatch_async_query(&rt, &eng, &h, &qp, &rows);
            })
        }),
        on_category_change: Some({
            let rt = Arc::clone(runtime);
            let eng = Arc::clone(engine);
            let h = handle.clone();
            let qp = Arc::clone(query_params);
            let rows = Arc::clone(cached_rows);
            Arc::new(move |cat| {
                qp.lock().unwrap_or_else(|e| e.into_inner()).category = cat;
                dispatch_async_query(&rt, &eng, &h, &qp, &rows);
            })
        }),
        on_sort_change: Some({
            let rt = Arc::clone(runtime);
            let eng = Arc::clone(engine);
            let h = handle.clone();
            let qp = Arc::clone(query_params);
            let rows = Arc::clone(cached_rows);
            Arc::new(move |col, asc| {
                {
                    let mut g = qp.lock().unwrap_or_else(|e| e.into_inner());
                    g.sort_by = col;
                    g.sort_asc = asc;
                }
                dispatch_async_query(&rt, &eng, &h, &qp, &rows);
            })
        }),
        ..NanoSearchCallbacks::default()
    };

    bind_row_action_callbacks(&mut cbs, runtime, engine, handle, query_params, cached_rows);
    bind_window_and_service_callbacks(
        &mut cbs,
        runtime,
        engine,
        handle,
        tracked_hwnd,
        query_params,
        cached_rows,
    );
    cbs
}

fn bind_row_action_callbacks(
    cbs: &mut NanoSearchCallbacks,
    runtime: &Arc<ShellRuntime>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
) {
    cbs.on_select_row = Some({
        let h = handle.clone();
        let rows = Arc::clone(cached_rows);
        Arc::new(move |idx| {
            let entry = rows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(idx)
                .cloned();
            if let Some((node_id, path, is_dir)) = entry {
                let h_ui = h.clone();
                crate::os_services::thread_pool::submit_mta(move || {
                    let preview = load_quicklook_text(&path, is_dir);
                    h_ui.update(move |st, _| {
                        if st.selected_row().is_some_and(|r| r.node_id == node_id) {
                            st.quicklook_preview_text = preview;
                        }
                    });
                });
            }
        })
    });

    cbs.on_quicklook_toggle = Some({
        let h = handle.clone();
        let rows = Arc::clone(cached_rows);
        Arc::new(move |open| {
            if !open {
                return;
            }
            let h_read = h.clone();
            let rows_ql = Arc::clone(&rows);
            h.update(move |st, _| {
                st.quicklook_preview_text = None;
                let Some(idx) = st.selected_index else {
                    return;
                };
                let entry = rows_ql
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(idx)
                    .cloned();
                if let Some((node_id, path, is_dir)) = entry {
                    let h_ui = h_read.clone();
                    crate::os_services::thread_pool::submit_mta(move || {
                        let preview = load_quicklook_text(&path, is_dir);
                        h_ui.update(move |st, _| {
                            if st.selected_row().is_some_and(|r| r.node_id == node_id) {
                                st.quicklook_preview_text = preview;
                            }
                        });
                    });
                }
            });
        })
    });

    cbs.on_open_row = Some({
        let rt = Arc::clone(runtime);
        let eng = Arc::clone(engine);
        let h = handle.clone();
        let rows = Arc::clone(cached_rows);
        Arc::new(move |idx| {
            let entry = rows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(idx)
                .cloned();
            if let Some((_, path, is_dir)) = entry
                && let Some(engine) = OnceLock::get(&eng)
            {
                open_result_path(&rt, engine, path, is_dir);
                if rt.search_preferences().close_on_open {
                    h.hide();
                }
            }
        })
    });

    cbs.on_reveal_row = Some({
        let rt = Arc::clone(runtime);
        let rows = Arc::clone(cached_rows);
        Arc::new(move |idx| {
            let entry = rows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(idx)
                .cloned();
            if let Some((_, path, is_dir)) = entry {
                reveal_result_path(&rt, path, is_dir);
            }
        })
    });

    cbs.on_copy_path = Some({
        let rows = Arc::clone(cached_rows);
        Arc::new(move |idx| {
            let entry = rows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(idx)
                .cloned();
            if let Some((_, path, _)) = entry {
                copy_result_path(&path.to_string_lossy());
            }
        })
    });

    cbs.on_open_terminal = Some({
        let rows = Arc::clone(cached_rows);
        Arc::new(move |idx| {
            let entry = rows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(idx)
                .cloned();
            if let Some((_, path, is_dir)) = entry {
                open_terminal_at(&path, is_dir);
            }
        })
    });

    cbs.on_trash_row = Some({
        let rt = Arc::clone(runtime);
        let eng = Arc::clone(engine);
        let h = handle.clone();
        let qp = Arc::clone(query_params);
        let rows = Arc::clone(cached_rows);
        Arc::new(move |idx| {
            let entry = rows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(idx)
                .cloned();
            if let Some((_, path, _)) = entry {
                let rt_c = Arc::clone(&rt);
                let eng_c = Arc::clone(&eng);
                let h_c = h.clone();
                let qp_c = Arc::clone(&qp);
                let rows_c = Arc::clone(&rows);
                trash_result_path(path, move |ok| {
                    if ok {
                        dispatch_async_query(&rt_c, &eng_c, &h_c, &qp_c, &rows_c);
                    }
                });
            }
        })
    });
}

#[allow(clippy::too_many_arguments)]
fn bind_window_and_service_callbacks(
    cbs: &mut NanoSearchCallbacks,
    runtime: &Arc<ShellRuntime>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    tracked_hwnd: &Arc<AtomicIsize>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
) {

    cbs.on_request_viewport_hydrate = Some({
        let rt = Arc::clone(runtime);
        let eng = Arc::clone(engine);
        let h = handle.clone();
        let rows = Arc::clone(cached_rows);
        Arc::new(move |start, end| {
            let node_ids: Vec<u32> = {
                let guard = rows.lock().unwrap_or_else(|e| e.into_inner());
                let clamped_end = end.min(guard.len());
                if start >= clamped_end {
                    return;
                }
                guard[start..clamped_end].iter().map(|(id, _, _)| *id).collect()
            };
            let eng_c = Arc::clone(&eng);
            let h_c = h.clone();
            let locale = rt.locale();
            crate::os_services::thread_pool::submit_mta(move || {
                let Some(engine) = OnceLock::get(&eng_c) else { return };
                let hydrated = engine.hydrate_paths(&node_ids);
                if hydrated.is_empty() {
                    return;
                }
                h_c.update(move |st, _| {
                    for (nid, size, mtime) in hydrated {
                        if let Some(row) = st.rows.iter_mut().find(|r| r.node_id == nid) {
                            if size.is_some() {
                                row.size_bytes = size;
                            }
                            if mtime.is_some() {
                                row.modified_label = format_modified_label(mtime, locale);
                            }
                        }
                    }
                });
            });
        })
    });

    cbs.on_open_settings = Some({
        let rt = Arc::clone(runtime);
        Arc::new(move || {
            rt.open_settings_page(PAGE_SEARCH_GENERAL);
        })
    });

    cbs.on_upgrade_service = Some({
        let rt = Arc::clone(runtime);
        let eng = Arc::clone(engine);
        let h = handle.clone();
        let qp = Arc::clone(query_params);
        let rows = Arc::clone(cached_rows);
        Arc::new(move || {
            let rt_c = Arc::clone(&rt);
            let eng_c = Arc::clone(&eng);
            let h_c = h.clone();
            let qp_c = Arc::clone(&qp);
            let rows_c = Arc::clone(&rows);
            crate::os_services::thread_pool::submit_mta(move || {
                if install_or_start_service_elevated().is_ok() {
                    if let Some(engine) = OnceLock::get(&eng_c) {
                        engine.rebuild_index();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    sync_status_and_requery(&rt_c, &eng_c, &h_c, &qp_c, &rows_c);
                    rt_c.refresh_settings_window();
                }
            });
        })
    });

    cbs.on_window_close = Some({
        let h = handle.clone();
        Arc::new(move || {
            h.hide();
        })
    });

    cbs.on_window_minimize = Some({
        let hwnd = Arc::clone(tracked_hwnd);
        Arc::new(move || {
            let raw = hwnd.load(Ordering::Acquire);
            if raw != 0 {
                let _ = shell_win32::minimize_window(raw);
            }
        })
    });

    cbs.on_window_maximize = Some({
        let hwnd = Arc::clone(tracked_hwnd);
        Arc::new(move || {
            let raw = hwnd.load(Ordering::Acquire);
            if raw != 0 {
                let _ = shell_win32::maximize_window(raw);
            }
        })
    });
}

fn sync_status_and_requery(
    runtime: &Arc<ShellRuntime>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
) {
    let Some(ready) = OnceLock::get(engine) else { return };
    let status = ready.status();
    let tier = map_tier(status.tier);
    let volume_count = status.volume_count;
    let total_indexed = status.total_entries;
    let memory_mb = status.indexed_bytes_estimate as f32 / (1024.0 * 1024.0);
    let is_scanning = status.is_scanning;
    handle.update(move |st, _| {
        st.tier = tier;
        st.volume_count = volume_count;
        st.total_indexed = total_indexed;
        st.memory_mb = memory_mb;
        st.is_scanning = is_scanning;
    });
    dispatch_async_query(runtime, engine, handle, query_params, cached_rows);
}

fn dispatch_async_query(
    runtime: &Arc<ShellRuntime>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
) {
    let params = query_params.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let show_hidden = runtime.search_preferences().show_hidden_files;
    let locale = runtime.locale();
    let Some(eng) = OnceLock::get(engine).cloned() else { return };
    let h = handle.clone();
    let rows_slot = Arc::clone(cached_rows);

    crate::os_services::thread_pool::submit_mta(move || {
        let req = SearchQueryRequest {
            query: params.query,
            category: map_category(params.category),
            match_case: params.match_case,
            match_path: params.match_path,
            use_regex: params.use_regex,
            show_hidden,
            sort_by: map_sort_column(params.sort_by),
            sort_asc: params.sort_asc,
            limit: MAX_UI_QUERY_RESULTS,
            timeout_ms: None,
            parent_filter: None,
            max_depth: None,
        };
        let resp = eng.query(&req);
        let status = eng.status();
        let ui_rows = map_hits_to_rows(&resp.hits, locale);
        let shadow: Vec<(u32, PathBuf, bool)> = resp
            .hits
            .iter()
            .map(|hit| (hit.node_id, hit.full_path.clone(), hit.is_dir))
            .collect();
        *rows_slot.lock().unwrap_or_else(|e| e.into_inner()) = shadow;

        let total_matched = resp.total_matched;
        let elapsed_ms = resp.elapsed_us as f32 / 1000.0;
        let tier = map_tier(status.tier);
        let volume_count = status.volume_count;
        let total_indexed = status.total_entries;
        let memory_mb = status.indexed_bytes_estimate as f32 / (1024.0 * 1024.0);
        let is_scanning = status.is_scanning;

        h.update(move |st, _| {
            st.rows = ui_rows;
            st.total_matched = total_matched;
            st.elapsed_ms = elapsed_ms;
            st.tier = tier;
            st.volume_count = volume_count;
            st.total_indexed = total_indexed;
            st.memory_mb = memory_mb;
            st.is_scanning = is_scanning;
            st.selected_index = (!st.rows.is_empty()).then_some(0);
            st.quicklook_preview_text = None;
        });
    });
}
