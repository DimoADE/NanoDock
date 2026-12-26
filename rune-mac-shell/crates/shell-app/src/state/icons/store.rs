//! `UiIconStore` struct definition, constructors, invalidation, and fallback accessors.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use macos_optical::{MipLevel, linear_to_srgb, srgb_to_linear};
use rune::Pixels;
use shell_ui::{
    MipmapIconHandle, MipmapIconPayload, RgbaImage, TrayPixelCache,
    build_straight_rgba_mip_payload, pad_straight_rgba_to_square,
};
use shell_win32::{
    AsyncDockIconLoader, DEFAULT_DOCK_ICON_SIZE_DIP, DEFAULT_DOCK_MAGNIFY_PERCENT, DOCK_ICON_SIZE,
    icons::{DOCK_ICON_COMPACT_SIZE, dock_icon_target_px},
    query_primary_monitor_metrics,
};

use super::lru::{
    APPS_LAUNCHER_ICON_CACHE_CAPACITY, LauncherIconLru, SPOTLIGHT_ICON_LRU_CAPACITY,
    SpotlightIconLru,
};
use super::payload_dedup::{SharedIconPayloadTable, fingerprint_rgba};

const LINEAR_TO_SRGB_LUT_LEN: usize = 4096;
const LINEAR_TO_SRGB_LUT_MAX_IDX: f32 = (LINEAR_TO_SRGB_LUT_LEN - 1) as f32;

fn srgb_to_linear_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)))
}

fn linear_to_srgb_lut() -> &'static [u8; LINEAR_TO_SRGB_LUT_LEN] {
    static LUT: OnceLock<[u8; LINEAR_TO_SRGB_LUT_LEN]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let lin = i as f32 / LINEAR_TO_SRGB_LUT_MAX_IDX;
            (linear_to_srgb(lin) * 255.0).round().clamp(0.0, 255.0) as u8
        })
    })
}

/// Converts a linear-premultiplied sRGB [`MipLevel`] (`[r_pm_srgb, g_pm_srgb, b_pm_srgb, a]`)
/// back to straight-alpha sRGB `RGBA8` (`[r_srgb, g_srgb, b_srgb, a]`) in linear light so
/// semi-transparent edges retain exact color without black or bright fringe halos.
pub(super) fn mip_level_to_straight_rgba(level: &MipLevel) -> Option<(u32, u32, Vec<u8>)> {
    let expected = (level.width as usize)
        .checked_mul(level.height as usize)
        .and_then(|n| n.checked_mul(4));
    if level.width == 0 || level.height == 0 || expected != Some(level.pixels.len()) {
        return None;
    }
    let s2l = srgb_to_linear_lut();
    let l2s = linear_to_srgb_lut();
    let mut out = Vec::with_capacity(level.pixels.len());
    for &[r, g, b, a] in level.pixels.as_chunks::<4>().0 {
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            out.extend_from_slice(&[r, g, b, 255]);
        } else {
            let inv_alpha = 255.0 / f32::from(a);
            let lr = (s2l[usize::from(r)] * inv_alpha).clamp(0.0, 1.0);
            let lg = (s2l[usize::from(g)] * inv_alpha).clamp(0.0, 1.0);
            let lb = (s2l[usize::from(b)] * inv_alpha).clamp(0.0, 1.0);
            let sr = l2s[((lr * LINEAR_TO_SRGB_LUT_MAX_IDX + 0.5) as usize)
                .min(LINEAR_TO_SRGB_LUT_LEN - 1)];
            let sg = l2s[((lg * LINEAR_TO_SRGB_LUT_MAX_IDX + 0.5) as usize)
                .min(LINEAR_TO_SRGB_LUT_LEN - 1)];
            let sb = l2s[((lb * LINEAR_TO_SRGB_LUT_MAX_IDX + 0.5) as usize)
                .min(LINEAR_TO_SRGB_LUT_LEN - 1)];
            out.extend_from_slice(&[sr, sg, sb, a]);
        }
    }
    Some((level.width, level.height, out))
}

