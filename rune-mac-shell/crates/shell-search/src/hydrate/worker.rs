//! Lazy Win32 `GetFileAttributesExW` file metadata hydration (size + modified timestamp).

use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;

use windows::Win32::Storage::FileSystem::{
    GetFileAttributesExW, GetFileExInfoStandard, WIN32_FILE_ATTRIBUTE_DATA,
};
use windows::core::PCWSTR;

use crate::index::arena::GlobalNodeId;
use crate::index::tree_path::build_full_path;
use crate::index::volume_index::{LazyMeta, VolumeIndex, VolumeRef};

/// 100-nanosecond ticks between 1601-01-01 (Windows FILETIME) and 1970-01-01 (Unix epoch).
const WINDOWS_TO_UNIX_EPOCH_100NS: i64 = 116_444_736_000_000_000;
const TICKS_PER_SEC: i64 = 10_000_000;

/// Converts a Win32 `FILETIME` `(dwLowDateTime, dwHighDateTime)` pair to Unix epoch seconds.
#[inline]
pub const fn filetime_to_epoch_secs(low: u32, high: u32) -> i64 {
    let ticks = (((high as u64) << 32) | (low as u64)) as i64;
    filetime_100ns_to_epoch_secs(ticks)
}

/// Converts raw Win32 `FILETIME` 100-nanosecond ticks (`i64`) to Unix epoch seconds.
#[inline]
pub const fn filetime_100ns_to_epoch_secs(ticks: i64) -> i64 {
    (ticks - WINDOWS_TO_UNIX_EPOCH_100NS) / TICKS_PER_SEC
}

/// Converts raw Win32 `FILETIME` 100-nanosecond ticks (`u64`, e.g. `MetadataExt::last_write_time`)
/// to Unix epoch seconds.
#[inline]
pub const fn filetime_u64_to_epoch_secs(ticks: u64) -> i64 {
    filetime_100ns_to_epoch_secs(ticks as i64)
}

