use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};

use crate::is_process_shutting_down;
use crate::tray::{decode_png_bytes_wic, encode_bgra_png_wic};

use super::snapshot::{WindowBgraSnapshot, rgba_to_bgra_opaque};

const DEFAULT_CACHE_MAX_ENTRIES: usize = 16;
const DEFAULT_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DISK_CACHE_FILES: usize = 32;

struct AsyncDiskPersistInner {
    pending: HashMap<isize, WindowBgraSnapshot>,
    order: VecDeque<isize>,
    in_flight: Option<(isize, WindowBgraSnapshot)>,
    cancelled_in_flight: HashSet<isize>,
    shutdown: bool,
    worker_started: bool,
}

struct AsyncDiskPersistState {
    dir: PathBuf,
    inner: Mutex<AsyncDiskPersistInner>,
    cv: Condvar,
}

struct AsyncDiskPersister {
    state: Arc<AsyncDiskPersistState>,
    worker_handle: Mutex<Option<JoinHandle<()>>>,
}

impl AsyncDiskPersister {
    fn new(dir: PathBuf) -> Self {
        Self {
            state: Arc::new(AsyncDiskPersistState {
                dir,
                inner: Mutex::new(AsyncDiskPersistInner {
                    pending: HashMap::new(),
                    order: VecDeque::new(),
                    in_flight: None,
                    cancelled_in_flight: HashSet::new(),
                    shutdown: false,
                    worker_started: false,
                }),
                cv: Condvar::new(),
            }),
            worker_handle: Mutex::new(None),
        }
    }

    fn ensure_worker_started_locked(&self, guard: &mut AsyncDiskPersistInner) {
        if guard.worker_started || guard.shutdown {
            return;
        }
        let state = Arc::clone(&self.state);
        if let Ok(handle) = std::thread::Builder::new()
            .name("shell-win32-genie-disk-writer".into())
            .spawn(move || run_genie_disk_writer_loop(state))
        {
            guard.worker_started = true;
            if let Ok(mut slot) = self.worker_handle.lock() {
                *slot = Some(handle);
            }
        }
    }

    fn enqueue(&self, hwnd: isize, snap: WindowBgraSnapshot) {
        let mut guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.cancelled_in_flight.remove(&hwnd);
        if !guard.pending.contains_key(&hwnd) {
            guard.order.push_back(hwnd);
        }
        guard.pending.insert(hwnd, snap);
        self.ensure_worker_started_locked(&mut guard);
        self.state.cv.notify_one();
    }

    fn peek_pending(&self, hwnd: isize) -> Option<WindowBgraSnapshot> {
        let guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(snap) = guard.pending.get(&hwnd) {
            return Some(snap.clone());
        }
        if let Some((in_flight_hwnd, snap)) = guard.in_flight.as_ref()
            && *in_flight_hwnd == hwnd
            && !guard.cancelled_in_flight.contains(&hwnd)
        {
            return Some(snap.clone());
        }
        None
    }

    fn cancel(&self, hwnd: isize) {
        let mut guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending.remove(&hwnd);
        guard.order.retain(|&h| h != hwnd);
        if guard
            .in_flight
            .as_ref()
            .is_some_and(|(in_flight_hwnd, _)| *in_flight_hwnd == hwnd)
        {
            guard.cancelled_in_flight.insert(hwnd);
        }
    }

