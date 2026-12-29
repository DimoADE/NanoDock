//! Compact Structure-of-Arrays (SoA) per-volume memory index.
//!

use super::fid_table::{FidTable, NodeFids, hashmap_bytes, shrink_vec_with_headroom};
use super::meta_cache::MetaCache;
use parking_lot::{Mutex, RwLock, RwLockReadGuard};
use rustc_hash::FxHashMap;
use std::mem::size_of;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use crate::index::arena::{NameSpan, StringArena};
use crate::index::ext_table::{EXT_NONE, ExtTable, extract_ext_from_name};
use crate::query::fuzzy::ascii_char_mask;
use crate::usn::types::{Fid, Usn, VolumeFsKind, file_attr};

/// Sentinel `parent_ids` value denoting a direct child of the volume root.
pub const PARENT_ROOT: u32 = u32::MAX;

/// Compact `attr_bits` bitflags stored per node (1 byte).
pub mod node_attr {
    pub const DIR: u8 = 1 << 0;
    pub const HIDDEN: u8 = 1 << 1;
    pub const SYSTEM: u8 = 1 << 2;
    pub const DELETED: u8 = 1 << 3;
    pub const NON_ASCII: u8 = 1 << 4;
    pub const REPARSE: u8 = 1 << 5;
}

pub use super::exclude::ExcludeFilter;

/// Lazily hydrated file metadata (size + UTC modified timestamp in Unix seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LazyMeta {
    pub size_bytes: u64,
    pub modified_epoch_secs: i64,
}

/// Converts Win32 `FILE_ATTRIBUTE_*` bitmask + ASCII check into compact `node_attr` bits.
#[inline]
pub fn encode_attr_bits(file_attributes: u32, is_ascii: bool) -> u8 {
    let mut bits = 0u8;
    if file_attributes & file_attr::DIRECTORY != 0 {
        bits |= node_attr::DIR;
    }
    if file_attributes & file_attr::HIDDEN != 0 {
        bits |= node_attr::HIDDEN;
    }
    if file_attributes & file_attr::SYSTEM != 0 {
        bits |= node_attr::SYSTEM;
    }
    if file_attributes & file_attr::REPARSE_POINT != 0 {
        bits |= node_attr::REPARSE;
    }
    if !is_ascii {
        bits |= node_attr::NON_ASCII;
    }
    bits
}

pub(super) struct VolumeWriteState {
    pub(super) fid_table: FidTable,
    pub(super) pending_parent_fids: Vec<Fid>,
    pub(super) free_list: Vec<u32>,
    pub(super) dead_bytes: usize,
}

impl VolumeWriteState {
    fn new(fs_kind: VolumeFsKind) -> Self {
        Self {
            fid_table: FidTable::new(fs_kind),
            pending_parent_fids: Vec::new(),
            free_list: Vec::new(),
            dead_bytes: 0,
        }
    }

    #[cfg(test)]
    fn from_snapshot_fids_for_test(fids: Arc<RwLock<NodeFids>>) -> Self {
        Self {
            fid_table: FidTable::from_snapshot_fids_for_test(fids),
            pending_parent_fids: Vec::new(),
            free_list: Vec::new(),
            dead_bytes: 0,
        }
    }
}

// Allocate compatibility slots only for pages accessed through lower_name_of().
const COMPAT_PAGE: usize = 256;
type LowercasePage = OnceLock<Box<[OnceLock<Box<str>>]>>;

/// Sentinel meaning a node's modified timestamp has not been populated yet.
pub const UNKNOWN_MODIFIED_SECS: i64 = i64::MIN;

/// Sentinel meaning a node's byte size has not been populated yet.
pub const UNKNOWN_SIZE_BYTES: u64 = u64::MAX;

/// Zero-copy handle to either an immutable `Arc<VolumeIndex>` (tests / standalone callers)
/// or a live shared `Arc<RwLock<VolumeIndex>>` updated in-place by USN / directory watchers.
#[derive(Clone)]
pub(crate) enum VolumeRef {
    Immutable(Arc<VolumeIndex>),
    Shared(Arc<RwLock<VolumeIndex>>),
}

pub(crate) enum VolumeGuard<'a> {
    Immutable(&'a VolumeIndex),
    Shared(RwLockReadGuard<'a, VolumeIndex>),
}

impl Deref for VolumeGuard<'_> {
    type Target = VolumeIndex;

    #[inline]
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Immutable(v) => v,
            Self::Shared(g) => g,
        }
    }
}

