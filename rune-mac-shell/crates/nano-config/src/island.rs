//! Persistent preferences for the built-in NanoIsland dynamic top-bar & desktop-widget suite.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

/// Optical material theme for NanoIsland surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IslandStyleMode {
    #[default]
    LiquidGlass,
    Classic,
    Frosted,
    CreamWarm,
    FloatingCloud,
}

impl IslandStyleMode {
    #[inline]
    #[must_use]
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            0 => Self::LiquidGlass,
            2 => Self::Frosted,
            _ => Self::Classic,
        }
    }

    #[inline]
    #[must_use]
    pub const fn is_classic(self) -> bool {
        matches!(self, Self::Classic)
    }

    #[inline]
    #[must_use]
    pub const fn is_frosted(self) -> bool {
        matches!(self, Self::Frosted)
    }

    #[inline]
    #[must_use]
    pub const fn is_liquid_glass(self) -> bool {
        matches!(self, Self::LiquidGlass)
    }

    #[inline]
    #[must_use]
    pub const fn is_cream_warm(self) -> bool {
        matches!(self, Self::CreamWarm)
    }

    #[inline]
    #[must_use]
    pub const fn is_floating_cloud(self) -> bool {
        matches!(self, Self::FloatingCloud)
    }

    #[inline]
    #[must_use]
    pub const fn is_obsidian(self) -> bool {
        self.is_classic()
    }
}

/// Default built-in `.rn` plugin identifiers mounted on NanoIsland (empty by default so all
/// 14 dedicated built-in islands map 1:1 with the Component Library without duplicate `desk_hub`).
pub const DEFAULT_ISLAND_MOUNTED_PLUGINS: &[&str] = &[];

/// Default ordered 14 dedicated built-in NanoIsland v3 page keys.
pub const DEFAULT_ISLAND_PAGE_ORDER: &[&str] = &[
    "__media__",
    "__calendar__",
    "__todos__",
    "__health__",
    "__shelf__",
    "__clipboard__",
    "__mail__",
    "__ai_quota__",
    "__ai_agents__",
    "__performance__",
    "__devices__",
    "__network__",
    "__messages__",
    "__privacy__",
];

/// Default ordered 11 compact-bar resident slot keys.
pub const DEFAULT_ISLAND_RESIDENT_ORDER: &[&str] = &[
    "pet",
    "privacy",
    "im_unread",
    "clock",
    "weather",
    "ai_quota",
    "media_lyric",
    "focus",
    "performance",
    "bluetooth",
    "live_activity",
];

/// Maximum visual style preset index (`0`=LiquidGlass, `1`=Classic, `2`=Frosted).
pub const MAX_ISLAND_STYLE_MODE: u32 = 2;

/// Minimum island UI scale percentage.
pub const MIN_ISLAND_SCALE_PERCENT: u32 = 80;
/// Maximum island UI scale percentage.
pub const MAX_ISLAND_SCALE_PERCENT: u32 = 140;

/// Minimum hover expand dwell delay in milliseconds.
pub const MIN_ISLAND_HOVER_EXPAND_DELAY_MS: u32 = 100;
/// Maximum hover expand dwell delay in milliseconds.
pub const MAX_ISLAND_HOVER_EXPAND_DELAY_MS: u32 = 800;

/// Minimum auto-hide inactivity delay in seconds.
pub const MIN_ISLAND_AUTO_HIDE_DELAY_SECS: u32 = 2;
/// Maximum auto-hide inactivity delay in seconds.
pub const MAX_ISLAND_AUTO_HIDE_DELAY_SECS: u32 = 30;

/// Maximum number of mounted plugins retained after normalization.
pub const MAX_ISLAND_MOUNTED_PLUGINS: usize = 16;
/// Maximum number of detached desktop widget slots retained after normalization.
pub const MAX_ISLAND_DETACHED_PLUGINS: usize = 8;
/// Maximum number of page order entries retained after normalization.
pub const MAX_ISLAND_PAGE_ORDER: usize = 32;
/// Maximum number of resident slot entries retained after normalization.
pub const MAX_ISLAND_RESIDENT_ORDER: usize = 16;

/// Minimum / maximum / default lyric font size (pt) on the Media & Lyrics island.
pub const MIN_MEDIA_LYRIC_FONT_SIZE: u32 = 10;
pub const MAX_MEDIA_LYRIC_FONT_SIZE: u32 = 18;
pub const DEFAULT_MEDIA_LYRIC_FONT_SIZE: u32 = 12;
/// Minimum / maximum lyric timing offset in milliseconds (`-5000..=5000`).
pub const MIN_MEDIA_LYRIC_OFFSET_MS: i32 = -5000;
pub const MAX_MEDIA_LYRIC_OFFSET_MS: i32 = 5000;
/// Maximum media source filter mode (`0`=Auto, `1`=Music apps only, `2`=NetEase, `3`=QQ, `4`=Kugou, `5`=Soda, `6`=Spotify/Apple).
pub const MAX_MEDIA_SOURCE_MODE: u32 = 6;

