//! Content-fingerprinted weak-reference deduplication table for shell icon CPU/mipmap payloads.
//!
//! Shares identical `Arc<[u8]>` straight-alpha buffers and `Arc<MipmapIconPayload>` mip chains
//! across Dock, Apps Launcher (Launchpad), and Spotlight so the same application icon occupies
//! one CPU allocation regardless of how many shell surfaces display it.
//!
//! Locking discipline: [`SharedIconPayloadTable`] is strictly a leaf lock inside [`super::UiIconStore`].
//! Heavy CPU work (such as mipmap generation) and all UI / Win32 / disk I/O must run outside it.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use shell_ui::MipmapIconPayload;
#[cfg(test)]
use shell_ui::{build_straight_rgba_mip_payload, pad_straight_rgba_to_square};

/// Triggers a lazy dead-`Weak` sweep whenever total tracked entries or cumulative insertions
/// cross this threshold so evicted icons never accumulate tombstones in long-running sessions.
const AUTO_PRUNE_THRESHOLD: usize = 256;

/// Primary bucket key combining image dimensions and the lower 64-bit full-content hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::state) struct IconPayloadKey {
    pub width: u32,
    pub height: u32,
    pub content_hash: u64,
}

/// Deterministic 128-bit dual-lane full-content fingerprint over `(width, height, rgba_bytes)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::state) struct IconContentFingerprint {
    pub lo: u64,
    pub hi: u64,
}

