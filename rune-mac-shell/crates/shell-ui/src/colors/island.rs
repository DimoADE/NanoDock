//! Centralized semantic color tokens for NanoIsland across Liquid Glass (Light & Dark),
//! Classic Obsidian OLED, and `reduce_transparency` high-contrast matte fallbacks.
//!
//! All `srgb_rgba(...)` literals for NanoIsland live here so `shell-ui/src/island/` satisfies
//! `architecture_lints` Gate 20 with zero inline color literals.

use rune::Color;

use super::srgb_rgba;

/// Complete semantic color palette for NanoIsland capsules, expanded cards, HUD alerts,
/// waveform equalizers, and detached floating modules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IslandPalette {
    pub surface_bg: Color,
    pub surface_border: Color,
    pub surface_highlight: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub divider: Color,
    pub accent_media: Color,
    pub accent_timer: Color,
    pub accent_network_down: Color,
    pub accent_network_up: Color,
    pub accent_hud: Color,
    pub pill_button_bg: Color,
    pub pill_button_hover: Color,
    pub edge_strip_fill: Color,
    pub waveform_bar: Color,
    pub progress_track: Color,
    pub progress_fill: Color,
    pub detached_badge_bg: Color,
}

/// Converts a plugin card's `[r, g, b]` accent bytes with `alpha` into a linear-light [`Color`].
#[inline]
pub fn island_rgb_color(rgb: [u8; 3], alpha: f32) -> Color {
    srgb_rgba(rgb[0], rgb[1], rgb[2], alpha)
}

fn island_palette_obsidian(reduce_transparency: bool) -> IslandPalette {
    let border_alpha = if reduce_transparency { 0.34 } else { 0.22 };
    let highlight_alpha = if reduce_transparency { 0.24 } else { 0.16 };
    IslandPalette {
        surface_bg: srgb_rgba(7, 7, 10, if reduce_transparency { 0.99 } else { 0.96 }),
        surface_border: srgb_rgba(255, 255, 255, border_alpha),
        surface_highlight: srgb_rgba(255, 255, 255, highlight_alpha),
        text_primary: srgb_rgba(250, 251, 255, 0.98),
        text_secondary: srgb_rgba(202, 208, 222, 0.88),
        text_muted: srgb_rgba(146, 154, 170, 0.80),
        divider: srgb_rgba(255, 255, 255, 0.16),
        accent_media: srgb_rgba(255, 55, 95, 1.0),
        accent_timer: srgb_rgba(255, 159, 10, 1.0),
        accent_network_down: srgb_rgba(48, 209, 88, 1.0),
        accent_network_up: srgb_rgba(100, 210, 255, 1.0),
        accent_hud: srgb_rgba(10, 132, 255, 1.0),
        pill_button_bg: srgb_rgba(255, 255, 255, 0.12),
        pill_button_hover: srgb_rgba(255, 255, 255, 0.22),
        edge_strip_fill: srgb_rgba(14, 15, 20, 0.94),
        waveform_bar: srgb_rgba(255, 100, 130, 0.96),
        progress_track: srgb_rgba(255, 255, 255, 0.18),
        progress_fill: srgb_rgba(255, 255, 255, 0.94),
        detached_badge_bg: srgb_rgba(12, 13, 18, 0.90),
    }
}

fn island_palette_reduced(dark: bool) -> IslandPalette {
    if dark {
        IslandPalette {
            surface_bg: srgb_rgba(26, 28, 36, 0.98),
            surface_border: srgb_rgba(255, 255, 255, 0.28),
            surface_highlight: srgb_rgba(255, 255, 255, 0.14),
            text_primary: srgb_rgba(250, 251, 255, 0.98),
            text_secondary: srgb_rgba(202, 208, 222, 0.92),
            text_muted: srgb_rgba(154, 162, 178, 0.86),
            divider: srgb_rgba(255, 255, 255, 0.20),
            accent_media: srgb_rgba(255, 69, 105, 1.0),
            accent_timer: srgb_rgba(255, 170, 28, 1.0),
            accent_network_down: srgb_rgba(52, 214, 96, 1.0),
            accent_network_up: srgb_rgba(108, 212, 255, 1.0),
            accent_hud: srgb_rgba(32, 148, 255, 1.0),
            pill_button_bg: srgb_rgba(255, 255, 255, 0.14),
            pill_button_hover: srgb_rgba(255, 255, 255, 0.24),
            edge_strip_fill: srgb_rgba(44, 48, 60, 0.96),
            waveform_bar: srgb_rgba(255, 106, 138, 0.96),
            progress_track: srgb_rgba(255, 255, 255, 0.22),
            progress_fill: srgb_rgba(248, 250, 255, 0.96),
            detached_badge_bg: srgb_rgba(255, 255, 255, 0.16),
        }
    } else {
        IslandPalette {
            surface_bg: srgb_rgba(246, 247, 251, 0.99),
            surface_border: srgb_rgba(18, 22, 32, 0.22),
            surface_highlight: srgb_rgba(255, 255, 255, 0.90),
            text_primary: srgb_rgba(18, 20, 28, 0.98),
            text_secondary: srgb_rgba(64, 72, 88, 0.92),
            text_muted: srgb_rgba(104, 112, 128, 0.88),
            divider: srgb_rgba(18, 22, 32, 0.16),
            accent_media: srgb_rgba(224, 34, 78, 1.0),
            accent_timer: srgb_rgba(216, 114, 0, 1.0),
            accent_network_down: srgb_rgba(20, 148, 62, 1.0),
            accent_network_up: srgb_rgba(0, 114, 214, 1.0),
            accent_hud: srgb_rgba(0, 112, 240, 1.0),
            pill_button_bg: srgb_rgba(18, 22, 32, 0.08),
            pill_button_hover: srgb_rgba(18, 22, 32, 0.15),
            edge_strip_fill: srgb_rgba(218, 222, 232, 0.96),
            waveform_bar: srgb_rgba(224, 34, 78, 0.94),
            progress_track: srgb_rgba(18, 22, 32, 0.14),
            progress_fill: srgb_rgba(24, 28, 38, 0.92),
            detached_badge_bg: srgb_rgba(18, 22, 32, 0.09),
        }
    }
}