/// Default auto-hide delay for mail OTP cards in seconds (allowed: `30`, `60`, `300`).
pub const DEFAULT_MAIL_OTP_AUTO_HIDE_SECS: u32 = 60;
/// Default lead time for daily calendar reminders in minutes (allowed: `5`, `15`, `30`).
pub const DEFAULT_DAILY_REMIND_BEFORE_MINS: u32 = 15;
/// Minimum low-battery notification threshold percentage for wireless peripherals.
pub const MIN_WIRELESS_LOW_BATTERY_THRESHOLD: u32 = 5;
/// Maximum low-battery notification threshold percentage for wireless peripherals.
pub const MAX_WIRELESS_LOW_BATTERY_THRESHOLD: u32 = 50;
/// Default low-battery notification threshold percentage for wireless peripherals.
pub const DEFAULT_WIRELESS_LOW_BATTERY_THRESHOLD: u32 = 20;

/// Edge margin (in DIP) used when clamping detached widget slots back into a monitor work area.
pub const DETACHED_SLOT_EDGE_MARGIN_DIP: i32 = 16;

/// Returns `true` when `id` identifies a built-in NanoIsland page (e.g. `__media__`, `__ai__`,
/// `media`, `network`) rather than an external `.rn` widget plugin.
#[inline]
#[must_use]
pub fn is_builtin_island_page_id(id: &str) -> bool {
    let trimmed = id.trim();
    trimmed.starts_with("__")
        || trimmed.eq_ignore_ascii_case("media")
        || trimmed.eq_ignore_ascii_case("network")
}

type LegacyToggleGetter = fn(&NanoIslandPreferences) -> bool;

const LEGACY_CARD_TOGGLES: &[(&str, LegacyToggleGetter)] = &[
    ("media", |p| p.show_media_lyrics),
    ("calendar", |p| p.enable_calendar),
    ("todos", |p| p.enable_todos),
    ("health", |p| p.enable_health),
    ("shelf", |p| p.enable_shelf),
    ("clipboard", |p| p.enable_clipboard),
    ("mail", |p| p.enable_mail),
    ("ai_quota", |p| p.enable_ai_quota),
    ("ai_agents", |p| p.enable_ai_agents),
    ("performance", |p| p.enable_performance),
    ("devices", |p| p.enable_devices),
    ("network", |p| p.enable_network),
    ("messages", |p| p.enable_messages),
    ("privacy", |p| p.enable_privacy),
];

fn canonical_builtin_card_id(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("__")
        .and_then(|s| s.strip_suffix("__"))
        .unwrap_or(trimmed);
    match stripped.to_ascii_lowercase().as_str() {
        "media" | "media_lyrics" | "media-lyrics" => Some("media"),
        "calendar" => Some("calendar"),
        "todos" => Some("todos"),
        "health" => Some("health"),
        "shelf" => Some("shelf"),
        "clipboard" => Some("clipboard"),
        "mail" => Some("mail"),
        "ai_quota" | "ai-quota" => Some("ai_quota"),
        "ai_agents" | "ai-agents" => Some("ai_agents"),
        "performance" => Some("performance"),
        "devices" => Some("devices"),
        "network" => Some("network"),
        "messages" => Some("messages"),
        "privacy" => Some("privacy"),
        _ => None,
    }
}

/// Persistent placement and state of a NanoIsland plugin detached onto the desktop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetachedIslandSlot {
    pub widget_id: String,
    pub monitor_id: String,
    pub x_dip: i32,
    pub y_dip: i32,
    pub scale_percent: u32,
    pub pinned: bool,
}

impl Default for DetachedIslandSlot {
    fn default() -> Self {
        Self {
            widget_id: String::new(),
            monitor_id: String::new(),
            x_dip: 0,
            y_dip: 0,
            scale_percent: 100,
            pinned: false,
        }
    }
}

impl DetachedIslandSlot {
    /// Trims identifiers and locks `scale_percent` to `100` (standardized status bar sizing).
    pub fn normalize(&mut self) {
        self.widget_id = self.widget_id.trim().to_owned();
        self.monitor_id = self.monitor_id.trim().to_owned();
        self.scale_percent = 100;
    }
}

const fn default_true() -> bool {
    true
}

const fn default_false() -> bool {
    false
}

const fn default_media_lyric_font_size() -> u32 {
    DEFAULT_MEDIA_LYRIC_FONT_SIZE
}

const fn default_health_water_goal_ml() -> u32 {
    2000
}

const fn default_health_water_cup_ml() -> u32 {
    250
}

const fn default_health_sedentary_mins() -> u32 {
    45
}

const fn default_health_eye_care_mins() -> u32 {
    20
}

