//! Persistent global shortcut bindings and 4-slot radial quick-menu configuration.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Win32 modifier bitmasks matching `RegisterHotKey` (`MOD_ALT`, `MOD_CONTROL`, `MOD_SHIFT`, `MOD_WIN`).
pub const SHORTCUT_MOD_ALT: u32 = 0x0001;
pub const SHORTCUT_MOD_CTRL: u32 = 0x0002;
pub const SHORTCUT_MOD_SHIFT: u32 = 0x0004;
pub const SHORTCUT_MOD_WIN: u32 = 0x0008;

/// Built-in radial quick-menu action identifiers.
pub const RADIAL_BUILTIN_EXPLORER: &str = "builtin:explorer";
pub const RADIAL_BUILTIN_TASKMGR: &str = "builtin:taskmgr";
pub const RADIAL_BUILTIN_CONTROL: &str = "builtin:control";
pub const RADIAL_BUILTIN_SETTINGS: &str = "builtin:settings";
pub const RADIAL_BUILTIN_TERMINAL: &str = "builtin:terminal";
pub const RADIAL_BUILTIN_SEARCH: &str = "builtin:search";
pub const RADIAL_BUILTIN_ARCHIVE: &str = "builtin:archive";
pub const RADIAL_BUILTIN_APPMGR: &str = "builtin:appmgr";

/// All 8 built-in radial menu candidates in display order.
pub const RADIAL_BUILTIN_IDS: [&str; 8] = [
    RADIAL_BUILTIN_EXPLORER,
    RADIAL_BUILTIN_TASKMGR,
    RADIAL_BUILTIN_CONTROL,
    RADIAL_BUILTIN_SETTINGS,
    RADIAL_BUILTIN_TERMINAL,
    RADIAL_BUILTIN_SEARCH,
    RADIAL_BUILTIN_ARCHIVE,
    RADIAL_BUILTIN_APPMGR,
];

/// Maximum number of sectors in the 4-way radial quick menu (Top, Right, Bottom, Left).
pub const RADIAL_MAX_SLOTS: usize = 4;

/// Default trigger chord string for each global shortcut action.
pub const DEFAULT_CHORD_OPEN_DOCK: &str = "Alt+D";
pub const DEFAULT_CHORD_OPEN_TRAY: &str = "Alt+T";
pub const DEFAULT_CHORD_OPEN_LAUNCHER: &str = "Alt+Z";
pub const DEFAULT_CHORD_OPEN_NOTIFICATIONS: &str = "Alt+H";
pub const DEFAULT_CHORD_OPEN_SPOTLIGHT: &str = "Alt+Q";
pub const DEFAULT_CHORD_RADIAL_MENU: &str = "Alt+MiddleHold";
pub const DEFAULT_CHORD_OPEN_FILES: &str = "Alt+E";
pub const DEFAULT_CHORD_CAPTURE_SCREENSHOT: &str = "Ctrl+Shift+S";
pub const DEFAULT_CHORD_OPEN_MONITOR: &str = "Alt+M";
pub const DEFAULT_CHORD_OPEN_SHOT_HISTORY: &str = "Alt+Shift+H";
pub const DEFAULT_CHORD_OPEN_SEARCH: &str = "Alt+F";
pub const DEFAULT_CHORD_OPEN_ARCHIVE: &str = "Alt+Shift+A";
pub const DEFAULT_CHORD_OPEN_APPMGR: &str = "Alt+U";
pub const DEFAULT_CHORD_TOGGLE_ISLAND: &str = "Alt+I";

/// Total number of configurable global shortcut actions.
pub const SHORTCUT_ACTION_COUNT: usize = 14;

/// The configurable global shortcut actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShortcutAction {
    OpenDock,
    OpenTray,
    OpenLauncher,
    OpenNotifications,
    RadialMenu,
    OpenSpotlight,
    OpenFiles,
    CaptureScreenshot,
    OpenMonitor,
    OpenShotHistory,
    OpenSearch,
    OpenArchive,
    OpenAppManager,
    ToggleIsland,
}

