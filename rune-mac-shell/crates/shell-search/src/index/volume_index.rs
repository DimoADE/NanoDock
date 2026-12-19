//! Compact Structure-of-Arrays (SoA) per-volume memory index.
//!

use super::meta_cache::MetaCache;
use parking_lot::{Mutex, RwLock, RwLockReadGuard};
use rustc_hash::FxHashMap;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use crate::index::arena::{NameSpan, StringArena};
use crate::index::ext_table::{EXT_NONE, ExtTable, extract_ext_from_name};
use crate::usn::types::{Fid, Usn, VolumeFsKind, file_attr};

/// Sentinel `parent_ids` value denoting a direct child of the volume root.
pub const PARENT_ROOT: u32 = u32::MAX;

/// Compact `attr_bits` bitflags stored per node (2 bytes).
pub mod node_attr {
    pub const DIR: u16 = 1 << 0;
    pub const HIDDEN: u16 = 1 << 1;
    pub const SYSTEM: u16 = 1 << 2;
    pub const DELETED: u16 = 1 << 3;
    pub const NON_ASCII: u16 = 1 << 4;
    pub const REPARSE: u16 = 1 << 5;
}

/// Lazily hydrated file metadata (size + UTC modified timestamp in Unix seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LazyMeta {
    pub size_bytes: u64,
    pub modified_epoch_secs: i64,
}

/// Compiled path/segment exclusion filter applied during indexing and live USN updates.
#[derive(Debug, Clone, Default)]
pub struct ExcludeFilter {
    /// Exact lowercase directory/file names (e.g. `"$recycle.bin"`, `"system volume information"`).
    segment_names: Vec<String>,
    /// Lowercase path substrings containing `\` (e.g. `"windows\\winsxs"`).
    path_substrings: Vec<String>,
}

impl ExcludeFilter {
    /// Default Windows system noise exclusions keeping memory compact and results clean.
    pub fn default_patterns() -> Vec<String> {
        vec![
            "$Recycle.Bin".to_string(),
            "System Volume Information".to_string(),
            r"Windows\WinSxS".to_string(),
            r"Windows\servicing".to_string(),
            "$Extend".to_string(),
        ]
    }

    pub fn from_patterns(patterns: &[String]) -> Self {
        let mut segment_names = Vec::new();
        let mut path_substrings = Vec::new();
        for raw in patterns {
            let norm = raw.trim().replace('/', "\\").to_ascii_lowercase();
            let norm = norm.trim_matches('\\').to_string();
            if norm.is_empty() {
                continue;
            }
            if norm.contains('\\') {
                path_substrings.push(norm);
            } else {
                segment_names.push(norm);
            }
        }
        Self {
            segment_names,
            path_substrings,
        }
    }

    /// Fast single-name check (no path building required).
    #[inline]
    pub fn matches_segment_lower(&self, lower_name: &str) -> bool {
        // Always exclude internal NTFS root metadata files ($MFT, $LogFile, $Bitmap, etc.).
        if lower_name.starts_with('$')
            && matches!(
                lower_name,
                "$mft"
                    | "$mftmirr"
                    | "$logfile"
                    | "$volume"
                    | "$attrdef"
                    | "$bitmap"
                    | "$boot"
                    | "$badclus"
                    | "$secure"
                    | "$upcase"
                    | "$extend"
                    | "$usnjrnl"
                    | "$objid"
                    | "$quota"
                    | "$reparse"
                    | "$rmmetadata"
                    | "$recycle.bin"
            )
        {
            return true;
        }
        self.segment_names.iter().any(|s| s == lower_name)
    }

    /// Checks whether a lowercased full path matches any multi-segment exclusion pattern.
    #[inline]
    pub fn matches_path_lower(&self, lower_full_path: &str) -> bool {
        self.path_substrings
            .iter()
            .any(|sub| lower_full_path.contains(sub.as_str()))
    }

    #[inline]
    pub fn has_path_rules(&self) -> bool {
        !self.path_substrings.is_empty()
    }
}

