//! Apps Launcher tile icon decoding, persistent binary disk cache, mipmap caching, and UWP logo caching.

use std::path::Path;
use std::sync::Arc;

use shell_ui::MipmapIconPayload;
use shell_win32::{
    DiskIconCache, IconCacheKey, IconRgba, StraightIconRgba, extract_icon_for_shortcut,
    extract_icon_for_shortcut_native, icons::apply_dock_tile,
};

use super::store::UiIconStore;

const LAUNCHER_ICON_TILE_PX: u32 = 128;

impl UiIconStore {
    fn launcher_disk_cache(&self) -> Option<DiskIconCache> {
        self.async_loader().map(|loader| loader.disk_cache().clone())
    }

    fn insert_launcher_icon_entry(
        &self,
        app_id: &str,
        width: u32,
        height: u32,
        straight: Vec<u8>,
    ) -> (u32, u32, Vec<u8>) {
        let mips = self.intern_mip_payload(width, height, straight.clone());
        let fallback_rgba: Arc<[u8]> = if mips.is_some() {
            Arc::from([])
        } else {
            self.intern_rgba_payload(width, height, straight.clone())
        };
        let mut cache = self
            .launcher_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.insert(app_id.to_string(), width, height, fallback_rgba, mips);
        (width, height, straight)
    }

    fn load_launcher_icon_from_disk_mips(&self, app_id: &str, key: IconCacheKey) -> bool {
        let Some(disk) = self.launcher_disk_cache() else {
            return false;
        };
        let Some(cached) = disk.read_straight(key) else {
            return false;
        };
        let Some(payload) = self.intern_mip_payload(cached.width, cached.height, cached.pixels)
        else {
            return false;
        };
        let mut cache = self
            .launcher_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.insert(
            app_id.to_string(),
            cached.width,
            cached.height,
            Arc::<[u8]>::from([]),
            Some(payload),
        );
        true
    }

    fn load_launcher_icon_from_disk(
        &self,
        app_id: &str,
        key: IconCacheKey,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let disk = self.launcher_disk_cache()?;
        let cached = disk.read_straight(key)?;
        Some(self.insert_launcher_icon_entry(app_id, cached.width, cached.height, cached.pixels))
    }

    fn persist_launcher_icon_to_disk(
        &self,
        key: IconCacheKey,
        width: u32,
        height: u32,
        straight: &[u8],
    ) {
        if let Some(disk) = self.launcher_disk_cache() {
            let payload = StraightIconRgba {
                width,
                height,
                pixels: straight.to_vec(),
            };
            let _ = disk.write_straight(key, &payload);
        }
    }

    /// Returns a cached straight-alpha `(width, height, rgba)` Apps Launcher icon if already decoded.
    #[allow(dead_code)]
    pub fn get_cached_launcher_icon(&self, app_id: &str) -> Option<(u32, u32, Vec<u8>)> {
        self.launcher_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(app_id)
    }

    /// Returns the cached prebuilt mip chain for an Apps Launcher tile (O(1) `Arc` clone), so the
    /// UI thread only wraps it via `MipmapIconHandle::from_payload` instead of regenerating mips.
    pub fn get_cached_launcher_icon_mips(&self, app_id: &str) -> Option<Arc<MipmapIconPayload>> {
        self.launcher_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mips(app_id)
    }

    /// Marks `ordered_ids` in reverse order so index `0` (Page 1, top-left) becomes the most
    /// recently used entry and is protected from idle LRU eviction ahead of trailing pages.
    pub fn prioritize_launcher_icon_lru(&self, ordered_ids: &[String]) {
        let mut cache = self
            .launcher_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for id in ordered_ids.iter().rev() {
            cache.touch_key(id);
        }
    }

    /// Attempts a fast zero-COM/zero-WinRT disk-cache load into RAM for `app_id`.
    /// Returns `true` if the icon is now hot in the in-memory mipmap LRU.
    pub fn try_warm_launcher_icon_from_disk(
        &self,
        app_id: &str,
        icon_path: Option<&Path>,
        launch_path: Option<&Path>,
        aumid: Option<&str>,
    ) -> bool {
        if self.get_cached_launcher_icon_mips(app_id).is_some() {
            return true;
        }
        let (icon_tiles, dark_tiles) = self.launcher_tile_style();
        if (icon_path.is_some() || launch_path.is_some())
            && self.load_launcher_icon_from_disk_mips(
                app_id,
                IconCacheKey::for_launcher_paths_with_style(
                    app_id,
                    icon_path,
                    launch_path,
                    LAUNCHER_ICON_TILE_PX,
                    icon_tiles,
                    dark_tiles,
                ),
            )
        {
            return true;
        }
        if let Some(aumid) = aumid
            && self.load_launcher_icon_from_disk_mips(
                app_id,
                IconCacheKey::for_launcher_uwp_with_style(
                    app_id,
                    aumid,
                    LAUNCHER_ICON_TILE_PX,
                    icon_tiles,
                    dark_tiles,
                ),
            )
        {
            return true;
        }
        false
    }

