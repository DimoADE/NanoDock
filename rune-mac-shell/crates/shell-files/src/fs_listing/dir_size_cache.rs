//! Volume-scoped LRU folder size cache with HDD seek-penalty fair serialization (`SR-P2-01`).

use std::collections::HashMap;
use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty,
};
use windows::core::PCWSTR;

use crate::model::path_ext::strip_extended_prefix;
use crate::ops::CancelToken;

use super::search::{FolderSizeResult, calculate_folder_size};

/// Default maximum cached directory size entries across all volumes (`SR-P2-01`).
pub const MAX_DIR_SIZE_CACHE_ENTRIES: usize = 16_384;

/// RAII wrapper for a Win32 volume device handle.
struct VolumeHandle(HANDLE);

impl Drop for VolumeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was returned by `CreateFileW` and is owned exclusively by this guard.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[derive(Debug, Clone)]
struct CacheEntry {
    result: FolderSizeResult,
    last_access: u64,
}

#[derive(Debug, Default)]
struct CacheState {
    volumes: HashMap<String, HashMap<String, CacheEntry>>,
    total_entries: usize,
}

/// Process-wide or engine-scoped volume-isolated LRU cache for recursive directory sizes,
/// paired with per-volume serialization locks for spinning HDDs (`SR-P2-01`).
pub struct DirSizeCache {
    max_entries: usize,
    clock: AtomicU64,
    state: Mutex<CacheState>,
    volume_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl Default for DirSizeCache {
    fn default() -> Self {
        Self::new()
    }
}

impl DirSizeCache {
    /// Creates a new volume-scoped LRU cache with the default `16_384` entry cap.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(MAX_DIR_SIZE_CACHE_ENTRIES)
    }

