use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::monitor_topology::DockEdge;
use crate::window_tracker::{SystemLocale, detect_system_locale};
use crate::{Result, ShellWin32Error};

use super::json::DebouncedJsonWriter;
use serde::{Deserialize, Serialize};

pub use nano_config::settings::{
    AutostartMode, ControlTile, DEFAULT_DOCK_ICON_SIZE_DIP, DEFAULT_DOCK_MAGNIFY_PERCENT,
    FolderStackSettings, GlassStyle, HotCornerAction, LauncherMode, MAX_DOCK_ICON_SIZE_DIP,
    MAX_DOCK_MAGNIFY_PERCENT, MIN_DOCK_ICON_SIZE_DIP, MIN_DOCK_MAGNIFY_PERCENT, MinimizeEffect,
    SHELL_SETTINGS_SCHEMA_VERSION, StackSort, StackView,
};

fn legacy_version() -> u32 {
    1
}

mod edge {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        edge: &DockEdge,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(edge.as_str())
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<DockEdge, D::Error> {
        String::deserialize(deserializer).map(|name| DockEdge::from_str_lossy(&name))
    }
}

/// Persistent user preferences backed by `%APPDATA%\rune-mac-shell\settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellSettings {
    pub preferences: super::Preferences,
    #[serde(default = "legacy_version")]
    pub schema_version: u32,
    /// Active UI language BCP 47 tag (`"zh-CN"`, `"zh-TW"`, `"zh-HK"`, or `"en-US"`;
    /// backward-compatible with legacy `"zh"`, `"zh-tw"`, `"zh-hk"`, `"en"`).
    pub language: String,
    /// Whether Always Auto-Hide is enabled for the bottom Dock (`false` by default: Dock remains
    /// visible on an unobstructed desktop and automatically dodges maximized/overlapping windows).
    pub dock_auto_hide: bool,
    /// Include the Dock in screenshots and recordings made by Windows capture tools.
    pub dock_allow_screenshots: bool,
    /// Whether Smart Dodge automatically hides the Dock when windows are maximized, fullscreen,
    /// or overlap the bottom Dock zone (`true` by default).
    pub dodge_maximized: bool,
    /// Whether `TrayTracker` defers `Shell_TrayWnd` proxy creation until on-demand activation so
    /// Win11 native WinUI 3 flyouts (`Quick Settings` / Calendar) remain conflict-free (`false` default).
    pub tray_proxy_on_demand: bool,
    /// Whether unread red notification badges are rendered on Dock icons (`true` default).
    pub dock_badges_enabled: bool,
    /// Whether GPU VSync Genie minimize/restore funnel animations are enabled (`true` default).
    pub genie_enabled: bool,
    pub dock_separate_minimized: bool,
    pub dock_preview_size: u32,
    pub dock_preview_fullscreen: bool,
    pub indicator_length: u32,
    pub indicator_thickness: u32,
    pub indicator_white: bool,
    /// Legacy preference. Old installations enabled this implicitly.
    #[serde(skip_deserializing)]
    pub show_recents: bool,
    /// Whether the Downloads Stack item is shown left of the Recycle Bin (`true` default).
    pub downloads_stack: bool,
    /// Optional custom folder path for the Downloads Stack (`None` defaults to `FOLDERID_Downloads`).
    pub downloads_folder: Option<String>,
    /// Whether extracted Dock app icons are normalized onto `n = 4.0` squircle tiles (`false` default: native icons).
    pub icon_tiles: bool,
    /// Configured resting Dock icon size in DIP (clamped `32..=72`, default `44`).
    pub dock_icon_size_dip: u32,
    /// Configured maximum Dock hover magnification in percent (clamped `100..=200`, default `148` = `1.48x`).
    pub dock_magnify_percent: u32,
    /// Legacy setting retained for schema compatibility (singleton Dock now migrates across displays).
    pub secondary_docks: bool,
    /// Preferred screen edge where the global singleton Dock is anchored (`Bottom` / `Left` / `Right`).
    #[serde(with = "edge")]
    pub dock_position: DockEdge,
    /// When `true` (default), allows bottom-edge cross-monitor Dock migration across separate spaces.
    /// When `false`, permanently pins the Dock to the primary display.
    pub separate_spaces: bool,
    /// Whether the virtual `rune:apps` Apps Launcher icon is shown in the Dock (`true` default).
    pub show_apps_launcher: bool,
    pub autostart: AutostartMode,
    pub folder_stacks: Vec<FolderStackSettings>,
    pub hot_corners: [HotCornerAction; 4],
    pub excluded_processes: Vec<String>,
    pub dock_progress: bool,
    pub minimize_effect: MinimizeEffect,
    pub minimize_speed_percent: u32,
    pub global_menu: bool,
    pub show_network_speed: bool,
    pub show_cpu: bool,
    pub show_memory: bool,
    pub show_temperature: bool,
    pub show_ime: bool,
    pub show_lyrics: bool,
    pub glass_style: GlassStyle,
    pub notification_frosted_cards: bool,
    pub hidden_notification_widgets: Vec<String>,
    pub control_tiles: Vec<ControlTile>,
    pub launcher_mode: LauncherMode,
    pub launcher_columns: u32,
    pub launcher_rows: u32,
}

