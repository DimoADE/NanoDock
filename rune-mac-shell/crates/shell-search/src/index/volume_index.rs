//! Compact Structure-of-Arrays (SoA) per-volume memory index.
//!
//! Hot arrays (`name_spans`, `lower_spans`, `parent_ids`, `ext_ids`, `attr_bits`) are stored
//! contiguously for high CPU L1/L2 cache locality during parallel scans.

use parking_lot::RwLock;
use rustc_hash::FxHashMap;

use crate::index::arena::{NameSpan, StringArena};
use crate::index::ext_table::ExtTable;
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
    pub lower_arena: StringArena,
    pub name_spans: Vec<NameSpan>,
    pub lower_spans: Vec<NameSpan>,
    pub parent_ids: Vec<u32>,
    pub ext_table: ExtTable,
    pub ext_ids: Vec<u16>,
    pub attr_bits: Vec<u16>,

    // Identity & parent resolution maps.
    pub fid_to_node: FxHashMap<Fid, u32>,
    pub node_fids: Vec<Fid>,
    pending_parent_fids: Vec<Fid>,

    // Sparse pinyin initials (populated only for filenames containing CJK ideographs).
    pub pinyin_arena: StringArena,
    pub pinyin_spans: FxHashMap<u32, NameSpan>,

    // Sparse lazily hydrated file size & modified timestamp cache.
    pub meta_cache: RwLock<FxHashMap<u32, LazyMeta>>,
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
            lower_arena: StringArena::with_capacity(4096),
            name_spans: Vec::new(),
            lower_spans: Vec::new(),
            parent_ids: Vec::new(),
            ext_table: ExtTable::new(),
            ext_ids: Vec::new(),
            attr_bits: Vec::new(),
            fid_to_node: FxHashMap::default(),
            node_fids: Vec::new(),
            pending_parent_fids: Vec::new(),
            pinyin_arena: StringArena::default(),
            pinyin_spans: FxHashMap::default(),
            meta_cache: RwLock::new(FxHashMap::default()),
            live_count: 0,
        }
    }

    /// Pre-allocates column capacities for a bulk MFT or snapshot load.
    pub fn reserve(&mut self, additional: usize) {
        self.name_spans.reserve(additional);
        self.lower_spans.reserve(additional);
        self.parent_ids.reserve(additional);
        self.ext_ids.reserve(additional);
        self.attr_bits.reserve(additional);
        self.node_fids.reserve(additional);
        self.fid_to_node.reserve(additional);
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
        let local_id = self.name_spans.len() as u32;
        let is_ascii = name.is_ascii();
        let attrs = encode_attr_bits(file_attributes, is_ascii);
        let is_dir = (attrs & node_attr::DIR) != 0;

        let span = self.arena.push_str(name);
        let lower_span = if is_ascii {
            let lower = name.to_ascii_lowercase();
            let ext_id = self.ext_table.intern_from_lower_name(&lower, is_dir);
            self.ext_ids.push(ext_id);
            self.lower_arena.push_str(&lower)
        } else {
            let lower = name.to_lowercase();
            let ext_id = self.ext_table.intern_from_lower_name(&lower, is_dir);
            self.ext_ids.push(ext_id);
            self.lower_arena.push_str(&lower)
        };

        self.name_spans.push(span);
        self.lower_spans.push(lower_span);
        self.parent_ids.push(PARENT_ROOT);
        self.attr_bits.push(attrs);
        self.node_fids.push(fid);
        self.pending_parent_fids.push(parent_fid);
        self.fid_to_node.insert(fid, local_id);

        if let Some(py) = pinyin_initials
            && !py.is_empty()
        {
            let py_span = self.pinyin_arena.push_str(py);
            self.pinyin_spans.insert(local_id, py_span);
        }

        self.live_count += 1;
        local_id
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
        let local_id = self.name_spans.len() as u32;
        let is_ascii = name.is_ascii();
        let attrs = encode_attr_bits(file_attributes, is_ascii);
        let is_dir = (attrs & node_attr::DIR) != 0;

        let span = self.arena.push_str(name);
        let lower = if is_ascii {
            name.to_ascii_lowercase()
        } else {
            name.to_lowercase()
        };
        let ext_id = self.ext_table.intern_from_lower_name(&lower, is_dir);
        let lower_span = self.lower_arena.push_str(&lower);

        self.name_spans.push(span);
        self.lower_spans.push(lower_span);
        self.parent_ids.push(parent_local_id);
        self.ext_ids.push(ext_id);
        self.attr_bits.push(attrs);
        self.node_fids.push(fid);
        self.fid_to_node.insert(fid, local_id);

        if let Some(py) = pinyin_initials
            && !py.is_empty()
        {
            let py_span = self.pinyin_arena.push_str(py);
            self.pinyin_spans.insert(local_id, py_span);
        }

        self.live_count += 1;
        local_id
    }

    /// Resolves deferred `parent_fid -> parent_local_id` links and marks excluded subtrees deleted.
    pub fn finalize_parents(&mut self, exclude: &ExcludeFilter) {
        let pending = std::mem::take(&mut self.pending_parent_fids);
        if pending.len() == self.parent_ids.len() {
            for (idx, pfid) in pending.into_iter().enumerate() {
                let parent_id = self
                    .fid_to_node
                    .get(&pfid)
                    .copied()
                    .filter(|&pid| pid as usize != idx)
                    .unwrap_or(PARENT_ROOT);
                self.parent_ids[idx] = parent_id;
            }
        }
        self.apply_exclude_filter(exclude);
    }

    /// Marks nodes matching `exclude` (or whose ancestor matches `exclude`) as `ATTR_DELETED`.
    pub fn apply_exclude_filter(&mut self, exclude: &ExcludeFilter) {
        let n = self.name_spans.len();
        if n == 0 {
            return;
        }
        // State: 0 = unknown, 1 = keep, 2 = excluded.
        let mut state = vec![0u8; n];
        let mut path_buf = String::with_capacity(256);

        for idx in 0..n {
            if (self.attr_bits[idx] & node_attr::DELETED) != 0 {
                state[idx] = 2;
                continue;
            }
            let lower = self.lower_name_of(idx as u32);
            if exclude.matches_segment_lower(lower) {
                state[idx] = 2;
            }
        }

        // Propagate exclusions downward through parent chains with cycle guard.
        for idx in 0..n {
            if state[idx] != 0 {
                continue;
            }
            let excluded = is_ancestor_excluded(idx, &self.parent_ids, &mut state);
            if !excluded && exclude.has_path_rules() {
                path_buf.clear();
                crate::index::tree_path::build_lower_full_path(self, idx as u32, &mut path_buf);
                if exclude.matches_path_lower(&path_buf) {
                    state[idx] = 2;
                }
            }
        }

        let mut live = 0usize;
        for (idx, &st) in state.iter().enumerate() {
            if st == 2 {
                self.attr_bits[idx] |= node_attr::DELETED;
            } else if (self.attr_bits[idx] & node_attr::DELETED) == 0 {
                live += 1;
            }
        }
        self.live_count = live;
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.name_spans.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.name_spans.is_empty()
    }

    #[inline]
    pub fn name_of(&self, local_id: u32) -> &str {
        self.name_spans
            .get(local_id as usize)
            .map_or("", |&span| self.arena.slice(span))
    }

    #[inline]
    pub fn lower_name_of(&self, local_id: u32) -> &str {
        self.lower_spans
            .get(local_id as usize)
            .map_or("", |&span| self.lower_arena.slice(span))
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
        self.meta_cache.read().get(&local_id).copied()
    }

    #[inline]
    pub fn set_meta(&self, local_id: u32, meta: LazyMeta) {
        self.meta_cache.write().insert(local_id, meta);
    }

    #[inline]
    pub fn invalidate_meta(&self, local_id: u32) {
        self.meta_cache.write().remove(&local_id);
    }

    /// Marks a node deleted and decrements `live_count` if it was previously live.
    pub fn mark_deleted(&mut self, local_id: u32) {
        if let Some(bits) = self.attr_bits.get_mut(local_id as usize)
            && (*bits & node_attr::DELETED) == 0
        {
            *bits |= node_attr::DELETED;
            self.live_count = self.live_count.saturating_sub(1);
            if let Some(&fid) = self.node_fids.get(local_id as usize) {
                self.fid_to_node.remove(&fid);
            }
            self.pinyin_spans.remove(&local_id);
            self.meta_cache.write().remove(&local_id);
        }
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
        if idx >= self.name_spans.len() {
            return;
        }
        let was_deleted = (self.attr_bits[idx] & node_attr::DELETED) != 0;
        let is_ascii = name.is_ascii();
        let attrs = encode_attr_bits(file_attributes, is_ascii);
        let is_dir = (attrs & node_attr::DIR) != 0;

        let span = self.arena.push_str(name);
        let lower = if is_ascii {
            name.to_ascii_lowercase()
        } else {
            name.to_lowercase()
        };
        let ext_id = self.ext_table.intern_from_lower_name(&lower, is_dir);
        let lower_span = self.lower_arena.push_str(&lower);

        self.name_spans[idx] = span;
        self.lower_spans[idx] = lower_span;
        self.parent_ids[idx] = parent_local_id;
        self.ext_ids[idx] = ext_id;
        self.attr_bits[idx] = attrs;

        if let Some(py) = pinyin_initials
            && !py.is_empty()
        {
            let py_span = self.pinyin_arena.push_str(py);
            self.pinyin_spans.insert(local_id, py_span);
        } else {
            self.pinyin_spans.remove(&local_id);
        }

        self.meta_cache.write().remove(&local_id);
        if was_deleted {
            self.live_count += 1;
        }
    }

    /// Estimates heap memory footprint in bytes for status display and telemetry.
    pub fn estimated_memory_bytes(&self) -> usize {
        let cols = self.name_spans.capacity() * std::mem::size_of::<NameSpan>()
            + self.lower_spans.capacity() * std::mem::size_of::<NameSpan>()
            + self.parent_ids.capacity() * 4
            + self.ext_ids.capacity() * 2
            + self.attr_bits.capacity() * 2
            + self.node_fids.capacity() * std::mem::size_of::<Fid>();
        let arenas = self.arena.capacity_bytes()
            + self.lower_arena.capacity_bytes()
            + self.pinyin_arena.capacity_bytes();
        let maps = self.fid_to_node.capacity() * 24
            + self.pinyin_spans.capacity() * 16
            + self.meta_cache.read().capacity() * 24
            + self.ext_table.estimated_bytes();
        cols + arenas + maps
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
