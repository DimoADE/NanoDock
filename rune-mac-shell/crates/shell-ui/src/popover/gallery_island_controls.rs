//! Scrollable macOS grouped configuration cards for the NanoIsland visual studio inside Gallery.
#![forbid(unsafe_code)]

use macos_kit::{
    MacTheme,
    controls::{MacSegmentedControl, MacSlider, MacSwitch},
    icons::MacIcon,
    tokens::sizes::ControlSize,
};
use rune::{Color, El, ScrollFade, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use crate::{
    colors::{island_palette_for_style, popover_card_border},
    island::{IslandDockMode, IslandStyleMode},
    settings_window::Label,
};

use super::gallery_island::GalleryIslandAction;
use super::gallery_window::Gallery;

fn grouped_card(
    key: &'static str,
    header: &'static str,
    rows: Vec<El>,
    dark: bool,
    theme: &MacTheme,
) -> El {
    let palette = theme.palette();
    let mut card = col()
        .key(key)
        .w_full()
        .radius(12.0)
        .continuous_corners()
        .fill(palette.fill_quaternary)
        .border(theme.hairline_dip(), popover_card_border(dark));

    for (idx, item) in rows.into_iter().enumerate() {
        if idx > 0 {
            let line = el()
                .w_full()
                .h(theme.hairline_dip())
                .fill(palette.label_quinary)
                .a11y_hidden();
            card = card.child(el().w_full().px(12.0).child(line));
        }
        card = card.child(item);
    }

    col()
        .w_full()
        .gap(6.0)
        .child(
            text(header)
                .font(TextStyle::new(12.0, 620.0))
                .color(palette.label_secondary)
                .px(4.0),
        )
        .child(card)
}

fn form_inline_row(label: &'static str, trailing: El, theme: &MacTheme) -> El {
    let palette = theme.palette();
    row()
        .w_full()
        .min_h(40.0)
        .px(12.0)
        .py(7.0)
        .gap(12.0)
        .center_y()
        .child(
            text(label)
                .font(TextStyle::new(13.0, 500.0))
                .color(palette.label_primary)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(trailing)
}

fn toggle_row(
    key: &'static str,
    label: &'static str,
    checked: bool,
    theme: &MacTheme,
    on_toggle: impl Fn(&mut Gallery) + 'static,
) -> El {
    let switch = MacSwitch::new(checked)
        .key(key)
        .label(label)
        .hide_label()
        .on_toggle(on_toggle)
        .build(theme);
    form_inline_row(label, switch, theme)
}

fn segmented_row(
    key: &'static str,
    label: &'static str,
    options: &[&str],
    selected: usize,
    theme: &MacTheme,
    on_select: impl Fn(&mut Gallery, usize) + Clone + 'static,
) -> El {
    let idx = selected.min(options.len().saturating_sub(1));
    let seg = MacSegmentedControl::new(options, Some(idx))
        .key(key)
        .label(label)
        .size(ControlSize::Small)
        .on_select(on_select)
        .build(theme);
    form_inline_row(label, seg, theme)
}

#[allow(clippy::too_many_arguments)]
fn slider_row(
    key: &'static str,
    label: &'static str,
    value: u32,
    range: (u32, u32, f32),
    readout: String,
    theme: &MacTheme,
    on_change: impl Fn(&mut Gallery, u32) + 'static,
) -> El {
    let (min, max, step) = range;
    let slider = MacSlider::new(key, value.clamp(min, max) as f32)
        .range(min as f32..=max as f32)
        .step(step)
        .width(164.0)
        .label(label)
        .hide_label()
        .value_text(readout.clone())
        .on_change(move |g: &mut Gallery, v, _| {
            on_change(g, (v.round() as u32).clamp(min, max));
        })
        .build(theme);
    let trailing = row()
        .gap(10.0)
        .center_y()
        .child(
            text(readout)
                .font(TextStyle::new(12.0, 560.0).features("'tnum' 1"))
                .color(theme.palette().label_secondary),
        )
        .child(slider);
    form_inline_row(label, trailing, theme)
}

fn style_mode_row(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let palette = theme.palette();
    let accent = theme.accent_color();
    let selected = s.island_studio.settings.style_mode.min(4);
    let options = [
        (0u32, IslandStyleMode::LiquidGlass, Label::IslandStyleGlass.text(locale)),
        (1, IslandStyleMode::Classic, Label::IslandStyleObsidian.text(locale)),
        (2, IslandStyleMode::Frosted, Label::IslandStyleFrosted.text(locale)),
        (3, IslandStyleMode::CreamWarm, Label::IslandStyleCreamWarm.text(locale)),
        (4, IslandStyleMode::FloatingCloud, Label::IslandStyleFloatingCloud.text(locale)),
    ];

    let mut pills = row().w_full().gaps(6.0, 6.0).flex_wrap().center_y();
    for (idx, mode, lbl) in options {
        let active = selected == idx;
        let skin = island_palette_for_style(s.dark, mode, s.reduced);
        let (bg, hover, ink) = if active {
            (accent, accent.alpha(0.88), Color::WHITE)
        } else {
            (
                palette.label_primary.alpha(0.07),
                palette.label_primary.alpha(0.14),
                palette.label_primary,
            )
        };
        let swatch = el()
            .size(10.0, 10.0)
            .radius(5.0)
            .fill(skin.surface_bg)
            .border(1.0, if active { Color::WHITE.alpha(0.85) } else { skin.surface_border })
            .a11y_hidden();
        pills = pills.child(
            row()
                .key(format!("gallery-island-style-{idx}"))
                .role("radio")
                .label(lbl)
                .h(26.0)
                .px(10.0)
                .gap(6.0)
                .radius(13.0)
                .center()
                .fill(bg)
                .hover(hover)
                .hit()
                .on_press(move |g: &mut Gallery| {
                    g.island_studio.settings.style_mode = idx;
                    g.island_studio.emit_update();
                })
                .child(swatch)
                .child(
                    text(lbl)
                        .font(TextStyle::new(11.5, if active { 600.0 } else { 500.0 }))
                        .color(ink),
                ),
        );
    }

    col()
        .key("gallery-island-style-mode")
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .child(
            text(Label::IslandStyleMode.text(locale))
                .font(TextStyle::new(13.0, 500.0))
                .color(palette.label_primary),
        )
        .child(pills)
}

fn dock_mode_row(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let palette = theme.palette();
    let accent = theme.accent_color();
    let selected = s.island_studio.settings.dock_mode.min(4);
    let options = [
        (0u32, Label::IslandDockMenubarFusion.text(locale)),
        (1, Label::IslandDockTopFloating.text(locale)),
        (2, Label::IslandDockLeftVertical.text(locale)),
        (3, Label::IslandDockRightVertical.text(locale)),
        (4, Label::IslandDockBottomEdge.text(locale)),
    ];

    let mut pills = row().w_full().gaps(6.0, 6.0).flex_wrap().center_y();
    for (idx, lbl) in options {
        let active = selected == idx;
        let (bg, hover, ink) = if active {
            (accent, accent.alpha(0.88), Color::WHITE)
        } else {
            (
                palette.label_primary.alpha(0.07),
                palette.label_primary.alpha(0.14),
                palette.label_primary,
            )
        };
        pills = pills.child(
            row()
                .key(format!("gallery-island-dock-{idx}"))
                .role("radio")
                .label(lbl)
                .h(26.0)
                .px(10.0)
                .radius(13.0)
                .center()
                .fill(bg)
                .hover(hover)
                .hit()
                .on_press(move |g: &mut Gallery| {
                    g.island_studio.settings.dock_mode = idx;
                    g.island_studio.emit_update();
                })
                .child(text(lbl).font(TextStyle::new(11.5, if active { 600.0 } else { 500.0 })).color(ink)),
        );
    }

    col()
        .key("gallery-island-dock-mode-row")
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .child(text(Label::IslandDockMode.text(locale)).font(TextStyle::new(13.0, 500.0)).color(palette.label_primary))
        .child(pills)
}

fn build_general_card(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let cfg = &s.island_studio.settings;
    let shape_opts = [
        Label::IslandShapeCapsule.text(locale),
        Label::IslandShapeEdgeNotch.text(locale),
    ];
    let color_opts = [
        Label::IslandColorSystem.text(locale),
        Label::IslandColorLight.text(locale),
        Label::IslandColorDark.text(locale),
    ];
    let align_opts = [
        Label::IslandAlignCenter.text(locale),
        Label::IslandAlignLeft.text(locale),
        Label::IslandAlignRight.text(locale),
    ];
    let monitor_opts = [
        Label::IslandMonitorPrimary.text(locale),
        Label::IslandMonitorFollowCursor.text(locale),
    ];

    let mut rows = vec![
        toggle_row("gallery-island-enable", Label::IslandEnable.text(locale), cfg.enabled, theme, |g| {
            g.island_studio.settings.enabled = !g.island_studio.settings.enabled;
            g.island_studio.emit_update();
        }),
        segmented_row("gallery-island-shape-style", Label::IslandShapeStyle.text(locale), &shape_opts, cfg.shape_style as usize, theme, |g, idx| {
            g.island_studio.settings.shape_style = idx as u32;
            g.island_studio.emit_update();
        }),
        style_mode_row(s, theme),
        segmented_row("gallery-island-color-scheme", Label::IslandColorScheme.text(locale), &color_opts, cfg.color_scheme.min(2) as usize, theme, |g, idx| {
            g.island_studio.settings.color_scheme = (idx as u32).min(2);
            g.island_studio.emit_update();
        }),
        dock_mode_row(s, theme),
    ];
    if !IslandDockMode::from_pref(cfg.dock_mode).is_vertical() {
        rows.push(segmented_row("gallery-island-align", Label::IslandHorizontalAlign.text(locale), &align_opts, cfg.horizontal_align as usize, theme, |g, idx| {
            g.island_studio.settings.horizontal_align = idx as u32;
            g.island_studio.emit_update();
        }));
    }
    rows.push(slider_row("gallery-island-scale-slider", Label::IslandScalePercent.text(locale), cfg.scale_percent, (80, 140, 5.0), format!("{}%", cfg.scale_percent), theme, |g, next| {
        if g.island_studio.settings.scale_percent != next {
            g.island_studio.settings.scale_percent = next;
            g.island_studio.emit_update();
        }
    }));
    rows.push(segmented_row("gallery-island-monitor-policy", Label::IslandMonitorPolicy.text(locale), &monitor_opts, cfg.monitor_policy as usize, theme, |g, idx| {
        g.island_studio.settings.monitor_policy = idx as u32;
        g.island_studio.emit_update();
    }));

    grouped_card("gallery-island-card-general", Label::IslandSectionGeneral.text(locale), rows, s.dark, theme)
}

fn build_privacy_resident_card(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let cfg = &s.island_studio.settings;
    let rows = vec![
        toggle_row(
            "gallery-island-exclude-capture",
            Label::IslandExcludeFromCapture.text(locale),
            cfg.exclude_from_capture,
            theme,
            |g| {
                g.island_studio.settings.exclude_from_capture =
                    !g.island_studio.settings.exclude_from_capture;
                g.island_studio.emit_update();
            },
        ),
        toggle_row(
            "gallery-island-oled-shift",
            Label::IslandOledPixelShift.text(locale),
            cfg.oled_pixel_shift,
            theme,
            |g| {
                g.island_studio.settings.oled_pixel_shift =
                    !g.island_studio.settings.oled_pixel_shift;
                g.island_studio.emit_update();
            },
        ),
        toggle_row(
            "gallery-island-resident-clock",
            Label::IslandShowResidentClock.text(locale),
            cfg.show_resident_clock,
            theme,
            |g| {
                g.island_studio.settings.show_resident_clock =
                    !g.island_studio.settings.show_resident_clock;
                g.island_studio.emit_update();
            },
        ),
        toggle_row(
            "gallery-island-resident-lunar",
            Label::IslandShowResidentLunar.text(locale),
            cfg.show_resident_lunar,
            theme,
            |g| {
                g.island_studio.settings.show_resident_lunar =
                    !g.island_studio.settings.show_resident_lunar;
                g.island_studio.emit_update();
            },
        ),
        toggle_row(
            "gallery-island-resident-weather",
            Label::IslandShowResidentWeather.text(locale),
            cfg.show_resident_weather,
            theme,
            |g| {
                g.island_studio.settings.show_resident_weather =
                    !g.island_studio.settings.show_resident_weather;
                g.island_studio.emit_update();
            },
        ),
    ];
    grouped_card(
        "gallery-island-card-privacy-resident",
        Label::IslandSectionPrivacyResident.text(locale),
        rows,
        s.dark,
        theme,
    )
}

fn build_v2_modules_card(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let cfg = &s.island_studio.settings;
    let rows = vec![
        toggle_row("gallery-island-mod-shelf", Label::IslandEnableShelfClip.text(locale), cfg.enable_shelf_clip, theme, |g| {
            g.island_studio.settings.enable_shelf_clip = !g.island_studio.settings.enable_shelf_clip;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-mod-mail", Label::IslandEnableMail.text(locale), cfg.enable_mail, theme, |g| {
            g.island_studio.settings.enable_mail = !g.island_studio.settings.enable_mail;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-mod-daily", Label::IslandEnableDaily.text(locale), cfg.enable_daily, theme, |g| {
            g.island_studio.settings.enable_daily = !g.island_studio.settings.enable_daily;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-mod-ai", Label::IslandEnableAi.text(locale), cfg.enable_ai, theme, |g| {
            g.island_studio.settings.enable_ai = !g.island_studio.settings.enable_ai;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-mod-perf", Label::IslandEnablePerformance.text(locale), cfg.enable_performance, theme, |g| {
            g.island_studio.settings.enable_performance = !g.island_studio.settings.enable_performance;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-mod-devices", Label::IslandEnableDevices.text(locale), cfg.enable_devices, theme, |g| {
            g.island_studio.settings.enable_devices = !g.island_studio.settings.enable_devices;
            g.island_studio.emit_update();
        }),
    ];
    grouped_card(
        "gallery-island-card-v2-modules",
        Label::IslandSectionV2Modules.text(locale),
        rows,
        s.dark,
        theme,
    )
}

#[inline]
const fn otp_secs_to_seg(secs: u32) -> usize {
    match secs {
        30 => 0,
        300 => 2,
        _ => 1,
    }
}

#[inline]
const fn otp_seg_to_secs(seg: usize) -> u32 {
    match seg {
        0 => 30,
        2 => 300,
        _ => 60,
    }
}

#[inline]
const fn remind_mins_to_seg(mins: u32) -> usize {
    match mins {
        5 => 0,
        30 => 2,
        _ => 1,
    }
}

#[inline]
const fn remind_seg_to_mins(seg: usize) -> u32 {
    match seg {
        0 => 5,
        2 => 30,
        _ => 15,
    }
}

fn build_module_policies_card(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let cfg = &s.island_studio.settings;
    let otp_opts = [
        Label::IslandOtpHide30s.text(locale),
        Label::IslandOtpHide60s.text(locale),
        Label::IslandOtpHide300s.text(locale),
    ];
    let remind_opts = [
        Label::IslandRemind5m.text(locale),
        Label::IslandRemind15m.text(locale),
        Label::IslandRemind30m.text(locale),
    ];

    let rows = vec![
        segmented_row(
            "gallery-island-mail-otp-hide",
            Label::IslandMailOtpAutoHideSecs.text(locale),
            &otp_opts,
            otp_secs_to_seg(cfg.mail_otp_auto_hide_secs),
            theme,
            |g, idx| {
                g.island_studio.settings.mail_otp_auto_hide_secs = otp_seg_to_secs(idx);
                g.island_studio.emit_update();
            },
        ),
        toggle_row(
            "gallery-island-mail-otp-only",
            Label::IslandMailOtpOnlyNotify.text(locale),
            cfg.mail_otp_only_notify,
            theme,
            |g| {
                g.island_studio.settings.mail_otp_only_notify =
                    !g.island_studio.settings.mail_otp_only_notify;
                g.island_studio.emit_update();
            },
        ),
        toggle_row(
            "gallery-island-mail-sync",
            Label::IslandMailSyncToServer.text(locale),
            cfg.mail_sync_to_server,
            theme,
            |g| {
                g.island_studio.settings.mail_sync_to_server =
                    !g.island_studio.settings.mail_sync_to_server;
                g.island_studio.emit_update();
            },
        ),
        segmented_row(
            "gallery-island-daily-remind",
            Label::IslandDailyRemindBeforeMins.text(locale),
            &remind_opts,
            remind_mins_to_seg(cfg.daily_remind_before_mins),
            theme,
            |g, idx| {
                g.island_studio.settings.daily_remind_before_mins = remind_seg_to_mins(idx);
                g.island_studio.emit_update();
            },
        ),
        toggle_row(
            "gallery-island-im-preview",
            Label::IslandImShowPreview.text(locale),
            cfg.im_show_preview,
            theme,
            |g| {
                g.island_studio.settings.im_show_preview = !g.island_studio.settings.im_show_preview;
                g.island_studio.emit_update();
            },
        ),
        slider_row(
            "gallery-island-wireless-low-battery",
            Label::IslandWirelessLowBatteryThreshold.text(locale),
            cfg.wireless_low_battery_threshold,
            (5, 50, 5.0),
            format!("{}%", cfg.wireless_low_battery_threshold),
            theme,
            |g, next| {
                if g.island_studio.settings.wireless_low_battery_threshold != next {
                    g.island_studio.settings.wireless_low_battery_threshold = next;
                    g.island_studio.emit_update();
                }
            },
        ),
    ];

    grouped_card(
        "gallery-island-card-module-policies",
        Label::IslandSectionModulePolicies.text(locale),
        rows,
        s.dark,
        theme,
    )
}

fn build_interaction_card(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let cfg = &s.island_studio.settings;
    let trigger_opts = [Label::IslandExpandHover.text(locale), Label::IslandExpandClick.text(locale)];

    let rows = vec![
        segmented_row("gallery-island-expand-trigger", Label::IslandExpandTrigger.text(locale), &trigger_opts, cfg.expand_trigger as usize, theme, |g, idx| {
            g.island_studio.settings.expand_trigger = idx as u32;
            g.island_studio.emit_update();
        }),
        slider_row("gallery-island-hover-delay-slider", Label::IslandHoverExpandDelayMs.text(locale), cfg.hover_expand_delay_ms, (100, 800, 20.0), format!("{} ms", cfg.hover_expand_delay_ms), theme, |g, next| {
            if g.island_studio.settings.hover_expand_delay_ms != next {
                g.island_studio.settings.hover_expand_delay_ms = next;
                g.island_studio.emit_update();
            }
        }),
        toggle_row("gallery-island-auto-hide", Label::IslandAutoHide.text(locale), cfg.auto_hide, theme, |g| {
            g.island_studio.settings.auto_hide = !g.island_studio.settings.auto_hide;
            g.island_studio.emit_update();
        }),
        slider_row("gallery-island-auto-hide-delay-slider", Label::IslandAutoHideDelaySecs.text(locale), cfg.auto_hide_delay_secs, (2, 30, 1.0), format!("{} s", cfg.auto_hide_delay_secs), theme, |g, next| {
            if g.island_studio.settings.auto_hide_delay_secs != next {
                g.island_studio.settings.auto_hide_delay_secs = next;
                g.island_studio.emit_update();
            }
        }),
        toggle_row("gallery-island-hide-fullscreen", Label::IslandHideInFullscreen.text(locale), cfg.hide_in_fullscreen, theme, |g| {
            g.island_studio.settings.hide_in_fullscreen = !g.island_studio.settings.hide_in_fullscreen;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-hide-maximized", Label::IslandHideWhenMaximized.text(locale), cfg.hide_when_maximized, theme, |g| {
            g.island_studio.settings.hide_when_maximized = !g.island_studio.settings.hide_when_maximized;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-liquid-bridge", Label::IslandEnableLiquidBridge.text(locale), cfg.enable_liquid_bridge, theme, |g| {
            g.island_studio.settings.enable_liquid_bridge = !g.island_studio.settings.enable_liquid_bridge;
            g.island_studio.emit_update();
        }),
    ];

    grouped_card("gallery-island-card-interaction", Label::IslandSectionInteraction.text(locale), rows, s.dark, theme)
}

fn build_builtin_card(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let cfg = &s.island_studio.settings;
    let rows = vec![
        toggle_row("gallery-island-media-lyrics", Label::IslandShowMediaLyrics.text(locale), cfg.show_media_lyrics, theme, |g| {
            g.island_studio.settings.show_media_lyrics = !g.island_studio.settings.show_media_lyrics;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-network-speed", Label::IslandShowNetworkSpeed.text(locale), cfg.show_network_speed, theme, |g| {
            g.island_studio.settings.show_network_speed = !g.island_studio.settings.show_network_speed;
            g.island_studio.emit_update();
        }),
        toggle_row("gallery-island-system-hud", Label::IslandShowSystemHud.text(locale), cfg.show_system_hud, theme, |g| {
            g.island_studio.settings.show_system_hud = !g.island_studio.settings.show_system_hud;
            g.island_studio.emit_update();
        }),
    ];
    grouped_card("gallery-island-card-builtin", Label::IslandSectionBuiltin.text(locale), rows, s.dark, theme)
}

fn build_plugins_card(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let palette = theme.palette();
    let accent = theme.accent_color();
    let recall_base = Label::IslandResetDetached.text(locale);
    let recall_text = if s.island_studio.settings.detached_count > 0 {
        format!("{recall_base} ({})", s.island_studio.settings.detached_count)
    } else {
        recall_base.to_owned()
    };
    let workshop_text = Label::IslandOpenWorkshop.text(locale);

    let action_row = row()
        .key("gallery-island-actions-row")
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(10.0)
        .center_y()
        .child(
            row()
                .key("gallery-island-recall-detached")
                .role("button")
                .label(recall_text.clone())
                .h(30.0)
                .px(12.0)
                .gap(6.0)
                .radius(15.0)
                .center()
                .fill(palette.label_primary.alpha(0.08))
                .hover(palette.label_primary.alpha(0.15))
                .hit()
                .on_press(|g: &mut Gallery| g.island_studio.emit_action(GalleryIslandAction::RecallAllDetached))
                .child(icon(&MacIcon::REFRESH, 12.0).color(palette.label_primary))
                .child(text(recall_text).font(TextStyle::new(12.0, 560.0)).color(palette.label_primary)),
        )
        .child(spacer())
        .child(
            row()
                .key("gallery-island-open-workshop")
                .role("button")
                .label(workshop_text)
                .h(30.0)
                .px(12.0)
                .gap(6.0)
                .radius(15.0)
                .center()
                .fill(accent)
                .hover(accent.alpha(0.88))
                .hit()
                .on_press(|g: &mut Gallery| {
                    g.island_only = true;
                    g.select_workshop();
                    g.island_studio.emit_action(GalleryIslandAction::OpenIslandWorkshop);
                })
                .child(icon(&MacIcon::STORE_BAG, 12.0).color(Color::WHITE))
                .child(text(workshop_text).font(TextStyle::new(12.0, 600.0)).color(Color::WHITE)),
        );

    let rows = vec![
        toggle_row("gallery-island-plugin-desk_hub", Label::IslandMountedDeskHub.text(locale), s.island_studio.has_plugin("desk_hub"), theme, |g| g.island_studio.toggle_plugin("desk_hub")),
        toggle_row("gallery-island-plugin-focus_pomodoro", Label::IslandMountedPomodoro.text(locale), s.island_studio.has_plugin("focus_pomodoro"), theme, |g| g.island_studio.toggle_plugin("focus_pomodoro")),
        toggle_row("gallery-island-plugin-weather_air", Label::IslandMountedWeather.text(locale), s.island_studio.has_plugin("weather_air"), theme, |g| g.island_studio.toggle_plugin("weather_air")),
        toggle_row("gallery-island-plugin-system_pulse", Label::IslandMountedSystemPulse.text(locale), s.island_studio.has_plugin("system_pulse"), theme, |g| g.island_studio.toggle_plugin("system_pulse")),
        action_row,
    ];
    grouped_card("gallery-island-card-plugins", Label::IslandSectionPlugins.text(locale), rows, s.dark, theme)
}

/// Renders the scrollable NanoIsland grouped configuration form below the live visual stage.
pub(super) fn render_island_controls_scroll(s: &Gallery, theme: &MacTheme) -> El {
    let inner = col()
        .key("gallery-island-controls-inner")
        .w_full()
        .gap(14.0)
        .pb(20.0)
        .child(build_general_card(s, theme))
        .child(build_privacy_resident_card(s, theme))
        .child(build_v2_modules_card(s, theme))
        .child(build_module_policies_card(s, theme))
        .child(build_interaction_card(s, theme))
        .child(build_builtin_card(s, theme))
        .child(build_plugins_card(s, theme));

    col()
        .key("gallery-island-controls-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(inner)
}