impl Default for ShellSettings {
    fn default() -> Self {
        Self {
            preferences: super::Preferences::default(),
            schema_version: SHELL_SETTINGS_SCHEMA_VERSION,
            language: detect_system_locale().code().to_string(),
            dock_auto_hide: false,
            dock_allow_screenshots: true,
            dodge_maximized: true,
            tray_proxy_on_demand: false,
            dock_badges_enabled: true,
            genie_enabled: true,
            dock_separate_minimized: false,
            dock_preview_size: 1,
            dock_preview_fullscreen: false,
            indicator_length: 134,
            indicator_thickness: 5,
            indicator_white: false,
            show_recents: false,
            downloads_stack: true,
            downloads_folder: None,
            icon_tiles: false,
            dock_icon_size_dip: DEFAULT_DOCK_ICON_SIZE_DIP,
            dock_magnify_percent: DEFAULT_DOCK_MAGNIFY_PERCENT,
            secondary_docks: true,
            dock_position: DockEdge::Bottom,
            separate_spaces: true,
            show_apps_launcher: true,
            autostart: AutostartMode::Off,
            folder_stacks: vec![],
            hot_corners: [HotCornerAction::Off; 4],
            excluded_processes: vec![],
            dock_progress: true,
            minimize_effect: MinimizeEffect::Genie,
            minimize_speed_percent: 100,
            global_menu: false,
            show_network_speed: false,
            show_cpu: false,
            show_memory: false,
            show_temperature: false,
            show_ime: false,
            show_lyrics: false,
            glass_style: GlassStyle::Tinted,
            notification_frosted_cards: false,
            hidden_notification_widgets: Vec::new(),
            control_tiles: nano_config::default_control_tiles(),
            launcher_mode: LauncherMode::ClassicFullscreen,
            launcher_columns: 7,
            launcher_rows: 5,
        }
    }
}

impl ShellSettings {
    /// Resolves `language` (canonical BCP 47 or legacy short codes) into [`SystemLocale`], falling
    /// back to the active Windows user UI language when empty or unrecognized.
    pub fn locale(&self) -> SystemLocale {
        SystemLocale::from_code(&self.language).unwrap_or_else(detect_system_locale)
    }

    /// Returns `true` if `language` selects Simplified/Traditional Chinese (`"zh*"`).
    pub fn is_zh(&self) -> bool {
        self.locale().is_chinese()
    }

    /// Returns a copy with `dock_icon_size_dip` (`32..=72`), `dock_magnify_percent` (`100..=200`),
    /// and optional `downloads_folder` normalized cleanly via [`nano_config`].
    pub fn normalized(mut self) -> Self {
        let fallback_lang = detect_system_locale().code();
        nano_config::normalize_shell_settings_common(
            nano_config::ShellSettingsNormalizeView {
                preferences: &mut self.preferences,
                schema_version: self.schema_version,
                language: &mut self.language,
                dock_icon_size_dip: &mut self.dock_icon_size_dip,
                dock_magnify_percent: &mut self.dock_magnify_percent,
                downloads_folder: &mut self.downloads_folder,
                dock_preview_size: &mut self.dock_preview_size,
                indicator_length: &mut self.indicator_length,
                indicator_thickness: &mut self.indicator_thickness,
                launcher_columns: &mut self.launcher_columns,
                launcher_rows: &mut self.launcher_rows,
                minimize_speed_percent: &mut self.minimize_speed_percent,
                control_tiles: &mut self.control_tiles,
                excluded_processes: &mut self.excluded_processes,
                folder_stacks: &mut self.folder_stacks,
            },
            fallback_lang,
        );
        self
    }