/// Persistent NanoIsland preferences stored under `Preferences::island`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoIslandPreferences {
    // General & appearance
    /// Master opt-in switch (`false` by default for zero overhead unless enabled).
    pub enabled: bool,
    /// Visual style preset: `0`=LiquidGlass, `1`=Classic, `2`=Frosted (`0..=2`, default `1`).
    pub style_mode: u32,
    /// Color scheme override: `0`=Follow system, `1`=Light, `2`=Dark (`0..=2`, default `2`).
    pub color_scheme: u32,
    /// Shape style: `0`=Floating Capsule, `1`=Edge Notch (`0..=1`, default `1`).
    pub shape_style: u32,
    /// Dock placement mode: `0`=Top, `2`=Left vertical, `3`=Right vertical, `4`=Bottom edge
    /// (legacy `1` normalizes to `0`; default `0`).
    pub dock_mode: u32,
    /// Horizontal alignment on horizontal edges: `0`=Center, `1`=Left, `2`=Right (`0..=2`, default `0`).
    pub horizontal_align: u32,
    /// Legacy global UI scale percentage (kept for serde compatibility; normalized to `100`).
    pub scale_percent: u32,
    /// Monitor selection policy: `0`=Primary, `1`=Follow cursor monitor (`0..=1`, default `0`).
    pub monitor_policy: u32,
    // Interaction & avoidance
    /// Expand trigger: `0`=Hover auto-expand, `1`=Click only (`0..=1`, default `0`).
    pub expand_trigger: u32,
    /// Dwell delay before hover auto-expand in milliseconds (`100..=800`, default `220`).
    pub hover_expand_delay_ms: u32,
    /// Allow mouse wheel gestures to switch between NanoIsland pages (`false` by default).
    #[serde(default)]
    pub wheel_switch_enabled: bool,
    /// Automatically hide the island when idle (`false`).
    pub auto_hide: bool,
    /// Inactivity delay before auto-hiding in seconds (`2..=30`, default `5`).
    pub auto_hide_delay_secs: u32,
    /// Hide the island when a fullscreen application covers its monitor (`true`).
    pub hide_in_fullscreen: bool,
    /// Legacy blanket maximized avoidance switch (retired; retained for serde compatibility).
    pub hide_when_maximized: bool,
    /// Enable shielding NanoIsland completely (no trigger strip) when a matched app or
    /// auto-detected game is fullscreen or maximized (`false` by default).
    #[serde(default)]
    pub shield_apps_enabled: bool,
    /// User-added process names shielded when fullscreen or maximized (deduplicated, max 128).
    #[serde(default)]
    pub shield_apps: Vec<String>,
    /// Auto-detected game process names explicitly dismissed from shielding (deduplicated, max 128).
    #[serde(default)]
    pub shield_ignored_games: Vec<String>,
    /// Enable the liquid metaball bridge animation between island capsules (`true`).
    pub enable_liquid_bridge: bool,
    // Built-in activities & plugins
    /// Show synchronized live media lyrics in the media capsule (`true`).
    pub show_media_lyrics: bool,
    /// Show live upload/download network speed capsule (`true`).
    pub show_network_speed: bool,
    /// Show system HUD activities such as volume, brightness, and battery (`true`).
    pub show_system_hud: bool,
    /// Ordered list of mounted plugin identifiers (deduplicated, max 16).
    pub mounted_plugins: Vec<String>,
    /// Plugins detached onto the desktop as standalone floating widgets (deduplicated, max 8).
    pub detached_plugins: Vec<DetachedIslandSlot>,
    // NanoIsland v2 display protection & resident bar
    /// Enable periodic OLED anti-burn-in pixel shifting (`false`).
    pub oled_pixel_shift: bool,
    /// Hide the island surface from screen recordings/screenshots (`WDA_EXCLUDEFROMCAPTURE`, `false`).
    pub exclude_from_capture: bool,
    /// Show the animated vector Nano Pet expression on the left of the compact island (`true`).
    #[serde(default = "default_true")]
    pub show_resident_pet: bool,
    /// Show the compact resident clock capsule (`true`).
    pub show_resident_clock: bool,
    /// Show Chinese lunar date alongside the resident clock (`false`).
    pub show_resident_lunar: bool,
    /// Show the compact resident weather capsule (`true`).
    pub show_resident_weather: bool,
    /// Show the resident music waveform capsule in the compact status bar (`true`).
    #[serde(default = "default_true")]
    pub show_resident_music_wave: bool,
    /// Allow live lyrics to temporarily take over the compact status bar (`false`).
    #[serde(default = "default_false")]
    pub resident_lyric_takeover: bool,
    /// Show the resident AI quota capsule in the compact status bar (`true`).
    #[serde(default = "default_true")]
    pub show_resident_ai: bool,
    /// Show the resident focus timer capsule in the compact status bar (`true`).
    #[serde(default = "default_true")]
    pub show_resident_focus: bool,
    /// Show the resident system performance & network speed capsule (`true`).
    #[serde(default = "default_true")]
    pub show_resident_performance: bool,
    /// Show the resident Bluetooth device battery capsule (`true`).
    #[serde(default = "default_true")]
    pub show_resident_bluetooth: bool,
    /// Show the resident live activity & agent capsule (`true`).
    #[serde(default = "default_true")]
    pub show_resident_live_activity: bool,
    /// Rotate overflowing resident slots every 8 seconds (`true`).
    #[serde(default = "default_true")]
    pub resident_overflow_rotate: bool,
    /// Show the unread IM side-wing capsule beside the island (`true`).
    #[serde(default = "default_true")]
    pub show_im_side_wing: bool,
    // NanoIsland v2/v3 modular page switches (14 dedicated split islands)
    /// Legacy combined switch kept for serde compatibility (`enable_shelf || enable_clipboard`).
    pub enable_shelf_clip: bool,
    /// Enable the dedicated File Drop Shelf island (`__shelf__`, `true`).
    #[serde(default = "default_true")]
    pub enable_shelf: bool,
    /// Enable the dedicated Rich Clipboard island (`__clipboard__`, `true`).
    #[serde(default = "default_true")]
    pub enable_clipboard: bool,
    /// Enable the Mail & OTP extraction module (`__mail__`, `true`).
    pub enable_mail: bool,
    /// Legacy combined switch kept for serde compatibility (`enable_calendar || enable_todos || enable_health`).
    pub enable_daily: bool,
    /// Enable the dedicated Calendar island (`__calendar__`, `true`).
    #[serde(default = "default_true")]
    pub enable_calendar: bool,
    /// Enable the dedicated Todos island (`__todos__`, `true`).
    #[serde(default = "default_true")]
    pub enable_todos: bool,
    /// Enable the dedicated Health Reminder island (`__health__`, `true`).
    #[serde(default = "default_true")]
    pub enable_health: bool,
    /// Legacy combined switch kept for serde compatibility (`enable_ai_quota || enable_ai_agents`).
    pub enable_ai: bool,
    /// Enable the dedicated AI Quota island (`__ai_quota__`, `true`).
    #[serde(default = "default_true")]
    pub enable_ai_quota: bool,
    /// Enable the dedicated AI Coding Agent Board island (`__ai_agents__`, `true`).
    #[serde(default = "default_true")]
    pub enable_ai_agents: bool,
    /// Enable the System Performance & Ports module (`__performance__`, `true`).
    pub enable_performance: bool,
    /// Enable the dedicated Wireless Devices island (`__devices__`, `true`).
    pub enable_devices: bool,
    /// Enable the dedicated Network & Proxy island (`__network__`, `true`).
    #[serde(default = "default_true")]
    pub enable_network: bool,
    /// Enable the dedicated IM Messages island (`__messages__`, `true`).
    pub enable_messages: bool,
    /// Enable the dedicated Privacy Guard island (`__privacy__`, `true`).
    #[serde(default = "default_true")]
    pub enable_privacy: bool,
    /// Data-driven per-card enable map keyed by canonical card/plugin ID (e.g. `"media"`,
    /// `"mail"`, `"ai_quota"`, or custom third-party plugin keys).
    ///
    /// Overrides the legacy boolean toggle fields when an entry is present; missing entries fall
    /// back to legacy booleans for built-in cards and default to `true` for custom plugins.
    /// Deserializes empty when absent in legacy JSON so [`Self::normalize`] migrates legacy
    /// `enable_*` booleans accurately without overwriting explicit `false` values.
    #[serde(default = "BTreeMap::new")]
    pub card_enabled: BTreeMap<String, bool>,
    /// Ordered expanded-panel page keys (deduplicated, non-empty fallback to 14 built-in pages).
    pub page_order: Vec<String>,
    /// Ordered compact-bar resident slot keys (deduplicated, non-empty fallback to 10 slots).
    pub resident_order: Vec<String>,
    // NanoIsland v3 per-island fine-grained options (Media, Mail, Health, IM)
    /// Media source control mode (`0`=All, `1`=Music players only, `2`=NetEase, `3`=QQ, `4`=Kugou, `5`=Soda, `6`=Spotify/Apple).
    #[serde(default)]
    pub media_source_mode: u32,
    /// Expanded lyric active-line font size in pt (`10..=18`, default `12`).
    #[serde(default = "default_media_lyric_font_size")]
    pub media_lyric_font_size: u32,
    /// Lyric timing offset in milliseconds (`-5000..=5000`, default `0`).
    #[serde(default)]
    pub media_lyric_offset_ms: i32,
    /// Enable automatic online lyrics lookup when local `.lrc` is unavailable (`true`).
    #[serde(default = "default_true")]
    pub media_online_lyrics: bool,
    /// Enable quick OTP verification code extraction & highlight card on the Mail island (`true`).
    #[serde(default = "default_true")]
    pub mail_otp_enabled: bool,
    /// Seconds before a mail OTP verification card auto-hides (`30`, `60`, or `300`, default `60`).
    pub mail_otp_auto_hide_secs: u32,
    /// Notify only for incoming mail containing OTP codes (`false`).
    pub mail_otp_only_notify: bool,
    /// Sync mail read/archive actions back to the IMAP/provider server (`false`).
    pub mail_sync_to_server: bool,
    /// Minutes before a calendar event to trigger a daily reminder (`5`, `15`, or `30`, default `15`).
    pub daily_remind_before_mins: u32,
    /// Daily water intake target in ml (`500..=6000`, default `2000`).
    #[serde(default = "default_health_water_goal_ml")]
    pub health_water_goal_ml: u32,
    /// Single-cup water increment in ml (`50..=1000`, default `250`).
    #[serde(default = "default_health_water_cup_ml")]
    pub health_water_cup_ml: u32,
    /// Sedentary reminder interval in minutes (`15..=180`, default `45`).
    #[serde(default = "default_health_sedentary_mins")]
    pub health_sedentary_mins: u32,
    /// Eye-care reminder interval in minutes (`10..=120`, default `20`).
    #[serde(default = "default_health_eye_care_mins")]
    pub health_eye_care_mins: u32,
    /// Show IM message preview text on compact alerts (`false` for privacy).
    pub im_show_preview: bool,
    /// Per-client IM message capture switches.
    #[serde(default = "default_true")]
    pub im_enable_wechat: bool,
    #[serde(default = "default_true")]
    pub im_enable_qq: bool,
    #[serde(default = "default_true")]
    pub im_enable_wecom: bool,
    #[serde(default = "default_true")]
    pub im_enable_feishu: bool,
    #[serde(default = "default_true")]
    pub im_enable_dingtalk: bool,
    /// Low-battery alert threshold percentage for wireless devices (`5..=50`, default `20`).
    pub wireless_low_battery_threshold: u32,
}

