use rune::{
    Anim, Color, Drag, El, Icon, Phase, ScrollFade, ScrollSpec, Spring, TextStyle, Transition, Tx,
    col, el, icon, row, spacer, text,
};

use crate::colors::{
    accent_blue_for, apply_popover_dual_hairline_bezel_with_accessibility, cc_medallion_blue,
    cc_medallion_inactive, fg_muted, fg_primary, fg_secondary, popover_hover_fill,
    popover_separator,
};
use crate::i18n::I18nStrings;
use crate::motion::ShellMotionProfile;
use crate::tokens::{
    CC_FLOATING_SHEET_GRABBER_H_DIP, CC_FLOATING_SHEET_GRABBER_W_DIP,
    CC_FLOATING_SHEET_HEADER_CIRCLE_DIP, CC_FLOATING_SHEET_RADIUS_DIP, CC_FLOATING_SHEET_WIDTH_DIP,
    CC_SHEET_PUSH_UP_CLOSE_THRESHOLD_DIP, CONTROL_CENTER_WIDTH_DIP,
};

use super::super::control_center_sheets::{
    build_bluetooth_sheet_content, build_screenshot_sheet_content, build_sound_sheet_content,
    build_stage_manager_sheet_content, build_wifi_sheet_content, build_wired_sheet_content,
};
use super::super::icons::{
    BLUETOOTH_ICON, CC_CHEVRON_RIGHT_ICON, CC_SCREENSHOT_ICON, CC_STAGE_MANAGER_ICON,
    ETHERNET_RJ45_ICON, SPEAKER_ICON, SPEAKER_MUTED_ICON, wifi_signal_icon_for_bars,
};
use super::super::layout::compute_popover_size_dip;
use super::super::model::{
    ControlCenterSheetKind, ControlCenterState, NetworkMenuState, NetworkMenuTab, PopoverContent,
    PopoverState, format_bluetooth_subtitle, format_wifi_subtitle, format_wired_subtitle,
};
use super::palette;

struct SheetHeaderMeta {
    title: &'static str,
    subtitle: String,
    active: bool,
    glyph: &'static Icon,
    dimmed: bool,
}

fn resolve_sheet_header_meta(
    cc: &ControlCenterState,
    kind: ControlCenterSheetKind,
    strings: &I18nStrings,
) -> SheetHeaderMeta {
    match kind {
        ControlCenterSheetKind::Wired => {
            let active = cc.ethernet_connected || cc.ethernet_adapters.iter().any(|a| a.connected);
            SheetHeaderMeta {
                title: strings.cc_wired_network,
                subtitle: format_wired_subtitle(cc),
                active,
                glyph: &ETHERNET_RJ45_ICON,
                dimmed: !cc.ethernet_admin_enabled && !active,
            }
        }
        ControlCenterSheetKind::Wifi => {
            let active = cc.wifi_adapter_present && (cc.wifi_connected || cc.wifi_radio_on);
            SheetHeaderMeta {
                title: strings.cc_wireless_network,
                subtitle: format_wifi_subtitle(cc),
                active,
                glyph: wifi_signal_icon_for_bars(
                    cc.wifi_adapter_present,
                    cc.wifi_radio_on,
                    cc.wifi_connected,
                    cc.wifi_signal_bars,
                ),
                dimmed: !cc.wifi_adapter_present,
            }
        }
        ControlCenterSheetKind::Bluetooth => SheetHeaderMeta {
            title: strings.cc_bluetooth,
            subtitle: format_bluetooth_subtitle(cc),
            active: cc.bluetooth_available && cc.bluetooth_enabled,
            glyph: &BLUETOOTH_ICON,
            dimmed: !cc.bluetooth_available,
        },
        ControlCenterSheetKind::Sound => {
            let vol = cc.volume_percent.min(100);
            let subtitle = if cc.is_muted {
                strings.cc_muted.to_string()
            } else {
                format!("{vol}%")
            };
            SheetHeaderMeta {
                title: strings.cc_sound,
                subtitle,
                active: !cc.is_muted && vol > 0,
                glyph: if cc.is_muted || vol == 0 {
                    &SPEAKER_MUTED_ICON
                } else {
                    &SPEAKER_ICON
                },
                dimmed: false,
            }
        }
        ControlCenterSheetKind::StageManager => {
            let enabled = cc.stage_manager.as_ref().is_some_and(|s| s.enabled);
            SheetHeaderMeta {
                title: strings.cc_stage_manager,
                subtitle: if enabled {
                    strings.cc_on.to_string()
                } else {
                    strings.cc_off.to_string()
                },
                active: enabled,
                glyph: &CC_STAGE_MANAGER_ICON,
                dimmed: false,
            }
        }
        ControlCenterSheetKind::Screenshot => SheetHeaderMeta {
            title: strings.cc_shot_title,
            subtitle: strings.cc_shot_capture.to_string(),
            active: true,
            glyph: &CC_SCREENSHOT_ICON,
            dimmed: false,
        },
    }
}