    /// Converts into the pure L0 [`nano_config::ShellSettings`] schema snapshot.
    pub fn to_pure_config(&self) -> nano_config::ShellSettings {
        let dock_position = match self.dock_position {
            DockEdge::Bottom => nano_config::DockEdge::Bottom,
            DockEdge::Left => nano_config::DockEdge::Left,
            DockEdge::Right => nano_config::DockEdge::Right,
        };
        nano_config::ShellSettings {
            preferences: self.preferences.clone(),
            schema_version: self.schema_version,
            language: self.language.clone(),
            dock_auto_hide: self.dock_auto_hide,
            dock_allow_screenshots: self.dock_allow_screenshots,
            dodge_maximized: self.dodge_maximized,
            tray_proxy_on_demand: self.tray_proxy_on_demand,
            dock_badges_enabled: self.dock_badges_enabled,
            genie_enabled: self.genie_enabled,
            dock_separate_minimized: self.dock_separate_minimized,
            dock_preview_size: self.dock_preview_size,
            dock_preview_fullscreen: self.dock_preview_fullscreen,
            indicator_length: self.indicator_length,
            indicator_thickness: self.indicator_thickness,
            indicator_white: self.indicator_white,
            show_recents: self.show_recents,
            downloads_stack: self.downloads_stack,
            downloads_folder: self.downloads_folder.clone(),
            icon_tiles: self.icon_tiles,
            dock_icon_size_dip: self.dock_icon_size_dip,
            dock_magnify_percent: self.dock_magnify_percent,
            secondary_docks: self.secondary_docks,
            dock_position,
            separate_spaces: self.separate_spaces,
            show_apps_launcher: self.show_apps_launcher,
            autostart: self.autostart,
            folder_stacks: self.folder_stacks.clone(),
            hot_corners: self.hot_corners,
            excluded_processes: self.excluded_processes.clone(),
            dock_progress: self.dock_progress,
            minimize_effect: self.minimize_effect,
            minimize_speed_percent: self.minimize_speed_percent,
            global_menu: self.global_menu,
            show_network_speed: self.show_network_speed,
            show_cpu: self.show_cpu,
            show_memory: self.show_memory,
            show_temperature: self.show_temperature,
            show_ime: self.show_ime,
            show_lyrics: self.show_lyrics,
            glass_style: self.glass_style,
            notification_frosted_cards: self.notification_frosted_cards,
            hidden_notification_widgets: self.hidden_notification_widgets.clone(),
            control_tiles: self.control_tiles.clone(),
            launcher_mode: self.launcher_mode,
            launcher_columns: self.launcher_columns,
            launcher_rows: self.launcher_rows,
        }
    }

    /// Returns the clamped resting Dock icon size in DIP as `f32` (`32.0..=72.0`).
    pub fn dock_icon_size_dip_f32(&self) -> f32 {
        self.dock_icon_size_dip
            .clamp(MIN_DOCK_ICON_SIZE_DIP, MAX_DOCK_ICON_SIZE_DIP) as f32
    }

    /// Returns the clamped Dock hover magnification factor (`1.0..=2.0`).
    pub fn dock_magnify_scale(&self) -> f32 {
        (self
            .dock_magnify_percent
            .clamp(MIN_DOCK_MAGNIFY_PERCENT, MAX_DOCK_MAGNIFY_PERCENT) as f32)
            / 100.0
    }
}

