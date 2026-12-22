//! Centralized semantic color tokens for NanoIsland across all 5 visual skins
//! (`LiquidGlass`, `Classic`, `Frosted`, `CreamWarm`, `FloatingCloud`), Light & Dark polarity,
//! and `reduce_transparency` high-contrast matte fallbacks.
//!
//! All `srgb_rgba(...)` literals for NanoIsland live here so `shell-ui/src/island/` satisfies
//! `architecture_lints` Gate 20 with zero inline color literals.

use rune::Color;

use super::{frosted_surface_fill, srgb_rgba};
use crate::island::IslandStyleMode;

/// Complete semantic color palette for NanoIsland capsules, expanded cards, HUD alerts,
/// waveform equalizers, modular v2 pages, privacy lamps, and detached floating modules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IslandPalette {
    pub surface_bg: Color,
    pub surface_border: Color,
    pub surface_highlight: Color,
    pub card_subtle_bg: Color,
    pub chip_active_bg: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub divider: Color,
    pub accent_media: Color,
    pub accent_timer: Color,
    pub accent_network_down: Color,
    pub accent_network_up: Color,
    pub accent_hud: Color,
    pub accent_otp: Color,
    pub accent_mail: Color,
    pub accent_daily: Color,
    pub accent_health: Color,
    pub accent_ai: Color,
    pub accent_privacy_cam: Color,
    pub accent_privacy_mic: Color,
    pub accent_im: Color,
    pub accent_warning: Color,
    pub accent_danger: Color,
    pub pill_button_bg: Color,
    pub pill_button_hover: Color,
    pub edge_strip_fill: Color,
    pub waveform_bar: Color,
    pub progress_track: Color,
    pub progress_fill: Color,
    pub detached_badge_bg: Color,
    pub on_accent: Color,
}

/// Converts a plugin/account `[r, g, b]` accent byte triplet with `alpha` into linear-light [`Color`].
#[inline]
pub fn island_rgb_color(rgb: [u8; 3], alpha: f32) -> Color {
    srgb_rgba(rgb[0], rgb[1], rgb[2], alpha)
}

fn island_palette_classic_dark(reduce_transparency: bool) -> IslandPalette {
    let border_alpha = if reduce_transparency { 0.34 } else { 0.22 };
    let highlight_alpha = if reduce_transparency { 0.24 } else { 0.16 };
    IslandPalette {
        surface_bg: srgb_rgba(7, 7, 10, if reduce_transparency { 0.99 } else { 0.96 }),
        surface_border: srgb_rgba(255, 255, 255, border_alpha),
        surface_highlight: srgb_rgba(255, 255, 255, highlight_alpha),
        card_subtle_bg: srgb_rgba(255, 255, 255, 0.08),
        chip_active_bg: srgb_rgba(255, 255, 255, 0.18),
        text_primary: srgb_rgba(250, 251, 255, 0.98),
        text_secondary: srgb_rgba(202, 208, 222, 0.88),
        text_muted: srgb_rgba(146, 154, 170, 0.80),
        divider: srgb_rgba(255, 255, 255, 0.16),
        accent_media: srgb_rgba(255, 55, 95, 1.0),
        accent_timer: srgb_rgba(255, 159, 10, 1.0),
        accent_network_down: srgb_rgba(48, 209, 88, 1.0),
        accent_network_up: srgb_rgba(100, 210, 255, 1.0),
        accent_hud: srgb_rgba(10, 132, 255, 1.0),
        accent_otp: srgb_rgba(255, 214, 10, 1.0),
        accent_mail: srgb_rgba(64, 156, 255, 1.0),
        accent_daily: srgb_rgba(175, 82, 222, 1.0),
        accent_health: srgb_rgba(56, 189, 248, 1.0),
        accent_ai: srgb_rgba(129, 140, 248, 1.0),
        accent_privacy_cam: srgb_rgba(48, 209, 88, 1.0),
        accent_privacy_mic: srgb_rgba(255, 159, 10, 1.0),
        accent_im: srgb_rgba(34, 197, 94, 1.0),
        accent_warning: srgb_rgba(255, 159, 10, 1.0),
        accent_danger: srgb_rgba(255, 69, 58, 1.0),
        pill_button_bg: srgb_rgba(255, 255, 255, 0.12),
        pill_button_hover: srgb_rgba(255, 255, 255, 0.22),
        edge_strip_fill: srgb_rgba(14, 15, 20, 0.94),
        waveform_bar: srgb_rgba(255, 100, 130, 0.96),
        progress_track: srgb_rgba(255, 255, 255, 0.18),
        progress_fill: srgb_rgba(255, 255, 255, 0.94),
        detached_badge_bg: srgb_rgba(12, 13, 18, 0.90),
        on_accent: Color::WHITE,
    }
}

