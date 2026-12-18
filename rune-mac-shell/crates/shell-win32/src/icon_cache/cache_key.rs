use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use crate::dock_store::APPS_LAUNCHER_APP_ID;
use crate::icons::{looks_like_aumid, normalize_shell_parsing_path};
use crate::window_tracker::DockAppEntry;

// ---------------------------------------------------------------------------
// Fast 128-bit Dual-Lane FNV-1a + SplitMix64 Cache Key Hasher
// ---------------------------------------------------------------------------

struct DualLaneHasher {
    lo: u64,
    hi: u64,
}

impl DualLaneHasher {
    #[inline]
    const fn new() -> Self {
        Self {
            lo: 0xcbf2_9ce4_8422_2325,
            hi: 0x8422_2325_cbf2_9ce4,
        }
    }

    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.lo ^= u64::from(b);
            self.lo = self.lo.wrapping_mul(0x0100_0000_01b3);
            self.hi ^= u64::from(b).wrapping_add(0x9e);
            self.hi = self.hi.wrapping_mul(0x0000_0100_0000_01b3);
            self.hi = self.hi.rotate_left(7);
        }
        // Domain delimiter so concatenated slices cannot collide (`"ab"+"c"` != `"a"+"bc"`).
        self.lo ^= 0xff;
        self.lo = self.lo.wrapping_mul(0x0100_0000_01b3);
        self.hi ^= 0x5a;
        self.hi = self.hi.wrapping_mul(0x0000_0100_0000_01b3);
    }

    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    fn write_u128(&mut self, v: u128) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    fn write_bool(&mut self, v: bool) {
        self.write_bytes(&[u8::from(v)]);
    }

    #[inline]
    fn write_str_lower(&mut self, s: &str) {
        for b in s.as_bytes() {
            let lb = b.to_ascii_lowercase();
            self.lo ^= u64::from(lb);
            self.lo = self.lo.wrapping_mul(0x0100_0000_01b3);
            self.hi ^= u64::from(lb).wrapping_add(0x9e);
            self.hi = self.hi.wrapping_mul(0x0000_0100_0000_01b3);
            self.hi = self.hi.rotate_left(7);
        }
        self.lo ^= 0xfe;
        self.lo = self.lo.wrapping_mul(0x0100_0000_01b3);
        self.hi ^= 0xa5;
        self.hi = self.hi.wrapping_mul(0x0000_0100_0000_01b3);
    }

    #[inline]
    fn finish(self) -> u128 {
        #[inline]
        const fn mix64(mut x: u64) -> u64 {
            x ^= x >> 30;
            x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x ^= x >> 27;
            x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^ (x >> 31)
        }
        let a = mix64(self.lo ^ self.hi.rotate_left(29));
        let b = mix64(self.hi ^ self.lo.rotate_right(17));
        ((a as u128) << 64) | (b as u128)
    }
}

/// Reads `(mtime_nanos_since_epoch, file_size_bytes)` for `path`, returning `(0, 0)` cleanly
/// when `path` is missing, virtual (`shell:`), or unreadable.
pub(super) fn file_mtime_and_size(path: &Path) -> (u128, u64) {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("shell:") {
        return (0, 0);
    }
    let Ok(meta) = fs::metadata(path) else {
        return (0, 0);
    };
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    (mtime_ns, meta.len())
}

fn imageres_mtime_and_size() -> (u128, u64) {
    static STAMP: OnceLock<(u128, u64)> = OnceLock::new();
    *STAMP.get_or_init(|| file_mtime_and_size(Path::new(r"C:\Windows\System32\imageres.dll")))
}

/// 128-bit content-addressed binary disk cache key for a normalized Dock/Shell icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IconCacheKey(pub u128);

impl IconCacheKey {
    /// Formats this 128-bit key as 32 lowercase hexadecimal characters.
    pub fn to_hex_string(&self) -> String {
        format!("{:032x}", self.0)
    }

