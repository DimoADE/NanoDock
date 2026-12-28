#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 0 pure-data configuration schema single source of truth (SSOT) for NanoDock.
//!
//! Zero Win32 dependencies and zero filesystem I/O: contains all persisted preferences structs,
//! enums, defaults, normalization rules, and JSON schema codecs shared across NanoDock crates.

pub mod appmgr;
pub mod archive;
pub mod files;
pub mod island;
pub mod island_policy;
pub mod monitor;
pub mod preferences;
pub mod search;
pub mod settings;
pub mod shortcuts;
pub mod shot;
pub mod stage_manager;

#[cfg(test)]
mod island_tests;
#[cfg(test)]
mod shortcuts_tests;
#[cfg(test)]
mod tests;

pub use appmgr::{
    DEFAULT_APPMGR_MIGRATION_ROOT, MAX_APPMGR_QUARANTINE_DAYS, MIN_APPMGR_QUARANTINE_DAYS,
    NanoAppManagerPreferences, NanoAppMgrPreferences,
};
pub use archive::{
    DEFAULT_ARCHIVE_COMPRESS_LEVEL, DEFAULT_ARCHIVE_CONFLICT_POLICY, DEFAULT_ARCHIVE_EXTENSIONS,
    NanoArchivePreferences,
};
pub use files::{
    MAX_CUSTOM_SIDEBAR_GROUPS, MAX_NEW_FILE_TEMPLATES, NanoFilesNewItemTemplate,
    NanoFilesPreferences, NanoFilesSidebarGroup, default_new_file_templates,
};
pub use island::{
    DEFAULT_DAILY_REMIND_BEFORE_MINS, DEFAULT_ISLAND_MOUNTED_PLUGINS, DEFAULT_ISLAND_PAGE_ORDER,
    DEFAULT_ISLAND_RESIDENT_ORDER, DEFAULT_MAIL_OTP_AUTO_HIDE_SECS,
    DEFAULT_MEDIA_LYRIC_FONT_SIZE, DEFAULT_WIRELESS_LOW_BATTERY_THRESHOLD,
    DETACHED_SLOT_EDGE_MARGIN_DIP, DetachedIslandSlot, IslandStyleMode,
    MAX_ISLAND_AUTO_HIDE_DELAY_SECS,
    MAX_ISLAND_DETACHED_PLUGINS, MAX_ISLAND_HOVER_EXPAND_DELAY_MS, MAX_ISLAND_MOUNTED_PLUGINS,
    MAX_ISLAND_PAGE_ORDER, MAX_ISLAND_RESIDENT_ORDER, MAX_ISLAND_SCALE_PERCENT,
    MAX_ISLAND_STYLE_MODE, MAX_MEDIA_LYRIC_FONT_SIZE, MAX_MEDIA_LYRIC_OFFSET_MS,
    MAX_MEDIA_SOURCE_MODE, MAX_WIRELESS_LOW_BATTERY_THRESHOLD, MIN_ISLAND_AUTO_HIDE_DELAY_SECS,
    MIN_ISLAND_HOVER_EXPAND_DELAY_MS, MIN_ISLAND_SCALE_PERCENT, MIN_MEDIA_LYRIC_FONT_SIZE,
    MIN_MEDIA_LYRIC_OFFSET_MS, MIN_WIRELESS_LOW_BATTERY_THRESHOLD, NanoIslandPreferences,
    is_builtin_island_page_id,
};
pub use island_policy::{
    IslandDisplayMode, MAX_ISLAND_SHIELD_APPS, MAX_ISLAND_SHIELD_IGNORED_GAMES,
    normalize_shield_exe_name,
};
pub use monitor::{NanoMonitorPreferences, ProcessRuleAction, ProcessRuleEntry};
pub use preferences::{
    NanoWindowOpenBehavior, Preferences, ShellPreferences, TrayIslandAvoidanceMode,
};
pub use search::{NanoSearchPreferences, default_nanosearch_excluded_patterns};
pub use settings::{
    AutostartMode, ControlTile, DEFAULT_DOCK_ICON_SIZE_DIP, DEFAULT_DOCK_MAGNIFY_PERCENT, DockEdge,
    FolderStackSettings, GlassStyle, HotCornerAction, LauncherMode, MAX_DOCK_ICON_SIZE_DIP,
    MAX_DOCK_MAGNIFY_PERCENT, MIN_DOCK_ICON_SIZE_DIP, MIN_DOCK_MAGNIFY_PERCENT, MinimizeEffect,
    SHELL_SETTINGS_SCHEMA_VERSION, ShellSettings, ShellSettingsNormalizeView, StackSort, StackView,
    decode_settings_json, default_control_tiles, encode_settings_json,
    normalize_shell_settings_common,
};
pub use shortcuts::{
    DEFAULT_CHORD_CAPTURE_SCREENSHOT, DEFAULT_CHORD_OPEN_APPMGR, DEFAULT_CHORD_OPEN_ARCHIVE,
    DEFAULT_CHORD_OPEN_DOCK, DEFAULT_CHORD_OPEN_FILES, DEFAULT_CHORD_OPEN_LAUNCHER,
    DEFAULT_CHORD_OPEN_MONITOR, DEFAULT_CHORD_OPEN_NOTIFICATIONS, DEFAULT_CHORD_OPEN_SEARCH,
    DEFAULT_CHORD_OPEN_SHOT_HISTORY, DEFAULT_CHORD_OPEN_SPOTLIGHT, DEFAULT_CHORD_OPEN_TRAY,
    DEFAULT_CHORD_RADIAL_MENU, DEFAULT_CHORD_TOGGLE_ISLAND, ParsedShortcut, RADIAL_BUILTIN_APPMGR,
    RADIAL_BUILTIN_ARCHIVE, RADIAL_BUILTIN_CONTROL, RADIAL_BUILTIN_EXPLORER, RADIAL_BUILTIN_IDS,
    RADIAL_BUILTIN_SEARCH, RADIAL_BUILTIN_SETTINGS, RADIAL_BUILTIN_TASKMGR,
    RADIAL_BUILTIN_TERMINAL, RADIAL_MAX_SLOTS, RadialCustomItem, RadialMenuConfig,
    SHORTCUT_ACTION_COUNT, SHORTCUT_MOD_ALT, SHORTCUT_MOD_CTRL, SHORTCUT_MOD_SHIFT,
    SHORTCUT_MOD_WIN, ShortcutAction, ShortcutBinding, ShortcutSettings, ShortcutTrigger,
    parse_shortcut_chord, vk_canonical_name,
};
pub use shot::{DEFAULT_NANOSHOT_FILE_NAME_TEMPLATE, NanoShotPreferences};
pub use stage_manager::{StageAnimMode, StageManagerConfig, StageSpringPreset};