fn island_palette_classic_light(reduce_transparency: bool) -> IslandPalette {
    let border_alpha = if reduce_transparency { 0.24 } else { 0.16 };
    IslandPalette {
        surface_bg: srgb_rgba(249, 250, 253, if reduce_transparency { 0.99 } else { 0.97 }),
        surface_border: srgb_rgba(18, 22, 32, border_alpha),
        surface_highlight: srgb_rgba(255, 255, 255, 0.92),
        card_subtle_bg: srgb_rgba(18, 22, 32, 0.055),
        chip_active_bg: srgb_rgba(18, 22, 32, 0.12),
        text_primary: srgb_rgba(18, 22, 30, 0.97),
        text_secondary: srgb_rgba(64, 72, 88, 0.90),
        text_muted: srgb_rgba(104, 112, 128, 0.84),
        divider: srgb_rgba(18, 22, 32, 0.14),
        accent_media: srgb_rgba(224, 34, 78, 1.0),
        accent_timer: srgb_rgba(216, 114, 0, 1.0),
        accent_network_down: srgb_rgba(20, 148, 62, 1.0),
        accent_network_up: srgb_rgba(0, 114, 214, 1.0),
        accent_hud: srgb_rgba(0, 112, 240, 1.0),
        accent_otp: srgb_rgba(154, 96, 0, 1.0),
        accent_mail: srgb_rgba(0, 112, 240, 1.0),
        accent_daily: srgb_rgba(139, 60, 200, 1.0),
        accent_health: srgb_rgba(2, 132, 199, 1.0),
        accent_ai: srgb_rgba(79, 70, 229, 1.0),
        accent_privacy_cam: srgb_rgba(22, 163, 74, 1.0),
        accent_privacy_mic: srgb_rgba(234, 88, 12, 1.0),
        accent_im: srgb_rgba(22, 163, 74, 1.0),
        accent_warning: srgb_rgba(217, 119, 6, 1.0),
        accent_danger: srgb_rgba(220, 38, 38, 1.0),
        pill_button_bg: srgb_rgba(18, 22, 32, 0.08),
        pill_button_hover: srgb_rgba(18, 22, 32, 0.14),
        edge_strip_fill: srgb_rgba(226, 230, 238, 0.96),
        waveform_bar: srgb_rgba(224, 34, 78, 0.94),
        progress_track: srgb_rgba(18, 22, 32, 0.14),
        progress_fill: srgb_rgba(24, 28, 38, 0.92),
        detached_badge_bg: srgb_rgba(240, 243, 250, 0.95),
        on_accent: Color::WHITE,
    }
}

fn island_palette_reduced(dark: bool) -> IslandPalette {
    if dark {
        let mut p = island_palette_classic_dark(true);
        p.surface_bg = srgb_rgba(26, 28, 36, 0.98);
        p.surface_border = srgb_rgba(255, 255, 255, 0.28);
        p.edge_strip_fill = srgb_rgba(44, 48, 60, 0.96);
        p.detached_badge_bg = srgb_rgba(38, 42, 54, 0.96);
        p
    } else {
        let mut p = island_palette_classic_light(true);
        p.surface_bg = srgb_rgba(246, 247, 251, 0.99);
        p.edge_strip_fill = srgb_rgba(218, 222, 232, 0.96);
        p
    }
}

