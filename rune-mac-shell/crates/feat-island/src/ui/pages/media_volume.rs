//! Inline volume slider and per-application WASAPI mixer panel for the Media island.

use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, Spring, SurfaceFit, TextStyle, col, el, icon, row, text};
use shell_island_core::{AudioAppSessionEntry, IslandAction};

use shell_ui::colors::{IslandPalette, island_rgb_color};
use nano_i18n::UiLocale;
use crate::ui::copy::IslandCopy;
use nano_i18n::island::loc4;
use crate::ui::state::{IslandMediaActivity, NanoIslandState, format_media_time};

use super::{
    drag_app_volume, drag_media_volume, press_hub_action, wheel_app_volume, wheel_media_volume,
    wheel_scroll_list,
};

pub(super) fn render_inline_volume_bar(
    volume_01: f32,
    muted: bool,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let level = if muted { 0.0 } else { volume_01.clamp(0.0, 1.0) };
    let pct = format!("{}%", (volume_01.clamp(0.0, 1.0) * 100.0).round() as u32);
    let mut track = row()
        .key("island-media-vol-track")
        .w_full()
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(palette.progress_track);
    if level >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(4.0)
                .radius(2.0)
                .fill(palette.progress_fill)
                .motion(Spring::NONE),
        );
    } else if level > 0.005 {
        track = track
            .child(
                el().grow(level)
                    .h(4.0)
                    .radius(2.0)
                    .fill(palette.progress_fill)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - level).h(4.0));
    }

    row()
        .key("island-media-inline-volume")
        .w_full()
        .h(22.0)
        .px(6.0)
        .gap(7.0)
        .radius(8.0)
        .fill(palette.card_subtle_bg)
        .center_y()
        .on_wheel_handler(wheel_media_volume())
        .child(
            el().key("island-media-mute-toggle")
                .role("button")
                .label(if muted {
                    loc4(locale, "取消静音", "取消靜音", "取消靜音", "Unmute")
                } else {
                    loc4(locale, "静音", "靜音", "靜音", "Mute")
                })
                .size(18.0, 18.0)
                .radius(5.0)
                .hover(palette.pill_button_bg)
                .center()
                .hit()
                .on_press(press_hub_action(IslandAction::MediaToggleMute))
                .child(
                    icon(
                        if muted {
                            &MacIcon::SPEAKER_SLASH
                        } else {
                            &MacIcon::SPEAKER_WAVE
                        },
                        11.5,
                    )
                    .color(if muted {
                        palette.accent_danger
                    } else {
                        palette.text_primary
                    }),
                ),
        )
        .child(
            el().key("island-media-vol-slider")
                .role("slider")
                .label(loc4(locale, "媒体音量", "媒體音量", "媒體音量", "Media Volume"))
                .grow(1.0)
                .h(16.0)
                .center_y()
                .hit()
                .on_drag_handler(drag_media_volume())
                .child(track),
        )
        .child(
            text(pct)
                .font(TextStyle::new(10.0, 600.0).features("'tnum' 1"))
                .color(if muted {
                    palette.text_muted
                } else {
                    palette.text_secondary
                }),
        )
}