    /// Computes a deterministic key directly from a normalized source path, file modification time
    /// (nanoseconds since UNIX epoch), file size in bytes, target resolution, and squircle flag.
    pub fn from_file_parts(
        normalized_path: &str,
        mtime_ns: u128,
        file_size: u64,
        target_px: u32,
        icon_tiles: bool,
    ) -> Self {
        let mut h = DualLaneHasher::new();
        h.write_bytes(b"file-v1");
        h.write_str_lower(normalized_path.trim());
        h.write_u128(mtime_ns);
        h.write_u64(file_size);
        h.write_u32(target_px.max(16));
        h.write_bool(icon_tiles);
        Self(h.finish())
    }

    /// Computes a key for a single filesystem path (including its current `mtime` and `size`).
    pub fn for_path(path: &Path, target_px: u32, icon_tiles: bool) -> Self {
        let normalized = normalize_shell_parsing_path(path);
        let (mtime_ns, size) = file_mtime_and_size(Path::new(&normalized));
        Self::from_file_parts(&normalized, mtime_ns, size, target_px, icon_tiles)
    }

    /// Computes a deterministic disk-cache key for a [`DockAppEntry`] + `icon_tiles` + optional
    /// custom icon override path.
    ///
    /// Automatically invalidates whenever the custom icon file, `.lnk` shortcut, or target `.exe`
    /// changes its `mtime` or file size, while remaining stable across live `HWND` changes so
    /// Frame 0 (`PinStore`) and post-Frame-0 (`WindowTracker`) share 100% cache hits.
    pub fn for_dock_entry(
        entry: &DockAppEntry,
        target_px: u32,
        icon_tiles: bool,
        custom_override: Option<&Path>,
    ) -> Self {
        Self::for_dock_entry_with_stat(
            entry,
            target_px,
            icon_tiles,
            custom_override,
            file_mtime_and_size,
        )
    }

    pub(super) fn for_dock_entry_with_stat<F>(
        entry: &DockAppEntry,
        target_px: u32,
        icon_tiles: bool,
        custom_override: Option<&Path>,
        mut stat_fn: F,
    ) -> Self
    where
        F: FnMut(&Path) -> (u128, u64),
    {
        let px = target_px.max(16);
        if let Some(custom_path) = custom_override {
            let norm = normalize_shell_parsing_path(custom_path);
            let (mtime_ns, size) = stat_fn(Path::new(&norm));
            let mut h = DualLaneHasher::new();
            h.write_bytes(b"dock-custom-v1");
            h.write_str_lower(&norm);
            h.write_u128(mtime_ns);
            h.write_u64(size);
            h.write_u32(px);
            return Self(h.finish());
        }

        let trimmed_id = entry.app_id.trim();
        if trimmed_id.eq_ignore_ascii_case(APPS_LAUNCHER_APP_ID) {
            let mut h = DualLaneHasher::new();
            h.write_bytes(b"dock-virtual-apps-launcher-v2");
            h.write_u32(px);
            return Self(h.finish());
        }
        if trimmed_id.eq_ignore_ascii_case(crate::window_tracker::OWN_APP_ID_FILES) {
            let mut h = DualLaneHasher::new();
            h.write_bytes(b"dock-nanofiles-v1");
            h.write_u32(px);
            return Self(h.finish());
        }

        let mut h = DualLaneHasher::new();
        if crate::icons::dock_art::is_file_manager(entry) {
            h.write_bytes(b"dock-finder-v1");
        } else if icon_tiles {
            h.write_bytes(b"dock-app-v1");
        } else {
            h.write_bytes(b"dock-app-native-v2");
        }
        h.write_str_lower(trimmed_id);
        h.write_u32(px);
        h.write_bool(icon_tiles);

        let norm_launch = entry
            .launch_path
            .as_deref()
            .map(normalize_shell_parsing_path);
        let norm_exe = entry.exe_path.as_deref().map(normalize_shell_parsing_path);

        if let Some(ref lp) = norm_launch {
            let (mtime_ns, size) = stat_fn(Path::new(lp));
            h.write_bytes(b"launch");
            h.write_str_lower(lp);
            h.write_u128(mtime_ns);
            h.write_u64(size);
        }
        if let Some(ref ep) = norm_exe
            && norm_launch
                .as_deref()
                .is_none_or(|lp| !lp.eq_ignore_ascii_case(ep))
        {
            let (mtime_ns, size) = stat_fn(Path::new(ep));
            h.write_bytes(b"exe");
            h.write_str_lower(ep);
            h.write_u128(mtime_ns);
            h.write_u64(size);
        }

        Self(h.finish())
    }