impl ShortcutAction {
    pub const ALL: [Self; SHORTCUT_ACTION_COUNT] = [
        Self::OpenDock,
        Self::OpenTray,
        Self::OpenLauncher,
        Self::OpenNotifications,
        Self::RadialMenu,
        Self::OpenSpotlight,
        Self::OpenFiles,
        Self::CaptureScreenshot,
        Self::OpenMonitor,
        Self::OpenShotHistory,
        Self::OpenSearch,
        Self::OpenArchive,
        Self::OpenAppManager,
        Self::ToggleIsland,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::OpenDock => 0,
            Self::OpenTray => 1,
            Self::OpenLauncher => 2,
            Self::OpenNotifications => 3,
            Self::RadialMenu => 4,
            Self::OpenSpotlight => 5,
            Self::OpenFiles => 6,
            Self::CaptureScreenshot => 7,
            Self::OpenMonitor => 8,
            Self::OpenShotHistory => 9,
            Self::OpenSearch => 10,
            Self::OpenArchive => 11,
            Self::OpenAppManager => 12,
            Self::ToggleIsland => 13,
        }
    }

    #[inline]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::OpenDock),
            1 => Some(Self::OpenTray),
            2 => Some(Self::OpenLauncher),
            3 => Some(Self::OpenNotifications),
            4 => Some(Self::RadialMenu),
            5 => Some(Self::OpenSpotlight),
            6 => Some(Self::OpenFiles),
            7 => Some(Self::CaptureScreenshot),
            8 => Some(Self::OpenMonitor),
            9 => Some(Self::OpenShotHistory),
            10 => Some(Self::OpenSearch),
            11 => Some(Self::OpenArchive),
            12 => Some(Self::OpenAppManager),
            13 => Some(Self::ToggleIsland),
            _ => None,
        }
    }

    #[inline]
    pub const fn default_chord(self) -> &'static str {
        match self {
            Self::OpenDock => DEFAULT_CHORD_OPEN_DOCK,
            Self::OpenTray => DEFAULT_CHORD_OPEN_TRAY,
            Self::OpenLauncher => DEFAULT_CHORD_OPEN_LAUNCHER,
            Self::OpenNotifications => DEFAULT_CHORD_OPEN_NOTIFICATIONS,
            Self::RadialMenu => DEFAULT_CHORD_RADIAL_MENU,
            Self::OpenSpotlight => DEFAULT_CHORD_OPEN_SPOTLIGHT,
            Self::OpenFiles => DEFAULT_CHORD_OPEN_FILES,
            Self::CaptureScreenshot => DEFAULT_CHORD_CAPTURE_SCREENSHOT,
            Self::OpenMonitor => DEFAULT_CHORD_OPEN_MONITOR,
            Self::OpenShotHistory => DEFAULT_CHORD_OPEN_SHOT_HISTORY,
            Self::OpenSearch => DEFAULT_CHORD_OPEN_SEARCH,
            Self::OpenArchive => DEFAULT_CHORD_OPEN_ARCHIVE,
            Self::OpenAppManager => DEFAULT_CHORD_OPEN_APPMGR,
            Self::ToggleIsland => DEFAULT_CHORD_TOGGLE_ISLAND,
        }
    }
}

/// Primary trigger for a shortcut chord (a Win32 virtual key or holding the middle mouse wheel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutTrigger {
    Key(u32),
    MiddleMouseHold,
}

/// Parsed and normalized global shortcut chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParsedShortcut {
    pub modifiers: u32,
    pub trigger: ShortcutTrigger,
}

impl ParsedShortcut {
    /// Formats the canonical persisted string (e.g. `"Alt+D"`, `"Ctrl+Shift+T"`, `"Alt+MiddleHold"`).
    pub fn canonical_string(self) -> String {
        let mut parts = modifier_labels(self.modifiers);
        parts.push(trigger_canonical_name(self.trigger));
        parts.join("+")
    }

    /// Formats individual keycap tokens for UI rendering (`middle_label` localizes the wheel-hold token).
    pub fn keycap_tokens(self, middle_label: &str) -> Vec<String> {
        let mut parts = modifier_labels(self.modifiers);
        match self.trigger {
            ShortcutTrigger::MiddleMouseHold => parts.push(middle_label.to_owned()),
            ShortcutTrigger::Key(vk) => parts.push(vk_canonical_name(vk)),
        }
        parts
    }
}

fn modifier_labels(modifiers: u32) -> Vec<String> {
    let mut out = Vec::with_capacity(4);
    if (modifiers & SHORTCUT_MOD_CTRL) != 0 {
        out.push("Ctrl".to_owned());
    }
    if (modifiers & SHORTCUT_MOD_ALT) != 0 {
        out.push("Alt".to_owned());
    }
    if (modifiers & SHORTCUT_MOD_SHIFT) != 0 {
        out.push("Shift".to_owned());
    }
    if (modifiers & SHORTCUT_MOD_WIN) != 0 {
        out.push("Win".to_owned());
    }
    out
}

fn trigger_canonical_name(trigger: ShortcutTrigger) -> String {
    match trigger {
        ShortcutTrigger::MiddleMouseHold => "MiddleHold".to_owned(),
        ShortcutTrigger::Key(vk) => vk_canonical_name(vk),
    }
}