fn render_app_mixer_row(
    session: &AudioAppSessionEntry,
    idx: usize,
    accent: Color,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let level = if session.muted {
        0.0
    } else {
        session.volume_01.clamp(0.0, 1.0)
    };
    let pct = format!("{}%", (session.volume_01.clamp(0.0, 1.0) * 100.0).round() as u32);
    let fill_color = if session.is_current_media {
        accent
    } else {
        palette.progress_fill
    };
    let mut track = row()
        .key(format!("island-mixer-track-{idx}"))
        .w_full()
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(palette.progress_track);
    if level >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(3.5)
                .radius(1.75)
                .fill(fill_color)
                .motion(Spring::NONE),
        );
    } else if level > 0.005 {
        track = track
            .child(
                el().grow(level)
                    .h(3.5)
                    .radius(1.75)
                    .fill(fill_color)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - level).h(3.5));
    }

    row()
        .key(format!("island-mixer-row-{idx}"))
        .w_full()
        .h(22.0)
        .px(6.0)
        .gap(6.0)
        .radius(6.0)
        .fill(if session.is_current_media {
            palette.pill_button_bg
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if session.is_current_media {
                accent.alpha(0.38)
            } else {
                Color::TRANSPARENT
            },
        )
        .center_y()
        .on_wheel_handler(wheel_app_volume(session.group_id, session.volume_01))
        .child(
            el().key(format!("island-mixer-mute-{idx}"))
                .role("button")
                .label(format!(
                    "{} {}",
                    if session.muted {
                        loc4(locale, "取消静音", "取消靜音", "取消靜音", "Unmute")
                    } else {
                        loc4(locale, "静音", "靜音", "靜音", "Mute")
                    },
                    session.name
                ))
                .size(16.0, 16.0)
                .radius(4.0)
                .hover(palette.pill_button_bg)
                .center()
                .hit()
                .on_press(press_hub_action(IslandAction::MediaToggleAppMute(
                    session.group_id,
                )))
                .child(
                    icon(
                        if session.muted {
                            &MacIcon::SPEAKER_SLASH
                        } else {
                            &MacIcon::SPEAKER_WAVE
                        },
                        10.5,
                    )
                    .color(if session.muted {
                        palette.accent_danger
                    } else if session.is_current_media {
                        accent
                    } else {
                        palette.text_secondary
                    }),
                ),
        )
        .child(
            text(&session.name)
                .font(TextStyle::new(10.0, if session.is_current_media { 640.0 } else { 520.0 }))
                .color(if session.muted {
                    palette.text_muted
                } else {
                    palette.text_primary
                })
                .w(66.0)
                .truncate(),
        )
        .child(
            el().key(format!("island-mixer-slider-{idx}"))
                .role("slider")
                .label(format!(
                    "{} {}",
                    session.name,
                    loc4(locale, "音量", "音量", "音量", "Volume")
                ))
                .grow(1.0)
                .h(14.0)
                .center_y()
                .hit()
                .on_drag_handler(drag_app_volume(session.group_id))
                .child(track),
        )
        .child(
            text(pct)
                .font(TextStyle::new(9.5, 600.0).features("'tnum' 1"))
                .color(if session.muted {
                    palette.text_muted
                } else {
                    palette.text_secondary
                })
                .w(28.0),
        )
}

pub(super) fn render_compact_now_playing_strip(
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let title = media
        .map(|m| m.title.trim())
        .filter(|v| !v.is_empty())
        .unwrap_or(copy.not_playing);
    let artist = media
        .map(|m| m.artist.trim())
        .filter(|v| !v.is_empty())
        .unwrap_or("");
    let mini_art = if let Some(px) = media.and_then(|m| m.thumbnail.as_ref()) {
        el().key("island-media-v3-mini-art")
            .size(28.0, 28.0)
            .radius(7.0)
            .continuous_corners()
            .clip_rounded(7.0)
            .pixels_fit(px, SurfaceFit::Fit)
            .motion(Spring::NONE)
    } else {
        let grad_top = island_rgb_color([168, 85, 247], 1.0);
        let grad_bot = island_rgb_color([236, 72, 153], 1.0);
        el().key("island-media-v3-mini-art-fallback")
            .size(28.0, 28.0)
            .radius(7.0)
            .continuous_corners()
            .gradient(grad_top, grad_bot)
            .center()
            .child(icon(&MacIcon::MUSIC_NOTE, 13.0).color(Color::WHITE))
    };

    let mut info = row()
        .key("island-media-v3-mini-strip")
        .w_full()
        .h(30.0)
        .gap(8.0)
        .center_y()
        .child(mini_art)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(title)
                        .font(TextStyle::new(11.5, 650.0))
                        .color(palette.text_primary)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(artist)
                        .font(TextStyle::new(9.5, 500.0))
                        .color(palette.text_secondary)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );

    if let Some(m) = media
        && m.duration_secs > 0
    {
        let time_str = format!(
            "{} / {}",
            format_media_time(m.elapsed_secs),
            format_media_time(m.duration_secs)
        );
        info = info.child(
            text(time_str)
                .font(TextStyle::new(9.5, 580.0).features("'tnum' 1"))
                .color(palette.text_muted),
        );
    }
    info
}

pub(super) fn render_volume_mixer_panel(
    s: &NanoIslandState,
    volume_01: f32,
    muted: bool,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    let locale = s.locale;
    let sessions = &s.hub.audio_sessions;
    if sessions.is_empty() {
        return render_inline_volume_bar(volume_01, muted, palette, locale);
    }

    let mut list = col().key("island-media-mixer-list").w_full().gap(3.0);
    for (idx, session) in sessions.iter().take(6).enumerate() {
        list = list.child(render_app_mixer_row(session, idx, accent, palette, locale));
    }

    col()
        .key("island-media-volume-mixer")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(render_inline_volume_bar(volume_01, muted, palette, locale))
        .child(
            col()
                .key("island-media-mixer-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(4.0)
                .py(4.0)
                .radius(9.0)
                .fill(palette.card_subtle_bg)
                .scroll(ScrollSpec::default())
                .hit()
                .on_wheel_handler(wheel_scroll_list("island-media-mixer-scroll"))
                .child(list),
        )
}
