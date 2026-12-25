//! NanoIsland v3 Page 1: Media & Synced Lyrics (Figure 2 split layout).
//!
//! Pure declarative Rune UI (zero inline `srgb_rgba`, zero `unsafe`).

use macos_kit::icons::MacIcon;
use rune::{
    Align, Color, El, Icon, Spring, SurfaceFit, TextStyle, TxHandler, col, el, icon, row, spacer,
    text,
};
use shell_island_core::IslandAction;

use shell_ui::colors::{IslandPalette, island_rgb_color};
use nano_i18n::UiLocale;
use crate::ui::capsule::render_waveform_bars_ex;
use crate::ui::copy::{IslandCopy, island_copy};
use crate::ui::host_handlers::island_hover;
use crate::ui::motion_effects::apply_island_press;
use nano_i18n::island::loc4;
use crate::ui::state::{
    IslandHudKind, IslandMediaActivity, NanoIslandState, format_media_time,
};

use super::media_volume::{
    render_compact_now_playing_strip, render_inline_volume_bar, render_volume_mixer_panel,
};
use super::{
    drag_media_seek, press_hub_action, press_media_next, press_media_play_pause, press_media_prev,
    press_toggle_lyrics, press_toggle_media_volume, wheel_media_volume,
};

#[inline]
fn resolve_media_accent(s: &NanoIslandState, palette: &IslandPalette) -> Color {
    s.fx
        .accent_fade
        .current_rgb(s.hub.album_accent_rgb)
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
        Some(real) if playing => (s.fx.fft_filter.levels(real), true),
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
    s: &NanoIslandState,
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
    let track_h = if s.seek_bar_hovered && !s.reduce_motion {
        5.0
    } else {
        3.5
    };
    let track_r = track_h * 0.5;
    let mut track = row()
        .key("island-media-v2-progress-track")
        .w_full()
        .h(track_h)
        .radius(track_r)
        .clip_rounded(track_r)
        .fill(palette.progress_track);
    if clamped >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(track_h)
                .radius(track_r)
                .fill(palette.progress_fill)
                .motion(Spring::NONE),
        );
    } else if clamped > 0.005 {
        track = track
            .child(
                el().grow(clamped)
                    .h(track_h)
                    .radius(track_r)
                    .fill(palette.progress_fill)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - clamped).h(track_h));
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
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if state.seek_bar_hovered != inside {
                state.seek_bar_hovered = inside;
                tx.wake_after(std::time::Duration::ZERO);
            }
        }))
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

fn resolve_track_header(
    media: Option<&IslandMediaActivity>,
    copy: &'static IslandCopy,
) -> (String, String, f32, u32, u32) {
    match media {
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
    }
}

fn render_inline_lyric_line(
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let (lyric_text, active) = if media.is_some_and(|m| m.lyric_loading) {
        (
            loc4(locale, "正在查找歌词…", "正在搜尋歌詞…", "正在搜尋歌詞…", "Searching lyrics…").to_owned(),
            false,
        )
    } else if let Some(line) = media
        .map(|m| m.lyric_line.trim())
        .filter(|l| !l.is_empty())
    {
        (line.to_owned(), true)
    } else if let Some(err) = media
        .and_then(|m| m.lyric_error.as_deref())
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        (err.to_owned(), false)
    } else {
        (
            loc4(locale, "暂无歌词 · 点击展开歌词分栏", "尚無歌詞 · 點擊展開歌詞分欄", "暫無歌詞 · 點擊展開歌詞分欄", "No lyrics · Click for split view").to_owned(),
            false,
        )
    };

    row()
        .key("island-media-inline-lyric")
        .role("button")
        .label(loc4(locale, "展开分栏歌词", "展開分欄歌詞", "展開分欄歌詞", "Expand split lyrics"))
        .w_full()
        .h(24.0)
        .px(7.0)
        .gap(6.0)
        .radius(7.0)
        .fill(palette.card_subtle_bg)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_toggle_lyrics())
        .child(
            text(lyric_text)
                .key("island-media-v2-lyric-text")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .font(TextStyle::new(11.5, if active { 600.0 } else { 480.0 }))
                .color(if active { palette.text_primary } else { palette.text_muted })
                .truncate(),
        )
        .child(icon(&MacIcon::CHEVRON_RIGHT, 10.0).color(palette.text_muted))
}

