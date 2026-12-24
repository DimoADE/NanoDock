use rune::{
    Color, Drag, El, Icon, Spring, TextStyle, Transition, Tx, WheelEvent, col, el, icon, memo,
    row, text,
};

use crate::colors::{
    popover_card_press_energize_border, popover_card_press_energize_fill,
};
use crate::motion::{
    CC_CIRCLE_PRESS_SCALE, GLASS_PRESS_CARD_SCALE, SPRING_CC_CIRCLE_PRESS, SPRING_CC_TOGGLE_FILL,
};
use crate::tokens::{
    CC_BENTO_COL_W_DIP, CC_BENTO_ROW1_HEIGHT_DIP, CC_BENTO_ROW2_HEIGHT_DIP,
    CC_CONNECTIVITY_CIRCLE_SIZE_DIP, CC_CONNECTIVITY_PAD_DIP, CC_CONNECTIVITY_ROW_GAP_DIP,
    CC_CONNECTIVITY_ROW_HEIGHT_DIP, CC_CONNECTIVITY_ROW_RADIUS_DIP, CC_GAP_DIP,
    CC_MEDALLION_SIZE_DIP, CC_MODULE_RADIUS_DIP, CC_PAD_DIP, CC_PULL_DOWN_OPEN_THRESHOLD_DIP,
    CC_TOGGLE_CARD_HEIGHT_DIP, CC_TOGGLE_GAP_DIP, CC_TOGGLE_PAD_X_DIP,
    CC_TOGGLE_SUBTITLE_FONT_SIZE_DIP, CC_TOGGLE_TITLE_FONT_SIZE_DIP, CONTROL_CENTER_WIDTH_DIP,
};

use super::super::icons::{
    BLUETOOTH_ICON, CC_CHEVRON_DOWN_ICON, CC_SCREENSHOT_ICON, CC_THEME_ICON, CC_ENERGY_SAVER_ICON,
    CC_NIGHT_SHIFT_ICON, CC_STAGE_MANAGER_ICON, DND_MOON_ICON,
    ETHERNET_RJ45_ICON, wifi_signal_icon_for_bars,
};
use super::super::model::{
    ControlCenterHitZone, ControlCenterSheetKind, ControlCenterState, PopoverContent, PopoverState,
    format_bluetooth_subtitle, format_wifi_subtitle, format_wired_subtitle,
};
use super::{CcThemeContext, bento_card_frame, cc_pull_motion, f32_bits, palette};

struct ConnectivityRowSpec<'a> {
    kind: ControlCenterSheetKind,
    row_key: &'static str,
    circle_key: &'static str,
    outer_key: &'static str,
    title: &'static str,
    subtitle: &'a str,
    active: bool,
    circle_dimmed: bool,
    glyph: &'static Icon,
}

fn render_connectivity_circle(
    s: &PopoverState,
    spec: &ConnectivityRowSpec<'_>,
    circle_hovered: bool,
    ctx: &CcThemeContext,
) -> El {
    let kind = spec.kind;
    let circle_pressed =
        s.cc_runtime().and_then(|rt| rt.pressed_circle) == Some(kind) && !ctx.sheet_open;
    let circle_base_fill = if spec.active {
        if circle_hovered {
            ctx.medallion_blue.mix(Color::WHITE, 0.16)
        } else {
            ctx.medallion_blue
        }
    } else if circle_hovered {
        palette::circle_hover_inactive_fill(ctx.dark)
    } else {
        ctx.medallion_off
    };
    let circle_border = if circle_hovered {
        palette::circle_hover_border(ctx.dark)
    } else if spec.active {
        Color::WHITE.alpha(0.16)
    } else {
        Color::WHITE.alpha(if ctx.dark { 0.08 } else { 0.12 })
    };
    let circle_scale = if circle_pressed && !ctx.reduce_motion {
        CC_CIRCLE_PRESS_SCALE
    } else {
        1.0
    };
    let circle_spring = if ctx.reduce_motion {
        Spring::NONE
    } else {
        SPRING_CC_CIRCLE_PRESS
    };

    row()
        .key(spec.circle_key)
        .role("button")
        .label(spec.title)
        .size(CC_CONNECTIVITY_CIRCLE_SIZE_DIP, CC_CONNECTIVITY_CIRCLE_SIZE_DIP)
        .center()
        .radius(CC_CONNECTIVITY_CIRCLE_SIZE_DIP * 0.5)
        .fill(circle_base_fill)
        .border(1.0, circle_border)
        .opacity(if spec.circle_dimmed { 0.52 } else { 1.0 })
        .scale(circle_scale)
        .motion(circle_spring)
        .hit()
        .on_hover_change(move |state: &mut PopoverState, hovered: bool, tx: &mut Tx| {
            if let Some(rt) = state.cc_runtime_mut() {
                if hovered {
                    if rt.hovered_circle != Some(kind) {
                        rt.hovered_circle = Some(kind);
                        tx.instant();
                    }
                } else if rt.hovered_circle == Some(kind) {
                    rt.hovered_circle = None;
                    tx.instant();
                }
            }
        })
        .on_drag(move |state: &mut PopoverState, d: &mut Drag, tx: &mut Tx| {
            state.handle_cc_row_drag(kind, ControlCenterHitZone::CircleToggleZone, d, tx);
        })
        .child(
            icon(spec.glyph, 14.5)
                .motion(Spring::NONE)
                .color(if spec.active {
                    Color::WHITE.alpha(0.98)
                } else {
                    ctx.secondary
                }),
        )
}

