//! Persistent preferences for the built-in NanoIsland dynamic top-bar & desktop-widget suite.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Default built-in plugin identifiers mounted on NanoIsland.
pub const DEFAULT_ISLAND_MOUNTED_PLUGINS: &[&str] = &[
    "desk_hub",
    "focus_pomodoro",
    "weather_air",
];

/// Default ordered 8 built-in NanoIsland v2 page keys.
pub const DEFAULT_ISLAND_PAGE_ORDER: &[&str] = &[
    "__media__",
    "__daily__",
    "__shelf_clip__",
    "__mail__",
    "__ai__",
    "__performance__",
    "__devices__",
    "__messages__",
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

/// Maximum visual style preset index (`0`=LiquidGlass, `1`=Classic, `2`=Frosted, `3`=CreamWarm,
/// `4`=FloatingCloud).
pub const MAX_ISLAND_STYLE_MODE: u32 = 4;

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

/// Persistent NanoIsland preferences stored under `Preferences::island`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoIslandPreferences {
    // General & appearance
    /// Master opt-in switch (`false` by default for zero overhead unless enabled).
    pub enabled: bool,
    /// Visual style preset: `0`=LiquidGlass, `1`=Classic, `2`=Frosted, `3`=CreamWarm,
    /// `4`=FloatingCloud (`0..=4`, default `0`).
    pub style_mode: u32,
    /// Color scheme override: `0`=Follow system, `1`=Light, `2`=Dark (`0..=2`, default `0`).
    pub color_scheme: u32,
    /// Shape style: `0`=Floating Capsule, `1`=Edge Notch (`0..=1`, default `0`).
    pub shape_style: u32,
    /// Dock placement mode: `0`=Top menubar fusion, `1`=Below menubar floating,
    /// `2`=Left vertical, `3`=Right vertical, `4`=Bottom dock (`0..=4`, default `0`).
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
    // NanoIsland v2 modular page switches
    /// Enable the File Drop Shelf & Rich Clipboard module (`true`).
    pub enable_shelf_clip: bool,
    /// Enable the Mail & OTP extraction module (`true`).
    pub enable_mail: bool,
    /// Enable the Daily Schedule, Todo & Health module (`true`).
    pub enable_daily: bool,
    /// Enable the AI Quota & Agent Hub module (`true`).
    pub enable_ai: bool,
    /// Enable the System Performance & Ports module (`true`).
    pub enable_performance: bool,
    /// Enable the Bluetooth & Network module (`true`).
    pub enable_devices: bool,
    /// Enable the IM Messages & Privacy Guard module (`true`).
    pub enable_messages: bool,
    /// Ordered expanded-panel page keys (deduplicated, non-empty fallback to 8 built-in pages).
    pub page_order: Vec<String>,
    /// Ordered compact-bar resident slot keys (deduplicated, non-empty fallback to 10 slots).
    pub resident_order: Vec<String>,
    // NanoIsland v2 fine-grained module options
    /// Seconds before a mail OTP verification card auto-hides (`30`, `60`, or `300`, default `60`).
    pub mail_otp_auto_hide_secs: u32,
    /// Notify only for incoming mail containing OTP codes (`false`).
    pub mail_otp_only_notify: bool,
    /// Sync mail read/archive actions back to the IMAP/provider server (`false`).
    pub mail_sync_to_server: bool,
    /// Minutes before a calendar event to trigger a daily reminder (`5`, `15`, or `30`, default `15`).
    pub daily_remind_before_mins: u32,
    /// Show IM message preview text on compact alerts (`false` for privacy).
    pub im_show_preview: bool,
    /// Low-battery alert threshold percentage for wireless devices (`5..=50`, default `20`).
    pub wireless_low_battery_threshold: u32,
    /// Ordered list of enabled fine-grained NanoIsland catalog card IDs (max 64).
    pub enabled_catalog_cards: Vec<String>,
}

