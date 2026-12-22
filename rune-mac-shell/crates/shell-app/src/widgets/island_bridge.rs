//! Zero-redundancy bridge exposing live `WidgetTree` evaluation, `CallbackToken` dispatch,
//! and bidirectional `GalleryIslandSettings` <-> `NanoIslandPreferences` persistence sync.

use std::collections::BTreeMap;

use shell_ui::{
    UiLocale,
    popover::gallery_island::GalleryIslandSettings,
};
use shell_widget_ir::{WidgetSize, WidgetTree};
use shell_widgets::{WidgetCommand, WidgetMountSpec};
use shell_win32::NanoIslandPreferences;

use crate::state::ShellRuntime;

use super::controller::DesktopWidgetsController;
use super::layout_store::script_path_for;

/// Dedicated non-colliding instance ID base for NanoIsland mounted plugin slots inside
/// `WidgetRuntimeHandle`.
const ISLAND_INSTANCE_ID_BASE: u64 = 0x4000_0000;

/// Deterministically maps `(widget_id, size)` to a stable `WidgetRuntimeHandle` instance ID
/// outside desktop card (`1..1000`) and accessory (`200..`) ID ranges.
pub(crate) fn island_widget_instance_id(widget_id: &str, size: WidgetSize) -> u64 {
    let mut hash: u64 = 0x9E37_79B9_7F4A_7C15;
    for b in widget_id.bytes() {
        hash = hash.wrapping_mul(0x0100_0000_01B3).wrapping_add(u64::from(b));
    }
    let size_salt: u64 = match size {
        WidgetSize::IslandCompact => 1,
        WidgetSize::IslandExpanded => 2,
        WidgetSize::IslandVertical => 3,
        WidgetSize::IslandDetached => 4,
        _ => 0,
    };
    ISLAND_INSTANCE_ID_BASE | ((hash & 0x0FFF_FFFF) << 4) | size_salt
}

/// Projects persistent [`NanoIslandPreferences`] into declarative [`GalleryIslandSettings`].
#[allow(dead_code)]
pub(crate) fn island_prefs_to_gallery_settings(
    island: &NanoIslandPreferences,
) -> GalleryIslandSettings {
    GalleryIslandSettings {
        enabled: island.enabled,
        shape_style: island.shape_style,
        style_mode: island.style_mode,
        color_scheme: island.color_scheme,
        dock_mode: island.dock_mode,
        horizontal_align: island.horizontal_align,
        scale_percent: island.scale_percent,
        monitor_policy: island.monitor_policy,
        expand_trigger: island.expand_trigger,
        hover_expand_delay_ms: island.hover_expand_delay_ms,
        auto_hide: island.auto_hide,
        auto_hide_delay_secs: island.auto_hide_delay_secs,
        hide_in_fullscreen: island.hide_in_fullscreen,
        hide_when_maximized: island.hide_when_maximized,
        enable_liquid_bridge: island.enable_liquid_bridge,
        show_media_lyrics: island.show_media_lyrics,
        show_network_speed: island.show_network_speed,
        show_system_hud: island.show_system_hud,
        mounted_plugins: island.mounted_plugins.clone(),
        detached_count: island.detached_plugins.len(),
        oled_pixel_shift: island.oled_pixel_shift,
        exclude_from_capture: island.exclude_from_capture,
        show_resident_clock: island.show_resident_clock,
        show_resident_lunar: island.show_resident_lunar,
        show_resident_weather: island.show_resident_weather,
        enable_shelf_clip: island.enable_shelf_clip,
        enable_mail: island.enable_mail,
        enable_daily: island.enable_daily,
        enable_ai: island.enable_ai,
        enable_performance: island.enable_performance,
        enable_devices: island.enable_devices,
        mail_otp_auto_hide_secs: island.mail_otp_auto_hide_secs,
        mail_otp_only_notify: island.mail_otp_only_notify,
        mail_sync_to_server: island.mail_sync_to_server,
        daily_remind_before_mins: island.daily_remind_before_mins,
        im_show_preview: island.im_show_preview,
        wireless_low_battery_threshold: island.wireless_low_battery_threshold,
        enabled_catalog_cards: island.enabled_catalog_cards.clone(),
    }
}