    fn flush(&self) {
        let mut guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
        while (!guard.pending.is_empty() || guard.in_flight.is_some()) && !guard.shutdown {
            guard = self.state.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Drop for AsyncDiskPersister {
    fn drop(&mut self) {
        if is_process_shutting_down() {
            return;
        }
        {
            let mut guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            self.state.cv.notify_all();
        }
        if let Ok(mut slot) = self.worker_handle.lock()
            && let Some(handle) = slot.take()
        {
            let _ = handle.join();
        }
    }
}

fn run_genie_disk_writer_loop(state: Arc<AsyncDiskPersistState>) {
    let com = crate::ComGuard::init_sta();
    loop {
        let job = {
            let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(hwnd) = guard.order.pop_front() {
                    if let Some(snap) = guard.pending.remove(&hwnd) {
                        guard.in_flight = Some((hwnd, snap.clone()));
                        guard.cancelled_in_flight.remove(&hwnd);
                        break Some((hwnd, snap));
                    }
                    continue;
                }
                if guard.shutdown {
                    break None;
                }
                guard = state.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some((hwnd, snap)) = job else {
            break;
        };

        if snap.width > 0
            && snap.height > 0
            && let Ok(png_bytes) = encode_bgra_png_wic(snap.width, snap.height, &snap.bgra)
        {
            let cancelled = {
                let guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.cancelled_in_flight.contains(&hwnd)
            };
            if !cancelled {
                let _ = std::fs::create_dir_all(&state.dir);
                GenieSnapshotCache::remove_disk_files_for_hwnd(&state.dir, hwnd);
                let path = GenieSnapshotCache::disk_path(&state.dir, hwnd, &snap);
                let _ = std::fs::write(&path, png_bytes);
                let cancelled_after = {
                    let guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
                    guard.cancelled_in_flight.contains(&hwnd)
                };
                if cancelled_after {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }

        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.in_flight = None;
        guard.cancelled_in_flight.remove(&hwnd);
        state.cv.notify_all();
    }
    if is_process_shutting_down() {
        std::mem::forget(com);
    }
}

/// Bounded LRU snapshot cache with optional async WIC PNG disk persistence for minimized windows.
pub struct GenieSnapshotCache {
    entries: HashMap<isize, WindowBgraSnapshot>,
    max_entries: usize,
    max_bytes: usize,
    cache_dir: Option<PathBuf>,
    persister: Option<AsyncDiskPersister>,
    next_seq: u64,
}

impl Default for GenieSnapshotCache {
    fn default() -> Self {
        let mut cache = Self::new(
            DEFAULT_CACHE_MAX_ENTRIES,
            DEFAULT_CACHE_MAX_BYTES,
            default_genie_cache_dir(),
        );
        let _ = cache.prune_dead_windows();
        cache
    }
}

/// Returns `true` when `hwnd` is a non-null, currently valid Win32 `HWND` (`IsWindow`).
#[inline]
pub fn is_live_window(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { IsWindow(Some(HWND(hwnd as *mut c_void))) }.as_bool()
}

fn is_live_window_matching_pid(hwnd: isize, expected_pid: u32) -> bool {
    if !is_live_window(hwnd) {
        return false;
    }
    if expected_pid == 0 {
        return true;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(HWND(hwnd as *mut c_void), Some(&mut pid));
    }
    pid == expected_pid
}

/// Returns `true` when `hwnd` currently belongs to a live OS window owned by a different PID than
/// `expected_pid` (meaning Windows recycled `hwnd` to another process after snapshot capture).
fn is_pid_mismatched_on_live_window(hwnd: isize, expected_pid: u32) -> bool {
    if expected_pid == 0 || !is_live_window(hwnd) {
        return false;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(HWND(hwnd as *mut c_void), Some(&mut pid));
    }
    pid != 0 && pid != expected_pid
}

fn default_genie_cache_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("rune-mac-shell").join("genie_cache"))
}

impl GenieSnapshotCache {
    /// Creates a cache bounded by `max_entries` and `max_bytes`, optionally spilling to `cache_dir`.
    pub fn new(max_entries: usize, max_bytes: usize, cache_dir: Option<PathBuf>) -> Self {
        let persister = cache_dir.clone().map(AsyncDiskPersister::new);
        Self {
            entries: HashMap::new(),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1024),
            cache_dir,
            persister,
            next_seq: 1,
        }
    }

    /// Stores an in-memory pre-captured snapshot for an open external window WITHOUT flushing PNG
    /// bytes to disk until/unless the window actually minimizes via [`Self::promote_to_minimized`].
    pub fn insert_pre_capture(&mut self, hwnd: isize, mut snapshot: WindowBgraSnapshot) {
        snapshot.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        self.entries.insert(hwnd, snapshot);
        self.evict_if_needed();
    }

    /// Inserts `snapshot` into RAM immediately and returns `(cache_dir, snapshot)` when disk
    /// persistence is configured so callers on the animation thread can encode/write PNGs off-thread.
    pub fn insert_ram_only(
        &mut self,
        hwnd: isize,
        mut snapshot: WindowBgraSnapshot,
    ) -> Option<(PathBuf, WindowBgraSnapshot)> {
        snapshot.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        let disk_job = self
            .cache_dir
            .as_ref()
            .filter(|_| snapshot.width > 0 && snapshot.height > 0)
            .map(|dir| (dir.clone(), snapshot.clone()));
        self.entries.insert(hwnd, snapshot);
        self.evict_if_needed();
        disk_job
    }

    /// Promotes an existing RAM pre-capture for `hwnd` to minimized storage without blocking on
    /// synchronous WIC PNG encoding, returning `(cache_dir, snapshot)` for async disk persistence.
    pub fn promote_to_minimized_ram_only(
        &mut self,
        hwnd: isize,
    ) -> Option<(PathBuf, WindowBgraSnapshot)> {
        let mut existing = self.entries.get_key_value(&hwnd)?.1.clone();
        if is_pid_mismatched_on_live_window(hwnd, existing.pid) {
            self.remove(hwnd);
            return None;
        }
        existing.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        let disk_job = self
            .cache_dir
            .as_ref()
            .filter(|_| existing.width > 0 && existing.height > 0)
            .map(|dir| (dir.clone(), existing.clone()));
        self.entries.insert(hwnd, existing);
        disk_job
    }

    /// Encodes and writes `snap` as a WIC PNG into `dir` for `hwnd`. Designed to be called from
    /// a background worker thread off the Genie animation loop.
    pub fn persist_snapshot_to_disk_dir(dir: &Path, hwnd: isize, snap: &WindowBgraSnapshot) {
        if snap.width == 0 || snap.height == 0 {
            return;
        }
        let Ok(png_bytes) = encode_bgra_png_wic(snap.width, snap.height, &snap.bgra) else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        Self::remove_disk_files_for_hwnd(dir, hwnd);
        let path = Self::disk_path(dir, hwnd, snap);
        let _ = std::fs::write(path, png_bytes);
    }

    /// Inserts `snapshot` for `hwnd`, enforces LRU/byte limits, and queues async WIC PNG disk write.
    pub fn insert(&mut self, hwnd: isize, mut snapshot: WindowBgraSnapshot) {
        snapshot.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        self.persist_to_disk(hwnd, &snapshot);
        self.entries.insert(hwnd, snapshot);
        self.evict_if_needed();
    }

    /// Promotes an existing RAM pre-capture for `hwnd` to minimized storage (persisting WIC PNG).
    pub fn promote_to_minimized(&mut self, hwnd: isize) -> Option<WindowBgraSnapshot> {
        let mut existing = self.entries.get_key_value(&hwnd)?.1.clone();
        if is_pid_mismatched_on_live_window(hwnd, existing.pid) {
            self.remove(hwnd);
            return None;
        }
        existing.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        self.persist_to_disk(hwnd, &existing);
        self.entries.insert(hwnd, existing.clone());
        Some(existing)
    }

    /// Read-only in-memory snapshot peek (zero disk I/O, no LRU mutation) validating PID match.
    pub fn peek_ram(&self, hwnd: isize) -> Option<WindowBgraSnapshot> {
        let (_, existing) = self.entries.get_key_value(&hwnd)?;
        if is_pid_mismatched_on_live_window(hwnd, existing.pid) {
            return None;
        }
        Some(existing.clone())
    }

    /// Read-only preview lookup (RAM first, then pending async queue, then WIC PNG disk fallback)
    /// without mutating LRU state, intended for Window Fan background thumbnail workers showing
    /// minimized window previews.
    pub fn load_preview(&self, hwnd: isize) -> Option<WindowBgraSnapshot> {
        if let Some(ram) = self.peek_ram(hwnd) {
            return Some(ram);
        }
        if self.entries.contains_key(&hwnd) {
            return None;
        }
        if let Some(pending) = self.persister.as_ref().and_then(|p| p.peek_pending(hwnd)) {
            if !is_pid_mismatched_on_live_window(hwnd, pending.pid) {
                return Some(pending);
            }
            return None;
        }
        self.load_from_disk(hwnd)
    }

    /// Retrieves a cached snapshot from RAM first, falling back to the async persist queue or
    /// WIC PNG disk cache if present.
    pub fn lookup(&mut self, hwnd: isize) -> Option<WindowBgraSnapshot> {
        if let Some((_, existing)) = self.entries.get_key_value(&hwnd)
            && !is_pid_mismatched_on_live_window(hwnd, existing.pid)
        {
            return Some(existing.clone());
        }
        if self.entries.contains_key(&hwnd) {
            self.remove(hwnd);
            return None;
        }
        if let Some(pending) = self.persister.as_ref().and_then(|p| p.peek_pending(hwnd)) {
            if is_pid_mismatched_on_live_window(hwnd, pending.pid) {
                self.remove(hwnd);
                return None;
            }
            self.entries.insert(hwnd, pending.clone());
            self.evict_if_needed();
            return Some(pending);
        }
        let loaded = self.load_from_disk(hwnd)?;
        self.entries.insert(hwnd, loaded.clone());
        self.evict_if_needed();
        Some(loaded)
    }

    /// Removes any in-memory, queued, or disk-cached snapshot for `hwnd`.
    pub fn remove(&mut self, hwnd: isize) {
        self.entries.remove(&hwnd);
        if let Some(ref persister) = self.persister {
            persister.cancel(hwnd);
        }
        if let Some(ref dir) = self.cache_dir {
            Self::remove_disk_files_for_hwnd(dir, hwnd);
        }
    }

    /// Prunes closed `!IsWindow` HWNDs (and PID-reused HWNDs) from in-memory RAM cache ONLY
    /// without touching the filesystem (zero `read_dir` I/O when no minimized disk cache exists).
    pub fn prune_dead_ram_only(&mut self) -> usize {
        let dead_ram: Vec<isize> = self
            .entries
            .iter()
            .filter(|(hwnd, snap)| !is_live_window_matching_pid(**hwnd, snap.pid))
            .map(|(&hwnd, _)| hwnd)
            .collect();
        let removed = dead_ram.len();
        for hwnd in dead_ram {
            self.entries.remove(&hwnd);
        }
        removed
    }

    /// Waits until all queued asynchronous WIC PNG disk writes have finished hitting disk.
    pub fn flush_disk_writes(&self) {
        if let Some(ref persister) = self.persister {
            persister.flush();
        }
    }

    /// Prunes closed `!IsWindow` HWNDs (and PID-reused HWNDs) from both RAM and the WIC PNG disk
    /// cache directory, and caps total on-disk PNG count to [`MAX_DISK_CACHE_FILES`].
    pub fn prune_dead_windows(&mut self) -> usize {
        self.flush_disk_writes();
        let mut removed = self.prune_dead_ram_only();
        let Some(ref dir) = self.cache_dir else {
            return removed;
        };
        let Ok(read_dir) = std::fs::read_dir(dir) else {
            return removed;
        };
        let mut live_files: Vec<(PathBuf, SystemTime)> = Vec::new();
        for item in read_dir.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".png") {
                continue;
            }
            let stem = name.trim_end_matches(".png");
            let parts: Vec<&str> = stem.split('_').collect();
            let keep = if parts.len() == 6
                && let (Ok(hwnd), Ok(pid)) = (parts[0].parse::<isize>(), parts[1].parse::<u32>())
            {
                is_live_window_matching_pid(hwnd, pid)
            } else {
                false
            };
            if !keep {
                if std::fs::remove_file(&path).is_ok() {
                    removed += 1;
                }
            } else {
                let mtime = item
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                live_files.push((path, mtime));
            }
        }
        if live_files.len() > MAX_DISK_CACHE_FILES {
            live_files.sort_by_key(|(_, mtime)| *mtime);
            let excess = live_files.len() - MAX_DISK_CACHE_FILES;
            for (path, _) in live_files.into_iter().take(excess) {
                if std::fs::remove_file(path).is_ok() {
                    removed += 1;
                }
            }
        }
        removed
    }

    fn remove_disk_files_for_hwnd(dir: &Path, hwnd: isize) {
        if let Ok(read_dir) = std::fs::read_dir(dir) {
            let prefix = format!("{hwnd}_");
            for item in read_dir.flatten() {
                let name = item.file_name().to_string_lossy().into_owned();
                if name.starts_with(&prefix) && name.ends_with(".png") {
                    let _ = std::fs::remove_file(item.path());
                }
            }
        }
    }

    /// Returns total in-memory BGRA bytes across currently cached snapshots.
    pub fn total_bytes(&self) -> usize {
        self.entries.values().map(|s| s.bgra.len()).sum()
    }

    /// Returns number of currently held in-memory snapshots.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true if no snapshots are held in memory.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn evict_if_needed(&mut self) {
        while self.entries.len() > self.max_entries
            || (self.entries.len() > 1 && self.total_bytes() > self.max_bytes)
        {
            let oldest_key = self
                .entries
                .iter()
                .min_by_key(|(_, snap)| snap.seq)
                .map(|(&k, _)| k);
            let Some(victim) = oldest_key else {
                break;
            };
            self.entries.remove(&victim);
        }
    }

