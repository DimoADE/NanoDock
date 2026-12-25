//! Cursor-following zoomed pixel magnifier and color-picker loupe card for NanoShot.

use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass};
use macos_kit::tokens::glass::GlassTier;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, Live, SurfaceFit, col, el, row, spacer, text};

use shell_ui::colors::{shot_palette, shot_parse_hex_color};

use super::copy::shot_copy;
use super::state::ShotOverlayState;

pub(crate) const LOUPE_W_DIP: f32 = 166.0;
pub(crate) const LOUPE_H_DIP: f32 = 198.0;
const LOUPE_GRID_DIP: f32 = 128.0;

/// Builds the zoomed pixel grid and color readout loupe card anchored beside the cursor.
pub(crate) fn build_loupe_card(
    state: &ShotOverlayState,
    theme: &MacTheme,
    loupe_offset: &Live<[f32; 2]>,
) -> Option<El> {
    if !state.loupe.visible {
        return None;
    }
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);

    let mut grid_box = el()
        .key("shot-loupe-grid")
        .size(LOUPE_GRID_DIP, LOUPE_GRID_DIP)
        .radius(8.0)
        .continuous_corners()
        .clip_rounded(8.0)
        .fill(pal.card_thumb_fallback)
        .border(1.0, pal.loupe_grid_border);

    if let Some(px) = &state.loupe.grid_pixels {
        grid_box = grid_box.child(
            el().key("shot-loupe-pixels")
                .absolute(0.0, 0.0)
                .size(LOUPE_GRID_DIP, LOUPE_GRID_DIP)
                .pixels_fit(px, SurfaceFit::Fill),
        );
    }

    let center = LOUPE_GRID_DIP * 0.5;
    grid_box = grid_box
        .child(
            el().key("shot-loupe-cross-h")
                .absolute(0.0, center - 0.5)
                .size(LOUPE_GRID_DIP, 1.0)
                .fill(pal.loupe_crosshair),
        )
        .child(
            el().key("shot-loupe-cross-v")
                .absolute(center - 0.5, 0.0)
                .size(1.0, LOUPE_GRID_DIP)
                .fill(pal.loupe_crosshair),
        )
        .child(
            el().key("shot-loupe-center-cell")
                .absolute(center - 4.0, center - 4.0)
                .size(8.0, 8.0)
                .border(1.5, pal.selection_border),
        );

    let sample_color = shot_parse_hex_color(&state.loupe.hex_label, pal.accent);
    let hex_text = if state.loupe.hex_label.is_empty() {
        "#000000".to_owned()
    } else {
        state.loupe.hex_label.clone()
    };
    let rgb_text = if state.loupe.rgb_label.is_empty() {
        format!("{}, {}", state.loupe.phys_x, state.loupe.phys_y)
    } else {
        state.loupe.rgb_label.clone()
    };
    let (primary_readout, secondary_readout) = if state.loupe.show_rgb_primary {
        (rgb_text, format!("{hex_text}  ({}, {})", state.loupe.phys_x, state.loupe.phys_y))
    } else {
        (hex_text, rgb_text)
    };
    let coords_badge = format!("{}, {}", state.loupe.phys_x, state.loupe.phys_y);

    let card = col()
        .key("shot-loupe-card")
        .w(LOUPE_W_DIP)
        .padding(10.0)
        .gap(5.0)
        .radius(12.0)
        .continuous_corners()
        .fill(pal.loupe_bg)
        .border(1.0, pal.loupe_border)
        .child(el().w_full().center().child(grid_box))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().size(13.0, 13.0)
                        .radius(4.0)
                        .fill(sample_color)
                        .border(1.0, pal.loupe_grid_border),
                )
                .child(
                    text(primary_readout)
                        .font(
                            MacTypography::single_line(MacTextRole::Caption1, true).tabular_nums(),
                        )
                        .color(pal.text_primary)
                        .truncate(),
                )
                .child(spacer())
                .child(
                    text(coords_badge)
                        .font(
                            MacTypography::single_line(MacTextRole::Caption2, false).tabular_nums(),
                        )
                        .color(pal.text_muted),
                ),
        )
        .child(
            text(secondary_readout)
                .font(MacTypography::single_line(MacTextRole::Caption2, false).tabular_nums())
                .color(pal.text_secondary)
                .truncate(),
        )
        .child(
            text(copy.loupe_copy_hint)
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_muted)
                .truncate(),
        );

    let elevated = apply_elevation_shadow_level(
        apply_liquid_glass(card, GlassTier::Popover, theme),
        theme,
        ShadowElevation::Hud,
    );
    Some(
        el().key("shot-loupe-anchor")
            .absolute(0.0, 0.0)
            .live_offset(loupe_offset)
            .a11y_hidden()
            .child(elevated),
    )
}
