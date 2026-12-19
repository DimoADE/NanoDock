//! Tier B backend: in-process direct NTFS/ReFS MFT & USN indexing when already elevated.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use rustc_hash::FxHashMap;

use crate::index::delta::{UsnChangeRecord, apply_usn_batch};
use crate::index::volume_index::{ExcludeFilter, VolumeIndex};
use crate::service::engine::BackendSink;
use crate::service::tier_a::{compute_pinyin_opt, is_volume_excluded};
use crate::service::types::SearchEngineConfig;
use crate::snapshot::codec::PublishedVolume;
use crate::usn::journal::usn_error;
use crate::usn::types::{VolumeDescriptor, VolumeFsKind};
use crate::usn::volume::{VolumeHandle, list_local_volumes};

const DEFAULT_JOURNAL_MAX_BYTES: u64 = 32 * 1024 * 1024;
const DEFAULT_JOURNAL_ALLOC_DELTA: u64 = 4 * 1024 * 1024;
const COALESCE_WINDOW_MS: u64 = 50;

/// Runs the Tier B direct-USN indexing & monitoring pipeline until `cancel` is set.
pub(crate) fn run_tier_b_loop(
    sink: &BackendSink,
    cfg: &SearchEngineConfig,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let volumes = list_local_volumes(cfg.index_removable_ntfs)
        .map_err(|e| format!("list local volumes: {e}"))?;
    let targets: Vec<VolumeDescriptor> = volumes
        .into_iter()
        .filter(|v| matches!(v.fs_kind, VolumeFsKind::Ntfs | VolumeFsKind::Refs))
        .filter(|v| !is_volume_excluded(&v.mount_point, &v.volume_guid, &cfg.excluded_volumes))
        .take(64)
        .collect();

    if targets.is_empty() {
        return Err("no eligible NTFS/ReFS volumes found".to_string());
    }

    let exclude = Arc::new(ExcludeFilter::from_patterns(&cfg.excluded_patterns));
    let cached_list = sink.take_cached_volumes();
    let mut cached_map: FxHashMap<String, PublishedVolume> = cached_list
        .into_iter()
        .map(|v| {
            let key = v.inner.read().volume_guid.to_ascii_lowercase();
            (key, v)
        })
        .collect();

    sink.set_scanning(true);

    let mut handles_for_watch: Vec<(VolumeDescriptor, Arc<VolumeHandle>, PublishedVolume)> =
        Vec::new();
    for (idx, desc) in targets.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            sink.set_scanning(false);
            return Ok(());
        }
        let Ok(handle) = VolumeHandle::open_read_only(&desc.volume_guid) else {
            continue;
        };
        let journal_info = match handle.query_usn_journal() {
            Ok(info) => info,
            Err(err) if err.raw_os_error() == Some(usn_error::JOURNAL_NOT_ACTIVE) => {
                if handle
                    .create_usn_journal(DEFAULT_JOURNAL_MAX_BYTES, DEFAULT_JOURNAL_ALLOC_DELTA)
                    .is_err()
                {
                    continue;
                }
                match handle.query_usn_journal() {
                    Ok(info) => info,
                    Err(_) => continue,
                }
            }
            Err(_) => continue,
        };

        let guid_key = desc.volume_guid.to_ascii_lowercase();
        let vol_id = idx as u8;
        let reusable = cached_map.remove(&guid_key).filter(|cached| {
            let g = cached.inner.read();
            g.usn_journal_id == journal_info.usn_journal_id
                && g.last_usn >= journal_info.lowest_valid_usn
        });

        let vol = if let Some(cached) = reusable {
            cached.inner.write().volume_id = vol_id;
            cached
        } else {
            match scan_volume_mft(
                &handle,
                &desc,
                vol_id,
                journal_info.usn_journal_id,
                &exclude,
                cfg.match_pinyin_initials,
                cancel,
            ) {
                Ok(v) => PublishedVolume::from_volume(v),
                Err(_) => continue,
            }
        };

        let arc_handle = Arc::new(handle);
        handles_for_watch.push((desc, arc_handle, vol));
    }

    sink.set_scanning(false);
    if handles_for_watch.is_empty() {
        return Err("unable to open any NTFS/ReFS volume handle".to_string());
    }
    publish_slice(sink, &handles_for_watch);
    sink.mark_dirty();

    // Spawn one lightweight blocking-event watcher per volume; CancelIoEx wakes them in <1ms.
    let raw_handles: Vec<Arc<VolumeHandle>> = handles_for_watch
        .iter()
        .map(|(_, h, _)| Arc::clone(h))
        .collect();

    let match_pinyin = cfg.match_pinyin_initials;
    let mut join_handles = Vec::with_capacity(handles_for_watch.len());

    for (desc, handle, vol) in handles_for_watch {
        let sink_c = sink.clone();
        let exclude_c = Arc::clone(&exclude);
        let cancel_c = Arc::new(AtomicBool::new(false));
        let cancel_mirror = Arc::clone(&cancel_c);
        let vol_id = vol.inner.read().volume_id;
        // Share the parent's cancel signal via polling guard below.
        let join = thread::Builder::new()
            .name(format!("nanosearch-usn-{vol_id}"))
            .spawn(move || {
                watch_single_volume(
                    desc,
                    handle,
                    vol,
                    &sink_c,
                    &exclude_c,
                    match_pinyin,
                    &cancel_mirror,
                );
            })
            .ok();
        if let Some(j) = join {
            join_handles.push((j, cancel_c));
        }
    }

    while !cancel.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(200));
        sink.maybe_periodic_save();
    }

    for (_, c) in &join_handles {
        c.store(true, Ordering::Release);
    }
    for h in &raw_handles {
        let _ = h.cancel_io();
    }
    for (join_handle, _) in join_handles {
        let _ = join_handle.join();
    }

    Ok(())
}