    /// Creates a new volume-scoped LRU cache bounded to `max_entries`.
    #[must_use]
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            clock: AtomicU64::new(1),
            state: Mutex::new(CacheState::default()),
            volume_locks: Mutex::new(HashMap::new()),
        }
    }

    /// Looks up a cached folder size for `path`, refreshing its LRU recency stamp on hit.
    #[must_use]
    pub fn get_cached(&self, path: &Path) -> Option<FolderSizeResult> {
        let (vol, key) = normalize_volume_and_key(path);
        let mut guard = self.state.lock().ok()?;
        let entry = guard.volumes.get_mut(&vol)?.get_mut(&key)?;
        entry.last_access = self.clock.fetch_add(1, Ordering::Relaxed);
        Some(entry.result.clone())
    }

    /// Inserts a completed `FolderSizeResult` into its volume partition, evicting the oldest
    /// entries when the global capacity limit is reached. Cancelled partial results are ignored.
    pub fn insert(&self, result: FolderSizeResult) {
        if result.cancelled {
            return;
        }
        let (vol, key) = normalize_volume_and_key(&result.path);
        let stamp = self.clock.fetch_add(1, Ordering::Relaxed);
        let Ok(mut guard) = self.state.lock() else {
            return;
        };

        let already_present = guard
            .volumes
            .get(&vol)
            .is_some_and(|map| map.contains_key(&key));

        if !already_present && guard.total_entries >= self.max_entries {
            evict_oldest_entries(&mut guard, self.max_entries);
        }

        let bucket = guard.volumes.entry(vol).or_default();
        let prev = bucket.insert(
            key,
            CacheEntry {
                result,
                last_access: stamp,
            },
        );
        if prev.is_none() {
            guard.total_entries += 1;
        }
    }

    /// Invalidates cached sizes for `path` and every ancestor directory on the same volume
    /// (called when files are created, modified, renamed, or deleted under `path`).
    pub fn invalidate_path_and_ancestors(&self, path: &Path) {
        let (vol, _) = normalize_volume_and_key(path);
        let clean = strip_extended_prefix(path);
        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        let (removed, bucket_empty) = {
            let Some(bucket) = guard.volumes.get_mut(&vol) else {
                return;
            };
            let mut removed = 0usize;
            let mut cursor: Option<&Path> = Some(clean.as_path());
            while let Some(cur) = cursor {
                let key = normalize_path_key(cur);
                if bucket.remove(&key).is_some() {
                    removed += 1;
                }
                let parent = cur.parent();
                if parent == Some(cur) {
                    break;
                }
                cursor = parent;
            }
            (removed, bucket.is_empty())
        };
        guard.total_entries = guard.total_entries.saturating_sub(removed);
        if bucket_empty {
            guard.volumes.remove(&vol);
        }
    }

    /// Evicts all cached entries belonging to the volume containing `path`.
    pub fn invalidate_volume(&self, path: &Path) {
        let (vol, _) = normalize_volume_and_key(path);
        if let Ok(mut guard) = self.state.lock()
            && let Some(bucket) = guard.volumes.remove(&vol)
        {
            guard.total_entries = guard.total_entries.saturating_sub(bucket.len());
        }
    }

    /// Clears all cached entries across all volumes.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.volumes.clear();
            guard.total_entries = 0;
        }
    }

    /// Returns the total number of cached directory size entries across all volumes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.state.lock().map_or(0, |g| g.total_entries)
    }

    /// Returns `true` when the cache holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the per-volume fair serialization mutex used to prevent HDD seek thrashing.
    #[must_use]
    pub fn volume_lock(&self, path: &Path) -> Arc<Mutex<()>> {
        let (vol, _) = normalize_volume_and_key(path);
        let Ok(mut locks) = self.volume_locks.lock() else {
            return Arc::new(Mutex::new(()));
        };
        Arc::clone(locks.entry(vol).or_insert_with(|| Arc::new(Mutex::new(()))))
    }

    /// Computes or retrieves the recursive folder size for `root`.
    ///
    /// - Returns immediately on LRU cache hit with zero disk I/O.
    /// - On spinning HDDs (`volume_has_seek_penalty(root) == true`), acquires the per-volume
    ///   serialization lock so concurrent folder-size jobs yield rather than thrash disk heads.
    /// - On SSDs/NVMe drives, runs concurrently without serialization overhead.
    pub fn calculate_folder_size_cached(
        &self,
        root: &Path,
        cancel: &CancelToken,
    ) -> io::Result<FolderSizeResult> {
        if let Some(hit) = self.get_cached(root) {
            return Ok(hit);
        }
        if cancel.is_cancelled() {
            return Ok(FolderSizeResult {
                path: root.to_path_buf(),
                total_bytes: 0,
                file_count: 0,
                dir_count: 0,
                cancelled: true,
            });
        }

        let hdd_lock = volume_has_seek_penalty(root).then(|| self.volume_lock(root));
        let _hdd_guard = if let Some(lock) = hdd_lock.as_ref() {
            let guard = lock.lock().ok();
            // Re-check cache and cancellation after waiting on the HDD queue.
            if let Some(hit) = self.get_cached(root) {
                return Ok(hit);
            }
            if cancel.is_cancelled() {
                return Ok(FolderSizeResult {
                    path: root.to_path_buf(),
                    total_bytes: 0,
                    file_count: 0,
                    dir_count: 0,
                    cancelled: true,
                });
            }
            guard
        } else {
            None
        };

        let result = calculate_folder_size(root, cancel)?;
        if !result.cancelled {
            self.insert(result.clone());
        }
        Ok(result)
    }
}

/// Returns the shared process-wide [`DirSizeCache`] singleton.
#[must_use]
pub fn shared_dir_size_cache() -> &'static DirSizeCache {
    static CACHE: OnceLock<DirSizeCache> = OnceLock::new();
    CACHE.get_or_init(DirSizeCache::new)
}

