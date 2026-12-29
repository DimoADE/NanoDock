//! In-place exclusion compaction and dead-string arena reclamation for `VolumeIndex`.

use rustc_hash::FxHashMap;

use super::arena::StringArena;
use super::exclude::{ExcludeFilter, is_ancestor_excluded};
use super::volume_index::{PARENT_ROOT, VolumeIndex};

impl VolumeIndex {
    /// Resolve every path rule before propagating exclusions, then compact all columns in place.
    pub fn apply_exclude_filter(&mut self, exclude: &ExcludeFilter) {
        let mut state = vec![0u8; self.len()];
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
        let mut count = 0u32;
        let remap: Vec<u32> = state
            .into_iter()
            .map(|mark| {
                if mark == 2 {
                    return PARENT_ROOT;
                }
                let id = count;
                count += 1;
                id
            })
            .collect();
        self.compact_columns_in_place(&remap, count as usize);
        drop(remap);
        self.compact_arenas_after_exclude();
    }

    fn compact_columns_in_place(&mut self, remap: &[u32], new_len: usize) {
        let has_usns = !self.node_usns.is_empty();
        let has_mtime = !self.modified_secs.is_empty();
        let has_size = !self.size_bytes.is_empty();
        for (old_idx, &new_id) in remap.iter().enumerate() {
            if new_id == PARENT_ROOT {
                continue;
            }
            let dst = new_id as usize;
            let old_parent = self.parent_ids[old_idx];
            self.name_offsets[dst] = self.name_offsets[old_idx];
            self.name_lens[dst] = self.name_lens[old_idx];
            self.parent_ids[dst] = remap
                .get(old_parent as usize)
                .copied()
                .unwrap_or(PARENT_ROOT);
            self.ext_ids[dst] = self.ext_ids[old_idx];
            self.attr_bits[dst] = self.attr_bits[old_idx];
            self.char_masks[dst] = self.char_masks[old_idx];
            if has_usns {
                self.node_usns[dst] = self.node_usns[old_idx];
            }
            if has_mtime {
                self.modified_secs[dst] = self.modified_secs[old_idx];
            }
            if has_size {
                self.size_bytes[dst] = self.size_bytes[old_idx];
            }
        }
        self.name_offsets.truncate(new_len);
        self.name_lens.truncate(new_len);
        self.parent_ids.truncate(new_len);
        self.ext_ids.truncate(new_len);
        self.attr_bits.truncate(new_len);
        self.char_masks.truncate(new_len);
        if has_usns {
            self.node_usns.truncate(new_len);
        }
        if has_mtime {
            self.modified_secs.truncate(new_len);
        }
        if has_size {
            self.size_bytes.truncate(new_len);
        }

        remap_sparse_map(&mut self.folded, remap, new_len);
        remap_sparse_map(&mut self.pinyin_spans, remap, new_len);
        remap_sparse_map(&mut self.live_modified_secs, remap, new_len);
        self.meta_cache.get_mut().remap_ids(remap, PARENT_ROOT);
        self.ascii_compat.take();
        self.live_count = new_len;

        let attr_bits = &self.attr_bits;
        let w = self
            .writer
            .as_deref_mut()
            .expect("cannot mutate a published index");
        w.fid_table.compact_in_place(remap, new_len, attr_bits);
        w.free_list.clear();
        w.pending_parent_fids.clear();
        w.dead_bytes = 0;
    }

    fn compact_arenas_after_exclude(&mut self) {
        if self.arena_spans_are_monotonic() {
            let mut bytes = self.arena.take_bytes();
            let mut write = 0usize;
            for idx in 0..self.len() {
                let off = self.name_offsets[idx] as usize;
                let len = self.name_lens[idx] as usize;
                if off != write {
                    bytes.copy_within(off..off + len, write);
                }
                self.name_offsets[idx] = write as u32;
                write += len;
                if let Some(fspan) = self.folded.get_mut(&(idx as u32)) {
                    let foff = fspan.offset as usize;
                    let flen = fspan.len as usize;
                    if foff != write {
                        bytes.copy_within(foff..foff + flen, write);
                    }
                    fspan.offset = write as u32;
                    write += flen;
                }
            }
            bytes.truncate(write);
            self.arena.restore_bytes(bytes);
            self.rebuild_pinyin_arena();
        } else {
            self.rebuild_arenas();
        }
    }

    fn arena_spans_are_monotonic(&self) -> bool {
        let total = self.arena.len_bytes();
        let mut cursor = 0usize;
        for idx in 0..self.len() {
            let off = self.name_offsets[idx] as usize;
            let end = off.saturating_add(self.name_lens[idx] as usize);
            if off < cursor || end > total {
                return false;
            }
            cursor = end;
            if let Some(fspan) = self.folded.get(&(idx as u32)) {
                let foff = fspan.offset as usize;
                let fend = foff.saturating_add(fspan.len as usize);
                if foff < cursor || fend > total {
                    return false;
                }
                cursor = fend;
            }
        }
        true
    }

    fn rebuild_pinyin_arena(&mut self) {
        if self.pinyin_spans.is_empty() {
            self.pinyin_arena.clear();
            return;
        }
        let mut pinyin = StringArena::default();
        for span in self.pinyin_spans.values_mut() {
            *span = pinyin.push_str(self.pinyin_arena.slice(*span));
        }
        self.pinyin_arena = pinyin;
    }

    pub(super) fn compact_if_needed(&mut self) {
        let bytes = self.arena.len_bytes() + self.pinyin_arena.len_bytes();
        let dead = self.writer().dead_bytes;
        if dead <= bytes / 4 {
            return;
        }
        self.rebuild_arenas();
    }

    fn rebuild_arenas(&mut self) {
        let live_hint = (self.arena.len_bytes() + self.pinyin_arena.len_bytes())
            .saturating_sub(self.writer().dead_bytes);
        let mut names = StringArena::with_capacity(live_hint);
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
}

fn remap_sparse_map<V>(map: &mut FxHashMap<u32, V>, remap: &[u32], new_len: usize) {
    if map.is_empty() {
        return;
    }
    let old = std::mem::take(map);
    map.reserve(old.len().min(new_len));
    for (old_id, value) in old {
        if let Some(&new_id) = remap.get(old_id as usize)
            && new_id != PARENT_ROOT
        {
            map.insert(new_id, value);
        }
    }
}
