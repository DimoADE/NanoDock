//! Declarative NanoIsland `HiddenEdge` thin pill strip, horizontal compact capsule, and
//! vertical edge rail views (`LeftVertical` / `RightVertical`).

use macos_kit::icons::MacIcon;
use macos_optical::MacosOpticalElExt;
use rune::{
    Color, Drag, El, Phase, Shadow, Spring, SurfaceFit, TextStyle, Tx, col, el, icon, row, text,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::motion::SPRING_ISLAND_COLLAPSE;
use crate::surface_material::{DEFAULT_SURFACE_BLUR_PERCENT, base_liquid_glass_spec};

use super::copy::island_copy;
use super::state::{
    IslandHudKind, IslandStyleMode, NanoIslandState, format_network_rate,
};

/// Applies matching Liquid Glass, Classic Obsidian OLED, or Reduce Transparency solid matte
/// capsule chrome and elevation shadow to an island surface element.
pub(crate) fn island_surface_chrome(
    base: El,
    style: IslandStyleMode,
    dark: bool,
    reduce_transparency: bool,
    radius: f32,
    palette: &IslandPalette,
) -> El {
    let shaped = base.radius(radius).continuous_corners();
    let surfaced = if style.is_obsidian() || reduce_transparency {
        shaped
            .fill(palette.surface_bg)
            .border(1.0, palette.surface_border)
    } else {
        let spec = base_liquid_glass_spec(dark, true, DEFAULT_SURFACE_BLUR_PERCENT);
        shaped
            .fill(palette.surface_bg)
            .border(1.0, palette.surface_border)
            .liquid_glass(spec)
    };
    surfaced
        .box_shadow(Shadow::core_animation(
            0.0,
            6.0,
            16.0,
            Color::BLACK.alpha(if dark || style.is_obsidian() { 0.30 } else { 0.16 }),
        ))
        .box_shadow(Shadow::core_animation(
            0.0,
            1.0,
            3.0,
            Color::BLACK.alpha(if dark || style.is_obsidian() { 0.18 } else { 0.10 }),
        ))
}

/// Returns the SF-Symbols-style vector icon matching a transient [`IslandHudKind`].
pub(crate) fn hud_kind_icon(kind: IslandHudKind) -> &'static rune::Icon {
    match kind {
        IslandHudKind::Volume => &MacIcon::SPEAKER_WAVE,
        IslandHudKind::Brightness => &MacIcon::SUN,
        IslandHudKind::BluetoothBattery => &MacIcon::BLUETOOTH,
        IslandHudKind::DriveInserted => &MacIcon::HARD_DRIVE,
        IslandHudKind::ScreenshotSaved => &MacIcon::PHOTO,
        IslandHudKind::ToastAlert => &MacIcon::BELL,
    }
}

/// Renders the animated 4-bar audio waveform indicator driven by `audio_levels` and `phase`.
pub(crate) fn render_waveform_bars(
    levels: [f32; 4],
    phase: f32,
    playing: bool,
    reduce_motion: bool,
    max_height: f32,
    bar_color: Color,
) -> El {
    let mut bars = row()
        .key("island-waveform")
        .gap(2.0)
        .h(max_height)
        .center_y();
    for (idx, level) in levels.into_iter().enumerate() {
        let base_lvl = if level.is_finite() {
            level.clamp(0.18, 1.0)
        } else {
            0.25
        };
        let animated = if playing && !reduce_motion {
            let wave = ((phase + idx as f32 * 1.15).sin() * 0.5 + 0.5).clamp(0.15, 1.0);
            (base_lvl * 0.55 + wave * 0.45).clamp(0.20, 1.0)
        } else if playing {
            base_lvl
        } else {
            0.24
        };
        let h = (max_height * animated).max(3.0);
        bars = bars.child(
            el().key(format!("island-wave-bar-{idx}"))
                .size(2.5, h)
                .radius(1.25)
                .fill(bar_color)
                .motion(Spring::NONE),
        );
    }
    bars
}

/// Renders the `HiddenEdge` thin pill strip (`72 × 5 DIP` top/bottom, `5 × 72 DIP` left/right).
pub fn render_hidden_edge_strip(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let radius = w.min(h) * 0.5;
    el().key("island-hidden-edge-strip")
        .role("button")
        .label(copy.wake_island)
        .absolute(x, y)
        .size(w, h)
        .radius(radius)
        .fill(palette.edge_strip_fill)
        .border(0.75, palette.surface_border)
        .hit()
        .on_hover_change(|state: &mut NanoIslandState, inside: bool, tx: &mut Tx| {
            if inside {
                state.on_pointer_enter();
                tx.wake_after(std::time::Duration::ZERO);
            }
        })
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            state.on_pointer_enter();
            tx.wake_after(std::time::Duration::ZERO);
        })
}

