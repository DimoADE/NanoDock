//! Centralized color tokens for NanoShot screenshot, annotation, OCR, pin, scroll-stitch,
//! recording, HUD, and history views.
//!
//! All colors adapt across Light, Dark, and `reduce_transparency` modes so `shell-ui/src/shot/`
//! never scatters inline `srgb_rgba(...)` literals.

use rune::Color;

use super::srgb_rgba;

/// Complete semantic color palette for all NanoShot overlays and floating surfaces.
#[derive(Debug, Clone, Copy)]
pub struct ShotPalette {
    pub backdrop_dim: Color,
    pub selection_border: Color,
    pub selection_outer_shadow: Color,
    pub snap_border: Color,
    pub snap_fill: Color,
    pub handle_fill: Color,
    pub handle_border: Color,
    pub pill_bg: Color,
    pub pill_border: Color,
    pub pill_fg: Color,
    pub loupe_bg: Color,
    pub loupe_border: Color,
    pub loupe_crosshair: Color,
    pub loupe_grid_border: Color,
    pub panel_bg: Color,
    pub panel_border: Color,
    pub card_bg: Color,
    pub card_hover_bg: Color,
    pub card_border: Color,
    pub card_thumb_fallback: Color,
    pub toolbar_active_bg: Color,
    pub toolbar_active_fg: Color,
    pub toolbar_hover_bg: Color,
    pub toolbar_divider: Color,
    pub ocr_line_fill: Color,
    pub ocr_line_border: Color,
    pub translate_bg: Color,
    pub translate_border: Color,
    pub text_edit_bg: Color,
    pub text_edit_border: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub danger: Color,
    pub warning_bg: Color,
    pub warning_border: Color,
    pub warning_fg: Color,
    pub swatch_ring_active: Color,
    pub swatch_ring_idle: Color,
    pub pin_hud_bg: Color,
    pub pin_hud_fg: Color,
    pub pin_border: Color,
    pub pin_glow_border: Color,
    pub ruler_bg: Color,
    pub ruler_tick: Color,
    pub ruler_label: Color,
    pub crosshair_line: Color,
    pub hint_card_bg: Color,
    pub hint_card_border: Color,
    pub hint_keycap_bg: Color,
    pub rec_red: Color,
    pub rec_red_soft: Color,
    pub hud_keycap_bg: Color,
    pub hud_keycap_border: Color,
    pub hud_keycap_fg: Color,
    pub hud_ripple_left: Color,
    pub hud_ripple_right: Color,
}

/// Returns the 8 canonical macOS semantic annotation colors:
/// Red, Orange, Yellow, Green, Blue, Purple, Charcoal/Black, White.
#[inline]
pub fn shot_annotation_swatches() -> [Color; 8] {
    [
        srgb_rgba(255, 59, 48, 1.0),   // 0: Red
        srgb_rgba(255, 149, 0, 1.0),   // 1: Orange
        srgb_rgba(255, 204, 0, 1.0),   // 2: Yellow
        srgb_rgba(52, 199, 89, 1.0),   // 3: Green
        srgb_rgba(0, 122, 255, 1.0),   // 4: Blue
        srgb_rgba(175, 82, 222, 1.0),  // 5: Purple
        srgb_rgba(28, 28, 30, 1.0),    // 6: Black / Charcoal
        srgb_rgba(255, 255, 255, 1.0), // 7: White
    ]
}

/// Returns a 12-hue spectrum swatch row for the custom Liquid Glass color picker popover.
#[inline]
pub fn shot_picker_hue_swatches() -> [[u8; 4]; 12] {
    [
        [255, 59, 48, 255],
        [255, 112, 48, 255],
        [255, 149, 0, 255],
        [255, 204, 0, 255],
        [152, 212, 42, 255],
        [52, 199, 89, 255],
        [48, 176, 199, 255],
        [0, 122, 255, 255],
        [88, 86, 214, 255],
        [175, 82, 222, 255],
        [255, 45, 85, 255],
        [28, 28, 30, 255],
    ]
}