fn render_single_player_pane(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    locale: UiLocale,
) -> El {
    let (title, subtitle, progress, elapsed, duration) = resolve_track_header(media, copy);
    col()
        .key("island-media-left-pane")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(7.0)
        .center()
        .child(
            row()
                .w_full()
                .gap(10.0)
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
                                .font(TextStyle::new(13.0, 680.0))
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
        .child(render_inline_lyric_line(media, palette, locale))
        .child(render_seek_bar(s, elapsed, duration, progress, palette, locale))
}

fn render_left_player_pane(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    locale: UiLocale,
) -> El {
    let (title, subtitle, progress, elapsed, duration) = resolve_track_header(media, copy);
    col()
        .key("island-media-left-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .gap(8.0)
        .center()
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
        .child(render_seek_bar(s, elapsed, duration, progress, palette, locale))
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

fn resolve_lyric_context_lines<'a>(list: &'a [String], fallback: &'a str) -> Vec<&'a str> {
    if !list.is_empty() {
        list.iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        let trimmed = fallback.trim();
        if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![trimmed]
        }
    }
}

fn render_lyric_context_line(
    line: &str,
    dist: usize,
    palette: &IslandPalette,
    key: Option<&'static str>,
) -> El {
    let (font_size, weight, alpha) = if dist == 1 {
        (10.5, 500.0, 0.78)
    } else {
        (9.5, 450.0, 0.42)
    };
    let mut item = text(line)
        .w_full()
        .font(TextStyle::new(font_size, weight))
        .color(palette.text_muted.alpha(alpha))
        .align(Align::Center)
        .truncate();
    if let Some(k) = key {
        item = item.key(k);
    }
    item
}

fn render_lyrics_lines_body(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    current_font: f32,
    empty_label: &'static str,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    if media.is_some_and(|m| m.lyric_loading) {
        return col()
            .key("island-media-v2-lyrics-stage")
            .role("button")
            .label(loc4(locale, "收起分栏歌词", "收合分欄歌詞", "收起分欄歌詞", "Collapse split lyrics"))
            .w_full().grow(1.0).radius(8.0).hover(palette.card_subtle_bg).center().hit()
            .on_press(press_toggle_lyrics())
            .child(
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
            .key("island-media-v2-lyrics-stage")
            .role("button")
            .label(loc4(locale, "收起分栏歌词", "收合分欄歌詞", "收起分欄歌詞", "Collapse split lyrics"))
            .w_full().grow(1.0).gap(4.0).radius(8.0).hover(palette.card_subtle_bg).center().hit()
            .on_press(press_toggle_lyrics())
            .child(text(err).font(TextStyle::new(10.5, 520.0)).color(palette.text_muted).truncate())
            .child(
                el().key("island-media-lyric-retry")
                    .role("button")
                    .label(loc4(locale, "重试加载歌词", "重試載入歌詞", "重試載入歌詞", "Retry lyrics"))
                    .px(8.0).py(2.5).radius(6.0).fill(palette.pill_button_bg).hover(palette.pill_button_hover).center().hit()
                    .on_press(press_hub_action(IslandAction::MediaRetryLyrics))
                    .child(text(loc4(locale, "重试", "重試", "重試", "Retry")).font(TextStyle::new(10.0, 600.0)).color(palette.accent_media)),
            );
    }
    if let Some(m) = media {
        let current_trimmed = m.lyric_line.trim();
        let prev_lines = resolve_lyric_context_lines(&m.lyric_prev_lines, &m.lyric_prev_line);
        let next_lines = resolve_lyric_context_lines(&m.lyric_next_lines, &m.lyric_next_line);
        let has_displayable = !current_trimmed.is_empty()
            || (m.lyric_has_synced && (!prev_lines.is_empty() || !next_lines.is_empty()));
        if has_displayable {
            let mut lines = col()
                .key("island-media-v2-lyrics-stage")
                .role("button")
                .label(loc4(locale, "返回单行歌词", "返回單行歌詞", "返回單行歌詞", "Return to single-line lyrics"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(6.0)
                .py(4.0)
                .gap(4.5)
                .radius(8.0)
                .clip_rounded(8.0)
                .hover(palette.card_subtle_bg)
                .center()
                .hit()
                .on_press(press_toggle_lyrics());

            let prev_len = prev_lines.len();
            for (idx, line) in prev_lines.iter().enumerate() {
                lines = lines.child(render_lyric_context_line(line, prev_len - idx, palette, None));
            }
            if !current_trimmed.is_empty() {
                let (lyric_dy, lyric_alpha) = s.fx.lyric_fade.sample(s.reduce_motion);
                lines = lines.child(
                    text(current_trimmed)
                        .key("island-media-v2-lyric-text")
                        .w_full()
                        .font(TextStyle::new(current_font, 700.0))
                        .color(palette.text_primary)
                        .align(Align::Center)
                        .offset(0.0, lyric_dy)
                        .opacity(lyric_alpha)
                        .wrap(),
                );
            }
            for (idx, line) in next_lines.iter().enumerate() {
                let key = (current_trimmed.is_empty() && idx == 0)
                    .then_some("island-media-v2-lyric-text");
                lines = lines.child(render_lyric_context_line(line, idx + 1, palette, key));
            }
            return lines;
        }
    }
    col().key("island-media-v2-lyrics-stage")
        .role("button")
        .label(loc4(locale, "返回单行歌词", "返回單行歌詞", "返回單行歌詞", "Return to single-line lyrics"))
        .w_full().grow(1.0).gap(4.0).radius(8.0).hover(palette.card_subtle_bg).center().hit()
        .on_press(press_toggle_lyrics())
        .child(text(empty_label).font(TextStyle::new(11.0, 500.0)).color(palette.text_muted))
        .child(
            el().key("island-media-lyric-empty-retry")
                .role("button")
                .label(loc4(locale, "重试查找歌词", "重試搜尋歌詞", "重試搜尋歌詞", "Retry lyrics search"))
                .px(8.0).py(2.0).radius(6.0).fill(palette.pill_button_bg).hover(palette.pill_button_hover).center().hit()
                .on_press(press_hub_action(IslandAction::MediaRetryLyrics))
                .child(text(loc4(locale, "重新查找", "重新搜尋", "重新搜尋", "Retry")).font(TextStyle::new(9.5, 580.0)).color(palette.text_secondary)),
        )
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
        .child(render_lyrics_lines_body(s, media, current_font, empty_label, palette, locale))
}

fn render_transport_btn(
    s: &NanoIslandState,
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    icon_size: f32,
    palette: &IslandPalette,
    on_press: TxHandler,
) -> El {
    let btn = el()
        .key(key)
        .role("button")
        .label(label)
        .size(34.0, 26.0)
        .radius(8.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(on_press)
        .child(icon(glyph, icon_size).color(palette.text_primary));
    apply_island_press(btn, s)
}

fn render_bottom_right_controls(
    s: &NanoIslandState,
    muted: bool,
    palette: &IslandPalette,
) -> El {
    let locale = s.locale;
    let island_lyrics_on = s.v2.resident_lyric_takeover;
    let island_lyrics_label = loc4(locale, "岛上歌词", "島上歌詞", "島上歌詞", "Bar Lyrics");
    let island_lyrics_btn = apply_island_press(
        el().key("island-media-v2-island-lyrics")
            .role("switch")
            .label(island_lyrics_label)
            .size(24.0, 24.0)
            .radius(12.0)
            .fill(if island_lyrics_on {
                palette.chip_active_bg
            } else {
                Color::TRANSPARENT
            })
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(press_hub_action(IslandAction::MediaToggleIslandLyrics))
            .child(
                icon(&MacIcon::ISLAND_PILL, 15.0).color(if island_lyrics_on {
                    palette.text_primary
                } else {
                    palette.text_muted
                }),
            ),
        s,
    );

    let volume_btn = apply_island_press(
        el().key("island-media-v2-volume-btn")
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
            ),
        s,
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
    let lyrics_btn = apply_island_press(
        el().key("island-media-v2-lyrics-toggle")
            .role("button")
            .label(copy.lyrics_toggle)
            .h(24.0).px(7.0).radius(8.0).hover(palette.pill_button_bg).center().hit()
            .on_press(press_toggle_lyrics())
            .child(
                text(lyrics_char)
                    .font(TextStyle::new(13.0, 680.0))
                    .color(if s.show_lyrics_panel { palette.text_primary } else { palette.text_muted }),
            ),
        s,
    );

    let transport = row()
        .key("island-media-v2-controls")
        .gap(16.0)
        .center_y()
        .child(render_transport_btn(
            s, "island-media-v2-prev", copy.prev_track, &MacIcon::BACKWARD_FILL, 17.5,
            palette, press_media_prev(),
        ))
        .child(render_transport_btn(
            s, "island-media-v2-play-pause", if playing { copy.pause } else { copy.play },
            if playing { &MacIcon::PAUSE } else { &MacIcon::PLAY }, 19.5,
            palette, press_media_play_pause(),
        ))
        .child(render_transport_btn(
            s, "island-media-v2-next", copy.next_track, &MacIcon::FORWARD_FILL, 17.5,
            palette, press_media_next(),
        ));

    let left_slot = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .child(lyrics_btn)
        .child(spacer());

    let right_slot = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .child(spacer())
        .child(render_bottom_right_controls(s, muted, palette));

    row()
        .key("island-media-v3-bottom-bar")
        .w_full()
        .h(26.0)
        .gap(6.0)
        .center_y()
        .child(left_slot)
        .child(transport)
        .child(right_slot)
}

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
    } else if s.show_lyrics_panel {
        let split_body = row()
            .key("island-media-v3-split")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(10.0)
            .center_y()
            .child(render_left_player_pane(s, media, palette, copy, s.locale))
            .child(el().w(0.75).h_full().fill(palette.divider))
            .child(render_right_lyrics_pane(s, media, palette, s.locale));
        root = root.child(split_body);
        if s.media_volume_open {
            root = root.child(render_inline_volume_bar(volume_01, muted, palette, s.locale));
        }
    } else {
        root = root.child(render_single_player_pane(s, media, palette, copy, s.locale));
        if s.media_volume_open {
            root = root.child(render_inline_volume_bar(volume_01, muted, palette, s.locale));
        }
    }

    root.child(render_bottom_bar(s, playing, muted, palette, copy))
}
