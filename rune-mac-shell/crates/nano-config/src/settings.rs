//! Pure-data `ShellSettings` schema, enumerations, constants, JSON codec, and schema migrations.
//!
//! Zero Win32 calls and zero filesystem I/O; file persistence (`ShellSettingsStore`) lives in
//! `shell-win32`.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::preferences::Preferences;
use crate::shortcuts::DEFAULT_CHORD_OPEN_ARCHIVE;

pub const SHELL_SETTINGS_SCHEMA_VERSION: u32 = 9;

/// Default resting Dock icon size in DIP (`44 DIP`).
pub const DEFAULT_DOCK_ICON_SIZE_DIP: u32 = 44;
/// Minimum configurable resting Dock icon size in DIP (`32 DIP`).
pub const MIN_DOCK_ICON_SIZE_DIP: u32 = 32;
/// Maximum configurable resting Dock icon size in DIP (`72 DIP`).
pub const MAX_DOCK_ICON_SIZE_DIP: u32 = 72;

/// Default hover magnification percentage (`148` = `1.48x`).
pub const DEFAULT_DOCK_MAGNIFY_PERCENT: u32 = 148;
/// Minimum hover magnification percentage (`100` = `1.00x`, fisheye disabled).
pub const MIN_DOCK_MAGNIFY_PERCENT: u32 = 100;
/// Maximum hover magnification percentage (`200` = `2.00x`).
pub const MAX_DOCK_MAGNIFY_PERCENT: u32 = 200;

/// Physical screen edge where the global singleton Dock is anchored (pure L0 config representation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DockEdge {
    #[default]
    Bottom,
    Left,
    Right,
}

