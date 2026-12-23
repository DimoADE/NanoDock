//! NanoIsland v3 Page 1: Media & Synced Lyrics (Figure 2 split layout).
//!
//! Pure declarative Rune UI (zero inline `srgb_rgba`, zero `unsafe`).

use macos_kit::icons::MacIcon;
use rune::{
    Color, El, Icon, ScrollSpec, Spring, SurfaceFit, TextStyle, TxHandler, col, el, icon, row,
    spacer, text,
};
use shell_island_core::{AudioAppSessionEntry, IslandAction};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;
use crate::island::capsule::render_waveform_bars_ex;
use crate::island::copy::{IslandCopy, island_copy, loc4};
use crate::island::state::{
    IslandHudKind, IslandMediaActivity, NanoIslandState, format_media_time,
};

use super::{
    drag_app_volume, drag_media_seek, drag_media_volume, press_hub_action, press_media_next,
    press_media_play_pause, press_media_prev, press_toggle_lyrics, press_toggle_media_volume,
    wheel_app_volume, wheel_media_volume,
};

#[inline]
fn resolve_media_accent(s: &NanoIslandState, palette: &IslandPalette) -> Color {
    s.hub
        .album_accent_rgb
        .map_or(palette.accent_media, |rgb| island_rgb_color(rgb, 0.96))
}

#[inline]
fn resolve_volume_state(s: &NanoIslandState) -> (f32, bool) {
    if let Some(media) = &s.media {
        let v = if media.volume_01.is_finite() {
            media.volume_01.clamp(0.0, 1.0)
        } else {
            0.7
        };
        return (v, media.muted || v <= 0.005);
    }
    if let Some(hud) = &s.system_hud
        && hud.kind == IslandHudKind::Volume
        && let Some(level) = hud.level_01
        && level.is_finite()
    {
        let v = level.clamp(0.0, 1.0);
        return (v, v <= 0.005);
    }
    (0.7, false)
}

fn render_top_status(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    let clock = s.hub.clock_text.trim();
    let playing = media.is_some_and(|m| m.playing);
    let (levels, real_fft) = match s.live_audio_levels {
        Some(real) if playing => (real, true),
        _ => (media.map_or([0.22; 4], |m| m.audio_levels), false),
    };
    let mut bar = row()
        .key("island-media-v3-top-status")
        .w_full()
        .h(16.0)
        .gap(6.0)
        .center_y();
    if !clock.is_empty() {
        bar = bar.child(
            text(clock)
                .font(TextStyle::new(10.5, 620.0).features("'tnum' 1"))
                .color(palette.text_secondary)
                .motion(Spring::NONE),
        );
    }
    if let Some(src) = media
        .map(|m| m.source_label.trim())
        .filter(|v| !v.is_empty())
    {
        bar = bar.child(
            text(src)
                .font(TextStyle::new(10.0, 500.0))
                .color(palette.text_muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    }
    bar.child(spacer()).child(render_waveform_bars_ex(
        levels,
        s.waveform_phase,
        playing,
        real_fft,
        s.reduce_motion,
        12.0,
        if playing { accent } else { palette.text_muted },
    ))
}

fn render_album_art(media: Option<&IslandMediaActivity>) -> El {
    if let Some(px) = media.and_then(|m| m.thumbnail.as_ref()) {
        return el()
            .key("island-media-v2-art")
            .size(44.0, 44.0)
            .radius(10.0)
            .continuous_corners()
            .clip_rounded(10.0)
            .pixels_fit(px, SurfaceFit::Fit)
            .motion(Spring::NONE);
    }
    // Figure 2 purple-pink gradient fallback + crisp white music note.
    let grad_top = island_rgb_color([168, 85, 247], 1.0);
    let grad_bot = island_rgb_color([236, 72, 153], 1.0);
    el().key("island-media-v2-art-fallback")
        .size(44.0, 44.0)
        .radius(10.0)
        .continuous_corners()
        .gradient(grad_top, grad_bot)
        .center()
        .child(icon(&MacIcon::MUSIC_NOTE, 20.0).color(Color::WHITE))
}

fn render_seek_bar(
    elapsed: u32,
    duration: u32,
    progress_01: f32,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let clamped = if progress_01.is_finite() {
        progress_01.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut track = row()
        .key("island-media-v2-progress-track")
        .w_full()
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(palette.progress_track);
    if clamped >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(3.5)
                .radius(1.75)
                .fill(palette.progress_fill)
                .motion(Spring::NONE),
        );
    } else if clamped > 0.005 {
        track = track
            .child(
                el().grow(clamped)
                    .h(3.5)
                    .radius(1.75)
                    .fill(palette.progress_fill)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - clamped).h(3.5));
    }

    let remaining_text = if duration == 0 {
        "--:--".to_owned()
    } else {
        format!("-{}", format_media_time(duration.saturating_sub(elapsed)))
    };

    let slider_hit = el()
        .key("island-media-v2-seek-hit")
        .role("slider")
        .label(loc4(
            locale,
            "播放进度条",
            "播放進度條",
            "播放進度條",
            "Playback Seek Bar",
        ))
        .w_full()
        .h(14.0)
        .center_y()
        .hit()
        .on_drag_handler(drag_media_seek())
        .child(track);

    col()
        .key("island-media-v2-progress")
        .w_full()
        .gap(2.0)
        .child(slider_hit)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(format_media_time(elapsed))
                        .font(TextStyle::new(10.0, 540.0).features("'tnum' 1"))
                        .color(palette.text_secondary)
                        .motion(Spring::NONE),
                )
                .child(spacer())
                .child(
                    text(remaining_text)
                        .font(TextStyle::new(10.0, 540.0).features("'tnum' 1"))
                        .color(palette.text_secondary)
                        .motion(Spring::NONE),
                ),
        )
}

