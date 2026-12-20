//! Bounded LRU icon caches for Spotlight results and Apps Launcher tiles.

use std::collections::HashMap;
use std::sync::Arc;

use rune::Pixels;
use shell_ui::MipmapIconPayload;

/// Maximum number of lazy `64x64` Spotlight result icon textures retained in the LRU cache.
pub const SPOTLIGHT_ICON_LRU_CAPACITY: usize = 32;

pub(in crate::state) struct SpotlightIconLru {
    pub(in crate::state) entries: HashMap<String, (Pixels, bool, u64)>,
    clock: u64,
    capacity: usize,
}

impl SpotlightIconLru {
    pub(in crate::state) fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
            capacity: capacity.max(1),
        }
    }

    pub(in crate::state) fn get(&mut self, key: &str) -> Option<(Pixels, bool)> {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        self.entries.get_mut(key).map(|(px, has, last_used)| {
            *last_used = tick;
            (px.clone(), *has)
        })
    }

    pub(in crate::state) fn insert(&mut self, key: String, pixels: Pixels, has_icon: bool) {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        if self.entries.len() >= self.capacity
            && !self.entries.contains_key(&key)
            && let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, _, last_used))| *last_used)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest_key);
        }
        self.entries.insert(key, (pixels, has_icon, tick));
    }

    pub(in crate::state) fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }
}

/// Maximum number of cached straight-alpha `96x96` Apps Launcher tile icons held in memory.
/// Sized comfortably above typical Start Menu catalogs (150–350 shortcuts) so reopening Apps
/// Launcher hits cache with zero re-decoding while staying bounded via LRU eviction.
pub(in crate::state) const APPS_LAUNCHER_ICON_CACHE_CAPACITY: usize = 512;

pub(in crate::state) struct LauncherIconLru {
    entries: HashMap<String, LauncherIconEntry>,
    clock: u64,
    capacity: usize,
}