/// Converts a custom `[r, g, b, a]` byte tuple into a linear-light sRGB [`Color`].
#[inline]
pub fn shot_rgba_color(rgba: [u8; 4]) -> Color {
    srgb_rgba(rgba[0], rgba[1], rgba[2], (rgba[3] as f32 / 255.0).clamp(0.0, 1.0))
}

/// Returns the swatch color at `idx` (clamped to `0..8`).
#[inline]
pub fn shot_swatch_color(idx: usize) -> Color {
    let swatches = shot_annotation_swatches();
    swatches[idx.min(swatches.len() - 1)]
}

/// Parses a `#RRGGBB` hex string into a linear-light sRGB [`Color`], falling back to `fallback`.
pub fn shot_parse_hex_color(hex: &str, fallback: Color) -> Color {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() < 6 {
        return fallback;
    }
    let Ok(r) = u8::from_str_radix(&trimmed[0..2], 16) else {
        return fallback;
    };
    let Ok(g) = u8::from_str_radix(&trimmed[2..4], 16) else {
        return fallback;
    };
    let Ok(b) = u8::from_str_radix(&trimmed[4..6], 16) else {
        return fallback;
    };
    srgb_rgba(r, g, b, 1.0)
}

struct ShotSharedColors {
    accent: Color,
    danger: Color,
    backdrop_dim: Color,
    snap_border: Color,
    snap_fill: Color,
    ocr_line_fill: Color,
    ocr_line_border: Color,
    pin_hud_bg: Color,
    pin_hud_fg: Color,
    pin_glow_border: Color,
    rec_red: Color,
    rec_red_soft: Color,
    hud_keycap_bg: Color,
    hud_keycap_border: Color,
    hud_keycap_fg: Color,
    hud_ripple_left: Color,
    hud_ripple_right: Color,
}

fn shared_colors(dark: bool, reduce_transparency: bool) -> ShotSharedColors {
    ShotSharedColors {
        accent: if dark {
            srgb_rgba(10, 132, 255, 1.0)
        } else {
            srgb_rgba(0, 122, 255, 1.0)
        },
        danger: if dark {
            srgb_rgba(255, 69, 58, 1.0)
        } else {
            srgb_rgba(255, 59, 48, 1.0)
        },
        backdrop_dim: if reduce_transparency {
            srgb_rgba(8, 10, 14, 0.64)
        } else {
            srgb_rgba(8, 10, 16, 0.44)
        },
        snap_border: srgb_rgba(10, 132, 255, 0.96),
        snap_fill: Color::TRANSPARENT,
        ocr_line_fill: srgb_rgba(10, 132, 255, 0.16),
        ocr_line_border: srgb_rgba(64, 156, 255, 0.72),
        pin_hud_bg: srgb_rgba(18, 20, 26, if reduce_transparency { 0.96 } else { 0.80 }),
        pin_hud_fg: srgb_rgba(248, 250, 255, 0.98),
        pin_glow_border: srgb_rgba(64, 156, 255, 0.88),
        rec_red: srgb_rgba(255, 59, 48, 1.0),
        rec_red_soft: srgb_rgba(255, 59, 48, 0.18),
        hud_keycap_bg: srgb_rgba(20, 22, 30, if reduce_transparency { 0.96 } else { 0.84 }),
        hud_keycap_border: srgb_rgba(255, 255, 255, 0.26),
        hud_keycap_fg: srgb_rgba(248, 250, 255, 0.98),
        hud_ripple_left: srgb_rgba(10, 132, 255, 0.78),
        hud_ripple_right: srgb_rgba(255, 159, 10, 0.82),
    }
}