fn render_left_player_pane(
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    locale: UiLocale,
) -> El {
    let (title, subtitle, progress, elapsed, duration) = match media {
        Some(m) => {
            let sub = match (m.artist.trim(), m.source_label.trim(), m.album.trim()) {
                ("", "", "") => copy.now_playing.to_owned(),
                (a, "", "") => a.to_owned(),
                (a, src, _) if !a.is_empty() && !src.is_empty() => format!("{a} · {src}"),
                (a, _, alb) if !a.is_empty() && !alb.is_empty() => format!("{a} · {alb}"),
                ("", src, "") => src.to_owned(),
                ("", "", alb) => alb.to_owned(),
                ("", src, alb) => format!("{alb} · {src}"),
                (a, _, _) => a.to_owned(),
            };
            let title_str = if m.title.trim().is_empty() {
                copy.now_playing.to_owned()
            } else {
                m.title.clone()
            };
            (title_str, sub, m.progress_01, m.elapsed_secs, m.duration_secs)
        }
        None => (
            copy.not_playing.to_owned(),
            copy.empty_idle.to_owned(),
            0.0,
            0,
            0,
        ),
    };

    col()
        .key("island-media-left-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .gap(8.0)
        .center_y()
        .child(
            row()
                .w_full()
                .gap(9.0)
                .center_y()
                .child(render_album_art(media))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.5)
                        .child(
                            text(title)
                                .font(TextStyle::new(12.5, 680.0))
                                .color(palette.text_primary)
                                .truncate(),
                        )
                        .child(
                            text(subtitle)
                                .font(TextStyle::new(11.0, 480.0))
                                .color(palette.text_muted)
                                .truncate(),
                        ),
                ),
        )
        .child(render_seek_bar(elapsed, duration, progress, palette, locale))
}

fn render_offset_pill(
    key: &'static str,
    label: &'static str,
    a11y: &'static str,
    delta_ms: i32,
    palette: &IslandPalette,
) -> El {
    el().key(key)
        .role("button")
        .label(a11y)
        .px(4.5)
        .py(1.5)
        .radius(5.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::MediaAdjustLyricOffsetMs(
            delta_ms,
        )))
        .child(
            text(label)
                .font(TextStyle::new(9.0, 560.0).features("'tnum' 1"))
                .color(palette.text_muted),
        )
}

fn render_lyric_offset_bar(offset_ms: i32, palette: &IslandPalette, locale: UiLocale) -> El {
    let mut offset_row = row()
        .key("island-media-lyric-offset-bar")
        .w_full()
        .gap(3.0)
        .center_y()
        .child(spacer())
        .child(render_offset_pill(
            "island-media-lyric-offset-minus",
            "-0.5s",
            loc4(locale, "歌词提前 0.5 秒", "歌詞提前 0.5 秒", "歌詞提前 0.5 秒", "Lyrics -0.5s"),
            -500,
            palette,
        ));
    if offset_ms != 0 {
        let sign = if offset_ms > 0 { "+" } else { "" };
        offset_row = offset_row.child(
            text(format!("{sign}{:.1}s", offset_ms as f32 / 1000.0))
                .font(TextStyle::new(9.0, 600.0).features("'tnum' 1"))
                .color(palette.text_secondary),
        );
    }
    offset_row.child(render_offset_pill(
        "island-media-lyric-offset-plus",
        "+0.5s",
        loc4(locale, "歌词延后 0.5 秒", "歌詞延後 0.5 秒", "歌詞延後 0.5 秒", "Lyrics +0.5s"),
        500,
        palette,
    ))
}