/// Applies edited [`GalleryIslandSettings`] back onto persistent [`NanoIslandPreferences`]
/// and normalizes all numeric/enum invariants.
#[allow(dead_code)]
pub(crate) fn apply_gallery_settings_to_island_prefs(
    island: &mut NanoIslandPreferences,
    next: &GalleryIslandSettings,
) {
    island.enabled = next.enabled;
    island.shape_style = next.shape_style;
    island.style_mode = next.style_mode;
    island.color_scheme = next.color_scheme;
    island.dock_mode = next.dock_mode;
    island.horizontal_align = next.horizontal_align;
    island.scale_percent = next.scale_percent;
    island.monitor_policy = next.monitor_policy;
    island.expand_trigger = next.expand_trigger;
    island.hover_expand_delay_ms = next.hover_expand_delay_ms;
    island.auto_hide = next.auto_hide;
    island.auto_hide_delay_secs = next.auto_hide_delay_secs;
    island.hide_in_fullscreen = next.hide_in_fullscreen;
    island.hide_when_maximized = next.hide_when_maximized;
    island.enable_liquid_bridge = next.enable_liquid_bridge;
    island.show_media_lyrics = next.show_media_lyrics;
    island.show_network_speed = next.show_network_speed;
    island.show_system_hud = next.show_system_hud;
    island.mounted_plugins = next.mounted_plugins.clone();
    island.oled_pixel_shift = next.oled_pixel_shift;
    island.exclude_from_capture = next.exclude_from_capture;
    island.show_resident_clock = next.show_resident_clock;
    island.show_resident_lunar = next.show_resident_lunar;
    island.show_resident_weather = next.show_resident_weather;
    island.enable_shelf_clip = next.enable_shelf_clip;
    island.enable_mail = next.enable_mail;
    island.enable_daily = next.enable_daily;
    island.enable_ai = next.enable_ai;
    island.enable_performance = next.enable_performance;
    island.enable_devices = next.enable_devices;
    island.mail_otp_auto_hide_secs = next.mail_otp_auto_hide_secs;
    island.mail_otp_only_notify = next.mail_otp_only_notify;
    island.mail_sync_to_server = next.mail_sync_to_server;
    island.daily_remind_before_mins = next.daily_remind_before_mins;
    island.im_show_preview = next.im_show_preview;
    island.wireless_low_battery_threshold = next.wireless_low_battery_threshold;
    island.enabled_catalog_cards = next.enabled_catalog_cards.clone();
    island.normalize();
}

/// Persists updated [`GalleryIslandSettings`] atomically and hot-reloads the live NanoIsland
/// controller, capture-exclusion flag, modular v2 hub toggles, and media/network services.
#[allow(dead_code)]
pub(crate) fn apply_gallery_island_update(rt: &ShellRuntime, next: GalleryIslandSettings) {
    let Ok(commit) = rt.commit_settings(|cfg| {
        apply_gallery_settings_to_island_prefs(&mut cfg.preferences.island, &next);
    }) else {
        return;
    };
    if !commit.changed {
        return;
    }
    rt.sync_island_preferences();
    let before = &commit.previous.preferences;
    let after = &commit.saved.preferences;
    if before.island.enabled != after.island.enabled
        || before.island.show_media_lyrics != after.island.show_media_lyrics
        || before.island.show_network_speed != after.island.show_network_speed
        || before.island.enable_performance != after.island.enable_performance
    {
        if let Some(hub) = rt.os_services_hub() {
            hub.set_media_collection(
                after.media || (after.island.enabled && after.island.show_media_lyrics),
            );
        }
        rt.refresh_finder_services();
    }
}