fn scan_volume_mft(
    handle: &VolumeHandle,
    desc: &VolumeDescriptor,
    vol_id: u8,
    journal_id: u64,
    exclude: &ExcludeFilter,
    match_pinyin: bool,
    cancel: &AtomicBool,
) -> std::io::Result<VolumeIndex> {
    let mut vol = VolumeIndex::new(
        vol_id,
        desc.mount_point.clone(),
        desc.volume_guid.clone(),
        desc.label.clone(),
        desc.fs_kind,
    );
    vol.reserve(32_768);
    let mut utf8_buf = String::with_capacity(260);

    let next_usn = handle.for_each_mft_record(cancel, |rec| {
        utf8_buf.clear();
        for ch in std::char::decode_utf16(rec.name_utf16.iter().copied()) {
            utf8_buf.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        if utf8_buf.is_empty() {
            return;
        }
        let py = compute_pinyin_opt(&utf8_buf, match_pinyin);
        let id = vol.push_bulk_record(
            rec.fid,
            rec.parent_fid,
            &utf8_buf,
            rec.file_attributes,
            py.as_deref(),
        );
        if rec.usn > 0 {
            vol.set_node_usn(id, rec.usn);
        }
    })?;

    vol.usn_journal_id = journal_id;
    vol.last_usn = next_usn;
    vol.finalize_parents(exclude);
    Ok(vol)
}

fn watch_single_volume(
    desc: VolumeDescriptor,
    handle: Arc<VolumeHandle>,
    mut vol: PublishedVolume,
    sink: &BackendSink,
    exclude: &ExcludeFilter,
    match_pinyin: bool,
    cancel: &AtomicBool,
) {
    let mut batch = Vec::<UsnChangeRecord>::with_capacity(256);
    while !cancel.load(Ordering::Acquire) {
        batch.clear();
        let (journal_id, last_usn, vol_id) = {
            let g = vol.inner.read();
            (g.usn_journal_id, g.last_usn, g.volume_id)
        };
        let res =
            handle.read_usn_journal_batch(journal_id, last_usn, true, cancel, |rec| {
                let name = String::from_utf16_lossy(rec.name_utf16);
                batch.push(UsnChangeRecord {
                    fid: rec.fid,
                    parent_fid: rec.parent_fid,
                    usn: rec.usn,
                    timestamp_100ns: rec.timestamp_100ns,
                    reason: rec.reason,
                    file_attributes: rec.file_attributes,
                    name,
                });
            });

        match res {
            Ok(next_usn) => {
                if !batch.is_empty() {
                    {
                        let mut g = vol.inner.write();
                        apply_usn_batch(&mut g, &batch, exclude, |name| {
                            compute_pinyin_opt(name, match_pinyin)
                        });
                        if next_usn > g.last_usn {
                            g.last_usn = next_usn;
                        }
                    }
                    sink.mark_dirty();
                    sink.notify_change();
                    thread::sleep(Duration::from_millis(COALESCE_WINDOW_MS));
                } else if next_usn > last_usn {
                    let mut g = vol.inner.write();
                    if next_usn > g.last_usn {
                        g.last_usn = next_usn;
                    }
                }
            }
            Err(err) if err.raw_os_error() == Some(usn_error::JOURNAL_ENTRY_DELETED) => {
                if let Ok(info) = handle.query_usn_journal()
                    && let Ok(rebuilt) = scan_volume_mft(
                        &handle,
                        &desc,
                        vol_id,
                        info.usn_journal_id,
                        exclude,
                        match_pinyin,
                        cancel,
                    )
                {
                    let shared = PublishedVolume::from_volume(rebuilt);
                    sink.replace_single_volume(shared.clone());
                    vol = shared;
                    sink.mark_dirty();
                }
            }
            Err(_) => {
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

fn publish_slice(
    sink: &BackendSink,
    list: &[(VolumeDescriptor, Arc<VolumeHandle>, PublishedVolume)],
) {
    let vols: Vec<PublishedVolume> = list.iter().map(|(_, _, v)| v.clone()).collect();
    sink.publish_volumes(vols);
}