/// Single-representation payload for an Apps Launcher tile: prefers the prebuilt linear-premultiplied
/// mip chain (eliminating the duplicate `128x128` straight-alpha buffer and reconstructing straight
/// `RGBA8` on demand from `mips[0]` for rare fallback callers) and falls back to straight `RGBA8`
/// only when no mip chain was provided.
enum LauncherIconStorage {
    Mips(Arc<MipmapIconPayload>),
    Straight {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
}

struct LauncherIconEntry {
    storage: LauncherIconStorage,
    last_used: u64,
}

impl LauncherIconLru {
    pub(in crate::state) fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
            capacity: capacity.max(1),
        }
    }

    fn touch(&mut self, key: &str) -> Option<&LauncherIconEntry> {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.last_used = tick;
        Some(entry)
    }

    pub(in crate::state) fn get(&mut self, key: &str) -> Option<(u32, u32, Vec<u8>)> {
        let entry = self.touch(key)?;
        match &entry.storage {
            LauncherIconStorage::Mips(payload) => payload
                .mips
                .first()
                .and_then(super::store::mip_level_to_straight_rgba),
            LauncherIconStorage::Straight {
                width,
                height,
                rgba,
            } => Some((*width, *height, rgba.clone())),
        }
    }

    pub(in crate::state) fn get_mips(&mut self, key: &str) -> Option<Arc<MipmapIconPayload>> {
        self.touch(key).and_then(|entry| match &entry.storage {
            LauncherIconStorage::Mips(payload) => Some(Arc::clone(payload)),
            LauncherIconStorage::Straight { .. } => None,
        })
    }

    /// Bumps `key`'s recency clock without cloning pixels or mip payloads.
    pub(in crate::state) fn touch_key(&mut self, key: &str) -> bool {
        self.touch(key).is_some()
    }

    pub(in crate::state) fn insert(
        &mut self,
        key: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        mips: Option<Arc<MipmapIconPayload>>,
    ) {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        if self.entries.len() >= self.capacity
            && !self.entries.contains_key(&key)
            && let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest_key);
        }
        let storage = match mips {
            Some(payload) => LauncherIconStorage::Mips(payload),
            None => LauncherIconStorage::Straight {
                width,
                height,
                rgba,
            },
        };
        self.entries.insert(
            key,
            LauncherIconEntry {
                storage,
                last_used: tick,
            },
        );
    }

    pub(in crate::state) fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    #[cfg(test)]
    pub(in crate::state) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Evicts least-recently-used entries down to `max_entries` and shrinks excess table capacity,
    /// returning the number of evicted entries.
    pub(in crate::state) fn trim_to(&mut self, max_entries: usize) -> usize {
        let current = self.entries.len();
        if current <= max_entries {
            if self.entries.capacity() > max_entries.saturating_mul(2).max(64) {
                self.entries.shrink_to(max_entries);
            }
            return 0;
        }
        let to_evict = current - max_entries;
        if max_entries == 0 {
            self.entries.clear();
            self.entries.shrink_to_fit();
            return to_evict;
        }
        let mut by_age: Vec<(u64, String)> = self
            .entries
            .iter()
            .map(|(k, entry)| (entry.last_used, k.clone()))
            .collect();
        by_age.sort_unstable_by_key(|(last_used, _)| *last_used);
        for (_, key) in by_age.into_iter().take(to_evict) {
            self.entries.remove(&key);
        }
        self.entries.shrink_to(max_entries);
        to_evict
    }

    #[cfg(test)]
    fn stores_raw_rgba(&self, key: &str) -> bool {
        matches!(
            self.entries.get(key).map(|entry| &entry.storage),
            Some(LauncherIconStorage::Straight { .. })
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_icon_lru_deduplicates_rgba_when_mips_present_and_reconstructs_straight_alpha() {
        let side = 16u32;
        let mut src = vec![0u8; (side * side * 4) as usize];
        for y in 0..side {
            for x in 0..side {
                let px = match (x < 8, y < 8) {
                    (true, true) => [255, 255, 255, 255],
                    (false, true) => [255, 255, 255, 128],
                    (true, false) => [220, 96, 40, 128],
                    (false, false) => [0, 0, 0, 0],
                };
                let off = ((y * side + x) * 4) as usize;
                src[off..off + 4].copy_from_slice(&px);
            }
        }

        let mips = shell_ui::build_straight_rgba_mip_payload(side, side, src.clone());
        assert!(mips.is_some());

        let mut lru = LauncherIconLru::new(8);
        lru.insert("app.dedup".into(), side, side, src, mips.clone());
        assert!(
            !lru.stores_raw_rgba("app.dedup"),
            "entry with mips must drop the duplicate straight-alpha Vec<u8>"
        );
        let served_mips = lru.get_mips("app.dedup").expect("mips cached");
        assert!(Arc::ptr_eq(&served_mips, mips.as_ref().unwrap()));

        let (w, h, reconstructed) = lru
            .get("app.dedup")
            .expect("get must reconstruct straight RGBA from mip0");
        assert_eq!((w, h), (side, side));

        let sample = |x: u32, y: u32| -> [u8; 4] {
            let off = ((y * side + x) * 4) as usize;
            [
                reconstructed[off],
                reconstructed[off + 1],
                reconstructed[off + 2],
                reconstructed[off + 3],
            ]
        };
        assert_eq!(sample(2, 2), [255, 255, 255, 255]);
        let semi_white = sample(12, 2);
        assert!(
            semi_white[0] >= 253 && semi_white[1] >= 253 && semi_white[2] >= 253,
            "reconstructed semi-transparent white must not show dark fringe: {semi_white:?}"
        );
        assert_eq!(semi_white[3], 128);

        let semi_orange = sample(2, 12);
        assert!(semi_orange[0].abs_diff(220) <= 2, "R mismatch: {semi_orange:?}");
        assert!(semi_orange[1].abs_diff(96) <= 2, "G mismatch: {semi_orange:?}");
        assert!(semi_orange[2].abs_diff(40) <= 2, "B mismatch: {semi_orange:?}");
        assert_eq!(semi_orange[3], 128);

        assert_eq!(sample(12, 12), [0, 0, 0, 0]);
    }
}
