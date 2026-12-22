//! Persistent preferences for the built-in NanoIsland dynamic top-bar & desktop-widget suite.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Default built-in plugin identifiers mounted on NanoIsland.
pub const DEFAULT_ISLAND_MOUNTED_PLUGINS: &[&str] = &[
    "desk_hub",
    "focus_pomodoro",
    "weather_air",
];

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

/// Edge margin (in DIP) used when clamping detached widget slots back into a monitor work area.
pub const DETACHED_SLOT_EDGE_MARGIN_DIP: i32 = 16;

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
    /// Trims identifiers and clamps `scale_percent` to valid bounds (`80..=140`).
    pub fn normalize(&mut self) {
        self.widget_id = self.widget_id.trim().to_owned();
        self.monitor_id = self.monitor_id.trim().to_owned();
        self.scale_percent = self
            .scale_percent
            .clamp(MIN_ISLAND_SCALE_PERCENT, MAX_ISLAND_SCALE_PERCENT);
    }
}

/// Persistent NanoIsland preferences stored under `Preferences::island`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoIslandPreferences {
    // General & appearance
    /// Master opt-in switch (`false` by default for zero overhead unless enabled).
    pub enabled: bool,
    /// Visual style preset: `0`=Liquid Glass, `1`=Obsidian OLED (`0..=1`, default `0`).
    pub style_mode: u32,
    /// Dock placement mode: `0`=Top menubar fusion, `1`=Below menubar floating,
    /// `2`=Left vertical, `3`=Right vertical, `4`=Bottom dock (`0..=4`, default `0`).
    pub dock_mode: u32,
    /// Horizontal alignment on horizontal edges: `0`=Center, `1`=Left, `2`=Right (`0..=2`, default `0`).
    pub horizontal_align: u32,
    /// Global UI scale percentage (`80..=140`, default `100`).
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
}