/// Converts a Win32 virtual-key code into a canonical short display token.
pub fn vk_canonical_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x20 => "Space".to_owned(),
        0x09 => "Tab".to_owned(),
        0x0D => "Enter".to_owned(),
        0x08 => "Backspace".to_owned(),
        0x2C => "PrintScreen".to_owned(),
        0x2D => "Insert".to_owned(),
        0x2E => "Delete".to_owned(),
        0x24 => "Home".to_owned(),
        0x23 => "End".to_owned(),
        0x21 => "PageUp".to_owned(),
        0x22 => "PageDown".to_owned(),
        0x25 => "Left".to_owned(),
        0x26 => "Up".to_owned(),
        0x27 => "Right".to_owned(),
        0x28 => "Down".to_owned(),
        0xC0 => "~".to_owned(),
        0xBD => "-".to_owned(),
        0xBB => "=".to_owned(),
        0xDB => "[".to_owned(),
        0xDD => "]".to_owned(),
        0xDC => "\\".to_owned(),
        0xBA => ";".to_owned(),
        0xDE => "'".to_owned(),
        0xBC => ",".to_owned(),
        0xBE => ".".to_owned(),
        0xBF => "/".to_owned(),
        other => format!("VK_{other:02X}"),
    }
}

fn parse_trigger_token(token: &str) -> Option<ShortcutTrigger> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    match upper.as_str() {
        "MIDDLEHOLD" | "MIDDLE" | "WHEELHOLD" | "MOUSEMIDDLE" | "MBUTTON" | "MIDDLE_HOLD" => {
            return Some(ShortcutTrigger::MiddleMouseHold);
        }
        "SPACE" | "SPACEBAR" => return Some(ShortcutTrigger::Key(0x20)),
        "TAB" => return Some(ShortcutTrigger::Key(0x09)),
        "ENTER" | "RETURN" => return Some(ShortcutTrigger::Key(0x0D)),
        "BACKSPACE" | "BS" => return Some(ShortcutTrigger::Key(0x08)),
        "PRINTSCREEN" | "PRTSC" | "SNAPSHOT" | "PRINT_SCREEN" | "PRTSCR" | "PRTSCN" => {
            return Some(ShortcutTrigger::Key(0x2C));
        }
        "INSERT" | "INS" => return Some(ShortcutTrigger::Key(0x2D)),
        "DELETE" | "DEL" => return Some(ShortcutTrigger::Key(0x2E)),
        "HOME" => return Some(ShortcutTrigger::Key(0x24)),
        "END" => return Some(ShortcutTrigger::Key(0x23)),
        "PAGEUP" | "PGUP" => return Some(ShortcutTrigger::Key(0x21)),
        "PAGEDOWN" | "PGDN" => return Some(ShortcutTrigger::Key(0x22)),
        "LEFT" => return Some(ShortcutTrigger::Key(0x25)),
        "UP" => return Some(ShortcutTrigger::Key(0x26)),
        "RIGHT" => return Some(ShortcutTrigger::Key(0x27)),
        "DOWN" => return Some(ShortcutTrigger::Key(0x28)),
        "~" | "`" | "GRAVE" | "TILDE" => return Some(ShortcutTrigger::Key(0xC0)),
        "-" | "MINUS" => return Some(ShortcutTrigger::Key(0xBD)),
        "=" | "EQUAL" | "EQUALS" => return Some(ShortcutTrigger::Key(0xBB)),
        "[" | "LBRACKET" => return Some(ShortcutTrigger::Key(0xDB)),
        "]" | "RBRACKET" => return Some(ShortcutTrigger::Key(0xDD)),
        "\\" | "BACKSLASH" => return Some(ShortcutTrigger::Key(0xDC)),
        ";" | "SEMICOLON" => return Some(ShortcutTrigger::Key(0xBA)),
        "'" | "QUOTE" => return Some(ShortcutTrigger::Key(0xDE)),
        "," | "COMMA" => return Some(ShortcutTrigger::Key(0xBC)),
        "." | "PERIOD" => return Some(ShortcutTrigger::Key(0xBE)),
        "/" | "SLASH" => return Some(ShortcutTrigger::Key(0xBF)),
        _ => {}
    }
    if let Some(rest) = upper.strip_prefix('F')
        && let Ok(num) = rest.parse::<u32>()
        && (1..=24).contains(&num)
    {
        return Some(ShortcutTrigger::Key(0x70 + (num - 1)));
    }
    let bytes = upper.as_bytes();
    if bytes.len() == 1 && (bytes[0].is_ascii_uppercase() || bytes[0].is_ascii_digit()) {
        return Some(ShortcutTrigger::Key(u32::from(bytes[0])));
    }
    None
}

