//! Zero-redundancy bridge exposing live `WidgetTree` evaluation, `CallbackToken` dispatch,
//! and bidirectional `GalleryIslandSettings` <-> `NanoIslandPreferences` persistence sync.

use std::collections::{BTreeMap, HashMap};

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

/// Tracks live mounted NanoIsland `.rn` plugin instances and their latest worker-evaluated trees.
#[derive(Default)]
pub(crate) struct IslandPluginMountState {
    pub(crate) mounted_instances: HashMap<u64, (String, WidgetSize)>,
    pub(crate) trees: HashMap<u64, WidgetTree>,
    pub(crate) dirty: bool,
}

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
        scale_percent: 100,
        monitor_policy: island.monitor_policy,
        expand_trigger: island.expand_trigger,
        hover_expand_delay_ms: island.hover_expand_delay_ms,
        wheel_switch_enabled: island.wheel_switch_enabled,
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
        show_resident_music_wave: island.show_resident_music_wave,
        resident_lyric_takeover: island.resident_lyric_takeover,
        show_resident_ai: island.show_resident_ai,
        show_resident_focus: island.show_resident_focus,
        show_resident_performance: island.show_resident_performance,
        show_resident_bluetooth: island.show_resident_bluetooth,
        show_resident_live_activity: island.show_resident_live_activity,
        resident_overflow_rotate: island.resident_overflow_rotate,
        show_im_side_wing: island.show_im_side_wing,
        enable_calendar: island.enable_calendar,
        enable_todos: island.enable_todos,
        enable_health: island.enable_health,
        enable_shelf: island.enable_shelf,
        enable_clipboard: island.enable_clipboard,
        enable_mail: island.enable_mail,
        enable_ai_quota: island.enable_ai_quota,
        enable_ai_agents: island.enable_ai_agents,
        enable_performance: island.enable_performance,
        enable_devices: island.enable_devices,
        enable_network: island.enable_network,
        enable_messages: island.enable_messages,
        enable_privacy: island.enable_privacy,
        enable_shelf_clip: island.enable_shelf_clip,
        enable_daily: island.enable_daily,
        enable_ai: island.enable_ai,
        media_source_mode: island.media_source_mode,
        media_lyric_font_size: island.media_lyric_font_size,
        media_lyric_offset_ms: island.media_lyric_offset_ms,
        media_online_lyrics: island.media_online_lyrics,
        mail_otp_enabled: island.mail_otp_enabled,
        mail_otp_auto_hide_secs: island.mail_otp_auto_hide_secs,
        mail_otp_only_notify: island.mail_otp_only_notify,
        mail_sync_to_server: island.mail_sync_to_server,
        daily_remind_before_mins: island.daily_remind_before_mins,
        health_water_goal_ml: island.health_water_goal_ml,
        health_water_cup_ml: island.health_water_cup_ml,
        health_sedentary_mins: island.health_sedentary_mins,
        health_eye_care_mins: island.health_eye_care_mins,
        im_show_preview: island.im_show_preview,
        im_enable_wechat: island.im_enable_wechat,
        im_enable_qq: island.im_enable_qq,
        im_enable_wecom: island.im_enable_wecom,
        im_enable_feishu: island.im_enable_feishu,
        im_enable_dingtalk: island.im_enable_dingtalk,
        wireless_low_battery_threshold: island.wireless_low_battery_threshold,
        enabled_catalog_cards: Vec::new(),
        page_order: island.page_order.clone(),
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
    island.scale_percent = 100;
    island.monitor_policy = next.monitor_policy;
    island.expand_trigger = next.expand_trigger;
    island.hover_expand_delay_ms = next.hover_expand_delay_ms;
    island.wheel_switch_enabled = next.wheel_switch_enabled;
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
    island.show_resident_music_wave = next.show_resident_music_wave;
    island.resident_lyric_takeover = next.resident_lyric_takeover;
    island.show_resident_ai = next.show_resident_ai;
    island.show_resident_focus = next.show_resident_focus;
    island.show_resident_performance = next.show_resident_performance;
    island.show_resident_bluetooth = next.show_resident_bluetooth;
    island.show_resident_live_activity = next.show_resident_live_activity;
    island.resident_overflow_rotate = next.resident_overflow_rotate;
    island.show_im_side_wing = next.show_im_side_wing;
    island.enable_calendar = next.enable_calendar;
    island.enable_todos = next.enable_todos;
    island.enable_health = next.enable_health;
    island.enable_shelf = next.enable_shelf;
    island.enable_clipboard = next.enable_clipboard;
    island.enable_mail = next.enable_mail;
    island.enable_ai_quota = next.enable_ai_quota;
    island.enable_ai_agents = next.enable_ai_agents;
    island.enable_performance = next.enable_performance;
    island.enable_devices = next.enable_devices;
    island.enable_network = next.enable_network;
    island.enable_messages = next.enable_messages;
    island.enable_privacy = next.enable_privacy;
    island.enable_shelf_clip = next.enable_shelf || next.enable_clipboard;
    island.enable_daily = next.enable_calendar || next.enable_todos || next.enable_health;
    island.enable_ai = next.enable_ai_quota || next.enable_ai_agents;
    island.media_source_mode = next.media_source_mode;
    island.media_lyric_font_size = next.media_lyric_font_size;
    island.media_lyric_offset_ms = next.media_lyric_offset_ms;
    island.media_online_lyrics = next.media_online_lyrics;
    island.mail_otp_enabled = next.mail_otp_enabled;
    island.mail_otp_auto_hide_secs = next.mail_otp_auto_hide_secs;
    island.mail_otp_only_notify = next.mail_otp_only_notify;
    island.mail_sync_to_server = next.mail_sync_to_server;
    island.daily_remind_before_mins = next.daily_remind_before_mins;
    island.health_water_goal_ml = next.health_water_goal_ml;
    island.health_water_cup_ml = next.health_water_cup_ml;
    island.health_sedentary_mins = next.health_sedentary_mins;
    island.health_eye_care_mins = next.health_eye_care_mins;
    island.im_show_preview = next.im_show_preview;
    island.im_enable_wechat = next.im_enable_wechat;
    island.im_enable_qq = next.im_enable_qq;
    island.im_enable_wecom = next.im_enable_wecom;
    island.im_enable_feishu = next.im_enable_feishu;
    island.im_enable_dingtalk = next.im_enable_dingtalk;
    island.wireless_low_battery_threshold = next.wireless_low_battery_threshold;
    island.enabled_catalog_cards.clear();
    island.page_order = next.page_order.clone();
    island.normalize();
}