    /// Evicts least-recently-used Apps Launcher icon cache entries down to `retain` entries
    /// while the Launcher is closed and idle, returning the number of evicted entries.
    pub fn trim_launcher_icons_to(&self, retain: usize) -> usize {
        let evicted = self
            .launcher_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim_to(retain);
        if evicted > 0 {
            self.prune_dead_icon_payloads();
        }
        evicted
    }

    /// Decodes a `128x128` icon on a background STA worker using Explorer's shortcut icon
    /// resolution (`icon_path` + `launch_path` fallback), honoring Dock's icon mask setting
    /// (native transparent silhouette by default, or light/dark squircle tile via `apply_dock_tile`),
    /// persists it to the binary `RNICON01` disk cache, and caches its mip chain in RAM.
    pub fn extract_and_cache_launcher_icon_for_paths(
        &self,
        app_id: &str,
        icon_path: Option<&Path>,
        launch_path: Option<&Path>,
    ) -> Option<(u32, u32, Vec<u8>)> {
        if let Some(cached) = self.get_cached_launcher_icon(app_id) {
            return Some(cached);
        }
        let (icon_tiles, dark_tiles) = self.launcher_tile_style();
        let disk_key = IconCacheKey::for_launcher_paths_with_style(
            app_id,
            icon_path,
            launch_path,
            LAUNCHER_ICON_TILE_PX,
            icon_tiles,
            dark_tiles,
        );
        if let Some(from_disk) = self.load_launcher_icon_from_disk(app_id, disk_key) {
            return Some(from_disk);
        }
        let icon = if icon_tiles {
            let raw = extract_icon_for_shortcut(icon_path, launch_path, 256).ok()?;
            apply_dock_tile(&raw, LAUNCHER_ICON_TILE_PX, dark_tiles)
        } else {
            extract_icon_for_shortcut_native(icon_path, launch_path, LAUNCHER_ICON_TILE_PX).ok()?
        };
        let straight = icon.to_straight_rgba();
        self.persist_launcher_icon_to_disk(disk_key, icon.width, icon.height, &straight);
        Some(self.insert_launcher_icon_entry(app_id, icon.width, icon.height, straight))
    }

    /// Decodes a `96x96` icon for an Apps Launcher tile from a single path and caches it.
    #[allow(dead_code)]
    pub fn extract_and_cache_launcher_icon(
        &self,
        app_id: &str,
        icon_path: &Path,
    ) -> Option<(u32, u32, Vec<u8>)> {
        self.extract_and_cache_launcher_icon_for_paths(app_id, Some(icon_path), None)
    }

    /// Decodes a high-DPI UWP/MSIX logo strictly on an **MTA** worker thread honoring Dock's
    /// icon mask setting (native transparent silhouette by default, or light/dark squircle tile),
    /// persists it to `DiskIconCache`, converts premultiplied RGBA to straight-alpha RGBA, and
    /// stores it in `launcher_icons`.
    ///
    /// **NEVER** call on a dedicated STA thread (use `submit_mta` exclusively).
    pub fn cache_launcher_uwp_logo_on_mta(
        &self,
        app_id: &str,
        aumid: &str,
    ) -> Option<(u32, u32, Vec<u8>)> {
        if let Some(cached) = self.get_cached_launcher_icon(app_id) {
            return Some(cached);
        }
        let (icon_tiles, dark_tiles) = self.launcher_tile_style();
        let disk_key = IconCacheKey::for_launcher_uwp_with_style(
            app_id,
            aumid,
            LAUNCHER_ICON_TILE_PX,
            icon_tiles,
            dark_tiles,
        );
        if let Some(from_disk) = self.load_launcher_icon_from_disk(app_id, disk_key) {
            return Some(from_disk);
        }
        let (w, h, premul) = crate::os_services::extract_uwp_logo_on_mta_with_style(
            aumid,
            LAUNCHER_ICON_TILE_PX,
            icon_tiles,
            dark_tiles,
        )?;
        let straight = IconRgba {
            width: w,
            height: h,
            pixels: premul,
        }
        .to_straight_rgba();
        self.persist_launcher_icon_to_disk(disk_key, w, h, &straight);
        Some(self.insert_launcher_icon_entry(app_id, w, h, straight))
    }
}