/// Parses a shortcut chord string such as `"Alt+D"`, `"Ctrl+Shift+Z"`, or `"Alt+MiddleHold"`.
/// Requires at least one modifier key (`Alt` / `Ctrl` / `Shift` / `Win`) and one valid trigger.
pub fn parse_shortcut_chord(spec: &str) -> Option<ParsedShortcut> {
    let mut modifiers = 0u32;
    let mut trigger: Option<ShortcutTrigger> = None;

    for raw in spec.split('+') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        match token.to_ascii_uppercase().as_str() {
            "ALT" | "OPTION" | "MENU" => modifiers |= SHORTCUT_MOD_ALT,
            "CTRL" | "CONTROL" => modifiers |= SHORTCUT_MOD_CTRL,
            "SHIFT" => modifiers |= SHORTCUT_MOD_SHIFT,
            "WIN" | "SUPER" | "META" | "CMD" => modifiers |= SHORTCUT_MOD_WIN,
            _ => {
                if trigger.is_some() {
                    return None;
                }
                trigger = Some(parse_trigger_token(token)?);
            }
        }
    }

    let trigger = trigger?;
    // Allow standalone function/capture keys (`F1..=F12`, `PrintScreen`, `Insert`) without
    // modifiers (matching RustPin's `F1` habit) while still rejecting bare letters/digits.
    let allows_unmodified = matches!(
        trigger,
        ShortcutTrigger::Key(0x70..=0x7B | 0x2C | 0x2D)
    );
    if modifiers == 0 && !allows_unmodified {
        return None;
    }
    Some(ParsedShortcut { modifiers, trigger })
}

/// Single persisted global shortcut entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutBinding {
    pub enabled: bool,
    pub chord: String,
}

impl Default for ShortcutBinding {
    fn default() -> Self {
        Self {
            enabled: true,
            chord: String::new(),
        }
    }
}

impl ShortcutBinding {
    pub fn new(chord: &str) -> Self {
        Self {
            enabled: true,
            chord: chord.to_owned(),
        }
    }

    pub fn parsed(&self) -> Option<ParsedShortcut> {
        parse_shortcut_chord(&self.chord)
    }

    pub(crate) fn normalize_with_default(&mut self, default_chord: &str) {
        if let Some(parsed) = parse_shortcut_chord(&self.chord) {
            self.chord = parsed.canonical_string();
        } else {
            self.chord = default_chord.to_owned();
        }
    }
}

/// User-uploaded `.lnk` or `.exe` item available for the radial quick menu.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RadialCustomItem {
    pub id: String,
    pub title: String,
    pub path: String,
}

/// Configuration for the 4-sector radial quick menu (order determined by checkbox selection).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RadialMenuConfig {
    /// Ordered IDs of up to 4 checked items mapped to Top (0), Right (1), Bottom (2), Left (3).
    pub selected_ids: Vec<String>,
    /// User-uploaded `.lnk` / `.exe` custom items.
    pub custom_items: Vec<RadialCustomItem>,
}

impl Default for RadialMenuConfig {
    fn default() -> Self {
        Self {
            selected_ids: vec![
                RADIAL_BUILTIN_EXPLORER.to_owned(),
                RADIAL_BUILTIN_TASKMGR.to_owned(),
                RADIAL_BUILTIN_CONTROL.to_owned(),
                RADIAL_BUILTIN_SETTINGS.to_owned(),
            ],
            custom_items: Vec::new(),
        }
    }
}

impl RadialMenuConfig {
    /// Returns the 0-based radial slot index (`0..4`) if `id` is currently checked.
    pub fn slot_index_of(&self, id: &str) -> Option<usize> {
        self.selected_ids.iter().position(|item| item == id)
    }

    /// Returns `true` when `id` exists in either the built-in pool or `custom_items`.
    pub fn contains_item(&self, id: &str) -> bool {
        RADIAL_BUILTIN_IDS.contains(&id) || self.custom_items.iter().any(|c| c.id == id)
    }

    /// Toggles selection of `id`:
    /// - If checked, removes it so subsequent items shift forward.
    /// - If unchecked and fewer than 4 items are checked, appends it to the end.
    ///
    /// Returns `true` if the selection changed.
    pub fn toggle_selected(&mut self, id: &str) -> bool {
        if let Some(pos) = self.slot_index_of(id) {
            self.selected_ids.remove(pos);
            return true;
        }
        if self.selected_ids.len() >= RADIAL_MAX_SLOTS || !self.contains_item(id) {
            return false;
        }
        self.selected_ids.push(id.to_owned());
        true
    }