fn render_connectivity_row(
    s: &PopoverState,
    spec: ConnectivityRowSpec<'_>,
    ctx: &CcThemeContext,
) -> El {
    let kind = spec.kind;
    let cc_rt = s.cc_runtime();
    let circle_hovered = cc_rt.and_then(|rt| rt.hovered_circle) == Some(kind)
        && !ctx.sheet_open
        && !ctx.lock_other_controls;
    let outer_hovered = cc_rt.and_then(|rt| rt.hovered_outer) == Some(kind)
        && cc_rt.and_then(|rt| rt.hovered_circle) != Some(kind)
        && !ctx.sheet_open
        && !ctx.lock_other_controls;
    let pull_dy = cc_rt
        .and_then(|rt| rt.pull_preview)
        .filter(|(k, _)| *k == kind)
        .map(|(_, dy)| dy)
        .unwrap_or(0.0);
    let pull_frac = (pull_dy / CC_PULL_DOWN_OPEN_THRESHOLD_DIP).clamp(0.0, 1.0);

    let circle_wrap = render_connectivity_circle(s, &spec, circle_hovered, ctx);

    let mut outer_col = row()
        .key(spec.outer_key)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(4.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.5)
                .child(
                    text(spec.title)
                        .motion(Spring::NONE)
                        .font(TextStyle::new(12.2, 620.0))
                        .color(ctx.primary)
                        .truncate(),
                )
                .child(
                    text(spec.subtitle)
                        .key(format!("{}-subtitle", spec.row_key))
                        .motion(Spring::NONE)
                        .font(TextStyle::new(10.2, 470.0))
                        .color(ctx.muted)
                        .truncate(),
                ),
        );
    if outer_hovered || pull_frac > 0.05 {
        outer_col = outer_col.child(
            icon(&CC_CHEVRON_DOWN_ICON, 11.0)
                .key(format!("{}-chevron", spec.row_key))
                .motion(Spring::NONE)
                .transition(Transition::none())
                .color(ctx.muted.alpha(0.75 + 0.20 * pull_frac)),
        );
    }

    let row_bg = if pull_frac > 0.02 {
        palette::connectivity_pull_bg(ctx.dark, pull_frac)
    } else if outer_hovered {
        ctx.hover_bg
    } else {
        Color::TRANSPARENT
    };
    let pull_scale = if ctx.reduce_motion {
        1.0
    } else {
        1.0 + 0.03 * pull_frac
    };

    row()
        .key(spec.row_key)
        .role("group")
        .label(spec.title)
        .w_full()
        .h(CC_CONNECTIVITY_ROW_HEIGHT_DIP)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(CC_CONNECTIVITY_ROW_RADIUS_DIP)
        .continuous_corners()
        .fill(row_bg)
        .scale(pull_scale)
        .offset(0.0, if ctx.reduce_motion { 0.0 } else { pull_dy * 0.25 })
        .motion(cc_pull_motion(ctx.reduce_motion))
        .on_layout_tx(move |state: &mut PopoverState, rect: [f32; 4], tx: &mut Tx| {
            if rect[2] > 0.5 && rect[3] > 0.5 {
                let m = state.shadow_margin_dip.max(0.0);
                if let Some(rt) = state.cc_runtime_mut() {
                    rt.row_rects_dip
                        .insert(kind, [rect[0] - m, rect[1] - m, rect[2], rect[3]]);
                }
            }
            tx.live_only();
        })
        .hit()
        .on_hover_change(move |state: &mut PopoverState, hovered: bool, tx: &mut Tx| {
            if let Some(rt) = state.cc_runtime_mut() {
                if hovered {
                    if rt.hovered_outer != Some(kind) {
                        rt.hovered_outer = Some(kind);
                        tx.instant();
                    }
                } else if rt.hovered_outer == Some(kind) {
                    rt.hovered_outer = None;
                    tx.instant();
                }
            }
        })
        .on_drag(move |state: &mut PopoverState, d: &mut Drag, tx: &mut Tx| {
            state.handle_cc_row_drag(kind, ControlCenterHitZone::OuterExpandZone, d, tx);
        })
        .on_wheel(move |state: &mut PopoverState, ev: WheelEvent, tx: &mut Tx| {
            state.handle_cc_row_wheel(kind, ev, tx)
        })
        .child(circle_wrap)
        .child(outer_col)
}