fn handle_sheet_master_toggle(
    state: &mut PopoverState,
    kind: ControlCenterSheetKind,
    tx: &mut Tx,
) {
    match kind {
        ControlCenterSheetKind::Wired => state.trigger_wired_circle_toggle(Some(tx)),
        ControlCenterSheetKind::Wifi => state.trigger_wifi_circle_toggle(),
        ControlCenterSheetKind::Bluetooth => state.trigger_bluetooth_circle_toggle(),
        ControlCenterSheetKind::Sound => {
            if let PopoverContent::ControlCenter(inner) = &mut state.content {
                inner.is_muted = !inner.is_muted;
            }
            state
                .callbacks
                .emit_action(crate::popover::PopoverAction::ToggleMute);
        }
        ControlCenterSheetKind::StageManager => {
            if let PopoverContent::ControlCenter(inner) = &mut state.content
                && let Some(ref mut sm) = inner.stage_manager
            {
                sm.enabled = !sm.enabled;
            }
            state
                .callbacks
                .emit_action(crate::popover::PopoverAction::ToggleStageManager);
        }
        ControlCenterSheetKind::Screenshot => {
            state
                .callbacks
                .emit_action(crate::popover::PopoverAction::Dismiss);
            state
                .callbacks
                .emit_action(crate::popover::PopoverAction::ShotRegion);
        }
    }
}

fn render_sheet_header_row(
    standalone: bool,
    cc: &ControlCenterState,
    kind: ControlCenterSheetKind,
    dark: bool,
    emerald: Color,
    strings: &I18nStrings,
) -> El {
    let primary = fg_primary(dark);
    let secondary = fg_secondary(dark);
    let muted = fg_muted(dark);
    let meta = resolve_sheet_header_meta(cc, kind, strings);

    let master_toggle = el()
        .key("cc-sheet-master-toggle")
        .role("button")
        .label(meta.title)
        .size(
            CC_FLOATING_SHEET_HEADER_CIRCLE_DIP,
            CC_FLOATING_SHEET_HEADER_CIRCLE_DIP,
        )
        .radius(CC_FLOATING_SHEET_HEADER_CIRCLE_DIP * 0.5)
        .center()
        .fill(if meta.active {
            cc_medallion_blue()
        } else {
            cc_medallion_inactive(dark)
        })
        .border(
            1.0,
            if meta.active {
                Color::WHITE.alpha(0.22)
            } else if dark {
                Color::WHITE.alpha(0.10)
            } else {
                Color::BLACK.alpha(0.10)
            },
        )
        .opacity(if meta.dimmed { 0.52 } else { 1.0 })
        .hit()
        .on_press(move |state: &mut PopoverState, tx: &mut Tx| {
            handle_sheet_master_toggle(state, kind, tx);
        })
        .child(icon(meta.glyph, 17.0).color(if meta.active {
            Color::WHITE.alpha(0.98)
        } else {
            secondary
        }));

    let mut title = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(meta.title)
                .font(TextStyle::new(14.5, 660.0))
                .color(primary)
                .truncate(),
        )
        .child(
            text(meta.subtitle)
                .key("cc-sheet-header-subtitle")
                .font(TextStyle::new(11.0, 480.0))
                .color(muted)
                .truncate(),
        );
    if !standalone {
        title = title
            .key("cc-sheet-back")
            .role("button")
            .label(
                [
                    "返回控制中心",
                    "返回控制中心",
                    "返回控制中心",
                    "Back to Control Center",
                ][cc.locale.to_u8() as usize],
            )
            .hit()
            .on_press(|state: &mut PopoverState, tx: &mut Tx| {
                state.close_cc_floating_sheet(Some(tx));
            });
    }
    let mut header_row = row()
        .key("cc-sheet-header")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(master_toggle)
        .child(title);

    let status = if kind == ControlCenterSheetKind::Wired && cc.ethernet_tun_proxy_active {
        Some(
            row()
                .key("cc-wired-tun-badge")
                .transition(Transition::none())
                .h(20.0)
                .px(7.0)
                .gap(4.5)
                .center_y()
                .radius(10.0)
                .fill(emerald.alpha(0.16))
                .border(1.0, emerald.alpha(0.32))
                .child(el().size(5.5, 5.5).radius(2.75).fill(emerald))
                .child(
                    text(strings.cc_tun_proxy_active)
                        .font(TextStyle::new(9.8, 600.0))
                        .color(palette::tun_badge_text(dark)),
                ),
        )
    } else if (kind == ControlCenterSheetKind::Wifi && cc.wifi_scanning)
        || (kind == ControlCenterSheetKind::Bluetooth && cc.bluetooth_scanning_nearby)
    {
        Some(
            text(strings.cc_scanning)
                .key("cc-sheet-scanning-badge")
                .transition(Transition::none())
                .font(TextStyle::new(10.5, 520.0))
                .color(muted),
        )
    } else {
        None
    };

    if standalone {
        header_row=network_switch(header_row,kind,strings,dark);
        if let Some(status) = status {
            return col()
                .w_full()
                .gap(6.0)
                .child(header_row)
                .child(row().child(status));
        }
    } else if let Some(status) = status {
        return header_row.child(status);
    }
    header_row
}