    /// Adds a custom `.exe` or `.lnk` file to the candidate pool (deduplicated by path).
    /// Automatically checks it if a radial slot is still free. Returns the item ID on success.
    pub fn add_custom_path(&mut self, path: &Path) -> Option<String> {
        let ext = path.extension()?.to_str()?;
        if !ext.eq_ignore_ascii_case("exe") && !ext.eq_ignore_ascii_case("lnk") {
            return None;
        }
        let path_str = path.to_string_lossy().trim().to_owned();
        if path_str.is_empty() {
            return None;
        }
        if let Some(existing) = self
            .custom_items
            .iter()
            .find(|item| item.path.eq_ignore_ascii_case(&path_str))
        {
            return Some(existing.id.clone());
        }
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("App")
            .to_owned();
        let id = format!("custom:{:016x}", fnv1a64(path_str.to_ascii_lowercase().as_bytes()));
        self.custom_items.push(RadialCustomItem {
            id: id.clone(),
            title,
            path: path_str,
        });
        if self.selected_ids.len() < RADIAL_MAX_SLOTS {
            self.selected_ids.push(id.clone());
        }
        Some(id)
    }

    /// Removes a custom item from both `custom_items` and `selected_ids`.
    pub fn remove_custom_item(&mut self, id: &str) {
        self.custom_items.retain(|item| item.id != id);
        self.selected_ids.retain(|selected| selected != id);
    }

    pub fn normalize(&mut self) {
        let mut seen_ids = HashSet::new();
        let mut seen_paths = HashSet::new();
        self.custom_items.retain_mut(|item| {
            item.path = item.path.trim().to_owned();
            if item.path.is_empty() {
                return false;
            }
            if item.title.trim().is_empty() {
                item.title = Path::new(&item.path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("App")
                    .to_owned();
            } else {
                item.title = item.title.trim().to_owned();
            }
            if item.id.trim().is_empty() || !item.id.starts_with("custom:") {
                item.id = format!(
                    "custom:{:016x}",
                    fnv1a64(item.path.to_ascii_lowercase().as_bytes())
                );
            }
            seen_paths.insert(item.path.to_ascii_lowercase()) && seen_ids.insert(item.id.clone())
        });

        let valid_custom: HashSet<String> =
            self.custom_items.iter().map(|item| item.id.clone()).collect();
        let mut seen_selected = HashSet::new();
        self.selected_ids.retain(|id| {
            let valid = RADIAL_BUILTIN_IDS.contains(&id.as_str()) || valid_custom.contains(id);
            valid && seen_selected.insert(id.clone())
        });
        self.selected_ids.truncate(RADIAL_MAX_SLOTS);
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn default_open_files_binding() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_OPEN_FILES)
}

fn default_binding_capture_screenshot() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_CAPTURE_SCREENSHOT)
}

fn default_open_monitor_binding() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_OPEN_MONITOR)
}

fn default_open_shot_history_binding() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_OPEN_SHOT_HISTORY)
}

fn default_open_search_binding() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_OPEN_SEARCH)
}

fn default_open_archive_binding() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_OPEN_ARCHIVE)
}

fn default_open_appmgr_binding() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_OPEN_APPMGR)
}

fn default_toggle_island() -> ShortcutBinding {
    ShortcutBinding::new(DEFAULT_CHORD_TOGGLE_ISLAND)
}

/// Complete persisted shortcut & radial-menu settings stored under `Preferences::shortcuts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutSettings {
    pub open_dock: ShortcutBinding,
    pub open_tray: ShortcutBinding,
    pub open_launcher: ShortcutBinding,
    pub open_notifications: ShortcutBinding,
    pub open_spotlight: ShortcutBinding,
    pub radial_menu: ShortcutBinding,
    #[serde(default = "default_open_files_binding")]
    pub open_files: ShortcutBinding,
    #[serde(default = "default_binding_capture_screenshot", alias = "capture_region")]
    pub capture_screenshot: ShortcutBinding,
    #[serde(default = "default_open_monitor_binding")]
    pub open_monitor: ShortcutBinding,
    #[serde(default = "default_open_shot_history_binding")]
    pub open_shot_history: ShortcutBinding,
    #[serde(default = "default_open_search_binding")]
    pub open_search: ShortcutBinding,
    #[serde(default = "default_open_archive_binding")]
    pub open_archive: ShortcutBinding,
    #[serde(default = "default_open_appmgr_binding")]
    pub open_app_manager: ShortcutBinding,
    #[serde(default = "default_toggle_island")]
    pub toggle_island: ShortcutBinding,
    pub radial: RadialMenuConfig,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            open_dock: ShortcutBinding::new(DEFAULT_CHORD_OPEN_DOCK),
            open_tray: ShortcutBinding::new(DEFAULT_CHORD_OPEN_TRAY),
            open_launcher: ShortcutBinding::new(DEFAULT_CHORD_OPEN_LAUNCHER),
            open_notifications: ShortcutBinding::new(DEFAULT_CHORD_OPEN_NOTIFICATIONS),
            open_spotlight: ShortcutBinding::new(DEFAULT_CHORD_OPEN_SPOTLIGHT),
            radial_menu: ShortcutBinding::new(DEFAULT_CHORD_RADIAL_MENU),
            open_files: default_open_files_binding(),
            capture_screenshot: default_binding_capture_screenshot(),
            open_monitor: default_open_monitor_binding(),
            open_shot_history: default_open_shot_history_binding(),
            open_search: default_open_search_binding(),
            open_archive: default_open_archive_binding(),
            open_app_manager: default_open_appmgr_binding(),
            toggle_island: default_toggle_island(),
            radial: RadialMenuConfig::default(),
        }
    }
}

