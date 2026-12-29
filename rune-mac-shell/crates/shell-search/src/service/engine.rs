//! High-level `SearchEngine` coordinator managing tiered backends, queries, snapshots, and frecency.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::RwLock;

use crate::fallback::walk_scanner::{default_fallback_roots, scan_fallback_roots};
use crate::fallback::watcher::{FallbackWatcher, apply_fallback_path_event};
use crate::hydrate::worker::hydrate_nodes_refs;
use crate::index::dir_sizes::{IndexedChildDirSize, compute_child_dir_sizes};
use crate::index::tree_path::{find_node_by_path, normalize_win_path_lower};
use crate::index::volume_index::{ExcludeFilter, PARENT_ROOT, VolumeRef};
use crate::query::executor::{execute_query_refs, execute_under_directory_refs};
use crate::query::frecency::FrecencyStore;
use crate::service::tier_a::run_tier_a_loop;
use crate::service::tier_b::run_tier_b_loop;
use crate::service::types::{
    IndexBackendTier, IndexStatusSnapshot, SearchCategory, SearchEngineConfig, SearchHit,
    SearchQueryRequest, SearchQueryResponse, SearchResponse, SearchSortColumn, VolumeStatusEntry,
};
use crate::snapshot::codec::PublishedVolume;
use crate::snapshot::mmap_store::save_mapped_published_atomic;
use crate::snapshot::store::{load_snapshot, save_published};
use crate::usn::types::VolumeFsKind;
use crate::usn::volume::is_process_elevated;

const PERIODIC_SNAPSHOT_INTERVAL: Duration = Duration::from_secs(15 * 60);

struct EngineState {
    tier: IndexBackendTier,
    is_scanning: bool,
    last_error: Option<String>,
    dirty_since_snapshot: bool,
    last_snapshot_at: Instant,
}

impl Default for EngineState {
    fn default() -> Self {
        Self {
            tier: IndexBackendTier::TierCPortableFallback,
            is_scanning: false,
            last_error: None,
            dirty_since_snapshot: false,
            last_snapshot_at: Instant::now(),
        }
    }
}

type IndexChangeCallback = Arc<dyn Fn() + Send + Sync>;

/// Shared handle passed to Tier A/B/C background loops to publish snapshots and telemetry.
#[derive(Clone)]
pub(crate) struct BackendSink {
    volumes: Arc<RwLock<Vec<PublishedVolume>>>,
    cached_for_resume: Arc<RwLock<Vec<PublishedVolume>>>,
    state: Arc<RwLock<EngineState>>,
    config: Arc<RwLock<SearchEngineConfig>>,
    on_change: Arc<RwLock<Option<IndexChangeCallback>>>,
}