fn network_switch(mut header_row: El, kind:ControlCenterSheetKind, strings:&I18nStrings,dark:bool)->El {
    let secondary=fg_secondary(dark);
    let muted=fg_muted(dark);
        let (key, label, next) = match kind {
            ControlCenterSheetKind::Wifi => (
                "cc-net-tab-wired",
                strings.cc_wired_network,
                ControlCenterSheetKind::Wired,
            ),
            ControlCenterSheetKind::Wired => (
                "cc-net-tab-wifi",
                strings.cc_wireless_network,
                ControlCenterSheetKind::Wifi,
            ),
            _ => return header_row,
        };
        header_row = header_row.child(
            row()
                .key(key)
                .role("button")
                .label(label)
                .h(26.0)
                .px(7.0)
                .gap(3.0)
                .center_y()
                .radius(13.0)
                .fill(palette::item_card_bg(dark, false))
                .hover(popover_hover_fill(dark))
                .hit()
                .on_press(move |state: &mut PopoverState| state.switch_cc_network_sheet(next))
                .child(
                    text(label)
                        .font(TextStyle::new(11.0, 540.0))
                        .color(secondary),
                )
                .child(icon(&CC_CHEVRON_RIGHT_ICON, 9.0).color(muted)),
        );
    header_row
}

fn render_sheet_settings_footer(
    kind: ControlCenterSheetKind,
    footer_label: &'static str,
    sep_color: Color,
    hover_bg: Color,
    secondary: Color,
    muted: Color,
) -> El {
    col()
        .key("cc-sheet-footer-wrap")
        .w_full()
        .gap(6.0)
        .child(el().w_full().h(1.0).fill(sep_color))
        .child(
            row()
                .key("cc-sheet-settings-footer")
                .role("button")
                .label(footer_label)
                .w_full()
                .h(30.0)
                .px(8.0)
                .center_y()
                .radius(8.0)
                .continuous_corners()
                .hover(hover_bg)
                .hit()
                .on_press(move |state: &mut PopoverState| {
                    let action = match kind {
                        ControlCenterSheetKind::Wired => {
                            Some(crate::popover::PopoverAction::OpenEthernetSettings)
                        }
                        ControlCenterSheetKind::Wifi => {
                            Some(crate::popover::PopoverAction::OpenWifiSettings)
                        }
                        ControlCenterSheetKind::Bluetooth => {
                            Some(crate::popover::PopoverAction::OpenBluetoothSettings)
                        }
                        ControlCenterSheetKind::Sound => {
                            Some(crate::popover::PopoverAction::OpenSoundSettings)
                        }
                        ControlCenterSheetKind::StageManager => None,
                        ControlCenterSheetKind::Screenshot => {
                            Some(crate::popover::PopoverAction::ShotOpenSettings)
                        }
                    };
                    if let Some(act) = action {
                        state.callbacks.emit_action(act);
                    }
                    state
                        .callbacks
                        .emit_action(crate::popover::PopoverAction::Dismiss);
                })
                .child(
                    text(footer_label)
                        .font(TextStyle::new(12.0, 520.0))
                        .color(secondary)
                        .truncate(),
                )
                .child(spacer())
                .child(icon(&CC_CHEVRON_RIGHT_ICON, 12.0).color(muted)),
        )
}

