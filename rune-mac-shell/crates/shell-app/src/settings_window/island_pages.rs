//! Settings window page (`PAGE_ISLAND_GENERAL`) and preference mutators for NanoIsland
//! appearance, docking, interaction, privacy, resident bar, and module policies.

use super::{Pages, choices};
use crate::state::ShellRuntime;
use shell_ui::settings_window::{
    Control::{self, *},
    Label::{self, *},
    PAGE_ISLAND_GENERAL,
};
use shell_win32::{NanoIslandPreferences, ShellSettings};

impl ShellRuntime {
    pub(super) fn island_settings(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let locale = self.locale();
        let choice = choices(locale);
        let isl = &cfg.preferences.island;
        let otp_idx = match isl.mail_otp_auto_hide_secs {
            0..=45 => 0,
            46..=180 => 1,
            _ => 2,
        };
        let remind_idx = match isl.daily_remind_before_mins {
            0..=10 => 0,
            11..=22 => 1,
            _ => 2,
        };

        let mut rows: Vec<(Label, Control)> = vec![
            (IslandSectionGeneral, Section),
            (IslandEnable, Switch(isl.enabled)),
            (
                IslandShapeStyle,
                choice(
                    (isl.shape_style as usize).min(1),
                    &[IslandShapeCapsule, IslandShapeEdgeNotch],
                ),
            ),
            (
                IslandStyleMode,
                choice(
                    (isl.style_mode as usize).min(4),
                    &[
                        IslandStyleGlass,
                        IslandStyleObsidian,
                        IslandStyleFrosted,
                        IslandStyleCreamWarm,
                        IslandStyleFloatingCloud,
                    ],
                ),
            ),
            (
                IslandColorScheme,
                choice(
                    (isl.color_scheme as usize).min(2),
                    &[IslandColorSystem, IslandColorLight, IslandColorDark],
                ),
            ),
            (
                IslandDockMode,
                choice(
                    (isl.dock_mode as usize).min(4),
                    &[
                        IslandDockMenubarFusion,
                        IslandDockTopFloating,
                        IslandDockLeftVertical,
                        IslandDockRightVertical,
                        IslandDockBottomEdge,
                    ],
                ),
            ),
        ];
        if !matches!(isl.dock_mode, 2 | 3) {
            rows.push((
                IslandHorizontalAlign,
                choice(
                    (isl.horizontal_align as usize).min(2),
                    &[IslandAlignCenter, IslandAlignLeft, IslandAlignRight],
                ),
            ));
        }
        rows.extend([
            (
                IslandMonitorPolicy,
                choice(
                    (isl.monitor_policy as usize).min(1),
                    &[IslandMonitorPrimary, IslandMonitorFollowCursor],
                ),
            ),
            (IslandSectionInteraction, Section),
            (
                IslandExpandTrigger,
                choice(
                    (isl.expand_trigger as usize).min(1),
                    &[IslandExpandHover, IslandExpandClick],
                ),
            ),
        ]);
        if isl.expand_trigger == 0 {
            rows.push((
                IslandHoverExpandDelayMs,
                Step(isl.hover_expand_delay_ms.clamp(100, 800), 100, 800, 20),
            ));
        }
        rows.push((IslandAutoHide, Switch(isl.auto_hide)));
        if isl.auto_hide {
            rows.push((
                IslandAutoHideDelaySecs,
                Step(isl.auto_hide_delay_secs.clamp(2, 30), 2, 30, 1),
            ));
        }
        rows.extend([
            (IslandHideInFullscreen, Switch(isl.hide_in_fullscreen)),
            (IslandHideWhenMaximized, Switch(isl.hide_when_maximized)),
            (IslandEnableLiquidBridge, Switch(isl.enable_liquid_bridge)),
            (IslandSectionPrivacyResident, Section),
            (IslandExcludeFromCapture, Switch(isl.exclude_from_capture)),
            (IslandOledPixelShift, Switch(isl.oled_pixel_shift)),
            (IslandSectionResidentBar, Section),
            (IslandShowResidentClock, Switch(isl.show_resident_clock)),
            (IslandShowResidentLunar, Switch(isl.show_resident_lunar)),
            (IslandShowResidentWeather, Switch(isl.show_resident_weather)),
            (
                IslandShowResidentMusicWave,
                Switch(isl.show_resident_music_wave),
            ),
            (
                IslandResidentLyricTakeover,
                Switch(isl.resident_lyric_takeover),
            ),
            (IslandShowResidentAi, Switch(isl.show_resident_ai)),
            (IslandShowResidentFocus, Switch(isl.show_resident_focus)),
            (
                IslandShowResidentPerformance,
                Switch(isl.show_resident_performance),
            ),
            (
                IslandShowResidentBluetooth,
                Switch(isl.show_resident_bluetooth),
            ),
            (
                IslandShowResidentLiveActivity,
                Switch(isl.show_resident_live_activity),
            ),
            (
                IslandResidentOverflowRotate,
                Switch(isl.resident_overflow_rotate),
            ),
            (IslandShowImSideWing, Switch(isl.show_im_side_wing)),
            (IslandSectionModulePolicies, Section),
            (
                IslandMailOtpAutoHideSecs,
                choice(otp_idx, &[IslandOtpHide30s, IslandOtpHide60s, IslandOtpHide300s]),
            ),
            (IslandMailOtpOnlyNotify, Switch(isl.mail_otp_only_notify)),
            (IslandMailSyncToServer, Switch(isl.mail_sync_to_server)),
            (
                IslandDailyRemindBeforeMins,
                choice(remind_idx, &[IslandRemind5m, IslandRemind15m, IslandRemind30m]),
            ),
            (IslandImShowPreview, Switch(isl.im_show_preview)),
            (
                IslandWirelessLowBatteryThreshold,
                Step(isl.wireless_low_battery_threshold.clamp(5, 50), 5, 50, 5),
            ),
            (IslandResetDetached, Command),
            (IslandOpenWorkshop, Command),
        ]);
        pages[PAGE_ISLAND_GENERAL] = rows;
    }
}