fn island_palette_glass(dark: bool) -> IslandPalette {
    if dark {
        let mut p = island_palette_classic_dark(false);
        p.surface_bg = srgb_rgba(22, 24, 32, 0.56);
        p.surface_border = srgb_rgba(255, 255, 255, 0.20);
        p.surface_highlight = srgb_rgba(255, 255, 255, 0.14);
        p.card_subtle_bg = srgb_rgba(255, 255, 255, 0.085);
        p.chip_active_bg = srgb_rgba(255, 255, 255, 0.18);
        p.text_primary = srgb_rgba(248, 250, 255, 0.96);
        p.text_secondary = srgb_rgba(206, 212, 226, 0.84);
        p.text_muted = srgb_rgba(156, 164, 182, 0.74);
        p.divider = srgb_rgba(255, 255, 255, 0.15);
        p.pill_button_bg = srgb_rgba(255, 255, 255, 0.11);
        p.pill_button_hover = srgb_rgba(255, 255, 255, 0.20);
        p.edge_strip_fill = srgb_rgba(245, 247, 255, 0.44);
        p.detached_badge_bg = srgb_rgba(24, 27, 36, 0.88);
        p
    } else {
        let mut p = island_palette_classic_light(false);
        p.surface_bg = srgb_rgba(248, 250, 255, 0.62);
        p.surface_border = srgb_rgba(255, 255, 255, 0.72);
        p.surface_highlight = srgb_rgba(255, 255, 255, 0.82);
        p.card_subtle_bg = srgb_rgba(18, 22, 32, 0.055);
        p.chip_active_bg = srgb_rgba(18, 22, 32, 0.12);
        p.pill_button_bg = srgb_rgba(18, 22, 32, 0.07);
        p.pill_button_hover = srgb_rgba(18, 22, 32, 0.13);
        p.edge_strip_fill = srgb_rgba(24, 28, 38, 0.36);
        p.detached_badge_bg = srgb_rgba(242, 245, 252, 0.92);
        p
    }
}

fn island_palette_frosted(dark: bool, reduce_transparency: bool) -> IslandPalette {
    let mut palette = if reduce_transparency {
        island_palette_reduced(dark)
    } else {
        island_palette_glass(dark)
    };
    palette.surface_bg = frosted_surface_fill(dark, reduce_transparency, true);
    if dark {
        palette.surface_border =
            srgb_rgba(255, 255, 255, if reduce_transparency { 0.28 } else { 0.22 });
        palette.detached_badge_bg = srgb_rgba(32, 36, 48, 0.88);
    } else {
        palette.surface_border =
            srgb_rgba(18, 22, 32, if reduce_transparency { 0.22 } else { 0.15 });
        palette.detached_badge_bg = srgb_rgba(240, 244, 252, 0.90);
    }
    palette
}

/// Daozai-inspired warm cream skin (`奶油`), high contrast warm ivory with soft mocha borders.
fn island_palette_cream_warm(reduce_transparency: bool) -> IslandPalette {
    let mut p = island_palette_classic_light(reduce_transparency);
    p.surface_bg = srgb_rgba(252, 247, 238, if reduce_transparency { 0.99 } else { 0.96 });
    p.surface_border = srgb_rgba(128, 102, 74, if reduce_transparency { 0.30 } else { 0.20 });
    p.surface_highlight = srgb_rgba(255, 252, 245, 0.94);
    p.card_subtle_bg = srgb_rgba(138, 108, 76, 0.08);
    p.chip_active_bg = srgb_rgba(138, 108, 76, 0.16);
    p.text_primary = srgb_rgba(44, 34, 26, 0.96);
    p.text_secondary = srgb_rgba(96, 78, 62, 0.88);
    p.text_muted = srgb_rgba(136, 116, 98, 0.84);
    p.divider = srgb_rgba(128, 102, 74, 0.16);
    p.pill_button_bg = srgb_rgba(128, 102, 74, 0.10);
    p.pill_button_hover = srgb_rgba(128, 102, 74, 0.18);
    p.edge_strip_fill = srgb_rgba(244, 235, 220, 0.96);
    p.detached_badge_bg = srgb_rgba(248, 241, 228, 0.96);
    p
}