impl BackendSink {
    pub(crate) fn notify_change(&self) {
        let cb = self.on_change.read().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    pub(crate) fn take_cached_volumes(&self) -> Vec<PublishedVolume> {
        std::mem::take(&mut *self.cached_for_resume.write())
    }

    pub(crate) fn publish_volumes(&self, vols: Vec<PublishedVolume>) {
        *self.volumes.write() = vols;
        self.notify_change();
    }

    pub(crate) fn replace_single_volume(&self, updated: PublishedVolume) {
        let updated_guid = updated.inner.read().volume_guid.clone();
        let mut guard = self.volumes.write();
        if let Some(slot) = guard
            .iter_mut()
            .find(|v| v.inner.read().volume_guid.eq_ignore_ascii_case(&updated_guid))
        {
            *slot = updated;
        } else {
            guard.push(updated);
            guard.sort_by_key(|v| v.inner.read().volume_id);
        }
        drop(guard);
        self.notify_change();
    }

    pub(crate) fn remove_volume(&self, guid: &str) {
        self.volumes
            .write()
            .retain(|v| !v.inner.read().volume_guid.eq_ignore_ascii_case(guid));
        self.notify_change();
    }

    pub(crate) fn set_tier(&self, tier: IndexBackendTier) {
        self.state.write().tier = tier;
        self.notify_change();
    }

    pub(crate) fn set_scanning(&self, scanning: bool) {
        self.state.write().is_scanning = scanning;
        self.notify_change();
    }

    pub(crate) fn set_last_error(&self, err: Option<String>) {
        self.state.write().last_error = err;
    }

    pub(crate) fn mark_dirty(&self) {
        self.state.write().dirty_since_snapshot = true;
    }

    pub(crate) fn maybe_periodic_save(&self) {
        let should_save = {
            let st = self.state.read();
            st.dirty_since_snapshot && st.last_snapshot_at.elapsed() >= PERIODIC_SNAPSHOT_INTERVAL
        };
        if should_save {
            self.save_snapshot_now();
        }
    }

    pub(crate) fn save_snapshot_now(&self) {
        let Some(path) = self.config.read().snapshot_path.clone() else {
            return;
        };
        let vols = self.volumes.read().clone();
        if vols.is_empty() {
            return;
        }
        // Write zero-copy `NSIDX02M` columnar snapshot by default (transparently loaded by
        // `load_snapshot`), falling back to legacy Deflate only if mapped serialization fails.
        if save_mapped_published_atomic(&path, &vols)
            .or_else(|_| save_published(&path, &vols))
            .is_ok()
        {
            let mut st = self.state.write();
            st.dirty_since_snapshot = false;
            st.last_snapshot_at = Instant::now();
        }
    }
}

/// Top-level NanoSearch engine serving the standalone window, Spotlight, and NanoFiles.
pub struct SearchEngine {
    volumes: Arc<RwLock<Vec<PublishedVolume>>>,
    cached_for_resume: Arc<RwLock<Vec<PublishedVolume>>>,
    config: Arc<RwLock<SearchEngineConfig>>,
    frecency: Arc<RwLock<FrecencyStore>>,
    state: Arc<RwLock<EngineState>>,
    query_generation: AtomicU64,
    worker_cancel: RwLock<Arc<AtomicBool>>,
    started: AtomicBool,
    on_change: Arc<RwLock<Option<IndexChangeCallback>>>,
}

impl SearchEngine {
    /// Creates a new `SearchEngine`, eagerly hydrating any persisted frecency and snapshot data.
    pub fn new(config: SearchEngineConfig) -> Arc<Self> {
        let frecency = config
            .frecency_path
            .as_deref()
            .map(FrecencyStore::load_from_file)
            .unwrap_or_default();

        let mut initial_published = Vec::new();
        let mut resume_cache = Vec::new();
        if let Some(snap_path) = config.snapshot_path.as_deref()
            && let Ok(Some(loaded)) = load_snapshot(snap_path)
        {
            // Wrap each decoded volume ONCE in `Arc<RwLock<VolumeIndex>>` and share the handle
            // between query readers and the resuming Tier A/B backend (zero startup duplication).
            for vol in loaded {
                let shared = PublishedVolume::from_volume(vol);
                resume_cache.push(shared.clone());
                initial_published.push(shared);
            }
        }

        Arc::new(Self {
            volumes: Arc::new(RwLock::new(initial_published)),
            cached_for_resume: Arc::new(RwLock::new(resume_cache)),
            config: Arc::new(RwLock::new(config)),
            frecency: Arc::new(RwLock::new(frecency)),
            state: Arc::new(RwLock::new(EngineState::default())),
            query_generation: AtomicU64::new(0),
            worker_cancel: RwLock::new(Arc::new(AtomicBool::new(false))),
            started: AtomicBool::new(false),
            on_change: Arc::new(RwLock::new(None)),
        })
    }

    /// Registers a callback invoked whenever index volumes, tier, or scanning state change.
    pub fn set_on_change<F: Fn() + Send + Sync + 'static>(&self, cb: F) {
        *self.on_change.write() = Some(Arc::new(cb));
    }

