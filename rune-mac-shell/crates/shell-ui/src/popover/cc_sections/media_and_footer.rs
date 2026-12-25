use rune::{Color, El, Icon, Spring, TextStyle, col, el, icon, memo, row, spacer, text};

use crate::colors::{cc_music_gradient, cc_telemetry_divider_color, cc_telemetry_green};
use crate::motion::GLASS_PRESS_PILL_SCALE;
use crate::tokens::{
    CC_BENTO_COL_W_DIP, CC_BENTO_ROW1_HEIGHT_DIP, CC_DESKTOP_PILL_W_DIP, CC_FOOTER_HEIGHT_DIP,
    CC_FULL_CARD_HEIGHT_DIP, CC_GAP_DIP, CC_MODULE_RADIUS_DIP, CC_TELEMETRY_PILL_W_DIP,
};

use super::super::icons::{
    DESKTOP_TOGGLE_ICON, MEDIA_NEXT_ICON, MEDIA_PAUSE_ICON, MEDIA_PLAY_ICON, MEDIA_PREV_ICON,
    MUSIC_NOTE_ICON,
};
use super::super::model::{ControlCenterState, PopoverContent, PopoverState};
use super::{CcThemeContext, bento_card_frame, palette};

fn render_media_transport_btn(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    enabled: bool,
    on_press: fn(&mut PopoverState),
    ctx: &CcThemeContext,
) -> El {
    let transport_hover = palette::media_transport_hover(ctx.dark);
    let mut disc = el()
        .key(key)
        .role("button")
        .label(label)
        .size(28.0, 28.0)
        .radius(14.0)
        .fill(Color::TRANSPARENT);
    if enabled && !ctx.lock_other_controls && !ctx.sheet_open {
        disc = disc
            .hover(transport_hover)
            .press(ctx.pill_press)
            .press_scale(if ctx.reduce_motion {
                1.0
            } else {
                GLASS_PRESS_PILL_SCALE
            })
            .press_motion(ctx.press_down_anim, ctx.press_up_anim);
    }
    let disc = disc.hit().on_press(on_press);
    el().key(format!("{key}-wrap"))
        .size(28.0, 28.0)
        .child(disc)
        .child(
            el().key(format!("{key}-icon"))
                .absolute(0.0, 0.0)
                .size(28.0, 28.0)
                .center()
                .inert()
                .child(icon(glyph, 13.5).motion(Spring::NONE).color(if enabled {
                    ctx.primary
                } else {
                    ctx.muted.alpha(0.45)
                })),
        )
}

fn media_labels(cc: &ControlCenterState) -> (&str, &str) {
    let strings = cc.locale.strings();
    let media_title = cc
        .media_title
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(strings.cc_not_playing);
    let media_artist = cc
        .media_artist
        .as_deref()
        .filter(|a| !a.trim().is_empty())
        .unwrap_or(strings.cc_media_subtitle);

    (media_title, media_artist)
}