pub(super) fn build_connectivity_card(
    s: &PopoverState,
    cc: &ControlCenterState,
    ctx: &CcThemeContext,
    paired: bool,
) -> El {
    let strings = cc.locale.strings();
    let wired_active =
        cc.ethernet_connected || cc.ethernet_adapters.iter().any(|a| a.connected);
    let wired_dimmed = !cc.ethernet_admin_enabled && !wired_active;
    let wired_sub = format_wired_subtitle(cc);

    let wifi_active = cc.wifi_adapter_present && (cc.wifi_connected || cc.wifi_radio_on);
    let wifi_dimmed = !cc.wifi_adapter_present;
    let wifi_sub = format_wifi_subtitle(cc);

    let bluetooth_active = cc.bluetooth_available && cc.bluetooth_enabled;
    let bluetooth_dimmed = !cc.bluetooth_available;
    let bluetooth_sub = format_bluetooth_subtitle(cc);

    let is_conn_kind = |k: ControlCenterSheetKind| {
        matches!(
            k,
            ControlCenterSheetKind::Wired
                | ControlCenterSheetKind::Wifi
                | ControlCenterSheetKind::Bluetooth
        )
    };
    let cc_rt = s.cc_runtime();
    let conn_hovered_circle = cc_rt.and_then(|rt| rt.hovered_circle).filter(|&k| is_conn_kind(k));
    let conn_hovered_outer = cc_rt.and_then(|rt| rt.hovered_outer).filter(|&k| is_conn_kind(k));
    let conn_pressed_circle = cc_rt.and_then(|rt| rt.pressed_circle).filter(|&k| is_conn_kind(k));
    let conn_pull_preview = cc_rt
        .and_then(|rt| rt.pull_preview)
        .filter(|(k, _)| is_conn_kind(*k))
        .map(|(k, dy)| (k, f32_bits(dy)));

    memo(
        "cc-connectivity-card",
        (
            ctx.tile_ver,
            paired,
            (wired_active, wired_dimmed, wired_sub.as_str()),
            (
                wifi_active,
                wifi_dimmed,
                cc.wifi_adapter_present,
                cc.wifi_radio_on,
                cc.wifi_connected,
                cc.wifi_signal_bars,
                wifi_sub.as_str(),
            ),
            (bluetooth_active, bluetooth_dimmed, bluetooth_sub.as_str()),
            (
                conn_hovered_circle,
                conn_hovered_outer,
                conn_pressed_circle,
                conn_pull_preview,
            ),
        ),
        || {
            let wired_row = render_connectivity_row(
                s,
                ConnectivityRowSpec {
                    kind: ControlCenterSheetKind::Wired,
                    row_key: "cc-row-wired",
                    circle_key: "cc-circle-wired",
                    outer_key: "cc-outer-wired",
                    title: strings.cc_wired_network,
                    subtitle: wired_sub.as_str(),
                    active: wired_active,
                    circle_dimmed: wired_dimmed,
                    glyph: &ETHERNET_RJ45_ICON,
                },
                ctx,
            );

            let wifi_icon = wifi_signal_icon_for_bars(
                cc.wifi_adapter_present,
                cc.wifi_radio_on,
                cc.wifi_connected,
                cc.wifi_signal_bars,
            );
            let wifi_row = render_connectivity_row(
                s,
                ConnectivityRowSpec {
                    kind: ControlCenterSheetKind::Wifi,
                    row_key: "cc-row-wifi",
                    circle_key: "cc-circle-wifi",
                    outer_key: "cc-outer-wifi",
                    title: strings.cc_wireless_network,
                    subtitle: wifi_sub.as_str(),
                    active: wifi_active,
                    circle_dimmed: wifi_dimmed,
                    glyph: wifi_icon,
                },
                ctx,
            );

            let bluetooth_row = render_connectivity_row(
                s,
                ConnectivityRowSpec {
                    kind: ControlCenterSheetKind::Bluetooth,
                    row_key: "cc-row-bluetooth",
                    circle_key: "cc-circle-bluetooth",
                    outer_key: "cc-outer-bluetooth",
                    title: strings.cc_bluetooth,
                    subtitle: bluetooth_sub.as_str(),
                    active: bluetooth_active,
                    circle_dimmed: bluetooth_dimmed,
                    glyph: &BLUETOOTH_ICON,
                },
                ctx,
            );

            bento_card_frame(
                col()
                    .key("cc-connectivity-card")
                    .w(if paired { CC_BENTO_COL_W_DIP } else { crate::tokens::CC_FULL_CARD_WIDTH_DIP })
                    .h(CC_BENTO_ROW1_HEIGHT_DIP)
                    .px(CC_CONNECTIVITY_PAD_DIP)
                    .py(CC_CONNECTIVITY_PAD_DIP)
                    .gap(CC_CONNECTIVITY_ROW_GAP_DIP)
                    .radius(CC_MODULE_RADIUS_DIP)
                    .continuous_corners()
                    .fill(ctx.card_bg),
                ctx.dark,
                false,
                ctx.reduce_transparency,
                ctx.surface_style,
            )
            .child(wired_row)
            .child(wifi_row)
            .child(bluetooth_row)
        },
    )
}

