//! PixPin-style Liquid Glass custom color picker popover for NanoShot annotations.

use macos_kit::controls::MacSlider;
use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass};
use macos_kit::tokens::glass::GlassTier;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTextStyleExt, MacTheme, SurfaceContext};
use rune::{El, Spring, col, el, row, spacer, text};

use shell_ui::colors::{
    shot_palette, shot_parse_hex_color, shot_picker_hue_swatches, shot_rgba_color,
};

use super::copy::shot_copy;
use super::state::{SHOT_VIEWPORT_MARGIN_DIP, ShotOverlayState, ToolbarPlacement};

const PICKER_W_DIP: f32 = 248.0;
const PICKER_H_DIP: f32 = 228.0;

fn parse_hex_to_rgba(hex: &str) -> Option<[u8; 4]> {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() < 6 {
        return None;
    }
    let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
    let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
    let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
    Some([r, g, b, 255])
}

fn build_channel_slider(
    key: &str,
    label: &str,
    value: u8,
    channel_idx: usize,
    theme: &MacTheme,
    state: &ShotOverlayState,
) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let norm = (value as f32 / 255.0).clamp(0.0, 1.0);
    let display = if channel_idx == 3 {
        format!("{}%", (norm * 100.0).round() as u32)
    } else {
        value.to_string()
    };

    let slider = MacSlider::new(key, norm)
        .range(0.0..=1.0)
        .width(146.0)
        .label(label)
        .hide_label()
        .size(ControlSize::Small)
        .context(SurfaceContext::OverGlass)
        .on_change(move |st: &mut ShotOverlayState, v: f32, _done: bool| {
            let byte = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            st.custom_color_rgba[channel_idx] = byte;
            st.custom_color_active = true;
            if let Some(cb) = &st.callbacks.on_select_custom_color {
                cb(st.custom_color_rgba);
            }
        })
        .build(theme);

    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            el().w(16.0).child(
                text(label.to_owned())
                    .font(MacTypography::single_line(MacTextRole::Caption2, true))
                    .color(pal.text_secondary),
            ),
        )
        .child(slider)
        .child(
            el().w(34.0).justify_end().child(
                text(display)
                    .font(MacTypography::single_line(MacTextRole::Caption2, true).tabular_nums())
                    .color(pal.text_primary),
            ),
        )
}

fn build_hue_preset_grid(state: &ShotOverlayState) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let presets = shot_picker_hue_swatches();
    let mut grid = row().key("shot-picker-presets").w_full().gap(4.0).flex_wrap();
    for (idx, rgba) in presets.into_iter().enumerate() {
        let active = state.custom_color_active
            && state.custom_color_rgba[0] == rgba[0]
            && state.custom_color_rgba[1] == rgba[1]
            && state.custom_color_rgba[2] == rgba[2];
        let ring = if active {
            pal.swatch_ring_active
        } else {
            pal.swatch_ring_idle
        };
        let label = format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]);
        let btn = el()
            .key(format!("shot-picker-hue-{idx}"))
            .role("button")
            .label(label)
            .size(16.0, 16.0)
            .radius(5.0)
            .fill(shot_rgba_color(rgba))
            .border(if active { 1.75 } else { 1.0 }, ring)
            .hit()
            .token_motion(Spring::NONE)
            .on_press(move |st: &mut ShotOverlayState| {
                st.custom_color_rgba = [rgba[0], rgba[1], rgba[2], st.custom_color_rgba[3].max(32)];
                st.custom_color_active = true;
                if let Some(cb) = &st.callbacks.on_select_custom_color {
                    cb(st.custom_color_rgba);
                }
            });
        grid = grid.child(btn);
    }
    grid
}

