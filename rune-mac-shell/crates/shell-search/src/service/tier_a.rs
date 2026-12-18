//! Tier A backend: connects to the elevated `NanoSearchService` over local Named Pipe.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rustc_hash::FxHashMap;

use crate::index::delta::{UsnChangeRecord, apply_usn_batch};
use crate::index::volume_index::{ExcludeFilter, VolumeIndex};
use crate::ipc::client::IpcClient;
use crate::ipc::protocol::{ClientFrame, IpcVolumeInfo, ServerFrame};
use crate::query::pinyin::{extract_pinyin_initials_string, has_cjk_ideograph};
use crate::service::engine::BackendSink;
use crate::service::types::SearchEngineConfig;

const RECV_POLL_TIMEOUT_MS: u32 = 250;

/// Runs the Tier A IPC streaming loop until cancelled or the service connection drops.
///
/// Returns `Ok(())` on graceful cancellation and `Err(reason)` if the service is unavailable
/// or disconnected unexpectedly (signaling the coordinator to fall back or retry).
pub(crate) fn run_tier_a_loop(
    sink: &BackendSink,
    cfg: &SearchEngineConfig,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut client = IpcClient::connect_default().map_err(|e| format!("ipc connect: {e}"))?;
    let _pid = client.handshake().map_err(|e| format!("ipc handshake: {e}"))?;

    client
        .send(&ClientFrame::ListVolumes {
            include_removable: cfg.index_removable_ntfs,
        })
        .map_err(|e| format!("ipc list volumes send: {e}"))?;

    let volumes_info = match client.recv().map_err(|e| format!("ipc list volumes recv: {e}"))? {
        ServerFrame::VolumeList(list) => list,
        ServerFrame::Error { code, message } => {
            return Err(format!("service error {code}: {message}"));
        }
        other => return Err(format!("unexpected frame for ListVolumes: {other:?}")),
    };

    let exclude = ExcludeFilter::from_patterns(&cfg.excluded_patterns);
    let filtered: Vec<IpcVolumeInfo> = volumes_info
        .into_iter()
        .filter(|v| !is_volume_excluded(&v.mount_point, &v.volume_guid, &cfg.excluded_volumes))
        .take(64)
        .collect();

    let (mut active_vols, vol_ids) =
        sync_initial_volumes(&mut client, sink, cfg, &filtered, &exclude, cancel)?;

    stream_live_usn_events(
        &mut client,
        sink,
        cfg,
        &filtered,
        &exclude,
        &mut active_vols,
        &vol_ids,
        cancel,
    )
}

type ActiveVolumeMap = FxHashMap<String, VolumeIndex>;
type VolumeIdMap = FxHashMap<String, u8>;

fn sync_initial_volumes(
    client: &mut IpcClient,
    sink: &BackendSink,
    cfg: &SearchEngineConfig,
    filtered: &[IpcVolumeInfo],
    exclude: &ExcludeFilter,
    cancel: &AtomicBool,
) -> Result<(ActiveVolumeMap, VolumeIdMap), String> {
    let mut active_vols: FxHashMap<String, VolumeIndex> = FxHashMap::default();
    let mut vol_ids: FxHashMap<String, u8> = FxHashMap::default();
    let mut next_vol_id = 0u8;

    let cached_snapshot = sink.take_cached_volumes();
    let mut cached_by_guid: FxHashMap<String, VolumeIndex> = cached_snapshot
        .into_iter()
        .map(|v| (v.volume_guid.to_ascii_lowercase(), v))
        .collect();

    sink.set_scanning(true);

    for info in filtered {
        if cancel.load(Ordering::Acquire) {
            sink.set_scanning(false);
            return Ok((active_vols, vol_ids));
        }
        let vol_id = next_vol_id;
        next_vol_id = next_vol_id.saturating_add(1);
        let guid_key = info.volume_guid.to_ascii_lowercase();
        vol_ids.insert(guid_key.clone(), vol_id);

        let reusable = cached_by_guid.remove(&guid_key).filter(|cached| {
            info.usn_journal_id != 0
                && cached.usn_journal_id == info.usn_journal_id
                && cached.last_usn >= info.lowest_valid_usn
        });

        let (journal_id, start_usn) = if let Some(mut cached) = reusable {
            cached.volume_id = vol_id;
            let pair = (cached.usn_journal_id, cached.last_usn);
            active_vols.insert(guid_key, cached);
            pair
        } else {
            let built = enumerate_volume_over_ipc(
                client,
                info,
                vol_id,
                exclude,
                cfg.match_pinyin_initials,
                cancel,
            )?;
            let pair = (built.usn_journal_id, built.last_usn);
            active_vols.insert(guid_key, built);
            pair
        };

        publish_all(sink, &active_vols);
        if journal_id != 0 {
            client
                .send(&ClientFrame::SubscribeUsn {
                    volume_guid: info.volume_guid.clone(),
                    journal_id,
                    start_usn,
                })
                .map_err(|e| format!("ipc subscribe: {e}"))?;
        }
    }

    sink.set_scanning(false);
    sink.mark_dirty();
    Ok((active_vols, vol_ids))
}

