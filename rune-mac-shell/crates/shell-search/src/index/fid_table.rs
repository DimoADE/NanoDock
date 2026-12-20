//! Compact 64-bit NTFS FRN sorted-prefix index with automatic 128-bit ReFS/Fallback support.
//!
//! NTFS 64-bit File Reference Numbers store the 48-bit MFT record index in the low bits and the
//! 16-bit sequence number in the high bits. `FSCTL_ENUM_USN_DATA` enumerates records in strictly
//! ascending 48-bit MFT record order, so ordering by `frn.rotate_left(16)` yields a strictly
//! ascending prefix searchable in `O(log n)` with zero hash-table overhead. Incremental creates
//! and any out-of-order entries live in a small `delta` map.

use std::mem::size_of;
use std::sync::Arc;

use parking_lot::RwLock;
use rustc_hash::FxHashMap;

use crate::index::volume_index::{PARENT_ROOT, node_attr};
use crate::usn::types::{Fid, VolumeFsKind};

/// Bijective NTFS FRN ordering key placing the 48-bit MFT record index in the high bits
/// and the 16-bit sequence number in the low bits.
#[inline]
pub(crate) const fn frn_sort_key(frn: u64) -> u64 {
    frn.rotate_left(16)
}

/// Estimates real `hashbrown` / `FxHashMap` heap allocation including control bytes and load factor.
#[inline]
pub(crate) fn hashmap_bytes<K, V>(cap: usize) -> usize {
    if cap == 0 {
        return 0;
    }
    let buckets = if cap < 4 {
        4
    } else if cap < 8 {
        8
    } else {
        (cap.saturating_mul(8) / 7).next_power_of_two()
    };
    buckets * (size_of::<(K, V)>() + 1) + 16
}

/// Shared per-node FID column supporting compact 8-byte NTFS FRNs and full 16-byte 128-bit FIDs.
pub(crate) enum NodeFids {
    Compact64(Vec<u64>),
    Full128(Vec<Fid>),
}

impl NodeFids {
    pub(crate) fn new(fs_kind: VolumeFsKind) -> Self {
        if fs_kind == VolumeFsKind::Ntfs {
            Self::Compact64(Vec::new())
        } else {
            Self::Full128(Vec::new())
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Compact64(v) => v.len(),
            Self::Full128(v) => v.len(),
        }
    }

    #[inline]
    pub(crate) fn get_fid(&self, idx: usize) -> Option<Fid> {
        match self {
            Self::Compact64(v) => v.get(idx).copied().map(Fid::from_ntfs),
            Self::Full128(v) => v.get(idx).copied(),
        }
    }

    pub(crate) fn reserve(&mut self, additional: usize) {
        match self {
            Self::Compact64(v) => v.reserve(additional),
            Self::Full128(v) => v.reserve(additional),
        }
    }

    pub(crate) fn shrink_to_fit(&mut self) {
        match self {
            Self::Compact64(v) => v.shrink_to_fit(),
            Self::Full128(v) => v.shrink_to_fit(),
        }
    }

    pub(crate) fn shrink_with_headroom(&mut self, headroom: usize) {
        match self {
            Self::Compact64(v) => shrink_vec_with_headroom(v, headroom),
            Self::Full128(v) => shrink_vec_with_headroom(v, headroom),
        }
    }

    pub(crate) fn estimated_bytes(&self) -> usize {
        match self {
            Self::Compact64(v) => v.capacity() * size_of::<u64>(),
            Self::Full128(v) => v.capacity() * size_of::<Fid>(),
        }
    }
}

enum FidIndex {
    Compact64 {
        sorted_prefix_len: usize,
        sealed: bool,
        delta: FxHashMap<u64, u32>,
    },
    Full128 {
        map: FxHashMap<Fid, u32>,
    },
}

/// Manages the bidirectional `local_id <-> Fid` mapping for a mutable `VolumeIndex`.
pub(crate) struct FidTable {
    fids: Arc<RwLock<NodeFids>>,
    index: FidIndex,
}