fn compact_leading_glyph(s: &NanoIslandState, palette: &IslandPalette, size: f32) -> El {
    if let Some(hud) = &s.system_hud
        && s.config.show_system_hud
    {
        return el()
            .key("island-compact-hud-icon")
            .size(size, size)
            .radius(size * 0.5)
            .fill(palette.accent_hud.alpha(0.20))
            .center()
            .child(icon(hud_kind_icon(hud.kind), size * 0.58).color(palette.accent_hud));
    }
    if let Some(media) = &s.media {
        if let Some(px) = &media.thumbnail {
            return el()
                .key("island-compact-art")
                .size(size, size)
                .radius(6.0)
                .continuous_corners()
                .clip_rounded(6.0)
                .pixels_fit(px, SurfaceFit::Fit)
                .motion(Spring::NONE);
        }
        return el()
            .key("island-compact-music-badge")
            .size(size, size)
            .radius(6.0)
            .continuous_corners()
            .fill(palette.accent_media.alpha(0.22))
            .center()
            .child(icon(&MacIcon::WAVEFORM_MUSIC, size * 0.62).color(palette.accent_media));
    }
    if let Some(card) = s.mounted_cards.first() {
        let accent = island_rgb_color(card.accent_rgb, 0.95);
        return el()
            .key("island-compact-plugin-dot")
            .size(size * 0.55, size * 0.55)
            .radius(size * 0.275)
            .fill(accent);
    }
    el().key("island-compact-idle-icon")
        .size(size, size)
        .center()
        .child(icon(&MacIcon::ISLAND_PILL, size * 0.72).color(palette.text_secondary))
}

fn compact_headline_text(s: &NanoIslandState) -> String {
    let copy = island_copy(s.locale);
    if let Some(hud) = &s.system_hud
        && s.config.show_system_hud
    {
        return if hud.title.trim().is_empty() {
            copy.hud_alert.to_owned()
        } else {
            hud.title.clone()
        };
    }
    if let Some(media) = &s.media {
        if s.config.show_media_lyrics && !media.lyric_line.trim().is_empty() {
            return media.lyric_line.clone();
        }
        if !media.title.trim().is_empty() {
            return media.title.clone();
        }
        return copy.now_playing.to_owned();
    }
    if let Some(card) = s.mounted_cards.first()
        && !card.summary.trim().is_empty()
    {
        return card.summary.clone();
    }
    copy.empty_idle.to_owned()
}

fn compact_trailing_cluster(s: &NanoIslandState, palette: &IslandPalette, width: f32) -> Option<El> {
    let mut cluster = row().key("island-compact-trailing").gap(6.0).center_y();
    let mut has_child = false;

    if let Some(media) = &s.media {
        cluster = cluster.child(render_waveform_bars(
            media.audio_levels,
            s.waveform_phase,
            media.playing,
            s.reduce_motion,
            13.0,
            palette.waveform_bar,
        ));
        has_child = true;
    }

    if width >= 205.0
        && s.config.show_network_speed
        && let Some(net) = &s.network
    {
        if has_child {
            cluster = cluster.child(
                el().key("island-compact-divider")
                    .size(1.0, 14.0)
                    .fill(palette.divider),
            );
        }
        let speed = format_network_rate(net.down_kbps);
        cluster = cluster.child(
            row()
                .key("island-compact-net-pill")
                .gap(3.0)
                .center_y()
                .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 11.0).color(palette.accent_network_down))
                .child(
                    text(speed)
                        .font(TextStyle::new(10.5, 560.0).features("'tnum' 1"))
                        .color(palette.text_secondary)
                        .motion(Spring::NONE),
                ),
        );
        has_child = true;
    } else if width >= 205.0 && !s.mounted_cards.is_empty() && !has_child {
        let count_text = format!("{}", s.mounted_cards.len());
        cluster = cluster.child(
            el().key("island-compact-plugin-count")
                .px(6.0)
                .py(2.0)
                .radius(8.0)
                .fill(palette.pill_button_bg)
                .child(
                    text(count_text)
                        .font(TextStyle::new(10.0, 620.0).features("'tnum' 1"))
                        .color(palette.text_secondary),
                ),
        );
        has_child = true;
    }

    has_child.then_some(cluster)
}