#[allow(clippy::too_many_arguments)]
fn stream_live_usn_events(
    client: &mut IpcClient,
    sink: &BackendSink,
    cfg: &SearchEngineConfig,
    filtered: &[IpcVolumeInfo],
    exclude: &ExcludeFilter,
    active_vols: &mut FxHashMap<String, VolumeIndex>,
    vol_ids: &FxHashMap<String, u8>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    while !cancel.load(Ordering::Acquire) {
        match client.recv_timeout(RECV_POLL_TIMEOUT_MS) {
            Ok(ServerFrame::UsnBatch {
                volume_guid,
                next_usn,
                records,
            }) => {
                let key = volume_guid.to_ascii_lowercase();
                if let Some(vol) = active_vols.get_mut(&key) {
                    let converted: Vec<UsnChangeRecord> = records
                        .into_iter()
                        .map(|r| UsnChangeRecord {
                            fid: r.fid,
                            parent_fid: r.parent_fid,
                            usn: r.usn,
                            reason: r.reason,
                            file_attributes: r.file_attributes,
                            name: r.name,
                        })
                        .collect();
                    let match_py = cfg.match_pinyin_initials;
                    apply_usn_batch(vol, &converted, exclude, |name| {
                        compute_pinyin_opt(name, match_py)
                    });
                    if next_usn > vol.last_usn {
                        vol.last_usn = next_usn;
                    }
                    publish_all(sink, active_vols);
                    sink.mark_dirty();
                }
            }
            Ok(ServerFrame::JournalInvalidated { volume_guid, .. }) => {
                let key = volume_guid.to_ascii_lowercase();
                if let Some(info) = filtered
                    .iter()
                    .find(|v| v.volume_guid.eq_ignore_ascii_case(&volume_guid))
                {
                    let vol_id = vol_ids.get(&key).copied().unwrap_or(0);
                    sink.set_scanning(true);
                    if let Ok(rebuilt) = enumerate_volume_over_ipc(
                        client,
                        info,
                        vol_id,
                        exclude,
                        cfg.match_pinyin_initials,
                        cancel,
                    ) {
                        let jid = rebuilt.usn_journal_id;
                        let nusn = rebuilt.last_usn;
                        active_vols.insert(key, rebuilt);
                        publish_all(sink, active_vols);
                        sink.mark_dirty();
                        if jid != 0 {
                            let _ = client.send(&ClientFrame::SubscribeUsn {
                                volume_guid: info.volume_guid.clone(),
                                journal_id: jid,
                                start_usn: nusn,
                            });
                        }
                    }
                    sink.set_scanning(false);
                }
            }
            Ok(ServerFrame::VolumeRemoved { volume_guid }) => {
                let key = volume_guid.to_ascii_lowercase();
                if active_vols.remove(&key).is_some() {
                    publish_all(sink, active_vols);
                    sink.mark_dirty();
                }
            }
            Ok(ServerFrame::Error { code, message }) => {
                sink.set_last_error(Some(format!("service error {code}: {message}")));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
                sink.maybe_periodic_save();
            }
            Err(err) => {
                if cancel.load(Ordering::Acquire) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(50));
                return Err(format!("ipc recv: {err}"));
            }
        }
    }

    Ok(())
}