fn default_dock_target_px() -> u32 {
    let scale = query_primary_monitor_metrics().scale;
    let base_dip = DEFAULT_DOCK_ICON_SIZE_DIP as f32;
    let mag_max_dip = base_dip * (DEFAULT_DOCK_MAGNIFY_PERCENT as f32 / 100.0);
    dock_icon_target_px(scale, base_dip, mag_max_dip)
}

/// Backoff schedule between Dock icon re-extraction attempts after a failed resolve.
pub(super) const DOCK_ICON_RETRY_BACKOFF_MS: [u64; 5] = [1_500, 4_000, 10_000, 30_000, 60_000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DockIconLoadState {
    Resolved,
    Pending,
    Failed,
}

pub(in crate::state) struct CachedDockIcon {
    pub(super) pixels: Pixels,
    pub(super) gpu_icon: MipmapIconHandle,
    pub(super) has_icon: bool,
    pub(super) load_state: DockIconLoadState,
    pub(super) style_hash: u64,
    pub(super) source_hash: u64,
}

pub(super) struct CachedSpecialIcon {
    pub(super) pixels: Pixels,
    pub(super) gpu_icon: MipmapIconHandle,
    pub(super) has_icon: bool,
    pub(super) load_state: DockIconLoadState,
    pub(super) target_px: u32,
    pub(super) next_retry: Option<Instant>,
    pub(super) failed_attempts: u32,
}

/// Shared straight-alpha `rune::Pixels` texture cache with tiered icon resolution:
/// - Dock & Recycle Bin: `128x128` RGBA (64 KB/icon, plus lightweight straight fallback for Window Fan)
/// - MenuBar System Tray: `32x32` (<=150% DPI) or `48x48` (>150% DPI) with 64-bit hash dedup
/// - Spotlight Search: lazy `64x64` decode only for visible top-8 matches with 32-entry LRU
///   cleared when Spotlight closes.
/// - Apps Launcher: bounded 192-entry LRU mipmap icon cache.
pub struct UiIconStore {
    pub tray_launchers: Mutex<Vec<(String,Pixels)>>,
    pub dock_style: std::sync::Mutex<(bool,bool)>,
    /// Launchpad icon mask style `(icon_tiles, dark_tiles)`, synced with Dock's icon mask setting
    /// (`(false, false)` default = native icons without squircle mask).
    pub(super) launcher_tile_style: Mutex<(bool, bool)>,
    launcher_icon_epoch: AtomicU64,
    dock_target_px: AtomicU32,
    async_loader: Mutex<Option<Arc<AsyncDockIconLoader>>>,
    /// Leaf-level weak-reference content deduplication table shared across Dock, Launchpad,
    /// and Spotlight so identical icons reuse one single `Arc` CPU/mipmap allocation.
    pub(in crate::state) payload_dedup: Mutex<SharedIconPayloadTable>,
    pub(in crate::state) dock_pixels: Mutex<HashMap<String, CachedDockIcon>>,
    pub(super) pending_overflow: Mutex<HashMap<String, CachedDockIcon>>,
    /// `app_id -> (next_retry_at, failed_attempts)` for Dock slots whose icon could not be resolved
    /// yet (cold-starting apps, late `WM_SETICON`, slow AppsFolder registration), so a transient
    /// failure never pins a monogram placeholder for the lifetime of the slot.
    pub(super) dock_icon_retry: Mutex<HashMap<String, (Instant, u32)>>,
    pub(in crate::state) launcher_icons: Mutex<LauncherIconLru>,
    pub(super) tray_pixels: Mutex<TrayPixelCache>,
    pub(super) spotlight_lru: Mutex<SpotlightIconLru>,
    pub(super) utility_icons: Mutex<HashMap<&'static str, (Pixels, MipmapIconHandle)>>,
    pub(super) recycle_empty: Mutex<Option<CachedSpecialIcon>>,
    pub(super) recycle_full: Mutex<Option<CachedSpecialIcon>>,
    pub(super) downloads_folder_icon: Mutex<Option<(String, CachedSpecialIcon)>>,
}

impl Default for UiIconStore {
    fn default() -> Self {
        Self {
            tray_launchers:Mutex::new(Vec::new()),
            dock_style:std::sync::Mutex::new((false,true)),
            launcher_tile_style: Mutex::new((false, false)),
            launcher_icon_epoch: AtomicU64::new(0),
            dock_target_px: AtomicU32::new(default_dock_target_px()),
            async_loader: Mutex::new(None),
            payload_dedup: Mutex::new(SharedIconPayloadTable::new()),
            dock_pixels: Mutex::new(HashMap::new()),
            dock_icon_retry: Mutex::new(HashMap::new()),
            pending_overflow: Mutex::new(HashMap::new()),
            launcher_icons: Mutex::new(LauncherIconLru::new(APPS_LAUNCHER_ICON_CACHE_CAPACITY)),
            tray_pixels: Mutex::new(TrayPixelCache::new()),
            spotlight_lru: Mutex::new(SpotlightIconLru::new(SPOTLIGHT_ICON_LRU_CAPACITY)),
            utility_icons: Mutex::new(HashMap::new()),
            recycle_empty: Mutex::new(None),
            recycle_full: Mutex::new(None),
            downloads_folder_icon: Mutex::new(None),
        }
    }
}

impl UiIconStore {
    /// Creates a [`UiIconStore`] backed by a live two-tier [`AsyncDockIconLoader`] (binary disk
    /// cache + procedural Frame-0 placeholder + background STA COM hot-swap) so the UI thread
    /// performs zero synchronous `IShellItemImageFactory` / `SHGetFileInfoW` calls.
    pub fn with_async_loader(loader: Arc<AsyncDockIconLoader>) -> Self {
        let store = Self::default();
        *store
            .async_loader
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(loader);
        store
    }

    #[inline]
    pub(super) fn async_loader(&self) -> Option<Arc<AsyncDockIconLoader>> {
        self.async_loader
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Registers a wake hook invoked whenever the STA background icon worker finishes an icon so
    /// Rune's `shell_dock_poll` immediately drains and presents the real icon texture.
    pub fn set_async_loader_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(loader) = self.async_loader() {
            loader.set_on_ready_wake(wake);
        }
    }

    /// Invalidates the cached Dock icon texture for `app_id` (case-insensitive) so the next
    /// `build_dock_items*` call reloads it immediately (e.g. after Change Icon / Reset Icon).
    pub fn invalidate_dock_icon(&self, app_id: &str) {
        let target = app_id.trim();
        if target.is_empty() {
            return;
        }
        let mut map = self.dock_pixels.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|k, _| !k.eq_ignore_ascii_case(target));
        self.pending_overflow.lock().unwrap_or_else(|e| e.into_inner())
            .retain(|k, _| !k.eq_ignore_ascii_case(target));
        if let Some(loader) = self.async_loader() {
            loader.clear_in_flight();
        }
    }

    /// Returns the active DPI-tiered Dock icon extraction resolution (`128` or `256` px).
    #[inline]
    pub fn dock_icon_target_px(&self) -> u32 {
        match self.dock_target_px.load(Ordering::Acquire) {
            DOCK_ICON_COMPACT_SIZE => DOCK_ICON_COMPACT_SIZE,
            _ => DOCK_ICON_SIZE,
        }
    }

    /// Recomputes and stores the active Dock icon resolution tier (`128` vs `256` px) from the
    /// monitor DPI scale, base Dock icon DIP size, and peak magnified DIP size.
    ///
    /// Changing the tier automatically alters `dock_icon_style_hash` and `RNICON01` cache keys
    /// on the next Dock sync so 200% DPI or enlarged magnification never reuses a stale `128px`
    /// icon.
    pub fn set_dock_icon_resolution(
        &self,
        dpi_scale: f32,
        dock_icon_size_dip: f32,
        magnification_max_dip: f32,
    ) -> u32 {
        let target = dock_icon_target_px(dpi_scale, dock_icon_size_dip, magnification_max_dip);
        self.dock_target_px.store(target, Ordering::Release);
        target
    }

    /// Interns a straight-alpha RGBA buffer through the leaf-level [`SharedIconPayloadTable`].
    pub(in crate::state) fn intern_rgba_payload(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Arc<[u8]> {
        self.payload_dedup
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .intern_rgba(width, height, rgba)
    }

    /// Interns a square-padded linear-premultiplied mipmap chain through [`SharedIconPayloadTable`],
    /// keeping the leaf lock strictly outside CPU mipmap generation.
    pub(in crate::state) fn intern_mip_payload(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Option<Arc<MipmapIconPayload>> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return None;
        }
        let (sq_w, sq_h, sq_rgba) = pad_straight_rgba_to_square(width, height, rgba);
        let fp = fingerprint_rgba(sq_w, sq_h, &sq_rgba);
        {
            let mut table = self
                .payload_dedup
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = table.lookup_mipmaps_by_fp(sq_w, sq_h, fp) {
                return Some(hit);
            }
        }
        let built = build_straight_rgba_mip_payload(sq_w, sq_h, sq_rgba)?;
        let mut table = self
            .payload_dedup
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Some(table.insert_mipmaps_by_fp(sq_w, sq_h, fp, built))
    }

    /// Registers an already-built `MipmapIconPayload` in [`SharedIconPayloadTable`] under its
    /// square straight-RGBA fingerprint so other surfaces (Launcher / Dock) share it.
    pub(super) fn register_mip_payload(
        &self,
        width: u32,
        height: u32,
        straight_rgba: &[u8],
        payload: Arc<MipmapIconPayload>,
    ) -> Arc<MipmapIconPayload> {
        let fp = fingerprint_rgba(width, height, straight_rgba);
        self.payload_dedup
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert_mipmaps_by_fp(width, height, fp, payload)
    }

    /// Loads straight-alpha sRGB `RGBA8` pixels into a [`Pixels`] handle backed by a deduplicated
    /// `Arc<[u8]>` from [`SharedIconPayloadTable`].
    pub(in crate::state) fn load_shared_straight_rgba(
        &self,
        pixels: &Pixels,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> bool {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return false;
        }
        let (sq_w, sq_h, sq_rgba) = pad_straight_rgba_to_square(width, height, rgba);
        let shared = self.intern_rgba_payload(sq_w, sq_h, sq_rgba);
        pixels.set_shared(sq_w, sq_h, shared);
        true
    }

    /// Creates a brand-new Dock icon `(Pixels, MipmapIconHandle, has_icon)` pair sharing its
    /// `Arc<MipmapIconPayload>` through [`SharedIconPayloadTable`].
    pub(super) fn create_dock_gpu_icon(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> (Pixels, MipmapIconHandle, bool) {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return (Pixels::new(), MipmapIconHandle::new(), false);
        }
        let (sq_w, sq_h, sq_rgba) = pad_straight_rgba_to_square(width, height, rgba);
        if let Some(payload) = self.intern_mip_payload(sq_w, sq_h, sq_rgba.clone()) {
            return (Pixels::new(), MipmapIconHandle::from_payload(payload), true);
        }
        let pixels = Pixels::new();
        let ok = self.load_shared_straight_rgba(&pixels, sq_w, sq_h, sq_rgba);
        (pixels, MipmapIconHandle::new(), ok)
    }

    /// Hot-swaps an existing Dock icon's [`MipmapIconHandle`] in place (zero layout churn),
    /// registering the built mip chain in [`SharedIconPayloadTable`] and keeping `pixels` empty
    /// whenever `gpu_icon` succeeds.
    pub(super) fn update_dock_gpu_icon(
        &self,
        pixels: &Pixels,
        gpu_icon: &MipmapIconHandle,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> bool {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return false;
        }
        let (sq_w, sq_h, sq_rgba) = pad_straight_rgba_to_square(width, height, rgba);
        gpu_icon.set_straight_rgba(sq_w, sq_h, &sq_rgba);
        if gpu_icon.generation() > 0 {
            if let Some(snap) = gpu_icon.snapshot() {
                let _ = self.register_mip_payload(sq_w, sq_h, &sq_rgba, snap);
            }
            if pixels.size() != (0, 0) {
                pixels.set(0, 0, Vec::new());
            }
            true
        } else {
            self.load_shared_straight_rgba(pixels, sq_w, sq_h, sq_rgba)
        }
    }

    /// Sweeps dead weak references from [`SharedIconPayloadTable`].
    pub fn prune_dead_icon_payloads(&self) {
        self.payload_dedup
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .prune_dead();
    }

    /// Invalidates all cached Dock icon textures so toggling `icon_tiles` hot-reloads every slot.
    pub fn invalidate_all_dock_icons(&self) {
        self.dock_pixels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.pending_overflow
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        if let Some(loader) = self.async_loader() {
            loader.clear_in_flight();
        }
        self.prune_dead_icon_payloads();
    }

    /// Returns the active Launchpad icon mask style `(icon_tiles, dark_tiles)`.
    #[inline]
    pub fn launcher_tile_style(&self) -> (bool, bool) {
        *self
            .launcher_tile_style
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Monotonic generation bumped whenever Launchpad icon caches are invalidated due to a Dock
    /// icon mask change (`原生图标` / `亮色背景` / `暗色背景`).
    #[inline]
    pub fn launcher_icon_epoch(&self) -> u64 {
        self.launcher_icon_epoch.load(Ordering::Acquire)
    }

    /// Updates Launchpad's `(icon_tiles, dark_tiles)` mask style, clearing cached Launchpad icons
    /// and bumping [`Self::launcher_icon_epoch`] whenever the effective style changes.
    pub fn set_launcher_tile_style(&self, icon_tiles: bool, dark_tiles: bool) -> bool {
        let next = (icon_tiles, icon_tiles && dark_tiles);
        let changed = {
            let mut guard = self
                .launcher_tile_style
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *guard == next {
                false
            } else {
                *guard = next;
                true
            }
        };
        if changed {
            self.invalidate_all_launcher_icons();
        }
        changed
    }

    /// Clears all in-memory Launchpad icon mip caches and bumps the invalidation epoch so open or
    /// warm Launchpad sessions reload icons cleanly under the updated Dock icon mask style.
    pub fn invalidate_all_launcher_icons(&self) {
        self.launcher_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.launcher_icon_epoch.fetch_add(1, Ordering::AcqRel);
        self.prune_dead_icon_payloads();
    }

    /// Returns `true` if `app_id` currently has a cached Dock slot marked as `Failed`.
    #[cfg(test)]
    pub(in crate::state) fn dock_slot_is_failed(&self, app_id: &str) -> bool {
        self.dock_pixels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(app_id)
            .is_some_and(|slot| slot.load_state == DockIconLoadState::Failed)
    }

    /// Returns `true` if `app_id` currently has a cached Dock slot marked as `Resolved`.
    #[cfg(test)]
    pub(in crate::state) fn dock_slot_is_resolved(&self, app_id: &str) -> bool {
        self.dock_pixels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(app_id)
            .is_some_and(|slot| slot.load_state == DockIconLoadState::Resolved)
    }

    /// Trims the backing [`AsyncDockIconLoader`]'s in-memory straight-alpha LRU down to at most
    /// `max_bytes` (no-op when no async loader is attached).
    pub fn trim_async_loader_mem_lru(&self, max_bytes: usize) {
        if let Some(loader) = self.async_loader() {
            loader.trim_mem_lru(max_bytes);
        }
        self.prune_dead_icon_payloads();
    }

    /// Materialize straight RGBA on demand for consumers such as notifications, Stage Manager,
    /// and window fans directly from the cached GPU mipmap chain (preferring `<= 128x128` mip1
    /// for `256x256` Dock icons so slots do not retain a duplicate `256x256` `Pixels` copy).
    pub fn dock_fallback_rgba(&self, app_id: &str) -> Option<RgbaImage> {
        const DOCK_FALLBACK_MAX_SIDE: u32 = 128;
        let (gpu_icon, pixels) = {
            let icons = self.dock_pixels.lock().unwrap_or_else(|e| e.into_inner());
            let slot = icons.get(app_id).or_else(|| {
                icons
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(app_id))
                    .map(|(_, slot)| slot)
            })?;
            if slot.load_state != DockIconLoadState::Resolved {
                return None;
            }
            (slot.gpu_icon.clone(), slot.pixels.clone())
        };
        if let Some(payload) = gpu_icon.snapshot() {
            let mip = payload
                .mips
                .iter()
                .find(|m| m.width <= DOCK_FALLBACK_MAX_SIDE && m.height <= DOCK_FALLBACK_MAX_SIDE)
                .or_else(|| payload.mips.first());
            if let Some((width, height, rgba)) = mip.and_then(mip_level_to_straight_rgba) {
                return RgbaImage::new(width, height, rgba);
            }
        }
        let (width, height, rgba) = pixels.to_rgba()?;
        RgbaImage::new(width, height, rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_gpu_icon_avoids_duplicate_pixels_and_preserves_alpha_on_fallback_readback() {
        let pixels = Pixels::new();
        let gpu_icon = MipmapIconHandle::new();

        // Build a 256x256 icon with opaque white, semi-transparent white, semi-transparent color,
        // and fully transparent quadrants to verify zero black/white fringe on linear unpremul.
        let side = 256u32;
        let mut rgba = vec![0u8; (side * side * 4) as usize];
        for y in 0..side {
            for x in 0..side {
                let px = match (x < 128, y < 128) {
                    (true, true) => [255, 255, 255, 255],
                    (false, true) => [255, 255, 255, 128],
                    (true, false) => [48, 160, 240, 128],
                    (false, false) => [0, 0, 0, 0],
                };
                let off = ((y * side + x) * 4) as usize;
                rgba[off..off + 4].copy_from_slice(&px);
            }
        }

        let store = UiIconStore::default();
        assert!(store.update_dock_gpu_icon(&pixels, &gpu_icon, side, side, rgba));
        assert!(gpu_icon.generation() > 0);
        assert_eq!(
            pixels.size(),
            (0, 0),
            "Dock slot must not hold a duplicate 256x256 Pixels copy when gpu_icon is populated"
        );
        assert!(pixels.to_rgba().is_none());

        store.dock_pixels.lock().unwrap().insert(
            "demo.app".to_string(),
            CachedDockIcon {
                pixels,
                gpu_icon,
                has_icon: true,
                load_state: DockIconLoadState::Resolved,
                style_hash: 1,
                source_hash: 1,
            },
        );

        let fallback = store
            .dock_fallback_rgba("DEMO.APP")
            .expect("dock_fallback_rgba must reconstruct straight RGBA from gpu_icon");
        assert_eq!((fallback.width, fallback.height), (128, 128));

        let sample = |x: u32, y: u32| -> [u8; 4] {
            let off = ((y * fallback.width + x) * 4) as usize;
            [
                fallback.rgba[off],
                fallback.rgba[off + 1],
                fallback.rgba[off + 2],
                fallback.rgba[off + 3],
            ]
        };
        assert_eq!(sample(32, 32), [255, 255, 255, 255]);
        let semi_white = sample(96, 32);
        assert!(
            semi_white[0] >= 253 && semi_white[1] >= 253 && semi_white[2] >= 253,
            "semi-transparent white must not darken: {semi_white:?}"
        );
        assert!(semi_white[3].abs_diff(128) <= 2, "alpha mismatch: {semi_white:?}");

        let semi_blue = sample(32, 96);
        assert!(semi_blue[0].abs_diff(48) <= 3, "R mismatch: {semi_blue:?}");
        assert!(semi_blue[1].abs_diff(160) <= 3, "G mismatch: {semi_blue:?}");
        assert!(semi_blue[2].abs_diff(240) <= 3, "B mismatch: {semi_blue:?}");
        assert!(semi_blue[3].abs_diff(128) <= 2, "A mismatch: {semi_blue:?}");

        assert_eq!(sample(96, 96), [0, 0, 0, 0]);
    }
}