    /// Starts the background indexing & live change monitoring worker (idempotent).
    pub fn start_background_indexing(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::AcqRel) {
            return;
        }
        self.spawn_worker_thread();
    }

    /// Applies updated engine preferences live.
    pub fn update_config(&self, config: SearchEngineConfig) {
        *self.config.write() = config;
    }

    /// Cancels any active backend worker, drops resume cache, and starts a clean index rebuild.
    pub fn rebuild_index(self: &Arc<Self>) {
        self.cancel_active_worker();
        self.cached_for_resume.write().clear();
        self.started.store(true, Ordering::Release);
        self.spawn_worker_thread();
    }

    /// Executes a general query against the current in-memory index snapshot.
    pub fn query(&self, req: &SearchQueryRequest) -> SearchResponse {
        let my_gen = self.query_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let vols = self.query_volumes();
        let match_pinyin = self.config.read().match_pinyin_initials;
        let frecency = self.frecency.read();
        execute_query_refs(
            &vols,
            req,
            &frecency,
            match_pinyin,
            &self.query_generation,
            my_gen,
        )
    }

    /// Executes a structured [`SearchQueryRequest`] and returns the full [`SearchQueryResponse`]
    /// (including `is_similar_fallback` and per-hit highlight `name_spans`/`path_spans`).
    #[inline]
    pub fn query_with_request(&self, req: &SearchQueryRequest) -> SearchQueryResponse {
        self.query(req)
    }

    /// Aggregates `(total_bytes, file_count, dir_count)` for every direct child directory of
    /// `parent_dir` in a single in-memory pass with zero disk I/O (`SR-P2-01`).
    ///
    /// Returns `None` if `parent_dir` is not covered by a currently indexed volume or does not
    /// resolve to a live directory node.
    pub fn query_child_dir_sizes(&self, parent_dir: &Path) -> Option<Vec<IndexedChildDirSize>> {
        let vols = self.volumes.read().clone();
        if vols.is_empty() {
            return None;
        }
        let mut best_match: Option<(usize, usize, u32)> = None;
        for (idx, shared) in vols.iter().enumerate() {
            let vol = shared.inner.read();
            let Some(node_id) = find_node_by_path(&vol, parent_dir) else {
                continue;
            };
            if node_id == PARENT_ROOT {
                if vol.live_count == 0 {
                    continue;
                }
            } else if !vol.is_dir(node_id) {
                continue;
            }
            let specificity = vol.mount_point.len();
            if best_match.is_none_or(|(_, best_len, _)| specificity > best_len) {
                best_match = Some((idx, specificity, node_id));
            }
        }
        let (vol_idx, _, node_id) = best_match?;
        let vol = vols[vol_idx].inner.read();
        Some(compute_child_dir_sizes(&vol, node_id))
    }

    /// Fast bounded query tailored for Spotlight (`Alt+Q`) file results.
    pub fn query_spotlight(&self, query: &str, limit: usize, timeout_ms: u64) -> SearchResponse {
        let trimmed = query.trim();
        if trimmed.len() < 2 || limit == 0 {
            return SearchResponse {
                generation: self.query_generation.load(Ordering::Acquire),
                hits: Vec::new(),
                total_matched: 0,
                elapsed_us: 0,
                truncated: false,
                needs_hydration: false,
                timed_out: false,
                cancelled: false,
                is_similar_fallback: false,
            };
        }
        let cfg = self.config.read().clone();
        let req = SearchQueryRequest {
            query: trimmed.to_string(),
            category: SearchCategory::All,
            match_case: cfg.match_case_default,
            match_path: cfg.match_path_default,
            use_regex: false,
            show_hidden: cfg.show_hidden_files,
            fuzzy: true,
            sort_by: SearchSortColumn::Relevance,
            sort_asc: false,
            offset: 0,
            limit,
            timeout_ms: Some(timeout_ms),
            parent_filter: None,
            max_depth: None,
        };
        let vols = self.query_volumes();
        // Use a dedicated local generation counter so Spotlight queries never cancel an active window query.
        let local_gen = AtomicU64::new(1);
        let frecency = self.frecency.read();
        execute_query_refs(
            &vols,
            &req,
            &frecency,
            cfg.match_pinyin_initials,
            &local_gen,
            1,
        )
    }

    /// Accelerated directory-scoped search for NanoFiles (`parent:<root>`).
    ///
    /// Returns `None` if `root` is not covered by a healthy indexed volume, or if the indexed
    /// query timed out / was cancelled (caller falls back to bounded BFS instead of showing empty).
    pub fn query_under_directory(
        &self,
        root: &Path,
        query: &str,
        max_results: usize,
        max_depth: usize,
        show_hidden: bool,
    ) -> Option<Vec<SearchHit>> {
        let cfg = self.config.read().clone();
        let req = SearchQueryRequest {
            query: query.to_string(),
            category: SearchCategory::All,
            match_case: false,
            match_path: false,
            use_regex: false,
            show_hidden,
            fuzzy: true,
            sort_by: SearchSortColumn::Relevance,
            sort_asc: false,
            offset: 0,
            limit: max_results,
            timeout_ms: Some(150),
            parent_filter: Some(root.to_path_buf()),
            max_depth: Some(max_depth),
        };
        let vols = self.query_volumes();
        let frecency = self.frecency.read();
        execute_under_directory_refs(&vols, &req, &frecency, cfg.match_pinyin_initials)
            .filter(|r| !r.timed_out && !r.cancelled)
            .map(|r| r.hits)
    }

    /// Returns `true` when `path` belongs to a mounted, non-empty indexed volume and its directory exists in the tree.
    pub fn is_path_indexed(&self, path: &Path) -> bool {
        let vols = self.volumes.read().clone();
        if vols.is_empty() {
            return false;
        }
        let path_str = path.to_string_lossy();
        let norm_lower = normalize_win_path_lower(&path_str);
        for shared in vols.iter() {
            let vol = shared.inner.read();
            let mount_lower = vol.mount_point.to_ascii_lowercase();
            let mount_trim = mount_lower.trim_end_matches('\\');
            if !norm_lower.starts_with(mount_trim) {
                continue;
            }
            if norm_lower == mount_lower || norm_lower == mount_trim {
                return vol.live_count > 0 && vol.fs_kind != VolumeFsKind::FallbackWalk;
            }
            if find_node_by_path(&vol, path).is_some() {
                return true;
            }
        }
        false
    }

    /// Batch-hydrates size and modified timestamps for visible UI rows.
    pub fn hydrate_paths(&self, node_ids: &[u32]) -> Vec<(u32, Option<u64>, Option<i64>)> {
        let vols = self.query_volumes();
        hydrate_nodes_refs(&vols, node_ids)
    }

    /// Records a file open to boost its future frecency ranking and persists the store.
    pub fn record_open(&self, full_path: &Path) {
        let (track, frecency_path) = {
            let cfg = self.config.read();
            (cfg.track_run_frequency, cfg.frecency_path.clone())
        };
        if !track {
            return;
        }
        let store = self.frecency.read();
        store.record_open(full_path);
        if let Some(path) = frecency_path {
            let _ = store.save_to_file(&path);
        }
    }

    /// Clears persisted frecency scores and removes any on-disk `NSIDX02` snapshot.
    pub fn clear_frecency_and_snapshot(&self) {
        self.frecency.write().clear();
        let (frecency_path, snapshot_path) = {
            let cfg = self.config.read();
            (cfg.frecency_path.clone(), cfg.snapshot_path.clone())
        };
        if let Some(fp) = frecency_path {
            let _ = fs::remove_file(fp);
        }
        if let Some(sp) = snapshot_path {
            let _ = fs::remove_file(sp);
        }
    }

    /// Returns an aggregate status snapshot for the UI status bar and Settings page.
    pub fn status(&self) -> IndexStatusSnapshot {
        let vols = self.volumes.read().clone();
        let st = self.state.read();
        let mut total_entries = 0usize;
        let mut indexed_bytes_estimate = 0usize;
        let mut volume_entries = Vec::with_capacity(vols.len());
        for shared in vols.iter() {
            let v = shared.inner.read();
            total_entries = total_entries.saturating_add(v.live_count);
            indexed_bytes_estimate =
                indexed_bytes_estimate.saturating_add(v.estimated_memory_bytes());
            volume_entries.push(VolumeStatusEntry {
                mount_point: v.mount_point.clone(),
                volume_guid: v.volume_guid.clone(),
                label: v.label.clone(),
                fs_kind: v.fs_kind,
                entry_count: v.live_count,
                usn_active: v.usn_journal_id != 0,
                is_scanning: st.is_scanning,
            });
        }
        IndexStatusSnapshot {
            tier: st.tier,
            volume_count: vols.len(),
            total_entries,
            indexed_bytes_estimate,
            is_scanning: st.is_scanning,
            last_error: st.last_error.clone(),
            volumes: volume_entries,
        }
    }

    /// Immediately persists the current in-memory volumes to `config.snapshot_path` if configured.
    pub fn save_snapshot_now(&self) {
        self.sink().save_snapshot_now();
    }

    /// Stops any active background indexing coordinator and marks the engine idle so a later
    /// [`Self::start_background_indexing`] call can cleanly restart it (without uninstalling the
    /// privileged service or deleting persisted snapshots).
    pub fn stop_background_indexing(&self) {
        self.cancel_active_worker();
        self.started.store(false, Ordering::Release);
        self.state.write().is_scanning = false;
    }

    /// Cancels background indexing workers and flushes snapshot & frecency state before exit.
    pub fn shutdown(&self) {
        self.stop_background_indexing();
        self.save_snapshot_now();
        if let Some(path) = self.config.read().frecency_path.clone() {
            let _ = self.frecency.read().save_to_file(&path);
        }
    }

    fn query_volumes(&self) -> Vec<VolumeRef> {
        self.volumes
            .read()
            .iter()
            .map(PublishedVolume::as_volume_ref)
            .collect()
    }

    fn sink(&self) -> BackendSink {
        BackendSink {
            volumes: Arc::clone(&self.volumes),
            cached_for_resume: Arc::clone(&self.cached_for_resume),
            state: Arc::clone(&self.state),
            config: Arc::clone(&self.config),
            on_change: Arc::clone(&self.on_change),
        }
    }

    fn cancel_active_worker(&self) {
        self.worker_cancel.read().store(true, Ordering::Release);
    }

    fn spawn_worker_thread(self: &Arc<Self>) {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.worker_cancel.write();
            slot.store(true, Ordering::Release);
            *slot = Arc::clone(&cancel);
        }
        let sink = self.sink();
        let cfg = self.config.read().clone();
        let _ = thread::Builder::new()
            .name("nanosearch-coordinator".to_string())
            .spawn(move || run_tiered_coordinator(sink, cfg, cancel));
    }
}