fn shot_palette_reduced(dark: bool, s: ShotSharedColors) -> ShotPalette {
    if dark {
        ShotPalette {
            backdrop_dim: s.backdrop_dim,
            selection_border: srgb_rgba(255, 255, 255, 0.96),
            selection_outer_shadow: srgb_rgba(0, 0, 0, 0.56),
            snap_border: s.snap_border,
            snap_fill: s.snap_fill,
            handle_fill: srgb_rgba(255, 255, 255, 1.0),
            handle_border: srgb_rgba(10, 132, 255, 1.0),
            pill_bg: srgb_rgba(28, 30, 38, 0.98),
            pill_border: srgb_rgba(255, 255, 255, 0.24),
            pill_fg: srgb_rgba(248, 250, 255, 0.98),
            loupe_bg: srgb_rgba(26, 28, 36, 0.98),
            loupe_border: srgb_rgba(255, 255, 255, 0.26),
            loupe_crosshair: srgb_rgba(10, 132, 255, 0.95),
            loupe_grid_border: srgb_rgba(255, 255, 255, 0.20),
            panel_bg: srgb_rgba(30, 32, 40, 0.98),
            panel_border: srgb_rgba(255, 255, 255, 0.22),
            card_bg: srgb_rgba(42, 45, 56, 0.98),
            card_hover_bg: srgb_rgba(54, 58, 72, 0.98),
            card_border: srgb_rgba(255, 255, 255, 0.16),
            card_thumb_fallback: srgb_rgba(24, 26, 34, 1.0),
            toolbar_active_bg: srgb_rgba(10, 132, 255, 0.95),
            toolbar_active_fg: srgb_rgba(255, 255, 255, 1.0),
            toolbar_hover_bg: srgb_rgba(255, 255, 255, 0.14),
            toolbar_divider: srgb_rgba(255, 255, 255, 0.20),
            ocr_line_fill: s.ocr_line_fill,
            ocr_line_border: s.ocr_line_border,
            translate_bg: srgb_rgba(24, 34, 48, 0.98),
            translate_border: srgb_rgba(64, 156, 255, 0.56),
            text_edit_bg: srgb_rgba(22, 24, 30, 0.98),
            text_edit_border: srgb_rgba(10, 132, 255, 0.72),
            text_primary: srgb_rgba(248, 250, 255, 0.98),
            text_secondary: srgb_rgba(194, 200, 214, 0.92),
            text_muted: srgb_rgba(148, 155, 170, 0.86),
            accent: s.accent,
            danger: s.danger,
            warning_bg: srgb_rgba(68, 48, 16, 0.98),
            warning_border: srgb_rgba(255, 184, 56, 0.65),
            warning_fg: srgb_rgba(255, 214, 102, 0.98),
            swatch_ring_active: srgb_rgba(255, 255, 255, 0.98),
            swatch_ring_idle: srgb_rgba(255, 255, 255, 0.28),
            pin_hud_bg: s.pin_hud_bg,
            pin_hud_fg: s.pin_hud_fg,
            pin_border: srgb_rgba(255, 255, 255, 0.22),
            pin_glow_border: s.pin_glow_border,
            ruler_bg: srgb_rgba(24, 26, 34, 0.94),
            ruler_tick: srgb_rgba(220, 228, 242, 0.78),
            ruler_label: srgb_rgba(232, 238, 248, 0.92),
            crosshair_line: srgb_rgba(64, 156, 255, 0.58),
            hint_card_bg: srgb_rgba(26, 28, 36, 0.96),
            hint_card_border: srgb_rgba(255, 255, 255, 0.20),
            hint_keycap_bg: srgb_rgba(255, 255, 255, 0.14),
            rec_red: s.rec_red,
            rec_red_soft: s.rec_red_soft,
            hud_keycap_bg: s.hud_keycap_bg,
            hud_keycap_border: s.hud_keycap_border,
            hud_keycap_fg: s.hud_keycap_fg,
            hud_ripple_left: s.hud_ripple_left,
            hud_ripple_right: s.hud_ripple_right,
        }
    } else {
        ShotPalette {
            backdrop_dim: s.backdrop_dim,
            selection_border: srgb_rgba(255, 255, 255, 0.98),
            selection_outer_shadow: srgb_rgba(0, 0, 0, 0.42),
            snap_border: s.snap_border,
            snap_fill: s.snap_fill,
            handle_fill: srgb_rgba(255, 255, 255, 1.0),
            handle_border: srgb_rgba(0, 122, 255, 1.0),
            pill_bg: srgb_rgba(246, 247, 250, 0.98),
            pill_border: srgb_rgba(0, 0, 0, 0.18),
            pill_fg: srgb_rgba(20, 22, 28, 0.96),
            loupe_bg: srgb_rgba(246, 247, 250, 0.98),
            loupe_border: srgb_rgba(0, 0, 0, 0.20),
            loupe_crosshair: srgb_rgba(0, 122, 255, 0.95),
            loupe_grid_border: srgb_rgba(0, 0, 0, 0.16),
            panel_bg: srgb_rgba(246, 247, 250, 0.98),
            panel_border: srgb_rgba(0, 0, 0, 0.18),
            card_bg: srgb_rgba(236, 238, 244, 0.98),
            card_hover_bg: srgb_rgba(226, 230, 238, 0.98),
            card_border: srgb_rgba(0, 0, 0, 0.14),
            card_thumb_fallback: srgb_rgba(222, 226, 234, 1.0),
            toolbar_active_bg: srgb_rgba(0, 122, 255, 0.96),
            toolbar_active_fg: srgb_rgba(255, 255, 255, 1.0),
            toolbar_hover_bg: srgb_rgba(0, 0, 0, 0.08),
            toolbar_divider: srgb_rgba(0, 0, 0, 0.16),
            ocr_line_fill: s.ocr_line_fill,
            ocr_line_border: s.ocr_line_border,
            translate_bg: srgb_rgba(235, 244, 255, 0.98),
            translate_border: srgb_rgba(0, 122, 255, 0.44),
            text_edit_bg: srgb_rgba(255, 255, 255, 0.99),
            text_edit_border: srgb_rgba(0, 122, 255, 0.65),
            text_primary: srgb_rgba(20, 22, 28, 0.96),
            text_secondary: srgb_rgba(78, 84, 96, 0.92),
            text_muted: srgb_rgba(116, 122, 136, 0.88),
            accent: s.accent,
            danger: s.danger,
            warning_bg: srgb_rgba(255, 244, 218, 0.98),
            warning_border: srgb_rgba(218, 134, 0, 0.55),
            warning_fg: srgb_rgba(148, 84, 0, 0.98),
            swatch_ring_active: srgb_rgba(0, 122, 255, 0.98),
            swatch_ring_idle: srgb_rgba(0, 0, 0, 0.22),
            pin_hud_bg: s.pin_hud_bg,
            pin_hud_fg: s.pin_hud_fg,
            pin_border: srgb_rgba(0, 0, 0, 0.18),
            pin_glow_border: s.pin_glow_border,
            ruler_bg: srgb_rgba(244, 246, 250, 0.94),
            ruler_tick: srgb_rgba(40, 46, 58, 0.72),
            ruler_label: srgb_rgba(26, 30, 40, 0.90),
            crosshair_line: srgb_rgba(0, 122, 255, 0.56),
            hint_card_bg: srgb_rgba(246, 247, 250, 0.96),
            hint_card_border: srgb_rgba(0, 0, 0, 0.16),
            hint_keycap_bg: srgb_rgba(0, 0, 0, 0.08),
            rec_red: s.rec_red,
            rec_red_soft: s.rec_red_soft,
            hud_keycap_bg: s.hud_keycap_bg,
            hud_keycap_border: s.hud_keycap_border,
            hud_keycap_fg: s.hud_keycap_fg,
            hud_ripple_left: s.hud_ripple_left,
            hud_ripple_right: s.hud_ripple_right,
        }
    }
}