    /// Computes a deterministic disk-cache key for the Windows Recycle Bin stock icon
    /// (`empty` vs `full`, invalidated automatically if `imageres.dll` is updated).
    pub fn for_recycle_bin(is_empty: bool, target_px: u32) -> Self {
        let (mtime_ns, size) = imageres_mtime_and_size();
        let mut h = DualLaneHasher::new();
        h.write_bytes(b"dock-recycle-bin-v2");
        h.write_bool(is_empty);
        h.write_u32(target_px.max(16));
        h.write_u128(mtime_ns);
        h.write_u64(size);
        Self(h.finish())
    }

    /// Computes a deterministic disk-cache key for a folder stack icon (e.g. `Downloads`).
    ///
    /// Tracks `desktop.ini` `mtime`/`size` (custom folder icon metadata) rather than the folder
    /// directory's own `mtime`, so saving new files into `Downloads` never invalidates the cached
    /// folder icon.
    pub fn for_folder(path: &Path, target_px: u32) -> Self {
        Self::for_folder_with_stat(path, target_px, file_mtime_and_size)
    }

    pub(super) fn for_folder_with_stat<F>(path: &Path, target_px: u32, mut stat_fn: F) -> Self
    where
        F: FnMut(&Path) -> (u128, u64),
    {
        let norm = normalize_shell_parsing_path(path);
        let (ini_mtime_ns, ini_size) = stat_fn(&Path::new(&norm).join("desktop.ini"));
        let mut h = DualLaneHasher::new();
        h.write_bytes(b"dock-folder-v1");
        h.write_str_lower(&norm);
        h.write_u32(target_px.max(16));
        h.write_u128(ini_mtime_ns);
        h.write_u64(ini_size);
        Self(h.finish())
    }

    /// Computes a deterministic disk-cache key for an Apps Launcher / Launchpad shortcut tile
    /// in native-icon mode (`icon_tiles = false, dark_tiles = false`).
    pub fn for_launcher_paths(
        app_id: &str,
        icon_path: Option<&Path>,
        launch_path: Option<&Path>,
        target_px: u32,
    ) -> Self {
        Self::for_launcher_paths_with_style(app_id, icon_path, launch_path, target_px, false, false)
    }

    /// Computes a deterministic disk-cache key for an Apps Launcher / Launchpad shortcut tile
    /// keyed by Dock's icon mask setting (`icon_tiles`, `dark_tiles`), automatically invalidating
    /// whenever either source file or the icon mask style changes.
    pub fn for_launcher_paths_with_style(
        app_id: &str,
        icon_path: Option<&Path>,
        launch_path: Option<&Path>,
        target_px: u32,
        icon_tiles: bool,
        dark_tiles: bool,
    ) -> Self {
        let mut h = DualLaneHasher::new();
        let tag: &[u8] = if !icon_tiles {
            b"launcher-shortcut-native-v2"
        } else if dark_tiles {
            b"launcher-shortcut-tile-dark-v2"
        } else {
            b"launcher-shortcut-tile-light-v2"
        };
        h.write_bytes(tag);
        h.write_str_lower(app_id.trim());
        h.write_u32(target_px.max(16));
        h.write_bool(icon_tiles);
        h.write_bool(icon_tiles && dark_tiles);
        let norm_icon = icon_path.map(normalize_shell_parsing_path);
        let norm_launch = launch_path.map(normalize_shell_parsing_path);
        if let Some(ref ip) = norm_icon {
            let (mtime_ns, size) = file_mtime_and_size(Path::new(ip));
            h.write_bytes(b"icon");
            h.write_str_lower(ip);
            h.write_u128(mtime_ns);
            h.write_u64(size);
        }
        if let Some(ref lp) = norm_launch
            && norm_icon
                .as_deref()
                .is_none_or(|ip| !ip.eq_ignore_ascii_case(lp))
        {
            let (mtime_ns, size) = file_mtime_and_size(Path::new(lp));
            h.write_bytes(b"launch");
            h.write_str_lower(lp);
            h.write_u128(mtime_ns);
            h.write_u64(size);
        }
        Self(h.finish())
    }