impl FidTable {
    pub(crate) fn new(fs_kind: VolumeFsKind) -> Self {
        let index = if fs_kind == VolumeFsKind::Ntfs {
            FidIndex::Compact64 {
                sorted_prefix_len: 0,
                sealed: false,
                delta: FxHashMap::default(),
            }
        } else {
            FidIndex::Full128 {
                map: FxHashMap::default(),
            }
        };
        Self {
            fids: Arc::new(RwLock::new(NodeFids::new(fs_kind))),
            index,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_snapshot_fids_for_test(fids: Arc<RwLock<NodeFids>>) -> Self {
        let index = match &*fids.read() {
            NodeFids::Compact64(_) => FidIndex::Compact64 {
                sorted_prefix_len: 0,
                sealed: true,
                delta: FxHashMap::default(),
            },
            NodeFids::Full128(_) => FidIndex::Full128 {
                map: FxHashMap::default(),
            },
        };
        Self { fids, index }
    }

    #[inline]
    pub(crate) fn shared_fids(&self) -> Arc<RwLock<NodeFids>> {
        Arc::clone(&self.fids)
    }

    #[inline]
    pub(crate) fn sorted_prefix_len(&self) -> usize {
        match &self.index {
            FidIndex::Compact64 {
                sorted_prefix_len, ..
            } => *sorted_prefix_len,
            FidIndex::Full128 { .. } => 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_compact64(&self) -> bool {
        matches!(self.index, FidIndex::Compact64 { .. })
    }

    #[cfg(test)]
    pub(crate) fn delta_len(&self) -> usize {
        match &self.index {
            FidIndex::Compact64 { delta, .. } => delta.len(),
            FidIndex::Full128 { map } => map.len(),
        }
    }

    pub(crate) fn reserve(&mut self, additional: usize) {
        self.fids.write().reserve(additional);
        if let FidIndex::Full128 { map } = &mut self.index {
            map.reserve(additional);
        }
    }

    pub(crate) fn lookup(&self, fid: Fid, attr_bits: &[u8]) -> Option<u32> {
        let is_live = |id: u32| {
            attr_bits
                .get(id as usize)
                .is_some_and(|&b| (b & node_attr::DELETED) == 0)
        };
        match &self.index {
            FidIndex::Compact64 {
                sorted_prefix_len,
                delta,
                ..
            } => {
                let raw = u64::try_from(fid.0).ok()?;
                if let Some(&id) = delta.get(&raw) {
                    return is_live(id).then_some(id);
                }
                if *sorted_prefix_len == 0 {
                    return None;
                }
                let guard = self.fids.read();
                let NodeFids::Compact64(fids) = &*guard else {
                    return None;
                };
                let key = frn_sort_key(raw);
                let prefix = &fids[..(*sorted_prefix_len).min(fids.len())];
                let idx = prefix
                    .binary_search_by_key(&key, |&entry| frn_sort_key(entry))
                    .ok()?;
                let id = idx as u32;
                is_live(id).then_some(id)
            }
            FidIndex::Full128 { map } => map.get(&fid).copied().filter(|&id| is_live(id)),
        }
    }

    /// Appends `fid` at the next slot index `id`. Automatically promotes `Compact64` to
    /// `Full128` if `fid` exceeds 64 bits.
    pub(crate) fn push(&mut self, fid: Fid, attr_bits: &[u8]) {
        if matches!(self.index, FidIndex::Compact64 { .. }) && u64::try_from(fid.0).is_err() {
            self.promote_to_128(attr_bits);
        }
        match &mut self.index {
            FidIndex::Compact64 {
                sorted_prefix_len,
                sealed,
                delta,
            } => {
                let raw = fid.0 as u64;
                let mut guard = self.fids.write();
                let NodeFids::Compact64(fids) = &mut *guard else {
                    unreachable!("Compact64 index always pairs with Compact64 fids");
                };
                let id = fids.len() as u32;
                let extends_sorted = !*sealed
                    && *sorted_prefix_len == fids.len()
                    && (*sorted_prefix_len == 0
                        || frn_sort_key(fids[*sorted_prefix_len - 1]) < frn_sort_key(raw));
                fids.push(raw);
                if extends_sorted {
                    *sorted_prefix_len += 1;
                } else {
                    *sealed = true;
                    delta.insert(raw, id);
                }
            }
            FidIndex::Full128 { map } => {
                let mut guard = self.fids.write();
                let NodeFids::Full128(fids) = &mut *guard else {
                    unreachable!("Full128 index always pairs with Full128 fids");
                };
                let id = fids.len() as u32;
                fids.push(fid);
                map.insert(fid, id);
            }
        }
    }

    /// Reuses a deleted slot outside the immutable sorted prefix (`local_id >= sorted_prefix_len`).
    pub(crate) fn reuse_slot(&mut self, local_id: u32, fid: Fid, attr_bits: &[u8]) {
        if matches!(self.index, FidIndex::Compact64 { .. }) && u64::try_from(fid.0).is_err() {
            self.promote_to_128(attr_bits);
        }
        let idx = local_id as usize;
        match &mut self.index {
            FidIndex::Compact64 {
                sorted_prefix_len,
                delta,
                ..
            } => {
                debug_assert!(idx >= *sorted_prefix_len);
                let raw = fid.0 as u64;
                let mut guard = self.fids.write();
                let NodeFids::Compact64(fids) = &mut *guard else {
                    unreachable!("Compact64 index always pairs with Compact64 fids");
                };
                fids[idx] = raw;
                delta.insert(raw, local_id);
            }
            FidIndex::Full128 { map } => {
                let mut guard = self.fids.write();
                let NodeFids::Full128(fids) = &mut *guard else {
                    unreachable!("Full128 index always pairs with Full128 fids");
                };
                fids[idx] = fid;
                map.insert(fid, local_id);
            }
        }
    }

    /// Updates FID lookup tables after `local_id` is marked `DELETED`.
    /// Returns `true` if `local_id` is safe to push onto the tombstone `free_list`.
    pub(crate) fn on_delete(&mut self, local_id: u32) -> bool {
        let idx = local_id as usize;
        match &mut self.index {
            FidIndex::Compact64 {
                sorted_prefix_len,
                delta,
                ..
            } => {
                let guard = self.fids.read();
                let NodeFids::Compact64(fids) = &*guard else {
                    return false;
                };
                if let Some(&raw) = fids.get(idx)
                    && delta.get(&raw) == Some(&local_id)
                {
                    delta.remove(&raw);
                }
                idx >= *sorted_prefix_len
            }
            FidIndex::Full128 { map } => {
                let guard = self.fids.read();
                let NodeFids::Full128(fids) = &*guard else {
                    return false;
                };
                if let Some(&fid) = fids.get(idx)
                    && map.get(&fid) == Some(&local_id)
                {
                    map.remove(&fid);
                }
                true
            }
        }
    }

    /// Restores lookup mapping when an existing deleted slot is revived in place.
    pub(crate) fn on_revive(&mut self, local_id: u32) {
        let idx = local_id as usize;
        match &mut self.index {
            FidIndex::Compact64 {
                sorted_prefix_len,
                delta,
                ..
            } => {
                if idx >= *sorted_prefix_len {
                    let guard = self.fids.read();
                    if let NodeFids::Compact64(fids) = &*guard
                        && let Some(&raw) = fids.get(idx)
                    {
                        delta.insert(raw, local_id);
                    }
                }
            }
            FidIndex::Full128 { map } => {
                let guard = self.fids.read();
                if let NodeFids::Full128(fids) = &*guard
                    && let Some(&fid) = fids.get(idx)
                {
                    map.insert(fid, local_id);
                }
            }
        }
    }

    /// Freezes the sorted prefix and, for non-fallback volumes whose FIDs all fit in 64 bits,
    /// compacts `Full128` down to `Compact64`.
    pub(crate) fn finalize_bulk(&mut self, fs_kind: VolumeFsKind, attr_bits: &[u8]) {
        match &mut self.index {
            FidIndex::Compact64 { sealed, .. } => {
                *sealed = true;
            }
            FidIndex::Full128 { .. } if fs_kind != VolumeFsKind::FallbackWalk => {
                self.try_compact_128_to_64(attr_bits);
            }
            FidIndex::Full128 { .. } => {}
        }
    }

    /// Compacts FID storage in place following `apply_exclude_filter` without cloning.
    pub(crate) fn compact_in_place(&mut self, remap: &[u32], new_len: usize, attr_bits: &[u8]) {
        match &mut self.index {
            FidIndex::Compact64 {
                sorted_prefix_len,
                sealed,
                delta,
            } => {
                let mut guard = self.fids.write();
                let NodeFids::Compact64(fids) = &mut *guard else {
                    return;
                };
                let mut next_sorted = 0usize;
                let mut prefix_open = true;
                for (old_idx, &new_id) in remap.iter().enumerate() {
                    if new_id == PARENT_ROOT {
                        continue;
                    }
                    let dst = new_id as usize;
                    let raw = fids[old_idx];
                    fids[dst] = raw;
                    if prefix_open {
                        if dst == 0 || frn_sort_key(fids[dst - 1]) < frn_sort_key(raw) {
                            next_sorted = dst + 1;
                        } else {
                            prefix_open = false;
                        }
                    }
                }
                fids.truncate(new_len);
                *sorted_prefix_len = next_sorted;
                *sealed = true;
                delta.clear();
                for (idx, &raw) in fids.iter().enumerate().skip(next_sorted) {
                    if attr_bits
                        .get(idx)
                        .is_some_and(|&b| (b & node_attr::DELETED) == 0)
                    {
                        delta.insert(raw, idx as u32);
                    }
                }
            }
            FidIndex::Full128 { map } => {
                let mut guard = self.fids.write();
                let NodeFids::Full128(fids) = &mut *guard else {
                    return;
                };
                for (old_idx, &new_id) in remap.iter().enumerate() {
                    if new_id == PARENT_ROOT {
                        continue;
                    }
                    fids[new_id as usize] = fids[old_idx];
                }
                fids.truncate(new_len);
                map.clear();
                map.reserve(new_len);
                for (idx, &fid) in fids.iter().enumerate() {
                    if attr_bits
                        .get(idx)
                        .is_some_and(|&b| (b & node_attr::DELETED) == 0)
                    {
                        map.insert(fid, idx as u32);
                    }
                }
            }
        }
    }

    pub(crate) fn shrink_to_fit(&mut self) {
        self.fids.write().shrink_to_fit();
        match &mut self.index {
            FidIndex::Compact64 { delta, .. } => delta.shrink_to_fit(),
            FidIndex::Full128 { map } => map.shrink_to_fit(),
        }
    }

    pub(crate) fn shrink_with_headroom(&mut self, headroom: usize) {
        self.fids.write().shrink_with_headroom(headroom);
        match &mut self.index {
            FidIndex::Compact64 { delta, .. } => delta.shrink_to_fit(),
            FidIndex::Full128 { map } => map.shrink_to_fit(),
        }
    }

    pub(crate) fn estimated_memory_bytes(&self) -> usize {
        let fids_bytes = self.fids.read().estimated_bytes();
        let map_bytes = match &self.index {
            FidIndex::Compact64 { delta, .. } => hashmap_bytes::<u64, u32>(delta.capacity()),
            FidIndex::Full128 { map } => hashmap_bytes::<Fid, u32>(map.capacity()),
        };
        fids_bytes + map_bytes
    }

    fn promote_to_128(&mut self, attr_bits: &[u8]) {
        let mut guard = self.fids.write();
        let NodeFids::Compact64(old64) = &mut *guard else {
            return;
        };
        let old = std::mem::take(old64);
        let mut fids128 = Vec::with_capacity(old.len());
        let mut map = FxHashMap::with_capacity_and_hasher(old.len(), Default::default());
        for (idx, raw) in old.into_iter().enumerate() {
            let fid = Fid::from_ntfs(raw);
            fids128.push(fid);
            if attr_bits
                .get(idx)
                .is_some_and(|&b| (b & node_attr::DELETED) == 0)
            {
                map.insert(fid, idx as u32);
            }
        }
        *guard = NodeFids::Full128(fids128);
        drop(guard);
        self.index = FidIndex::Full128 { map };
    }

    fn try_compact_128_to_64(&mut self, attr_bits: &[u8]) {
        let mut guard = self.fids.write();
        let NodeFids::Full128(old128) = &mut *guard else {
            return;
        };
        if !old128.iter().all(|f| u64::try_from(f.0).is_ok()) {
            return;
        }
        let old = std::mem::take(old128);
        let mut fids64 = Vec::with_capacity(old.len());
        let mut sorted_prefix_len = 0usize;
        let mut prefix_open = true;
        let mut delta = FxHashMap::default();
        for (idx, fid) in old.into_iter().enumerate() {
            let raw = fid.0 as u64;
            if prefix_open {
                if idx == 0 || frn_sort_key(fids64[idx - 1]) < frn_sort_key(raw) {
                    sorted_prefix_len = idx + 1;
                } else {
                    prefix_open = false;
                }
            }
            fids64.push(raw);
            if !prefix_open
                && attr_bits
                    .get(idx)
                    .is_some_and(|&b| (b & node_attr::DELETED) == 0)
            {
                delta.insert(raw, idx as u32);
            }
        }
        *guard = NodeFids::Compact64(fids64);
        drop(guard);
        self.index = FidIndex::Compact64 {
            sorted_prefix_len,
            sealed: true,
            delta,
        };
    }
}

#[inline]
pub(crate) fn shrink_vec_with_headroom<T>(v: &mut Vec<T>, headroom: usize) {
    if v.is_empty() {
        v.shrink_to_fit();
        return;
    }
    let target = v.len().saturating_add(headroom);
    if v.capacity() > target {
        v.shrink_to(target);
    } else if v.capacity() < target {
        v.reserve_exact(target - v.len());
    }
}
