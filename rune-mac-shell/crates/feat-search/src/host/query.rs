//! Async query coordination, generation guards, lazy pagination, and viewport metadata hydration
//! for the standalone NanoSearch window.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use rune::AppHandle;
use shell_search::service::{SearchEngine, SearchQueryRequest};

use crate::ui::{
    NanoSearchCategory, NanoSearchSortColumn, NanoSearchState, SearchContextMenuTarget,
};

use super::adapter::{
    format_modified_label, map_category, map_hits_to_rows, map_sort_column, map_tier,
};
use super::bridge::{SearchHostBridge, submit_mta};

pub(super) const INITIAL_UI_PAGE_SIZE: usize = 500;
pub(super) const LAZY_LOAD_PAGE_SIZE: usize = 500;
pub(super) const MAX_UI_LOADED_RESULTS: usize = 20_000;
pub(super) const INITIAL_HYDRATE_COUNT: usize = 96;

#[derive(Default)]
pub(super) struct CachedRowsSnapshot {
    pub(super) version: u64,
    pub(super) rows: Vec<(u32, PathBuf, bool)>,
}

impl CachedRowsSnapshot {
    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn get(&self, idx: usize) -> Option<&(u32, PathBuf, bool)> {
        self.rows.get(idx)
    }

    /// Returns the verified `(node_id, path, is_dir)` only when both `rows_version` and the
    /// row's identity `(node_id, full_path)` match `target` verbatim.
    pub(super) fn verify_context_target(
        &self,
        target: &SearchContextMenuTarget,
    ) -> Option<(u32, PathBuf, bool)> {
        if self.version != target.rows_version {
            return None;
        }
        let (node_id, path, is_dir) = self.rows.get(target.row_idx)?;
        if *node_id == target.node_id && path.to_string_lossy() == target.full_path {
            Some((*node_id, path.clone(), *is_dir))
        } else {
            None
        }
    }
}

pub(super) type CachedRows = Arc<Mutex<CachedRowsSnapshot>>;
pub(crate) type SharedEngine = Arc<OnceLock<Arc<SearchEngine>>>;

#[derive(Clone)]
pub(super) struct LiveQueryParams {
    pub(super) query: String,
    pub(super) category: NanoSearchCategory,
    pub(super) match_case: bool,
    pub(super) match_path: bool,
    pub(super) use_regex: bool,
    pub(super) sort_by: NanoSearchSortColumn,
    pub(super) sort_asc: bool,
    pub(super) user_sort_override: bool,
}

impl Default for LiveQueryParams {
    fn default() -> Self {
        Self {
            query: String::new(),
            category: NanoSearchCategory::All,
            match_case: false,
            match_path: false,
            use_regex: false,
            sort_by: NanoSearchSortColumn::Modified,
            sort_asc: false,
            user_sort_override: false,
        }
    }
}

impl LiveQueryParams {
    pub(super) fn set_query(&mut self, query: String) {
        self.query = query;
        if !self.user_sort_override {
            if self.query.trim().is_empty() {
                self.sort_by = NanoSearchSortColumn::Modified;
                self.sort_asc = false;
            } else {
                self.sort_by = NanoSearchSortColumn::Relevance;
                self.sort_asc = false;
            }
        }
    }
}

#[derive(Default)]
pub(super) struct QueryCoordinator {
    pub(super) dispatch_seq: AtomicU64,
    pub(super) loading_more: AtomicBool,
    pub(super) last_hydrated: Mutex<(u64, usize, usize)>,
}

impl QueryCoordinator {
    pub(super) fn next_seq(&self) -> u64 {
        self.loading_more.store(false, Ordering::Release);
        *self.last_hydrated.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0, 0);
        self.dispatch_seq.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(super) fn is_current(&self, seq: u64) -> bool {
        self.dispatch_seq.load(Ordering::Acquire) == seq
    }
}