#[inline]
const fn splitmix64(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Computes a fast deterministic 128-bit fingerprint over dimensions and every byte of `rgba`.
pub(in crate::state) fn fingerprint_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> IconContentFingerprint {
    let dims = (u64::from(width) << 32) | u64::from(height);
    let len = rgba.len() as u64;
    let mut lo: u64 = 0xcbf2_9ce4_8422_2325 ^ dims;
    let mut hi: u64 = 0x9e37_79b9_7f4a_7c15 ^ dims.rotate_left(17) ^ len;
    lo = lo.wrapping_mul(0x0100_0000_01b3) ^ len;
    hi = hi.wrapping_mul(0x517c_c1b7_2722_0a95);

    let (chunks, remainder) = rgba.as_chunks::<8>();
    for &chunk in chunks {
        let word = u64::from_le_bytes(chunk);
        lo ^= word;
        lo = lo.wrapping_mul(0x0100_0000_01b3).rotate_left(13);
        hi ^= word.wrapping_add(0x9e37_79b9_7f4a_7c15);
        hi = hi.wrapping_mul(0x517c_c1b7_2722_0a95).rotate_left(19);
    }

    for &b in remainder {
        lo ^= u64::from(b);
        lo = lo.wrapping_mul(0x0100_0000_01b3);
        hi ^= u64::from(b).wrapping_add(0x9e);
        hi = hi.wrapping_mul(0x517c_c1b7_2722_0a95).rotate_left(7);
    }

    let final_lo = splitmix64(lo ^ hi.rotate_left(29));
    let final_hi = splitmix64(hi ^ lo.rotate_right(17));
    IconContentFingerprint {
        lo: if final_lo == 0 { 1 } else { final_lo },
        hi: if final_hi == 0 { 1 } else { final_hi },
    }
}

struct WeakMipmapEntry {
    fingerprint_hi: u64,
    payload: Weak<MipmapIconPayload>,
}

/// Zero-leak weak-reference deduplication table for straight-alpha `Arc<[u8]>` buffers and
/// linear-premultiplied `Arc<MipmapIconPayload>` chains across all shell icon surfaces.
#[derive(Default)]
pub(in crate::state) struct SharedIconPayloadTable {
    rgba_entries: HashMap<IconPayloadKey, Vec<Weak<[u8]>>>,
    mipmap_entries: HashMap<IconPayloadKey, Vec<WeakMipmapEntry>>,
    inserts_since_prune: usize,
}

impl SharedIconPayloadTable {
    pub(in crate::state) fn new() -> Self {
        Self::default()
    }

    /// Interns a straight-alpha RGBA buffer, returning an existing live `Arc<[u8]>` if an
    /// identical `(width, height, bytes)` payload is already resident anywhere in the shell.
    ///
    /// Performs exact full-slice byte equality on hash lookup to guarantee zero false-positive
    /// aliasing between distinct icons of the same dimensions.
    pub(in crate::state) fn intern_rgba(
        &mut self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Arc<[u8]> {
        let fp = fingerprint_rgba(width, height, &rgba);
        let key = IconPayloadKey {
            width,
            height,
            content_hash: fp.lo,
        };

        let bucket = self.rgba_entries.entry(key).or_default();
        let mut hit: Option<Arc<[u8]>> = None;
        bucket.retain(|weak| {
            let Some(existing) = weak.upgrade() else {
                return false;
            };
            if hit.is_none() && existing.as_ref() == rgba.as_slice() {
                hit = Some(existing);
            }
            true
        });
        if let Some(existing) = hit {
            return existing;
        }

        let shared: Arc<[u8]> = Arc::from(rgba);
        bucket.push(Arc::downgrade(&shared));
        self.inserts_since_prune = self.inserts_since_prune.saturating_add(1);
        self.maybe_auto_prune();
        shared
    }

    /// Looks up an already-built `Arc<MipmapIconPayload>` by its square dimensions and 128-bit
    /// straight-RGBA content fingerprint.
    pub(in crate::state) fn lookup_mipmaps_by_fp(
        &mut self,
        width: u32,
        height: u32,
        fp: IconContentFingerprint,
    ) -> Option<Arc<MipmapIconPayload>> {
        let key = IconPayloadKey {
            width,
            height,
            content_hash: fp.lo,
        };
        let mut hit: Option<Arc<MipmapIconPayload>> = None;
        let remove_bucket = if let Some(bucket) = self.mipmap_entries.get_mut(&key) {
            bucket.retain(|entry| {
                let Some(existing) = entry.payload.upgrade() else {
                    return false;
                };
                if hit.is_none()
                    && entry.fingerprint_hi == fp.hi
                    && existing.width == width
                    && existing.height == height
                {
                    hit = Some(existing);
                }
                true
            });
            bucket.is_empty()
        } else {
            false
        };
        if remove_bucket {
            self.mipmap_entries.remove(&key);
        }
        hit
    }

    /// Registers a freshly built `Arc<MipmapIconPayload>` under `(width, height, fp)`.
    /// If another thread raced and registered an equivalent live payload first, returns that
    /// existing `Arc` so only one allocation stays resident.
    pub(in crate::state) fn insert_mipmaps_by_fp(
        &mut self,
        width: u32,
        height: u32,
        fp: IconContentFingerprint,
        payload: Arc<MipmapIconPayload>,
    ) -> Arc<MipmapIconPayload> {
        let key = IconPayloadKey {
            width,
            height,
            content_hash: fp.lo,
        };
        let bucket = self.mipmap_entries.entry(key).or_default();
        let mut hit: Option<Arc<MipmapIconPayload>> = None;
        bucket.retain(|entry| {
            let Some(existing) = entry.payload.upgrade() else {
                return false;
            };
            if hit.is_none()
                && entry.fingerprint_hi == fp.hi
                && existing.width == width
                && existing.height == height
            {
                hit = Some(existing);
            }
            true
        });
        if let Some(existing) = hit {
            return existing;
        }

        bucket.push(WeakMipmapEntry {
            fingerprint_hi: fp.hi,
            payload: Arc::downgrade(&payload),
        });
        self.inserts_since_prune = self.inserts_since_prune.saturating_add(1);
        self.maybe_auto_prune();
        payload
    }

    /// Convenience single-threaded interning helper for unit tests: pads to square, checks for
    /// a live cached mip chain, and builds + registers one on miss.
    #[cfg(test)]
    pub(in crate::state) fn intern_mipmaps(
        &mut self,
        width: u32,
        height: u32,
        straight_rgba: Vec<u8>,
    ) -> Option<Arc<MipmapIconPayload>> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(straight_rgba.len()) {
            return None;
        }
        let (sq_w, sq_h, sq_rgba) = pad_straight_rgba_to_square(width, height, straight_rgba);
        let fp = fingerprint_rgba(sq_w, sq_h, &sq_rgba);
        if let Some(hit) = self.lookup_mipmaps_by_fp(sq_w, sq_h, fp) {
            return Some(hit);
        }
        let built = build_straight_rgba_mip_payload(sq_w, sq_h, sq_rgba)?;
        Some(self.insert_mipmaps_by_fp(sq_w, sq_h, fp, built))
    }

    /// Drops all dead `Weak` entries and shrinks excess hash-table capacity.
    pub(in crate::state) fn prune_dead(&mut self) {
        self.rgba_entries.retain(|_, bucket| {
            bucket.retain(|weak| weak.strong_count() > 0);
            !bucket.is_empty()
        });
        self.mipmap_entries.retain(|_, bucket| {
            bucket.retain(|entry| entry.payload.strong_count() > 0);
            !bucket.is_empty()
        });
        self.inserts_since_prune = 0;

        if self.rgba_entries.capacity() > self.rgba_entries.len().saturating_mul(2).max(64) {
            self.rgba_entries.shrink_to_fit();
        }
        if self.mipmap_entries.capacity() > self.mipmap_entries.len().saturating_mul(2).max(64) {
            self.mipmap_entries.shrink_to_fit();
        }
    }

    /// Total number of tracked weak slots (both RGBA buffers and mipmap chains).
    pub(in crate::state) fn len(&self) -> usize {
        let rgba_count: usize = self.rgba_entries.values().map(Vec::len).sum();
        let mip_count: usize = self.mipmap_entries.values().map(Vec::len).sum();
        rgba_count + mip_count
    }

    fn maybe_auto_prune(&mut self) {
        if self.inserts_since_prune >= AUTO_PRUNE_THRESHOLD || self.len() > AUTO_PRUNE_THRESHOLD {
            self.prune_dead();
        }
    }
}
