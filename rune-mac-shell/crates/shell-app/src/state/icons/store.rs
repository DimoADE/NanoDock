//! `UiIconStore` struct definition, constructors, invalidation, and fallback accessors.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rune::Pixels;
use shell_ui::{MipmapIconHandle, RgbaImage, TrayPixelCache};
use shell_win32::AsyncDockIconLoader;

use super::lru::{
    APPS_LAUNCHER_ICON_CACHE_CAPACITY, LauncherIconLru, SPOTLIGHT_ICON_LRU_CAPACITY,
    SpotlightIconLru,
};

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
    pub(super) next_retry: Option<Instant>,
    pub(super) failed_attempts: u32,
}

/// Shared straight-alpha `rune::Pixels` texture cache with tiered icon resolution:
/// - Dock & Recycle Bin: `128x128` RGBA (64 KB/icon, plus lightweight straight fallback for Window Fan)
/// - MenuBar System Tray: `32x32` (<=150% DPI) or `48x48` (>150% DPI) with 64-bit hash dedup
/// - Spotlight Search: lazy `64x64` decode only for visible top-8 matches with 32-entry LRU
///   cleared when Spotlight closes.
/// - Apps Launcher: bounded 512-entry LRU `96x96` straight-alpha RGBA cache.
pub struct UiIconStore {
    pub tray_launchers: Mutex<Vec<(String,Pixels)>>,
    pub dock_style: std::sync::Mutex<(bool,bool)>,
    /// Launchpad icon mask style `(icon_tiles, dark_tiles)`, synced with Dock's icon mask setting
    /// (`(false, false)` default = native icons without squircle mask).
    pub(super) launcher_tile_style: Mutex<(bool, bool)>,
    launcher_icon_epoch: AtomicU64,
    async_loader: Mutex<Option<Arc<AsyncDockIconLoader>>>,
    pub(in crate::state) dock_pixels: Mutex<HashMap<String, CachedDockIcon>>,
    pub(super) pending_overflow: Mutex<HashMap<String, CachedDockIcon>>,
    /// `app_id -> (next_retry_at, failed_attempts)` for Dock slots whose icon could not be resolved
    /// yet (cold-starting apps, late `WM_SETICON`, slow AppsFolder registration), so a transient
    /// failure never pins a monogram placeholder for the lifetime of the slot.
    pub(super) dock_icon_retry: Mutex<HashMap<String, (Instant, u32)>>,
    pub(super) launcher_icons: Mutex<LauncherIconLru>,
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
            async_loader: Mutex::new(None),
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

    /// Invalidates all cached Dock icon textures so toggling `icon_tiles` hot-reloads every slot.
    pub fn invalidate_all_dock_icons(&self) {
        self.dock_pixels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.pending_overflow.lock().unwrap_or_else(|e| e.into_inner()).clear();
        if let Some(loader) = self.async_loader() {
            loader.clear_in_flight();
        }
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

    /// Materialize straight RGBA only for consumers such as notifications and window fans.
    pub fn dock_fallback_rgba(&self, app_id: &str) -> Option<RgbaImage> {
        let pixels = {
            let icons = self.dock_pixels.lock().unwrap_or_else(|e| e.into_inner());
            let slot = icons.get(app_id).or_else(|| {
                icons.iter().find(|(key, _)| key.eq_ignore_ascii_case(app_id)).map(|(_, slot)| slot)
            })?;
            if slot.load_state != DockIconLoadState::Resolved {
                return None;
            }
            slot.pixels.clone()
        };
        let (width, height, rgba) = pixels.to_rgba()?;
        RgbaImage::new(width, height, rgba)
    }
}