/// Renders the horizontal `Compact` NanoIsland capsule with adaptive truncation when
/// `menubar_safe_width_dip` is constrained.
pub fn render_compact_capsule(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let radius = h * 0.5;
    let icon_size = (h - 12.0).clamp(16.0, 24.0);
    let headline = compact_headline_text(s);

    let mut content = row()
        .key("island-compact-row")
        .w_full()
        .h_full()
        .px(10.0)
        .gap(8.0)
        .center_y()
        .child(compact_leading_glyph(s, palette, icon_size))
        .child(
            text(headline)
                .key("island-compact-headline")
                .font(TextStyle::new(12.0, 580.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .motion(Spring::NONE),
        );

    if let Some(trailing) = compact_trailing_cluster(s, palette, w) {
        content = content.child(trailing);
    }

    let base = el()
        .key("island-compact-capsule")
        .role("button")
        .label(copy.expand_island)
        .absolute(x, y)
        .size(w, h)
        .motion(if s.reduce_motion {
            Spring::NONE
        } else {
            SPRING_ISLAND_COLLAPSE
        })
        .hit()
        .on_hover_change(|state: &mut NanoIslandState, inside: bool, tx: &mut Tx| {
            if inside {
                state.on_pointer_enter();
            } else {
                state.on_pointer_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        })
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            state.toggle_expand();
            tx.wake_after(std::time::Duration::ZERO);
        })
        .on_drag(|state: &mut NanoIslandState, d: &mut Drag, _| {
            if d.phase == Phase::Move
                && (d.dx.abs() > 3.0 || d.dy.abs() > 3.0)
                && let Some(cb) = &state.callbacks.on_drag_main_island
            {
                cb([d.dx, d.dy]);
            }
        })
        .child(content);

    island_surface_chrome(
        base,
        s.config.style_mode,
        s.dark_mode,
        s.reduce_transparency,
        radius,
        palette,
    )
}

/// Renders the vertical stacked compact rail (`38..42 × 140..196 DIP`) for `LeftVertical` and
/// `RightVertical` dock modes.
pub fn render_vertical_capsule(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let radius = w * 0.5;
    let glyph_size = (w - 14.0).clamp(18.0, 26.0);

    let mut stack = col()
        .key("island-vertical-stack")
        .w_full()
        .h_full()
        .py(10.0)
        .gap(10.0)
        .center()
        .child(compact_leading_glyph(s, palette, glyph_size));

    if let Some(media) = &s.media {
        stack = stack.child(render_waveform_bars(
            media.audio_levels,
            s.waveform_phase,
            media.playing,
            s.reduce_motion,
            18.0,
            palette.waveform_bar,
        ));
    }

    if s.config.show_network_speed
        && let Some(net) = &s.network
    {
        let compact_rate = if net.down_kbps >= 1024.0 {
            format!("{:.0}M", net.down_kbps / 1024.0)
        } else {
            format!("{:.0}K", net.down_kbps.max(0.0))
        };
        stack = stack.child(
            col()
                .key("island-vertical-net")
                .gap(2.0)
                .center()
                .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 12.0).color(palette.accent_network_down))
                .child(
                    text(compact_rate)
                        .font(TextStyle::new(9.5, 620.0).features("'tnum' 1"))
                        .color(palette.text_secondary)
                        .motion(Spring::NONE),
                ),
        );
    }

    stack = stack.child(
        el().key("island-vertical-expand-dot")
            .size(16.0, 3.0)
            .radius(1.5)
            .fill(palette.divider),
    );

    let base = el()
        .key("island-vertical-capsule")
        .role("button")
        .label(copy.expand_island)
        .absolute(x, y)
        .size(w, h)
        .motion(if s.reduce_motion {
            Spring::NONE
        } else {
            SPRING_ISLAND_COLLAPSE
        })
        .hit()
        .on_hover_change(|state: &mut NanoIslandState, inside: bool, tx: &mut Tx| {
            if inside {
                state.on_pointer_enter();
            } else {
                state.on_pointer_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        })
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            state.toggle_expand();
            tx.wake_after(std::time::Duration::ZERO);
        })
        .child(stack);

    island_surface_chrome(
        base,
        s.config.style_mode,
        s.dark_mode,
        s.reduce_transparency,
        radius,
        palette,
    )
}