fn render_bento_toggle_card(
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    active: bool,
    glyph: &'static Icon,
    ctx: &CcThemeContext,
) -> El {
    let toggle_spring = if ctx.reduce_motion {
        Spring::NONE
    } else {
        SPRING_CC_TOGGLE_FILL
    };
    let mut r = bento_card_frame(
        row()
            .key(key)
            .role("button")
            .label(title)
            .w(CC_BENTO_COL_W_DIP)
            .h(CC_TOGGLE_CARD_HEIGHT_DIP)
            .px(CC_TOGGLE_PAD_X_DIP)
            .gap(CC_TOGGLE_GAP_DIP)
            .center_y()
            .radius(CC_MODULE_RADIUS_DIP)
            .continuous_corners()
            .fill(if active { ctx.card_active_bg } else { ctx.card_bg })
            .motion(toggle_spring),
        ctx.dark,
        active,
        ctx.reduce_transparency,
        ctx.surface_style,
    );
    if !ctx.lock_other_controls && !ctx.sheet_open {
        r = r
            .hover(if active {
                palette::bento_toggle_active_hover(ctx.dark)
            } else {
                ctx.hover_bg
            })
            .press(popover_card_press_energize_fill(
                ctx.dark,
                active,
                ctx.reduce_transparency,
            ))
            .press_border(popover_card_press_energize_border(
                ctx.dark,
                ctx.reduce_transparency,
            ))
            .press_scale(if ctx.reduce_motion {
                1.0
            } else {
                GLASS_PRESS_CARD_SCALE
            })
            .press_motion(ctx.press_down_anim, ctx.press_up_anim);
    }
    r.child(
        el().size(CC_MEDALLION_SIZE_DIP, CC_MEDALLION_SIZE_DIP)
            .center()
            .radius(CC_MEDALLION_SIZE_DIP * 0.5)
            .fill(if active {
                ctx.medallion_blue
            } else {
                ctx.medallion_off
            })
            .motion(toggle_spring)
            .child(icon(glyph, 14.0).motion(Spring::NONE).color(if active || ctx.dark {
                Color::WHITE.alpha(0.96)
            } else {
                ctx.primary
            })),
    )
    .child(
        col()
            .gap(1.5)
            .shrink()
            .child(
                text(title)
                    .motion(Spring::NONE)
                    .font(TextStyle::new(CC_TOGGLE_TITLE_FONT_SIZE_DIP, 620.0))
                    .color(ctx.primary)
                    .truncate(),
            )
            .child(
                text(subtitle)
                    .motion(Spring::NONE)
                    .font(TextStyle::new(CC_TOGGLE_SUBTITLE_FONT_SIZE_DIP, 480.0))
                    .color(if active { ctx.secondary } else { ctx.muted })
                    .truncate(),
            ),
    )
}