fn enumerate_volume_over_ipc(
    client: &mut IpcClient,
    info: &IpcVolumeInfo,
    vol_id: u8,
    exclude: &ExcludeFilter,
    match_pinyin: bool,
    cancel: &AtomicBool,
) -> Result<VolumeIndex, String> {
    client
        .send(&ClientFrame::EnumMft {
            volume_guid: info.volume_guid.clone(),
        })
        .map_err(|e| format!("ipc enum mft send: {e}"))?;

    let mut vol = VolumeIndex::new(
        vol_id,
        info.mount_point.clone(),
        info.volume_guid.clone(),
        info.label.clone(),
        info.fs_kind,
    );
    vol.reserve(32_768);

    while !cancel.load(Ordering::Acquire) {
        match client.recv_timeout(RECV_POLL_TIMEOUT_MS) {
            Ok(ServerFrame::MftChunk {
                volume_guid,
                records,
            }) => {
                if !volume_guid.eq_ignore_ascii_case(&info.volume_guid) {
                    continue;
                }
                for rec in records {
                    let py = compute_pinyin_opt(&rec.name, match_pinyin);
                    vol.push_bulk_record(
                        rec.fid,
                        rec.parent_fid,
                        &rec.name,
                        rec.file_attributes,
                        py.as_deref(),
                    );
                }
            }
            Ok(ServerFrame::MftDone {
                volume_guid,
                journal_id,
                next_usn,
            }) => {
                if !volume_guid.eq_ignore_ascii_case(&info.volume_guid) {
                    continue;
                }
                vol.usn_journal_id = journal_id;
                vol.last_usn = next_usn;
                vol.finalize_parents(exclude);
                return Ok(vol);
            }
            Ok(ServerFrame::Error { code, message }) => {
                return Err(format!("enum mft error {code}: {message}"));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::TimedOut => continue,
            Err(err) => return Err(format!("enum mft recv: {err}")),
        }
    }

    Err("cancelled".to_string())
}

pub(crate) fn is_volume_excluded(mount_point: &str, guid: &str, excluded: &[String]) -> bool {
    let norm_mount = mount_point.trim().trim_end_matches('\\').to_ascii_lowercase();
    let norm_guid = guid.trim().to_ascii_lowercase();
    excluded.iter().any(|item| {
        let low = item.trim().trim_end_matches('\\').to_ascii_lowercase();
        !low.is_empty() && (low == norm_mount || low == norm_guid)
    })
}

pub(crate) fn compute_pinyin_opt(name: &str, enabled: bool) -> Option<String> {
    if !enabled || name.is_ascii() || !has_cjk_ideograph(name) {
        return None;
    }
    let py = extract_pinyin_initials_string(name);
    if py.is_empty() { None } else { Some(py) }
}

fn publish_all(sink: &BackendSink, map: &FxHashMap<String, VolumeIndex>) {
    let mut snapshot_vols: Vec<Arc<VolumeIndex>> = map
        .values()
        .map(|v| Arc::new(clone_volume_for_publish(v)))
        .collect();
    snapshot_vols.sort_by_key(|v| v.volume_id);
    sink.publish_volumes(snapshot_vols);
}

/// Deep-clones a `VolumeIndex` for lock-free RCU reader publication.
pub(crate) fn clone_volume_for_publish(src: &VolumeIndex) -> VolumeIndex {
    let mut dst = VolumeIndex::new(
        src.volume_id,
        src.mount_point.clone(),
        src.volume_guid.clone(),
        src.label.clone(),
        src.fs_kind,
    );
    dst.usn_journal_id = src.usn_journal_id;
    dst.last_usn = src.last_usn;
    dst.arena = src.arena.clone();
    dst.lower_arena = src.lower_arena.clone();
    dst.name_spans = src.name_spans.clone();
    dst.lower_spans = src.lower_spans.clone();
    dst.parent_ids = src.parent_ids.clone();
    dst.ext_table = src.ext_table.clone();
    dst.ext_ids = src.ext_ids.clone();
    dst.attr_bits = src.attr_bits.clone();
    dst.fid_to_node = src.fid_to_node.clone();
    dst.node_fids = src.node_fids.clone();
    dst.pinyin_arena = src.pinyin_arena.clone();
    dst.pinyin_spans = src.pinyin_spans.clone();
    dst.live_count = src.live_count;
    *dst.meta_cache.write() = src.meta_cache.read().clone();
    dst
}
