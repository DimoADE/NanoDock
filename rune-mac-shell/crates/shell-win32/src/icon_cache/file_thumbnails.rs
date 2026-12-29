//! Asynchronous file-type icon and image thumbnail loader for NanoFiles.
//!
//! - Deduplicates generic file-type icons by normalized extension (`SHGetFileInfoW` with
//!   `SHGFI_USEFILEATTRIBUTES`), routes folders to the procedural macOS blue folder pipeline and
//!   Recycle Bin entries to the wastebasket pipeline.
//! - Decodes per-file image thumbnails via `photo_loader::decode_photo_file_rgba` keyed by
//!   `(path, mtime_ns, target_px)` and backed by [`DiskIconCache`] (`RNICON01`).
//! - Enforces a hard worker concurrency cap (`<= 2`) and a strict byte-bounded in-memory LRU
//!   cache (`64 MB` default, measured by `icon.pixels.len()`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;

use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE, SHIL_JUMBO,
};
use windows::core::HSTRING;

use crate::icons::{
    IconRgba, StraightIconRgba, build_default_placeholder_folder_icon, downscale_icon_rgba_fast,
    hicon_to_rgba, normalize_icon_to_square_native,
};
use crate::photo_loader::{decode_photo_file_rgba, snap_thumbnail_tier_px};
use crate::raii::OwnedHIcon;
use crate::{ComGuard, is_process_shutting_down};

use super::cache_key::IconCacheKey;
use super::disk_cache::DiskIconCache;
use super::segmented_cache::SegmentedDiskCache;

/// Default hard memory cap for the in-memory thumbnail & file-icon LRU cache (`20 MiB`).
pub const DEFAULT_THUMBNAIL_LRU_MAX_BYTES: usize = 20 * 1024 * 1024;
/// Maximum number of concurrent background decoding workers.
pub const MAX_THUMBNAIL_WORKERS: usize = 2;
/// Maximum number of queued background requests awaiting a worker slot.
const THUMBNAIL_QUEUE_CAPACITY: usize = 256;
/// Bounded completion channel capacity for ready icons/thumbnails.
const THUMBNAIL_READY_CAPACITY: usize = 256;

/// Normalizes a file extension (lowercase ASCII, trimmed, leading dots stripped).
pub fn normalize_file_extension(ext: &str) -> String {
    ext.trim().trim_start_matches('.').to_ascii_lowercase()
}

/// Returns `true` when `path` has an image extension supported for thumbnail decoding.
pub fn is_thumbnail_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(normalize_file_extension)
        .is_some_and(|ext| {
            matches!(
                ext.as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "ico" | "tif" | "tiff"
            )
        })
}

/// Logical request key for [`FileThumbnailLoader`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FileIconRequest {
    /// Generic file-type icon deduplicated by normalized extension and `target_px`.
    Extension { extension: String, target_px: u32 },
    /// macOS blue folder icon deduplicated by `target_px`.
    Folder { target_px: u32 },
    /// macOS wastebasket Recycle Bin icon deduplicated by `is_empty` and `target_px`.
    RecycleBin { is_empty: bool, target_px: u32 },
    /// Per-file image thumbnail keyed by `(path, mtime_ns, target_px)`.
    Thumbnail {
        path: PathBuf,
        mtime_ns: u128,
        target_px: u32,
    },
}

impl FileIconRequest {
    /// Returns a normalized copy of this request (canonical extension and clamped `target_px`).
    pub fn normalized(self) -> Self {
        match self {
            Self::Extension {
                extension,
                target_px,
            } => Self::Extension {
                extension: normalize_file_extension(&extension),
                target_px: target_px.max(16),
            },
            Self::Folder { target_px } => Self::Folder {
                target_px: target_px.max(16),
            },
            Self::RecycleBin {
                is_empty,
                target_px,
            } => Self::RecycleBin {
                is_empty,
                target_px: target_px.max(16),
            },
            Self::Thumbnail {
                path,
                mtime_ns,
                target_px,
            } => Self::Thumbnail {
                path,
                mtime_ns,
                target_px: snap_thumbnail_tier_px(target_px),
            },
        }
    }