fn render_sheet_top_drag_zone(
    standalone: bool,
    cc: &ControlCenterState,
    kind: ControlCenterSheetKind,
    dark: bool,
    emerald: Color,
    strings: &I18nStrings,
) -> El {
    let grabber_row = row()
        .key("cc-sheet-grabber-bar")
        .w_full()
        .h(16.0)
        .center()
        .child(
            el().key("cc-sheet-grabber")
                .size(
                    CC_FLOATING_SHEET_GRABBER_W_DIP,
                    CC_FLOATING_SHEET_GRABBER_H_DIP,
                )
                .radius(CC_FLOATING_SHEET_GRABBER_H_DIP * 0.5)
                .fill(palette::sheet_grabber_bg(dark)),
        );

    let header_row = render_sheet_header_row(standalone, cc, kind, dark, emerald, strings);
    if standalone {
        return header_row.mt(10.0);
    }

    col()
        .key("cc-sheet-drag-zone")
        .w_full()
        .gap(8.0)
        .hit()
        .on_drag(
            |state: &mut PopoverState, d: &mut Drag, tx: &mut Tx| match d.phase {
                Phase::Down => {
                    state.sheet_push_up_dy = 0.0;
                }
                Phase::Move => {
                    if d.dy < 0.0 {
                        state.sheet_push_up_dy = d.dy.max(-44.0);
                        if d.dy <= -CC_SHEET_PUSH_UP_CLOSE_THRESHOLD_DIP {
                            state.close_cc_floating_sheet(Some(tx));
                        }
                    } else {
                        state.sheet_push_up_dy = 0.0;
                    }
                }
                Phase::Up => {
                    let dy = d.dy;
                    state.sheet_push_up_dy = 0.0;
                    if !d.cancelled() && dy <= -CC_SHEET_PUSH_UP_CLOSE_THRESHOLD_DIP {
                        state.close_cc_floating_sheet(Some(tx));
                    }
                }
            },
        )
        .child(grabber_row)
        .child(header_row)
}

