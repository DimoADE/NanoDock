//! Polished macOS Sequoia / Tahoe chrome surface & control tokens for Dock and Control Center.

use rune::Color;

use super::core::srgb_rgba;

pub(crate) fn launchpad_surface(dark: bool) -> Color {
    if dark {
        srgb_rgba(10, 12, 16, 0.72)
    } else {
        srgb_rgba(168, 174, 186, 0.68)
    }
}

/// Deepened translucent backdrop veil layered over the fullscreen Launchpad blur.
pub(crate) fn launchpad_gray_mask(dark: bool) -> Color {
    if dark {
        srgb_rgba(8, 10, 14, 0.32)
    } else {
        srgb_rgba(44, 48, 58, 0.22)
    }
}

/// Outer radial vignette color around the fullscreen Launchpad edges.
pub(crate) fn launchpad_vignette_edge(dark: bool) -> Color {
    Color::BLACK.alpha(if dark { 0.46 } else { 0.24 })
}

/// Backdrop dim alpha behind an expanded fullscreen Launchpad folder.
pub(crate) fn launchpad_folder_dim_alpha(dark: bool) -> f32 {
    if dark { 0.48 } else { 0.06 }
}

/// Theme-aware panel backdrop plate used when `CenterMist` is not active (e.g. Reduce Transparency).
/// Solid when transparency is reduced.
pub(crate) fn center_backdrop(dark: bool, reduced: bool) -> Color {
    if dark {
        srgb_rgba(26, 27, 32, if reduced { 1.0 } else { 0.68 })
    } else {
        srgb_rgba(242, 243, 247, if reduced { 1.0 } else { 0.78 })
    }
}

/// High-contrast `(primary, secondary, muted)` deep charcoal foreground ink for Light-theme
/// floating cards over the bright `CenterMist` backdrop.
pub(crate) fn mist_panel_light_ink() -> (Color, Color, Color) {
    (
        srgb_rgba(16, 17, 22, 0.96),
        srgb_rgba(20, 22, 28, 0.78),
        srgb_rgba(24, 26, 34, 0.62),
    )
}

/// Unified frosted-glass surface fill used across cards, dock, and overlays when
/// `GlobalMaterialMode::Frosted` (or `reduce_transparency`) is active.
pub fn frosted_surface_fill(dark: bool, reduced: bool, tinted: bool) -> Color {
    match (reduced, tinted, dark) {
        (true, _, true) => srgb_rgba(53, 54, 59, 1.0),
        (true, _, false) => srgb_rgba(246, 246, 248, 1.0),
        (_, true, true) => srgb_rgba(55, 59, 76, 0.82),
        (_, true, false) => srgb_rgba(227, 233, 251, 0.84),
        (_, false, true) => srgb_rgba(56, 57, 63, 0.65),
        (_, false, false) => srgb_rgba(250, 250, 252, 0.65),
    }
}

/// Vibrant blend tint for the `1px` Dock vertical zone divider:
/// - Dark mode uses subtle white additive `LinearDodge` (`rgba(255, 255, 255, 0.25)`).
/// - Light mode uses crisp charcoal subtractive `LinearBurn` (`rgba(26, 26, 32, 0.18)`) so the
///   divider remains clearly legible over bright `#F2F4F8` Liquid Glass plates.
#[inline]
pub fn dock_divider_vibrant_tint(dark: bool) -> Color {
    if dark {
        srgb_rgba(0xFF, 0xFF, 255, 0x40 as f32 / 255.0)
    } else {
        srgb_rgba(26, 26, 32, 0.18)
    }
}

/// Control Center capsule slider active fill color (macOS Sequoia pure white fill across both
/// Dark and Light themes; subtle neutral tint when muted).
#[inline]
pub fn cc_slider_fill_color(dark: bool, muted: bool) -> Color {
    if muted {
        if dark {
            Color::WHITE.alpha(0.34)
        } else {
            srgb_rgba(24, 26, 34, 0.22)
        }
    } else if dark {
        Color::WHITE.alpha(0.95)
    } else {
        Color::WHITE
    }
}