fn default_string_list(items: &[&str]) -> Vec<String> {
    items.iter().map(|id| (*id).to_owned()).collect()
}

fn default_card_enabled_map() -> BTreeMap<String, bool> {
    LEGACY_CARD_TOGGLES
        .iter()
        .map(|&(canonical, _)| (canonical.to_owned(), true))
        .collect()
}

impl Default for NanoIslandPreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            style_mode: 1,
            color_scheme: 2,
            shape_style: 1,
            dock_mode: 0,
            horizontal_align: 0,
            scale_percent: 100,
            monitor_policy: 0,
            expand_trigger: 0,
            hover_expand_delay_ms: 220,
            wheel_switch_enabled: false,
            auto_hide: false,
            auto_hide_delay_secs: 5,
            hide_in_fullscreen: true,
            hide_when_maximized: false,
            shield_apps_enabled: false,
            shield_apps: Vec::new(),
            shield_ignored_games: Vec::new(),
            enable_liquid_bridge: true,
            show_media_lyrics: true,
            show_network_speed: true,
            show_system_hud: true,
            mounted_plugins: default_string_list(DEFAULT_ISLAND_MOUNTED_PLUGINS),
            detached_plugins: Vec::new(),
            oled_pixel_shift: false,
            exclude_from_capture: false,
            show_resident_pet: true,
            show_resident_clock: true,
            show_resident_lunar: false,
            show_resident_weather: true,
            show_resident_music_wave: true,
            resident_lyric_takeover: false,
            show_resident_ai: true,
            show_resident_focus: true,
            show_resident_performance: true,
            show_resident_bluetooth: true,
            show_resident_live_activity: true,
            resident_overflow_rotate: true,
            show_im_side_wing: true,
            enable_shelf_clip: true,
            enable_shelf: true,
            enable_clipboard: true,
            enable_mail: true,
            enable_daily: true,
            enable_calendar: true,
            enable_todos: true,
            enable_health: true,
            enable_ai: true,
            enable_ai_quota: true,
            enable_ai_agents: true,
            enable_performance: true,
            enable_devices: true,
            enable_network: true,
            enable_messages: true,
            enable_privacy: true,
            card_enabled: default_card_enabled_map(),
            page_order: default_string_list(DEFAULT_ISLAND_PAGE_ORDER),
            resident_order: default_string_list(DEFAULT_ISLAND_RESIDENT_ORDER),
            media_source_mode: 0,
            media_lyric_font_size: DEFAULT_MEDIA_LYRIC_FONT_SIZE,
            media_lyric_offset_ms: 0,
            media_online_lyrics: true,
            mail_otp_enabled: true,
            mail_otp_auto_hide_secs: DEFAULT_MAIL_OTP_AUTO_HIDE_SECS,
            mail_otp_only_notify: false,
            mail_sync_to_server: false,
            daily_remind_before_mins: DEFAULT_DAILY_REMIND_BEFORE_MINS,
            health_water_goal_ml: 2000,
            health_water_cup_ml: 250,
            health_sedentary_mins: 45,
            health_eye_care_mins: 20,
            im_show_preview: false,
            im_enable_wechat: true,
            im_enable_qq: true,
            im_enable_wecom: true,
            im_enable_feishu: true,
            im_enable_dingtalk: true,
            wireless_low_battery_threshold: DEFAULT_WIRELESS_LOW_BATTERY_THRESHOLD,
        }
    }
}

