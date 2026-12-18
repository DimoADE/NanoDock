//! Non-elevated parallel directory walker constructing `VolumeIndex` trees for Tier C.

use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::hydrate::worker::filetime_to_epoch_secs;
use crate::index::volume_index::{ExcludeFilter, LazyMeta, PARENT_ROOT, VolumeIndex};
use crate::query::pinyin::{extract_pinyin_initials_string, has_cjk_ideograph};
use crate::usn::types::{Fid, VolumeFsKind, file_attr};

const MAX_FALLBACK_DEPTH: usize = 64;
const MAX_WALKER_THREADS: usize = 4;

/// Returns default user-profile directories to index when running without elevation or service.
pub fn default_fallback_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return roots;
    };
    for sub in [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Videos",
        "Music",
        "Projects",
        "Code",
    ] {
        let candidate = profile.join(sub);
        if candidate.is_dir() {
            roots.push(candidate);
        }
    }
    if roots.is_empty() && profile.is_dir() {
        roots.push(profile);
    }
    roots
}

/// Extracts a normalized Windows mount point (e.g. `"C:\\"`) from a root path.
pub fn normalize_root_mount(root: &Path) -> String {
    for comp in root.components() {
        if let Component::Prefix(prefix) = comp {
            let text = prefix.as_os_str().to_string_lossy();
            let trimmed = text.trim_start_matches(r"\\?\");
            return format!("{trimmed}\\");
        }
    }
    r"C:\".to_string()
}

/// Deterministic 128-bit FNV-1a synthetic `Fid` derived from a lowercased path string.
///
/// Allows Tier C fallback nodes to share `VolumeIndex::fid_to_node` lookup semantics with NTFS.
pub fn path_to_synthetic_fid(lower_path: &str) -> Fid {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut hash = OFFSET_BASIS;
    for &b in lower_path.as_bytes() {
        hash ^= u128::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    // Keep synthetic Fids non-zero.
    Fid(hash | 1)
}

/// Parallel-scans `roots` without elevated privileges and groups entries by mount point.
pub fn scan_fallback_roots(
    roots: &[PathBuf],
    exclude: &ExcludeFilter,
    cancel: &AtomicBool,
    match_pinyin: bool,
) -> Vec<VolumeIndex> {
    let mut by_mount: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for root in roots {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        if !root.exists() {
            continue;
        }
        let canon = strip_verbatim_prefix(root);
        let mount = normalize_root_mount(&canon);
        let entry = by_mount.entry(mount.to_ascii_uppercase()).or_default();
        if !entry.iter().any(|existing| existing == &canon) {
            entry.push(canon);
        }
    }

    let groups: Vec<(u8, String, Vec<PathBuf>)> = by_mount
        .into_iter()
        .enumerate()
        .take(64)
        .map(|(idx, (mount, list))| (idx as u8, mount, list))
        .collect();

    if groups.len() <= 1 {
        return groups
            .into_iter()
            .map(|(vol_id, mount, list)| {
                scan_single_mount(vol_id, mount, &list, exclude, cancel, match_pinyin)
            })
            .collect();
    }

    let workers = groups.len().min(MAX_WALKER_THREADS);
    let mut results = Vec::with_capacity(groups.len());
    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(groups.len());
        for chunk in groups.chunks(groups.len().div_ceil(workers)) {
            handles.push(scope.spawn(move || {
                let mut local = Vec::with_capacity(chunk.len());
                for (vol_id, mount, list) in chunk {
                    local.push(scan_single_mount(
                        *vol_id,
                        mount.clone(),
                        list,
                        exclude,
                        cancel,
                        match_pinyin,
                    ));
                }
                local
            }));
        }
        for handle in handles {
            if let Ok(mut part) = handle.join() {
                results.append(&mut part);
            }
        }
    });
    results.sort_by_key(|v| v.volume_id);
    results
}

