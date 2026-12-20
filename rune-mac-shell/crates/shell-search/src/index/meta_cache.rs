//! Bounded viewport metadata. Recency links use local IDs, independent of hash table moves.

use super::fid_table::hashmap_bytes;
use super::volume_index::LazyMeta;
use rustc_hash::FxHashMap;

const CAPACITY: usize = 8192;

struct Entry {
    value: LazyMeta,
    older: Option<u32>,
    newer: Option<u32>,
}

#[derive(Default)]
pub(super) struct MetaCache {
    entries: FxHashMap<u32, Entry>,
    oldest: Option<u32>,
    newest: Option<u32>,
}

impl MetaCache {
    pub fn get(&mut self, id: u32) -> Option<LazyMeta> {
        let value = self.entries.get(&id)?.value;
        if self.newest != Some(id) {
            self.insert(id, value);
        }
        Some(value)
    }

    pub fn insert(&mut self, id: u32, value: LazyMeta) {
        self.remove(id);
        if self.entries.len() == CAPACITY {
            self.remove(self.oldest.expect("full cache has a head"));
        }
        if let Some(last) = self.newest {
            self.entries.get_mut(&last).unwrap().newer = Some(id);
        } else {
            self.oldest = Some(id);
        }
        self.entries.insert(
            id,
            Entry {
                value,
                older: self.newest,
                newer: None,
            },
        );
        self.newest = Some(id);
    }

    pub fn remove(&mut self, id: u32) {
        let Some(entry) = self.entries.remove(&id) else {
            return;
        };
        if let Some(prev) = entry.older {
            self.entries.get_mut(&prev).unwrap().newer = entry.newer;
        } else {
            self.oldest = entry.newer;
        }
        if let Some(next) = entry.newer {
            self.entries.get_mut(&next).unwrap().older = entry.older;
        } else {
            self.newest = entry.older;
        }
    }

    /// Remaps cached local IDs in place after compaction while preserving exact LRU recency order.
    pub fn remap_ids(&mut self, remap: &[u32], excluded: u32) {
        if self.entries.is_empty() {
            return;
        }
        let mut rebuilt = Self::default();
        let mut cur = self.oldest;
        while let Some(old_id) = cur {
            let Some(entry) = self.entries.get(&old_id) else {
                break;
            };
            let next = entry.newer;
            let value = entry.value;
            if let Some(&new_id) = remap.get(old_id as usize)
                && new_id != excluded
            {
                rebuilt.insert(new_id, value);
            }
            cur = next;
        }
        *self = rebuilt;
    }

    pub fn estimated_bytes(&self) -> usize {
        hashmap_bytes::<u32, Entry>(self.entries.capacity())
    }
}
