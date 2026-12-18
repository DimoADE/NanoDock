//! Incremental USN transaction coalescing and live `VolumeIndex` delta application.

use rustc_hash::FxHashMap;

use crate::hydrate::worker::filetime_100ns_to_epoch_secs;
use crate::index::volume_index::{ExcludeFilter, PARENT_ROOT, VolumeIndex, node_attr};
use crate::usn::types::{Fid, Usn, reason};

/// Owned USN change record ingested from direct `usn/` reads or `ipc::PackedUsnRecord`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsnChangeRecord {
    pub fid: Fid,
    pub parent_fid: Fid,
    pub usn: Usn,
    pub timestamp_100ns: i64,
    pub reason: u32,
    pub file_attributes: u32,
    pub name: String,
}

/// Net transactional operation after coalescing multiple USN records for the same `Fid`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoalescedOp {
    Create {
        parent_fid: Fid,
        file_attributes: u32,
        name: String,
        usn: Usn,
        timestamp_100ns: i64,
    },
    Delete,
    RenameOrMove {
        parent_fid: Fid,
        file_attributes: u32,
        name: String,
        usn: Usn,
        timestamp_100ns: i64,
    },
    MetadataInvalidate {
        file_attributes: u32,
        usn: Usn,
        timestamp_100ns: i64,
    },
}

/// Micro-batch coalescer merging bursty USN events (e.g. `cargo build`, rapid writes,
/// `RENAME_OLD_NAME` + `RENAME_NEW_NAME` pairs) into minimal net operations per `Fid`.
#[derive(Debug, Default)]
pub struct UsnCoalescer {
    ops: FxHashMap<Fid, CoalescedOp>,
    order: Vec<Fid>,
}

impl UsnCoalescer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Feeds one raw USN record into the transactional state machine.
    pub fn push(&mut self, rec: &UsnChangeRecord) {
        let r = rec.reason;
        let is_delete = (r & reason::FILE_DELETE) != 0;
        let is_create = (r & reason::FILE_CREATE) != 0;
        let is_rename_new = (r & reason::RENAME_NEW_NAME) != 0;
        let is_rename_old_only = (r & reason::RENAME_OLD_NAME) != 0
            && !is_rename_new
            && !is_create
            && !is_delete;
        let is_meta_change = (r
            & (reason::DATA_OVERWRITE
                | reason::DATA_EXTEND
                | reason::DATA_TRUNCATION
                | reason::BASIC_INFO_CHANGE
                | reason::HARD_LINK_CHANGE))
            != 0;

        if is_rename_old_only {
            // Wait for RENAME_NEW_NAME (same Fid) to supply the new name and parent_fid.
            return;
        }

        if is_delete {
            match self.ops.get(&rec.fid) {
                Some(CoalescedOp::Create { .. }) => {
                    // Created and deleted within the same micro-batch: net no-op.
                    self.ops.remove(&rec.fid);
                }
                Some(_) => {
                    self.ops.insert(rec.fid, CoalescedOp::Delete);
                }
                None => {
                    self.order.push(rec.fid);
                    self.ops.insert(rec.fid, CoalescedOp::Delete);
                }
            }
            return;
        }

        if is_create {
            if !self.ops.contains_key(&rec.fid) {
                self.order.push(rec.fid);
            }
            self.ops.insert(
                rec.fid,
                CoalescedOp::Create {
                    parent_fid: rec.parent_fid,
                    file_attributes: rec.file_attributes,
                    name: rec.name.clone(),
                    usn: rec.usn,
                    timestamp_100ns: rec.timestamp_100ns,
                },
            );
            return;
        }

        if is_rename_new {
            let next_op = match self.ops.get(&rec.fid) {
                Some(CoalescedOp::Create { .. }) => CoalescedOp::Create {
                    parent_fid: rec.parent_fid,
                    file_attributes: rec.file_attributes,
                    name: rec.name.clone(),
                    usn: rec.usn,
                    timestamp_100ns: rec.timestamp_100ns,
                },
                _ => CoalescedOp::RenameOrMove {
                    parent_fid: rec.parent_fid,
                    file_attributes: rec.file_attributes,
                    name: rec.name.clone(),
                    usn: rec.usn,
                    timestamp_100ns: rec.timestamp_100ns,
                },
            };
            if !self.ops.contains_key(&rec.fid) {
                self.order.push(rec.fid);
            }
            self.ops.insert(rec.fid, next_op);
            return;
        }

        if is_meta_change {
            match self.ops.get_mut(&rec.fid) {
                Some(CoalescedOp::Create {
                    file_attributes,
                    usn,
                    timestamp_100ns,
                    ..
                })
                | Some(CoalescedOp::RenameOrMove {
                    file_attributes,
                    usn,
                    timestamp_100ns,
                    ..
                }) => {
                    *file_attributes = rec.file_attributes;
                    *usn = (*usn).max(rec.usn);
                    if rec.timestamp_100ns > 0 {
                        *timestamp_100ns = rec.timestamp_100ns;
                    }
                }
                Some(CoalescedOp::Delete) => {}
                Some(CoalescedOp::MetadataInvalidate {
                    file_attributes,
                    usn,
                    timestamp_100ns,
                }) => {
                    *file_attributes = rec.file_attributes;
                    *usn = (*usn).max(rec.usn);
                    if rec.timestamp_100ns > 0 {
                        *timestamp_100ns = rec.timestamp_100ns;
                    }
                }
                None => {
                    self.order.push(rec.fid);
                    self.ops.insert(
                        rec.fid,
                        CoalescedOp::MetadataInvalidate {
                            file_attributes: rec.file_attributes,
                            usn: rec.usn,
                            timestamp_100ns: rec.timestamp_100ns,
                        },
                    );
                }
            }
        }
    }

    /// Drains coalesced operations in deterministic insertion order.
    pub fn drain(&mut self) -> Vec<(Fid, CoalescedOp)> {
        let mut out = Vec::with_capacity(self.ops.len());
        for fid in self.order.drain(..) {
            if let Some(op) = self.ops.remove(&fid) {
                out.push((fid, op));
            }
        }
        self.ops.clear();
        out
    }
}