fn migrate_legacy_page_order(list: &mut Vec<String>) {
    let has_v3_split = list.iter().any(|k| {
        matches!(
            k.trim().to_ascii_lowercase().as_str(),
            "__calendar__"
                | "__todos__"
                | "__health__"
                | "__shelf__"
                | "__clipboard__"
                | "__ai_quota__"
                | "__ai_agents__"
                | "__network__"
                | "__privacy__"
        )
    });
    let mut expanded = Vec::with_capacity(list.len().max(DEFAULT_ISLAND_PAGE_ORDER.len()));
    for item in list.drain(..) {
        let trimmed = item.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "" | "desk_hub" => {}
            "__daily__" => {
                expanded.extend(["__calendar__", "__todos__", "__health__"].map(str::to_owned))
            }
            "__shelf_clip__" => expanded.extend(["__shelf__", "__clipboard__"].map(str::to_owned)),
            "__ai__" => expanded.extend(["__ai_quota__", "__ai_agents__"].map(str::to_owned)),
            "__devices__" => {
                expanded.push("__devices__".to_owned());
                if !has_v3_split {
                    expanded.push("__network__".to_owned());
                }
            }
            "__messages__" => {
                expanded.push("__messages__".to_owned());
                if !has_v3_split {
                    expanded.push("__privacy__".to_owned());
                }
            }
            _ => expanded.push(trimmed.to_owned()),
        }
    }
    *list = expanded;
}