    /// Computes the deterministic [`IconCacheKey`] for this request.
    pub fn cache_key(&self) -> IconCacheKey {
        match self {
            Self::Extension {
                extension,
                target_px,
            } => IconCacheKey::for_file_extension(extension, *target_px),
            Self::Folder { target_px } => IconCacheKey::for_file_folder_icon(*target_px),
            Self::RecycleBin {
                is_empty,
                target_px,
            } => IconCacheKey::for_recycle_bin(*is_empty, *target_px),
            Self::Thumbnail {
                path,
                mtime_ns,
                target_px,
            } => IconCacheKey::for_file_thumbnail(path, *mtime_ns, *target_px),
        }
    }
}

/// Non-blocking synchronous lookup result returned by [`FileThumbnailLoader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileIconLookup {
    /// In-memory LRU cache hit: ready for immediate GPU upload with zero disk or COM I/O.
    Hit(StraightIconRgba),
    /// Cache miss: queued for asynchronous decoding unless submissions are currently paused.
    Pending,
}

/// Completed asynchronous file icon or thumbnail delivered over [`FileThumbnailLoader`]'s channel.
#[derive(Debug, Clone)]
pub struct FileIconReady {
    pub request: FileIconRequest,
    pub cache_key: IconCacheKey,
    pub icon: Option<StraightIconRgba>,
}

/// Strict byte-bounded LRU cache keyed by [`IconCacheKey`], evicting least-recently-used entries
/// whenever inserting a new entry would exceed `max_bytes`.
#[derive(Debug)]
pub struct ByteBoundedLruCache {
    max_bytes: usize,
    current_bytes: usize,
    clock: u64,
    entries: HashMap<IconCacheKey, (u64, StraightIconRgba)>,
    order: BTreeMap<u64, IconCacheKey>,
}

impl ByteBoundedLruCache {
    /// Creates an empty LRU cache capped at `max_bytes` of RGBA pixel data.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            current_bytes: 0,
            clock: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    /// Returns the total RGBA pixel bytes currently resident in the cache.
    #[inline]
    pub fn current_bytes(&self) -> usize {
        self.current_bytes
    }

    /// Returns the configured hard memory ceiling in bytes.
    #[inline]
    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Returns the number of cached entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the cache holds no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up `key`, promoting it to most-recently-used on hit.
    pub fn get_cloned(&mut self, key: IconCacheKey) -> Option<StraightIconRgba> {
        let entry = self.entries.get_mut(&key)?;
        let old_tick = entry.0;
        self.order.remove(&old_tick);
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        entry.0 = tick;
        self.order.insert(tick, key);
        Some(entry.1.clone())
    }

    /// Inserts `icon` under `key`, evicting least-recently-used entries until
    /// `current_bytes <= max_bytes`. Entries larger than `max_bytes` are not retained.
    pub fn insert(&mut self, key: IconCacheKey, icon: StraightIconRgba) {
        let entry_bytes = icon.pixels.len();
        if let Some((old_tick, old_icon)) = self.entries.remove(&key) {
            self.order.remove(&old_tick);
            self.current_bytes = self.current_bytes.saturating_sub(old_icon.pixels.len());
        }
        if entry_bytes > self.max_bytes {
            return;
        }
        while self.current_bytes.saturating_add(entry_bytes) > self.max_bytes {
            let Some((_oldest_tick, oldest_key)) = self.order.pop_first() else {
                break;
            };
            if let Some((_, evicted)) = self.entries.remove(&oldest_key) {
                self.current_bytes = self.current_bytes.saturating_sub(evicted.pixels.len());
            }
        }
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        self.order.insert(tick, key);
        self.entries.insert(key, (tick, icon));
        self.current_bytes = self.current_bytes.saturating_add(entry_bytes);
    }