/// Serializes [`ShellSettings`] into formatted UTF-8 JSON.
pub fn encode_settings_json(settings: &ShellSettings) -> String {
    let mut norm = settings.clone().normalized();
    norm.schema_version = norm.schema_version.max(SHELL_SETTINGS_SCHEMA_VERSION);
    let mut json = serde_json::to_string_pretty(&norm).expect("settings contain only JSON values");
    json.push('\n');
    json
}

pub fn decode_settings_json(input: &str) -> Result<ShellSettings> {
    serde_json::from_str::<ShellSettings>(input)
        .map(ShellSettings::normalized)
        .map_err(|err| ShellWin32Error::InvalidState(format!("invalid settings: {err}")))
}

/// Persistent settings store reading/writing `%APPDATA%\rune-mac-shell\settings.json` atomically.
///
/// Supports both immediate synchronous writes ([`Self::save`], [`Self::update`], single-field
/// setters) and coalesced background writes ([`Self::save_debounced`], [`Self::update_debounced`])
/// backed by [`DebouncedJsonWriter`]. Dropping the final store handle automatically flushes any
/// pending debounced write to disk so configuration changes are never lost on process exit.
#[derive(Debug, Clone)]
pub struct ShellSettingsStore {
    path: PathBuf,
    settings: ShellSettings,
    writer: Arc<DebouncedJsonWriter>,
    unwritable_target: bool,
}

impl ShellSettingsStore {
    /// Default background write-coalescing debounce window (`200 ms`) for interactive UI mutations
    /// such as sliders, opacity tweaks, and layout drag updates.
    pub const DEFAULT_SAVE_DEBOUNCE_MS: u64 = 200;

