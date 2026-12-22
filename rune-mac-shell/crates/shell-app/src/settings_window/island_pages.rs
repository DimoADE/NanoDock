//! NanoIsland settings pages (`PAGE_ISLAND_GENERAL = 31`, `PAGE_ISLAND_MODULES = 32`).

use shell_ui::settings_window::{
    Control::{Command, Section, Step, Switch},
    Label::{self, *},
    PAGE_ISLAND_GENERAL, PAGE_ISLAND_MODULES,
};
use shell_win32::{
    MAX_ISLAND_AUTO_HIDE_DELAY_SECS, MAX_ISLAND_HOVER_EXPAND_DELAY_MS, MAX_ISLAND_SCALE_PERCENT,
    MIN_ISLAND_AUTO_HIDE_DELAY_SECS, MIN_ISLAND_HOVER_EXPAND_DELAY_MS, MIN_ISLAND_SCALE_PERCENT,
    NanoIslandPreferences, ShellSettings,
};

use super::{Pages, choices};
use crate::state::ShellRuntime;

const PLUGIN_DESK_HUB: &str = "desk_hub";
const PLUGIN_POMODORO: &str = "focus_pomodoro";
const PLUGIN_WEATHER: &str = "weather_air";
const PLUGIN_SYSTEM_PULSE: &str = "system_pulse";

#[inline]
fn has_mounted_plugin(list: &[String], widget_id: &str) -> bool {
    list.iter().any(|id| id.eq_ignore_ascii_case(widget_id))
}

fn toggle_mounted_plugin(list: &mut Vec<String>, widget_id: &str, enabled: bool) {
    if enabled {
        if !has_mounted_plugin(list, widget_id) {
            list.push(widget_id.to_owned());
        }
    } else {
        list.retain(|id| !id.eq_ignore_ascii_case(widget_id));
    }
}

impl ShellRuntime {
    pub(super) fn island_settings(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let locale = self.locale();
        let choice = choices(locale);
        let island = &cfg.preferences.island;

        pages[PAGE_ISLAND_GENERAL] = vec![
            (IslandSectionGeneral, Section),
            (IslandEnable, Switch(island.enabled)),
            (
                IslandStyleMode,
                choice(
                    (island.style_mode as usize).min(1),
                    &[IslandStyleGlass, IslandStyleObsidian],
                ),
            ),
            (
                IslandDockMode,
                choice(
                    (island.dock_mode as usize).min(4),
                    &[
                        IslandDockMenubarFusion,
                        IslandDockTopFloating,
                        IslandDockLeftVertical,
                        IslandDockRightVertical,
                        IslandDockBottomEdge,
                    ],
                ),
            ),
            (
                IslandHorizontalAlign,
                choice(
                    (island.horizontal_align as usize).min(2),
                    &[IslandAlignCenter, IslandAlignLeft, IslandAlignRight],
                ),
            ),
            (
                IslandScalePercent,
                Step(
                    island
                        .scale_percent
                        .clamp(MIN_ISLAND_SCALE_PERCENT, MAX_ISLAND_SCALE_PERCENT),
                    MIN_ISLAND_SCALE_PERCENT,
                    MAX_ISLAND_SCALE_PERCENT,
                    5,
                ),
            ),
            (
                IslandMonitorPolicy,
                choice(
                    (island.monitor_policy as usize).min(1),
                    &[IslandMonitorPrimary, IslandMonitorFollowCursor],
                ),
            ),
            (IslandSectionInteraction, Section),
            (
                IslandExpandTrigger,
                choice(
                    (island.expand_trigger as usize).min(1),
                    &[IslandExpandHover, IslandExpandClick],
                ),
            ),
            (
                IslandHoverExpandDelayMs,
                Step(
                    island
                        .hover_expand_delay_ms
                        .clamp(MIN_ISLAND_HOVER_EXPAND_DELAY_MS, MAX_ISLAND_HOVER_EXPAND_DELAY_MS),
                    MIN_ISLAND_HOVER_EXPAND_DELAY_MS,
                    MAX_ISLAND_HOVER_EXPAND_DELAY_MS,
                    20,
                ),
            ),
            (IslandAutoHide, Switch(island.auto_hide)),
            (
                IslandAutoHideDelaySecs,
                Step(
                    island
                        .auto_hide_delay_secs
                        .clamp(MIN_ISLAND_AUTO_HIDE_DELAY_SECS, MAX_ISLAND_AUTO_HIDE_DELAY_SECS),
                    MIN_ISLAND_AUTO_HIDE_DELAY_SECS,
                    MAX_ISLAND_AUTO_HIDE_DELAY_SECS,
                    1,
                ),
            ),
            (IslandHideInFullscreen, Switch(island.hide_in_fullscreen)),
            (IslandHideWhenMaximized, Switch(island.hide_when_maximized)),
            (IslandEnableLiquidBridge, Switch(island.enable_liquid_bridge)),
        ];

        pages[PAGE_ISLAND_MODULES] = vec![
            (IslandSectionBuiltin, Section),
            (IslandShowMediaLyrics, Switch(island.show_media_lyrics)),
            (IslandShowNetworkSpeed, Switch(island.show_network_speed)),
            (IslandShowSystemHud, Switch(island.show_system_hud)),
            (IslandSectionPlugins, Section),
            (
                IslandMountedDeskHub,
                Switch(has_mounted_plugin(&island.mounted_plugins, PLUGIN_DESK_HUB)),
            ),
            (
                IslandMountedPomodoro,
                Switch(has_mounted_plugin(&island.mounted_plugins, PLUGIN_POMODORO)),
            ),
            (
                IslandMountedWeather,
                Switch(has_mounted_plugin(&island.mounted_plugins, PLUGIN_WEATHER)),
            ),
            (
                IslandMountedSystemPulse,
                Switch(has_mounted_plugin(&island.mounted_plugins, PLUGIN_SYSTEM_PULSE)),
            ),
            (IslandResetDetached, Command),
            (IslandOpenWorkshop, Command),
        ];
    }
}