fn ensure_all_builtin_pages_present(list: &mut Vec<String>, max_len: usize) {
    let mut seen: HashSet<String> = list.iter().map(|id| id.to_ascii_lowercase()).collect();
    for &builtin in DEFAULT_ISLAND_PAGE_ORDER {
        if seen.insert(builtin.to_ascii_lowercase()) {
            list.push(builtin.to_owned());
        }
    }
    list.truncate(max_len);
}

fn normalize_order_list(list: &mut Vec<String>, defaults: &[&str], max_len: usize) {
    let mut seen = HashSet::new();
    list.retain_mut(|id| {
        *id = id.trim().to_owned();
        !id.is_empty() && seen.insert(id.to_ascii_lowercase())
    });
    list.truncate(max_len);
    if list.is_empty() {
        *list = defaults.iter().map(|id| (*id).to_owned()).collect();
    }
}

const fn normalize_mail_otp_auto_hide_secs(secs: u32) -> u32 {
    match secs {
        30 | 60 | 300 => secs,
        _ => DEFAULT_MAIL_OTP_AUTO_HIDE_SECS,
    }
}

const fn normalize_daily_remind_before_mins(mins: u32) -> u32 {
    match mins {
        5 | 15 | 30 => mins,
        _ => DEFAULT_DAILY_REMIND_BEFORE_MINS,
    }
}

fn slot_fits_in_work_area(x: i32, y: i32, w: i32, h: i32, rect: [i32; 4]) -> bool {
    let [left, top, right, bottom] = rect;
    if right <= left || bottom <= top {
        return false;
    }
    x >= left
        && y >= top
        && x.saturating_add(w) <= right
        && y.saturating_add(h) <= bottom
}

fn point_in_work_area(x: i32, y: i32, rect: [i32; 4]) -> bool {
    let [left, top, right, bottom] = rect;
    x >= left && x < right && y >= top && y < bottom
}

fn clamp_axis_with_margin(pos: i32, start: i32, end: i32, extent: i32, margin: i32) -> i32 {
    let span = end.saturating_sub(start);
    let min_pos = start.saturating_add(margin);
    let max_pos = end.saturating_sub(margin).saturating_sub(extent);
    if min_pos <= max_pos {
        pos.clamp(min_pos, max_pos)
    } else if span >= extent {
        start.saturating_add((span - extent) / 2)
    } else {
        start
    }
}

impl NanoIslandPreferences {
    /// Clamps numeric/enum preferences into valid ranges, trims and deduplicates plugin lists,
    /// and normalizes each detached widget slot.
    pub fn normalize(&mut self) {
        self.normalize_appearance_and_plugins();
        self.normalize_pages_and_module_options();
        self.migrate_legacy_toggles_into_card_map();
    }

    fn normalize_appearance_and_plugins(&mut self) {
        self.style_mode = if self.style_mode <= MAX_ISLAND_STYLE_MODE {
            self.style_mode
        } else {
            1
        };
        self.color_scheme = self.color_scheme.min(2);
        self.shape_style = self.shape_style.min(1);
        self.dock_mode = match self.dock_mode {
            0 | 1 => 0,
            2 => 2,
            3 => 3,
            _ => 4,
        };
        self.horizontal_align = self.horizontal_align.min(2);
        if self.dock_mode == 4 && self.horizontal_align == 0 {
            self.horizontal_align = 1;
        }
        self.scale_percent = 100;
        self.monitor_policy = self.monitor_policy.min(1);
        self.expand_trigger = self.expand_trigger.min(1);
        self.hover_expand_delay_ms = self
            .hover_expand_delay_ms
            .clamp(MIN_ISLAND_HOVER_EXPAND_DELAY_MS, MAX_ISLAND_HOVER_EXPAND_DELAY_MS);
        self.auto_hide_delay_secs = self
            .auto_hide_delay_secs
            .clamp(MIN_ISLAND_AUTO_HIDE_DELAY_SECS, MAX_ISLAND_AUTO_HIDE_DELAY_SECS);
        crate::island_policy::normalize_shield_exe_list(
            &mut self.shield_apps,
            crate::island_policy::MAX_ISLAND_SHIELD_APPS,
        );
        crate::island_policy::normalize_shield_exe_list(
            &mut self.shield_ignored_games,
            crate::island_policy::MAX_ISLAND_SHIELD_IGNORED_GAMES,
        );

        let mut seen_mounted = HashSet::new();
        self.mounted_plugins.retain_mut(|id| {
            *id = id.trim().to_owned();
            // Strip retired `desk_hub` (duplicate Media Hub island) during migration.
            !id.is_empty()
                && !id.eq_ignore_ascii_case("desk_hub")
                && seen_mounted.insert(id.to_ascii_lowercase())
        });
        self.mounted_plugins.truncate(MAX_ISLAND_MOUNTED_PLUGINS);

        let mut seen_detached = HashSet::new();
        self.detached_plugins.retain_mut(|slot| {
            slot.normalize();
            !slot.widget_id.is_empty()
                && !slot.widget_id.eq_ignore_ascii_case("desk_hub")
                && seen_detached.insert(slot.widget_id.to_ascii_lowercase())
        });
        self.detached_plugins.truncate(MAX_ISLAND_DETACHED_PLUGINS);
    }