fn shot_palette_glass(dark: bool, s: ShotSharedColors) -> ShotPalette {
    if dark {
        ShotPalette {
            backdrop_dim: s.backdrop_dim,
            selection_border: srgb_rgba(255, 255, 255, 0.92),
            selection_outer_shadow: srgb_rgba(0, 0, 0, 0.45),
            snap_border: s.snap_border,
            snap_fill: s.snap_fill,
            handle_fill: srgb_rgba(255, 255, 255, 0.98),
            handle_border: srgb_rgba(10, 132, 255, 0.96),
            pill_bg: srgb_rgba(24, 26, 34, 0.78),
            pill_border: srgb_rgba(255, 255, 255, 0.20),
            pill_fg: srgb_rgba(248, 250, 255, 0.96),
            loupe_bg: srgb_rgba(24, 26, 34, 0.82),
            loupe_border: srgb_rgba(255, 255, 255, 0.22),
            loupe_crosshair: srgb_rgba(10, 132, 255, 0.92),
            loupe_grid_border: srgb_rgba(255, 255, 255, 0.18),
            panel_bg: srgb_rgba(28, 30, 40, 0.78),
            panel_border: srgb_rgba(255, 255, 255, 0.18),
            card_bg: srgb_rgba(255, 255, 255, 0.08),
            card_hover_bg: srgb_rgba(255, 255, 255, 0.14),
            card_border: srgb_rgba(255, 255, 255, 0.14),
            card_thumb_fallback: srgb_rgba(20, 22, 30, 0.85),
            toolbar_active_bg: srgb_rgba(10, 132, 255, 0.88),
            toolbar_active_fg: srgb_rgba(255, 255, 255, 1.0),
            toolbar_hover_bg: srgb_rgba(255, 255, 255, 0.12),
            toolbar_divider: srgb_rgba(255, 255, 255, 0.18),
            ocr_line_fill: s.ocr_line_fill,
            ocr_line_border: s.ocr_line_border,
            translate_bg: srgb_rgba(10, 132, 255, 0.14),
            translate_border: srgb_rgba(64, 156, 255, 0.42),
            text_edit_bg: srgb_rgba(18, 20, 28, 0.76),
            text_edit_border: srgb_rgba(64, 156, 255, 0.65),
            text_primary: srgb_rgba(248, 250, 255, 0.95),
            text_secondary: srgb_rgba(200, 206, 220, 0.82),
            text_muted: srgb_rgba(156, 164, 180, 0.74),
            accent: s.accent,
            danger: s.danger,
            warning_bg: srgb_rgba(255, 179, 64, 0.18),
            warning_border: srgb_rgba(255, 179, 64, 0.45),
            warning_fg: srgb_rgba(255, 212, 102, 0.96),
            swatch_ring_active: srgb_rgba(255, 255, 255, 0.96),
            swatch_ring_idle: srgb_rgba(255, 255, 255, 0.24),
            pin_hud_bg: s.pin_hud_bg,
            pin_hud_fg: s.pin_hud_fg,
            pin_border: srgb_rgba(255, 255, 255, 0.18),
            pin_glow_border: s.pin_glow_border,
            ruler_bg: srgb_rgba(18, 20, 28, 0.76),
            ruler_tick: srgb_rgba(235, 240, 252, 0.68),
            ruler_label: srgb_rgba(240, 244, 255, 0.88),
            crosshair_line: srgb_rgba(64, 156, 255, 0.48),
            hint_card_bg: srgb_rgba(22, 24, 34, 0.78),
            hint_card_border: srgb_rgba(255, 255, 255, 0.16),
            hint_keycap_bg: srgb_rgba(255, 255, 255, 0.12),
            rec_red: s.rec_red,
            rec_red_soft: s.rec_red_soft,
            hud_keycap_bg: s.hud_keycap_bg,
            hud_keycap_border: s.hud_keycap_border,
            hud_keycap_fg: s.hud_keycap_fg,
            hud_ripple_left: s.hud_ripple_left,
            hud_ripple_right: s.hud_ripple_right,
        }
    } else {
        ShotPalette {
            backdrop_dim: s.backdrop_dim,
            selection_border: srgb_rgba(255, 255, 255, 0.95),
            selection_outer_shadow: srgb_rgba(0, 0, 0, 0.36),
            snap_border: s.snap_border,
            snap_fill: s.snap_fill,
            handle_fill: srgb_rgba(255, 255, 255, 1.0),
            handle_border: srgb_rgba(0, 122, 255, 0.95),
            pill_bg: srgb_rgba(250, 251, 255, 0.84),
            pill_border: srgb_rgba(0, 0, 0, 0.12),
            pill_fg: srgb_rgba(22, 24, 30, 0.94),
            loupe_bg: srgb_rgba(250, 251, 255, 0.86),
            loupe_border: srgb_rgba(0, 0, 0, 0.14),
            loupe_crosshair: srgb_rgba(0, 122, 255, 0.92),
            loupe_grid_border: srgb_rgba(0, 0, 0, 0.14),
            panel_bg: srgb_rgba(248, 250, 254, 0.84),
            panel_border: srgb_rgba(255, 255, 255, 0.72),
            card_bg: srgb_rgba(255, 255, 255, 0.62),
            card_hover_bg: srgb_rgba(255, 255, 255, 0.82),
            card_border: srgb_rgba(0, 0, 0, 0.10),
            card_thumb_fallback: srgb_rgba(232, 236, 244, 0.90),
            toolbar_active_bg: srgb_rgba(0, 122, 255, 0.90),
            toolbar_active_fg: srgb_rgba(255, 255, 255, 1.0),
            toolbar_hover_bg: srgb_rgba(0, 0, 0, 0.06),
            toolbar_divider: srgb_rgba(0, 0, 0, 0.12),
            ocr_line_fill: s.ocr_line_fill,
            ocr_line_border: s.ocr_line_border,
            translate_bg: srgb_rgba(0, 122, 255, 0.08),
            translate_border: srgb_rgba(0, 122, 255, 0.32),
            text_edit_bg: srgb_rgba(255, 255, 255, 0.84),
            text_edit_border: srgb_rgba(0, 122, 255, 0.55),
            text_primary: srgb_rgba(20, 24, 32, 0.94),
            text_secondary: srgb_rgba(78, 86, 102, 0.84),
            text_muted: srgb_rgba(116, 124, 140, 0.78),
            accent: s.accent,
            danger: s.danger,
            warning_bg: srgb_rgba(255, 159, 10, 0.14),
            warning_border: srgb_rgba(218, 134, 0, 0.42),
            warning_fg: srgb_rgba(156, 86, 0, 0.96),
            swatch_ring_active: srgb_rgba(0, 122, 255, 0.96),
            swatch_ring_idle: srgb_rgba(0, 0, 0, 0.18),
            pin_hud_bg: s.pin_hud_bg,
            pin_hud_fg: s.pin_hud_fg,
            pin_border: srgb_rgba(0, 0, 0, 0.14),
            pin_glow_border: s.pin_glow_border,
            ruler_bg: srgb_rgba(248, 250, 254, 0.80),
            ruler_tick: srgb_rgba(32, 38, 48, 0.62),
            ruler_label: srgb_rgba(24, 28, 36, 0.86),
            crosshair_line: srgb_rgba(0, 122, 255, 0.44),
            hint_card_bg: srgb_rgba(248, 250, 254, 0.82),
            hint_card_border: srgb_rgba(0, 0, 0, 0.12),
            hint_keycap_bg: srgb_rgba(0, 0, 0, 0.07),
            rec_red: s.rec_red,
            rec_red_soft: s.rec_red_soft,
            hud_keycap_bg: s.hud_keycap_bg,
            hud_keycap_border: s.hud_keycap_border,
            hud_keycap_fg: s.hud_keycap_fg,
            hud_ripple_left: s.hud_ripple_left,
            hud_ripple_right: s.hud_ripple_right,
        }
    }
}