/// Applies a numeric/toggle preference change onto [`NanoIslandPreferences`].
pub(crate) fn apply_island_set_value(
    island: &mut NanoIslandPreferences,
    label: Label,
    v: u32,
) -> bool {
    let on = v != 0;
    match label {
        IslandEnable => island.enabled = on,
        IslandStyleMode => island.style_mode = v.min(1),
        IslandDockMode => island.dock_mode = v.min(4),
        IslandHorizontalAlign => island.horizontal_align = v.min(2),
        IslandScalePercent => {
            island.scale_percent = v.clamp(MIN_ISLAND_SCALE_PERCENT, MAX_ISLAND_SCALE_PERCENT);
        }
        IslandMonitorPolicy => island.monitor_policy = v.min(1),
        IslandExpandTrigger => island.expand_trigger = v.min(1),
        IslandHoverExpandDelayMs => {
            island.hover_expand_delay_ms =
                v.clamp(MIN_ISLAND_HOVER_EXPAND_DELAY_MS, MAX_ISLAND_HOVER_EXPAND_DELAY_MS);
        }
        IslandAutoHide => island.auto_hide = on,
        IslandAutoHideDelaySecs => {
            island.auto_hide_delay_secs =
                v.clamp(MIN_ISLAND_AUTO_HIDE_DELAY_SECS, MAX_ISLAND_AUTO_HIDE_DELAY_SECS);
        }
        IslandHideInFullscreen => island.hide_in_fullscreen = on,
        IslandHideWhenMaximized => island.hide_when_maximized = on,
        IslandEnableLiquidBridge => island.enable_liquid_bridge = on,
        IslandShowMediaLyrics => island.show_media_lyrics = on,
        IslandShowNetworkSpeed => island.show_network_speed = on,
        IslandShowSystemHud => island.show_system_hud = on,
        IslandMountedDeskHub => toggle_mounted_plugin(&mut island.mounted_plugins, PLUGIN_DESK_HUB, on),
        IslandMountedPomodoro => {
            toggle_mounted_plugin(&mut island.mounted_plugins, PLUGIN_POMODORO, on);
        }
        IslandMountedWeather => {
            toggle_mounted_plugin(&mut island.mounted_plugins, PLUGIN_WEATHER, on);
        }
        IslandMountedSystemPulse => {
            toggle_mounted_plugin(&mut island.mounted_plugins, PLUGIN_SYSTEM_PULSE, on);
        }
        _ => return false,
    }
    true
}

/// Handles NanoIsland command actions dispatched from Settings.
pub(crate) fn try_handle_island_command(
    rt: &ShellRuntime,
    label: Label,
) -> Option<Result<(), String>> {
    match label {
        IslandResetDetached => {
            rt.recall_all_detached_islands();
            Some(Ok(()))
        }
        _ => None,
    }
}
