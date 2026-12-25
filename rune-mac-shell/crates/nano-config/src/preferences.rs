//! Root `Preferences` aggregate persisted under `ShellSettings::preferences`.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::appmgr::NanoAppManagerPreferences;
use crate::archive::NanoArchivePreferences;
use crate::files::NanoFilesPreferences;
use crate::island::NanoIslandPreferences;
use crate::monitor::NanoMonitorPreferences;
use crate::search::NanoSearchPreferences;
use crate::shortcuts::ShortcutSettings;
use crate::shot::NanoShotPreferences;

const fn default_true() -> bool {
    true
}

const fn default_auto_check_updates() -> bool {
    true
}

/// Default behavior when opening a NanoDock built-in component window
/// (Settings, NanoFiles, NanoMonitor, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NanoWindowOpenBehavior {
    /// Open a new window whenever the component is launched.
    NewWindow,
    /// Focus or restore an existing window of the component when available.
    #[default]
    PreferExisting,
}

impl NanoWindowOpenBehavior {
    #[must_use]
    pub const fn to_choice_index(self) -> usize {
        match self {
            Self::NewWindow => 0,
            Self::PreferExisting => 1,
        }
    }

    #[must_use]
    pub const fn from_choice_index(index: u32) -> Self {
        match index {
            0 => Self::NewWindow,
            _ => Self::PreferExisting,
        }
    }
}

/// How the top MenuBar system tray avoids overlapping a visible top-edge NanoIsland.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayIslandAvoidanceMode {
    /// Push overflowing tray icons past the left edge of NanoIsland so icons visually skip around it.
    #[default]
    SkipIsland,
    /// Collect tray icons approaching NanoIsland into an icon-collection button to the left of Wi-Fi,
    /// expanding a row of tray icons beneath it on hover.
    IconCollection,
}

impl TrayIslandAvoidanceMode {
    #[must_use]
    pub const fn to_choice_index(self) -> usize {
        match self {
            Self::SkipIsland => 0,
            Self::IconCollection => 1,
        }
    }

    #[must_use]
    pub const fn from_choice_index(index: u32) -> Self {
        match index {
            1 => Self::IconCollection,
            _ => Self::SkipIsland,
        }
    }
}