    /// Returns the default `%APPDATA%\rune-mac-shell\settings.json` storage path.
    pub fn default_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("rune-mac-shell")
                .join("settings.json"),
        )
    }

    /// Loads settings from `%APPDATA%\rune-mac-shell\settings.json`, or creates and saves defaults.
    pub fn load_or_default() -> Self {
        let path =
            Self::default_path().unwrap_or_else(|| PathBuf::from("rune-mac-shell-settings.json"));
        Self::load_or_default_at(path)
    }

    /// Loads settings from a specific `path`, or initializes [`ShellSettings::default()`] and saves.
    pub fn load_or_default_at(path: PathBuf) -> Self {
        Self::load_or_seed_at(path, ShellSettings::default)
    }

    /// Loads settings from `path` using a custom debounce window for asynchronous writes.
    pub fn load_or_default_with_debounce(path: PathBuf, debounce: Duration) -> Self {
        Self::load_or_seed_with_debounce(path, ShellSettings::default, debounce)
    }

    /// Loads settings from `path`, or runs `seed_fn` to initialize in memory.
    ///
    /// Only persists defaults on first-time initialization (`ErrorKind::NotFound`).
    /// On JSON corruption or transient I/O read failures, the existing on-disk file is
    /// preserved untouched (and a one-time `.corrupt` backup is written for corrupt JSON)
    /// so user configuration is never silently overwritten.
    pub fn load_or_seed_at<F>(path: PathBuf, seed_fn: F) -> Self
    where
        F: FnOnce() -> ShellSettings,
    {
        Self::load_or_seed_with_debounce(
            path,
            seed_fn,
            Duration::from_millis(Self::DEFAULT_SAVE_DEBOUNCE_MS),
        )
    }

    /// Loads settings from `path` with an explicit background debounce duration.
    pub fn load_or_seed_with_debounce<F>(path: PathBuf, seed_fn: F, debounce: Duration) -> Self
    where
        F: FnOnce() -> ShellSettings,
    {
        let writer = Arc::new(DebouncedJsonWriter::new(
            path.clone(),
            "settings.json",
            debounce,
        ));
        match std::fs::read_to_string(&path) {
            Ok(text) => match decode_settings_json(&text) {
                Ok(mut settings) => {
                    if settings.schema_version < SHELL_SETTINGS_SCHEMA_VERSION {
                        // Migrate legacy configs:
                        // - v1 -> v5: reset legacy always-hide to false and enable Smart Dodge (`true`).
                        // - v2 -> v5: preserve user's `dock_auto_hide` choice while enabling Smart Dodge (`true`).
                        // - v3 -> v5: preserve all v3 preferences and populate clamped Batch 2 defaults.
                        if settings.schema_version < 2 {
                            settings.dock_auto_hide = false;
                        }
                        if settings.schema_version < 3 {
                            settings.dodge_maximized = true;
                        }
                        settings.schema_version = SHELL_SETTINGS_SCHEMA_VERSION;
                        settings = settings.normalized();
                        let mut store = Self {
                            path,
                            settings,
                            writer,
                            unwritable_target: false,
                        };
                        if store.save().is_err() {
                            store.unwritable_target = true;
                        }
                        return store;
                    }
                    Self {
                        path,
                        settings: settings.normalized(),
                        writer,
                        unwritable_target: false,
                    }
                }
                Err(err) => {
                    backup_corrupt_settings_file(&path, &text);
                    crate::log_warn(format!(
                        "ShellSettingsStore: failed to decode '{}': {err}; keeping existing file untouched and falling back to defaults in memory",
                        path.display()
                    ));
                    Self {
                        path,
                        settings: seed_fn().normalized(),
                        writer,
                        unwritable_target: false,
                    }
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let settings = seed_fn().normalized();
                let mut store = Self {
                    path,
                    settings,
                    writer,
                    unwritable_target: false,
                };
                if store.save().is_err() {
                    store.unwritable_target = true;
                }
                store
            }
            Err(err) => {
                crate::log_warn(format!(
                    "ShellSettingsStore: failed to read '{}': {err}; keeping existing file untouched and falling back to defaults in memory",
                    path.display()
                ));
                Self {
                    path,
                    settings: seed_fn().normalized(),
                    writer,
                    unwritable_target: true,
                }
            }
        }
    }

    /// Returns a reference to the current [`ShellSettings`].
    pub fn settings(&self) -> &ShellSettings {
        &self.settings
    }

    /// Returns a mutable reference to [`ShellSettings`] (call [`Self::save`] after mutating).
    pub fn settings_mut(&mut self) -> &mut ShellSettings {
        &mut self.settings
    }

    /// Updates `language` (`"zh-CN"`, `"zh-TW"`, `"zh-HK"`, or `"en-US"`) and atomically saves to disk.
    ///
    /// Persists before updating in-memory state so failed writes never diverge memory from disk.
    pub fn set_language(&mut self, language: impl Into<String>) -> Result<()> {
        let mut next = self.settings.clone();
        next.language = language.into();
        self.update(next)
    }

    /// Updates `dock_auto_hide` and atomically saves to disk.
    pub fn set_dock_auto_hide(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.dock_auto_hide = enabled;
        self.update(next)
    }

    /// Updates `tray_proxy_on_demand` and atomically saves to disk.
    pub fn set_tray_proxy_on_demand(&mut self, on_demand: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.tray_proxy_on_demand = on_demand;
        self.update(next)
    }

    /// Updates `dock_badges_enabled` and atomically saves to disk.
    pub fn set_dock_badges_enabled(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.dock_badges_enabled = enabled;
        self.update(next)
    }

    /// Updates `genie_enabled` and atomically saves to disk.
    pub fn set_genie_enabled(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.genie_enabled = enabled;
        self.update(next)
    }

    /// Updates `show_recents` and atomically saves to disk.
    pub fn set_show_recents(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.show_recents = enabled;
        self.update(next)
    }

    /// Updates `downloads_stack` and atomically saves to disk.
    pub fn set_downloads_stack(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.downloads_stack = enabled;
        self.update(next)
    }

    /// Updates `downloads_folder` (`None` or empty string restores `FOLDERID_Downloads`) and saves atomically.
    pub fn set_downloads_folder(&mut self, folder: Option<String>) -> Result<()> {
        let mut next = self.settings.clone();
        next.downloads_folder = folder
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.update(next)
    }

    /// Updates `icon_tiles` and atomically saves to disk.
    pub fn set_icon_tiles(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.icon_tiles = enabled;
        self.update(next)
    }

    /// Updates `dock_icon_size_dip` (clamped `32..=72`) and atomically saves to disk.
    pub fn set_dock_icon_size_dip(&mut self, size_dip: u32) -> Result<()> {
        let mut next = self.settings.clone();
        next.dock_icon_size_dip = size_dip.clamp(MIN_DOCK_ICON_SIZE_DIP, MAX_DOCK_ICON_SIZE_DIP);
        self.update(next)
    }

    /// Updates `dock_magnify_percent` (clamped `100..=200`) and atomically saves to disk.
    pub fn set_dock_magnify_percent(&mut self, percent: u32) -> Result<()> {
        let mut next = self.settings.clone();
        next.dock_magnify_percent =
            percent.clamp(MIN_DOCK_MAGNIFY_PERCENT, MAX_DOCK_MAGNIFY_PERCENT);
        self.update(next)
    }

    /// Updates `secondary_docks` (legacy schema field) and atomically saves to disk.
    pub fn set_secondary_docks(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.secondary_docks = enabled;
        self.update(next)
    }

    /// Updates `dock_position` (`Bottom` / `Left` / `Right`) and atomically saves to disk.
    pub fn set_dock_position(&mut self, edge: DockEdge) -> Result<()> {
        let mut next = self.settings.clone();
        next.dock_position = edge;
        self.update(next)
    }

    /// Updates `separate_spaces` (cross-monitor singleton Dock follow) and atomically saves to disk.
    pub fn set_separate_spaces(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.separate_spaces = enabled;
        self.update(next)
    }

    /// Updates `show_apps_launcher` (`rune:apps` Dock slot visibility) and atomically saves to disk.
    pub fn set_show_apps_launcher(&mut self, enabled: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next.show_apps_launcher = enabled;
        self.update(next)
    }

    /// Replaces the entire [`ShellSettings`] struct (normalizing bounds) and atomically saves to disk
    /// synchronously, serialized through the store's [`DebouncedJsonWriter`] so queued background
    /// writes can never overwrite a newer synchronous save.
    pub fn update(&mut self, settings: ShellSettings) -> Result<()> {
        let next = settings.normalized();
        self.writer.save_now(encode_settings_json(&next))?;
        self.settings = next;
        self.unwritable_target = false;
        Ok(())
    }

    /// Replaces the entire [`ShellSettings`] struct (normalizing bounds) and schedules a debounced
    /// background write (`200 ms` default), avoiding synchronous disk I/O on the calling thread.
    ///
    /// If the target path was previously observed to be unwritable (e.g., blocked by a directory
    /// or prior I/O failure), falls back to [`Self::update`] so callers observe persistence errors
    /// immediately without diverging memory from disk.
    pub fn update_debounced(&mut self, settings: ShellSettings) -> Result<()> {
        if self.unwritable_target || self.writer.last_error().is_some() {
            return self.update(settings);
        }
        let next = settings.normalized();
        let json = encode_settings_json(&next);
        self.settings = next;
        self.writer.schedule_write(json);
        Ok(())
    }

    /// Schedules a debounced asynchronous atomic write of the current in-memory settings.
    pub fn save_debounced(&self) {
        self.writer.schedule_write(encode_settings_json(&self.settings));
    }

    /// Atomically persists settings to disk synchronously via sibling temp write + `MoveFileExW`.
    pub fn save(&self) -> Result<()> {
        self.writer.save_now(encode_settings_json(&self.settings))
    }

    /// Alias for [`Self::save`] matching [`super::RecentAppStore::save_now`].
    pub fn save_now(&self) -> Result<()> {
        self.save()
    }

    /// Immediately flushes any pending debounced asynchronous write and waits for completion.
    pub fn flush(&self) -> Result<()> {
        self.writer.flush()
    }

    /// Returns `true` when an asynchronous write is still queued or in flight.
    pub fn has_pending_write(&self) -> bool {
        self.writer.has_pending_write()
    }

    /// Returns the backing JSON file path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn backup_corrupt_settings_file(path: &Path, raw: &str) {
    let mut backup_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("settings.json"));
    backup_name.push(".corrupt");
    let backup_path = path.with_file_name(backup_name);
    if !backup_path.exists() {
        nano_core::log_if_err!(
            std::fs::write(&backup_path, raw),
            "shell-win32::dock_store::settings",
            "write corrupt settings backup {}",
            backup_path.display()
        );
    }
}
