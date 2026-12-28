//! Settings window pages (`PAGE_ISLAND_GENERAL`, `PAGE_ISLAND_APPEARANCE`,
//! `PAGE_ISLAND_ADVANCED`) and preference mutators for NanoIsland.

use std::path::PathBuf;

use super::{Pages, choices};
use crate::state::ShellRuntime;
use shell_ui::UiLocale;
use shell_ui::settings_window::{
    Control::{self, *},
    Label::{self, *},
    PAGE_ISLAND_ADVANCED, PAGE_ISLAND_APPEARANCE, PAGE_ISLAND_GENERAL,
};
use shell_win32::{DetectedGameApp, IslandDisplayMode, NanoIslandPreferences, ShellSettings};

impl ShellRuntime {
    pub(super) fn island_settings(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let locale = self.locale();
        let isl = &cfg.preferences.island;
        let detected_games = if isl.shield_apps_enabled {
            self.detected_island_games()
        } else {
            Vec::new()
        };
        pages[PAGE_ISLAND_GENERAL] = island_general_page(isl, &detected_games, locale);
        pages[PAGE_ISLAND_APPEARANCE] = island_appearance_page(isl, locale);
        pages[PAGE_ISLAND_ADVANCED] = island_advanced_page(isl, locale);
    }
}

pub(crate) fn island_general_page(
    isl: &NanoIslandPreferences,
    detected_games: &[DetectedGameApp],
    locale: UiLocale,
) -> Vec<(Label, Control)> {
    let choice = choices(locale);
    let display_mode = isl.display_mode();
    let mut rows: Vec<(Label, Control)> = vec![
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
        rows.push((
            IslandHoverExpandDelayMs,
            Step(isl.hover_expand_delay_ms.clamp(100, 800), 100, 800, 20),
        ));
    }
    rows.push((IslandWheelSwitch, Switch(isl.wheel_switch_enabled)));
    rows.push((
        IslandDisplayMode,
        choice(
            display_mode.to_choice_index(),
            &[
                IslandDisplayAutoHide,
                IslandDisplayAlwaysShow,
                IslandDisplayHideInFullscreen,
            ],
        ),
    ));
    if display_mode == IslandDisplayMode::AutoHide {
        rows.push((
            IslandAutoHideDelaySecs,
            Step(isl.auto_hide_delay_secs.clamp(2, 30), 2, 30, 1),
        ));
    }
    rows.push((IslandSectionShieldApps, Section));
    rows.push((IslandShieldAppsEnabled, Switch(isl.shield_apps_enabled)));
    if isl.shield_apps_enabled {
        rows.push((IslandShieldAddApp, Link(Choose.text(locale).into())));
        let mut listed = 0usize;
        for app in &isl.shield_apps {
            rows.push((
                IslandShieldAppEntry,
                ShieldApp {
                    title: app.clone(),
                    subtitle: shield_manual_subtitle(locale).to_owned(),
                    exe_name: app.clone(),
                    auto_detected: false,
                },
            ));
            listed += 1;
        }
        for game in detected_games {
            if isl.is_ignored_shield_game(&game.exe_name) || isl.is_shield_app(&game.exe_name) {
                continue;
            }
            rows.push((
                IslandShieldAppEntry,
                ShieldApp {
                    title: game.display_name.clone(),
                    subtitle: shield_auto_game_subtitle(locale, &game.exe_name),
                    exe_name: game.exe_name.clone(),
                    auto_detected: true,
                },
            ));
            listed += 1;
        }
        if listed == 0 {
            rows.push((
                IslandShieldAutoGameHint,
                Detail(shield_auto_game_empty_hint(locale).to_owned()),
            ));
        }
        if !isl.shield_ignored_games.is_empty() {
            rows.push((IslandShieldRestoreGames, Command));
        }
    }
    rows
}

fn shield_manual_subtitle(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "手动添加的应用",
        UiLocale::ZhTw | UiLocale::ZhHk => "手動新增的應用程式",
        UiLocale::EnUs => "Added by user",
    }
}