fn island_palette_glass(dark: bool) -> IslandPalette {
    if dark {
        IslandPalette {
            surface_bg: srgb_rgba(22, 24, 32, 0.56),
            surface_border: srgb_rgba(255, 255, 255, 0.20),
            surface_highlight: srgb_rgba(255, 255, 255, 0.14),
            text_primary: srgb_rgba(248, 250, 255, 0.96),
            text_secondary: srgb_rgba(206, 212, 226, 0.84),
            text_muted: srgb_rgba(156, 164, 182, 0.74),
            divider: srgb_rgba(255, 255, 255, 0.15),
            accent_media: srgb_rgba(255, 55, 95, 0.98),
            accent_timer: srgb_rgba(255, 159, 10, 0.98),
            accent_network_down: srgb_rgba(48, 209, 88, 0.98),
            accent_network_up: srgb_rgba(100, 210, 255, 0.98),
            accent_hud: srgb_rgba(10, 132, 255, 0.98),
            pill_button_bg: srgb_rgba(255, 255, 255, 0.11),
            pill_button_hover: srgb_rgba(255, 255, 255, 0.20),
            edge_strip_fill: srgb_rgba(245, 247, 255, 0.44),
            waveform_bar: srgb_rgba(255, 96, 130, 0.94),
            progress_track: srgb_rgba(255, 255, 255, 0.18),
            progress_fill: srgb_rgba(255, 255, 255, 0.92),
            detached_badge_bg: srgb_rgba(255, 255, 255, 0.13),
        }
    } else {
        IslandPalette {
            surface_bg: srgb_rgba(248, 250, 255, 0.62),
            surface_border: srgb_rgba(255, 255, 255, 0.72),
            surface_highlight: srgb_rgba(255, 255, 255, 0.82),
            text_primary: srgb_rgba(18, 22, 30, 0.95),
            text_secondary: srgb_rgba(68, 76, 92, 0.86),
            text_muted: srgb_rgba(106, 114, 130, 0.78),
            divider: srgb_rgba(18, 22, 32, 0.12),
            accent_media: srgb_rgba(232, 36, 82, 0.96),
            accent_timer: srgb_rgba(224, 120, 0, 0.96),
            accent_network_down: srgb_rgba(24, 156, 68, 0.96),
            accent_network_up: srgb_rgba(0, 122, 232, 0.96),
            accent_hud: srgb_rgba(0, 122, 255, 0.96),
            pill_button_bg: srgb_rgba(18, 22, 32, 0.07),
            pill_button_hover: srgb_rgba(18, 22, 32, 0.13),
            edge_strip_fill: srgb_rgba(24, 28, 38, 0.36),
            waveform_bar: srgb_rgba(232, 36, 82, 0.92),
            progress_track: srgb_rgba(18, 22, 32, 0.12),
            progress_fill: srgb_rgba(24, 28, 38, 0.88),
            detached_badge_bg: srgb_rgba(18, 22, 32, 0.08),
        }
    }
}

/// Resolves the semantic NanoIsland palette across Liquid Glass Light, Liquid Glass Dark,
/// Classic Obsidian OLED, and `reduce_transparency` high-contrast matte fallbacks.
pub fn island_palette(dark: bool, obsidian: bool, reduce_transparency: bool) -> IslandPalette {
    if obsidian {
        island_palette_obsidian(reduce_transparency)
    } else if reduce_transparency {
        island_palette_reduced(dark)
    } else {
        island_palette_glass(dark)
    }
}