/// Semantic icon colors for the NanoShot floating annotation & capture toolbar.
///
/// Tuned for legibility and balanced vibrancy over Dock-matched Tinted Liquid Glass in both
/// Light and Dark appearances.
#[derive(Debug, Clone, Copy)]
pub struct ShotToolbarIconColors {
    pub shape: Color,
    pub arrow_line: Color,
    pub draw: Color,
    pub text_step: Color,
    pub redact: Color,
    pub focus_lens: Color,
    pub eraser: Color,
    pub history_edit: Color,
    pub ruler: Color,
    pub stitch: Color,
    pub record: Color,
    pub ocr: Color,
    pub pin: Color,
    pub save: Color,
    pub confirm: Color,
    pub confirm_bg: Color,
    pub cancel: Color,
    pub tooltip_bg: Color,
    pub tooltip_border: Color,
    pub tooltip_fg: Color,
}

/// Resolves semantic toolbar icon and tooltip colors for `(dark, reduce_transparency)`.
pub fn shot_toolbar_icon_colors(dark: bool, reduce_transparency: bool) -> ShotToolbarIconColors {
    if dark {
        ShotToolbarIconColors {
            shape: srgb_rgba(64, 156, 255, 1.0),
            arrow_line: srgb_rgba(255, 122, 69, 1.0),
            draw: srgb_rgba(255, 204, 48, 1.0),
            text_step: srgb_rgba(198, 114, 255, 1.0),
            redact: srgb_rgba(72, 202, 245, 1.0),
            focus_lens: srgb_rgba(74, 222, 128, 1.0),
            eraser: srgb_rgba(255, 100, 130, 1.0),
            history_edit: srgb_rgba(148, 206, 255, 0.96),
            ruler: srgb_rgba(90, 218, 214, 1.0),
            stitch: srgb_rgba(100, 210, 255, 1.0),
            record: srgb_rgba(255, 79, 68, 1.0),
            ocr: srgb_rgba(191, 90, 242, 1.0),
            pin: srgb_rgba(255, 169, 46, 1.0),
            save: srgb_rgba(64, 156, 255, 1.0),
            confirm: srgb_rgba(52, 214, 106, 1.0),
            confirm_bg: srgb_rgba(48, 209, 88, if reduce_transparency { 0.24 } else { 0.20 }),
            cancel: srgb_rgba(255, 84, 74, 1.0),
            tooltip_bg: srgb_rgba(22, 24, 32, if reduce_transparency { 0.98 } else { 0.88 }),
            tooltip_border: srgb_rgba(255, 255, 255, 0.22),
            tooltip_fg: srgb_rgba(248, 250, 255, 0.98),
        }
    } else {
        ShotToolbarIconColors {
            shape: srgb_rgba(0, 110, 240, 1.0),
            arrow_line: srgb_rgba(226, 82, 28, 1.0),
            draw: srgb_rgba(202, 122, 0, 1.0),
            text_step: srgb_rgba(142, 54, 208, 1.0),
            redact: srgb_rgba(0, 130, 178, 1.0),
            focus_lens: srgb_rgba(22, 148, 66, 1.0),
            eraser: srgb_rgba(218, 38, 78, 1.0),
            history_edit: srgb_rgba(38, 108, 176, 1.0),
            ruler: srgb_rgba(8, 134, 156, 1.0),
            stitch: srgb_rgba(10, 118, 214, 1.0),
            record: srgb_rgba(224, 42, 34, 1.0),
            ocr: srgb_rgba(138, 58, 194, 1.0),
            pin: srgb_rgba(216, 114, 0, 1.0),
            save: srgb_rgba(0, 106, 232, 1.0),
            confirm: srgb_rgba(20, 148, 58, 1.0),
            confirm_bg: srgb_rgba(40, 184, 78, if reduce_transparency { 0.20 } else { 0.16 }),
            cancel: srgb_rgba(220, 44, 36, 1.0),
            tooltip_bg: srgb_rgba(28, 30, 38, if reduce_transparency { 0.98 } else { 0.88 }),
            tooltip_border: srgb_rgba(255, 255, 255, 0.22),
            tooltip_fg: srgb_rgba(248, 250, 255, 0.98),
        }
    }
}

/// Resolves the full NanoShot semantic palette for `(dark, reduce_transparency)`.
pub fn shot_palette(dark: bool, reduce_transparency: bool) -> ShotPalette {
    let shared = shared_colors(dark, reduce_transparency);
    if reduce_transparency {
        shot_palette_reduced(dark, shared)
    } else {
        shot_palette_glass(dark, shared)
    }
}