fn shield_auto_game_subtitle(locale: UiLocale, exe_name: &str) -> String {
    match locale {
        UiLocale::ZhCn => format!("自动识别的游戏 · {exe_name}"),
        UiLocale::ZhTw | UiLocale::ZhHk => format!("自動識別的遊戲 · {exe_name}"),
        UiLocale::EnUs => format!("Auto-detected game · {exe_name}"),
    }
}

fn shield_auto_game_empty_hint(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "暂未发现已安装游戏，运行游戏时仍会自动识别",
        UiLocale::ZhTw | UiLocale::ZhHk => "暫未發現已安裝遊戲，執行遊戲時仍會自動識別",
        UiLocale::EnUs => "No installed games found; running games are still auto-detected",
    }
}

/// Resolves chosen or dropped `.exe` / `.lnk` paths and adds their executable basenames to
/// `isl.shield_apps`.
pub(crate) fn add_island_shield_paths(isl: &mut NanoIslandPreferences, paths: &[PathBuf]) {
    for path in paths {
        let resolved = if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            shell_win32::resolve_shortcut_target_path(path).unwrap_or_else(|| path.clone())
        } else {
            path.clone()
        };
        if let Some(name) = resolved.file_name().and_then(|n| n.to_str()) {
            isl.add_shield_app(name);
        }
    }
    isl.normalize();
}