impl VolumeRef {
    #[inline]
    pub(crate) fn read(&self) -> VolumeGuard<'_> {
        match self {
            Self::Immutable(v) => VolumeGuard::Immutable(v),
            Self::Shared(v) => VolumeGuard::Shared(v.read()),
        }
    }
}

/// Compact Structure-of-Arrays memory index for a single volume.
pub struct VolumeIndex {
    pub volume_id: u8,
    pub mount_point: String,
    pub volume_guid: String,
    pub label: String,
    pub fs_kind: VolumeFsKind,
    pub usn_journal_id: u64,
    pub last_usn: Usn,

    // Hot contiguous SoA columns indexed by local_id (`usize`).
    pub arena: StringArena,
    pub name_offsets: Vec<u32>,
    pub name_lens: Vec<u16>,
    pub(super) folded: FxHashMap<u32, NameSpan>,
    // Only the legacy borrowed lowercase accessor needs owned ASCII conversions.
    pub(super) ascii_compat: OnceLock<Vec<LowercasePage>>,
    pub parent_ids: Vec<u32>,
    pub ext_table: ExtTable,
    pub ext_ids: Vec<u16>,
    pub attr_bits: Vec<u8>,
    /// Precomputed 32-bit ASCII character presence bitmask per node (4 bytes/node) for O(1) pruning.
    pub char_masks: Vec<u32>,
    /// Compact dynamically-shifted per-node USN (`0` = unset, `1 + (usn >> usn_shift)`).
    pub(super) node_usns: Vec<u32>,
    usn_shift: u8,
    /// Optional dense modified UTC epoch seconds (allocated lazily on Tier C scans).
    pub modified_secs: Vec<i64>,
    /// Optional dense file size in bytes (allocated lazily on Tier C scans).
    pub size_bytes: Vec<u64>,
    /// Sparse live modified timestamps from incremental USN records (avoids dense alloc on NTFS).
    pub(super) live_modified_secs: FxHashMap<u32, i64>,

    pub(super) writer: Option<Box<VolumeWriteState>>,
    // Sparse pinyin initials (populated only for filenames containing CJK ideographs).
    pub pinyin_arena: StringArena,
    pub pinyin_spans: FxHashMap<u32, NameSpan>,

    // Sparse lazily hydrated file size & modified timestamp cache.
    pub(super) meta_cache: Mutex<MetaCache>,
    pub live_count: usize,
}

