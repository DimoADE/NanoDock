use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::dock_store::APPS_LAUNCHER_APP_ID;
use crate::icons::{
    DEFAULT_ICON_SIZE, IconRgba, StraightIconRgba, apply_dock_tile,
    build_apps_launcher_icon_bleed, default_placeholder_app_icon_straight,
    default_placeholder_folder_icon_straight, default_placeholder_recycle_bin_icon_straight,
    extract_icon_for_app, extract_icon_for_app_native, extract_icon_from_path,
    load_custom_icon_from_path,
};
use crate::window_tracker::DockAppEntry;
use crate::{ComGuard, is_process_shutting_down};

use super::cache_key::{IconCacheKey, dock_entry_is_disk_cacheable, file_mtime_and_size};
use super::disk_cache::DiskIconCache;

/// Bounded channel capacities for [`AsyncDockIconLoader`] request & completion queues.
const ICON_LOADER_CHANNEL_CAPACITY: usize = 256;
/// Upper bound on in-memory LRU straight-alpha icon pixels held by [`AsyncDockIconLoader`] (`4 MiB`).
const MEM_ICON_LRU_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Short TTL for per-path `fs::metadata` stat cache avoiding repeated `GetFileAttributesExW` calls.
const STAT_CACHE_TTL: Duration = Duration::from_secs(2);
const STAT_CACHE_MAX_ENTRIES: usize = 512;

struct MemIconLruEntry {
    icon: Arc<StraightIconRgba>,
    bytes: usize,
    seq: u64,
}

#[derive(Default)]
struct MemIconLru {
    entries: HashMap<IconCacheKey, MemIconLruEntry>,
    total_bytes: usize,
    next_seq: u64,
}

impl MemIconLru {
    fn get(&mut self, key: IconCacheKey) -> Option<Arc<StraightIconRgba>> {
        let entry = self.entries.get_mut(&key)?;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        entry.seq = self.next_seq;
        Some(Arc::clone(&entry.icon))
    }