/// Queries Windows storage properties via `DeviceIoControl(IOCTL_STORAGE_QUERY_PROPERTY)` with
/// `StorageDeviceSeekPenaltyProperty` to determine whether `path` resides on a spinning HDD.
///
/// Results are cached per drive letter; UNC/non-drive paths or inaccessible volumes return `false`.
#[must_use]
pub fn volume_has_seek_penalty(path: &Path) -> bool {
    let Some(drive_letter) = extract_drive_letter(path) else {
        return false;
    };
    static PROBE_CACHE: OnceLock<Mutex<HashMap<u8, bool>>> = OnceLock::new();
    let cache = PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(&cached) = guard.get(&drive_letter)
    {
        return cached;
    }

    let has_penalty = probe_drive_seek_penalty(drive_letter);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(drive_letter, has_penalty);
    }
    has_penalty
}

fn probe_drive_seek_penalty(drive_letter: u8) -> bool {
    let device_path: [u16; 7] = [
        u16::from(b'\\'),
        u16::from(b'\\'),
        u16::from(b'.'),
        u16::from(b'\\'),
        u16::from(drive_letter),
        u16::from(b':'),
        0,
    ];
    // SAFETY: `device_path` is a NUL-terminated UTF-16 Win32 device path (`\\.\X:`);
    // desired access `0` queries storage metadata without requiring elevation.
    let Ok(handle) = (unsafe {
        CreateFileW(
            PCWSTR(device_path.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }) else {
        return false;
    };
    let guard = VolumeHandle(handle);

    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut desc = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut returned = 0u32;

    // SAFETY: `guard.0` is an open volume handle; `query` and `desc` are valid stack structs
    // matching `IOCTL_STORAGE_QUERY_PROPERTY` input/output sizes.
    let ok = unsafe {
        DeviceIoControl(
            guard.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(std::ptr::from_ref(&query).cast::<c_void>()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(std::ptr::from_mut(&mut desc).cast::<c_void>()),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            Some(&mut returned),
            None,
        )
    };
    ok.is_ok()
        && (returned as usize) >= size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()
        && desc.IncursSeekPenalty
}

fn evict_oldest_entries(state: &mut CacheState, max_entries: usize) {
    let evict_count = if max_entries >= 64 {
        (max_entries / 8).max(1)
    } else {
        1
    };
    let mut ranked: Vec<(u64, String, String)> = Vec::with_capacity(state.total_entries);
    for (vol, map) in &state.volumes {
        for (key, entry) in map {
            ranked.push((entry.last_access, vol.clone(), key.clone()));
        }
    }
    ranked.sort_unstable_by_key(|(stamp, _, _)| *stamp);

    let to_drop = evict_count.min(ranked.len());
    for (_, vol, key) in ranked.into_iter().take(to_drop) {
        if let Some(bucket) = state.volumes.get_mut(&vol)
            && bucket.remove(&key).is_some()
        {
            state.total_entries = state.total_entries.saturating_sub(1);
            if bucket.is_empty() {
                state.volumes.remove(&vol);
            }
        }
    }
}

fn extract_drive_letter(path: &Path) -> Option<u8> {
    let clean = strip_extended_prefix(path);
    let raw = clean.to_string_lossy();
    let b = raw.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some(b[0].to_ascii_uppercase())
    } else {
        None
    }
}

fn normalize_volume_and_key(path: &Path) -> (String, String) {
    let clean: PathBuf = strip_extended_prefix(path);
    let key = normalize_path_key(&clean);
    let vol = extract_volume_prefix(&key);
    (vol, key)
}

fn normalize_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let trimmed = if raw.len() == 3 && raw.as_bytes()[1] == b':' && raw.ends_with('\\') {
        raw.as_str()
    } else {
        raw.trim_end_matches('\\')
    };
    trimmed.to_ascii_lowercase()
}

fn extract_volume_prefix(norm_lower: &str) -> String {
    let b = norm_lower.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return format!("{}:", b[0] as char);
    }
    if let Some(rest) = norm_lower.strip_prefix(r"\\") {
        let mut parts = rest.split('\\').filter(|s| !s.is_empty());
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            return format!(r"\\{server}\{share}");
        }
    }
    "default".to_string()
}