    /// Computes a deterministic disk-cache key for a packaged UWP/MSIX Apps Launcher logo
    /// in native-icon mode (`icon_tiles = false, dark_tiles = false`).
    pub fn for_launcher_uwp(app_id: &str, aumid: &str, target_px: u32) -> Self {
        Self::for_launcher_uwp_with_style(app_id, aumid, target_px, false, false)
    }

    /// Computes a deterministic disk-cache key for a packaged UWP/MSIX Apps Launcher logo
    /// keyed by Dock's icon mask setting (`icon_tiles`, `dark_tiles`).
    pub fn for_launcher_uwp_with_style(
        app_id: &str,
        aumid: &str,
        target_px: u32,
        icon_tiles: bool,
        dark_tiles: bool,
    ) -> Self {
        let mut h = DualLaneHasher::new();
        let tag: &[u8] = if !icon_tiles {
            b"launcher-uwp-native-v2"
        } else if dark_tiles {
            b"launcher-uwp-tile-dark-v2"
        } else {
            b"launcher-uwp-tile-light-v2"
        };
        h.write_bytes(tag);
        h.write_str_lower(app_id.trim());
        h.write_str_lower(aumid.trim());
        h.write_u32(target_px.max(16));
        h.write_bool(icon_tiles);
        h.write_bool(icon_tiles && dark_tiles);
        Self(h.finish())
    }

    /// Computes a deterministic cache key for a generic file-type icon keyed by normalized
    /// extension (e.g. `"pdf"`, `"rs"`, or `""` for extensionless files) and `target_px`.
    pub fn for_file_extension(ext: &str, target_px: u32) -> Self {
        let normalized = ext.trim().trim_start_matches('.');
        let mut h = DualLaneHasher::new();
        h.write_bytes(b"files-ext-v1");
        h.write_str_lower(normalized);
        h.write_u32(target_px.max(16));
        Self(h.finish())
    }

    /// Computes a deterministic cache key for the NanoFiles macOS blue folder icon at `target_px`.
    pub fn for_file_folder_icon(target_px: u32) -> Self {
        let mut h = DualLaneHasher::new();
        h.write_bytes(b"files-folder-v1");
        h.write_u32(target_px.max(16));
        Self(h.finish())
    }

    /// Computes a deterministic cache key for a NanoFiles image thumbnail keyed by
    /// `(normalized_path, mtime_ns, target_px)`.
    pub fn for_file_thumbnail(path: &Path, mtime_ns: u128, target_px: u32) -> Self {
        let normalized = normalize_shell_parsing_path(path);
        let mut h = DualLaneHasher::new();
        h.write_bytes(b"files-thumb-v1");
        h.write_str_lower(&normalized);
        h.write_u128(mtime_ns);
        h.write_u32(target_px.max(16));
        Self(h.finish())
    }

    /// Computes a NanoFiles image thumbnail key by reading `path`'s current modification time.
    pub fn for_file_thumbnail_path(path: &Path, target_px: u32) -> Self {
        let normalized = normalize_shell_parsing_path(path);
        let (mtime_ns, _size) = file_mtime_and_size(Path::new(&normalized));
        Self::for_file_thumbnail(Path::new(&normalized), mtime_ns, target_px)
    }
}

#[inline]
pub(super) fn dock_entry_is_disk_cacheable(
    entry: &DockAppEntry,
    custom_override: Option<&Path>,
) -> bool {
    custom_override.is_some()
        || entry
            .app_id
            .trim()
            .eq_ignore_ascii_case(APPS_LAUNCHER_APP_ID)
        || entry.launch_path.is_some()
        || entry.exe_path.is_some()
        || looks_like_aumid(&entry.app_id)
}