fn scan_single_mount(
    volume_id: u8,
    mount_point: String,
    roots: &[PathBuf],
    exclude: &ExcludeFilter,
    cancel: &AtomicBool,
    match_pinyin: bool,
) -> VolumeIndex {
    let guid = format!("fallback://{}", mount_point.trim_end_matches('\\'));
    let label = format!("Portable ({})", mount_point.trim_end_matches('\\'));
    let mut vol = VolumeIndex::new(
        volume_id,
        mount_point,
        guid,
        label,
        VolumeFsKind::FallbackWalk,
    );

    let mut stack: Vec<(PathBuf, u32, usize)> = Vec::new();
    for root in roots {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if let Some(root_local_id) = ensure_ancestor_chain(&mut vol, root, match_pinyin)
            && root.is_dir()
        {
            stack.push((root.clone(), root_local_id, 0));
        }
    }

    while let Some((dir_path, parent_id, depth)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if depth >= MAX_FALLBACK_DEPTH {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir_path) else {
            continue;
        };
        for entry_res in entries {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(entry) = entry_res else {
                continue;
            };
            let name_os = entry.file_name();
            let name = name_os.to_string_lossy();
            if name.is_empty() {
                continue;
            }
            let lower_name = name.to_lowercase();
            if exclude.matches_segment_lower(&lower_name) {
                continue;
            }
            let child_path = entry.path();
            if exclude.has_path_rules() {
                let lower_full = child_path.to_string_lossy().to_lowercase();
                if exclude.matches_path_lower(&lower_full) {
                    continue;
                }
            }

            let meta = entry.metadata().ok();
            let attrs = meta
                .as_ref()
                .map_or(0, |m| m.file_attributes());
            let is_dir = (attrs & file_attr::DIRECTORY) != 0;
            let is_reparse = (attrs & file_attr::REPARSE_POINT) != 0;

            let lower_full_key = child_path.to_string_lossy().to_lowercase();
            let fid = path_to_synthetic_fid(&lower_full_key);
            if vol.fid_to_node.contains_key(&fid) {
                continue;
            }

            let py = if match_pinyin && has_cjk_ideograph(&name) {
                let s = extract_pinyin_initials_string(&name);
                if s.is_empty() { None } else { Some(s) }
            } else {
                None
            };

            let local_id = vol.push_resolved_record(fid, parent_id, &name, attrs, py.as_deref());
            if let Some(ref m) = meta {
                let mtime = filetime_to_epoch_secs(
                    m.last_write_time() as u32,
                    (m.last_write_time() >> 32) as u32,
                );
                vol.set_meta(
                    local_id,
                    LazyMeta {
                        size_bytes: if is_dir { 0 } else { m.file_size() },
                        modified_epoch_secs: mtime,
                    },
                );
            }

            // Do not traverse symlink / junction reparse points to prevent directory cycles.
            if is_dir && !is_reparse {
                stack.push((child_path, local_id, depth + 1));
            }
        }
    }

    vol
}

/// Ensures every directory segment from `vol.mount_point` down to `path` exists in `vol`.
pub(crate) fn ensure_ancestor_chain(
    vol: &mut VolumeIndex,
    path: &Path,
    match_pinyin: bool,
) -> Option<u32> {
    let clean = strip_verbatim_prefix(path);
    let mut cur_path = PathBuf::from(&vol.mount_point);
    let mut parent_id = PARENT_ROOT;

    for comp in clean.components() {
        let Component::Normal(seg_os) = comp else {
            continue;
        };
        cur_path.push(seg_os);
        let seg = seg_os.to_string_lossy();
        let lower_key = cur_path.to_string_lossy().to_lowercase();
        let fid = path_to_synthetic_fid(&lower_key);

        if let Some(&existing) = vol.fid_to_node.get(&fid) {
            parent_id = existing;
            continue;
        }

        let meta = fs::metadata(&cur_path).ok();
        let attrs = meta
            .as_ref()
            .map_or(file_attr::DIRECTORY, |m| m.file_attributes());
        let py = if match_pinyin && has_cjk_ideograph(&seg) {
            let s = extract_pinyin_initials_string(&seg);
            if s.is_empty() { None } else { Some(s) }
        } else {
            None
        };
        let local_id = vol.push_resolved_record(fid, parent_id, &seg, attrs, py.as_deref());
        if let Some(ref m) = meta {
            let is_dir = (attrs & file_attr::DIRECTORY) != 0;
            let mtime = filetime_to_epoch_secs(
                m.last_write_time() as u32,
                (m.last_write_time() >> 32) as u32,
            );
            vol.set_meta(
                local_id,
                LazyMeta {
                    size_bytes: if is_dir { 0 } else { m.file_size() },
                    modified_epoch_secs: mtime,
                },
            );
        }
        parent_id = local_id;
    }

    if parent_id == PARENT_ROOT {
        None
    } else {
        Some(parent_id)
    }
}

pub(crate) fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}
