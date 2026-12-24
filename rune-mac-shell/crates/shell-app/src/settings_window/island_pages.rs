//! Settings window pages (`PAGE_ISLAND_GENERAL`, `PAGE_ISLAND_APPEARANCE`,
//! `PAGE_ISLAND_ADVANCED`) and preference mutators for NanoIsland.

use super::{Pages, choices};
use crate::state::ShellRuntime;
use shell_ui::settings_window::{
    Control::{self, *},
    Label::{self, *},
    PAGE_ISLAND_ADVANCED, PAGE_ISLAND_APPEARANCE, PAGE_ISLAND_GENERAL,
};
use shell_win32::{NanoIslandPreferences, ShellSettings};

impl ShellRuntime {
    pub(super) fn island_settings(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let locale = self.locale();
        let choice = choices(locale);
        let isl = &cfg.preferences.island;
        let style_idx = if isl.style_mode <= 2 {
            isl.style_mode as usize
        } else {
            1
        };
        let dock_idx = match isl.dock_mode {
            2 => 1,
            3 => 2,
            4 => 3,
            _ => 0,
        };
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

        // Page 1: 通用 (General)
        let mut general_rows: Vec<(Label, Control)> = vec![
            (IslandOpenWorkshop, Command),
            (Common, Section),
            (IslandEnable, Switch(isl.enabled)),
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
        ];
        if isl.expand_trigger == 0 {
            general_rows.push((
                IslandHoverExpandDelayMs,
                Step(isl.hover_expand_delay_ms.clamp(100, 800), 100, 800, 20),
            ));
        }
        general_rows.push((IslandWheelSwitch, Switch(isl.wheel_switch_enabled)));
        general_rows.push((IslandAutoHide, Switch(isl.auto_hide)));
        if isl.auto_hide {
            general_rows.push((
                IslandAutoHideDelaySecs,
                Step(isl.auto_hide_delay_secs.clamp(2, 30), 2, 30, 1),
            ));
        }
        general_rows.extend([
            (IslandHideInFullscreen, Switch(isl.hide_in_fullscreen)),
            (IslandHideWhenMaximized, Switch(isl.hide_when_maximized)),
        ]);
        pages[PAGE_ISLAND_GENERAL] = general_rows;

        // Page 2: 外观 (Appearance)
        let mut appearance_rows: Vec<(Label, Control)> = vec![
            (IslandOpenWorkshop, Command),
            (IslandSectionGeneral, Section),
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
                    style_idx,
                    &[IslandStyleGlass, IslandStyleObsidian, IslandStyleFrosted],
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
                    dock_idx,
                    &[
                        IslandDockMenubarFusion,
                        IslandDockLeftVertical,
                        IslandDockRightVertical,
                        IslandDockBottomEdge,
                    ],
                ),
            ),
        ];
        if !matches!(isl.dock_mode, 2 | 3) {
            appearance_rows.push((
                IslandHorizontalAlign,
                choice(
                    (isl.horizontal_align as usize).min(2),
                    &[IslandAlignCenter, IslandAlignLeft, IslandAlignRight],
                ),
            ));
        }
        appearance_rows.extend([
            (IslandEnableLiquidBridge, Switch(isl.enable_liquid_bridge)),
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
        ]);
        pages[PAGE_ISLAND_APPEARANCE] = appearance_rows;

        // Page 3: 高级 (Advanced)
        pages[PAGE_ISLAND_ADVANCED] = vec![
            (IslandOpenWorkshop, Command),
            (IslandSectionPrivacyResident, Section),
            (IslandExcludeFromCapture, Switch(isl.exclude_from_capture)),
            (IslandOledPixelShift, Switch(isl.oled_pixel_shift)),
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
        ];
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
        IslandStyleMode => isl.style_mode = v.min(2),
        IslandColorScheme => isl.color_scheme = v.min(2),
        IslandDockMode => {
            isl.dock_mode = match v {
                1 => 2,
                2 => 3,
                3 => 4,
                _ => 0,
            };
        }
        IslandHorizontalAlign => isl.horizontal_align = v.min(2),
        IslandMonitorPolicy => isl.monitor_policy = v.min(1),
        IslandExpandTrigger => isl.expand_trigger = v.min(1),
        IslandHoverExpandDelayMs => isl.hover_expand_delay_ms = v.clamp(100, 800),
        IslandWheelSwitch => isl.wheel_switch_enabled = on,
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
        assert!(apply_island_set_value(&mut isl, IslandShapeStyle, 0));
        assert!(apply_island_set_value(&mut isl, IslandStyleMode, 2));
        assert!(apply_island_set_value(&mut isl, IslandColorScheme, 1));
        assert!(apply_island_set_value(&mut isl, IslandDockMode, 3));
        assert!(apply_island_set_value(&mut isl, IslandHorizontalAlign, 1));
        assert!(!apply_island_set_value(&mut isl, IslandScalePercent, 125));
        assert!(apply_island_set_value(&mut isl, IslandMonitorPolicy, 1));
        assert!(apply_island_set_value(&mut isl, IslandExpandTrigger, 1));
        assert!(apply_island_set_value(&mut isl, IslandHoverExpandDelayMs, 360));
        assert!(apply_island_set_value(&mut isl, IslandWheelSwitch, 1));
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
        assert_eq!(isl.shape_style, 0);
        assert_eq!(isl.style_mode, 2);
        assert_eq!(isl.color_scheme, 1);
        assert_eq!(isl.dock_mode, 4);
        assert_eq!(isl.horizontal_align, 1);
        assert_eq!(isl.scale_percent, 100);
        assert_eq!(isl.monitor_policy, 1);
        assert_eq!(isl.expand_trigger, 1);
        assert_eq!(isl.hover_expand_delay_ms, 360);
        assert!(isl.wheel_switch_enabled);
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

    #[test]
    fn island_defaults_and_dock_style_choice_mappings_match_requirements() {
        let def = NanoIslandPreferences::default();
        assert_eq!(def.shape_style, 1, "default shape must be EdgeNotch (贴边刘海)");
        assert_eq!(def.style_mode, 1, "default material must be Classic (经典)");
        assert_eq!(def.color_scheme, 2, "default polarity must be Dark (暗色)");
        assert_eq!(def.dock_mode, 0, "default dock edge must be Top (顶部)");
        assert!(!def.wheel_switch_enabled, "wheel_switch_enabled must default to false");
        assert!(def.hide_in_fullscreen, "hide_in_fullscreen must default to true");

        // 4 dock mode UI choices: 0=Top(0), 1=Left(2), 2=Right(3), 3=Bottom(4).
        let mut isl = NanoIslandPreferences::default();
        for (ui_idx, expected_pref) in [(0, 0), (1, 2), (2, 3), (3, 4)] {
            assert!(apply_island_set_value(&mut isl, IslandDockMode, ui_idx));
            assert_eq!(isl.dock_mode, expected_pref);
        }
        // Only 3 material styles: 0=LiquidGlass, 1=Classic, 2=Frosted (no CreamWarm / FloatingCloud).
        for (ui_idx, expected_pref) in [(0, 0), (1, 1), (2, 2), (3, 2)] {
            assert!(apply_island_set_value(&mut isl, IslandStyleMode, ui_idx));
            assert_eq!(isl.style_mode, expected_pref);
        }
        assert_eq!(
            IslandOpenWorkshop.text(shell_ui::UiLocale::ZhCn),
            "灵动岛组件编辑"
        );
    }
}