impl VolumeIndex {
    pub fn new(
        volume_id: u8,
        mount_point: String,
        volume_guid: String,
        label: String,
        fs_kind: VolumeFsKind,
    ) -> Self {
        Self {
            volume_id,
            mount_point: normalize_mount_point(&mount_point),
            volume_guid,
            label,
            fs_kind,
            usn_journal_id: 0,
            last_usn: 0,
            arena: StringArena::with_capacity(4096),
            name_offsets: Vec::new(),
            name_lens: Vec::new(),
            folded: FxHashMap::default(),
            ascii_compat: OnceLock::new(),
            parent_ids: Vec::new(),
            ext_table: ExtTable::new(),
            ext_ids: Vec::new(),
            attr_bits: Vec::new(),
            char_masks: Vec::new(),
            node_usns: Vec::new(),
            usn_shift: 0,
            modified_secs: Vec::new(),
            size_bytes: Vec::new(),
            live_modified_secs: FxHashMap::default(),
            writer: Some(Box::new(VolumeWriteState::new(fs_kind))),
            pinyin_arena: StringArena::default(),
            pinyin_spans: FxHashMap::default(),
            meta_cache: Mutex::default(),
            live_count: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn read_snapshot(&self) -> Self {
        Self {
            volume_id: self.volume_id,
            mount_point: self.mount_point.clone(),
            volume_guid: self.volume_guid.clone(),
            label: self.label.clone(),
            fs_kind: self.fs_kind,
            usn_journal_id: self.usn_journal_id,
            last_usn: self.last_usn,
            arena: self.arena.clone(),
            name_offsets: self.name_offsets.clone(),
            name_lens: self.name_lens.clone(),
            folded: self.folded.clone(),
            ascii_compat: OnceLock::new(),
            parent_ids: self.parent_ids.clone(),
            ext_table: self.ext_table.clone(),
            ext_ids: self.ext_ids.clone(),
            attr_bits: self.attr_bits.clone(),
            char_masks: self.char_masks.clone(),
            node_usns: self.node_usns.clone(),
            usn_shift: self.usn_shift,
            modified_secs: self.modified_secs.clone(),
            size_bytes: self.size_bytes.clone(),
            live_modified_secs: self.live_modified_secs.clone(),
            pinyin_arena: self.pinyin_arena.clone(),
            pinyin_spans: self.pinyin_spans.clone(),
            live_count: self.live_count,
            writer: None,
            meta_cache: Mutex::default(),
        }
    }

    pub(super) fn writer(&mut self) -> &mut VolumeWriteState {
        self.writer
            .as_deref_mut()
            .expect("cannot mutate a published index")
    }

    pub(crate) fn snapshot_fids(&self) -> Option<Arc<RwLock<NodeFids>>> {
        self.writer.as_ref().map(|w| w.fid_table.shared_fids())
    }

    #[cfg(test)]
    pub(crate) fn attach_snapshot_fids_for_test(&mut self, fids: Arc<RwLock<NodeFids>>) {
        self.writer = Some(Box::new(VolumeWriteState::from_snapshot_fids_for_test(fids)));
    }

    pub(crate) fn node_for_fid(&self, fid: Fid) -> Option<u32> {
        self.writer.as_ref()?.fid_table.lookup(fid, &self.attr_bits)
    }

    #[cfg(test)]
    pub(crate) fn is_compact64_fids(&self) -> bool {
        self.writer
            .as_ref()
            .is_some_and(|w| w.fid_table.is_compact64())
    }

    #[cfg(test)]
    pub(crate) fn sorted_fid_prefix_len(&self) -> usize {
        self.writer
            .as_ref()
            .map_or(0, |w| w.fid_table.sorted_prefix_len())
    }

    #[cfg(test)]
    pub(crate) fn fid_delta_len(&self) -> usize {
        self.writer.as_ref().map_or(0, |w| w.fid_table.delta_len())
    }

    #[cfg(test)]
    pub(crate) fn free_list_len(&self) -> usize {
        self.writer.as_ref().map_or(0, |w| w.free_list.len())
    }

    #[cfg(test)]
    pub(crate) fn live_modified_secs_len(&self) -> usize {
        self.live_modified_secs.len()
    }

    pub fn reserve(&mut self, additional: usize) {
        self.name_offsets.reserve(additional);
        self.name_lens.reserve(additional);
        self.parent_ids.reserve(additional);
        self.ext_ids.reserve(additional);
        self.attr_bits.reserve(additional);
        self.char_masks.reserve(additional);
        self.writer().fid_table.reserve(additional);
    }

    pub(crate) fn reserve_for_snapshot(&mut self, count: usize) {
        let total = count.saturating_add(headroom_for_len(count));
        self.name_offsets.reserve_exact(total);
        self.name_lens.reserve_exact(total);
        self.parent_ids.reserve_exact(total);
        self.ext_ids.reserve_exact(total);
        self.attr_bits.reserve_exact(total);
        self.char_masks.reserve_exact(total);
        self.writer().fid_table.reserve(total);
    }

    /// Inserts a record during bulk MFT loading (parent_fid resolved later by [`finalize_parents`]).
    pub fn push_bulk_record(
        &mut self,
        fid: Fid,
        parent_fid: Fid,
        name: &str,
        file_attributes: u32,
        pinyin_initials: Option<&str>,
    ) -> u32 {
        self.writer().pending_parent_fids.push(parent_fid);
        self.push_resolved_record(fid, PARENT_ROOT, name, file_attributes, pinyin_initials)
    }

    /// Inserts a record with an already-known `parent_local_id` (used by fallback walk & tests).
    pub fn push_resolved_record(
        &mut self,
        fid: Fid,
        parent_local_id: u32,
        name: &str,
        file_attributes: u32,
        pinyin_initials: Option<&str>,
    ) -> u32 {
        let attrs = encode_attr_bits(file_attributes, name.is_ascii());
        self.push_encoded(fid, parent_local_id, name, attrs, pinyin_initials)
    }

    pub(crate) fn push_encoded(
        &mut self,
        fid: Fid,
        parent: u32,
        name: &str,
        attrs: u8,
        py: Option<&str>,
    ) -> u32 {
        if let Some(id) = self.pop_reusable_slot() {
            let idx = id as usize;
            self.folded.remove(&id);
            self.pinyin_spans.remove(&id);
            self.live_modified_secs.remove(&id);
            self.meta_cache.get_mut().remove(id);
            {
                let attr_bits = &self.attr_bits;
                let w = self
                    .writer
                    .as_deref_mut()
                    .expect("cannot mutate a published index");
                w.fid_table.reuse_slot(id, fid, attr_bits);
            }
            let (span, ext) = self.store_name(id, name, attrs, py);
            self.name_offsets[idx] = span.offset;
            self.name_lens[idx] = span.len;
            self.parent_ids[idx] = parent;
            self.ext_ids[idx] = ext;
            self.attr_bits[idx] = attrs;
            self.char_masks[idx] = ascii_char_mask(name);
            if let Some(slot) = self.node_usns.get_mut(idx) {
                *slot = 0;
            }
            if let Some(slot) = self.char_masks.get_mut(idx) {
                *slot = 0;
            }
            if let Some(slot) = self.modified_secs.get_mut(idx) {
                *slot = UNKNOWN_MODIFIED_SECS;
            }
            if let Some(slot) = self.size_bytes.get_mut(idx) {
                *slot = UNKNOWN_SIZE_BYTES;
            }
            self.live_count += 1;
            return id;
        }

        let id = self.len() as u32;
        let (span, ext) = self.store_name(id, name, attrs, py);
        self.name_offsets.push(span.offset);
        self.name_lens.push(span.len);
        self.parent_ids.push(parent);
        self.ext_ids.push(ext);
        self.attr_bits.push(attrs);
        self.char_masks.push(ascii_char_mask(name));
        if !self.node_usns.is_empty() {
            self.node_usns.push(0);
        }
        if !self.modified_secs.is_empty() {
            self.modified_secs.push(UNKNOWN_MODIFIED_SECS);
        }
        if !self.size_bytes.is_empty() {
            self.size_bytes.push(UNKNOWN_SIZE_BYTES);
        }
        {
            let attr_bits = &self.attr_bits;
            let w = self
                .writer
                .as_deref_mut()
                .expect("cannot mutate a published index");
            w.fid_table.push(fid, attr_bits);
        }
        self.live_count += 1;
        id
    }

    fn pop_reusable_slot(&mut self) -> Option<u32> {
        let attr_bits = &self.attr_bits;
        let w = self
            .writer
            .as_deref_mut()
            .expect("cannot mutate a published index");
        if !w.pending_parent_fids.is_empty() {
            return None;
        }
        let min_reusable = w.fid_table.sorted_prefix_len();
        while let Some(candidate) = w.free_list.pop() {
            let idx = candidate as usize;
            if idx >= min_reusable
                && attr_bits
                    .get(idx)
                    .is_some_and(|&b| (b & node_attr::DELETED) != 0)
            {
                return Some(candidate);
            }
        }
        None
    }

    fn store_name(&mut self, id: u32, name: &str, attrs: u8, py: Option<&str>) -> (NameSpan, u16) {
        self.ascii_compat.take();
        let span = self.arena.push_str(name);
        let is_dir = attrs & node_attr::DIR != 0;
        let ext = if attrs & node_attr::NON_ASCII != 0 {
            let lower = name.to_lowercase();
            self.folded.insert(id, self.arena.push_str(&lower));
            self.ext_table.intern_from_lower_name(&lower, is_dir)
        } else if !is_dir && let Some(suffix) = extract_ext_from_name(name) {
            if suffix.as_bytes().iter().any(u8::is_ascii_uppercase) {
                self.ext_table.intern_lower(&suffix.to_ascii_lowercase())
            } else {
                self.ext_table.intern_lower(suffix)
            }
        } else {
            EXT_NONE
        };
        if let Some(initials) = py.filter(|s| !s.is_empty()) {
            self.pinyin_spans
                .insert(id, self.pinyin_arena.push_str(initials));
        }
        (span, ext)
    }

    pub fn finalize_parents(&mut self, exclude: &ExcludeFilter) {
        let pending = std::mem::take(&mut self.writer().pending_parent_fids);
        if pending.len() == self.len() {
            for (idx, fid) in pending.into_iter().enumerate() {
                self.parent_ids[idx] = self
                    .node_for_fid(fid)
                    .filter(|&parent| parent as usize != idx)
                    .unwrap_or(PARENT_ROOT);
            }
        }
        self.apply_exclude_filter(exclude);
        self.finish_bulk_load();
    }

    /// Seals the sorted FID prefix (compacting to 64-bit NTFS mode when possible) and shrinks
    /// columns with headroom to prevent immediate 2x reallocation on the first live USN event.
    pub(crate) fn finish_bulk_load(&mut self) {
        let fs_kind = self.fs_kind;
        let attr_bits = &self.attr_bits;
        if let Some(w) = self.writer.as_deref_mut() {
            w.fid_table.finalize_bulk(fs_kind, attr_bits);
        }
        self.shrink_with_headroom();
    }

    /// Reclaims excess `Vec` / `HashMap` / `StringArena` growth slack tightly to current length.
    pub fn shrink_to_fit(&mut self) {
        self.arena.shrink_to_fit();
        self.name_offsets.shrink_to_fit();
        self.name_lens.shrink_to_fit();
        self.folded.shrink_to_fit();
        self.parent_ids.shrink_to_fit();
        self.ext_ids.shrink_to_fit();
        self.attr_bits.shrink_to_fit();
        self.char_masks.shrink_to_fit();
        self.node_usns.shrink_to_fit();
        self.modified_secs.shrink_to_fit();
        self.size_bytes.shrink_to_fit();
        self.live_modified_secs.shrink_to_fit();
        self.pinyin_arena.shrink_to_fit();
        self.pinyin_spans.shrink_to_fit();
        if let Some(w) = self.writer.as_deref_mut() {
            w.fid_table.shrink_to_fit();
            w.free_list.shrink_to_fit();
            w.pending_parent_fids.clear();
            w.pending_parent_fids.shrink_to_fit();
        }
    }

    /// Reclaims excess growth slack while keeping a modest headroom on dense columns and string
    /// arenas so incremental USN creates do not trigger full-column 2x doubling.
    pub fn shrink_with_headroom(&mut self) {
        let headroom = headroom_for_len(self.len());
        let arena_headroom = if self.arena.len_bytes() == 0 {
            0
        } else {
            (self.arena.len_bytes() / 32).clamp(1_024, 2 * 1024 * 1024)
        };
        let py_headroom = if self.pinyin_arena.len_bytes() == 0 {
            0
        } else {
            (self.pinyin_arena.len_bytes() / 32).clamp(256, 256 * 1024)
        };
        self.arena.shrink_with_headroom(arena_headroom);
        shrink_vec_with_headroom(&mut self.name_offsets, headroom);
        shrink_vec_with_headroom(&mut self.name_lens, headroom);
        self.folded.shrink_to_fit();
        shrink_vec_with_headroom(&mut self.parent_ids, headroom);
        shrink_vec_with_headroom(&mut self.ext_ids, headroom);
        shrink_vec_with_headroom(&mut self.attr_bits, headroom);
        shrink_vec_with_headroom(&mut self.char_masks, headroom);
        shrink_vec_with_headroom(&mut self.node_usns, headroom);
        shrink_vec_with_headroom(&mut self.modified_secs, headroom);
        shrink_vec_with_headroom(&mut self.size_bytes, headroom);
        self.live_modified_secs.shrink_to_fit();
        self.pinyin_arena.shrink_with_headroom(py_headroom);
        self.pinyin_spans.shrink_to_fit();
        if let Some(w) = self.writer.as_deref_mut() {
            w.fid_table.shrink_with_headroom(headroom);
            w.free_list.shrink_to_fit();
            w.pending_parent_fids.clear();
            w.pending_parent_fids.shrink_to_fit();
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.name_offsets.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.name_offsets.is_empty()
    }

    #[inline]
    pub fn name_of(&self, local_id: u32) -> &str {
        let i = local_id as usize;
        let Some(&offset) = self.name_offsets.get(i) else {
            return "";
        };
        self.arena
            .slice(NameSpan::new(offset, self.name_lens[i], 0))
    }

    #[inline]
    pub(crate) fn folded_or_raw(&self, id: u32) -> &str {
        if self.attr_bits[id as usize] & node_attr::NON_ASCII != 0
            && let Some(&span) = self.folded.get(&id)
        {
            return self.arena.slice(span);
        }
        self.name_of(id)
    }

    pub fn lower_name_of(&self, local_id: u32) -> &str {
        if local_id as usize >= self.len() {
            return "";
        }
        let s = self.folded_or_raw(local_id);
        if !s.as_bytes().iter().any(u8::is_ascii_uppercase) {
            return s;
        }
        let cache = self.ascii_compat.get_or_init(|| {
            (0..self.len().div_ceil(COMPAT_PAGE))
                .map(|_| OnceLock::new())
                .collect()
        });
        let idx = local_id as usize;
        let page = cache[idx / COMPAT_PAGE]
            .get_or_init(|| (0..COMPAT_PAGE).map(|_| OnceLock::new()).collect());
        page[idx % COMPAT_PAGE].get_or_init(|| s.to_ascii_lowercase().into_boxed_str())
    }

    #[inline]
    pub fn char_mask_of(&self, local_id: u32) -> u32 {
        self.char_masks.get(local_id as usize).copied().unwrap_or(0)
    }

    #[inline]
    pub fn pinyin_of(&self, local_id: u32) -> Option<&str> {
        let span = *self.pinyin_spans.get(&local_id)?;
        Some(self.pinyin_arena.slice(span))
    }

    #[inline]
    pub fn is_deleted(&self, local_id: u32) -> bool {
        self.attr_bits
            .get(local_id as usize)
            .is_none_or(|&b| (b & node_attr::DELETED) != 0)
    }

    #[inline]
    pub fn is_dir(&self, local_id: u32) -> bool {
        self.attr_bits
            .get(local_id as usize)
            .is_some_and(|&b| (b & node_attr::DIR) != 0)
    }

    #[inline]
    pub fn is_hidden_or_system(&self, local_id: u32) -> bool {
        self.attr_bits
            .get(local_id as usize)
            .is_some_and(|&b| (b & (node_attr::HIDDEN | node_attr::SYSTEM)) != 0)
    }

    #[inline]
    pub fn meta_of(&self, local_id: u32) -> Option<LazyMeta> {
        if let Some(meta) = self.meta_cache.lock().get(local_id) {
            return Some(meta);
        }
        let idx = local_id as usize;
        let modified = *self.modified_secs.get(idx)?;
        let size = *self.size_bytes.get(idx)?;
        if modified != UNKNOWN_MODIFIED_SECS && size != UNKNOWN_SIZE_BYTES {
            Some(LazyMeta {
                size_bytes: size,
                modified_epoch_secs: modified,
            })
        } else {
            None
        }
    }

    #[inline]
    pub fn set_meta(&self, local_id: u32, meta: LazyMeta) {
        self.meta_cache.lock().insert(local_id, meta);
    }

    #[inline]
    pub fn invalidate_meta(&self, local_id: u32) {
        self.meta_cache.lock().remove(local_id);
    }

    #[inline]
    pub fn invalidate_known_meta(&mut self, local_id: u32) {
        self.meta_cache.lock().remove(local_id);
        if let Some(slot) = self.size_bytes.get_mut(local_id as usize) {
            *slot = UNKNOWN_SIZE_BYTES;
        }
    }

    #[inline]
    pub fn set_node_usn(&mut self, local_id: u32, usn: Usn) {
        let idx = local_id as usize;
        if idx >= self.len() {
            return;
        }
        if usn <= 0 {
            if let Some(slot) = self.node_usns.get_mut(idx) {
                *slot = 0;
            }
            if let Some(slot) = self.char_masks.get_mut(idx) {
                *slot = 0;
            }
            return;
        }
        if self.node_usns.len() < self.len() {
            self.node_usns.resize(self.len(), 0);
        }
        let mut needed_shift = self.usn_shift;
        while (usn >> needed_shift) >= i64::from(u32::MAX) {
            needed_shift += 1;
        }
        if needed_shift > self.usn_shift {
            let delta = u32::from(needed_shift - self.usn_shift);
            for slot in &mut self.node_usns {
                if *slot != 0 {
                    let scaled = (*slot - 1).checked_shr(delta).unwrap_or(0);
                    *slot = scaled + 1;
                }
            }
            self.usn_shift = needed_shift;
        }
        self.node_usns[idx] = ((usn >> self.usn_shift) as u32) + 1;
    }

    #[inline]
    pub fn set_node_modified_secs(&mut self, local_id: u32, secs: i64) {
        let idx = local_id as usize;
        if idx >= self.len() || secs == UNKNOWN_MODIFIED_SECS {
            return;
        }
        if !self.modified_secs.is_empty() {
            if self.modified_secs.len() < self.len() {
                self.modified_secs.resize(self.len(), UNKNOWN_MODIFIED_SECS);
            }
            self.modified_secs[idx] = secs;
        } else {
            self.live_modified_secs.insert(local_id, secs);
        }
    }

    #[inline]
    pub fn set_node_known_meta(&mut self, local_id: u32, size: u64, modified_epoch_secs: i64) {
        let idx = local_id as usize;
        if idx >= self.len() {
            return;
        }
        if self.size_bytes.len() < self.len() {
            self.size_bytes.resize(self.len(), UNKNOWN_SIZE_BYTES);
        }
        if self.modified_secs.len() < self.len() {
            self.modified_secs.resize(self.len(), UNKNOWN_MODIFIED_SECS);
        }
        self.size_bytes[idx] = size;
        self.modified_secs[idx] = modified_epoch_secs;
        self.live_modified_secs.remove(&local_id);
    }

    #[inline]
    pub fn node_usn_of(&self, local_id: u32) -> Usn {
        let stored = self.node_usns.get(local_id as usize).copied().unwrap_or(0);
        if stored == 0 {
            0
        } else {
            i64::from(stored - 1) << self.usn_shift
        }
    }

    /// Returns persisted modified timestamp excluding transient LRU `meta_cache` entries.
    #[inline]
    pub(crate) fn live_modified_secs_of(&self, local_id: u32) -> Option<i64> {
        if let Some(&secs) = self.live_modified_secs.get(&local_id) {
            return (secs != UNKNOWN_MODIFIED_SECS).then_some(secs);
        }
        let secs = *self.modified_secs.get(local_id as usize)?;
        (secs != UNKNOWN_MODIFIED_SECS).then_some(secs)
    }

    #[inline]
    pub fn modified_epoch_of(&self, local_id: u32) -> Option<i64> {
        if let Some(meta) = self.meta_cache.lock().get(local_id) {
            return Some(meta.modified_epoch_secs);
        }
        if let Some(&secs) = self.live_modified_secs.get(&local_id) {
            return (secs != UNKNOWN_MODIFIED_SECS).then_some(secs);
        }
        let secs = *self.modified_secs.get(local_id as usize)?;
        (secs != UNKNOWN_MODIFIED_SECS).then_some(secs)
    }

    #[inline]
    pub fn size_bytes_of(&self, local_id: u32) -> Option<u64> {
        if let Some(meta) = self.meta_cache.lock().get(local_id) {
            return Some(meta.size_bytes);
        }
        let size = *self.size_bytes.get(local_id as usize)?;
        (size != UNKNOWN_SIZE_BYTES).then_some(size)
    }

    /// Marks a node deleted and decrements `live_count` if it was previously live.
    pub fn mark_deleted(&mut self, local_id: u32) {
        let idx = local_id as usize;
        if let Some(bits) = self.attr_bits.get_mut(idx)
            && (*bits & node_attr::DELETED) == 0
        {
            *bits |= node_attr::DELETED;
            self.live_count = self.live_count.saturating_sub(1);
            self.live_modified_secs.remove(&local_id);
            if let Some(slot) = self.modified_secs.get_mut(idx) {
                *slot = UNKNOWN_MODIFIED_SECS;
            }
            if let Some(slot) = self.node_usns.get_mut(idx) {
                *slot = 0;
            }
            if let Some(slot) = self.char_masks.get_mut(idx) {
                *slot = 0;
            }
            let w = self.writer();
            if w.fid_table.on_delete(local_id) {
                w.free_list.push(local_id);
            }
            self.retire_name(local_id);
            self.invalidate_known_meta(local_id);
            self.compact_if_needed();
        }
    }

    fn retire_name(&mut self, id: u32) {
        let len = std::mem::take(&mut self.name_lens[id as usize]);
        let folded = self.folded.remove(&id).unwrap_or_default();
        let py = self.pinyin_spans.remove(&id).unwrap_or_default();
        self.writer().dead_bytes += len as usize + folded.len as usize + py.len as usize;
    }

    /// Updates an existing node's name, parent, attributes, and pinyin in place.
    pub fn update_node_in_place(
        &mut self,
        local_id: u32,
        parent_local_id: u32,
        name: &str,
        file_attributes: u32,
        pinyin_initials: Option<&str>,
    ) {
        let idx = local_id as usize;
        if idx >= self.len() {
            return;
        }
        if self.is_deleted(local_id) {
            self.live_count += 1;
            self.writer().fid_table.on_revive(local_id);
        }
        self.retire_name(local_id);
        let attrs = encode_attr_bits(file_attributes, name.is_ascii());
        let (span, ext) = self.store_name(local_id, name, attrs, pinyin_initials);
        self.name_offsets[idx] = span.offset;
        self.name_lens[idx] = span.len;
        self.attr_bits[idx] = attrs;
        self.char_masks[idx] = ascii_char_mask(name);
        self.parent_ids[idx] = parent_local_id;
        self.ext_ids[idx] = ext;
        self.invalidate_known_meta(local_id);
        self.compact_if_needed();
    }

    /// Reconstructs a `VolumeIndex` directly from validated `NSIDX02M` memory-mapped columns.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_mapped_columns(
        volume_id: u8,
        mount_point: String,
        volume_guid: String,
        label: String,
        fs_kind: VolumeFsKind,
        usn_journal_id: u64,
        last_usn: Usn,
        parent_ids: &[u32],
        attr_bits: &[u8],
        ext_ids: &[u16],
        char_masks: &[u32],
        name_spans: &[NameSpan],
        arena_bytes: &[u8],
        ext_entries: Vec<String>,
        fids: Option<Vec<Fid>>,
    ) -> Self {
        let count = name_spans.len();
        let mut arena = StringArena::from_raw(arena_bytes.to_vec());
        let mut name_offsets = Vec::with_capacity(count);
        let mut name_lens = Vec::with_capacity(count);
        let mut folded = FxHashMap::default();
        for (idx, span) in name_spans.iter().enumerate() {
            name_offsets.push(span.offset);
            name_lens.push(span.len);
            if (attr_bits[idx] & node_attr::NON_ASCII) != 0 {
                let lower = arena.slice(*span).to_lowercase();
                let folded_span = arena.push_str(&lower);
                folded.insert(idx as u32, folded_span);
            }
        }
        let mut writer = VolumeWriteState::new(fs_kind);
        if let Some(fid_list) = fids {
            writer.fid_table.reserve(fid_list.len());
            for fid in fid_list {
                writer.fid_table.push(fid, attr_bits);
            }
        }
        Self {
            volume_id,
            mount_point: normalize_mount_point(&mount_point),
            volume_guid,
            label,
            fs_kind,
            usn_journal_id,
            last_usn,
            arena,
            name_offsets,
            name_lens,
            folded,
            ascii_compat: OnceLock::new(),
            parent_ids: parent_ids.to_vec(),
            ext_table: ExtTable::from_entries(ext_entries),
            ext_ids: ext_ids.to_vec(),
            attr_bits: attr_bits.to_vec(),
            char_masks: char_masks.to_vec(),
            node_usns: Vec::new(),
            usn_shift: 0,
            modified_secs: Vec::new(),
            size_bytes: Vec::new(),
            live_modified_secs: FxHashMap::default(),
            writer: Some(Box::new(writer)),
            pinyin_arena: StringArena::default(),
            pinyin_spans: FxHashMap::default(),
            meta_cache: Mutex::default(),
            live_count: count,
        }
    }

    /// Inserts sparse pinyin initials during `NSIDX02M` mapped snapshot loading.
    pub(crate) fn set_mapped_pinyin(&mut self, local_id: u32, initials: &str) {
        if !initials.is_empty() && (local_id as usize) < self.len() {
            let span = self.pinyin_arena.push_str(initials);
            self.pinyin_spans.insert(local_id, span);
        }
    }

    /// Estimate allocated column, arena, and hash table capacities (including `hashbrown` slack).
    pub fn estimated_memory_bytes(&self) -> usize {
        let writer = self.writer.as_ref().map_or(0, |w| {
            w.fid_table.estimated_memory_bytes()
                + w.pending_parent_fids.capacity() * size_of::<Fid>()
                + w.free_list.capacity() * size_of::<u32>()
        });
        writer
            + (self.name_offsets.capacity()
                + self.parent_ids.capacity()
                + self.char_masks.capacity()
                + self.node_usns.capacity())
                * size_of::<u32>()
            + (self.name_lens.capacity() + self.ext_ids.capacity()) * size_of::<u16>()
            + self.attr_bits.capacity()
            + (self.modified_secs.capacity() + self.size_bytes.capacity()) * size_of::<u64>()
            + self.arena.capacity_bytes()
            + self.pinyin_arena.capacity_bytes()
            + hashmap_bytes::<u32, NameSpan>(self.folded.capacity())
            + hashmap_bytes::<u32, NameSpan>(self.pinyin_spans.capacity())
            + hashmap_bytes::<u32, i64>(self.live_modified_secs.capacity())
            + self.meta_cache.lock().estimated_bytes()
            + self.ext_table.estimated_bytes()
    }
}

#[inline]
fn headroom_for_len(len: usize) -> usize {
    if len == 0 {
        0
    } else if len < 4_096 {
        (len / 4).clamp(64, 4_096)
    } else {
        (len / 32).clamp(4_096, 32_768)
    }
}

fn normalize_mount_point(raw: &str) -> String {
    let trimmed = raw.trim().replace('/', "\\");
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.ends_with('\\') {
        trimmed
    } else {
        format!("{trimmed}\\")
    }
}