pub(super) fn request_viewport_hydrate(
    bridge: &Arc<dyn SearchHostBridge>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    cached_rows: &CachedRows,
    coord: &Arc<QueryCoordinator>,
    start: usize,
    end: usize,
) {
    let seq = coord.dispatch_seq.load(Ordering::Acquire);
    let pairs: Vec<(usize, u32)> = {
        let guard = cached_rows.lock().unwrap_or_else(|e| e.into_inner());
        let clamped_end = end.min(guard.len());
        if start >= clamped_end {
            return;
        }
        {
            let mut last = coord.last_hydrated.lock().unwrap_or_else(|e| e.into_inner());
            if *last == (seq, start, clamped_end) {
                return;
            }
            *last = (seq, start, clamped_end);
        }
        guard.rows[start..clamped_end]
            .iter()
            .enumerate()
            .map(|(off, (id, _, _))| (start + off, *id))
            .collect()
    };
    let node_ids: Vec<u32> = pairs.iter().map(|(_, id)| *id).collect();
    let eng_c = Arc::clone(engine);
    let h_c = handle.clone();
    let coord_c = Arc::clone(coord);
    let locale = bridge.locale();
    submit_mta(bridge, move || {
        if !coord_c.is_current(seq) {
            return;
        }
        let Some(engine) = OnceLock::get(&eng_c) else {
            return;
        };
        let hydrated = engine.hydrate_paths(&node_ids);
        if hydrated.is_empty() || !coord_c.is_current(seq) {
            return;
        }
        let updates: Vec<(usize, u32, Option<u64>, Option<i64>)> = pairs
            .into_iter()
            .zip(hydrated)
            .filter_map(|((row_idx, expected_id), (nid, size, mtime))| {
                (expected_id == nid && (size.is_some() || mtime.is_some()))
                    .then_some((row_idx, nid, size, mtime))
            })
            .collect();
        if updates.is_empty() {
            return;
        }
        h_c.update(move |st, _| {
            if !coord_c.is_current(seq) {
                return;
            }
            for (row_idx, nid, size, mtime) in updates {
                if let Some(row) = st.rows.get_mut(row_idx).filter(|r| r.node_id == nid) {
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
}

pub(super) fn sync_status_and_requery(
    bridge: &Arc<dyn SearchHostBridge>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
    coord: &Arc<QueryCoordinator>,
) {
    let Some(ready) = OnceLock::get(engine) else {
        return;
    };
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
    dispatch_async_query(bridge, engine, handle, query_params, cached_rows, coord);
}

pub(super) fn dispatch_async_query(
    bridge: &Arc<dyn SearchHostBridge>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
    coord: &Arc<QueryCoordinator>,
) {
    let params = query_params.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let show_hidden = bridge.search_preferences().show_hidden_files;
    let locale = bridge.locale();
    let Some(eng) = OnceLock::get(engine).cloned() else {
        return;
    };
    let my_seq = coord.next_seq();
    let br_c = Arc::clone(bridge);
    let eng_slot = Arc::clone(engine);
    let h = handle.clone();
    let rows_slot = Arc::clone(cached_rows);
    let coord_c = Arc::clone(coord);

    submit_mta(bridge, move || {
        if !coord_c.is_current(my_seq) {
            return;
        }
        let req = SearchQueryRequest {
            query: params.query,
            category: map_category(params.category),
            match_case: params.match_case,
            match_path: params.match_path,
            use_regex: params.use_regex,
            fuzzy: true,
            show_hidden,
            sort_by: map_sort_column(params.sort_by),
            sort_asc: params.sort_asc,
            offset: 0,
            limit: INITIAL_UI_PAGE_SIZE,
            timeout_ms: None,
            parent_filter: None,
            max_depth: None,
        };
        let resp = eng.query(&req);
        if !coord_c.is_current(my_seq) {
            return;
        }
        let status = eng.status();
        let ui_rows = map_hits_to_rows(&resp.hits, locale);
        let initial_len = ui_rows.len();
        let needs_hydration = resp.needs_hydration;
        let shadow: Vec<(u32, PathBuf, bool)> = resp
            .hits
            .iter()
            .map(|hit| (hit.node_id, hit.full_path.clone(), hit.is_dir))
            .collect();
        let total_matched = resp.total_matched;
        let elapsed_ms = resp.elapsed_us as f32 / 1000.0;
        let tier = map_tier(status.tier);
        let volume_count = status.volume_count;
        let total_indexed = status.total_entries;
        let memory_mb = status.indexed_bytes_estimate as f32 / (1024.0 * 1024.0);
        let is_scanning = status.is_scanning;
        let sort_by = params.sort_by;
        let sort_asc = params.sort_asc;
        let coord_ui = Arc::clone(&coord_c);
        let rows_ui = Arc::clone(&rows_slot);

        // Update UI rows, rows_version, context-menu dismissal, and host shadow cache atomically
        // on the UI thread so context menu clicks can never race a fresher shadow snapshot.
        h.update(move |st, _| {
            if !coord_ui.is_current(my_seq) {
                return;
            }
            st.apply_refreshed_rows(ui_rows);
            let next_ver = st.rows_version;
            {
                let mut guard = rows_ui.lock().unwrap_or_else(|e| e.into_inner());
                guard.version = next_ver;
                guard.rows = shadow;
            }
            st.loading_more = false;
            st.total_matched = total_matched;
            st.elapsed_ms = elapsed_ms;
            st.sort_by = sort_by;
            st.sort_asc = sort_asc;
            st.tier = tier;
            st.volume_count = volume_count;
            st.total_indexed = total_indexed;
            st.memory_mb = memory_mb;
            st.is_scanning = is_scanning;
            st.quicklook_preview_text = None;
        });

        if needs_hydration && initial_len > 0 {
            request_viewport_hydrate(
                &br_c,
                &eng_slot,
                &h,
                &rows_slot,
                &coord_c,
                0,
                initial_len.min(INITIAL_HYDRATE_COUNT),
            );
        }
    });
}

pub(super) fn dispatch_load_more_page(
    bridge: &Arc<dyn SearchHostBridge>,
    engine: &SharedEngine,
    handle: &AppHandle<NanoSearchState>,
    query_params: &Arc<Mutex<LiveQueryParams>>,
    cached_rows: &CachedRows,
    coord: &Arc<QueryCoordinator>,
) {
    if coord.loading_more.swap(true, Ordering::AcqRel) {
        return;
    }
    let my_seq = coord.dispatch_seq.load(Ordering::Acquire);
    let offset = cached_rows.lock().unwrap_or_else(|e| e.into_inner()).len();
    if offset >= MAX_UI_LOADED_RESULTS {
        coord.loading_more.store(false, Ordering::Release);
        handle.update(|st, _| st.loading_more = false);
        return;
    }
    let params = query_params.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let show_hidden = bridge.search_preferences().show_hidden_files;
    let locale = bridge.locale();
    let Some(eng) = OnceLock::get(engine).cloned() else {
        coord.loading_more.store(false, Ordering::Release);
        handle.update(|st, _| st.loading_more = false);
        return;
    };
    let br_c = Arc::clone(bridge);
    let eng_slot = Arc::clone(engine);
    let h = handle.clone();
    let rows_slot = Arc::clone(cached_rows);
    let coord_c = Arc::clone(coord);

    submit_mta(bridge, move || {
        if !coord_c.is_current(my_seq) {
            return;
        }
        let limit = LAZY_LOAD_PAGE_SIZE.min(MAX_UI_LOADED_RESULTS.saturating_sub(offset));
        let req = SearchQueryRequest {
            query: params.query,
            category: map_category(params.category),
            match_case: params.match_case,
            match_path: params.match_path,
            use_regex: params.use_regex,
            fuzzy: true,
            show_hidden,
            sort_by: map_sort_column(params.sort_by),
            sort_asc: params.sort_asc,
            offset,
            limit,
            timeout_ms: None,
            parent_filter: None,
            max_depth: None,
        };
        let resp = eng.query(&req);
        if !coord_c.is_current(my_seq) {
            return;
        }
        let next_rows = map_hits_to_rows(&resp.hits, locale);
        let added_len = next_rows.len();
        let needs_hydration = resp.needs_hydration;
        let next_shadow: Vec<(u32, PathBuf, bool)> = resp
            .hits
            .iter()
            .map(|hit| (hit.node_id, hit.full_path.clone(), hit.is_dir))
            .collect();
        let total_matched = resp.total_matched;
        coord_c.loading_more.store(false, Ordering::Release);
        let coord_ui = Arc::clone(&coord_c);
        let rows_ui = Arc::clone(&rows_slot);
        h.update(move |st, _| {
            if !coord_ui.is_current(my_seq) {
                return;
            }
            if st.rows.len() == offset {
                st.rows.extend(next_rows);
                let mut guard = rows_ui.lock().unwrap_or_else(|e| e.into_inner());
                if guard.version == st.rows_version && guard.rows.len() == offset {
                    guard.rows.extend(next_shadow);
                }
            }
            st.total_matched = total_matched;
            st.loading_more = false;
        });

        if needs_hydration && added_len > 0 {
            request_viewport_hydrate(
                &br_c,
                &eng_slot,
                &h,
                &rows_slot,
                &coord_c,
                offset,
                offset.saturating_add(added_len.min(INITIAL_HYDRATE_COUNT)),
            );
        }
    });
}