/// Applies a slice of raw USN change records to `vol` after micro-batch coalescing.
///
/// `pinyin_fn` computes optional pinyin initials for non-ASCII filenames.
pub fn apply_usn_batch<F>(
    vol: &mut VolumeIndex,
    records: &[UsnChangeRecord],
    exclude: &ExcludeFilter,
    mut pinyin_fn: F,
) -> usize
where
    F: FnMut(&str) -> Option<String>,
{
    let mut coalescer = UsnCoalescer::new();
    let mut max_usn = vol.last_usn;
    for rec in records {
        if rec.usn > max_usn {
            max_usn = rec.usn;
        }
        coalescer.push(rec);
    }

    let ops = coalescer.drain();
    let applied = ops.len();
    for (fid, op) in ops {
        apply_single_op(vol, fid, op, exclude, &mut pinyin_fn);
    }
    vol.last_usn = max_usn;
    applied
}

fn apply_single_op<F>(
    vol: &mut VolumeIndex,
    fid: Fid,
    op: CoalescedOp,
    exclude: &ExcludeFilter,
    pinyin_fn: &mut F,
) where
    F: FnMut(&str) -> Option<String>,
{
    match op {
        CoalescedOp::Delete => {
            if let Some(local_id) = vol.node_for_fid(fid) {
                vol.mark_deleted(local_id);
            }
        }
        CoalescedOp::Create {
            parent_fid,
            file_attributes,
            name,
            usn,
            timestamp_100ns,
        }
        | CoalescedOp::RenameOrMove {
            parent_fid,
            file_attributes,
            name,
            usn,
            timestamp_100ns,
        } => {
            let lower_seg = name.to_lowercase();
            let parent_local_id = vol.node_for_fid(parent_fid).unwrap_or(PARENT_ROOT);
            let parent_deleted = parent_local_id != PARENT_ROOT && vol.is_deleted(parent_local_id);
            if exclude.matches_segment_lower(&lower_seg) || parent_deleted {
                if let Some(existing) = vol.node_for_fid(fid) {
                    vol.mark_deleted(existing);
                }
                return;
            }

            let py = if !name.is_ascii() {
                pinyin_fn(&name)
            } else {
                None
            };

            let local_id = if let Some(existing) = vol.node_for_fid(fid) {
                let safe_parent = if parent_local_id == existing {
                    PARENT_ROOT
                } else {
                    parent_local_id
                };
                vol.update_node_in_place(
                    existing,
                    safe_parent,
                    &name,
                    file_attributes,
                    py.as_deref(),
                );
                existing
            } else {
                vol.push_resolved_record(
                    fid,
                    parent_local_id,
                    &name,
                    file_attributes,
                    py.as_deref(),
                )
            };
            if usn > 0 {
                vol.set_node_usn(local_id, usn);
            }
            if timestamp_100ns > 0 {
                vol.set_node_modified_secs(
                    local_id,
                    filetime_100ns_to_epoch_secs(timestamp_100ns),
                );
            }
        }
        CoalescedOp::MetadataInvalidate {
            file_attributes,
            usn,
            timestamp_100ns,
        } => {
            if let Some(local_id) = vol.node_for_fid(fid) {
                vol.invalidate_known_meta(local_id);
                if usn > 0 {
                    vol.set_node_usn(local_id, usn);
                }
                if timestamp_100ns > 0 {
                    vol.set_node_modified_secs(
                        local_id,
                        filetime_100ns_to_epoch_secs(timestamp_100ns),
                    );
                }
                if let Some(bits) = vol.attr_bits.get_mut(local_id as usize) {
                    let preserved = *bits & (node_attr::DELETED | node_attr::NON_ASCII);
                    let updated = crate::index::volume_index::encode_attr_bits(file_attributes, true);
                    *bits = updated | preserved;
                }
            }
        }
    }
}