fn run_tiered_coordinator(sink: BackendSink, cfg: SearchEngineConfig, cancel: Arc<AtomicBool>) {
    // Tier A: Elevated NanoSearchService over local Named Pipe.
    if cfg.prefer_ntfs_service {
        sink.set_tier(IndexBackendTier::TierANtfsService);
        match run_tier_a_loop(&sink, &cfg, &cancel) {
            Ok(()) => return,
            Err(err) => {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                sink.set_last_error(Some(err));
            }
        }
    }

    // Tier B: Direct in-process NTFS/ReFS MFT & USN when process is elevated.
    if is_process_elevated() {
        sink.set_tier(IndexBackendTier::TierBDirectUsn);
        sink.set_last_error(None);
        match run_tier_b_loop(&sink, &cfg, &cancel) {
            Ok(()) => return,
            Err(err) => {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                sink.set_last_error(Some(err));
            }
        }
    }

    // Tier C: Non-elevated portable directory walker + notify incremental watcher.
    sink.set_tier(IndexBackendTier::TierCPortableFallback);
    sink.set_last_error(None);
    run_tier_c_loop(&sink, &cfg, &cancel);
}

fn run_tier_c_loop(sink: &BackendSink, cfg: &SearchEngineConfig, cancel: &AtomicBool) {
    drop(sink.take_cached_volumes());
    let roots: Vec<PathBuf> = if cfg.fallback_roots.is_empty() {
        default_fallback_roots()
    } else {
        cfg.fallback_roots.iter().map(PathBuf::from).collect()
    };
    let exclude = Arc::new(ExcludeFilter::from_patterns(&cfg.excluded_patterns));
    let match_pinyin = cfg.match_pinyin_initials;

    sink.set_scanning(true);
    let scanned = scan_fallback_roots(&roots, &exclude, cancel, match_pinyin);
    sink.set_scanning(false);
    if cancel.load(Ordering::Acquire) {
        return;
    }

    let published: Vec<PublishedVolume> = scanned
        .into_iter()
        .map(|mut v| {
            v.shrink_with_headroom();
            PublishedVolume::from_volume(v)
        })
        .collect();
    sink.publish_volumes(published.clone());
    sink.mark_dirty();

    let sink_cb = sink.clone();
    let live_vols = published;
    let _watcher = FallbackWatcher::start(&roots, move |events| {
        let mut any_dirty = false;
        for shared in &live_vols {
            let mut vol = shared.inner.write();
            let mut dirty = false;
            for (path, is_remove) in &events {
                dirty |= apply_fallback_path_event(&mut vol, path, *is_remove, &exclude, match_pinyin);
            }
            any_dirty |= dirty;
        }
        if any_dirty {
            sink_cb.mark_dirty();
            sink_cb.notify_change();
        }
    });

    while !cancel.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(250));
        sink.maybe_periodic_save();
    }
}