    fn insert(&mut self, key: IconCacheKey, icon: Arc<StraightIconRgba>) {
        let bytes = icon.pixels.len();
        if bytes > MEM_ICON_LRU_MAX_BYTES {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
        }
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        self.entries.insert(
            key,
            MemIconLruEntry {
                icon,
                bytes,
                seq: self.next_seq,
            },
        );
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        while self.total_bytes > MEM_ICON_LRU_MAX_BYTES && self.entries.len() > 1 {
            let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.seq)
                .map(|(&k, _)| k)
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    fn trim_to_bytes(&mut self, max_bytes: usize) {
        if max_bytes == 0 {
            self.entries.clear();
            self.entries.shrink_to_fit();
            self.total_bytes = 0;
            return;
        }
        let mut evicted = false;
        while self.total_bytes > max_bytes && !self.entries.is_empty() {
            let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.seq)
                .map(|(&k, _)| k)
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                evicted = true;
            }
        }
        if evicted && self.entries.capacity() > self.entries.len().saturating_mul(2).max(16) {
            self.entries.shrink_to_fit();
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

#[derive(Default)]
struct ShortStatCache {
    entries: HashMap<String, (u128, u64, Instant)>,
}

impl ShortStatCache {
    fn stat(&mut self, path: &Path) -> (u128, u64) {
        let raw = path.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("shell:") {
            return (0, 0);
        }
        let key = trimmed.to_ascii_lowercase();
        let now = Instant::now();
        if let Some(&(mtime_ns, size, cached_at)) = self.entries.get(&key)
            && now.saturating_duration_since(cached_at) < STAT_CACHE_TTL
        {
            return (mtime_ns, size);
        }
        let (mtime_ns, size) = file_mtime_and_size(path);
        if self.entries.len() >= STAT_CACHE_MAX_ENTRIES {
            self.entries
                .retain(|_, (_, _, ts)| now.saturating_duration_since(*ts) < STAT_CACHE_TTL);
            if self.entries.len() >= STAT_CACHE_MAX_ENTRIES {
                self.entries.clear();
            }
        }
        self.entries.insert(key, (mtime_ns, size, now));
        (mtime_ns, size)
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Result of a synchronous non-blocking Tier-1/Tier-2 icon lookup on the UI thread.
#[derive(Debug, Clone)]
pub enum DockIconLookup {
    /// Warm binary disk cache hit: ready for immediate GPU upload (`< 1 ms`, zero COM/GDI).
    Hit(StraightIconRgba),
    /// Disk cache miss: carries an instant procedural placeholder icon for Frame-0 rendering while
    /// the background STA COM worker extracts and persists the real icon asynchronously.
    Pending(StraightIconRgba),
}

/// Identifies which Dock slot a completed asynchronous icon extraction belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DockIconReadyKind {
    App { app_id: String, style_hash: u64 },
    RecycleBin { is_empty: bool },
    Folder { key: String },
}

/// Completed background icon extraction delivered over [`AsyncDockIconLoader`]'s `mpsc` channel.
#[derive(Debug, Clone)]
pub struct DockIconReady {
    pub kind: DockIconReadyKind,
    /// Extracted normalized straight-alpha RGBA8 icon, or `None` if all extraction tiers failed.
    pub icon: Option<StraightIconRgba>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct InFlightKey {
    kind: DockIconReadyKind,
    cache_key: IconCacheKey,
}

#[derive(Debug,Clone,Copy)]
pub struct DockIconStyle {
    pub tiles: bool,
    pub dark: bool,
    pub mac_icons: bool,
}

enum IconLoaderJob {
    App {
        entry: DockAppEntry,
        target_px: u32,
        style: DockIconStyle,
        custom_override: Option<PathBuf>,
        style_hash: u64,
        cache_key: IconCacheKey,
        persist: bool,
    },
    RecycleBin {
        is_empty: bool,
        target_px: u32,
        cache_key: IconCacheKey,
    },
    Folder {
        key: String,
        path: PathBuf,
        target_px: u32,
        cache_key: IconCacheKey,
    },
    #[cfg(test)]
    TestPanic {
        app_id: String,
        style_hash: u64,
        cache_key: IconCacheKey,
    },
}

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Two-tier non-blocking Dock icon loader combining an ultra-fast binary [`DiskIconCache`] with
/// a dedicated STA COM background worker thread and a bounded `mpsc` completion channel.
pub struct AsyncDockIconLoader {
    cache: DiskIconCache,
    mem_lru: Arc<Mutex<MemIconLru>>,
    stat_cache: Mutex<ShortStatCache>,
    req_tx: Mutex<Option<mpsc::SyncSender<IconLoaderJob>>>,
    res_rx: Mutex<mpsc::Receiver<DockIconReady>>,
    in_flight: Arc<Mutex<HashSet<InFlightKey>>>,
    on_ready_wake: Arc<Mutex<Option<WakeCallback>>>,
    pub(super) ready_count: Arc<AtomicUsize>,
}

impl AsyncDockIconLoader {
    /// Starts an [`AsyncDockIconLoader`] backed by `%LOCALAPPDATA%\rune-mac-shell\icon_cache\`
    /// (falling back to `%TEMP%\rune-mac-shell-icon-cache` if `LOCALAPPDATA` is unavailable).
    pub fn start_default() -> Self {
        let cache = DiskIconCache::open_default().unwrap_or_else(|| {
            DiskIconCache::new(std::env::temp_dir().join("rune-mac-shell-icon-cache"))
        });
        Self::start_with_cache(cache)
    }

    /// Starts an [`AsyncDockIconLoader`] backed by a custom [`DiskIconCache`] directory.
    pub fn start_with_cache(cache: DiskIconCache) -> Self {
        let (req_tx, req_rx) = mpsc::sync_channel::<IconLoaderJob>(ICON_LOADER_CHANNEL_CAPACITY);
        let (res_tx, res_rx) = mpsc::sync_channel::<DockIconReady>(ICON_LOADER_CHANNEL_CAPACITY);
        let mem_lru = Arc::new(Mutex::new(MemIconLru::default()));
        let in_flight = Arc::new(Mutex::new(HashSet::<InFlightKey>::new()));
        let on_ready_wake: Arc<Mutex<Option<WakeCallback>>> = Arc::new(Mutex::new(None));
        let ready_count = Arc::new(AtomicUsize::new(0));

        let worker_cache = cache.clone();
        let worker_lru = Arc::clone(&mem_lru);
        let worker_in_flight = Arc::clone(&in_flight);
        let worker_wake = Arc::clone(&on_ready_wake);
        let worker_ready_count = Arc::clone(&ready_count);

        let _ = thread::Builder::new()
            .name("shell-win32-icon-loader".into())
            .spawn(move || {
                let com = ComGuard::init_sta();
                while let Ok(job) = req_rx.recv() {
                    if is_process_shutting_down() {
                        break;
                    }
                    let (ready, flight_key) =
                        execute_icon_job_isolated(&worker_cache, &worker_lru, job);
                    {
                        let mut guard = worker_in_flight
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        guard.remove(&flight_key);
                    }
                    match res_tx.try_send(ready) {
                        Ok(()) => {
                            worker_ready_count.fetch_add(1, Ordering::AcqRel);
                        }
                        Err(err) => {
                            crate::log_warn(format!(
                                "async dock icon loader completion send failed: {err}"
                            ));
                        }
                    }
                    let wake = worker_wake
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if let Some(cb) = wake {
                        cb();
                    }
                }
                if is_process_shutting_down() {
                    std::mem::forget(com);
                }
            });

        Self {
            cache,
            mem_lru,
            stat_cache: Mutex::new(ShortStatCache::default()),
            req_tx: Mutex::new(Some(req_tx)),
            res_rx: Mutex::new(res_rx),
            in_flight,
            on_ready_wake,
            ready_count,
        }
    }

    fn read_cached_straight(&self, key: IconCacheKey) -> Option<StraightIconRgba> {
        if let Some(hit) = self
            .mem_lru
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
        {
            return Some((*hit).clone());
        }
        let disk_hit = self.cache.read_straight(key)?;
        self.mem_lru
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, Arc::new(disk_hit.clone()));
        Some(disk_hit)
    }

    /// Registers a wake callback invoked whenever the STA background worker finishes an icon
    /// extraction and pushes a [`DockIconReady`] item onto the completion channel.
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

    /// Returns a reference to the backing [`DiskIconCache`].
    pub fn disk_cache(&self) -> &DiskIconCache {
        &self.cache
    }

    /// Non-blocking Tier-1/Tier-2 lookup for a Dock application entry:
    /// - Returns [`DockIconLookup::Hit`] immediately (`< 1 ms`) on binary disk cache hit.
    /// - On miss, deduplicates and enqueues STA background extraction, returning
    ///   [`DockIconLookup::Pending`] with the built-in procedural placeholder immediately.
    pub fn resolve_or_enqueue_app(
        &self,
        entry: &DockAppEntry,
        target_px: u32,
        icon_tiles: bool,
        custom_override: Option<&Path>,
        style_hash: u64,
    ) -> DockIconLookup {
        self.resolve_styled_app(entry,target_px,DockIconStyle{tiles:icon_tiles,dark:false,mac_icons:true},custom_override,style_hash)
    }

    pub fn resolve_styled_app(&self,entry:&DockAppEntry,target_px:u32,style:DockIconStyle,custom_override:Option<&Path>,style_hash:u64)->DockIconLookup {
        let px=target_px.max(16);
        let mut cache_key = {
            let mut stat = self.stat_cache.lock().unwrap_or_else(|e| e.into_inner());
            IconCacheKey::for_dock_entry_with_stat(
                entry,
                px,
                style.tiles,
                custom_override,
                |p| stat.stat(p),
            )
        };
        cache_key.0 ^= (u128::from(style.dark)<<126) | (u128::from(!style.mac_icons)<<127);
        if custom_override.is_none()
            && style.mac_icons
            && crate::icons::dock_art::is_mac_styled_app(entry)
            && !crate::icons::dock_art::is_file_manager(entry)
        {
            cache_key.0 ^= 0x4d41_435f_4943_4f4e_0000_0000_0000_0002_u128;
        }
        let persist = dock_entry_is_disk_cacheable(entry, custom_override);

        if persist && let Some(hit) = self.read_cached_straight(cache_key) {
            return DockIconLookup::Hit(hit);
        }

        let kind = DockIconReadyKind::App {
            app_id: entry.app_id.clone(),
            style_hash,
        };
        self.enqueue_if_needed(
            InFlightKey { kind, cache_key },
            IconLoaderJob::App {
                entry: entry.clone(),
                target_px: px,
                style,
                custom_override: custom_override.map(Path::to_path_buf),
                style_hash,
                cache_key,
                persist,
            },
        );

        DockIconLookup::Pending(default_placeholder_app_icon_straight().clone())
    }

    /// Non-blocking Tier-1/Tier-2 lookup for the Dock Recycle Bin stock icon (`empty` / `full`).
    pub fn resolve_or_enqueue_recycle_bin(&self, is_empty: bool, target_px: u32) -> DockIconLookup {
        let px = target_px.max(16);
        let cache_key = IconCacheKey::for_recycle_bin(is_empty, px);
        if let Some(hit) = self.read_cached_straight(cache_key) {
            return DockIconLookup::Hit(hit);
        }

        let kind = DockIconReadyKind::RecycleBin { is_empty };
        self.enqueue_if_needed(
            InFlightKey { kind, cache_key },
            IconLoaderJob::RecycleBin {
                is_empty,
                target_px: px,
                cache_key,
            },
        );

        DockIconLookup::Pending(default_placeholder_recycle_bin_icon_straight().clone())
    }

    /// Non-blocking Tier-1/Tier-2 lookup for a Dock folder stack icon (e.g. Downloads Stack).
    pub fn resolve_or_enqueue_folder(
        &self,
        key: impl Into<String>,
        path: &Path,
        target_px: u32,
    ) -> DockIconLookup {
        let px = target_px.max(16);
        let key_str = key.into();
        let cache_key = {
            let mut stat = self.stat_cache.lock().unwrap_or_else(|e| e.into_inner());
            IconCacheKey::for_folder_with_stat(path, px, |p| stat.stat(p))
        };
        if let Some(hit) = self.read_cached_straight(cache_key) {
            return DockIconLookup::Hit(hit);
        }

        let kind = DockIconReadyKind::Folder {
            key: key_str.clone(),
        };
        self.enqueue_if_needed(
            InFlightKey { kind, cache_key },
            IconLoaderJob::Folder {
                key: key_str,
                path: path.to_path_buf(),
                target_px: px,
                cache_key,
            },
        );

        DockIconLookup::Pending(default_placeholder_folder_icon_straight().clone())
    }

    fn enqueue_if_needed(&self, flight_key: InFlightKey, job: IconLoaderJob) {
        {
            let mut guard = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.insert(flight_key.clone()) {
                return;
            }
        }
        let send_err: Option<String> = {
            let guard = self.req_tx.lock().unwrap_or_else(|e| e.into_inner());
            match guard.as_ref() {
                Some(tx) => match tx.try_send(job) {
                    Ok(()) => None,
                    Err(err) => Some(err.to_string()),
                },
                None => Some("loader channel closed".to_string()),
            }
        };
        if let Some(err) = send_err {
            crate::log_warn(format!(
                "async dock icon loader enqueue failed for {:?}: {err}",
                flight_key.kind
            ));
            let mut guard = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(&flight_key);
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

    /// Non-blocking poll for a single ready icon from the STA worker channel.
    pub fn try_recv_ready(&self) -> Option<DockIconReady> {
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

    /// Non-blocking drain of all ready icons currently queued in the `mpsc` channel.
    pub fn drain_ready(&self) -> Vec<DockIconReady> {
        let rx = self.res_rx.lock().unwrap_or_else(|e| e.into_inner());
        let mut ready = Vec::new();
        while let Ok(item) = rx.try_recv() {
            ready.push(item);
        }
        self.decrement_ready_count(ready.len());
        ready
    }

    /// Trims the in-memory straight-alpha icon LRU down to at most `max_bytes` (evicting
    /// least-recently-used icons first; `0` clears and shrinks the table).
    pub fn trim_mem_lru(&self, max_bytes: usize) {
        self.mem_lru
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim_to_bytes(max_bytes);
    }

    /// Clears the in-flight deduplication set and in-memory caches (useful after manual global icon invalidation).
    pub fn clear_in_flight(&self) {
        self.in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.mem_lru
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.stat_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    #[cfg(test)]
    pub(super) fn enqueue_panic_probe_for_test(&self, app_id: &str, style_hash: u64) {
        let kind = DockIconReadyKind::App {
            app_id: app_id.to_string(),
            style_hash,
        };
        let cache_key = IconCacheKey::from_file_parts(app_id, 0, 0, 64, false);
        self.enqueue_if_needed(
            InFlightKey { kind, cache_key },
            IconLoaderJob::TestPanic {
                app_id: app_id.to_string(),
                style_hash,
                cache_key,
            },
        );
    }
}

impl Drop for AsyncDockIconLoader {
    fn drop(&mut self) {
        *self.req_tx.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn job_identity(job: &IconLoaderJob) -> (DockIconReadyKind, InFlightKey) {
    match job {
        IconLoaderJob::App {
            entry,
            style_hash,
            cache_key,
            ..
        } => {
            let kind = DockIconReadyKind::App {
                app_id: entry.app_id.clone(),
                style_hash: *style_hash,
            };
            let flight_key = InFlightKey {
                kind: kind.clone(),
                cache_key: *cache_key,
            };
            (kind, flight_key)
        }
        IconLoaderJob::RecycleBin {
            is_empty,
            cache_key,
            ..
        } => {
            let kind = DockIconReadyKind::RecycleBin {
                is_empty: *is_empty,
            };
            let flight_key = InFlightKey {
                kind: kind.clone(),
                cache_key: *cache_key,
            };
            (kind, flight_key)
        }
        IconLoaderJob::Folder { key, cache_key, .. } => {
            let kind = DockIconReadyKind::Folder { key: key.clone() };
            let flight_key = InFlightKey {
                kind: kind.clone(),
                cache_key: *cache_key,
            };
            (kind, flight_key)
        }
        #[cfg(test)]
        IconLoaderJob::TestPanic {
            app_id,
            style_hash,
            cache_key,
        } => {
            let kind = DockIconReadyKind::App {
                app_id: app_id.clone(),
                style_hash: *style_hash,
            };
            let flight_key = InFlightKey {
                kind: kind.clone(),
                cache_key: *cache_key,
            };
            (kind, flight_key)
        }
    }
}

fn execute_icon_job_pixels(
    cache: &DiskIconCache,
    mem_lru: &Mutex<MemIconLru>,
    job: IconLoaderJob,
) -> Option<StraightIconRgba> {
    match job {
        IconLoaderJob::App {
            entry,
            target_px,
            style,
            custom_override,
            cache_key,
            persist,
            ..
        } => {
            let extracted_pm: Option<IconRgba> = if let Some(ref custom_path) = custom_override
                && let Ok(custom) = load_custom_icon_from_path(custom_path, target_px)
            {
                Some(custom)
            } else if entry
                .app_id
                .trim()
                .eq_ignore_ascii_case(crate::window_tracker::OWN_APP_ID_FILES)
            {
                Some(crate::icons::dock_art::finder(target_px))
            } else if style.mac_icons
                && let Some(mac_icon) =
                    crate::icons::dock_art::render_mac_styled_icon(&entry, target_px)
            {
                Some(mac_icon)
            } else if entry
                .app_id
                .trim()
                .eq_ignore_ascii_case(APPS_LAUNCHER_APP_ID)
            {
                Some(build_apps_launcher_icon_bleed(target_px))
            } else {
                if style.tiles {
                    extract_icon_for_app(&entry, DEFAULT_ICON_SIZE.max(target_px))
                        .ok()
                        .map(|raw| apply_dock_tile(&raw, target_px, style.dark))
                } else {
                    extract_icon_for_app_native(&entry, target_px).ok()
                }
            };

            let straight = extracted_pm.map(|pm| StraightIconRgba::from_premultiplied(&pm));
            if persist && let Some(ref ic) = straight {
                let _ = cache.write_straight(cache_key, ic);
                mem_lru
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(cache_key, Arc::new(ic.clone()));
            }
            straight
        }
        IconLoaderJob::RecycleBin {
            is_empty,
            target_px,
            cache_key,
        } => {
            let image = crate::icons::dock_art::wastebasket(target_px, is_empty);
            let straight = Some(StraightIconRgba::from_premultiplied(&image));
            if let Some(ref ic) = straight {
                let _ = cache.write_straight(cache_key, ic);
                mem_lru
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(cache_key, Arc::new(ic.clone()));
            }
            straight
        }
        IconLoaderJob::Folder {
            path,
            target_px,
            cache_key,
            ..
        } => {
            let straight = if path.exists() {
                extract_icon_from_path(&path, target_px)
                    .ok()
                    .map(|pm| StraightIconRgba::from_premultiplied(&pm))
            } else {
                None
            };
            if let Some(ref ic) = straight {
                let _ = cache.write_straight(cache_key, ic);
                mem_lru
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(cache_key, Arc::new(ic.clone()));
            }
            straight
        }
        #[cfg(test)]
        IconLoaderJob::TestPanic { app_id, .. } => {
            panic!("intentional test panic for {app_id}");
        }
    }
}

fn execute_icon_job_isolated(
    cache: &DiskIconCache,
    mem_lru: &Mutex<MemIconLru>,
    job: IconLoaderJob,
) -> (DockIconReady, InFlightKey) {
    let (kind, flight_key) = job_identity(&job);
    let icon = match catch_unwind(AssertUnwindSafe(|| {
        execute_icon_job_pixels(cache, mem_lru, job)
    })) {
        Ok(icon) => icon,
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&'static str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            crate::log_error(format!(
                "async dock icon loader panicked on {kind:?}: {msg}"
            ));
            None
        }
    };
    (DockIconReady { kind, icon }, flight_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_straight_icon(side: u32, fill: u8) -> Arc<StraightIconRgba> {
        Arc::new(StraightIconRgba {
            width: side,
            height: side,
            pixels: vec![fill; (side as usize) * (side as usize) * 4],
        })
    }

    #[test]
    fn mem_icon_lru_enforces_4_mib_budget_and_trims_oldest_first() {
        assert_eq!(MEM_ICON_LRU_MAX_BYTES, 4 * 1024 * 1024);
        let mut lru = MemIconLru::default();

        // Each 256x256 RGBA icon is 256 KiB; 16 entries fill the 4 MiB ceiling exactly.
        for i in 0..16u128 {
            lru.insert(IconCacheKey(i + 1), make_straight_icon(256, i as u8));
        }
        assert_eq!(lru.entries.len(), 16);
        assert_eq!(lru.total_bytes, MEM_ICON_LRU_MAX_BYTES);

        // Touch key 1 so key 2 becomes least recently used.
        assert!(lru.get(IconCacheKey(1)).is_some());
        lru.insert(IconCacheKey(17), make_straight_icon(256, 17));
        assert_eq!(lru.entries.len(), 16);
        assert!(lru.total_bytes <= MEM_ICON_LRU_MAX_BYTES);
        assert!(lru.get(IconCacheKey(1)).is_some(), "recently touched key must survive");
        assert!(lru.get(IconCacheKey(2)).is_none(), "oldest untouched key must evict");
        assert!(lru.get(IconCacheKey(17)).is_some());

        // Trimming to 512 KiB keeps only the 2 most recently used entries (1 and 17).
        lru.trim_to_bytes(512 * 1024);
        assert_eq!(lru.entries.len(), 2);
        assert_eq!(lru.total_bytes, 512 * 1024);
        assert!(lru.get(IconCacheKey(1)).is_some());
        assert!(lru.get(IconCacheKey(17)).is_some());

        // Trimming to 0 clears everything cleanly.
        lru.trim_to_bytes(0);
        assert!(lru.entries.is_empty());
        assert_eq!(lru.total_bytes, 0);
    }

    #[test]
    fn async_dock_icon_loader_trim_mem_lru_releases_cached_entries() {
        let dir = std::env::temp_dir().join(format!(
            "rune-async-loader-trim-lru-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let loader = AsyncDockIconLoader::start_with_cache(DiskIconCache::new(dir.clone()));
        {
            let mut lru = loader.mem_lru.lock().unwrap();
            lru.insert(IconCacheKey(10), make_straight_icon(256, 10));
            lru.insert(IconCacheKey(11), make_straight_icon(256, 11));
            lru.insert(IconCacheKey(12), make_straight_icon(256, 12));
        }

        loader.trim_mem_lru(256 * 1024);
        {
            let mut lru = loader.mem_lru.lock().unwrap();
            assert_eq!(lru.entries.len(), 1);
            assert_eq!(lru.total_bytes, 256 * 1024);
            assert!(lru.get(IconCacheKey(12)).is_some());
        }

        loader.trim_mem_lru(0);
        {
            let lru = loader.mem_lru.lock().unwrap();
            assert!(lru.entries.is_empty());
            assert_eq!(lru.total_bytes, 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