fn render_lyrics_lines_body(
    media: Option<&IslandMediaActivity>,
    current_font: f32,
    empty_label: &'static str,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    if media.is_some_and(|m| m.lyric_loading) {
        return col().w_full().grow(1.0).center().child(
            text(loc4(locale, "正在查找歌词…", "正在搜尋歌詞…", "正在搜尋歌詞…", "Searching lyrics…"))
                .font(TextStyle::new(11.0, 520.0))
                .color(palette.text_muted),
        );
    }
    if let Some(err) = media
        .and_then(|m| m.lyric_error.as_deref())
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        return col()
            .key("island-media-lyric-retry")
            .role("button")
            .label(loc4(locale, "重试加载歌词", "重試載入歌詞", "重試載入歌詞", "Retry lyrics"))
            .w_full().grow(1.0).gap(3.0).radius(8.0).hover(palette.card_subtle_bg).center().hit()
            .on_press(press_hub_action(IslandAction::MediaRetryLyrics))
            .child(text(err).font(TextStyle::new(10.5, 520.0)).color(palette.text_muted).truncate())
            .child(text(loc4(locale, "点击重试", "點擊重試", "點擊重試", "Tap to retry")).font(TextStyle::new(10.0, 600.0)).color(palette.accent_media));
    }
    if let Some(m) = media.filter(|m| !m.lyric_line.trim().is_empty()) {
        let mut lines = col()
            .key("island-media-v2-lyrics-stage")
            .w_full().grow(1.0).gap(4.0).center_y();
        if !m.lyric_prev_line.trim().is_empty() {
            lines = lines.child(text(m.lyric_prev_line.trim()).font(TextStyle::new(10.0, 460.0)).color(palette.text_muted.alpha(0.72)).truncate());
        }
        lines = lines.child(
            text(m.lyric_line.trim())
                .key("island-media-v2-lyric-text")
                .font(TextStyle::new(current_font, 700.0))
                .color(palette.text_primary)
                .wrap(),
        );
        if !m.lyric_next_line.trim().is_empty() {
            lines = lines.child(text(m.lyric_next_line.trim()).font(TextStyle::new(10.0, 460.0)).color(palette.text_muted.alpha(0.72)).truncate());
        }
        return lines;
    }
    el().key("island-media-lyric-empty-retry")
        .role("button")
        .label(loc4(locale, "重试查找歌词", "重試搜尋歌詞", "重試搜尋歌詞", "Retry lyrics search"))
        .w_full().grow(1.0).radius(8.0).hover(palette.card_subtle_bg).center().hit()
        .on_press(press_hub_action(IslandAction::MediaRetryLyrics))
        .child(text(empty_label).font(TextStyle::new(11.0, 500.0)).color(palette.text_muted))
}

fn render_right_lyrics_pane(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let empty_label = loc4(locale, "暂无歌词", "尚無歌詞", "暫無歌詞", "No lyrics");
    if !s.show_lyrics_panel {
        return col()
            .key("island-media-right-lyrics")
            .grow(1.0).shrink().min_w(0.0).h_full().center()
            .child(text(empty_label).font(TextStyle::new(11.0, 500.0)).color(palette.text_muted));
    }
    let current_font = s.config.media_lyric_font_size.clamp(10, 16) as f32;
    col()
        .key("island-media-right-lyrics")
        .grow(1.0).shrink().min_w(0.0).h_full().gap(2.0)
        .child(render_lyric_offset_bar(s.config.media_lyric_offset_ms, palette, locale))
        .child(render_lyrics_lines_body(media, current_font, empty_label, palette, locale))
}