/// Queries file size and modified UTC epoch seconds for a single path using `GetFileAttributesExW`.
pub fn query_file_meta(path: &Path) -> Option<LazyMeta> {
    let raw = path.as_os_str();
    let mut wide: Vec<u16> = Vec::with_capacity(raw.len() + 1);
    use std::os::windows::ffi::OsStrExt;
    wide.extend(raw.encode_wide());
    wide.push(0);

    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    let ok = unsafe {
        GetFileAttributesExW(
            PCWSTR(wide.as_ptr()),
            GetFileExInfoStandard,
            (&mut data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast::<c_void>(),
        )
    };
    if ok.is_err() {
        return None;
    }

    let size_bytes = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
    let modified_epoch_secs = filetime_to_epoch_secs(
        data.ftLastWriteTime.dwLowDateTime,
        data.ftLastWriteTime.dwHighDateTime,
    );
    Some(LazyMeta {
        size_bytes,
        modified_epoch_secs,
    })
}

/// Batch-hydrates metadata for global node IDs (typically the visible UI viewport rows).
///
/// Cache hits return immediately without syscalls; misses call `GetFileAttributesExW` and
/// populate `VolumeIndex::meta_cache` for subsequent reads.
pub fn hydrate_nodes(
    volumes: &[Arc<VolumeIndex>],
    global_ids: &[u32],
) -> Vec<(u32, Option<u64>, Option<i64>)> {
    let refs: Vec<&VolumeIndex> = volumes.iter().map(Arc::as_ref).collect();
    hydrate_nodes_slices(&refs, global_ids)
}

pub(crate) fn hydrate_nodes_refs(
    volumes: &[VolumeRef],
    global_ids: &[u32],
) -> Vec<(u32, Option<u64>, Option<i64>)> {
    let mut out: Vec<(u32, Option<u64>, Option<i64>)> =
        global_ids.iter().map(|&gid| (gid, None, None)).collect();
    let mut pending: Vec<(usize, u8, u32, bool, std::path::PathBuf)> = Vec::new();

    // Phase 1: Under short read locks, read already-cached entries and collect paths to stat.
    {
        let guards: Vec<_> = volumes.iter().map(VolumeRef::read).collect();
        let mut path_buf = String::with_capacity(260);
        for (slot, &raw_gid) in global_ids.iter().enumerate() {
            let gid = GlobalNodeId(raw_gid);
            let vol_id = gid.volume_id();
            let local_id = gid.local_id();
            let Some(vol) = guards.iter().find(|v| v.volume_id == vol_id) else {
                continue;
            };
            if (local_id as usize) >= vol.len() || vol.is_deleted(local_id) {
                continue;
            }
            let is_dir = vol.is_dir(local_id);
            if let Some(meta) = vol.meta_of(local_id) {
                let size = (!is_dir).then_some(meta.size_bytes);
                out[slot] = (raw_gid, size, Some(meta.modified_epoch_secs));
                continue;
            }
            build_full_path(vol, local_id, &mut path_buf);
            pending.push((slot, vol_id, local_id, is_dir, std::path::PathBuf::from(&path_buf)));
        }
    }

    if pending.is_empty() {
        return out;
    }

    // Phase 2: Lock-free disk metadata queries outside all volume locks.
    let mut fetched = Vec::with_capacity(pending.len());
    for (slot, vol_id, local_id, is_dir, path) in pending {
        if let Some(meta) = query_file_meta(&path) {
            fetched.push((slot, vol_id, local_id, is_dir, meta));
        }
    }

    // Phase 3: Re-acquire short read locks to populate the cache and output vector.
    if !fetched.is_empty() {
        let guards: Vec<_> = volumes.iter().map(VolumeRef::read).collect();
        for (slot, vol_id, local_id, is_dir, meta) in fetched {
            if let Some(vol) = guards.iter().find(|v| v.volume_id == vol_id)
                && (local_id as usize) < vol.len()
                && !vol.is_deleted(local_id)
            {
                vol.set_meta(local_id, meta);
            }
            let size = (!is_dir).then_some(meta.size_bytes);
            out[slot] = (global_ids[slot], size, Some(meta.modified_epoch_secs));
        }
    }
    out
}

fn hydrate_nodes_slices(
    volumes: &[&VolumeIndex],
    global_ids: &[u32],
) -> Vec<(u32, Option<u64>, Option<i64>)> {
    let mut out = Vec::with_capacity(global_ids.len());
    let mut path_buf = String::with_capacity(260);

    for &raw_gid in global_ids {
        let gid = GlobalNodeId(raw_gid);
        let vol_id = gid.volume_id();
        let local_id = gid.local_id();

        let Some(&vol) = volumes.iter().find(|v| v.volume_id == vol_id) else {
            out.push((raw_gid, None, None));
            continue;
        };

        if let Some(meta) = vol.meta_of(local_id) {
            let size = if vol.is_dir(local_id) {
                None
            } else {
                Some(meta.size_bytes)
            };
            out.push((raw_gid, size, Some(meta.modified_epoch_secs)));
            continue;
        }

        build_full_path(vol, local_id, &mut path_buf);
        if let Some(meta) = query_file_meta(Path::new(&path_buf)) {
            vol.set_meta(local_id, meta);
            let size = if vol.is_dir(local_id) {
                None
            } else {
                Some(meta.size_bytes)
            };
            out.push((raw_gid, size, Some(meta.modified_epoch_secs)));
        } else {
            out.push((raw_gid, None, None));
        }
    }
    out
}

/// Hydrates up to `limit` uncached candidate nodes inside `vol` (used for `size:` / `dm:` / sorting).
pub fn hydrate_volume_candidates(vol: &VolumeIndex, local_ids: &[u32], limit: usize) -> usize {
    let uncached: Vec<u32> = local_ids
        .iter()
        .copied()
        .filter(|&id| vol.meta_of(id).is_none())
        .take(limit)
        .collect();
    if uncached.is_empty() {
        return 0;
    }

    let mut hydrated = 0usize;
    let mut path_buf = String::with_capacity(260);
    for local_id in uncached {
        build_full_path(vol, local_id, &mut path_buf);
        if let Some(meta) = query_file_meta(Path::new(&path_buf)) {
            vol.set_meta(local_id, meta);
            hydrated += 1;
        }
    }
    hydrated
}

/// Invalidates cached metadata for a node (called on USN write/attribute notifications).
#[inline]
pub fn invalidate_node(vol: &VolumeIndex, local_id: u32) {
    vol.invalidate_meta(local_id);
}