/// Synchronizes live NanoIsland `.rn` plugin mounts on [`DesktopWidgetsController`] from the
/// latest persisted [`NanoIslandPreferences`] inside `rt`.
pub(crate) fn sync_island_plugin_mounts_for_runtime(rt: &ShellRuntime) {
    let prefs = rt.island_preferences();
    let detached_ids: Vec<String> = prefs
        .detached_plugins
        .iter()
        .map(|slot| slot.widget_id.clone())
        .collect();
    if let Some(ctrl_arc) = super::resolve_widgets_controller(rt)
        && let Ok(mut ctrl) = ctrl_arc.lock()
    {
        ctrl.sync_island_plugin_mounts(prefs.enabled, &prefs.mounted_plugins, &detached_ids);
    }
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
    let before = &commit.previous.preferences;
    let after = &commit.saved.preferences;
    if before.island.enabled != after.island.enabled
        || before.island.mounted_plugins != after.island.mounted_plugins
        || before.island.detached_plugins != after.island.detached_plugins
    {
        sync_island_plugin_mounts_for_runtime(rt);
    }
    rt.sync_island_preferences();
    if before.island.enabled != after.island.enabled
        && let Some(cb) = std::sync::OnceLock::get(&rt.shortcut_reload_cb)
    {
        cb();
    }
    rt.refresh_settings_window();
    if before.island.enabled != after.island.enabled
        || before.island.show_media_lyrics != after.island.show_media_lyrics
        || before.island.show_network_speed != after.island.show_network_speed
        || before.island.enable_performance != after.island.enable_performance
        || before.island.enable_network != after.island.enable_network
    {
        let island_media_after = after.island.enabled && after.island.show_media_lyrics;
        if let Some(hub) = rt.os_services_hub() {
            hub.set_media_collection(after.media || island_media_after);
        }
        if !island_media_after {
            rt.clear_island_media();
        }
        rt.refresh_finder_services();
    }
}

