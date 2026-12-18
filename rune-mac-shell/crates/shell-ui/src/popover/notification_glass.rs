//! Notification surfaces inherit the untinted `CenterMist`-backed card material.
use super::*;
use crate::surface_material::GlobalSurfaceStyle;

pub(super) const CARD_RADIUS: f32 = 18.0;

pub(in crate::popover) fn card_tint(
    style: GlobalSurfaceStyle,
    dark: bool,
    reduced: bool,
) -> Color {
    crate::popover::floating_panels::mist_backed_card_fill(style, dark, reduced)
}

pub(in crate::popover) fn card_surface(
    card: El,
    style: GlobalSurfaceStyle,
    dark: bool,
    reduced: bool,
) -> El {
    crate::popover::floating_panels::mist_backed_card_material(style, dark, reduced).apply(card)
}
