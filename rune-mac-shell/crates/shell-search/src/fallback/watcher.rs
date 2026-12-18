//! Incremental `notify = "8"` filesystem watcher for Tier C portable fallback mode.

use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::fallback::walk_scanner::{
    ensure_ancestor_chain, normalize_root_mount, path_to_synthetic_fid, strip_verbatim_prefix,
};
use crate::hydrate::worker::filetime_to_epoch_secs;
use crate::index::volume_index::{ExcludeFilter, LazyMeta, PARENT_ROOT, VolumeIndex};
use crate::query::pinyin::{extract_pinyin_initials_string, has_cjk_ideograph};
use crate::usn::types::file_attr;

/// Live `notify` watcher that delivers normalized `(path, is_remove)` events to a callback.
pub struct FallbackWatcher {
    _watcher: RecommendedWatcher,
}

impl FallbackWatcher {
    /// Starts recursive watching on all existing directories in `roots`.
    pub fn start<F>(roots: &[PathBuf], on_event: F) -> notify::Result<Self>
    where
        F: Fn(Vec<(PathBuf, bool)>) + Send + Sync + 'static,
    {
        let callback = Arc::new(on_event);
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            let is_remove = matches!(event.kind, EventKind::Remove(_));
            let is_relevant = matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
            );
            if !is_relevant || event.paths.is_empty() {
                return;
            }
            let batch: Vec<(PathBuf, bool)> = event
                .paths
                .into_iter()
                .map(|p| {
                    let removed = is_remove || !p.exists();
                    (p, removed)
                })
                .collect();
            callback(batch);
        })?;

        for root in roots {
            if root.is_dir() {
                let _ = watcher.watch(root, RecursiveMode::Recursive);
            }
        }
        Ok(Self { _watcher: watcher })
    }
}

/// Applies a single fallback filesystem event (create / modify / remove) to a mutable `VolumeIndex`.
///
/// Returns `true` if `vol` was mutated.
pub fn apply_fallback_path_event(
    vol: &mut VolumeIndex,
    raw_path: &Path,
    is_remove: bool,
    exclude: &ExcludeFilter,
    match_pinyin: bool,
) -> bool {
    let clean = strip_verbatim_prefix(raw_path);
    let mount = normalize_root_mount(&clean);
    if !vol.mount_point.eq_ignore_ascii_case(&mount) {
        return false;
    }

    let lower_full = clean.to_string_lossy().to_lowercase();
    let fid = path_to_synthetic_fid(&lower_full);

    if is_remove || !clean.exists() {
        if let Some(&local_id) = vol.fid_to_node.get(&fid) {
            vol.mark_deleted(local_id);
            return true;
        }
        return false;
    }

    let Some(name_os) = clean.file_name() else {
        return false;
    };
    let name = name_os.to_string_lossy();
    let lower_name = name.to_lowercase();
    if exclude.matches_segment_lower(&lower_name)
        || (exclude.has_path_rules() && exclude.matches_path_lower(&lower_full))
    {
        if let Some(&existing) = vol.fid_to_node.get(&fid) {
            vol.mark_deleted(existing);
            return true;
        }
        return false;
    }

    let parent_id = clean
        .parent()
        .and_then(|p| ensure_ancestor_chain(vol, p, match_pinyin))
        .unwrap_or(PARENT_ROOT);

    let meta = fs::metadata(&clean).ok();
    let attrs = meta.as_ref().map_or(0, |m| m.file_attributes());
    let is_dir = (attrs & file_attr::DIRECTORY) != 0;
    let py = if match_pinyin && has_cjk_ideograph(&name) {
        let s = extract_pinyin_initials_string(&name);
        if s.is_empty() { None } else { Some(s) }
    } else {
        None
    };

    let local_id = if let Some(&existing) = vol.fid_to_node.get(&fid) {
        let safe_parent = if parent_id == existing {
            PARENT_ROOT
        } else {
            parent_id
        };
        vol.update_node_in_place(existing, safe_parent, &name, attrs, py.as_deref());
        existing
    } else {
        vol.push_resolved_record(fid, parent_id, &name, attrs, py.as_deref())
    };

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
    true
}