    /// Drops all entries and resets resident byte count to zero.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.current_bytes = 0;
    }
}

struct FileThumbnailJob {
    request: FileIconRequest,
    cache_key: IconCacheKey,
    generation: u64,
    priority_distance: u32,
    enqueue_seq: u64,
}

struct JobQueueState {
    jobs: Vec<FileThumbnailJob>,
    next_seq: u64,
    shutdown: bool,
}

impl JobQueueState {
    fn pop_highest_priority(&mut self) -> Option<FileThumbnailJob> {
        let best_idx = self
            .jobs
            .iter()
            .enumerate()
            .min_by_key(|(_, job)| (job.priority_distance, job.enqueue_seq))
            .map(|(idx, _)| idx)?;
        Some(self.jobs.swap_remove(best_idx))
    }

    fn sort_by_priority(&mut self) {
        self.jobs
            .sort_unstable_by_key(|job| (job.priority_distance, job.enqueue_seq));
    }
}

fn evict_farther_thumbnail(
    jobs: &mut Vec<FileThumbnailJob>,
    new_distance: u32,
    evicted_key: &mut Option<IconCacheKey>,
) -> bool {
    let worst = jobs
        .iter()
        .enumerate()
        .filter(|(_, j)| matches!(j.request, FileIconRequest::Thumbnail { .. }))
        .max_by_key(|(_, j)| (j.priority_distance, j.enqueue_seq))
        .map(|(idx, j)| (idx, j.priority_distance));
    if let Some((idx, dist)) = worst
        && dist > new_distance
    {
        *evicted_key = Some(jobs.swap_remove(idx).cache_key);
        true
    } else {
        false
    }
}

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Shared state passed to each background STA worker thread.
struct WorkerShared {
    segmented_cache: SegmentedDiskCache,
    queue: Arc<(Mutex<JobQueueState>, Condvar)>,
    lru: Arc<Mutex<ByteBoundedLruCache>>,
    in_flight: Arc<Mutex<HashSet<IconCacheKey>>>,
    on_ready_wake: Arc<Mutex<Option<WakeCallback>>>,
    ready_count: Arc<AtomicUsize>,
    generation: Arc<AtomicU64>,
    res_tx: mpsc::SyncSender<FileIconReady>,
}

/// Asynchronous file-icon & image-thumbnail loader for NanoFiles with bounded concurrency
/// (`<= 2` STA workers), viewport-aware priority scheduling, strict `20 MiB` in-memory LRU,
/// append-only packed segmented disk cache (`RNSEG01`), scroll-pause debouncing, and
/// `in_flight` deduplication.
pub struct FileThumbnailLoader {
    cache: DiskIconCache,
    segmented_cache: SegmentedDiskCache,
    queue: Arc<(Mutex<JobQueueState>, Condvar)>,
    lru: Arc<Mutex<ByteBoundedLruCache>>,
    in_flight: Arc<Mutex<HashSet<IconCacheKey>>>,
    res_rx: Mutex<mpsc::Receiver<FileIconReady>>,
    on_ready_wake: Arc<Mutex<Option<WakeCallback>>>,
    ready_count: Arc<AtomicUsize>,
    paused: AtomicBool,
    generation: Arc<AtomicU64>,
    worker_count: usize,
}

impl FileThumbnailLoader {
    /// Starts a loader backed by `%LOCALAPPDATA%\rune-mac-shell\icon_cache\file_thumbnails`,
    /// `20 MiB` memory LRU limit, and `2` background STA workers.
    pub fn start_default() -> Self {
        let cache = DiskIconCache::open_default_file_thumbnails().unwrap_or_else(|| {
            DiskIconCache::new(std::env::temp_dir().join("rune-mac-shell-file-thumbnails"))
        });
        Self::start_with_cache(cache)
    }