impl DockEdge {
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    /// Parses persisted edge names (`"bottom"`, `"left"`, `"right"`), defaulting to [`Self::Bottom`].
    #[inline]
    #[must_use]
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Bottom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutostartMode {
    Off,
    CurrentUserRun,
    ScheduledTaskElevated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackView {
    List,
    Grid,
    Fan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackSort {
    Modified,
    Name,
    Added,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotCornerAction {
    Off,
    Launcher,
    Desktop,
    TaskView,
    ControlCenter,
    Notifications,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LauncherMode {
    FloatingMacOS26,
    ClassicFullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MinimizeEffect {
    Genie,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlassStyle {
    Clear,
    Tinted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlTile {
    Connectivity,
    Toggles,
    NightLight,
    Display,
    Sound,
    Media,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderStackSettings {
    pub path: String,
    pub view: StackView,
    pub sort: StackSort,
}

const fn legacy_version() -> u32 {
    1
}

mod edge_serde {
    use super::DockEdge;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(edge: &DockEdge, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(edge.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DockEdge, D::Error> {
        String::deserialize(deserializer).map(|name| DockEdge::from_str_lossy(&name))
    }
}

/// Pure-data user preferences schema corresponding to `%APPDATA%\rune-mac-shell\settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellSettings {
    pub preferences: Preferences,
    #[serde(default = "legacy_version")]
    pub schema_version: u32,
    /// Active UI language BCP 47 tag (`"zh-CN"`, `"zh-TW"`, `"zh-HK"`, or `"en-US"`;
    /// backward-compatible with legacy `"zh"`, `"zh-tw"`, `"zh-hk"`, `"en"`).
    pub language: String,
    pub dock_auto_hide: bool,
    pub dock_allow_screenshots: bool,
    pub dodge_maximized: bool,
    pub tray_proxy_on_demand: bool,
    pub dock_badges_enabled: bool,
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
    pub downloads_stack: bool,
    pub downloads_folder: Option<String>,
    pub icon_tiles: bool,
    pub dock_icon_size_dip: u32,
    pub dock_magnify_percent: u32,
    pub secondary_docks: bool,
    #[serde(with = "edge_serde")]
    pub dock_position: DockEdge,
    pub separate_spaces: bool,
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

/// Default ordered Control Center tile list for new installations.
#[must_use]
pub fn default_control_tiles() -> Vec<ControlTile> {
    vec![
        ControlTile::Connectivity,
        ControlTile::Media,
        ControlTile::Toggles,
        ControlTile::NightLight,
        ControlTile::Display,
        ControlTile::Sound,
    ]
}

impl Default for ShellSettings {
    fn default() -> Self {
        Self::with_language("en-US")
    }
}

impl ShellSettings {
    /// Constructs default settings initialized with a specific BCP 47 `language` tag.
    #[must_use]
    pub fn with_language(language: impl Into<String>) -> Self {
        Self {
            preferences: Preferences::default(),
            schema_version: SHELL_SETTINGS_SCHEMA_VERSION,
            language: language.into(),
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
            folder_stacks: Vec::new(),
            hot_corners: [HotCornerAction::Off; 4],
            excluded_processes: Vec::new(),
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
            control_tiles: default_control_tiles(),
            launcher_mode: LauncherMode::ClassicFullscreen,
            launcher_columns: 7,
            launcher_rows: 5,
        }
    }

    /// Normalizes all bounds, trims strings, deduplicates lists, and runs pure schema v6/v7/v8/v9
    /// field migrations using `fallback_language` when `language` is empty.
    #[must_use]
    pub fn normalized_with_fallback_language(mut self, fallback_language: &str) -> Self {
        normalize_shell_settings_common(
            ShellSettingsNormalizeView {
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
            fallback_language,
        );
        self
    }

    /// Normalizes all bounds and runs schema migrations using `"en-US"` as fallback language.
    #[must_use]
    pub fn normalized(self) -> Self {
        self.normalized_with_fallback_language("en-US")
    }

    /// Returns the clamped resting Dock icon size in DIP as `f32` (`32.0..=72.0`).
    #[must_use]
    pub fn dock_icon_size_dip_f32(&self) -> f32 {
        self.dock_icon_size_dip
            .clamp(MIN_DOCK_ICON_SIZE_DIP, MAX_DOCK_ICON_SIZE_DIP) as f32
    }

    /// Returns the clamped Dock hover magnification factor (`1.0..=2.0`).
    #[must_use]
    pub fn dock_magnify_scale(&self) -> f32 {
        (self
            .dock_magnify_percent
            .clamp(MIN_DOCK_MAGNIFY_PERCENT, MAX_DOCK_MAGNIFY_PERCENT) as f32)
            / 100.0
    }
}

/// Borrowed mutable view over the OS-independent fields of a `ShellSettings` record, enabling
/// [`normalize_shell_settings_common`] to be shared as the single source of truth between
/// `nano-config` and `shell-win32`.
pub struct ShellSettingsNormalizeView<'a> {
    pub preferences: &'a mut Preferences,
    pub schema_version: u32,
    pub language: &'a mut String,
    pub dock_icon_size_dip: &'a mut u32,
    pub dock_magnify_percent: &'a mut u32,
    pub downloads_folder: &'a mut Option<String>,
    pub dock_preview_size: &'a mut u32,
    pub indicator_length: &'a mut u32,
    pub indicator_thickness: &'a mut u32,
    pub launcher_columns: &'a mut u32,
    pub launcher_rows: &'a mut u32,
    pub minimize_speed_percent: &'a mut u32,
    pub control_tiles: &'a mut Vec<ControlTile>,
    pub excluded_processes: &'a mut Vec<String>,
    pub folder_stacks: &'a mut Vec<FolderStackSettings>,
}

/// Shared pure normalization and schema v6/v7/v8/v9 migration logic for `ShellSettings`.
pub fn normalize_shell_settings_common(
    v: ShellSettingsNormalizeView<'_>,
    fallback_language: &str,
) {
    v.preferences.normalize();
    *v.dock_icon_size_dip = (*v.dock_icon_size_dip)
        .clamp(MIN_DOCK_ICON_SIZE_DIP, MAX_DOCK_ICON_SIZE_DIP);
    *v.dock_magnify_percent = (*v.dock_magnify_percent)
        .clamp(MIN_DOCK_MAGNIFY_PERCENT, MAX_DOCK_MAGNIFY_PERCENT);
    *v.downloads_folder = v
        .downloads_folder
        .take()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    *v.language = v.language.trim().to_owned();
    if v.language.is_empty() {
        *v.language = fallback_language.to_owned();
    }
    *v.dock_preview_size = (*v.dock_preview_size).min(2);
    *v.indicator_length = (*v.indicator_length).clamp(48, 168);
    *v.indicator_thickness = (*v.indicator_thickness).clamp(2, 10);
    *v.launcher_columns = (*v.launcher_columns).clamp(4, 10);
    *v.launcher_rows = (*v.launcher_rows).clamp(3, 8);
    *v.minimize_speed_percent = (*v.minimize_speed_percent).clamp(25, 400);

    let mut seen_tiles = HashSet::new();
    v.control_tiles.retain(|tile| seen_tiles.insert(*tile));
    // Only migrate the original default order. A later edit can still put Media last.
    if v.schema_version < 6
        && *v.control_tiles
            == [
                ControlTile::Connectivity,
                ControlTile::Toggles,
                ControlTile::NightLight,
                ControlTile::Display,
                ControlTile::Sound,
                ControlTile::Media,
            ]
    {
        v.control_tiles[1..].rotate_right(1);
    }
    // Schema v7 migration:
    // - Preserve legacy `source == 2` ("All executables") as `1` ("All apps").
    // - Preserve legacy `sync_desktop == true` as `dock_source = 1` ("Desktop apps").
    if v.schema_version < 7 {
        if v.preferences.source == 2 {
            v.preferences.source = 1;
        }
        if v.preferences.sync_desktop && v.preferences.dock_source == 0 {
            v.preferences.dock_source = 1;
        }
    }
    // Schema v8 migration: enable Win+E takeover automatically when NanoFiles is enabled.
    if v.schema_version < 8 && v.preferences.files.enabled {
        v.preferences.files.intercept_win_e = true;
    }
    // Schema v9 migration: move legacy NanoArchive shortcut `Alt+A` (which collides with WeChat's
    // global screenshot hotkey) to `Alt+Shift+A` while respecting explicit v9+ user overrides.
    if v.schema_version < 9
        && v.preferences
            .shortcuts
            .open_archive
            .chord
            .trim()
            .eq_ignore_ascii_case("Alt+A")
    {
        v.preferences.shortcuts.open_archive.chord = DEFAULT_CHORD_OPEN_ARCHIVE.to_owned();
    }

    let mut names = HashSet::new();
    v.excluded_processes.retain_mut(|name| {
        *name = name.trim().to_owned();
        !name.is_empty() && names.insert(name.to_lowercase())
    });
    names.clear();
    v.folder_stacks.retain_mut(|item| {
        item.path = item.path.trim().to_owned();
        !item.path.is_empty() && names.insert(item.path.to_lowercase())
    });
}

/// Serializes [`ShellSettings`] into formatted UTF-8 JSON.
#[must_use]
pub fn encode_settings_json(settings: &ShellSettings) -> String {
    let mut norm = settings.clone().normalized();
    norm.schema_version = norm.schema_version.max(SHELL_SETTINGS_SCHEMA_VERSION);
    let mut json = serde_json::to_string_pretty(&norm).expect("settings contain only JSON values");
    json.push('\n');
    json
}

/// Deserializes and normalizes [`ShellSettings`] from JSON.
pub fn decode_settings_json(input: &str) -> Result<ShellSettings, serde_json::Error> {
    serde_json::from_str::<ShellSettings>(input).map(ShellSettings::normalized)
}