pub(crate) fn apply_island_set_value(
    isl: &mut NanoIslandPreferences,
    label: Label,
    v: u32,
) -> bool {
    let on = v != 0;
    match label {
        IslandEnable => isl.enabled = on,
        IslandShapeStyle => isl.shape_style = v.min(1),
        IslandStyleMode => isl.style_mode = v.min(4),
        IslandColorScheme => isl.color_scheme = v.min(2),
        IslandDockMode => isl.dock_mode = v.min(4),
        IslandHorizontalAlign => isl.horizontal_align = v.min(2),
        IslandMonitorPolicy => isl.monitor_policy = v.min(1),
        IslandExpandTrigger => isl.expand_trigger = v.min(1),
        IslandHoverExpandDelayMs => isl.hover_expand_delay_ms = v.clamp(100, 800),
        IslandAutoHide => isl.auto_hide = on,
        IslandAutoHideDelaySecs => isl.auto_hide_delay_secs = v.clamp(2, 30),
        IslandHideInFullscreen => isl.hide_in_fullscreen = on,
        IslandHideWhenMaximized => isl.hide_when_maximized = on,
        IslandEnableLiquidBridge => isl.enable_liquid_bridge = on,
        IslandExcludeFromCapture => isl.exclude_from_capture = on,
        IslandOledPixelShift => isl.oled_pixel_shift = on,
        IslandShowResidentClock => isl.show_resident_clock = on,
        IslandShowResidentLunar => isl.show_resident_lunar = on,
        IslandShowResidentWeather => isl.show_resident_weather = on,
        IslandShowResidentMusicWave => isl.show_resident_music_wave = on,
        IslandResidentLyricTakeover => isl.resident_lyric_takeover = on,
        IslandShowResidentAi => isl.show_resident_ai = on,
        IslandShowResidentFocus => isl.show_resident_focus = on,
        IslandShowResidentPerformance => isl.show_resident_performance = on,
        IslandShowResidentBluetooth => isl.show_resident_bluetooth = on,
        IslandShowResidentLiveActivity => isl.show_resident_live_activity = on,
        IslandResidentOverflowRotate => isl.resident_overflow_rotate = on,
        IslandShowImSideWing => isl.show_im_side_wing = on,
        IslandMailOtpAutoHideSecs => {
            isl.mail_otp_auto_hide_secs = [30, 60, 300][(v as usize).min(2)];
        }
        IslandMailOtpOnlyNotify => isl.mail_otp_only_notify = on,
        IslandMailSyncToServer => isl.mail_sync_to_server = on,
        IslandDailyRemindBeforeMins => {
            isl.daily_remind_before_mins = [5, 15, 30][(v as usize).min(2)];
        }
        IslandImShowPreview => isl.im_show_preview = on,
        IslandWirelessLowBatteryThreshold => {
            isl.wireless_low_battery_threshold = v.clamp(5, 50);
        }
        _ => return false,
    }
    isl.normalize();
    true
}

