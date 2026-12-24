//! Persistent preferences for the built-in NanoIsland dynamic top-bar & desktop-widget suite.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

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

/// Default ordered 10 compact-bar resident slot keys.
pub const DEFAULT_ISLAND_RESIDENT_ORDER: &[&str] = &[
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

/// Maximum number of catalog card identifiers retained after normalization.
pub const MAX_ISLAND_CATALOG_CARDS: usize = 64;

/// Default enabled NanoIsland catalog card IDs across the 7 component groups.
pub const DEFAULT_ISLAND_CATALOG_CARDS: &[&str] = &[
    "basic.music",
    "basic.pomodoro",
    "basic.calendar",
    "basic.weather",
    "msg.wechat",
    "msg.qq",
    "msg.feishu",
    "sched.calendar",
    "sched.todos",
    "ai.quota",
    "ai.claude",
    "ai.antigravity",
    "ai.dimo",
    "util.shelf",
    "util.clipboard",
    "util.hardware",
    "ctrl.volume",
    "ctrl.brightness",
    "ctrl.bluetooth",
    "ctrl.wifi",
    "mail.otp",
    "mail.qq",
];

/// Edge margin (in DIP) used when clamping detached widget slots back into a monitor work area.
pub const DETACHED_SLOT_EDGE_MARGIN_DIP: i32 = 16;

/// Returns `true` when `id` identifies a built-in NanoIsland page (e.g. `__media__`, `__ai__`,
/// `media`, `network`) rather than an external `.rn` widget plugin.
#[inline]
pub fn is_builtin_island_page_id(id: &str) -> bool {
    let trimmed = id.trim();
    trimmed.starts_with("__")
        || trimmed.eq_ignore_ascii_case("media")
        || trimmed.eq_ignore_ascii_case("network")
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
    /// Hide the island when a foreground window is maximized (`false`).
    pub hide_when_maximized: bool,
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
    /// Legacy fine-grained catalog card IDs (retained for serde backward compatibility).
    pub enabled_catalog_cards: Vec<String>,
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
            enable_liquid_bridge: true,
            show_media_lyrics: true,
            show_network_speed: true,
            show_system_hud: true,
            mounted_plugins: DEFAULT_ISLAND_MOUNTED_PLUGINS
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
            detached_plugins: Vec::new(),
            oled_pixel_shift: false,
            exclude_from_capture: false,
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
            page_order: DEFAULT_ISLAND_PAGE_ORDER
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
            resident_order: DEFAULT_ISLAND_RESIDENT_ORDER
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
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
            enabled_catalog_cards: Vec::new(),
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
        self.scale_percent = 100;
        self.monitor_policy = self.monitor_policy.min(1);
        self.expand_trigger = self.expand_trigger.min(1);
        self.hover_expand_delay_ms = self
            .hover_expand_delay_ms
            .clamp(MIN_ISLAND_HOVER_EXPAND_DELAY_MS, MAX_ISLAND_HOVER_EXPAND_DELAY_MS);
        self.auto_hide_delay_secs = self
            .auto_hide_delay_secs
            .clamp(MIN_ISLAND_AUTO_HIDE_DELAY_SECS, MAX_ISLAND_AUTO_HIDE_DELAY_SECS);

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
        self.wireless_low_battery_threshold = self
            .wireless_low_battery_threshold
            .clamp(MIN_WIRELESS_LOW_BATTERY_THRESHOLD, MAX_WIRELESS_LOW_BATTERY_THRESHOLD);

        // Deprecated legacy catalog card filter is cleared on normalize so the 14 independent
        // island switches are the single source of truth without phantom filtering from old configs.
        self.enabled_catalog_cards.clear();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock_store::Preferences;

    #[test]
    fn defaults_and_legacy_json_without_v2_fields_are_100pct_compatible() {
        let def = NanoIslandPreferences::default();
        assert!(!def.enabled && !def.oled_pixel_shift && !def.exclude_from_capture);
        assert_eq!((def.style_mode, def.color_scheme, def.shape_style, def.dock_mode, def.horizontal_align), (1, 2, 1, 0, 0));
        assert_eq!((def.scale_percent, def.monitor_policy, def.expand_trigger), (100, 0, 0));
        assert_eq!((def.hover_expand_delay_ms, def.auto_hide_delay_secs), (220, 5));
        assert!(def.enable_calendar && def.enable_todos && def.enable_health && def.enable_shelf && def.enable_clipboard);
        assert!(def.enable_ai_quota && def.enable_ai_agents && def.enable_network && def.enable_privacy && def.mail_otp_enabled);
        assert_eq!((def.page_order.len(), def.resident_order.len()), (14, 10));
        assert_eq!((def.media_source_mode, def.media_lyric_font_size, def.media_lyric_offset_ms), (0, 12, 0));
        assert!(def.mounted_plugins.is_empty() && def.detached_plugins.is_empty());

        let empty_json: NanoIslandPreferences = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty_json, def);
        let legacy_prefs: Preferences =
            serde_json::from_str(r#"{"scale":125,"theme":1}"#).expect("legacy prefs without island");
        assert_eq!(legacy_prefs.island, def);

        let mut legacy_v1: NanoIslandPreferences = serde_json::from_str(
            r#"{"enabled":true,"style_mode":2,"dock_mode":1,"scale_percent":130,"mounted_plugins":["desk_hub","focus_pomodoro"],"page_order":["__media__","__daily__","__shelf_clip__","__ai__","__devices__","__messages__"]}"#,
        )
        .expect("legacy v1/v2 json");
        legacy_v1.normalize();
        assert_eq!(legacy_v1.scale_percent, 100);
        assert_eq!(legacy_v1.dock_mode, 0, "legacy TopFloating (1) must normalize to Top (0)");
        assert_eq!(legacy_v1.mounted_plugins, vec!["focus_pomodoro"], "desk_hub must be stripped");
        assert!(legacy_v1.page_order.contains(&"__calendar__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__todos__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__health__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__shelf__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__clipboard__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__ai_quota__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__ai_agents__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__network__".to_owned()));
        assert!(legacy_v1.page_order.contains(&"__privacy__".to_owned()));
    }

    #[test]
    fn serde_round_trip_preserves_custom_v1_and_v2_preferences() {
        let prefs = NanoIslandPreferences {
            enabled: true, style_mode: 2, color_scheme: 1, shape_style: 0, dock_mode: 3,
            horizontal_align: 2, scale_percent: 100, monitor_policy: 1, expand_trigger: 1,
            hover_expand_delay_ms: 450, auto_hide: true, auto_hide_delay_secs: 12,
            hide_in_fullscreen: false, hide_when_maximized: true, enable_liquid_bridge: false,
            show_media_lyrics: false, show_network_speed: false, show_system_hud: false,
            mounted_plugins: vec!["focus_pomodoro".into()],
            detached_plugins: vec![DetachedIslandSlot {
                widget_id: "weather_air".into(), monitor_id: "DISPLAY2".into(),
                x_dip: -400, y_dip: 80, scale_percent: 100, pinned: true,
            }],
            oled_pixel_shift: true, exclude_from_capture: true,
            show_resident_clock: false, show_resident_lunar: true, show_resident_weather: false,
            enable_shelf: false, enable_clipboard: true, enable_mail: false,
            enable_calendar: true, enable_todos: false, enable_health: true,
            enable_ai_quota: false, enable_ai_agents: true, enable_performance: true,
            enable_devices: false, enable_network: true, enable_messages: false, enable_privacy: true,
            page_order: vec!["__ai_quota__".into(), "__mail__".into()],
            resident_order: vec!["clock".into(), "privacy".into()],
            media_source_mode: 2, media_lyric_font_size: 15, media_lyric_offset_ms: -400,
            media_online_lyrics: false, mail_otp_enabled: false,
            mail_otp_auto_hide_secs: 300, mail_otp_only_notify: true, mail_sync_to_server: true,
            daily_remind_before_mins: 30, health_water_goal_ml: 2500, health_water_cup_ml: 300,
            health_sedentary_mins: 60, health_eye_care_mins: 25,
            im_show_preview: true, im_enable_wechat: true, im_enable_qq: false,
            im_enable_wecom: true, im_enable_feishu: false, im_enable_dingtalk: true,
            wireless_low_battery_threshold: 35,
            ..NanoIslandPreferences::default()
        };
        let encoded = serde_json::to_string(&prefs).expect("serialize");
        let decoded: NanoIslandPreferences = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, prefs);
    }

    #[test]
    fn normalize_clamps_ranges_dedups_orders_and_restores_empty_fallbacks() {
        let mut mounted: Vec<String> = (0..20).map(|i| format!("  plugin_{i}  ")).collect();
        mounted.insert(0, "  desk_hub ".into());
        mounted.insert(2, "PLUGIN_0".into());

        let mut detached: Vec<DetachedIslandSlot> = (0..10)
            .map(|i| DetachedIslandSlot {
                widget_id: format!("  widget_{i} "), monitor_id: " DISPLAY1 ".into(),
                x_dip: 100, y_dip: 100, scale_percent: if i == 0 { 20 } else { 250 }, pinned: i % 2 == 0,
            })
            .collect();
        detached.insert(0, DetachedIslandSlot::default());
        detached.insert(2, DetachedIslandSlot { widget_id: "WIDGET_0".into(), ..Default::default() });

        let mut prefs = NanoIslandPreferences {
            style_mode: 99, color_scheme: 99, shape_style: 99, dock_mode: 9, horizontal_align: 9,
            scale_percent: 40, monitor_policy: 9, expand_trigger: 9, hover_expand_delay_ms: 10,
            auto_hide_delay_secs: 0, mounted_plugins: mounted, detached_plugins: detached,
            page_order: vec![" ".into(), " __ai__ ".into(), "__AI__".into(), "__mail__".into()],
            resident_order: vec!["  ".into(), " clock ".into(), "CLOCK".into(), "focus".into()],
            media_source_mode: 99, media_lyric_font_size: 40, media_lyric_offset_ms: -99999,
            health_water_goal_ml: 10, health_water_cup_ml: 9999,
            mail_otp_auto_hide_secs: 45, daily_remind_before_mins: 10, wireless_low_battery_threshold: 1,
            enabled_catalog_cards: vec!["basic.music".into(), "ai.quota".into()],
            ..NanoIslandPreferences::default()
        };
        prefs.normalize();

        assert_eq!((prefs.style_mode, prefs.color_scheme, prefs.shape_style, prefs.dock_mode, prefs.horizontal_align), (1, 2, 1, 4, 2));
        assert_eq!((prefs.scale_percent, prefs.monitor_policy, prefs.expand_trigger), (100, 1, 1));
        assert_eq!((prefs.mounted_plugins.len(), prefs.detached_plugins.len()), (MAX_ISLAND_MOUNTED_PLUGINS, MAX_ISLAND_DETACHED_PLUGINS));
        assert!(!prefs.mounted_plugins.iter().any(|id| id == "desk_hub"));
        assert_eq!(prefs.page_order.len(), DEFAULT_ISLAND_PAGE_ORDER.len());
        assert_eq!(&prefs.page_order[..3], &["__ai_quota__", "__ai_agents__", "__mail__"]);
        for &builtin in DEFAULT_ISLAND_PAGE_ORDER {
            assert!(prefs.page_order.iter().any(|id| id == builtin), "missing builtin {builtin}");
        }
        assert!(prefs.enabled_catalog_cards.is_empty(), "deprecated enabled_catalog_cards must be cleared on normalize");
        assert_eq!(prefs.resident_order, vec!["clock", "focus"]);
        assert_eq!((prefs.media_source_mode, prefs.media_lyric_font_size, prefs.media_lyric_offset_ms), (MAX_MEDIA_SOURCE_MODE, MAX_MEDIA_LYRIC_FONT_SIZE, MIN_MEDIA_LYRIC_OFFSET_MS));
        assert_eq!((prefs.health_water_goal_ml, prefs.health_water_cup_ml), (500, 1000));
        assert_eq!((prefs.mail_otp_auto_hide_secs, prefs.daily_remind_before_mins, prefs.wireless_low_battery_threshold), (60, 15, 5));

        prefs.page_order = vec!["   ".into()];
        prefs.resident_order.clear();
        prefs.normalize();
        assert_eq!((prefs.page_order.len(), prefs.resident_order.len()), (DEFAULT_ISLAND_PAGE_ORDER.len(), DEFAULT_ISLAND_RESIDENT_ORDER.len()));
    }

    #[test]
    fn clamp_detached_slots_handles_in_bounds_and_disconnected_monitors() {
        let primary_only = vec![("DISPLAY1".to_owned(), [0, 0, 1920, 1080])];
        let mut prefs = NanoIslandPreferences {
            detached_plugins: vec![
                DetachedIslandSlot { widget_id: "in_bounds".into(), monitor_id: "DISPLAY1".into(), x_dip: 120, y_dip: 90, scale_percent: 100, pinned: true },
                DetachedIslandSlot { widget_id: "disconnected".into(), monitor_id: "DISPLAY2".into(), x_dip: 2400, y_dip: -50, scale_percent: 100, pinned: false },
                DetachedIslandSlot { widget_id: "clipped".into(), monitor_id: "DISPLAY1".into(), x_dip: 1850, y_dip: 1050, scale_percent: 100, pinned: false },
            ],
            ..NanoIslandPreferences::default()
        };
        assert!(!prefs.clamp_detached_slots_to_work_areas(&[], 240, 80));
        assert!(prefs.clamp_detached_slots_to_work_areas(&primary_only, 240, 80));
        assert_eq!((prefs.detached_plugins[0].x_dip, prefs.detached_plugins[0].y_dip), (120, 90));
        assert_eq!(prefs.detached_plugins[1].monitor_id, "DISPLAY1");
        assert_eq!((prefs.detached_plugins[1].x_dip, prefs.detached_plugins[1].y_dip), (1920 - 16 - 240, 16));
        assert_eq!((prefs.detached_plugins[2].x_dip, prefs.detached_plugins[2].y_dip), (1920 - 16 - 240, 1080 - 16 - 80));
        assert!(!prefs.clamp_detached_slots_to_work_areas(&primary_only, 240, 80));
    }
}