impl ShortcutSettings {
    pub fn binding(&self, action: ShortcutAction) -> &ShortcutBinding {
        match action {
            ShortcutAction::OpenDock => &self.open_dock,
            ShortcutAction::OpenTray => &self.open_tray,
            ShortcutAction::OpenLauncher => &self.open_launcher,
            ShortcutAction::OpenNotifications => &self.open_notifications,
            ShortcutAction::OpenSpotlight => &self.open_spotlight,
            ShortcutAction::RadialMenu => &self.radial_menu,
            ShortcutAction::OpenFiles => &self.open_files,
            ShortcutAction::CaptureScreenshot => &self.capture_screenshot,
            ShortcutAction::OpenMonitor => &self.open_monitor,
            ShortcutAction::OpenShotHistory => &self.open_shot_history,
            ShortcutAction::OpenSearch => &self.open_search,
            ShortcutAction::OpenArchive => &self.open_archive,
            ShortcutAction::OpenAppManager => &self.open_app_manager,
            ShortcutAction::ToggleIsland => &self.toggle_island,
        }
    }

    pub fn binding_mut(&mut self, action: ShortcutAction) -> &mut ShortcutBinding {
        match action {
            ShortcutAction::OpenDock => &mut self.open_dock,
            ShortcutAction::OpenTray => &mut self.open_tray,
            ShortcutAction::OpenLauncher => &mut self.open_launcher,
            ShortcutAction::OpenNotifications => &mut self.open_notifications,
            ShortcutAction::OpenSpotlight => &mut self.open_spotlight,
            ShortcutAction::RadialMenu => &mut self.radial_menu,
            ShortcutAction::OpenFiles => &mut self.open_files,
            ShortcutAction::CaptureScreenshot => &mut self.capture_screenshot,
            ShortcutAction::OpenMonitor => &mut self.open_monitor,
            ShortcutAction::OpenShotHistory => &mut self.open_shot_history,
            ShortcutAction::OpenSearch => &mut self.open_search,
            ShortcutAction::OpenArchive => &mut self.open_archive,
            ShortcutAction::OpenAppManager => &mut self.open_app_manager,
            ShortcutAction::ToggleIsland => &mut self.toggle_island,
        }
    }

    pub fn reset_bindings_to_default(&mut self) {
        for action in ShortcutAction::ALL {
            *self.binding_mut(action) = ShortcutBinding::new(action.default_chord());
        }
    }