fn island_appearance_page(
    isl: &NanoIslandPreferences,
    locale: shell_ui::UiLocale,
) -> Vec<(Label, Control)> {
    let choice = choices(locale);
    let style_idx = if isl.style_mode <= 2 {
        isl.style_mode as usize
    } else {
        1
    };
    let dock_idx = match isl.dock_mode {
        2 => 1,
        3 => 2,
        4 => {
            if isl.horizontal_align == 2 {
                4
            } else {
                3
            }
        }
        _ => 0,
    };
    let mut rows: Vec<(Label, Control)> = vec![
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
                    IslandDockBottomLeft,
                    IslandDockBottomRight,
                ],
            ),
        ),
    ];
    if matches!(isl.dock_mode, 0 | 1) {
        rows.push((
            IslandHorizontalAlign,
            choice(
                (isl.horizontal_align as usize).min(2),
                &[IslandAlignCenter, IslandAlignLeft, IslandAlignRight],
            ),
        ));
    }
    rows.extend([
        (IslandEnableLiquidBridge, Switch(isl.enable_liquid_bridge)),
        (IslandSectionResidentBar, Section),
        (IslandShowResidentPet, Switch(isl.show_resident_pet)),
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
    rows
}

fn island_advanced_page(
    isl: &NanoIslandPreferences,
    locale: shell_ui::UiLocale,
) -> Vec<(Label, Control)> {
    let choice = choices(locale);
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
    vec![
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
    ]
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
        IslandDockMode => match v {
            1 => isl.dock_mode = 2,
            2 => isl.dock_mode = 3,
            3 => {
                isl.dock_mode = 4;
                isl.horizontal_align = 1;
            }
            4 => {
                isl.dock_mode = 4;
                isl.horizontal_align = 2;
            }
            _ => isl.dock_mode = 0,
        },
        IslandHorizontalAlign => isl.horizontal_align = v.min(2),
        IslandMonitorPolicy => isl.monitor_policy = v.min(1),
        IslandExpandTrigger => isl.expand_trigger = v.min(1),
        IslandHoverExpandDelayMs => isl.hover_expand_delay_ms = v.clamp(100, 800),
        IslandWheelSwitch => isl.wheel_switch_enabled = on,
        IslandDisplayMode => isl.set_display_mode(IslandDisplayMode::from_choice_index(v)),
        IslandAutoHideDelaySecs => isl.auto_hide_delay_secs = v.clamp(2, 30),
        IslandShieldAppsEnabled => isl.shield_apps_enabled = on,
        IslandEnableLiquidBridge => isl.enable_liquid_bridge = on,
        IslandExcludeFromCapture => isl.exclude_from_capture = on,
        IslandOledPixelShift => isl.oled_pixel_shift = on,
        IslandShowResidentPet => isl.show_resident_pet = on,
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
        assert!(apply_island_set_value(&mut isl, IslandDisplayMode, 0));
        assert!(apply_island_set_value(&mut isl, IslandAutoHideDelaySecs, 12));
        assert!(apply_island_set_value(&mut isl, IslandShieldAppsEnabled, 1));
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
        assert_eq!(isl.display_mode(), IslandDisplayMode::AutoHide);
        assert!(isl.auto_hide);
        assert_eq!(isl.auto_hide_delay_secs, 12);
        assert!(isl.shield_apps_enabled);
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
        assert_eq!(def.display_mode(), IslandDisplayMode::HideInFullscreen);
        assert!(!def.shield_apps_enabled, "shield_apps_enabled must default to false");

        // Display mode choices map 0=AutoHide, 1=AlwaysShow, 2=HideInFullscreen, and AutoHideDelaySecs
        // only appears under AutoHide.
        let mut general_isl = NanoIslandPreferences::default();
        for (choice_idx, mode, expects_delay) in [
            (0, IslandDisplayMode::AutoHide, true),
            (1, IslandDisplayMode::AlwaysShow, false),
            (2, IslandDisplayMode::HideInFullscreen, false),
        ] {
            assert!(apply_island_set_value(&mut general_isl, IslandDisplayMode, choice_idx));
            assert_eq!(general_isl.display_mode(), mode);
            let rows = island_general_page(&general_isl, &[], UiLocale::ZhCn);
            assert_eq!(
                rows.iter().any(|(l, _)| *l == IslandAutoHideDelaySecs),
                expects_delay
            );
            assert!(!rows.iter().any(|(l, _)| matches!(l, IslandAutoHide | IslandHideInFullscreen | IslandHideWhenMaximized)));
        }

        // Shield list expands only when IslandShieldAppsEnabled is ON, listing user apps + detected games.
        general_isl.shield_apps_enabled = true;
        general_isl.add_shield_app("vlc.exe");
        let games = vec![DetectedGameApp {
            display_name: "Counter-Strike 2".into(),
            exe_name: "cs2.exe".into(),
            source: "Steam",
        }];
        let shield_rows = island_general_page(&general_isl, &games, UiLocale::ZhCn);
        assert!(shield_rows.iter().any(|(l, _)| *l == IslandShieldAddApp));
        assert!(shield_rows.iter().any(|(_, c)| matches!(c, ShieldApp { exe_name, auto_detected: false, .. } if exe_name == "vlc.exe")));
        assert!(shield_rows.iter().any(|(_, c)| matches!(c, ShieldApp { exe_name, auto_detected: true, .. } if exe_name == "cs2.exe")));

        // 5 dock mode UI choices: 0=Top(0), 1=Left(2), 2=Right(3), 3=BottomLeft(4,1), 4=BottomRight(4,2).
        let mut isl = NanoIslandPreferences::default();
        for (ui_idx, expected_pref, expected_align) in [
            (0, 0, None),
            (1, 2, None),
            (2, 3, None),
            (3, 4, Some(1)),
            (4, 4, Some(2)),
        ] {
            assert!(apply_island_set_value(&mut isl, IslandDockMode, ui_idx));
            assert_eq!(isl.dock_mode, expected_pref);
            if let Some(a) = expected_align {
                assert_eq!(isl.horizontal_align, a);
            }
        }
        // Horizontal alignment row appears only for Top docking, not Left/Right/BottomLeft/BottomRight.
        let top_isl = NanoIslandPreferences {
            dock_mode: 0,
            ..NanoIslandPreferences::default()
        };
        assert!(
            island_appearance_page(&top_isl, shell_ui::UiLocale::ZhCn)
                .iter()
                .any(|(l, _)| *l == IslandHorizontalAlign)
        );
        for (mode, align) in [(2, 0), (3, 0), (4, 1), (4, 2)] {
            let side = NanoIslandPreferences {
                dock_mode: mode,
                horizontal_align: align,
                ..NanoIslandPreferences::default()
            };
            assert!(
                !island_appearance_page(&side, shell_ui::UiLocale::ZhCn)
                    .iter()
                    .any(|(l, _)| *l == IslandHorizontalAlign),
                "mode={mode} align={align} should not expose separate horizontal alignment row"
            );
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