impl DesktopWidgetsController {
    /// Returns and resets whether any mounted NanoIsland plugin tree changed since the last sync.
    pub(crate) fn take_island_plugins_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.island_plugins.dirty, false)
    }

    /// Mounts/unmounts NanoIsland `.rn` plugin instances inside `WidgetRuntimeHandle` to match
    /// current `enabled`, `mounted_plugins`, and `detached_plugins` preferences.
    pub(crate) fn sync_island_plugin_mounts(
        &mut self,
        enabled: bool,
        mounted_plugins: &[String],
        detached_plugins: &[String],
    ) {
        let mut desired: HashMap<u64, (String, WidgetSize)> = HashMap::new();
        if enabled {
            for raw_id in mounted_plugins {
                let widget_id = raw_id.trim();
                if widget_id.is_empty() || shell_win32::is_builtin_island_page_id(widget_id) {
                    continue;
                }
                for size in [
                    WidgetSize::IslandCompact,
                    WidgetSize::IslandExpanded,
                    WidgetSize::IslandVertical,
                ] {
                    desired.insert(
                        island_widget_instance_id(widget_id, size),
                        (widget_id.to_owned(), size),
                    );
                }
            }
            for raw_id in detached_plugins {
                let widget_id = raw_id.trim();
                if widget_id.is_empty() || shell_win32::is_builtin_island_page_id(widget_id) {
                    continue;
                }
                let size = WidgetSize::IslandDetached;
                desired.insert(
                    island_widget_instance_id(widget_id, size),
                    (widget_id.to_owned(), size),
                );
            }
        }

        let removed: Vec<u64> = self
            .island_plugins
            .mounted_instances
            .keys()
            .copied()
            .filter(|id| !desired.contains_key(id))
            .collect();
        let added: Vec<(u64, String, WidgetSize)> = desired
            .iter()
            .filter(|(id, _)| !self.island_plugins.mounted_instances.contains_key(id))
            .map(|(&id, (wid, size))| (id, wid.clone(), *size))
            .collect();

        for id in &removed {
            self.island_plugins.trees.remove(id);
        }
        if let Some(handle) = &self.runtime_handle {
            for id in removed {
                handle.send(WidgetCommand::Unmount(id));
            }
            for (instance_id, widget_id, size) in added {
                handle.send(WidgetCommand::Mount(WidgetMountSpec {
                    instance_id,
                    script_path: script_path_for(&self.scripts_dir, &widget_id),
                    widget_id,
                    size,
                    settings: BTreeMap::new(),
                }));
            }
        }
        self.island_plugins.mounted_instances = desired;
        self.sync_active_worker_instances(self.last_nc_open_for_worker);
    }

    /// Reads current NanoIsland preferences from `runtime` and reconciles mounted plugin slots.
    pub(crate) fn sync_island_plugin_mounts_from_runtime(&mut self, runtime: &ShellRuntime) {
        let prefs = runtime.island_preferences();
        let detached_ids: Vec<String> = prefs
            .detached_plugins
            .iter()
            .map(|slot| slot.widget_id.clone())
            .collect();
        self.sync_island_plugin_mounts(prefs.enabled, &prefs.mounted_plugins, &detached_ids);
    }

    /// Evaluates or retrieves the best available [`WidgetTree`] for NanoIsland plugin `widget_id`
    /// at `size`, preferring the live NanoIsland worker tree first, then reusing any compatible
    /// live desktop/accessory tree, and falling back to sandboxed preview evaluation on demand.
    pub(crate) fn resolve_island_plugin_tree(
        &self,
        widget_id: &str,
        size: WidgetSize,
        locale: UiLocale,
    ) -> Option<WidgetTree> {
        let instance_id = island_widget_instance_id(widget_id, size);
        if let Some(tree) = self.island_plugins.trees.get(&instance_id) {
            return Some(tree.clone());
        }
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
            style_mode: 2,
            color_scheme: 2,
            dock_mode: 3,
            horizontal_align: 2,
            scale_percent: 100,
            monitor_policy: 1,
            expand_trigger: 1,
            hover_expand_delay_ms: 420,
            wheel_switch_enabled: true,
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
            show_resident_music_wave: false,
            resident_lyric_takeover: true,
            show_resident_ai: false,
            show_resident_focus: false,
            show_resident_performance: false,
            show_resident_bluetooth: false,
            show_resident_live_activity: false,
            resident_overflow_rotate: false,
            show_im_side_wing: false,
            enable_calendar: true,
            enable_todos: false,
            enable_health: true,
            enable_shelf: false,
            enable_clipboard: false,
            enable_mail: false,
            enable_ai_quota: false,
            enable_ai_agents: false,
            enable_performance: true,
            enable_devices: false,
            enable_network: true,
            enable_messages: true,
            enable_privacy: false,
            enable_shelf_clip: false,
            enable_daily: true,
            enable_ai: false,
            media_source_mode: 2,
            media_lyric_font_size: 14,
            media_lyric_offset_ms: -500,
            media_online_lyrics: false,
            mail_otp_enabled: false,
            mail_otp_auto_hide_secs: 300,
            mail_otp_only_notify: true,
            mail_sync_to_server: true,
            daily_remind_before_mins: 30,
            health_water_goal_ml: 2500,
            health_water_cup_ml: 300,
            health_sedentary_mins: 60,
            health_eye_care_mins: 25,
            im_show_preview: true,
            im_enable_wechat: true,
            im_enable_qq: false,
            im_enable_wecom: true,
            im_enable_feishu: false,
            im_enable_dingtalk: true,
            wireless_low_battery_threshold: 35,
            enabled_catalog_cards: vec![],
            page_order: vec![
                "__ai_quota__".into(),
                "__ai_agents__".into(),
                "__mail__".into(),
                "__media__".into(),
                "__calendar__".into(),
                "__todos__".into(),
                "__health__".into(),
                "__shelf__".into(),
                "__clipboard__".into(),
                "__performance__".into(),
                "__devices__".into(),
                "__network__".into(),
                "__messages__".into(),
                "__privacy__".into(),
            ],
        };

        let mut prefs = NanoIslandPreferences::default();
        apply_gallery_settings_to_island_prefs(&mut prefs, &input);
        let projected = island_prefs_to_gallery_settings(&prefs);
        assert_eq!(projected, input);
    }

    #[test]
    fn sync_island_plugin_mounts_tracks_active_instances_trees_and_skips_builtins() {
        let mut ctrl = DesktopWidgetsController::new(
            true,
            false,
            [0.0, 0.0, 1440.0, 900.0],
            (0, 0),
            1.0,
            true,
            false,
        );
        ctrl.sync_island_plugin_mounts(
            true,
            &["__media__".into(), "focus_pomodoro".into()],
            &["__ai__".into(), "weather_mini".into()],
        );
        let compact_id = island_widget_instance_id("focus_pomodoro", WidgetSize::IslandCompact);
        let expanded_id = island_widget_instance_id("focus_pomodoro", WidgetSize::IslandExpanded);
        let vertical_id = island_widget_instance_id("focus_pomodoro", WidgetSize::IslandVertical);
        let detached_id = island_widget_instance_id("weather_mini", WidgetSize::IslandDetached);
        assert_eq!(ctrl.island_plugins.mounted_instances.len(), 4);
        assert!(ctrl.island_plugins.mounted_instances.contains_key(&compact_id));
        assert!(ctrl.island_plugins.mounted_instances.contains_key(&expanded_id));
        assert!(ctrl.island_plugins.mounted_instances.contains_key(&vertical_id));
        assert!(ctrl.island_plugins.mounted_instances.contains_key(&detached_id));

        let active = ctrl.compute_active_worker_instances(false);
        assert!(active.contains(&compact_id));
        assert!(active.contains(&detached_id));

        let tree = WidgetTree {
            manifest_id: "focus_pomodoro".into(),
            size: WidgetSize::IslandCompact,
            background: shell_widget_ir::WidgetBackground::SystemGlass,
            root: shell_widget_ir::KeyedWidgetNode::new("root", shell_widget_ir::WidgetNode::Divider),
            next_refresh_secs: 30,
            smart_relevance_score: 0.75,
            skeleton_loading: false,
        };
        let _ = ctrl.diff_worker_update_into_views(
            compact_id,
            None,
            &Some(tree.clone()),
            &shell_widget_ir::WidgetHealthState::Ok { render_us: 120 },
        );
        assert!(ctrl.take_island_plugins_dirty());
        assert!(!ctrl.take_island_plugins_dirty());
        let resolved = ctrl
            .resolve_island_plugin_tree("focus_pomodoro", WidgetSize::IslandCompact, UiLocale::ZhCn)
            .expect("live island tree should resolve first");
        assert_eq!(resolved, tree);

        ctrl.sync_island_plugin_mounts(false, &["focus_pomodoro".into()], &["weather_mini".into()]);
        assert!(ctrl.island_plugins.mounted_instances.is_empty());
        assert!(ctrl.island_plugins.trees.is_empty());
        assert!(!ctrl.compute_active_worker_instances(false).contains(&compact_id));
    }
}