impl Default for NanoIslandPreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            style_mode: 0,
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
        }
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
        self.style_mode = self.style_mode.min(1);
        self.dock_mode = self.dock_mode.min(4);
        self.horizontal_align = self.horizontal_align.min(2);
        self.scale_percent = self
            .scale_percent
            .clamp(MIN_ISLAND_SCALE_PERCENT, MAX_ISLAND_SCALE_PERCENT);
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
    fn defaults_and_legacy_json_without_island_match_spec() {
        let def = NanoIslandPreferences::default();
        assert!(!def.enabled);
        assert_eq!((def.style_mode, def.dock_mode, def.horizontal_align), (0, 0, 0));
        assert_eq!((def.scale_percent, def.monitor_policy, def.expand_trigger), (100, 0, 0));
        assert_eq!((def.hover_expand_delay_ms, def.auto_hide_delay_secs), (220, 5));
        assert!(!def.auto_hide && def.hide_in_fullscreen && !def.hide_when_maximized);
        assert!(def.enable_liquid_bridge && def.show_media_lyrics && def.show_network_speed && def.show_system_hud);
        assert_eq!(def.mounted_plugins, vec!["desk_hub", "focus_pomodoro", "weather_air"]);
        assert!(def.detached_plugins.is_empty());

        let legacy_island: NanoIslandPreferences = serde_json::from_str("{}").expect("empty json");
        assert_eq!(legacy_island, def);

        let legacy_prefs: Preferences =
            serde_json::from_str(r#"{"scale":125,"theme":1}"#).expect("legacy prefs without island");
        assert_eq!(legacy_prefs.island, def);
    }

    #[test]
    fn serde_round_trip_preserves_custom_preferences_and_slots() {
        let prefs = NanoIslandPreferences {
            enabled: true,
            style_mode: 1,
            dock_mode: 3,
            horizontal_align: 2,
            scale_percent: 120,
            monitor_policy: 1,
            expand_trigger: 1,
            hover_expand_delay_ms: 450,
            auto_hide: true,
            auto_hide_delay_secs: 12,
            hide_in_fullscreen: false,
            hide_when_maximized: true,
            enable_liquid_bridge: false,
            show_media_lyrics: false,
            show_network_speed: false,
            show_system_hud: false,
            mounted_plugins: vec!["focus_pomodoro".into()],
            detached_plugins: vec![DetachedIslandSlot {
                widget_id: "weather_air".into(),
                monitor_id: "DISPLAY2".into(),
                x_dip: -400,
                y_dip: 80,
                scale_percent: 110,
                pinned: true,
            }],
        };
        let encoded = serde_json::to_string(&prefs).expect("serialize");
        let decoded: NanoIslandPreferences = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, prefs);
    }

    #[test]
    fn normalize_clamps_ranges_dedups_and_caps_plugin_lists() {
        let mut mounted: Vec<String> = (0..20).map(|i| format!("  plugin_{i}  ")).collect();
        mounted.insert(0, "   ".into());
        mounted.insert(2, "PLUGIN_0".into());

        let mut detached: Vec<DetachedIslandSlot> = (0..10)
            .map(|i| DetachedIslandSlot {
                widget_id: format!("  widget_{i} "),
                monitor_id: " DISPLAY1 ".into(),
                x_dip: 100,
                y_dip: 100,
                scale_percent: if i == 0 { 20 } else { 250 },
                pinned: i % 2 == 0,
            })
            .collect();
        detached.insert(0, DetachedIslandSlot::default());
        detached.insert(2, DetachedIslandSlot { widget_id: "WIDGET_0".into(), ..Default::default() });

        let mut prefs = NanoIslandPreferences {
            style_mode: 9,
            dock_mode: 9,
            horizontal_align: 9,
            scale_percent: 40,
            monitor_policy: 9,
            expand_trigger: 9,
            hover_expand_delay_ms: 10,
            auto_hide_delay_secs: 0,
            mounted_plugins: mounted,
            detached_plugins: detached,
            ..NanoIslandPreferences::default()
        };
        prefs.normalize();

        assert_eq!((prefs.style_mode, prefs.dock_mode, prefs.horizontal_align), (1, 4, 2));
        assert_eq!((prefs.scale_percent, prefs.monitor_policy, prefs.expand_trigger), (80, 1, 1));
        assert_eq!((prefs.hover_expand_delay_ms, prefs.auto_hide_delay_secs), (100, 2));
        assert_eq!(prefs.mounted_plugins.len(), MAX_ISLAND_MOUNTED_PLUGINS);
        assert_eq!(prefs.mounted_plugins[0], "plugin_0");
        assert_eq!(prefs.detached_plugins.len(), MAX_ISLAND_DETACHED_PLUGINS);
        assert_eq!(prefs.detached_plugins[0].widget_id, "widget_0");
        assert_eq!(prefs.detached_plugins[0].monitor_id, "DISPLAY1");
        assert_eq!(prefs.detached_plugins[0].scale_percent, 80);
        assert_eq!(prefs.detached_plugins[1].scale_percent, 140);

        prefs.scale_percent = 300;
        prefs.hover_expand_delay_ms = 5000;
        prefs.auto_hide_delay_secs = 999;
        prefs.normalize();
        assert_eq!((prefs.scale_percent, prefs.hover_expand_delay_ms, prefs.auto_hide_delay_secs), (140, 800, 30));
    }

    #[test]
    fn clamp_detached_slots_handles_in_bounds_and_disconnected_monitors() {
        let primary_only = vec![("DISPLAY1".to_owned(), [0, 0, 1920, 1080])];
        let mut prefs = NanoIslandPreferences {
            detached_plugins: vec![
                DetachedIslandSlot {
                    widget_id: "in_bounds".into(),
                    monitor_id: "DISPLAY1".into(),
                    x_dip: 120,
                    y_dip: 90,
                    scale_percent: 100,
                    pinned: true,
                },
                DetachedIslandSlot {
                    widget_id: "disconnected".into(),
                    monitor_id: "DISPLAY2".into(),
                    x_dip: 2400,
                    y_dip: -50,
                    scale_percent: 100,
                    pinned: false,
                },
                DetachedIslandSlot {
                    widget_id: "clipped".into(),
                    monitor_id: "DISPLAY1".into(),
                    x_dip: 1850,
                    y_dip: 1050,
                    scale_percent: 100,
                    pinned: false,
                },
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
