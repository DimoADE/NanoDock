//! Rich Media + `.lrc` Lyrics player section inside the expanded NanoIsland card.

use macos_kit::icons::MacIcon;
use rune::{El, Spring, SurfaceFit, TextStyle, col, el, icon, row, text};

use crate::colors::IslandPalette;

use super::capsule::render_waveform_bars;
use super::copy::IslandCopy;
use super::state::{IslandMediaActivity, NanoIslandState, format_media_time};

fn render_media_art(media: Option<&IslandMediaActivity>, palette: &IslandPalette) -> El {
    if let Some(px) = media.and_then(|m| m.thumbnail.as_ref()) {
        el().key("island-expanded-art")
            .size(64.0, 64.0)
            .radius(14.0)
            .continuous_corners()
            .clip_rounded(14.0)
            .pixels_fit(px, SurfaceFit::Fit)
    } else {
        el().key("island-expanded-art-fallback")
            .size(64.0, 64.0)
            .radius(14.0)
            .continuous_corners()
            .fill(palette.accent_media.alpha(0.20))
            .border(1.0, palette.surface_border)
            .center()
            .child(icon(&MacIcon::WAVEFORM_MUSIC, 26.0).color(palette.accent_media))
    }
}

fn render_media_meta(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let (title, subtitle, lyric, playing, levels) = match media {
        Some(m) => {
            let sub = match (m.artist.trim().is_empty(), m.album.trim().is_empty()) {
                (false, false) => format!("{} · {}", m.artist.trim(), m.album.trim()),
                (false, true) => m.artist.trim().to_owned(),
                (true, false) => m.album.trim().to_owned(),
                (true, true) => copy.now_playing.to_owned(),
            };
            let title_str = if m.title.trim().is_empty() {
                copy.now_playing.to_owned()
            } else {
                m.title.clone()
            };
            (title_str, sub, m.lyric_line.clone(), m.playing, m.audio_levels)
        }
        None => (
            copy.not_playing.to_owned(),
            copy.empty_idle.to_owned(),
            String::new(),
            false,
            [0.25; 4],
        ),
    };

    let lyric_display = if !lyric.trim().is_empty() {
        lyric
    } else if s.show_lyrics_panel {
        copy.lyrics_empty.to_owned()
    } else {
        String::new()
    };

    let mut meta = col()
        .key("island-expanded-media-meta")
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
                        .font(TextStyle::new(13.5, 650.0))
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
                    palette.waveform_bar,
                )),
        )
        .child(
            text(subtitle)
                .font(TextStyle::new(11.5, 480.0))
                .color(palette.text_secondary)
                .truncate(),
        );

    if s.config.show_media_lyrics && !lyric_display.is_empty() {
        meta = meta.child(
            text(lyric_display)
                .key("island-expanded-lyric-line")
                .font(TextStyle::new(11.5, if s.show_lyrics_panel { 620.0 } else { 520.0 }))
                .color(if s.show_lyrics_panel {
                    palette.accent_media
                } else {
                    palette.text_muted
                })
                .truncate(),
        );
    }
    meta
}

fn render_media_progress(
    elapsed: u32,
    duration: u32,
    progress_01: f32,
    palette: &IslandPalette,
) -> El {
    let clamped = if progress_01.is_finite() {
        progress_01.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut track = row()
        .key("island-progress-track")
        .grow(1.0)
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(palette.progress_track);
    if clamped >= 0.999 {
        track = track.child(
            el().key("island-progress-fill")
                .grow(1.0)
                .h(4.0)
                .radius(2.0)
                .fill(palette.progress_fill)
                .motion(Spring::NONE),
        );
    } else if clamped > 0.005 {
        track = track
            .child(
                el().key("island-progress-fill")
                    .grow(clamped)
                    .h(4.0)
                    .radius(2.0)
                    .fill(palette.progress_fill)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - clamped).h(4.0));
    }

    row()
        .key("island-expanded-progress")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(format_media_time(elapsed))
                .font(TextStyle::new(10.5, 520.0).features("'tnum' 1"))
                .color(palette.text_muted),
        )
        .child(track)
        .child(
            text(format_media_time(duration))
                .font(TextStyle::new(10.5, 520.0).features("'tnum' 1"))
                .color(palette.text_muted),
        )
}

fn render_media_controls(
    playing: bool,
    show_lyrics: bool,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    row()
        .key("island-expanded-controls")
        .w_full()
        .gap(10.0)
        .center()
        .child(
            el().key("island-media-prev")
                .role("button")
                .label(copy.prev_track)
                .size(28.0, 28.0)
                .radius(14.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center()
                .hit()
                .on_press(|state: &mut NanoIslandState| {
                    if let Some(cb) = &state.callbacks.on_media_prev {
                        cb();
                    }
                })
                .child(icon(&MacIcon::CHEVRON_LEFT, 13.0).color(palette.text_primary)),
        )
        .child(
            el().key("island-media-play-pause")
                .role("button")
                .label(if playing { copy.pause } else { copy.play })
                .size(32.0, 32.0)
                .radius(16.0)
                .fill(palette.pill_button_hover)
                .hover(palette.surface_highlight)
                .center()
                .hit()
                .on_press(|state: &mut NanoIslandState| {
                    if let Some(m) = &mut state.media {
                        m.playing = !m.playing;
                    }
                    if let Some(cb) = &state.callbacks.on_media_play_pause {
                        cb();
                    }
                })
                .child(
                    icon(
                        if playing { &MacIcon::PAUSE } else { &MacIcon::PLAY },
                        14.0,
                    )
                    .color(palette.text_primary),
                ),
        )
        .child(
            el().key("island-media-next")
                .role("button")
                .label(copy.next_track)
                .size(28.0, 28.0)
                .radius(14.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center()
                .hit()
                .on_press(|state: &mut NanoIslandState| {
                    if let Some(cb) = &state.callbacks.on_media_next {
                        cb();
                    }
                })
                .child(icon(&MacIcon::CHEVRON_RIGHT, 13.0).color(palette.text_primary)),
        )
        .child(
            el().key("island-media-lyrics-toggle")
                .role("button")
                .label(copy.lyrics_toggle)
                .size(28.0, 28.0)
                .radius(14.0)
                .fill(if show_lyrics {
                    palette.accent_media.alpha(0.24)
                } else {
                    palette.pill_button_bg
                })
                .hover(palette.pill_button_hover)
                .center()
                .hit()
                .on_press(|state: &mut NanoIslandState| {
                    state.show_lyrics_panel = !state.show_lyrics_panel;
                })
                .child(icon(&MacIcon::LYRICS_QUOTE, 13.0).color(if show_lyrics {
                    palette.accent_media
                } else {
                    palette.text_secondary
                })),
        )
}

/// Renders the expanded Media + `.lrc` Lyrics interactive body.
pub(super) fn render_media_body(
    s: &NanoIslandState,
    media: Option<&IslandMediaActivity>,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    _inner_w: f32,
) -> El {
    let (progress, elapsed, duration, playing) = media.map_or((0.0, 0, 0, false), |m| {
        (m.progress_01, m.elapsed_secs, m.duration_secs, m.playing)
    });
    col()
        .key("island-expanded-media-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(render_media_art(media, palette))
                .child(render_media_meta(s, media, palette, copy)),
        )
        .child(render_media_progress(elapsed, duration, progress, palette))
        .child(render_media_controls(playing, s.show_lyrics_panel, palette, copy))
}