pub(super) fn build_media_card(cc: &ControlCenterState, ctx: &CcThemeContext, paired: bool) -> El {
    let (media_title, media_artist) = media_labels(cc);
    let strings = cc.locale.strings();
    memo(
        "cc-media-card",
        (
            ctx.tile_ver,
            paired,
            media_title,
            media_artist,
            cc.media_is_playing,
            cc.media_can_prev,
            cc.media_can_next,
        ),
        || {
            let (music_top, music_bot) = cc_music_gradient();
            let art_size = if paired { 46.0 } else { 40.0 };
            let art_tile = el()
                .key("cc-media-art")
                .size(art_size, art_size)
                .center()
                .radius(10.0)
                .continuous_corners()
                .gradient(music_top, music_bot)
                .border(1.0, Color::WHITE.alpha(0.20))
                .child(icon(&MUSIC_NOTE_ICON, art_size * 0.48).color(Color::WHITE.alpha(0.96)));

            let prev_btn = render_media_transport_btn(
                "cc-media-prev",
                strings.cc_prev_track,
                &MEDIA_PREV_ICON,
                cc.media_can_prev,
                |state: &mut PopoverState| {
                    if state.active_slider_drag || state.active_floating_sheet.is_some() {
                        return;
                    }
                    if !matches!(
                        &state.content,
                        PopoverContent::ControlCenter(inner) if inner.media_can_prev
                    ) {
                        return;
                    }
                    state
                        .callbacks
                        .emit_action(crate::popover::PopoverAction::MediaPrev);
                },
                ctx,
            );
            let play_pause_btn = render_media_transport_btn(
                "cc-media-play-pause",
                if cc.media_is_playing {
                    strings.cc_pause
                } else {
                    strings.cc_play
                },
                if cc.media_is_playing {
                    &MEDIA_PAUSE_ICON
                } else {
                    &MEDIA_PLAY_ICON
                },
                true,
                |state: &mut PopoverState| {
                    if state.active_slider_drag || state.active_floating_sheet.is_some() {
                        return;
                    }
                    if let PopoverContent::ControlCenter(inner) = &mut state.content {
                        inner.media_is_playing = !inner.media_is_playing;
                    }
                    state
                        .callbacks
                        .emit_action(crate::popover::PopoverAction::MediaPlayPause);
                },
                ctx,
            );
            let next_btn = render_media_transport_btn(
                "cc-media-next",
                strings.cc_next_track,
                &MEDIA_NEXT_ICON,
                cc.media_can_next,
                |state: &mut PopoverState| {
                    if state.active_slider_drag || state.active_floating_sheet.is_some() {
                        return;
                    }
                    if !matches!(
                        &state.content,
                        PopoverContent::ControlCenter(inner) if inner.media_can_next
                    ) {
                        return;
                    }
                    state
                        .callbacks
                        .emit_action(crate::popover::PopoverAction::MediaNext);
                },
                ctx,
            );

            let (card, metadata, transport) = if paired {
                (
                    col()
                        .size(CC_BENTO_COL_W_DIP, CC_BENTO_ROW1_HEIGHT_DIP)
                        .padding(12.0)
                        .gap(7.0),
                    col().w_full().min_w(0.0).gap(1.0),
                    row().w_full().center().gap(11.0),
                )
            } else {
                (
                    row()
                        .w_full()
                        .h(CC_FULL_CARD_HEIGHT_DIP)
                        .px(10.0)
                        .gap(10.0)
                        .center_y(),
                    col().grow(1.0).shrink().min_w(0.0).gap(2.0),
                    row().gap(2.0).center_y(),
                )
            };
            bento_card_frame(
                card.key("cc-media-card")
                    .radius(CC_MODULE_RADIUS_DIP)
                    .continuous_corners()
                    .fill(ctx.card_bg),
                ctx.dark,
                false,
                ctx.reduce_transparency,
                ctx.surface_style,
            )
            .child(art_tile)
            .child(
                metadata
                    .child(
                        text(media_title)
                            .key("cc-media-title")
                            .font(TextStyle::new(12.5, 620.0))
                            .color(ctx.primary)
                            .truncate(),
                    )
                    .child(
                        text(media_artist)
                            .key("cc-media-artist")
                            .font(TextStyle::new(10.5, 460.0))
                            .color(ctx.muted)
                            .truncate(),
                    ),
            )
            .child(
                transport
                    .child(prev_btn)
                    .child(play_pause_btn)
                    .child(next_btn),
            )
        },
    )
}

