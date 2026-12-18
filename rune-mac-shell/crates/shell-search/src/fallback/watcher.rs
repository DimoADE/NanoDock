//! Incremental `notify = "8"` filesystem watcher for Tier C portable fallback mode.

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::fallback::walk_scanner::{
    ensure_ancestor_chain, normalize_root_mount, path_to_synthetic_fid, strip_verbatim_prefix,
};
use crate::hydrate::worker::filetime_u64_to_epoch_secs;
use crate::index::volume_index::{ExcludeFilter, PARENT_ROOT, VolumeIndex};
use crate::query::pinyin::{extract_pinyin_initials_string, has_cjk_ideograph};

/// Live `notify` watcher that delivers normalized `(path, is_remove)` events to a callback.
pub struct FallbackWatcher {
    _watcher: RecommendedWatcher,
    stop: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
}

impl FallbackWatcher {
    /// Starts recursive watching on all existing directories in `roots`.
    pub fn start<F>(roots: &[PathBuf], on_event: F) -> notify::Result<Self>
    where
        F: Fn(Vec<(PathBuf, bool)>) + Send + Sync + 'static,
    {
        let pending = Arc::new(Mutex::new(FxHashMap::default()));
        let inbox = Arc::clone(&pending);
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
            let mut batch = inbox.lock();
            for path in event.paths {
                batch.insert(path, is_remove);
            }
        })?;

        for root in roots {
            if root.is_dir() {
                let _ = watcher.watch(root, RecursiveMode::Recursive);
            }
        }
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("nanosearch-events".into())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    rx.recv_timeout(Duration::from_millis(250))
                {
                    let events = std::mem::take(&mut *pending.lock());
                    if !events.is_empty() {
                        on_event(
                            events
                                .into_iter()
                                .map(|(path, removed)| {
                                    let gone = removed || !path.exists();
                                    (path, gone)
                                })
                                .collect(),
                        );
                    }
                }
            })
            .map_err(notify::Error::io)?;
        Ok(Self {
            _watcher: watcher,
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for FallbackWatcher {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = thread::JoinHandle::join(worker);
        }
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
        if let Some(local_id) = vol.node_for_fid(fid) {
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
        if let Some(existing) = vol.node_for_fid(fid) {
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
    let py = if match_pinyin && has_cjk_ideograph(&name) {
        let s = extract_pinyin_initials_string(&name);
        if s.is_empty() { None } else { Some(s) }
    } else {
        None
    };

    let local_id = if let Some(existing) = vol.node_for_fid(fid) {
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
    if let Some(m) = meta.as_ref() {
        let mtime = filetime_u64_to_epoch_secs(m.last_write_time());
        vol.set_node_known_meta(local_id, m.file_size(), mtime);
    }

    true
}