impl Default for NanoIslandPreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            style_mode: 0,
            color_scheme: 0,
            shape_style: 0,
            dock_mode: 0,
            horizontal_align: 0,
            scale_percent: 100,
            monitor_policy: 0,
            expand_trigger: 0,
            hover_expand_delay_ms: 220,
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
            enable_mail: true,
            enable_daily: true,
            enable_ai: true,
            enable_performance: true,
            enable_devices: true,
            enable_messages: true,
            page_order: DEFAULT_ISLAND_PAGE_ORDER
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
            resident_order: DEFAULT_ISLAND_RESIDENT_ORDER
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
            mail_otp_auto_hide_secs: DEFAULT_MAIL_OTP_AUTO_HIDE_SECS,
            mail_otp_only_notify: false,
            mail_sync_to_server: false,
            daily_remind_before_mins: DEFAULT_DAILY_REMIND_BEFORE_MINS,
            im_show_preview: false,
            wireless_low_battery_threshold: DEFAULT_WIRELESS_LOW_BATTERY_THRESHOLD,
            enabled_catalog_cards: DEFAULT_ISLAND_CATALOG_CARDS
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
        }
    }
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
        self.style_mode = self.style_mode.min(MAX_ISLAND_STYLE_MODE);
        self.color_scheme = self.color_scheme.min(2);
        self.shape_style = self.shape_style.min(1);
        self.dock_mode = self.dock_mode.min(4);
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
            !id.is_empty() && seen_mounted.insert(id.to_ascii_lowercase())
        });
        self.mounted_plugins.truncate(MAX_ISLAND_MOUNTED_PLUGINS);

        let mut seen_detached = HashSet::new();
        self.detached_plugins.retain_mut(|slot| {
            slot.normalize();
            !slot.widget_id.is_empty() && seen_detached.insert(slot.widget_id.to_ascii_lowercase())
        });
        self.detached_plugins.truncate(MAX_ISLAND_DETACHED_PLUGINS);

        normalize_order_list(
            &mut self.page_order,
            DEFAULT_ISLAND_PAGE_ORDER,
            MAX_ISLAND_PAGE_ORDER,
        );
        normalize_order_list(
            &mut self.resident_order,
            DEFAULT_ISLAND_RESIDENT_ORDER,
            MAX_ISLAND_RESIDENT_ORDER,
        );
        self.mail_otp_auto_hide_secs =
            normalize_mail_otp_auto_hide_secs(self.mail_otp_auto_hide_secs);
        self.daily_remind_before_mins =
            normalize_daily_remind_before_mins(self.daily_remind_before_mins);
        self.wireless_low_battery_threshold = self
            .wireless_low_battery_threshold
            .clamp(MIN_WIRELESS_LOW_BATTERY_THRESHOLD, MAX_WIRELESS_LOW_BATTERY_THRESHOLD);

        let mut seen_catalog = HashSet::new();
        self.enabled_catalog_cards.retain_mut(|id| {
            *id = id.trim().to_owned();
            !id.is_empty() && seen_catalog.insert(id.to_ascii_lowercase())
        });
        self.enabled_catalog_cards.truncate(MAX_ISLAND_CATALOG_CARDS);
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
        assert_eq!((def.style_mode, def.color_scheme, def.shape_style, def.dock_mode, def.horizontal_align), (0, 0, 0, 0, 0));
        assert_eq!((def.scale_percent, def.monitor_policy, def.expand_trigger), (100, 0, 0));
        assert_eq!((def.hover_expand_delay_ms, def.auto_hide_delay_secs), (220, 5));
        assert!(!def.auto_hide && def.hide_in_fullscreen && !def.hide_when_maximized);
        assert!(def.enable_liquid_bridge && def.show_media_lyrics && def.show_network_speed && def.show_system_hud);
        assert!(def.show_resident_clock && !def.show_resident_lunar && def.show_resident_weather);
        assert!(
            def.show_resident_music_wave
                && !def.resident_lyric_takeover
                && def.show_resident_ai
                && def.show_resident_focus
                && def.show_resident_performance
                && def.show_resident_bluetooth
                && def.show_resident_live_activity
                && def.resident_overflow_rotate
                && def.show_im_side_wing
        );
        assert!(def.enable_shelf_clip && def.enable_mail && def.enable_daily && def.enable_ai && def.enable_performance && def.enable_devices && def.enable_messages);
        assert_eq!((def.page_order.len(), def.resident_order.len()), (8, 10));
        assert_eq!((def.mail_otp_auto_hide_secs, def.daily_remind_before_mins, def.wireless_low_battery_threshold), (60, 15, 20));
        assert!(!def.mail_otp_only_notify && !def.mail_sync_to_server && !def.im_show_preview);
        assert_eq!(def.mounted_plugins, vec!["desk_hub", "focus_pomodoro", "weather_air"]);
        assert!(def.detached_plugins.is_empty());

        let empty_json: NanoIslandPreferences = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty_json, def);
        let legacy_prefs: Preferences =
            serde_json::from_str(r#"{"scale":125,"theme":1}"#).expect("legacy prefs without island");
        assert_eq!(legacy_prefs.island, def);

        let mut legacy_v1: NanoIslandPreferences = serde_json::from_str(
            r#"{"enabled":true,"style_mode":2,"dock_mode":1,"scale_percent":130,"mounted_plugins":["desk_hub"]}"#,
        )
        .expect("legacy v1 json without v2 fields");
        assert!(legacy_v1.enabled && legacy_v1.style_mode == 2 && legacy_v1.dock_mode == 1);
        assert_eq!(legacy_v1.scale_percent, 130);
        assert_eq!((&legacy_v1.page_order, &legacy_v1.resident_order), (&def.page_order, &def.resident_order));
        assert_eq!((legacy_v1.mail_otp_auto_hide_secs, legacy_v1.wireless_low_battery_threshold), (60, 20));
        assert!(legacy_v1.enable_shelf_clip && legacy_v1.show_resident_clock);
        assert!(
            legacy_v1.show_resident_music_wave
                && !legacy_v1.resident_lyric_takeover
                && legacy_v1.show_resident_ai
                && legacy_v1.show_resident_focus
                && legacy_v1.show_resident_performance
                && legacy_v1.show_resident_bluetooth
                && legacy_v1.show_resident_live_activity
                && legacy_v1.resident_overflow_rotate
                && legacy_v1.show_im_side_wing
        );
        legacy_v1.normalize();
        assert_eq!(legacy_v1.scale_percent, 100);
    }

    #[test]
    fn serde_round_trip_preserves_custom_v1_and_v2_preferences() {
        let prefs = NanoIslandPreferences {
            enabled: true, style_mode: 4, color_scheme: 2, shape_style: 1, dock_mode: 3,
            horizontal_align: 2, scale_percent: 120, monitor_policy: 1, expand_trigger: 1,
            hover_expand_delay_ms: 450, auto_hide: true, auto_hide_delay_secs: 12,
            hide_in_fullscreen: false, hide_when_maximized: true, enable_liquid_bridge: false,
            show_media_lyrics: false, show_network_speed: false, show_system_hud: false,
            mounted_plugins: vec!["focus_pomodoro".into()],
            detached_plugins: vec![DetachedIslandSlot {
                widget_id: "weather_air".into(), monitor_id: "DISPLAY2".into(),
                x_dip: -400, y_dip: 80, scale_percent: 110, pinned: true,
            }],
            oled_pixel_shift: true, exclude_from_capture: true,
            show_resident_clock: false, show_resident_lunar: true, show_resident_weather: false,
            show_resident_music_wave: false, resident_lyric_takeover: true,
            show_resident_ai: false, show_resident_focus: false,
            show_resident_performance: false, show_resident_bluetooth: false,
            show_resident_live_activity: false, resident_overflow_rotate: false,
            show_im_side_wing: false,
            enable_shelf_clip: false, enable_mail: false, enable_daily: true,
            enable_ai: false, enable_performance: true, enable_devices: false, enable_messages: false,
            page_order: vec!["__ai__".into(), "__mail__".into()],
            resident_order: vec!["clock".into(), "privacy".into()],
            mail_otp_auto_hide_secs: 300, mail_otp_only_notify: true, mail_sync_to_server: true,
            daily_remind_before_mins: 30, im_show_preview: true, wireless_low_battery_threshold: 35,
            enabled_catalog_cards: vec!["basic.music".into(), "ai.dimo".into(), "mail.otp".into()],
        };
        let encoded = serde_json::to_string(&prefs).expect("serialize");
        let decoded: NanoIslandPreferences = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, prefs);
    }

    #[test]
    fn normalize_clamps_ranges_dedups_orders_and_restores_empty_fallbacks() {
        let mut mounted: Vec<String> = (0..20).map(|i| format!("  plugin_{i}  ")).collect();
        mounted.insert(0, "   ".into());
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
            mail_otp_auto_hide_secs: 45, daily_remind_before_mins: 10, wireless_low_battery_threshold: 1,
            ..NanoIslandPreferences::default()
        };
        prefs.normalize();

        assert_eq!((prefs.style_mode, prefs.color_scheme, prefs.shape_style, prefs.dock_mode, prefs.horizontal_align), (4, 2, 1, 4, 2));
        assert_eq!((prefs.scale_percent, prefs.monitor_policy, prefs.expand_trigger), (100, 1, 1));
        assert_eq!((prefs.hover_expand_delay_ms, prefs.auto_hide_delay_secs), (100, 2));
        assert_eq!((prefs.mounted_plugins.len(), prefs.detached_plugins.len()), (MAX_ISLAND_MOUNTED_PLUGINS, MAX_ISLAND_DETACHED_PLUGINS));
        assert_eq!((prefs.detached_plugins[0].scale_percent, prefs.detached_plugins[1].scale_percent), (100, 100));
        assert_eq!(prefs.page_order, vec!["__ai__", "__mail__"]);
        assert_eq!(prefs.resident_order, vec!["clock", "focus"]);
        assert_eq!((prefs.mail_otp_auto_hide_secs, prefs.daily_remind_before_mins, prefs.wireless_low_battery_threshold), (60, 15, 5));

        prefs.page_order = vec!["   ".into()];
        prefs.resident_order.clear();
        prefs.scale_percent = 300;
        prefs.hover_expand_delay_ms = 5000;
        prefs.auto_hide_delay_secs = 999;
        prefs.mail_otp_auto_hide_secs = 30;
        prefs.daily_remind_before_mins = 5;
        prefs.wireless_low_battery_threshold = 95;
        prefs.normalize();
        assert_eq!((prefs.page_order.len(), prefs.resident_order.len()), (DEFAULT_ISLAND_PAGE_ORDER.len(), DEFAULT_ISLAND_RESIDENT_ORDER.len()));
        assert_eq!((prefs.scale_percent, prefs.hover_expand_delay_ms, prefs.auto_hide_delay_secs), (100, 800, 30));
        assert_eq!((prefs.mail_otp_auto_hide_secs, prefs.daily_remind_before_mins, prefs.wireless_low_battery_threshold), (30, 5, 50));
        for valid in 0..=4 {
            prefs.style_mode = valid;
            prefs.normalize();
            assert_eq!(prefs.style_mode, valid);
        }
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