fn shortcut(
    key: &'static str,
    title: &'static str,
    glyph: &'static Icon,
    active: bool,
    ctx: &CcThemeContext,
    action: fn(&mut PopoverState),
) -> El {
    el().key(key)
        .role("button")
        .label(title)
        .help(title)
        .size(40.0, 40.0)
        .center()
        .radius(20.0)
        .fill(if active {
            ctx.medallion_blue
        } else {
            ctx.medallion_off
        })
        .hover(if active {
            ctx.medallion_blue.mix(Color::WHITE, 0.15)
        } else {
            palette::circle_hover_inactive_fill(ctx.dark)
        })
        .press_scale(if ctx.reduce_motion {
            1.0
        } else {
            CC_CIRCLE_PRESS_SCALE
        })
        .press_motion(ctx.press_down_anim, ctx.press_up_anim)
        .on_press(move |s: &mut PopoverState| {
            if !s.active_slider_drag && s.active_floating_sheet.is_none() {
                action(s);
            }
        })
        .child(icon(glyph, 20.0).color(if active { Color::WHITE } else { ctx.primary }))
}

fn build_screenshot_shortcut(title: &'static str, ctx: &CcThemeContext) -> El {
    shortcut(
        "cc-screenshot",
        title,
        &CC_SCREENSHOT_ICON,
        false,
        ctx,
        |s| {
            if let Some(cb) = &s.callbacks.on_dismiss {
                cb();
            }
            if let Some(cb) = s
                .callbacks
                .on_shot_region
                .as_ref()
                .or(s.callbacks.on_fullscreen_capture.as_ref())
            {
                cb();
            }
        },
    )
    .on_layout_tx(|s: &mut PopoverState, rect: [f32; 4], tx: &mut Tx| {
        let margin = s.shadow_margin_dip.max(0.0);
        if let Some(rt) = s.cc_runtime_mut() {
            rt.row_rects_dip.insert(
                ControlCenterSheetKind::Screenshot,
                [rect[0] - margin, rect[1] - margin, rect[2], rect[3]],
            );
        }
        tx.live_only();
    })
    .on_secondary_press(|s: &mut PopoverState, _, tx: &mut Tx| {
        if !s.active_slider_drag {
            s.open_cc_floating_sheet(ControlCenterSheetKind::Screenshot, Some(tx));
        }
    })
    .child(
        el().key("cc-screenshot-chevron")
            .absolute(16.5, 31.5)
            .size(7.0, 7.0)
            .center()
            .a11y_hidden()
            .child(icon(&CC_CHEVRON_DOWN_ICON, 7.0).color(ctx.muted.alpha(0.75))),
    )
}