/// Options added after the original flat settings file. Older installations
/// inherit defaults without changing their existing pins or display choices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub tiled_sidebar: bool,
    pub frosted: bool,
    pub blur: u32,
    pub scale: u32,
    pub theme: u32,
    pub animations: bool,
    pub renderer: u32,
    pub font: u32,
    pub refresh_rate: u32,
    pub protect_exit: bool,
    pub monitor: u32,
    pub dock_all_displays: bool,
    pub hide_taskbar: bool,
    pub hide_desktop: bool,
    pub auto_widgets: bool,
    pub hardware: bool,
    pub notifications: bool,
    pub media: bool,
    #[serde(default)]
    pub sync_desktop: bool,
    /// Dock app icon source:
    /// `0` = Taskbar pinned & frequent apps (default, capped to keep Dock crisp),
    /// `1` = Desktop apps (opt-in auto-sync),
    /// `2` = Manual only (`Finder` + Launchpad; user pins/imports manually).
    #[serde(default)]
    pub dock_source: u32,
    pub spacing: u32,
    pub dock_offset: u32,
    pub dock_blur: u32,
    pub indicator: bool,
    pub indicator_offset: u32,
    pub activation_delay: u32,
    pub mac_icons: bool,
    pub preview: bool,
    pub activity_bounce: bool,
    pub launch_bounce: bool,
    pub show_running: bool,
    pub hide_labels: bool,
    pub search_position: u32,
    pub source: u32,
    pub folders: bool,
    pub shortcut: bool,
    pub paging: u32,
    /// Nano Start Menu browsing layout mode:
    /// `0` = Grid (default 6-column tile grid), `1` = Category / Grouped cards, `2` = A–Z List.
    #[serde(default)]
    pub start_menu_view_mode: u32,
    /// App IDs explicitly pinned to the Nano Start Menu top quick-launch bar.
    #[serde(default)]
    pub start_menu_pinned_ids: Vec<String>,
    /// User-edited display names for Nano Start Menu category groups (`"productivity"` -> custom name).
    #[serde(default)]
    pub start_menu_group_names: std::collections::HashMap<String, String>,
    pub intercept_win_start_menu: bool,
    /// `false` on fresh install so the first-launch component onboarding window opens once;
    /// legacy `settings.json` files without this key deserialize as `true` to avoid re-prompting.
    #[serde(default = "default_true")]
    pub onboarding_completed: bool,
    pub tray_height: u32,
    pub tray_spacing: u32,
    pub collapse: bool,
    #[serde(default)]
    pub tray_island_avoidance: TrayIslandAvoidanceMode,
    pub network: bool,
    pub control_center: bool,
    pub notification_center: bool,
    pub monitor_icon: bool,
    pub spotlight: bool,
    pub brightness: bool,
    pub colored: bool,
    pub background: u32,
    pub tray_visibility: u32,
    pub hide_delay: u32,
    pub tray_delay: u32,
    pub left_icon: u32,
    pub drive_alert: bool,
    pub bluetooth_alert: bool,
    pub first_day: u32,
    pub date_style: u32,
    pub twelve_hour: bool,
    pub zone: u32,
    pub dark_tiles: bool,
    pub group_minimized: bool,
    pub ignore_background_processes: bool,
    pub last_zoom: u32,
    pub dock_block: Vec<String>,
    /// Ordered (action ID, visibility) pairs. Empty selects the built-in menu.
    pub dock_menu: Vec<(String, bool)>,
    pub notification_block: Vec<String>,
    pub tray_apps: Vec<String>,
    pub controls: [bool; 14],
    pub cards: [bool; 14],
    pub shortcuts: ShortcutSettings,
    #[serde(default)]
    pub files: NanoFilesPreferences,
    #[serde(default)]
    pub shot: NanoShotPreferences,
    #[serde(default)]
    pub nano_monitor: NanoMonitorPreferences,
    #[serde(default)]
    pub search: NanoSearchPreferences,
    #[serde(default)]
    pub archive: NanoArchivePreferences,
    #[serde(default)]
    pub app_manager: NanoAppManagerPreferences,
    #[serde(default)]
    pub island: NanoIslandPreferences,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub auto_install_updates: bool,
    #[serde(default)]
    pub skipped_update_version: String,
    #[serde(default)]
    pub last_seen_version: String,
    #[serde(default)]
    pub pending_update_version: String,
    #[serde(default)]
    pub nano_window_open_behavior: NanoWindowOpenBehavior,
}

/// Semantic alias for [`Preferences`].
pub type ShellPreferences = Preferences;

impl Default for Preferences {
    fn default() -> Self {
        Self {
            tiled_sidebar: false,
            frosted: false,
            blur: 100,
            scale: 100,
            theme: 0,
            animations: true,
            renderer: 0,
            font: 0,
            refresh_rate: 60,
            protect_exit: true,
            monitor: 0,
            dock_all_displays: false,
            hide_taskbar: true,
            hide_desktop: false,
            auto_widgets: false,
            hardware: true,
            notifications: true,
            media: true,
            sync_desktop: false,
            dock_source: 0,
            spacing: 1,
            dock_offset: 0,
            dock_blur: 25,
            indicator: true,
            indicator_offset: 0,
            activation_delay: 0,
            mac_icons: true,
            preview: true,
            activity_bounce: true,
            launch_bounce: true,
            show_running: true,
            hide_labels: false,
            search_position: 0,
            source: 1,
            folders: true,
            shortcut: true,
            paging: 0,
            start_menu_view_mode: 0,
            start_menu_pinned_ids: Vec::new(),
            start_menu_group_names: std::collections::HashMap::new(),
            intercept_win_start_menu: true,
            onboarding_completed: false,
            tray_height: 28,
            tray_spacing: 5,
            collapse: true,
            tray_island_avoidance: TrayIslandAvoidanceMode::SkipIsland,
            network: true,
            control_center: true,
            notification_center: true,
            monitor_icon: false,
            spotlight: false,
            brightness: false,
            colored: true,
            background: 0,
            tray_visibility: 1,
            hide_delay: 500,
            tray_delay: 200,
            left_icon: 0,
            drive_alert: true,
            bluetooth_alert: true,
            first_day: 0,
            date_style: 0,
            twelve_hour: false,
            zone: 0,
            dark_tiles: false,
            group_minimized: false,
            ignore_background_processes: true,
            last_zoom: 148,
            dock_block: Vec::new(),
            dock_menu: Vec::new(),
            notification_block: Vec::new(),
            tray_apps: Vec::new(),
            controls: [
                true, true, true, true, true, true, true, true, true, false, false, false, false,
                false,
            ],
            cards: [true; 14],
            shortcuts: ShortcutSettings::default(),
            files: NanoFilesPreferences::default(),
            shot: NanoShotPreferences::default(),
            nano_monitor: NanoMonitorPreferences::default(),
            search: NanoSearchPreferences::default(),
            archive: NanoArchivePreferences::default(),
            app_manager: NanoAppManagerPreferences::default(),
            island: NanoIslandPreferences::default(),
            auto_check_updates: true,
            auto_install_updates: false,
            skipped_update_version: String::new(),
            last_seen_version: String::new(),
            pending_update_version: String::new(),
            nano_window_open_behavior: NanoWindowOpenBehavior::PreferExisting,
        }
    }
}