fn render_telemetry_metric(
    key: &'static str,
    label: &'static str,
    pct: u8,
    bar_color: Color,
    mini_bar_w: f32,
    ctx: &CcThemeContext,
) -> El {
    let clamped = pct.min(100);
    let fill_w = (mini_bar_w * (f32::from(clamped) / 100.0)).clamp(3.0, mini_bar_w);
    col()
        .key(key)
        .w(mini_bar_w)
        .gap(3.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(label)
                        .font(TextStyle::new(10.0, 580.0))
                        .color(ctx.muted),
                )
                .child(spacer())
                .child(
                    text(format!("{clamped}%"))
                        .font(TextStyle::new(10.5, 640.0).features("'tnum' 1"))
                        .color(ctx.primary),
                ),
        )
        .child(
            el().w(mini_bar_w)
                .h(3.5)
                .radius(1.75)
                .fill(palette::telemetry_bar_trough(ctx.dark))
                .child(el().size(fill_w, 3.5).radius(1.75).fill(bar_color)),
        )
}

pub(super) fn build_footer_row(cc: &ControlCenterState, ctx: &CcThemeContext) -> El {
    let strings = cc.locale.strings();
    memo(
        "cc-footer-row",
        (
            ctx.tile_ver,
            cc.cpu_percent,
            cc.memory_percent,
            cc.desktop_icons_visible,
        ),
        || {
            let mini_bar_w = (CC_TELEMETRY_PILL_W_DIP - 18.0 - 17.0) * 0.5;
            let telemetry_pill = bento_card_frame(
                row()
                    .key("cc-telemetry-row")
                    .w(CC_TELEMETRY_PILL_W_DIP)
                    .h(CC_FOOTER_HEIGHT_DIP)
                    .px(9.0)
                    .gap(8.0)
                    .center_y()
                    .radius(CC_MODULE_RADIUS_DIP)
                    .continuous_corners()
                    .fill(ctx.card_bg),
                ctx.dark,
                false,
                ctx.reduce_transparency,
                ctx.surface_style,
            )
            .child(render_telemetry_metric(
                "cc-cpu-badge",
                strings.cc_cpu,
                cc.cpu_percent,
                cc_telemetry_green(),
                mini_bar_w,
                ctx,
            ))
            .child(
                el().size(1.0, 16.0)
                    .fill(cc_telemetry_divider_color(ctx.dark)),
            )
            .child(render_telemetry_metric(
                "cc-mem-badge",
                strings.cc_mem,
                cc.memory_percent,
                ctx.medallion_blue,
                mini_bar_w,
                ctx,
            ));

            let desktop = bento_card_frame(
                row()
                    .key("cc-toggle-desktop-icons")
                    .role("button")
                    .label(strings.cc_desktop_icons)
                    .size(CC_DESKTOP_PILL_W_DIP, CC_FOOTER_HEIGHT_DIP)
                    .gap(5.0)
                    .radius(CC_FOOTER_HEIGHT_DIP * 0.5)
                    .continuous_corners()
                    .px(8.0)
                    .center()
                    .fill(if cc.desktop_icons_visible {
                        ctx.card_active_bg
                    } else {
                        ctx.card_bg
                    })
                    .hover(ctx.hover_bg)
                    .press(ctx.pill_press),
                ctx.dark,
                cc.desktop_icons_visible,
                ctx.reduce_transparency,
                ctx.surface_style,
            )
            .child(
                icon(&DESKTOP_TOGGLE_ICON, 16.0).color(if cc.desktop_icons_visible {
                    ctx.medallion_blue
                } else {
                    ctx.secondary
                }),
            )
            .child(
                text(strings.cc_desktop_icons)
                    .font(TextStyle::new(11.0, 550.0))
                    .color(ctx.primary)
                    .truncate(),
            )
            .on_press(|s: &mut PopoverState| {
                if s.active_slider_drag || s.active_floating_sheet.is_some() {
                    return;
                }
                if let Some(cc) = s.control_center_mut() {
                    cc.desktop_icons_visible = !cc.desktop_icons_visible;
                }
                s.callbacks
                    .emit_action(crate::popover::PopoverAction::ToggleDesktopIcons);
            });
            row()
                .key("cc-footer-row")
                .w_full()
                .h(CC_FOOTER_HEIGHT_DIP)
                .gap(CC_GAP_DIP)
                .center_y()
                .child(telemetry_pill)
                .child(desktop)
        },
    )
}