#[allow(clippy::too_many_arguments)]
fn render_sheet_scroll_body(
    s: &PopoverState,
    cc: &ControlCenterState,
    kind: ControlCenterSheetKind,
    dark: bool,
    item_card_bg: Color,
    emerald: Color,
    reduce_transparency: bool,
    reduce_motion: bool,
) -> El {
    let hover_bg = popover_hover_fill(dark);
    let medallion_blue = cc_medallion_blue();
    let medallion_off = cc_medallion_inactive(dark);
    let caret_blue = accent_blue_for(dark);
    let content_list = match kind {
        ControlCenterSheetKind::Wired => {
            build_wired_sheet_content(s, cc, dark, item_card_bg, emerald)
        }
        ControlCenterSheetKind::Wifi => build_wifi_sheet_content(
            s,
            cc,
            dark,
            item_card_bg,
            hover_bg,
            medallion_blue,
            caret_blue,
        ),
        ControlCenterSheetKind::Bluetooth => build_bluetooth_sheet_content(
            cc,
            dark,
            item_card_bg,
            hover_bg,
            medallion_blue,
            medallion_off,
        ),
        ControlCenterSheetKind::Sound => build_sound_sheet_content(
            s,
            cc,
            dark,
            item_card_bg,
            hover_bg,
            medallion_blue,
            medallion_off,
            reduce_transparency,
            reduce_motion,
        ),
        ControlCenterSheetKind::StageManager => build_stage_manager_sheet_content(
            cc,
            dark,
            item_card_bg,
            hover_bg,
            medallion_blue,
            reduce_transparency,
        ),
        ControlCenterSheetKind::Screenshot => build_screenshot_sheet_content(
            cc,
            dark,
            item_card_bg,
            hover_bg,
            medallion_blue,
            medallion_off,
        ),
    };

    let mut scroll_body = col()
        .key("cc-sheet-scroll-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default());
    if s.sheet_anim.settled {
        scroll_body = scroll_body.scroll_fade(ScrollFade::feather(18.0));
    }
    scroll_body.child(content_list)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_cc_floating_sheet(
    s: &PopoverState,
    cc: &ControlCenterState,
    kind: ControlCenterSheetKind,
    sheet_progress: f32,
    dark: bool,
    scale: f32,
    reduce_transparency: bool,
    motion_profile: ShellMotionProfile,
) -> El {
    let strings = cc.locale.strings();
    let reduce_motion = motion_profile.reduce_motion;
    let secondary = fg_secondary(dark);
    let muted = fg_muted(dark);
    let hover_bg = popover_hover_fill(dark);
    let sep_color = popover_separator(dark);
    let (_, card_h) = compute_popover_size_dip(&s.content);

    let sheet_w = CC_FLOATING_SHEET_WIDTH_DIP;
    let sheet_h = card_h - 14.0;
    let target_x = (CONTROL_CENTER_WIDTH_DIP - sheet_w) * 0.5;
    let target_y = 7.0;

    // Expand from the tapped control and reverse the same transform on return.
    let [ox, oy, ow, oh] = s.sheet_origin_rect_dip;
    let remaining = if reduce_motion {
        0.0
    } else {
        1.0 - sheet_progress
    };
    let dx = (ox + ow * 0.5 - CONTROL_CENTER_WIDTH_DIP * 0.5) * remaining;
    let dy = (oy + oh * 0.5 - card_h * 0.5) * remaining + s.sheet_push_up_dy.min(0.0) * 0.65;
    let zoom = 1.0 - 0.48 * remaining;
    let sheet_opacity = ((sheet_progress - 0.15) / 0.7).clamp(0.0, 1.0);
    let item_card_bg = palette::item_card_bg(dark, reduce_transparency);
    let emerald = palette::emerald();

    let top_drag_zone = render_sheet_top_drag_zone(
        matches!(s.content, PopoverContent::NetworkMenu(_)),
        cc,
        kind,
        dark,
        emerald,
        strings,
    );
    let scroll_body = render_sheet_scroll_body(
        s,
        cc,
        kind,
        dark,
        item_card_bg,
        emerald,
        reduce_transparency,
        reduce_motion,
    );

    let footer_label = match kind {
        ControlCenterSheetKind::Wired => Some(strings.cc_open_ethernet_settings),
        ControlCenterSheetKind::Wifi => Some(strings.cc_open_wifi_settings),
        ControlCenterSheetKind::Bluetooth => Some(strings.cc_open_bluetooth_settings),
        ControlCenterSheetKind::Sound => Some(strings.cc_open_sound_settings),
        ControlCenterSheetKind::StageManager | ControlCenterSheetKind::Screenshot => None,
    };
    let settings_footer = footer_label
        .map(|lbl| render_sheet_settings_footer(kind, lbl, sep_color, hover_bg, secondary, muted));

    let sheet_inner = col()
        .key("cc-floating-sheet-inner")
        .w_full()
        .h_full()
        .px(12.0)
        .pt(4.0)
        .pb(10.0)
        .gap(8.0)
        .radius(CC_FLOATING_SHEET_RADIUS_DIP)
        .child(top_drag_zone)
        .child(el().w_full().h(1.0).fill(sep_color))
        .child(scroll_body)
        .children(settings_footer);

    let sheet_opacity_clamped = if sheet_opacity >= 0.99 {
        1.0
    } else {
        sheet_opacity
    };
    let sheet_style = s.surface_style().with_tinted(cc.glass_tinted);
    let sheet_fill = if !reduce_transparency && sheet_style.is_liquid_glass() {
        Color::TRANSPARENT
    } else {
        crate::colors::popover_card_fill_accessible(dark, true)
            .alpha(super::editor::tile_alpha(cc, reduce_transparency))
    };
    let mut sheet_base = col()
        .key("cc-floating-sheet")
        .absolute(target_x, target_y)
        .size(sheet_w, sheet_h)
        .radius(CC_FLOATING_SHEET_RADIUS_DIP)
        .continuous_corners()
        .fill(sheet_fill)
        .offset_motion(Anim::INSTANT)
        .motion(Spring::NONE)
        .instant_entrances()
        .transition(Transition::none());
    sheet_base = if matches!(s.content, PopoverContent::ControlCenter(_)) {
        sheet_base
            .live_scale(&s.sheet_live_scale)
            .live_offset(&s.sheet_live_offset)
            .live_opacity(&s.sheet_live_opacity)
    } else {
        sheet_base
            .scale(zoom)
            .offset(dx, dy)
            .opacity(sheet_opacity_clamped)
    };

    apply_popover_dual_hairline_bezel_with_accessibility(
        super::bento_card_frame(
            sheet_base,
            dark,
            false,
            reduce_transparency,
            sheet_style,
        ),
        scale,
        dark,
        reduce_transparency,
    )
    .child(sheet_inner)
}

/// Both entry points render one sheet, including the optical material, scroll
/// viewport, password editor and settings action. Only the navigation differs.
pub(in crate::popover) fn network_menu_body(
    s: &PopoverState,
    net: &NetworkMenuState,
    dark: bool,
    scale: f32,
    motion_profile: ShellMotionProfile,
) -> El {
    let kind = match net.active_tab {
        NetworkMenuTab::Wifi => ControlCenterSheetKind::Wifi,
        NetworkMenuTab::Wired => ControlCenterSheetKind::Wired,
    };
    el().key("popover-network-menu")
        .w_full()
        .h_full()
        .child(build_cc_floating_sheet(
            s,
            &net.cc,
            kind,
            1.0,
            dark,
            scale,
            s.reduce_transparency,
            motion_profile,
        ))
}