impl Preferences {
    #[must_use]
    pub fn effective_dock_blur(&self) -> u32 {
        self.dock_blur.min(100) * self.blur.min(100) / 100
    }

    #[must_use]
    pub fn allows_notification(&self, id: &str, name: &str) -> bool {
        let origin = id.to_ascii_lowercase();
        if !self.drive_alert && (origin.contains("autoplay") || origin.contains("removablestorage"))
        {
            return false;
        }
        if !self.bluetooth_alert && origin.contains("bluetooth") {
            return false;
        }
        self.notifications
            && !self.notification_block.iter().any(|item| {
                let stem = Path::new(item)
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .unwrap_or(item);
                id.eq_ignore_ascii_case(item)
                    || name.eq_ignore_ascii_case(stem)
                    || id
                        .split(['.', '!'])
                        .any(|part| part.eq_ignore_ascii_case(stem))
            })
    }

    /// Clamps numeric fields, deduplicates string filter lists, and normalizes all nested
    /// component preference sections.
    pub fn normalize(&mut self) {
        self.blur = self.blur.clamp(0, 100);
        self.scale = self.scale.clamp(75, 200);
        self.theme = self.theme.clamp(0, 2);
        self.renderer = self.renderer.clamp(0, 1);
        self.font = self.font.clamp(0, 2);
        self.refresh_rate = self.refresh_rate.clamp(1, 1000);
        self.monitor = self.monitor.clamp(0, 31);
        self.dock_source = self.dock_source.clamp(0, 2);
        self.spacing = self.spacing.clamp(0, 2);
        self.dock_offset = self.dock_offset.clamp(0, 60);
        self.dock_blur = self.dock_blur.min(100);
        self.indicator_offset = self.indicator_offset.clamp(0, 24);
        self.activation_delay = self.activation_delay.clamp(0, 2000);
        self.search_position = self.search_position.clamp(0, 1);
        self.source = self.source.clamp(0, 3);
        self.paging = self.paging.clamp(0, 1);
        self.tray_height = self.tray_height.clamp(22, 48);
        self.tray_spacing = self.tray_spacing.clamp(0, 24);
        self.background = self.background.clamp(0, 2);
        self.tray_visibility = self.tray_visibility.clamp(0, 2);
        self.hide_delay = self.hide_delay.clamp(0, 5000);
        self.tray_delay = self.tray_delay.clamp(0, 2000);
        self.left_icon = self.left_icon.clamp(0, 1);
        self.first_day = self.first_day.clamp(0, 1);
        self.date_style = self.date_style.clamp(0, 3);
        self.zone = self.zone.clamp(0, 3);
        self.last_zoom = self.last_zoom.clamp(102, 200);
        for list in [
            &mut self.dock_block,
            &mut self.notification_block,
            &mut self.tray_apps,
        ] {
            let mut seen = HashSet::new();
            list.retain_mut(|item| {
                *item = item.trim().to_owned();
                !item.is_empty() && seen.insert(item.to_lowercase())
            });
        }
        self.shortcuts.normalize();
        self.files.normalize();
        self.shot.normalize();
        self.nano_monitor.normalize();
        self.search.normalize();
        self.archive.normalize();
        self.app_manager.normalize();
        self.island.normalize();
        self.skipped_update_version = self.skipped_update_version.trim().to_owned();
        self.last_seen_version = self.last_seen_version.trim().to_owned();
        self.pending_update_version = self.pending_update_version.trim().to_owned();
    }
}