/// Projects persistent [`NanoIslandPreferences`] into [`GalleryIslandSettings`] without
/// depending on the desktop widgets host module (usable from standalone integration tests).
pub(crate) fn project_island_prefs_to_gallery(
    island: &NanoIslandPreferences,
) -> shell_ui::popover::gallery_island::GalleryIslandSettings {
    shell_ui::popover::gallery_island::GalleryIslandSettings {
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
        enable_shelf_clip: island.enable_shelf_clip,
        enable_mail: island.enable_mail,
        enable_daily: island.enable_daily,
        enable_ai: island.enable_ai,
        enable_performance: island.enable_performance,
        enable_devices: island.enable_devices,
        enable_messages: island.enable_messages,
        mail_otp_auto_hide_secs: island.mail_otp_auto_hide_secs,
        mail_otp_only_notify: island.mail_otp_only_notify,
        mail_sync_to_server: island.mail_sync_to_server,
        daily_remind_before_mins: island.daily_remind_before_mins,
        im_show_preview: island.im_show_preview,
        wireless_low_battery_threshold: island.wireless_low_battery_threshold,
        enabled_catalog_cards: island.enabled_catalog_cards.clone(),
        page_order: island.page_order.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_island_set_value_updates_all_appearance_and_policy_fields() {
        let mut isl = NanoIslandPreferences::default();
        assert!(apply_island_set_value(&mut isl, IslandEnable, 1));
        assert!(apply_island_set_value(&mut isl, IslandShapeStyle, 1));
        assert!(apply_island_set_value(&mut isl, IslandStyleMode, 3));
        assert!(apply_island_set_value(&mut isl, IslandColorScheme, 2));
        assert!(apply_island_set_value(&mut isl, IslandDockMode, 4));
        assert!(apply_island_set_value(&mut isl, IslandHorizontalAlign, 1));
        assert!(!apply_island_set_value(&mut isl, IslandScalePercent, 125));
        assert!(apply_island_set_value(&mut isl, IslandMonitorPolicy, 1));
        assert!(apply_island_set_value(&mut isl, IslandExpandTrigger, 1));
        assert!(apply_island_set_value(&mut isl, IslandHoverExpandDelayMs, 360));
        assert!(apply_island_set_value(&mut isl, IslandAutoHide, 1));
        assert!(apply_island_set_value(&mut isl, IslandAutoHideDelaySecs, 12));
        assert!(apply_island_set_value(&mut isl, IslandHideInFullscreen, 0));
        assert!(apply_island_set_value(&mut isl, IslandHideWhenMaximized, 1));
        assert!(apply_island_set_value(&mut isl, IslandEnableLiquidBridge, 0));
        assert!(apply_island_set_value(&mut isl, IslandExcludeFromCapture, 1));
        assert!(apply_island_set_value(&mut isl, IslandOledPixelShift, 1));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentClock, 0));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentLunar, 1));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentWeather, 0));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentMusicWave, 0));
        assert!(apply_island_set_value(&mut isl, IslandResidentLyricTakeover, 1));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentAi, 0));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentFocus, 0));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentPerformance, 0));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentBluetooth, 0));
        assert!(apply_island_set_value(&mut isl, IslandShowResidentLiveActivity, 0));
        assert!(apply_island_set_value(&mut isl, IslandResidentOverflowRotate, 0));
        assert!(apply_island_set_value(&mut isl, IslandShowImSideWing, 0));
        assert!(apply_island_set_value(&mut isl, IslandMailOtpAutoHideSecs, 2));
        assert!(apply_island_set_value(&mut isl, IslandMailOtpOnlyNotify, 1));
        assert!(apply_island_set_value(&mut isl, IslandMailSyncToServer, 1));
        assert!(apply_island_set_value(&mut isl, IslandDailyRemindBeforeMins, 0));
        assert!(apply_island_set_value(&mut isl, IslandImShowPreview, 1));
        assert!(apply_island_set_value(&mut isl, IslandWirelessLowBatteryThreshold, 35));
        assert!(!apply_island_set_value(&mut isl, General, 1));

        assert!(isl.enabled);
        assert_eq!(isl.shape_style, 1);
        assert_eq!(isl.style_mode, 3);
        assert_eq!(isl.color_scheme, 2);
        assert_eq!(isl.dock_mode, 4);
        assert_eq!(isl.horizontal_align, 1);
        assert_eq!(isl.scale_percent, 100);
        assert_eq!(isl.monitor_policy, 1);
        assert_eq!(isl.expand_trigger, 1);
        assert_eq!(isl.hover_expand_delay_ms, 360);
        assert!(isl.auto_hide);
        assert_eq!(isl.auto_hide_delay_secs, 12);
        assert!(!isl.hide_in_fullscreen);
        assert!(isl.hide_when_maximized);
        assert!(!isl.enable_liquid_bridge);
        assert!(isl.exclude_from_capture);
        assert!(isl.oled_pixel_shift);
        assert!(!isl.show_resident_clock);
        assert!(isl.show_resident_lunar);
        assert!(!isl.show_resident_weather);
        assert!(!isl.show_resident_music_wave);
        assert!(isl.resident_lyric_takeover);
        assert!(!isl.show_resident_ai);
        assert!(!isl.show_resident_focus);
        assert!(!isl.show_resident_performance);
        assert!(!isl.show_resident_bluetooth);
        assert!(!isl.show_resident_live_activity);
        assert!(!isl.resident_overflow_rotate);
        assert!(!isl.show_im_side_wing);
        assert_eq!(isl.mail_otp_auto_hide_secs, 300);
        assert!(isl.mail_otp_only_notify);
        assert!(isl.mail_sync_to_server);
        assert_eq!(isl.daily_remind_before_mins, 5);
        assert!(isl.im_show_preview);
        assert_eq!(isl.wireless_low_battery_threshold, 35);
    }
}
