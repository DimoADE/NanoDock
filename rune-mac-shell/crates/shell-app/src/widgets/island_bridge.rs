//! Zero-redundancy bridge exposing live `WidgetTree` evaluation, `CallbackToken` dispatch,
//! and atomic [`NanoIslandPreferences`] persistence sync for Widget Gallery.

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

/// Merges edited [`GalleryIslandSettings`] (SSOT alias of [`NanoIslandPreferences`]) into
/// persistent [`NanoIslandPreferences`] while preserving live detached slots and resident order.
pub(crate) fn merge_gallery_island_prefs(
    island: &mut NanoIslandPreferences,
    next: &GalleryIslandSettings,
) {
    let detached_plugins = std::mem::take(&mut island.detached_plugins);
    let resident_order = std::mem::take(&mut island.resident_order);
    *island = next.clone();
    island.detached_plugins = detached_plugins;
    island.resident_order = resident_order;
    island.sync_derived_switches();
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
pub(crate) fn apply_gallery_island_update(rt: &ShellRuntime, next: GalleryIslandSettings) {
    let Ok(commit) = rt.commit_settings(|cfg| {
        merge_gallery_island_prefs(&mut cfg.preferences.island, &next);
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
        && let Some(cb) = std::sync::OnceLock::get(&rt.hooks.shortcut_reload_cb)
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
            ..NanoIslandPreferences::default()
        };

        let mut prefs = NanoIslandPreferences::default();
        merge_gallery_island_prefs(&mut prefs, &input);
        assert_eq!(prefs, input);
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