impl DesktopWidgetsController {
    /// Evaluates or retrieves the best available [`WidgetTree`] for NanoIsland plugin `widget_id`
    /// at `size`, reusing any live desktop/accessory tree when compatible and falling back to
    /// sandboxed preview evaluation on demand.
    pub(crate) fn resolve_island_plugin_tree(
        &self,
        widget_id: &str,
        size: WidgetSize,
        locale: UiLocale,
    ) -> Option<WidgetTree> {
        if let Some(live) = self.find_live_tree_for_widget(widget_id, size) {
            return Some(live);
        }
        self.evaluate_preview_tree(widget_id, size, locale)
            .or_else(|| self.find_any_live_tree_for_widget(widget_id))
    }

    /// Ensures `widget_id` is mounted in the shared `WidgetRuntimeHandle` at `size` when the
    /// worker is active, so interactive `CallbackToken` triggers evaluate live state.
    #[allow(dead_code)]
    pub(crate) fn ensure_island_plugin_mounted(&self, widget_id: &str, size: WidgetSize) {
        let Some(handle) = &self.runtime_handle else {
            return;
        };
        let instance_id = island_widget_instance_id(widget_id, size);
        handle.send(WidgetCommand::Mount(WidgetMountSpec {
            instance_id,
            widget_id: widget_id.to_owned(),
            script_path: script_path_for(&self.scripts_dir, widget_id),
            size,
            settings: BTreeMap::new(),
        }));
    }

    fn find_live_tree_for_widget(&self, widget_id: &str, size: WidgetSize) -> Option<WidgetTree> {
        for card in &self.cards {
            if card.size != size {
                continue;
            }
            for entry in &card.entries {
                if entry.widget_id.eq_ignore_ascii_case(widget_id)
                    && let Some(tree) = &entry.tree
                {
                    return Some(tree.clone());
                }
            }
        }
        None
    }

    fn find_any_live_tree_for_widget(&self, widget_id: &str) -> Option<WidgetTree> {
        for card in &self.cards {
            for entry in &card.entries {
                if entry.widget_id.eq_ignore_ascii_case(widget_id)
                    && let Some(tree) = &entry.tree
                {
                    return Some(tree.clone());
                }
            }
        }
        for acc in &self.accessory_items {
            if acc.widget_id.eq_ignore_ascii_case(widget_id)
                && let Some(tree) = &acc.tree
            {
                return Some(tree.clone());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_settings_round_trip_preserves_all_v1_and_v2_fields() {
        let input = GalleryIslandSettings {
            enabled: true,
            shape_style: 1,
            style_mode: 4,
            color_scheme: 2,
            dock_mode: 3,
            horizontal_align: 2,
            scale_percent: 125,
            monitor_policy: 1,
            expand_trigger: 1,
            hover_expand_delay_ms: 420,
            auto_hide: true,
            auto_hide_delay_secs: 14,
            hide_in_fullscreen: false,
            hide_when_maximized: true,
            enable_liquid_bridge: false,
            show_media_lyrics: false,
            show_network_speed: false,
            show_system_hud: false,
            mounted_plugins: vec!["focus_pomodoro".into()],
            detached_count: 0,
            oled_pixel_shift: true,
            exclude_from_capture: true,
            show_resident_clock: false,
            show_resident_lunar: true,
            show_resident_weather: false,
            enable_shelf_clip: false,
            enable_mail: false,
            enable_daily: true,
            enable_ai: false,
            enable_performance: true,
            enable_devices: false,
            mail_otp_auto_hide_secs: 300,
            mail_otp_only_notify: true,
            mail_sync_to_server: true,
            daily_remind_before_mins: 30,
            im_show_preview: true,
            wireless_low_battery_threshold: 35,
            enabled_catalog_cards: vec![
                "basic.music".into(),
                "ai.dimo".into(),
                "mail.otp".into(),
            ],
        };

        let mut prefs = NanoIslandPreferences::default();
        apply_gallery_settings_to_island_prefs(&mut prefs, &input);
        let projected = island_prefs_to_gallery_settings(&prefs);
        assert_eq!(projected, input);
    }
}
