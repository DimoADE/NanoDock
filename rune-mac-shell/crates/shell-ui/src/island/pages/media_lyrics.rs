//! NanoIsland v2 Page: Enhanced Now Playing Media & High-Readability Synced Lyrics Card.
//!
//! Content-first borderless minimalism — pure declarative Rune UI (zero inline RGBA, Gate 20).

use std::time::Duration;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, Spring, SurfaceFit, TextStyle, Tx, col, el, icon, row, text};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::island::capsule::render_waveform_bars;
use crate::island::copy::{IslandCopy, island_copy};
use crate::island::state::{
    IslandHudKind, IslandMediaActivity, NanoIslandState, format_media_time,
};

#[inline]
fn resolve_media_accent(s: &NanoIslandState, palette: &IslandPalette) -> Color {
    s.hub
        .album_accent_rgb
        .map_or(palette.accent_media, |rgb| island_rgb_color(rgb, 0.96))
}

#[inline]
fn resolve_volume_level(s: &NanoIslandState) -> f32 {
    if let Some(hud) = &s.system_hud
        && hud.kind == IslandHudKind::Volume
        && let Some(level) = hud.level_01
        && level.is_finite()
    {
        return level.clamp(0.0, 1.0);
    }
    if let Some(media) = &s.media {
        if media.playing {
            let sum: f32 = media.audio_levels.iter().copied().filter(|v| v.is_finite()).sum();
            let avg = (sum * 0.25).clamp(0.18, 1.0);
            return (0.35 + avg * 0.65).clamp(0.0, 1.0);
        }
        return 0.45;
    }
    0.0
}

fn render_album_art(media: Option<&IslandMediaActivity>, accent: Color) -> El {
    if let Some(px) = media.and_then(|m| m.thumbnail.as_ref()) {
        return el()
            .key("island-media-v2-art")
            .size(50.0, 50.0)
            .radius(12.0)
            .continuous_corners()
            .clip_rounded(12.0)
            .pixels_fit(px, SurfaceFit::Fit);
    }

    el().key("island-media-v2-art-fallback")
        .size(50.0, 50.0)
        .radius(12.0)
        .continuous_corners()
        .fill(accent.alpha(0.18))
        .center()
        .child(icon(&MacIcon::MUSIC_NOTE, 20.0).color(accent))
}

fn render_track_header(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    accent: Color,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let (title, subtitle, playing, levels) = match media {
        Some(m) => {
            let sub = match (m.artist.trim(), m.album.trim()) {
                ("", "") => copy.now_playing.to_owned(),
                (a, "") => a.to_owned(),
                ("", b) => b.to_owned(),
                (a, b) => format!("{a} · {b}"),
            };
            let title_str = if m.title.trim().is_empty() {
                copy.now_playing.to_owned()
            } else {
                m.title.clone()
            };
            (title_str, sub, m.playing, m.audio_levels)
        }
        None => (copy.not_playing.to_owned(), copy.empty_idle.to_owned(), false, [0.24; 4]),
    };

    row()
        .key("island-media-v2-top")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(render_album_art(media, accent))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(title)
                                .font(TextStyle::new(13.0, 660.0))
                                .color(palette.text_primary)
                                .truncate()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(render_waveform_bars(
                            levels,
                            s.waveform_phase,
                            playing,
                            s.reduce_motion,
                            14.0,
                            accent,
                        )),
                )
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.0, 480.0))
                        .color(palette.text_secondary)
                        .truncate(),
                ),
        )
}

fn render_lyrics_stage(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    accent: Color,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let raw_lyric = media.map(|m| m.lyric_line.trim()).unwrap_or_default();
    let has_lyric = !raw_lyric.is_empty();
    let display = if has_lyric { raw_lyric.to_owned() } else { copy.lyrics_empty.to_owned() };
    let highlight = s.show_lyrics_panel && has_lyric;

    let lyric_size = if highlight { 12.5 } else { 12.0 };
    let lyric_weight = if highlight {
        650.0
    } else if has_lyric {
        560.0
    } else {
        460.0
    };
    let lyric_color = if highlight {
        palette.text_primary
    } else if has_lyric {
        palette.text_secondary
    } else {
        palette.text_muted
    };

    row()
        .key("island-media-v2-lyrics-stage")
        .role("button")
        .label(copy.lyrics_toggle)
        .w_full()
        .grow(1.0)
        .px(2.0)
        .py(4.0)
        .gap(6.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            state.show_lyrics_panel = !state.show_lyrics_panel;
            tx.wake_after(Duration::ZERO);
        })
        .child(icon(&MacIcon::LYRICS_QUOTE, 11.5).color(if has_lyric {
            accent
        } else {
            palette.text_muted
        }))
        .child(
            text(display)
                .key("island-media-v2-lyric-text")
                .font(TextStyle::new(lyric_size, lyric_weight))
                .color(lyric_color)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
}