    fn normalize_pages_and_module_options(&mut self) {
        migrate_legacy_page_order(&mut self.page_order);
        normalize_order_list(
            &mut self.page_order,
            DEFAULT_ISLAND_PAGE_ORDER,
            MAX_ISLAND_PAGE_ORDER,
        );
        ensure_all_builtin_pages_present(&mut self.page_order, MAX_ISLAND_PAGE_ORDER);
        normalize_order_list(
            &mut self.resident_order,
            DEFAULT_ISLAND_RESIDENT_ORDER,
            MAX_ISLAND_RESIDENT_ORDER,
        );
        self.enable_shelf_clip = self.enable_shelf || self.enable_clipboard;
        self.enable_daily = self.enable_calendar || self.enable_todos || self.enable_health;
        self.enable_ai = self.enable_ai_quota || self.enable_ai_agents;
        self.media_source_mode = self.media_source_mode.min(MAX_MEDIA_SOURCE_MODE);
        self.media_lyric_font_size = self
            .media_lyric_font_size
            .clamp(MIN_MEDIA_LYRIC_FONT_SIZE, MAX_MEDIA_LYRIC_FONT_SIZE);
        self.media_lyric_offset_ms = self
            .media_lyric_offset_ms
            .clamp(MIN_MEDIA_LYRIC_OFFSET_MS, MAX_MEDIA_LYRIC_OFFSET_MS);
        self.health_water_goal_ml = self.health_water_goal_ml.clamp(500, 6000);
        self.health_water_cup_ml = self.health_water_cup_ml.clamp(50, 1000);
        self.health_sedentary_mins = self.health_sedentary_mins.clamp(15, 180);
        self.health_eye_care_mins = self.health_eye_care_mins.clamp(10, 120);
        self.mail_otp_auto_hide_secs =
            normalize_mail_otp_auto_hide_secs(self.mail_otp_auto_hide_secs);
        self.daily_remind_before_mins =
            normalize_daily_remind_before_mins(self.daily_remind_before_mins);
        self.wireless_low_battery_threshold = self.wireless_low_battery_threshold.clamp(
            MIN_WIRELESS_LOW_BATTERY_THRESHOLD,
            MAX_WIRELESS_LOW_BATTERY_THRESHOLD,
        );
    }

    /// Synchronizes legacy derived switches (`enable_shelf_clip`, `enable_daily`, `enable_ai`)
    /// from the 14 independent island switches.
    #[inline]
    pub fn sync_derived_switches(&mut self) {
        self.enable_shelf_clip = self.enable_shelf || self.enable_clipboard;
        self.enable_daily = self.enable_calendar || self.enable_todos || self.enable_health;
        self.enable_ai = self.enable_ai_quota || self.enable_ai_agents;
    }

    /// Returns whether the island card identified by `card_id` is enabled.
    ///
    /// Lookup order:
    /// 1. Explicit entry in [`Self::card_enabled`] (checking both the trimmed raw ID and its
    ///    canonical built-in key, such as `"__mail__"` -> `"mail"` or `"media_lyrics"` -> `"media"`).
    /// 2. Legacy boolean field fallback for the 14 built-in cards.
    /// 3. Defaults to `true` for unknown custom third-party plugin IDs.
    #[must_use]
    pub fn is_card_enabled(&self, card_id: &str) -> bool {
        let trimmed = card_id.trim();
        if let Some(&explicit) = self.card_enabled.get(trimmed) {
            return explicit;
        }
        if let Some(canonical) = canonical_builtin_card_id(trimmed) {
            if let Some(&explicit) = self.card_enabled.get(canonical) {
                return explicit;
            }
            return self.legacy_toggle_for_canonical(canonical).unwrap_or(true);
        }
        true
    }

    /// Sets the enabled state of `card_id`, writing into [`Self::card_enabled`] and synchronizing
    /// the corresponding legacy boolean switch (plus derived legacy group switches) for built-in
    /// cards.
    pub fn set_card_enabled(&mut self, card_id: &str, enabled: bool) {
        let trimmed = card_id.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(canonical) = canonical_builtin_card_id(trimmed) {
            if trimmed != canonical {
                self.card_enabled.remove(trimmed);
            }
            self.card_enabled.insert(canonical.to_owned(), enabled);
            self.set_legacy_toggle_for_canonical(canonical, enabled);
            self.sync_derived_switches();
        } else {
            self.card_enabled.insert(trimmed.to_owned(), enabled);
        }
    }

    /// Migrates all legacy boolean toggle fields into [`Self::card_enabled`], preserving any
    /// explicit overrides already recorded in [`Self::card_enabled`] and reconciling legacy
    /// boolean fields to match explicit overrides.
    pub fn migrate_legacy_toggles_into_card_map(&mut self) {
        let existing = std::mem::take(&mut self.card_enabled);
        for (raw_key, enabled) in existing {
            let trimmed = raw_key.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(canonical) = canonical_builtin_card_id(trimmed) {
                // Prefer already-canonical key if both alias and canonical were present.
                if trimmed == canonical {
                    self.card_enabled.insert(canonical.to_owned(), enabled);
                } else {
                    self.card_enabled
                        .entry(canonical.to_owned())
                        .or_insert(enabled);
                }
            } else {
                self.card_enabled.insert(trimmed.to_owned(), enabled);
            }
        }

        for &(canonical, getter) in LEGACY_CARD_TOGGLES {
            if let Some(&explicit) = self.card_enabled.get(canonical) {
                self.set_legacy_toggle_for_canonical(canonical, explicit);
            } else {
                self.card_enabled
                    .insert(canonical.to_owned(), getter(self));
            }
        }
        self.sync_derived_switches();
    }