/// Converts Win32 `FILE_ATTRIBUTE_*` bitmask + ASCII check into compact `node_attr` bits.
#[inline]
pub fn encode_attr_bits(file_attributes: u32, is_ascii: bool) -> u16 {
    let mut bits = 0u16;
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

#[derive(Default)]
struct VolumeWriteState {
    fid_to_node: FxHashMap<Fid, u32>,
    // Append-only until a remap, which starts a new vector. A snapshot can safely
    // serialize its original prefix while the writer continues to append.
    node_fids: Arc<RwLock<Vec<Fid>>>,
    pending_parent_fids: Vec<Fid>,
    dead_bytes: usize,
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
    folded: FxHashMap<u32, NameSpan>,
    // Only the legacy borrowed lowercase accessor needs owned ASCII conversions.
    ascii_compat: OnceLock<Vec<LowercasePage>>,
    pub parent_ids: Vec<u32>,
    pub ext_table: ExtTable,
    pub ext_ids: Vec<u16>,
    pub attr_bits: Vec<u16>,
    /// Optional per-node last observed USN (allocated lazily on NTFS/ReFS MFT scans).
    pub node_usns: Vec<Usn>,
    /// Optional dense modified UTC epoch seconds (allocated lazily on Tier C scans).
    pub modified_secs: Vec<i64>,
    /// Optional dense file size in bytes (allocated lazily on Tier C scans).
    pub size_bytes: Vec<u64>,
    /// Sparse live modified timestamps from incremental USN records (avoids dense alloc on NTFS).
    live_modified_secs: FxHashMap<u32, i64>,

    writer: Option<Box<VolumeWriteState>>,
    // Sparse pinyin initials (populated only for filenames containing CJK ideographs).
    pub pinyin_arena: StringArena,
    pub pinyin_spans: FxHashMap<u32, NameSpan>,

    // Sparse lazily hydrated file size & modified timestamp cache.
    meta_cache: Mutex<MetaCache>,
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
            node_usns: Vec::new(),
            modified_secs: Vec::new(),
            size_bytes: Vec::new(),
            live_modified_secs: FxHashMap::default(),
            writer: Some(Box::default()),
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
            node_usns: self.node_usns.clone(),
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

    fn writer(&mut self) -> &mut VolumeWriteState {
        self.writer
            .as_deref_mut()
            .expect("cannot mutate a published index")
    }

    pub(crate) fn snapshot_fids(&self) -> Option<Arc<RwLock<Vec<Fid>>>> {
        self.writer.as_ref().map(|w| Arc::clone(&w.node_fids))
    }

    #[cfg(test)]
    pub(crate) fn attach_snapshot_fids_for_test(&mut self, fids: Arc<RwLock<Vec<Fid>>>) {
        self.writer = Some(Box::new(VolumeWriteState {
            node_fids: fids,
            ..VolumeWriteState::default()
        }));
    }

    pub(crate) fn node_for_fid(&self, fid: Fid) -> Option<u32> {
        self.writer.as_ref()?.fid_to_node.get(&fid).copied()
    }

    pub fn reserve(&mut self, additional: usize) {
        self.name_offsets.reserve(additional);
        self.name_lens.reserve(additional);
        self.parent_ids.reserve(additional);
        self.ext_ids.reserve(additional);
        self.attr_bits.reserve(additional);
        let w = self.writer();
        w.node_fids.write().reserve(additional);
        w.fid_to_node.reserve(additional);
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
        attrs: u16,
        py: Option<&str>,
    ) -> u32 {
        let id = self.len() as u32;
        let (span, ext) = self.store_name(id, name, attrs, py);
        self.name_offsets.push(span.offset);
        self.name_lens.push(span.len);
        self.parent_ids.push(parent);
        self.ext_ids.push(ext);
        self.attr_bits.push(attrs);
        if !self.node_usns.is_empty() {
            self.node_usns.push(0);
        }
        if !self.modified_secs.is_empty() {
            self.modified_secs.push(UNKNOWN_MODIFIED_SECS);
        }
        if !self.size_bytes.is_empty() {
            self.size_bytes.push(UNKNOWN_SIZE_BYTES);
        }
        let w = self.writer();
        w.node_fids.write().push(fid);
        w.fid_to_node.insert(fid, id);
        self.live_count += 1;
        id
    }

    fn store_name(&mut self, id: u32, name: &str, attrs: u16, py: Option<&str>) -> (NameSpan, u16) {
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
        self.shrink_to_fit();
    }

    /// Reclaims excess `Vec` / `HashMap` / `StringArena` growth slack after bulk MFT or snapshot load.
    pub fn shrink_to_fit(&mut self) {
        self.arena.shrink_to_fit();
        self.name_offsets.shrink_to_fit();
        self.name_lens.shrink_to_fit();
        self.folded.shrink_to_fit();
        self.parent_ids.shrink_to_fit();
        self.ext_ids.shrink_to_fit();
        self.attr_bits.shrink_to_fit();
        self.node_usns.shrink_to_fit();
        self.modified_secs.shrink_to_fit();
        self.size_bytes.shrink_to_fit();
        self.live_modified_secs.shrink_to_fit();
        self.pinyin_arena.shrink_to_fit();
        self.pinyin_spans.shrink_to_fit();
        if let Some(w) = self.writer.as_deref_mut() {
            w.fid_to_node.shrink_to_fit();
            w.node_fids.write().shrink_to_fit();
            w.pending_parent_fids.clear();
            w.pending_parent_fids.shrink_to_fit();
        }
    }

    /// Resolve every path rule before propagating exclusions, even for child-first MFT data.
    pub fn apply_exclude_filter(&mut self, exclude: &ExcludeFilter) {
        let mut state = vec![0; self.len()];
        let mut buf = String::new();
        for (idx, mark) in state.iter_mut().enumerate() {
            let id = idx as u32;
            buf.clear();
            buf.push_str(self.folded_or_raw(id));
            buf.make_ascii_lowercase();
            if self.is_deleted(id) || exclude.matches_segment_lower(&buf) {
                *mark = 2;
            } else if exclude.has_path_rules() {
                crate::index::tree_path::build_lower_full_path(self, id, &mut buf);
                if exclude.matches_path_lower(&buf) {
                    *mark = 2;
                }
            }
        }
        if !state.contains(&2) {
            return;
        }
        for idx in 0..state.len() {
            if state[idx] == 0 {
                is_ancestor_excluded(idx, &self.parent_ids, &mut state);
            }
        }
        let mut count = 0;
        let remap: Vec<u32> = state
            .iter()
            .map(|&mark| {
                if mark == 2 {
                    return PARENT_ROOT;
                }
                let id = count;
                count += 1;
                id
            })
            .collect();
        let mut compact = Self::new(
            self.volume_id,
            self.mount_point.clone(),
            self.volume_guid.clone(),
            self.label.clone(),
            self.fs_kind,
        );
        compact.last_usn = self.last_usn;
        compact.usn_journal_id = self.usn_journal_id;
        compact.reserve(count as usize);
        let ids = self.snapshot_fids().expect("writer");
        let fids = ids.read();
        for (idx, &new_id) in remap.iter().enumerate() {
            if new_id == PARENT_ROOT {
                continue;
            }
            let old = idx as u32;
            let parent = remap
                .get(self.parent_ids[idx] as usize)
                .copied()
                .unwrap_or(PARENT_ROOT);
            compact.push_encoded(
                fids[idx],
                parent,
                self.name_of(old),
                self.attr_bits[idx],
                self.pinyin_of(old),
            );
            let usn = self.node_usn_of(old);
            if usn != 0 {
                compact.set_node_usn(new_id, usn);
            }
            if let (Some(sz), Some(mt)) = (
                self.size_bytes.get(idx).copied().filter(|&v| v != UNKNOWN_SIZE_BYTES),
                self.modified_secs.get(idx).copied().filter(|&v| v != UNKNOWN_MODIFIED_SECS),
            ) {
                compact.set_node_known_meta(new_id, sz, mt);
            } else if let Some(&mt) = self.live_modified_secs.get(&old) {
                compact.set_node_modified_secs(new_id, mt);
            }
            if let Some(meta) = self.meta_cache.get_mut().get(old) {
                compact.set_meta(new_id, meta);
            }
        }
        *self = compact;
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
        if idx >= self.len() || (usn == 0 && self.node_usns.is_empty()) {
            return;
        }
        if self.node_usns.len() < self.len() {
            self.node_usns.resize(self.len(), 0);
        }
        self.node_usns[idx] = usn;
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
        self.node_usns.get(local_id as usize).copied().unwrap_or(0)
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
        if let Some(bits) = self.attr_bits.get_mut(local_id as usize)
            && (*bits & node_attr::DELETED) == 0
        {
            *bits |= node_attr::DELETED;
            self.live_count = self.live_count.saturating_sub(1);
            let w = self.writer();
            let fid = w.node_fids.read()[local_id as usize];
            w.fid_to_node.remove(&fid);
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

    fn compact_if_needed(&mut self) {
        let bytes = self.arena.len_bytes() + self.pinyin_arena.len_bytes();
        let dead = self.writer().dead_bytes;
        if dead <= bytes / 4 {
            return;
        }
        let mut names = StringArena::with_capacity(bytes - dead);
        let mut pinyin = StringArena::default();
        for i in 0..self.len() {
            let span = names.push_str(self.name_of(i as u32));
            self.name_offsets[i] = span.offset;
        }
        for span in self.folded.values_mut() {
            *span = names.push_str(self.arena.slice(*span));
        }
        for span in self.pinyin_spans.values_mut() {
            *span = pinyin.push_str(self.pinyin_arena.slice(*span));
        }
        self.arena = names;
        self.pinyin_arena = pinyin;
        self.writer().dead_bytes = 0;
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
            let w = self.writer();
            let fid = w.node_fids.read()[idx];
            w.fid_to_node.insert(fid, local_id);
        }
        self.retire_name(local_id);
        let attrs = encode_attr_bits(file_attributes, name.is_ascii());
        let (span, ext) = self.store_name(local_id, name, attrs, pinyin_initials);
        self.name_offsets[idx] = span.offset;
        self.name_lens[idx] = span.len;
        self.attr_bits[idx] = attrs;
        self.parent_ids[idx] = parent_local_id;
        self.ext_ids[idx] = ext;
        self.invalidate_known_meta(local_id);
        self.compact_if_needed();
    }

    /// Estimate allocated column, arena, and hash table capacities.
    pub fn estimated_memory_bytes(&self) -> usize {
        let writer = self.writer.as_ref().map_or(0, |w| {
            (w.node_fids.read().capacity() + w.pending_parent_fids.capacity()) * size_of::<Fid>()
                + w.fid_to_node.capacity() * size_of::<(Fid, u32)>()
        });
        writer
            + (self.name_offsets.capacity() + self.parent_ids.capacity()) * 4
            + (self.name_lens.capacity() + self.attr_bits.capacity() + self.ext_ids.capacity()) * 2
            + (self.node_usns.capacity() + self.modified_secs.capacity() + self.size_bytes.capacity()) * 8
            + self.arena.capacity_bytes()
            + self.pinyin_arena.capacity_bytes()
            + (self.folded.capacity() + self.pinyin_spans.capacity() + self.live_modified_secs.capacity()) * 16
            + self.meta_cache.lock().estimated_bytes()
            + self.ext_table.estimated_bytes()
    }
}

fn is_ancestor_excluded(start: usize, parent_ids: &[u32], state: &mut [u8]) -> bool {
    let mut chain = [0usize; 128];
    let mut depth = 0usize;
    let mut cur = start;
    let mut excluded = false;

    while depth < chain.len() {
        match state[cur] {
            1 => {
                excluded = false;
                break;
            }
            2 => {
                excluded = true;
                break;
            }
            _ => {}
        }
        chain[depth] = cur;
        depth += 1;
        let p = parent_ids[cur];
        if p == PARENT_ROOT || (p as usize) >= parent_ids.len() || (p as usize) == cur {
            break;
        }
        cur = p as usize;
    }

    let mark = if excluded { 2 } else { 1 };
    for &node in &chain[..depth] {
        state[node] = mark;
    }
    excluded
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