fn render_progress_row(
    elapsed: u32,
    duration: u32,
    progress_01: f32,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    let clamped = if progress_01.is_finite() { progress_01.clamp(0.0, 1.0) } else { 0.0 };

    let mut track = row()
        .key("island-media-v2-progress-track")
        .grow(1.0)
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(palette.progress_track);

    if clamped >= 0.999 {
        track = track.child(el().grow(1.0).h(3.5).radius(1.75).fill(accent).motion(Spring::NONE));
    } else if clamped > 0.005 {
        track = track
            .child(el().grow(clamped).h(3.5).radius(1.75).fill(accent).motion(Spring::NONE))
            .child(el().grow(1.0 - clamped).h(3.5));
    }

    row()
        .key("island-media-v2-progress")
        .w_full()
        .gap(7.0)
        .center_y()
        .child(
            text(format_media_time(elapsed))
                .font(TextStyle::new(10.5, 540.0).features("'tnum' 1"))
                .color(palette.text_muted),
        )
        .child(track)
        .child(
            text(format_media_time(duration))
                .font(TextStyle::new(10.5, 540.0).features("'tnum' 1"))
                .color(palette.text_muted),
        )
}

fn render_icon_btn(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    fg: Color,
    hover: Color,
    on_press: fn(&mut NanoIslandState, &mut Tx),
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(28.0, 28.0)
        .radius(14.0)
        .hover(hover)
        .center()
        .hit()
        .on_press(on_press)
        .child(icon(glyph, 13.5).color(fg))
}

fn render_controls_row(
    playing: bool,
    show_lyrics: bool,
    accent: Color,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let prev = render_icon_btn(
        "island-media-v2-prev",
        copy.prev_track,
        &MacIcon::CHEVRON_LEFT,
        palette.text_primary,
        palette.pill_button_bg,
        |state, tx| {
            if let Some(cb) = &state.callbacks.on_media_prev {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        },
    );
    let next = render_icon_btn(
        "island-media-v2-next",
        copy.next_track,
        &MacIcon::CHEVRON_RIGHT,
        palette.text_primary,
        palette.pill_button_bg,
        |state, tx| {
            if let Some(cb) = &state.callbacks.on_media_next {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        },
    );
    let lyrics_btn = render_icon_btn(
        "island-media-v2-lyrics-toggle",
        copy.lyrics_toggle,
        &MacIcon::LYRICS_QUOTE,
        if show_lyrics { accent } else { palette.text_muted },
        palette.pill_button_bg,
        |state, tx| {
            state.show_lyrics_panel = !state.show_lyrics_panel;
            tx.wake_after(Duration::ZERO);
        },
    );
    let play_btn = el()
        .key("island-media-v2-play-pause")
        .role("button")
        .label(if playing { copy.pause } else { copy.play })
        .size(32.0, 32.0)
        .radius(16.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            if let Some(m) = &mut state.media {
                m.playing = !m.playing;
            }
            if let Some(cb) = &state.callbacks.on_media_play_pause {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        })
        .child(icon(if playing { &MacIcon::PAUSE } else { &MacIcon::PLAY }, 17.0).color(accent));

    row()
        .key("island-media-v2-controls")
        .w_full()
        .gap(12.0)
        .center()
        .child(prev)
        .child(play_btn)
        .child(next)
        .child(lyrics_btn)
}

fn render_volume_rail(level_01: f32, accent: Color, palette: &IslandPalette) -> El {
    let level = if level_01.is_finite() { level_01.clamp(0.0, 1.0) } else { 0.0 };
    let muted = level <= 0.01;
    let fill_color = if muted { palette.text_muted } else { accent };

    let mut meter = col()
        .key("island-media-v2-vol-track")
        .w(3.5)
        .grow(1.0)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(palette.progress_track);

    if level >= 0.999 {
        meter = meter.child(el().w_full().grow(1.0).radius(1.75).fill(fill_color).motion(Spring::NONE));
    } else if level > 0.005 {
        meter = meter
            .child(el().w_full().grow(1.0 - level))
            .child(el().w_full().grow(level).radius(1.75).fill(fill_color).motion(Spring::NONE));
    }

    col()
        .key("island-media-v2-vol-rail")
        .w(16.0)
        .h_full()
        .py(4.0)
        .gap(6.0)
        .center()
        .child(meter)
        .child(
            icon(
                if muted { &MacIcon::SPEAKER_SLASH } else { &MacIcon::SPEAKER_WAVE },
                11.5,
            )
            .color(if muted { palette.text_muted } else { palette.text_secondary }),
        )
}

/// Renders the NanoIsland v2 enhanced Media & Synced Lyrics page.
pub fn render_media_lyrics_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let copy = island_copy(s.locale);
    let media = s.media.as_ref();
    let accent = resolve_media_accent(s, palette);
    let volume = resolve_volume_level(s);
    let (progress, elapsed, duration, playing) = media.map_or((0.0, 0, 0, false), |m| {
        (m.progress_01, m.elapsed_secs, m.duration_secs, m.playing)
    });

    let main_col = col()
        .key("island-media-v2-main")
        .w_full()
        .gap(6.0)
        .child(render_track_header(s, media, accent, palette, copy))
        .child(render_lyrics_stage(s, media, accent, palette, copy))
        .child(render_progress_row(elapsed, duration, progress, accent, palette))
        .child(render_controls_row(playing, s.show_lyrics_panel, accent, palette, copy));

    let main_scroll = col()
        .key("island-media-v2-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .scroll(ScrollSpec::default())
        .child(main_col);

    row()
        .key("island-page-media-lyrics")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(main_scroll)
        .child(render_volume_rail(volume, accent, palette))
}