fn build_recent_colors_row(state: &ShotOverlayState) -> Option<El> {
    if state.color_history_hex.is_empty() {
        return None;
    }
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let mut strip = row().key("shot-picker-recent").w_full().gap(4.0).flex_wrap();
    for (idx, hex) in state.color_history_hex.iter().take(10).enumerate() {
        let color = shot_parse_hex_color(hex, pal.accent);
        let parsed = parse_hex_to_rgba(hex);
        let label = hex.clone();
        let chip = el()
            .key(format!("shot-picker-hist-{idx}"))
            .role("button")
            .label(label)
            .size(18.0, 18.0)
            .radius(9.0)
            .fill(color)
            .border(1.0, pal.swatch_ring_idle)
            .hit()
            .token_motion(Spring::NONE)
            .on_press(move |st: &mut ShotOverlayState| {
                if let Some(rgba) = parsed {
                    st.custom_color_rgba = rgba;
                    st.custom_color_active = true;
                    if let Some(cb) = &st.callbacks.on_select_custom_color {
                        cb(rgba);
                    }
                }
            });
        strip = strip.child(chip);
    }
    Some(
        col()
            .w_full()
            .gap(4.0)
            .child(
                text(copy.history_colors_title)
                    .font(MacTypography::single_line(MacTextRole::Caption2, true))
                    .color(pal.text_secondary),
            )
            .child(strip),
    )
}

/// Builds the floating Liquid Glass custom color picker anchored near the secondary toolbar.
pub(crate) fn build_color_picker_popover(
    state: &ShotOverlayState,
    placement: ToolbarPlacement,
    theme: &MacTheme,
) -> Option<El> {
    if !state.color_picker_open || !state.effective_property_tool().uses_stroke_and_color() {
        return None;
    }
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let [r, g, b, a] = state.custom_color_rgba;
    let hex_text = format!("#{r:02X}{g:02X}{b:02X}");
    let rgb_text = format!("RGB({r}, {g}, {b})");

    let header = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            el().size(22.0, 22.0)
                .radius(6.0)
                .fill(shot_rgba_color(state.custom_color_rgba))
                .border(1.0, pal.panel_border),
        )
        .child(
            col()
                .gap(1.0)
                .child(
                    text(hex_text)
                        .font(MacTypography::single_line(MacTextRole::Caption1, true).tabular_nums())
                        .color(pal.text_primary),
                )
                .child(
                    text(rgb_text)
                        .font(MacTypography::single_line(MacTextRole::Caption2, false).tabular_nums())
                        .color(pal.text_secondary),
                ),
        )
        .child(spacer())
        .child(
            el().key("shot-picker-close")
                .role("button")
                .label(copy.action_close)
                .h(20.0)
                .px(8.0)
                .center()
                .radius(10.0)
                .fill(pal.toolbar_hover_bg)
                .hit()
                .token_motion(Spring::NONE)
                .on_press(|st: &mut ShotOverlayState| {
                    st.color_picker_open = false;
                })
                .child(
                    text(copy.action_close)
                        .font(MacTypography::single_line(MacTextRole::Caption2, true))
                        .color(pal.text_primary)
                        .a11y_hidden(),
                ),
        );

    let mut card = col()
        .key("shot-color-picker-popover")
        .w(PICKER_W_DIP)
        .padding(10.0)
        .gap(8.0)
        .radius(14.0)
        .continuous_corners()
        .motion(Spring::NONE)
        .child(header)
        .child(build_hue_preset_grid(state))
        .child(build_channel_slider("shot-cp-r", "R", r, 0, theme, state))
        .child(build_channel_slider("shot-cp-g", "G", g, 1, theme, state))
        .child(build_channel_slider("shot-cp-b", "B", b, 2, theme, state))
        .child(build_channel_slider("shot-cp-a", "A", a, 3, theme, state));

    if let Some(recent) = build_recent_colors_row(state) {
        card = card.child(recent);
    }

    let elevated = apply_elevation_shadow_level(
        apply_liquid_glass(card, GlassTier::Popover, theme),
        theme,
        ShadowElevation::MenuPopover,
    );

    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let max_x = (state.viewport_w_dip - margin - PICKER_W_DIP).max(margin);
    let max_y = (state.viewport_h_dip - margin - PICKER_H_DIP).max(margin);
    let raw_x = (placement.secondary_x + 48.0).clamp(margin, max_x);
    let raw_y = if placement.placed_above {
        (placement.secondary_y - PICKER_H_DIP - 8.0).clamp(margin, max_y)
    } else {
        (placement.secondary_y + 42.0).clamp(margin, max_y)
    };

    Some(
        el().key("shot-color-picker-anchor")
            .absolute(raw_x, raw_y)
            .child(elevated),
    )
}