pub(super) fn build_bento_row2(cc: &ControlCenterState, ctx: &CcThemeContext) -> El {
    let strings = cc.locale.strings();
    let locale = cc.locale.to_u8() as usize;
    let group = |key: &'static str| {
        bento_card_frame(
            row()
                .key(key)
                .size(CC_BENTO_COL_W_DIP, CC_BENTO_ROW2_HEIGHT_DIP)
                .center()
                .gap(6.0)
                .radius(CC_MODULE_RADIUS_DIP)
                .continuous_corners()
                .fill(ctx.card_bg),
            ctx.dark,
            false,
            ctx.reduce_transparency,
            ctx.surface_style,
        )
    };
    let dnd = shortcut(
        "cc-toggle-dnd",
        strings.cc_do_not_disturb,
        &DND_MOON_ICON,
        cc.do_not_disturb,
        ctx,
        |s| {
            if let Some(inner) = s.control_center_mut() {
                inner.do_not_disturb = !inner.do_not_disturb;
            }
            if let Some(cb) = &s.callbacks.on_toggle_do_not_disturb {
                cb();
            }
        },
    );
    let power = shortcut(
        "cc-toggle-energy-saver",
        strings.cc_energy_saver,
        &CC_ENERGY_SAVER_ICON,
        cc.energy_saver_enabled.unwrap_or(false),
        ctx,
        |s| {
            if let Some(inner) = s.control_center_mut() {
                inner.energy_saver_enabled = Some(!inner.energy_saver_enabled.unwrap_or(false));
            }
            if let Some(cb) = &s.callbacks.on_toggle_energy_saver {
                cb();
            }
        },
    );
    let stage = shortcut(
        "cc-stage-circle-toggle",
        strings.cc_stage_manager,
        &CC_STAGE_MANAGER_ICON,
        cc.stage_manager.as_ref().is_some_and(|sm| sm.enabled),
        ctx,
        |s| {
            if let Some(sm) = s
                .control_center_mut()
                .and_then(|inner| inner.stage_manager.as_mut())
            {
                sm.enabled = !sm.enabled;
            }
            if let Some(cb) = &s.callbacks.on_toggle_stage_manager {
                cb();
            }
        },
    )
    .on_layout_tx(|s: &mut PopoverState, rect: [f32; 4], tx: &mut Tx| {
        let margin = s.shadow_margin_dip.max(0.0);
        if let Some(rt) = s.cc_runtime_mut() {
            rt.row_rects_dip.insert(
                ControlCenterSheetKind::StageManager,
                [rect[0] - margin, rect[1] - margin, rect[2], rect[3]],
            );
        }
        tx.live_only();
    })
    .on_secondary_press(|s: &mut PopoverState, _, tx: &mut Tx| {
        if !s.active_slider_drag {
            s.open_cc_floating_sheet(ControlCenterSheetKind::StageManager, Some(tx));
        }
    });
    let theme = shortcut(
        "cc-toggle-theme",
        [
            "切换浅色与深色",
            "切換淺色與深色",
            "切換淺色與深色",
            "Toggle light and dark mode",
        ][locale],
        &CC_THEME_ICON,
        ctx.dark,
        ctx,
        |s| {
            if let Some(cb) = &s.callbacks.on_toggle_theme {
                cb();
            }
        },
    );
    let capture = build_screenshot_shortcut(strings.cc_shot_title, ctx);
    let settings = shortcut(
        "cc-system-settings",
        [
            "Windows 设置",
            "Windows 設定",
            "Windows 設定",
            "Windows Settings",
        ][locale],
        &macos_kit::icons::MacIcon::GEAR,
        false,
        ctx,
        |s| {
            if let Some(cb) = &s.callbacks.on_dismiss {
                cb();
            }
            if let Some(cb) = &s.callbacks.on_open_system_settings {
                cb();
            }
        },
    );
    row()
        .key("cc-bento-row2")
        .w_full()
        .h(CC_BENTO_ROW2_HEIGHT_DIP)
        .gap(CC_GAP_DIP)
        .child(group("cc-modes").child(dnd).child(power).child(stage))
        .child(
            group("cc-tools")
                .child(theme)
                .child(capture)
                .child(settings),
        )
}

fn build_night_light_card(
    nl_on: bool,
    width_dip: f32,
    cc: &ControlCenterState,
    ctx: &CcThemeContext,
) -> El {
    let strings = cc.locale.strings();
    render_bento_toggle_card(
        "cc-toggle-night-light",
        strings.cc_night_light,
        if nl_on { strings.cc_on } else { strings.cc_off },
        nl_on,
        &CC_NIGHT_SHIFT_ICON,
        ctx,
    )
    .w(width_dip)
    .role("switch")
    .label(strings.cc_night_light)
    .on_press(|state: &mut PopoverState| {
        if state.active_slider_drag || state.active_floating_sheet.is_some() {
            return;
        }
        if let PopoverContent::ControlCenter(inner) = &mut state.content
            && let Some(cur) = inner.night_light_enabled
        {
            inner.night_light_enabled = Some(!cur);
        }
        if let Some(cb) = &state.callbacks.on_toggle_night_light {
            cb();
        }
    })
}

pub(super) fn build_night_light_row(cc: &ControlCenterState, ctx: &CcThemeContext) -> Option<El> {
    let full_w = CONTROL_CENTER_WIDTH_DIP - CC_PAD_DIP * 2.0;
    cc.night_light_enabled.map(|enabled| {
        build_night_light_card(enabled, full_w, cc, ctx)
    })
}