/// Daozai-inspired Floating Cloud (`悬浮云`) skin with soft atmospheric tint & album glow accent.
fn island_palette_floating_cloud(
    dark: bool,
    reduce_transparency: bool,
    album_rgb: Option<[u8; 3]>,
) -> IslandPalette {
    let mut p = if reduce_transparency {
        island_palette_reduced(dark)
    } else {
        island_palette_glass(dark)
    };
    let [r, g, b] = album_rgb.unwrap_or(if dark { [108, 142, 255] } else { [120, 162, 255] });
    if dark {
        let bg_r = ((u16::from(r) / 6) + 18).min(255) as u8;
        let bg_g = ((u16::from(g) / 6) + 20).min(255) as u8;
        let bg_b = ((u16::from(b) / 6) + 28).min(255) as u8;
        p.surface_bg = srgb_rgba(bg_r, bg_g, bg_b, if reduce_transparency { 0.98 } else { 0.72 });
        p.surface_border = srgb_rgba(r, g, b, if reduce_transparency { 0.48 } else { 0.36 });
        p.surface_highlight = srgb_rgba(r, g, b, 0.28);
    } else {
        let bg_r = (232 + (u16::from(r) / 14)).min(255) as u8;
        let bg_g = (236 + (u16::from(g) / 14)).min(255) as u8;
        let bg_b = (244 + (u16::from(b) / 18)).min(255) as u8;
        p.surface_bg = srgb_rgba(bg_r, bg_g, bg_b, if reduce_transparency { 0.99 } else { 0.78 });
        p.surface_border = srgb_rgba(r, g, b, if reduce_transparency { 0.42 } else { 0.32 });
        p.surface_highlight = srgb_rgba(255, 255, 255, 0.88);
    }
    p
}

/// Resolves the semantic NanoIsland palette across all 5 skins, Light & Dark appearance,
/// `reduce_transparency` fallbacks, and optional dynamic album tint (used by `FloatingCloud`).
pub fn island_palette_for_style_tinted(
    dark: bool,
    style: IslandStyleMode,
    reduce_transparency: bool,
    album_rgb: Option<[u8; 3]>,
) -> IslandPalette {
    match style {
        IslandStyleMode::Classic => {
            if dark {
                island_palette_classic_dark(reduce_transparency)
            } else {
                island_palette_classic_light(reduce_transparency)
            }
        }
        IslandStyleMode::Frosted => island_palette_frosted(dark, reduce_transparency),
        IslandStyleMode::CreamWarm => island_palette_cream_warm(reduce_transparency),
        IslandStyleMode::FloatingCloud => {
            island_palette_floating_cloud(dark, reduce_transparency, album_rgb)
        }
        IslandStyleMode::LiquidGlass => {
            if reduce_transparency {
                island_palette_reduced(dark)
            } else {
                island_palette_glass(dark)
            }
        }
    }
}

/// Resolves the semantic NanoIsland palette across all 5 optical materials, Light & Dark appearance,
/// and `reduce_transparency` fallbacks.
pub fn island_palette_for_style(
    dark: bool,
    style: IslandStyleMode,
    reduce_transparency: bool,
) -> IslandPalette {
    island_palette_for_style_tinted(dark, style, reduce_transparency, None)
}

/// Resolves the semantic NanoIsland palette across Liquid Glass Light, Liquid Glass Dark,
/// Classic Obsidian OLED, and `reduce_transparency` high-contrast matte fallbacks.
pub fn island_palette(dark: bool, obsidian: bool, reduce_transparency: bool) -> IslandPalette {
    let style = if obsidian {
        IslandStyleMode::Classic
    } else {
        IslandStyleMode::LiquidGlass
    };
    island_palette_for_style(dark, style, reduce_transparency)
}