/// Control Center capsule slider active fill hairline border (provides crisp contrast against
/// light-mode silver troughs when the slider fill is pure white).
#[inline]
pub fn cc_slider_fill_border_color(dark: bool, muted: bool) -> Color {
    if dark || muted {
        Color::TRANSPARENT
    } else {
        srgb_rgba(0, 0, 0, 0.08)
    }
}

/// Control Center capsule slider trough border color across Dark and Light themes.
#[inline]
pub fn cc_slider_trough_border_color(dark: bool) -> Color {
    if dark {
        Color::WHITE.alpha(0.09)
    } else {
        srgb_rgba(0, 0, 0, 0.08)
    }
}

/// Embedded leading glyph color inside Control Center Sequoia capsule sliders.
#[inline]
pub fn cc_slider_embedded_glyph_color(dark: bool, muted: bool, over_white_fill: bool) -> Color {
    if muted {
        if dark && !over_white_fill {
            Color::WHITE.alpha(0.55)
        } else {
            srgb_rgba(28, 30, 38, 0.52)
        }
    } else if over_white_fill {
        srgb_rgba(28, 30, 38, 0.78)
    } else if dark {
        Color::WHITE.alpha(0.82)
    } else {
        srgb_rgba(28, 30, 38, 0.72)
    }
}

/// Vertical divider line inside the Control Center footer CPU/RAM telemetry pill.
#[inline]
pub fn cc_telemetry_divider_color(dark: bool) -> Color {
    if dark {
        Color::WHITE.alpha(0.14)
    } else {
        srgb_rgba(0, 0, 0, 0.12)
    }
}

/// Native high-craft Dock tooltip capsule fill gradient `(top, bottom)` across Light, Dark, and
/// Reduce Transparency states without triggering an `InWindowBlur` render-pass split.
#[inline]
pub fn dock_tooltip_capsule_gradient(dark: bool, reduce_transparency: bool) -> (Color, Color) {
    if reduce_transparency {
        if dark {
            (srgb_rgba(32, 34, 42, 0.97), srgb_rgba(25, 27, 34, 0.97))
        } else {
            (srgb_rgba(248, 249, 252, 0.98), srgb_rgba(241, 243, 248, 0.98))
        }
    } else if dark {
        (srgb_rgba(36, 38, 46, 0.86), srgb_rgba(26, 28, 35, 0.83))
    } else {
        (srgb_rgba(250, 251, 254, 0.90), srgb_rgba(241, 244, 250, 0.87))
    }
}

/// Crisp hairline border color for the native Dock tooltip capsule across Light, Dark, and
/// Reduce Transparency states.
#[inline]
pub fn dock_tooltip_capsule_border(dark: bool, reduce_transparency: bool) -> Color {
    if reduce_transparency {
        if dark {
            Color::WHITE.alpha(0.34)
        } else {
            srgb_rgba(0, 0, 0, 0.30)
        }
    } else if dark {
        Color::WHITE.alpha(0.22)
    } else {
        srgb_rgba(0, 0, 0, 0.14)
    }
}

/// Safe elevated-opacity matte-frosted fallback fill used when DWM `HostBackdrop` is unavailable
/// (e.g. Windows 10 or DirectComposition backdrop attachment failure) so glass surfaces stay
/// clean and legible (`>= 0.90` light / `>= 0.88` dark) instead of turning muddy or black.
#[inline]
pub fn host_backdrop_unavailable_surface_fill(dark: bool, tinted: bool) -> Color {
    match (dark, tinted) {
        (true, true) => srgb_rgba(34, 36, 46, 0.90),
        (true, false) => srgb_rgba(38, 40, 48, 0.88),
        (false, true) => srgb_rgba(244, 246, 252, 0.93),
        (false, false) => srgb_rgba(248, 249, 253, 0.91),
    }
}