    pub fn normalize(&mut self) {
        self.open_dock.normalize_with_default(DEFAULT_CHORD_OPEN_DOCK);
        self.open_tray.normalize_with_default(DEFAULT_CHORD_OPEN_TRAY);
        self.open_launcher
            .normalize_with_default(DEFAULT_CHORD_OPEN_LAUNCHER);
        self.open_notifications
            .normalize_with_default(DEFAULT_CHORD_OPEN_NOTIFICATIONS);
        self.open_spotlight
            .normalize_with_default(DEFAULT_CHORD_OPEN_SPOTLIGHT);
        self.radial_menu
            .normalize_with_default(DEFAULT_CHORD_RADIAL_MENU);
        self.open_files
            .normalize_with_default(DEFAULT_CHORD_OPEN_FILES);
        self.capture_screenshot
            .normalize_with_default(DEFAULT_CHORD_CAPTURE_SCREENSHOT);
        self.open_monitor
            .normalize_with_default(DEFAULT_CHORD_OPEN_MONITOR);
        self.open_shot_history
            .normalize_with_default(DEFAULT_CHORD_OPEN_SHOT_HISTORY);
        self.open_search
            .normalize_with_default(DEFAULT_CHORD_OPEN_SEARCH);
        self.open_archive
            .normalize_with_default(DEFAULT_CHORD_OPEN_ARCHIVE);
        self.open_app_manager
            .normalize_with_default(DEFAULT_CHORD_OPEN_APPMGR);
        self.toggle_island
            .normalize_with_default(DEFAULT_CHORD_TOGGLE_ISLAND);
        self.radial.normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_use_alt_shortcuts() {
        let cfg = ShortcutSettings::default();
        assert_eq!(cfg.open_dock.chord, "Alt+D");
        assert_eq!(cfg.open_tray.chord, "Alt+T");
        assert_eq!(cfg.open_launcher.chord, "Alt+Z");
        assert_eq!(cfg.open_notifications.chord, "Alt+H");
        assert_eq!(cfg.open_spotlight.chord, "Alt+Q");
        assert_eq!(cfg.radial_menu.chord, "Alt+MiddleHold");
        assert_eq!(cfg.open_files.chord, "Alt+E");
        assert_eq!(cfg.capture_screenshot.chord, "Ctrl+Shift+S");
        assert_eq!(cfg.open_monitor.chord, "Alt+M");
        assert_eq!(cfg.open_shot_history.chord, "Alt+Shift+H");
        assert_eq!(cfg.open_search.chord, "Alt+F");
        assert_eq!(cfg.open_archive.chord, "Alt+Shift+A");
        assert_eq!(cfg.open_app_manager.chord, "Alt+U");
        assert_eq!(cfg.toggle_island.chord, "Alt+I");
        assert!(cfg.open_archive.enabled && cfg.open_app_manager.enabled && cfg.toggle_island.enabled);
        assert_eq!(SHORTCUT_ACTION_COUNT, 14);
        assert_eq!(ShortcutAction::ALL[11], ShortcutAction::OpenArchive);
        assert_eq!(ShortcutAction::ALL[12], ShortcutAction::OpenAppManager);
        assert_eq!(ShortcutAction::ALL[13], ShortcutAction::ToggleIsland);
        assert_eq!(ShortcutAction::ToggleIsland.index(), 13);
        assert_eq!(ShortcutAction::from_index(13), Some(ShortcutAction::ToggleIsland));
        assert_eq!(ShortcutAction::from_index(14), None);
        assert_eq!(ShortcutAction::ToggleIsland.default_chord(), "Alt+I");
        assert_eq!(cfg.binding(ShortcutAction::ToggleIsland).chord, "Alt+I");
        let legacy: ShortcutSettings = serde_json::from_str("{}").expect("legacy json");
        assert_eq!(legacy.open_archive.chord, "Alt+Shift+A");
        assert_eq!(legacy.open_app_manager.chord, "Alt+U");
        assert_eq!(legacy.toggle_island.chord, "Alt+I");
        assert_eq!(
            cfg.toggle_island.parsed(),
            Some(ParsedShortcut {
                modifiers: SHORTCUT_MOD_ALT,
                trigger: ShortcutTrigger::Key(b'I' as u32),
            })
        );
        assert_eq!(
            cfg.radial_menu.parsed(),
            Some(ParsedShortcut {
                modifiers: SHORTCUT_MOD_ALT,
                trigger: ShortcutTrigger::MiddleMouseHold,
            })
        );
    }

    #[test]
    fn print_screen_and_function_keys_parse_and_format_canonically() {
        assert_eq!(vk_canonical_name(0x2C), "PrintScreen");
        let f1 = parse_shortcut_chord("F1").expect("standalone F1 allowed");
        assert_eq!((f1.modifiers, f1.canonical_string()), (0, "F1".to_owned()));
        let prt = parse_shortcut_chord("PrintScreen").expect("standalone PrintScreen allowed");
        assert_eq!(prt.canonical_string(), "PrintScreen");
        for spec in ["ctrl+PrintScreen", "CTRL + prtsc", "Control+Snapshot", "ctrl+print_screen"] {
            let parsed = parse_shortcut_chord(spec).expect("valid print screen chord");
            assert_eq!(parsed.modifiers, SHORTCUT_MOD_CTRL);
            assert_eq!(parsed.trigger, ShortcutTrigger::Key(0x2C));
            assert_eq!(parsed.canonical_string(), "Ctrl+PrintScreen");
        }
    }

    #[test]
    fn legacy_json_migrates_and_all_actions_roundtrip() {
        assert_eq!(SHORTCUT_ACTION_COUNT, 14);
        assert_eq!(ShortcutAction::ALL.len(), 14);
        let mut seen_defaults = HashSet::new();
        let wechat_capture = parse_shortcut_chord("Alt+A").expect("Alt+A parses");
        for (idx, action) in ShortcutAction::ALL.into_iter().enumerate() {
            assert_eq!(action.index(), idx);
            assert_eq!(ShortcutAction::from_index(idx), Some(action));
            let parsed = parse_shortcut_chord(action.default_chord())
                .expect("default chord must parse");
            assert_ne!(
                parsed, wechat_capture,
                "default chord for {action:?} must not collide with WeChat Alt+A screenshot"
            );
            assert!(
                seen_defaults.insert(parsed),
                "duplicate default chord {:?} for {action:?}",
                action.default_chord()
            );
        }
        assert_eq!(ShortcutAction::from_index(14), None);

        let legacy_json = r#"{"open_dock":{"enabled":false,"chord":"Ctrl+D"},"capture_region":{"enabled":true,"chord":"F1"}}"#;
        let mut settings: ShortcutSettings =
            serde_json::from_str(legacy_json).expect("deserialize legacy shortcuts");
        assert!(!settings.open_dock.enabled);
        assert_eq!(settings.open_dock.chord, "Ctrl+D");
        assert_eq!(settings.capture_screenshot.chord, "F1");
        assert_eq!(settings.open_monitor.chord, "Alt+M");
        assert_eq!(settings.open_archive.chord, "Alt+Shift+A");
        assert_eq!(settings.open_app_manager.chord, "Alt+U");
        assert_eq!(settings.toggle_island.chord, "Alt+I");

        settings.capture_screenshot.chord = "invalid".to_owned();
        settings.open_app_manager.chord = "bad".to_owned();
        settings.toggle_island.chord = "bad".to_owned();
        settings.normalize();
        assert_eq!(settings.capture_screenshot.chord, "Ctrl+Shift+S");
        assert_eq!(settings.open_app_manager.chord, "Alt+U");
        assert_eq!(settings.toggle_island.chord, "Alt+I");

        settings.reset_bindings_to_default();
        assert_eq!(settings.open_dock.chord, "Alt+D");
        assert!(settings.open_dock.enabled);
        assert_eq!(settings.binding(ShortcutAction::ToggleIsland).chord, "Alt+I");
    }

    #[test]
    fn parse_and_format_chords_rejects_unmodified_keys() {
        assert!(parse_shortcut_chord("D").is_none());
        assert!(parse_shortcut_chord("Alt").is_none());
        let parsed = parse_shortcut_chord("shift + alt + f5").expect("valid chord");
        assert_eq!(parsed.canonical_string(), "Alt+Shift+F5");
        let wheel = parse_shortcut_chord("ctrl+alt+wheelhold").expect("valid middle hold");
        assert_eq!(wheel.canonical_string(), "Ctrl+Alt+MiddleHold");
    }

    #[test]
    fn radial_checkbox_ordering_and_archive_builtin_work() {
        assert_eq!(RADIAL_BUILTIN_IDS.len(), 8);
        let mut radial = RadialMenuConfig::default();
        assert_eq!(radial.selected_ids.len(), 4);
        assert!(radial.contains_item(RADIAL_BUILTIN_SEARCH));
        assert!(radial.contains_item(RADIAL_BUILTIN_ARCHIVE));
        assert!(radial.contains_item(RADIAL_BUILTIN_APPMGR));
        assert!(!radial.toggle_selected(RADIAL_BUILTIN_APPMGR));
        assert!(radial.toggle_selected(RADIAL_BUILTIN_TASKMGR));
        assert_eq!(
            radial.selected_ids,
            vec![RADIAL_BUILTIN_EXPLORER, RADIAL_BUILTIN_CONTROL, RADIAL_BUILTIN_SETTINGS]
        );
        assert!(radial.toggle_selected(RADIAL_BUILTIN_APPMGR));
        assert_eq!(radial.slot_index_of(RADIAL_BUILTIN_APPMGR), Some(3));
        radial.normalize();
        assert_eq!(radial.slot_index_of(RADIAL_BUILTIN_APPMGR), Some(3));
    }

    #[test]
    fn radial_custom_items_accept_exe_and_lnk_only() {
        let mut radial = RadialMenuConfig::default();
        radial.selected_ids.truncate(2);
        assert!(radial.add_custom_path(Path::new("C:\\notes.txt")).is_none());
        let id = radial.add_custom_path(Path::new("C:\\Tools\\MyApp.lnk")).expect("lnk accepted");
        assert_eq!(radial.custom_items.len(), 1);
        assert_eq!(radial.custom_items[0].title, "MyApp");
        assert_eq!(radial.slot_index_of(&id), Some(2));
        radial.remove_custom_item(&id);
        assert!(radial.custom_items.is_empty());
        assert_eq!(radial.slot_index_of(&id), None);
    }
}