    fn persist_to_disk(&self, hwnd: isize, snap: &WindowBgraSnapshot) {
        let Some(ref persister) = self.persister else {
            return;
        };
        if snap.width == 0 || snap.height == 0 {
            return;
        }
        persister.enqueue(hwnd, snap.clone());
    }

    fn load_from_disk(&self, hwnd: isize) -> Option<WindowBgraSnapshot> {
        let dir = self.cache_dir.as_ref()?;
        let entries = std::fs::read_dir(dir).ok()?;
        let prefix = format!("{hwnd}_");
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with(&prefix) || !name.ends_with(".png") {
                continue;
            }
            let stem = name.trim_end_matches(".png");
            let parts: Vec<&str> = stem.split('_').collect();
            if parts.len() != 6 {
                continue;
            }
            let (Ok(pid), Ok(x_px), Ok(y_px), Ok(w_px), Ok(h_px)) = (
                parts[1].parse::<u32>(),
                parts[2].parse::<i32>(),
                parts[3].parse::<i32>(),
                parts[4].parse::<i32>(),
                parts[5].parse::<i32>(),
            ) else {
                continue;
            };
            if w_px <= 0 || h_px <= 0 {
                continue;
            }
            if is_pid_mismatched_on_live_window(hwnd, pid) {
                let _ = std::fs::remove_file(entry.path());
                continue;
            }
            let _com = crate::ComGuard::init_mta();
            let Ok(bytes) = std::fs::read(entry.path()) else {
                continue;
            };
            let Ok(decoded) = decode_png_bytes_wic(&bytes) else {
                continue;
            };
            let bgra = rgba_to_bgra_opaque(&decoded.pixels);
            return Some(WindowBgraSnapshot {
                bgra,
                width: decoded.width,
                height: decoded.height,
                x_px,
                y_px,
                w_px,
                h_px,
                pid,
                is_maximized: false,
                seq: 0,
                normal_rect_px: None,
            });
        }
        None
    }

    fn disk_path(dir: &Path, hwnd: isize, snap: &WindowBgraSnapshot) -> PathBuf {
        dir.join(format!(
            "{hwnd}_{}_{}_{}_{}_{}.png",
            snap.pid, snap.x_px, snap.y_px, snap.w_px, snap.h_px
        ))
    }
}