fn render_inline_volume_bar(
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

fn render_transport_btn(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    icon_size: f32,
    fg: Color,
    hover: Color,
    on_press: TxHandler,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(26.0, 24.0)
        .radius(12.0)
        .hover(hover)
        .center()
        .hit()
        .on_press(on_press)
        .child(icon(glyph, icon_size).color(fg))
}

fn render_bottom_right_controls(
    s: &NanoIslandState,
    muted: bool,
    palette: &IslandPalette,
) -> El {
    let locale = s.locale;
    let island_lyrics_on = s.v2.resident_lyric_takeover;
    let island_lyrics_label = loc4(locale, "岛上歌词", "島上歌詞", "島上歌詞", "Bar Lyrics");
    let island_lyrics_btn = el()
        .key("island-media-v2-island-lyrics")
        .role("switch")
        .label(island_lyrics_label)
        .h(22.0)
        .px(8.0)
        .radius(11.0)
        .fill(if island_lyrics_on {
            palette.chip_active_bg
        } else {
            palette.pill_button_bg
        })
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::MediaToggleIslandLyrics))
        .child(
            text(island_lyrics_label)
                .font(TextStyle::new(10.0, 620.0))
                .color(if island_lyrics_on {
                    palette.text_primary
                } else {
                    palette.text_muted
                }),
        );

    let volume_btn = el()
        .key("island-media-v2-volume-btn")
        .role("button")
        .label(loc4(locale, "音量控制", "音量控制", "音量控制", "Volume"))
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(if s.media_volume_open {
            palette.chip_active_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_toggle_media_volume())
        .on_wheel_handler(wheel_media_volume())
        .child(
            icon(
                if muted { &MacIcon::SPEAKER_SLASH } else { &MacIcon::SPEAKER_WAVE },
                13.0,
            )
            .color(if muted { palette.text_muted } else { palette.text_primary }),
        );

    row().gap(5.0).center_y().child(island_lyrics_btn).child(volume_btn)
}

fn render_bottom_bar(
    s: &NanoIslandState,
    playing: bool,
    muted: bool,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let lyrics_char = loc4(s.locale, "词", "詞", "詞", "Lyr");
    let lyrics_btn = el()
        .key("island-media-v2-lyrics-toggle")
        .role("button")
        .label(copy.lyrics_toggle)
        .h(24.0).px(7.0).radius(8.0).hover(palette.pill_button_bg).center().hit()
        .on_press(press_toggle_lyrics())
        .child(
            text(lyrics_char)
                .font(TextStyle::new(13.0, 680.0))
                .color(if s.show_lyrics_panel { palette.text_primary } else { palette.text_muted }),
        );

    let transport = row()
        .key("island-media-v2-controls")
        .gap(10.0)
        .center_y()
        .child(render_transport_btn(
            "island-media-v2-prev", copy.prev_track, &MacIcon::CHEVRON_LEFT, 13.5,
            palette.text_primary, palette.pill_button_bg, press_media_prev(),
        ))
        .child(render_transport_btn(
            "island-media-v2-play-pause", if playing { copy.pause } else { copy.play },
            if playing { &MacIcon::PAUSE } else { &MacIcon::PLAY }, 16.0,
            palette.text_primary, palette.pill_button_bg, press_media_play_pause(),
        ))
        .child(render_transport_btn(
            "island-media-v2-next", copy.next_track, &MacIcon::CHEVRON_RIGHT, 13.5,
            palette.text_primary, palette.pill_button_bg, press_media_next(),
        ));

    row()
        .key("island-media-v3-bottom-bar")
        .w_full().h(26.0).gap(6.0).center_y()
        .child(lyrics_btn)
        .child(spacer())
        .child(transport)
        .child(spacer())
        .child(render_bottom_right_controls(s, muted, palette))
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

fn render_compact_now_playing_strip(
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

fn render_volume_mixer_panel(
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
                .child(list),
        )
}

/// Renders the Figure 2 split Media & Synced Lyrics page.
pub fn render_media_lyrics_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let copy = island_copy(s.locale);
    let media = s.media.as_ref();
    let accent = resolve_media_accent(s, palette);
    let (volume_01, muted) = resolve_volume_state(s);
    let playing = media.is_some_and(|m| m.playing);
    let mixer_open = s.media_volume_open && !s.hub.audio_sessions.is_empty();

    let mut root = col()
        .key("island-page-media-lyrics")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(render_top_status(s, media, accent, palette));

    if mixer_open {
        root = root
            .child(render_compact_now_playing_strip(media, palette, copy))
            .child(render_volume_mixer_panel(s, volume_01, muted, accent, palette));
    } else {
        let split_body = row()
            .key("island-media-v3-split")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(10.0)
            .center_y()
            .child(render_left_player_pane(media, palette, copy, s.locale))
            .child(el().w(0.75).h_full().fill(palette.divider))
            .child(render_right_lyrics_pane(s, media, palette, s.locale));
        root = root.child(split_body);
        if s.media_volume_open {
            root = root.child(render_inline_volume_bar(volume_01, muted, palette, s.locale));
        }
    }

    root.child(render_bottom_bar(s, playing, muted, palette, copy))
}