    /// Starts a loader using `cache`, the default `20 MiB` memory LRU limit, and `2` workers.
    pub fn start_with_cache(cache: DiskIconCache) -> Self {
        Self::start_with_config(cache, DEFAULT_THUMBNAIL_LRU_MAX_BYTES, MAX_THUMBNAIL_WORKERS)
    }

    /// Starts a loader with an explicit memory byte ceiling and worker count (clamped `1..=2`).
    pub fn start_with_config(
        cache: DiskIconCache,
        max_memory_bytes: usize,
        worker_count: usize,
    ) -> Self {
        let workers = worker_count.clamp(1, MAX_THUMBNAIL_WORKERS);
        let segmented_cache = SegmentedDiskCache::open(cache.dir().to_path_buf());
        let queue = Arc::new((
            Mutex::new(JobQueueState {
                jobs: Vec::with_capacity(THUMBNAIL_QUEUE_CAPACITY),
                next_seq: 1,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let lru = Arc::new(Mutex::new(ByteBoundedLruCache::new(max_memory_bytes)));
        let in_flight = Arc::new(Mutex::new(HashSet::<IconCacheKey>::new()));
        let on_ready_wake: Arc<Mutex<Option<WakeCallback>>> = Arc::new(Mutex::new(None));
        let ready_count = Arc::new(AtomicUsize::new(0));
        let generation = Arc::new(AtomicU64::new(1));
        let (res_tx, res_rx) = mpsc::sync_channel::<FileIconReady>(THUMBNAIL_READY_CAPACITY);

        for idx in 0..workers {
            let shared = WorkerShared {
                segmented_cache: segmented_cache.clone(),
                queue: Arc::clone(&queue),
                lru: Arc::clone(&lru),
                in_flight: Arc::clone(&in_flight),
                on_ready_wake: Arc::clone(&on_ready_wake),
                ready_count: Arc::clone(&ready_count),
                generation: Arc::clone(&generation),
                res_tx: res_tx.clone(),
            };
            let _ = thread::Builder::new()
                .name(format!("shell-win32-file-thumb-{idx}"))
                .spawn(move || worker_loop(shared));
        }

        Self {
            cache,
            segmented_cache,
            queue,
            lru,
            in_flight,
            res_rx: Mutex::new(res_rx),
            on_ready_wake,
            ready_count,
            paused: AtomicBool::new(false),
            generation,
            worker_count: workers,
        }
    }

    /// Registers a wake callback invoked whenever a worker pushes a ready icon/thumbnail.
    pub fn set_on_ready_wake(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        {
            let mut guard = self
                .on_ready_wake
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = Some(Arc::clone(&cb));
        }
        if self.ready_count.load(Ordering::Acquire) > 0 {
            cb();
        }
    }

    /// Pauses or resumes background job submission (used for high-speed scroll debouncing).
    ///
    /// While paused, in-memory LRU lookups still return [`FileIconLookup::Hit`] immediately,
    /// while cache misses return [`FileIconLookup::Pending`] without enqueuing new work.
    pub fn pause_submissions(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// Returns whether background submission is currently paused.
    pub fn is_submissions_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    /// Clears the in-memory LRU cache, pending work queue, in-flight set, and disk cache files.
    pub fn clear_cache(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).jobs.clear();
        self.in_flight.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.lru.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let _ = self.segmented_cache.clear_all();
        let _ = self.cache.clear_all();
    }

    /// Cancels pending queued [`FileIconRequest::Thumbnail`] tasks whose paths are no longer in
    /// `active_paths` (`QL-P0-01`), freeing their `in_flight` slots and sorting remaining queued
    /// work by ascending `distance_from_viewport`.
    pub fn update_viewport_window(&self, active_paths: &HashSet<PathBuf>) {
        let mut dropped_keys = Vec::new();
        {
            let mut state = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
            state.jobs.retain(|job| match &job.request {
                FileIconRequest::Thumbnail { path, .. } if !active_paths.contains(path) => {
                    dropped_keys.push(job.cache_key);
                    false
                }
                _ => true,
            });
            state.sort_by_priority();
        }
        if !dropped_keys.is_empty() {
            let mut inflight = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            for key in dropped_keys {
                inflight.remove(&key);
            }
        }
    }

    /// Non-blocking lookup in the bounded memory LRU; on miss, deduplicates and enqueues
    /// asynchronous extraction onto the STA worker pool (unless paused).
    pub fn resolve_or_enqueue(&self, request: FileIconRequest) -> FileIconLookup {
        self.resolve_or_enqueue_with_priority(request, 0)
    }

    fn resolve_or_enqueue_with_priority(
        &self,
        request: FileIconRequest,
        distance_from_viewport: u32,
    ) -> FileIconLookup {
        let req = request.normalized();
        let cache_key = req.cache_key();

        if let Some(hit) = self
            .lru
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_cloned(cache_key)
        {
            return FileIconLookup::Hit(hit);
        }

        if self.paused.load(Ordering::Acquire) {
            return FileIconLookup::Pending;
        }

        self.enqueue_if_needed(req, cache_key, distance_from_viewport);
        FileIconLookup::Pending
    }

    /// Convenience lookup for an extension-deduplicated generic file-type icon.
    pub fn resolve_or_enqueue_extension(
        &self,
        extension: &str,
        target_px: u32,
    ) -> FileIconLookup {
        self.resolve_or_enqueue(FileIconRequest::Extension {
            extension: normalize_file_extension(extension),
            target_px,
        })
    }

    /// Convenience lookup for the macOS blue folder icon at `target_px`.
    pub fn resolve_or_enqueue_folder(&self, target_px: u32) -> FileIconLookup {
        self.resolve_or_enqueue(FileIconRequest::Folder { target_px })
    }

    /// Convenience lookup for the Recycle Bin icon (`empty` / `full`) at `target_px`.
    pub fn resolve_or_enqueue_recycle_bin(
        &self,
        is_empty: bool,
        target_px: u32,
    ) -> FileIconLookup {
        self.resolve_or_enqueue(FileIconRequest::RecycleBin {
            is_empty,
            target_px,
        })
    }

    /// Priority-aware lookup for a per-file image thumbnail keyed by
    /// `(path, mtime_ns, snap_thumbnail_tier_px(target_px))` (`QL-P0-01` + `QL-P0-04`).
    ///
    /// Smaller `distance_from_viewport` values are scheduled ahead of farther off-viewport rows.
    pub fn resolve_or_enqueue_thumbnail_prioritized(
        &self,
        path: &Path,
        mtime_ns: u128,
        target_px: u32,
        distance_from_viewport: u32,
    ) -> FileIconLookup {
        self.resolve_or_enqueue_with_priority(
            FileIconRequest::Thumbnail {
                path: path.to_path_buf(),
                mtime_ns,
                target_px: snap_thumbnail_tier_px(target_px),
            },
            distance_from_viewport,
        )
    }

    /// Convenience lookup for a per-file image thumbnail keyed by `(path, mtime_ns, target_px)`.
    pub fn resolve_or_enqueue_thumbnail(
        &self,
        path: &Path,
        mtime_ns: u128,
        target_px: u32,
    ) -> FileIconLookup {
        self.resolve_or_enqueue_thumbnail_prioritized(path, mtime_ns, target_px, 0)
    }

    fn enqueue_if_needed(
        &self,
        request: FileIconRequest,
        cache_key: IconCacheKey,
        priority_distance: u32,
    ) {
        let newly_inserted = {
            let mut inflight = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            inflight.insert(cache_key)
        };
        if !newly_inserted {
            let mut state = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = state.jobs.iter_mut().find(|j| j.cache_key == cache_key)
                && priority_distance < existing.priority_distance
            {
                existing.priority_distance = priority_distance;
            }
            return;
        }

        let gen_id = self.generation.load(Ordering::Acquire);
        let mut evicted_key: Option<IconCacheKey> = None;
        let queued = {
            let mut state = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
            if state.shutdown {
                false
            } else {
                let has_slot = state.jobs.len() < THUMBNAIL_QUEUE_CAPACITY
                    || evict_farther_thumbnail(&mut state.jobs, priority_distance, &mut evicted_key);
                if has_slot {
                    let seq = state.next_seq;
                    state.next_seq = state.next_seq.wrapping_add(1);
                    state.jobs.push(FileThumbnailJob {
                        request,
                        cache_key,
                        generation: gen_id,
                        priority_distance,
                        enqueue_seq: seq,
                    });
                    true
                } else {
                    false
                }
            }
        };
        if queued {
            if let Some(evicted) = evicted_key {
                self.in_flight
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&evicted);
            }
            self.queue.1.notify_one();
        } else {
            self.in_flight
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&cache_key);
        }
    }

    fn decrement_ready_count(&self, n: usize) {
        if n == 0 {
            return;
        }
        let _ = self.ready_count.try_update(
            Ordering::AcqRel,
            Ordering::Acquire,
            |cur| Some(cur.saturating_sub(n)),
        );
    }

    /// Non-blocking poll for a single ready icon or thumbnail.
    pub fn try_recv_ready(&self) -> Option<FileIconReady> {
        let item = self
            .res_rx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .try_recv()
            .ok();
        if item.is_some() {
            self.decrement_ready_count(1);
        }
        item
    }

    /// Non-blocking drain of all currently queued ready icons and thumbnails.
    pub fn drain_ready(&self) -> Vec<FileIconReady> {
        let rx = self.res_rx.lock().unwrap_or_else(|e| e.into_inner());
        let mut ready = Vec::new();
        while let Ok(item) = rx.try_recv() {
            ready.push(item);
        }
        self.decrement_ready_count(ready.len());
        ready
    }

    /// Returns the total RGBA pixel bytes currently resident in the in-memory LRU cache.
    pub fn memory_usage_bytes(&self) -> usize {
        self.lru.lock().unwrap_or_else(|e| e.into_inner()).current_bytes()
    }

    /// Returns the configured hard memory ceiling in bytes.
    pub fn memory_limit_bytes(&self) -> usize {
        self.lru.lock().unwrap_or_else(|e| e.into_inner()).max_bytes()
    }

    /// Returns the number of entries currently cached in memory.
    pub fn memory_entry_count(&self) -> usize {
        self.lru.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Returns the number of spawned background worker threads (`1..=2`).
    pub fn worker_count(&self) -> usize {
        self.worker_count
    }

    /// Returns a reference to the backing [`DiskIconCache`].
    pub fn disk_cache(&self) -> &DiskIconCache {
        &self.cache
    }

    /// Returns a reference to the backing packed [`SegmentedDiskCache`].
    pub fn segmented_cache(&self) -> &SegmentedDiskCache {
        &self.segmented_cache
    }

    /// Returns the number of distinct keys currently tracked in the in-flight deduplication set.
    #[cfg(test)]
    pub(crate) fn in_flight_len(&self) -> usize {
        self.in_flight.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Enqueues a synthetic pending thumbnail directly without waking workers (test helper).
    #[cfg(test)]
    pub(crate) fn push_pending_thumbnail_for_test(
        &self,
        path: PathBuf,
        mtime_ns: u128,
        target_px: u32,
        priority_distance: u32,
    ) -> IconCacheKey {
        let req = FileIconRequest::Thumbnail {
            path,
            mtime_ns,
            target_px: snap_thumbnail_tier_px(target_px),
        };
        let key = req.cache_key();
        self.in_flight.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
        let gen_id = self.generation.load(Ordering::Acquire);
        let mut state = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        let seq = state.next_seq;
        state.next_seq = state.next_seq.wrapping_add(1);
        state.jobs.push(FileThumbnailJob {
            request: req,
            cache_key: key,
            generation: gen_id,
            priority_distance,
            enqueue_seq: seq,
        });
        key
    }

    /// Returns queued thumbnail `(path, priority_distance)` entries in current queue order.
    #[cfg(test)]
    pub(crate) fn snapshot_pending_thumbnails_for_test(&self) -> Vec<(PathBuf, u32)> {
        let state = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        state
            .jobs
            .iter()
            .filter_map(|j| match &j.request {
                FileIconRequest::Thumbnail { path, .. } => Some((path.clone(), j.priority_distance)),
                _ => None,
            })
            .collect()
    }
}

impl Drop for FileThumbnailLoader {
    fn drop(&mut self) {
        {
            let mut state = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
            state.shutdown = true;
            state.jobs.clear();
        }
        self.queue.1.notify_all();
    }
}

fn worker_loop(shared: WorkerShared) {
    let com = ComGuard::init_sta();
    loop {
        let job = {
            let mut state = shared.queue.0.lock().unwrap_or_else(|e| e.into_inner());
            while state.jobs.is_empty() && !state.shutdown {
                state = shared
                    .queue
                    .1
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
            if state.shutdown {
                break;
            }
            state.pop_highest_priority()
        };
        let Some(job) = job else {
            continue;
        };
        if is_process_shutting_down() {
            break;
        }
        process_single_job(&shared, job);
    }
    if is_process_shutting_down() {
        std::mem::forget(com);
    }
}

fn process_single_job(shared: &WorkerShared, job: FileThumbnailJob) {
    let current_gen = shared.generation.load(Ordering::Acquire);
    let icon = if job.generation != current_gen {
        None
    } else {
        execute_file_icon_job_isolated(&shared.segmented_cache, &job.request, job.cache_key)
    };

    {
        let mut inflight = shared.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        inflight.remove(&job.cache_key);
    }

    // Re-check generation after extraction so `clear_cache()` is never repopulated by stale work.
    if job.generation != shared.generation.load(Ordering::Acquire) {
        return;
    }

    if let Some(ref ready_icon) = icon {
        let mut lru = shared.lru.lock().unwrap_or_else(|e| e.into_inner());
        lru.insert(job.cache_key, ready_icon.clone());
    }

    let ready = FileIconReady {
        request: job.request,
        cache_key: job.cache_key,
        icon,
    };
    if shared.res_tx.try_send(ready).is_ok() {
        shared.ready_count.fetch_add(1, Ordering::AcqRel);
    }
    let wake = shared
        .on_ready_wake
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(cb) = wake {
        cb();
    }
}

fn execute_file_icon_job_isolated(
    cache: &SegmentedDiskCache,
    request: &FileIconRequest,
    cache_key: IconCacheKey,
) -> Option<StraightIconRgba> {
    match catch_unwind(AssertUnwindSafe(|| {
        execute_file_icon_job(cache, request, cache_key)
    })) {
        Ok(icon) => icon,
        Err(_) => {
            crate::log_error(format!(
                "file thumbnail worker panicked on {request:?}"
            ));
            None
        }
    }
}

fn execute_file_icon_job(
    cache: &SegmentedDiskCache,
    request: &FileIconRequest,
    cache_key: IconCacheKey,
) -> Option<StraightIconRgba> {
    if let Some(disk_hit) = cache.read_straight(cache_key) {
        return Some(disk_hit);
    }

    let produced = match request {
        FileIconRequest::Folder { target_px } => {
            let pm = build_default_placeholder_folder_icon(*target_px);
            Some(StraightIconRgba::from_premultiplied(&pm))
        }
        FileIconRequest::RecycleBin {
            is_empty,
            target_px,
        } => {
            let pm = crate::icons::dock_art::wastebasket(*target_px, *is_empty);
            Some(StraightIconRgba::from_premultiplied(&pm))
        }
        FileIconRequest::Extension {
            extension,
            target_px,
        } => extract_extension_icon_straight(extension, *target_px),
        FileIconRequest::Thumbnail {
            path, target_px, ..
        } => decode_thumbnail_straight(path, *target_px),
    };

    if let Some(ref icon) = produced {
        let _ = cache.write_straight(cache_key, icon);
    }
    produced
}

fn decode_thumbnail_straight(path: &Path, target_px: u32) -> Option<StraightIconRgba> {
    let cap = target_px.max(16);
    let decoded = decode_photo_file_rgba(path, cap).ok()?;
    let straight = StraightIconRgba {
        width: decoded.width,
        height: decoded.height,
        pixels: decoded.rgba,
    };
    if straight.width.max(straight.height) <= cap {
        return Some(straight);
    }
    Some(downscale_straight_aspect(&straight, cap))
}

fn downscale_straight_aspect(src: &StraightIconRgba, max_edge: u32) -> StraightIconRgba {
    let max_dim = src.width.max(src.height).max(1);
    let scale = f64::from(max_edge) / f64::from(max_dim);
    let dst_w = ((f64::from(src.width) * scale).round() as u32).max(1);
    let dst_h = ((f64::from(src.height) * scale).round() as u32).max(1);
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for y in 0..dst_h {
        let sy = ((u64::from(y) * u64::from(src.height)) / u64::from(dst_h))
            .min(u64::from(src.height - 1)) as usize;
        for x in 0..dst_w {
            let sx = ((u64::from(x) * u64::from(src.width)) / u64::from(dst_w))
                .min(u64::from(src.width - 1)) as usize;
            let s_idx = (sy * (src.width as usize) + sx) * 4;
            let d_idx = ((y as usize) * (dst_w as usize) + (x as usize)) * 4;
            out[d_idx..d_idx + 4].copy_from_slice(&src.pixels[s_idx..s_idx + 4]);
        }
    }
    StraightIconRgba {
        width: dst_w,
        height: dst_h,
        pixels: out,
    }
}

/// Extracts a generic Windows Shell file-type icon for `extension` using `SHGetFileInfoW`
/// with `SHGFI_USEFILEATTRIBUTES` (zero filesystem hit).
fn extract_extension_icon_straight(extension: &str, target_px: u32) -> Option<StraightIconRgba> {
    let synthetic = if extension.is_empty() {
        "file".to_string()
    } else {
        format!("file.{extension}")
    };
    let wide = HSTRING::from(synthetic.as_str());
    let px = target_px.max(16);

    let raw_pm = extract_extension_via_image_list(&wide, px)
        .or_else(|| extract_extension_via_shgfi_icon(&wide))?;
    let normalized = normalize_icon_to_square_native(raw_pm.width, raw_pm.height, raw_pm.pixels);
    let resized = downscale_icon_rgba_fast(normalized, px);
    Some(StraightIconRgba::from_premultiplied(&resized))
}

fn extract_extension_via_image_list(wide_name: &HSTRING, target_px: u32) -> Option<IconRgba> {
    let mut shfi = SHFILEINFOW::default();
    let ok = unsafe {
        SHGetFileInfoW(
            wide_name,
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX,
        )
    };
    if ok == 0 {
        return None;
    }
    let shil = if target_px > 48 {
        SHIL_JUMBO
    } else {
        SHIL_EXTRALARGE
    };
    let img_list: IImageList = unsafe { SHGetImageList(shil as i32) }.ok()?;
    let hicon = unsafe { img_list.GetIcon(shfi.iIcon, ILD_TRANSPARENT.0) }.ok()?;
    let owned = OwnedHIcon(hicon);
    hicon_to_rgba(owned.0).ok()
}

fn extract_extension_via_shgfi_icon(wide_name: &HSTRING) -> Option<IconRgba> {
    let mut shfi = SHFILEINFOW::default();
    let ok = unsafe {
        SHGetFileInfoW(
            wide_name,
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_USEFILEATTRIBUTES | SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if ok == 0 || shfi.hIcon.0.is_null() {
        return None;
    }
    let owned = OwnedHIcon(shfi.hIcon);
    hicon_to_rgba(owned.0).ok()
}