    fn legacy_toggle_for_canonical(&self, canonical: &str) -> Option<bool> {
        match canonical {
            "media" => Some(self.show_media_lyrics),
            "calendar" => Some(self.enable_calendar),
            "todos" => Some(self.enable_todos),
            "health" => Some(self.enable_health),
            "shelf" => Some(self.enable_shelf),
            "clipboard" => Some(self.enable_clipboard),
            "mail" => Some(self.enable_mail),
            "ai_quota" => Some(self.enable_ai_quota),
            "ai_agents" => Some(self.enable_ai_agents),
            "performance" => Some(self.enable_performance),
            "devices" => Some(self.enable_devices),
            "network" => Some(self.enable_network),
            "messages" => Some(self.enable_messages),
            "privacy" => Some(self.enable_privacy),
            _ => None,
        }
    }

    fn set_legacy_toggle_for_canonical(&mut self, canonical: &str, enabled: bool) {
        match canonical {
            "media" => self.show_media_lyrics = enabled,
            "calendar" => self.enable_calendar = enabled,
            "todos" => self.enable_todos = enabled,
            "health" => self.enable_health = enabled,
            "shelf" => self.enable_shelf = enabled,
            "clipboard" => self.enable_clipboard = enabled,
            "mail" => self.enable_mail = enabled,
            "ai_quota" => self.enable_ai_quota = enabled,
            "ai_agents" => self.enable_ai_agents = enabled,
            "performance" => self.enable_performance = enabled,
            "devices" => self.enable_devices = enabled,
            "network" => self.enable_network = enabled,
            "messages" => self.enable_messages = enabled,
            "privacy" => self.enable_privacy = enabled,
            _ => {}
        }
    }

    /// Ensures every detached slot lies inside a visible monitor work area (`[left, top, right, bottom]`).
    ///
    /// Any slot whose monitor was disconnected or whose coordinates fall out-of-bounds is clamped
    /// back into its matching monitor (or primary index `0`) with a `16 DIP` edge margin and its
    /// `monitor_id` is updated. Returns `true` if any slot moved or changed monitor assignment.
    pub fn clamp_detached_slots_to_work_areas(
        &mut self,
        work_areas_dip: &[(String, [i32; 4])],
        slot_w_dip: i32,
        slot_h_dip: i32,
    ) -> bool {
        let Some(primary) = work_areas_dip
            .iter()
            .find(|(_, [l, t, r, b])| r > l && b > t)
        else {
            return false;
        };

        let slot_w = slot_w_dip.max(0);
        let slot_h = slot_h_dip.max(0);
        let mut any_moved = false;

        for slot in &mut self.detached_plugins {
            let fitting = work_areas_dip
                .iter()
                .find(|(id, rect)| {
                    !slot.monitor_id.is_empty()
                        && id.eq_ignore_ascii_case(&slot.monitor_id)
                        && slot_fits_in_work_area(slot.x_dip, slot.y_dip, slot_w, slot_h, *rect)
                })
                .or_else(|| {
                    work_areas_dip.iter().find(|(_, rect)| {
                        slot_fits_in_work_area(slot.x_dip, slot.y_dip, slot_w, slot_h, *rect)
                    })
                });

            if let Some((matched_id, _)) = fitting {
                if slot.monitor_id != *matched_id {
                    slot.monitor_id = matched_id.clone();
                    any_moved = true;
                }
                continue;
            }

            let target = work_areas_dip
                .iter()
                .find(|(id, [l, t, r, b])| {
                    r > l
                        && b > t
                        && !slot.monitor_id.is_empty()
                        && id.eq_ignore_ascii_case(&slot.monitor_id)
                })
                .or_else(|| {
                    work_areas_dip.iter().find(|(_, rect)| {
                        rect[2] > rect[0]
                            && rect[3] > rect[1]
                            && point_in_work_area(slot.x_dip, slot.y_dip, *rect)
                    })
                })
                .unwrap_or(primary);

            let (target_id, [left, top, right, bottom]) = target;
            let new_x = clamp_axis_with_margin(
                slot.x_dip,
                *left,
                *right,
                slot_w,
                DETACHED_SLOT_EDGE_MARGIN_DIP,
            );
            let new_y = clamp_axis_with_margin(
                slot.y_dip,
                *top,
                *bottom,
                slot_h,
                DETACHED_SLOT_EDGE_MARGIN_DIP,
            );
            if new_x != slot.x_dip || new_y != slot.y_dip || slot.monitor_id != *target_id {
                slot.x_dip = new_x;
                slot.y_dip = new_y;
                slot.monitor_id = target_id.clone();
                any_moved = true;
            }
        }

        any_moved
    }
}
