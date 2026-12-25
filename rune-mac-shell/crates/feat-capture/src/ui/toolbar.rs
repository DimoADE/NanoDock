//! Dual-tier floating Dock-matched Tinted Liquid Glass annotation & capture toolbar for NanoShot.

use macos_kit::controls::MacSlider;
use macos_kit::icons::MacIcon;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTextStyleExt, MacTheme, SurfaceContext};
use rune::{Color, El, Icon, Spring, Tx, el, icon, row, text};

use shell_ui::colors::{
    ShotToolbarIconColors, shot_annotation_swatches, shot_palette, shot_rgba_color,
    shot_toolbar_icon_colors,
};

use super::color_picker_view::build_color_picker_popover;
use super::copy::{format_tool_tooltip, shot_copy};
use super::state::{
    SHOT_CORNER_RADIUS_PRESETS, SHOT_VIEWPORT_MARGIN_DIP, ShotOverlayState, ShotPhase, ShotRectDip,
    ShotToolKind, ShotToolbarTooltip, ToolbarPlacement, apply_shot_toolbar_light_glass,
    build_shot_theme, compute_toolbar_placement,
};

/// Estimated outer width of the primary Liquid Glass toolbar capsule (DIPs).
pub const SHOT_PRIMARY_TOOLBAR_W_DIP: f32 = 1020.0;
/// Outer height of the primary Liquid Glass toolbar capsule (DIPs).
pub const SHOT_PRIMARY_TOOLBAR_H_DIP: f32 = 46.0;
/// Outer height of the secondary property Liquid Glass capsule (DIPs).
pub const SHOT_SECONDARY_TOOLBAR_H_DIP: f32 = 40.0;

const TOOLBAR_PAD_X_DIP: f32 = 8.0;
const TOOLBAR_BTN_SIZE_DIP: f32 = 34.0;
const TOOLBAR_BTN_RADIUS_DIP: f32 = 9.0;
const TOOLBAR_ICON_SIZE_DIP: f32 = 19.0;
const TOOLBAR_BTN_GAP_DIP: f32 = 2.0;
const TOOLBAR_SEP_W_DIP: f32 = 9.0;
const TOOLBAR_SEP_H_DIP: f32 = 20.0;
const TOOLTIP_H_DIP: f32 = 28.0;
const TOOLTIP_GAP_DIP: f32 = 8.0;
const TOOLTIP_PAD_X_DIP: f32 = 10.0;

#[inline]
const fn icon_for_tool(tool: ShotToolKind) -> &'static Icon {
    match tool {
        ShotToolKind::Select => &MacIcon::CURSOR_ARROW,
        ShotToolKind::Rectangle => &MacIcon::RECTANGLE,
        ShotToolKind::Ellipse => &MacIcon::CIRCLE,
        ShotToolKind::Arrow => &MacIcon::ARROW_UP_RIGHT,
        ShotToolKind::Polyline => &MacIcon::POLYLINE,
        ShotToolKind::Freehand => &MacIcon::PENCIL,
        ShotToolKind::Line => &MacIcon::LINE_DIAGONAL,
        ShotToolKind::StepMarker => &MacIcon::NUMBER_CIRCLE,
        ShotToolKind::Text => &MacIcon::TEXTFORMAT,
        ShotToolKind::Watermark => &MacIcon::WATERMARK,
        ShotToolKind::Highlighter => &MacIcon::HIGHLIGHTER,
        ShotToolKind::Spotlight => &MacIcon::SPOTLIGHT_SUN,
        ShotToolKind::Mosaic => &MacIcon::MOSAIC_GRID,
        ShotToolKind::Blur => &MacIcon::BLUR_DROP,
        ShotToolKind::SolidRedact => &MacIcon::REDACT_FILL,
        ShotToolKind::Magnifier => &MacIcon::LOUPE_MAGNIFY,
        ShotToolKind::Eraser => &MacIcon::ERASER,
    }
}

#[inline]
const fn color_for_tool(tool: ShotToolKind, ic: &ShotToolbarIconColors) -> Color {
    match tool {
        ShotToolKind::Select | ShotToolKind::Rectangle | ShotToolKind::Ellipse => ic.shape,
        ShotToolKind::Arrow | ShotToolKind::Polyline | ShotToolKind::Line => ic.arrow_line,
        ShotToolKind::Freehand | ShotToolKind::Highlighter => ic.draw,
        ShotToolKind::StepMarker | ShotToolKind::Text | ShotToolKind::Watermark => ic.text_step,
        ShotToolKind::Mosaic | ShotToolKind::Blur | ShotToolKind::SolidRedact => ic.redact,
        ShotToolKind::Spotlight | ShotToolKind::Magnifier => ic.focus_lens,
        ShotToolKind::Eraser => ic.eraser,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_colored_toolbar_button(
    key: String,
    glyph: &'static Icon,
    tooltip: String,
    anchor_x_in_bar: f32,
    icon_color: Color,
    idle_bg: Color,
    active: bool,
    enabled: bool,
    pal: shell_ui::colors::ShotPalette,
    on_press: impl Fn(&mut ShotOverlayState, &mut Tx) + 'static,
) -> El {
    let fg = if active {
        pal.toolbar_active_fg
    } else {
        icon_color
    };
    let bg = if active { icon_color } else { idle_bg };
    let hover_bg = if active {
        icon_color
    } else {
        pal.toolbar_hover_bg
    };

    let tip_for_hover = tooltip.clone();
    let btn = el()
        .key(key)
        .role("button")
        .label(tooltip)
        .size(TOOLBAR_BTN_SIZE_DIP, TOOLBAR_BTN_SIZE_DIP)
        .center()
        .radius(TOOLBAR_BTN_RADIUS_DIP)
        .continuous_corners()
        .fill(bg)
        .hover(hover_bg)
        .hit()
        .token_motion(Spring::NONE)
        .on_hover_change(move |st: &mut ShotOverlayState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.hovered_tooltip = Some(ShotToolbarTooltip {
                    label: tip_for_hover.clone(),
                    anchor_x_in_bar,
                });
            } else if st
                .hovered_tooltip
                .as_ref()
                .is_some_and(|cur| cur.label == tip_for_hover)
            {
                st.hovered_tooltip = None;
            }
        })
        .on_press(move |st: &mut ShotOverlayState, tx: &mut Tx| {
            if enabled {
                on_press(st, tx);
            }
        })
        .child(
            icon(glyph, TOOLBAR_ICON_SIZE_DIP)
                .color(fg)
                .a11y_hidden(),
        );

    if enabled {
        btn
    } else {
        btn.layer_opacity(0.36)
    }
}

fn build_toolbar_separator(key: &'static str, divider_color: Color) -> El {
    row()
        .key(key)
        .w(TOOLBAR_SEP_W_DIP)
        .h(TOOLBAR_BTN_SIZE_DIP)
        .center()
        .a11y_hidden()
        .child(
            el().size(1.0, TOOLBAR_SEP_H_DIP)
                .radius(0.5)
                .fill(divider_color),
        )
}

fn advance_btn_center(cx: &mut f32) -> f32 {
    let center = *cx + TOOLBAR_BTN_SIZE_DIP * 0.5;
    *cx += TOOLBAR_BTN_SIZE_DIP + TOOLBAR_BTN_GAP_DIP;
    center
}

fn advance_sep(cx: &mut f32) {
    *cx += TOOLBAR_SEP_W_DIP + TOOLBAR_BTN_GAP_DIP;
}

fn append_primary_edit_and_ext_buttons(
    mut bar: El,
    cursor_x: &mut f32,
    state: &ShotOverlayState,
    pal: shell_ui::colors::ShotPalette,
    ic: &ShotToolbarIconColors,
) -> El {
    let copy = shot_copy(state.locale);
    bar = bar.child(build_toolbar_separator(
        "shot-toolbar-sep-edit",
        pal.toolbar_divider,
    ));
    advance_sep(cursor_x);

    let undo_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-undo".to_owned(),
        &MacIcon::UNDO,
        format!("{} (Ctrl+Z)", copy.action_undo),
        undo_center,
        ic.history_edit,
        Color::TRANSPARENT,
        false,
        state.can_undo,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_undo {
                cb();
            }
        },
    ));

    let redo_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-redo".to_owned(),
        &MacIcon::REDO,
        format!("{} (Ctrl+Y)", copy.action_redo),
        redo_center,
        ic.history_edit,
        Color::TRANSPARENT,
        false,
        state.can_redo,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_redo {
                cb();
            }
        },
    ));

    let ruler_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-ruler".to_owned(),
        &MacIcon::RULER,
        copy.action_ruler.to_owned(),
        ruler_center,
        ic.ruler,
        Color::TRANSPARENT,
        state.ruler_enabled,
        true,
        pal,
        |st, _tx| {
            st.ruler_enabled = !st.ruler_enabled;
            if let Some(cb) = &st.callbacks.on_toggle_ruler {
                cb();
            }
        },
    ));

    bar = bar.child(build_toolbar_separator(
        "shot-toolbar-sep-ext",
        pal.toolbar_divider,
    ));
    advance_sep(cursor_x);

    let stitch_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-stitch".to_owned(),
        &MacIcon::SCROLL_CAPTURE,
        copy.action_scroll_stitch.to_owned(),
        stitch_center,
        ic.stitch,
        Color::TRANSPARENT,
        false,
        true,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_start_scroll_stitch {
                cb();
            }
        },
    ));

    let record_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-record".to_owned(),
        &MacIcon::RECORD_CIRCLE,
        copy.action_record.to_owned(),
        record_center,
        ic.record,
        Color::TRANSPARENT,
        false,
        true,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_start_recording {
                cb();
            }
        },
    ));

    let ocr_active = state.phase == ShotPhase::OcrOverlay;
    let ocr_center = advance_btn_center(cursor_x);
    bar.child(build_colored_toolbar_button(
        "shot-act-ocr".to_owned(),
        &MacIcon::OCR_TEXT_VIEWFINDER,
        copy.action_ocr.to_owned(),
        ocr_center,
        ic.ocr,
        Color::TRANSPARENT,
        ocr_active,
        true,
        pal,
        |st, _tx| {
            st.phase = ShotPhase::OcrOverlay;
            if let Some(cb) = &st.callbacks.on_trigger_ocr {
                cb();
            }
        },
    ))
}

fn append_primary_export_buttons(
    mut bar: El,
    cursor_x: &mut f32,
    state: &ShotOverlayState,
    pal: shell_ui::colors::ShotPalette,
    ic: &ShotToolbarIconColors,
) -> El {
    let copy = shot_copy(state.locale);
    bar = bar.child(build_toolbar_separator(
        "shot-toolbar-sep-export",
        pal.toolbar_divider,
    ));
    advance_sep(cursor_x);

    let pin_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-pin".to_owned(),
        &MacIcon::PIN,
        copy.action_pin.to_owned(),
        pin_center,
        ic.pin,
        Color::TRANSPARENT,
        false,
        true,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_pin {
                cb();
            }
        },
    ));

    let save_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-save".to_owned(),
        &MacIcon::FLOPPY_SAVE,
        format!("{} (Ctrl+S)", copy.action_save),
        save_center,
        ic.save,
        Color::TRANSPARENT,
        false,
        true,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_save {
                cb();
            }
        },
    ));

    let copy_center = advance_btn_center(cursor_x);
    bar = bar.child(build_colored_toolbar_button(
        "shot-act-copy".to_owned(),
        &MacIcon::CHECKMARK,
        format!("{} (Enter)", copy.action_copy),
        copy_center,
        ic.confirm,
        ic.confirm_bg,
        false,
        true,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_copy {
                cb();
            }
        },
    ));

    let cancel_center = advance_btn_center(cursor_x);
    bar.child(build_colored_toolbar_button(
        "shot-act-cancel".to_owned(),
        &MacIcon::XMARK,
        format!("{} (Esc)", copy.action_cancel),
        cancel_center,
        ic.cancel,
        Color::TRANSPARENT,
        false,
        true,
        pal,
        |st, _tx| {
            if let Some(cb) = &st.callbacks.on_cancel {
                cb();
            }
        },
    ))
}

fn build_primary_capsule(state: &ShotOverlayState) -> El {
    // Capture toolbars float over the dark capture dim mask and use a bright light-tinted glass
    // backing, so icons and dividers always use the light-surface semantic palette for clarity.
    let pal = shot_palette(false, state.reduce_transparency);
    let ic = shot_toolbar_icon_colors(false, state.reduce_transparency);

    let mut bar = row()
        .key("shot-toolbar-primary")
        .h(SHOT_PRIMARY_TOOLBAR_H_DIP)
        .px(TOOLBAR_PAD_X_DIP)
        .gap(TOOLBAR_BTN_GAP_DIP)
        .center_y()
        .radius(SHOT_PRIMARY_TOOLBAR_H_DIP * 0.5)
        .motion(Spring::NONE);

    let mut cursor_x = TOOLBAR_PAD_X_DIP;
    for tool in ShotToolKind::TOOLBAR_TOOLS {
        let center_x = advance_btn_center(&mut cursor_x);
        let tooltip = format_tool_tooltip(state.locale, tool);
        let active = state.active_tool == tool;
        let key = format!("shot-tool-{tool:?}").to_ascii_lowercase();
        let tint = color_for_tool(tool, &ic);
        bar = bar.child(build_colored_toolbar_button(
            key,
            icon_for_tool(tool),
            tooltip,
            center_x,
            tint,
            Color::TRANSPARENT,
            active,
            true,
            pal,
            move |st, _tx| {
                let next_tool = if st.active_tool == tool && tool != ShotToolKind::Select {
                    ShotToolKind::Select
                } else {
                    tool
                };
                st.active_tool = next_tool;
                if next_tool != ShotToolKind::Select
                    && st
                        .selected_annotation_tool
                        .is_some_and(|sel_tool| sel_tool != next_tool)
                {
                    st.selected_annotation_tool = None;
                }
                st.color_picker_open = false;
                if st.phase == ShotPhase::Selecting {
                    st.phase = ShotPhase::Annotating;
                }
                if let Some(cb) = &st.callbacks.on_select_tool {
                    cb(next_tool);
                }
            },
        ));
    }

    bar = append_primary_edit_and_ext_buttons(bar, &mut cursor_x, state, pal, &ic);
    bar = append_primary_export_buttons(bar, &mut cursor_x, state, pal, &ic);

    apply_shot_toolbar_light_glass(bar, state.reduce_transparency, state.blur_percent)
}

fn build_toolbar_tooltip(state: &ShotOverlayState, placement: ToolbarPlacement) -> Option<El> {
    let tip = state.hovered_tooltip.as_ref()?;
    if tip.label.is_empty() {
        return None;
    }
    let ic = shot_toolbar_icon_colors(state.theme_dark, state.reduce_transparency);
    let style = MacTypography::single_line(MacTextRole::Caption1, true);
    let (measured_w, _) = rune::text::measure(&tip.label, &[], style, None);
    let tip_w = (measured_w + TOOLTIP_PAD_X_DIP * 2.0).max(48.0);
    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let vw = state.viewport_w_dip.max(1.0);
    let vh = state.viewport_h_dip.max(1.0);

    let raw_x = placement.primary_x + tip.anchor_x_in_bar - tip_w * 0.5;
    let tip_x = raw_x.clamp(margin, (vw - margin - tip_w).max(margin));

    let above_y = placement.primary_y - TOOLTIP_H_DIP - TOOLTIP_GAP_DIP;
    let below_y = placement.primary_y + SHOT_PRIMARY_TOOLBAR_H_DIP + TOOLTIP_GAP_DIP;
    let tip_y = if placement.placed_above {
        if below_y + TOOLTIP_H_DIP <= vh - margin {
            below_y
        } else {
            above_y.max(margin)
        }
    } else if above_y >= margin {
        above_y
    } else {
        below_y.min((vh - margin - TOOLTIP_H_DIP).max(margin))
    };

    Some(
        row()
            .key("shot-toolbar-tooltip")
            .absolute(tip_x, tip_y)
            .h(TOOLTIP_H_DIP)
            .px(TOOLTIP_PAD_X_DIP)
            .center()
            .radius(9.0)
            .continuous_corners()
            .fill(ic.tooltip_bg)
            .border(1.0, ic.tooltip_border)
            .shadow(4.0, 12.0, Color::BLACK.alpha(0.32))
            .motion(Spring::NONE)
            .inert()
            .a11y_hidden()
            .child(
                text(tip.label.clone())
                    .font(style)
                    .color(ic.tooltip_fg),
            ),
    )
}

fn build_stroke_dots(state: &ShotOverlayState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let labels = [
        copy.prop_stroke_thin,
        copy.prop_stroke_medium,
        copy.prop_stroke_thick,
    ];
    let diameters = [6.0_f32, 9.0_f32, 13.0_f32];

    let mut dots = row().key("shot-stroke-dots").gap(3.0).center_y();
    for idx in 0..3usize {
        let active = state.stroke_width_idx == idx;
        let dot_d = diameters[idx];
        let dot_color = if active { pal.accent } else { pal.text_primary };
        let bg = if active {
            pal.toolbar_hover_bg
        } else {
            Color::TRANSPARENT
        };
        let btn = el()
            .key(format!("shot-stroke-{idx}"))
            .role("button")
            .label(labels[idx])
            .size(28.0, 28.0)
            .center()
            .radius(14.0)
            .fill(bg)
            .hover(pal.toolbar_hover_bg)
            .hit()
            .token_motion(Spring::NONE)
            .on_press(move |st: &mut ShotOverlayState| {
                st.stroke_width_idx = idx;
                if let Some(cb) = &st.callbacks.on_select_stroke {
                    cb(idx);
                }
            })
            .child(
                el().size(dot_d, dot_d)
                    .radius(dot_d * 0.5)
                    .fill(dot_color)
                    .a11y_hidden(),
            );
        dots = dots.child(btn);
    }
    dots
}

fn build_color_swatches(state: &ShotOverlayState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let swatches = shot_annotation_swatches();

    let mut strip = row().key("shot-color-swatches").gap(5.0).center_y();
    for (idx, color) in swatches.into_iter().enumerate() {
        let active = !state.custom_color_active && state.color_idx == idx;
        let ring = if active {
            pal.swatch_ring_active
        } else {
            pal.swatch_ring_idle
        };
        let outer = el()
            .key(format!("shot-color-{idx}"))
            .role("button")
            .label(copy.color_names[idx])
            .size(24.0, 24.0)
            .center()
            .radius(12.0)
            .border(if active { 2.0 } else { 1.0 }, ring)
            .hover(pal.toolbar_hover_bg)
            .hit()
            .token_motion(Spring::NONE)
            .on_press(move |st: &mut ShotOverlayState| {
                st.color_idx = idx;
                st.custom_color_active = false;
                if let Some(cb) = &st.callbacks.on_select_color {
                    cb(idx);
                }
            })
            .child(
                el().size(15.0, 15.0)
                    .radius(7.5)
                    .fill(color)
                    .a11y_hidden(),
            );
        strip = strip.child(outer);
    }

    let picker_ring = if state.custom_color_active || state.color_picker_open {
        pal.swatch_ring_active
    } else {
        pal.swatch_ring_idle
    };
    let picker_btn = el()
        .key("shot-color-custom-btn")
        .role("button")
        .label(copy.prop_custom_color)
        .size(26.0, 26.0)
        .center()
        .radius(13.0)
        .fill(if state.custom_color_active {
            shot_rgba_color(state.custom_color_rgba)
        } else {
            pal.toolbar_hover_bg
        })
        .border(1.25, picker_ring)
        .hover(pal.toolbar_hover_bg)
        .hit()
        .token_motion(Spring::NONE)
        .on_press(|st: &mut ShotOverlayState| {
            st.color_picker_open = !st.color_picker_open;
        })
        .child(
            icon(&MacIcon::EYEDROPPER, 14.0)
                .color(if state.custom_color_active {
                    pal.toolbar_active_fg
                } else {
                    pal.text_primary
                })
                .a11y_hidden(),
        );

    strip.child(picker_btn)
}

fn build_pill_chip(
    key: String,
    label: &'static str,
    active: bool,
    pal: shell_ui::colors::ShotPalette,
    on_press: impl Fn(&mut ShotOverlayState) + 'static,
) -> El {
    let bg = if active {
        pal.toolbar_active_bg
    } else {
        Color::TRANSPARENT
    };
    let fg = if active {
        pal.toolbar_active_fg
    } else {
        pal.text_primary
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(26.0)
        .px(9.0)
        .center()
        .radius(13.0)
        .fill(bg)
        .hover(pal.toolbar_hover_bg)
        .hit()
        .token_motion(Spring::NONE)
        .on_press(on_press)
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(fg)
                .a11y_hidden(),
        )
}

fn build_fill_toggle(state: &ShotOverlayState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let label = if state.filled {
        copy.prop_filled
    } else {
        copy.prop_outline
    };
    build_pill_chip(
        "shot-fill-toggle".to_owned(),
        label,
        state.filled,
        pal,
        |st| {
            st.filled = !st.filled;
            if let Some(cb) = &st.callbacks.on_toggle_fill {
                cb(st.filled);
            }
        },
    )
}

fn build_corner_radius_strip(state: &ShotOverlayState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let labels = [
        copy.prop_radius_sharp,
        copy.prop_radius_soft,
        copy.prop_radius_round,
        copy.prop_radius_pill,
    ];
    let mut strip = row().key("shot-corner-radius-strip").gap(2.0).center_y();
    for (idx, (&radius, &label)) in SHOT_CORNER_RADIUS_PRESETS.iter().zip(&labels).enumerate() {
        let active = (state.corner_radius - radius).abs() < 1.0;
        strip = strip.child(build_pill_chip(
            format!("shot-radius-{idx}"),
            label,
            active,
            pal,
            move |st| {
                st.corner_radius = radius;
                if let Some(cb) = &st.callbacks.on_set_corner_radius {
                    cb(radius);
                }
            },
        ));
    }
    strip
}

fn build_arrow_style_strip(state: &ShotOverlayState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let mut strip = row().key("shot-arrow-style-strip").gap(2.0).center_y();
    for (idx, &label) in copy.arrow_style_labels.iter().enumerate() {
        let active = state.arrow_style_idx == idx;
        strip = strip.child(build_pill_chip(
            format!("shot-arrow-style-{idx}"),
            label,
            active,
            pal,
            move |st| {
                st.arrow_style_idx = idx;
                if let Some(cb) = &st.callbacks.on_select_arrow_style {
                    cb(idx);
                }
            },
        ));
    }
    strip
}

fn build_line_style_strip(state: &ShotOverlayState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let mut strip = row().key("shot-line-style-strip").gap(2.0).center_y();
    for (idx, &label) in copy.line_style_labels.iter().enumerate() {
        let active = state.line_style_idx == idx;
        strip = strip.child(build_pill_chip(
            format!("shot-line-style-{idx}"),
            label,
            active,
            pal,
            move |st| {
                st.line_style_idx = idx;
                if let Some(cb) = &st.callbacks.on_select_line_style {
                    cb(idx);
                }
            },
        ));
    }
    strip
}

fn build_marker_style_strip(state: &ShotOverlayState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let mut strip = row().key("shot-marker-style-strip").gap(2.0).center_y();
    for (idx, &label) in copy.marker_style_labels.iter().enumerate() {
        let active = state.marker_style_idx == idx;
        strip = strip.child(build_pill_chip(
            format!("shot-marker-style-{idx}"),
            label,
            active,
            pal,
            move |st| {
                st.marker_style_idx = idx;
                if let Some(cb) = &st.callbacks.on_select_marker_style {
                    cb(idx);
                }
            },
        ));
    }
    strip
}

fn build_effect_strength_control(state: &ShotOverlayState, theme: &MacTheme) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(false, state.reduce_transparency);
    let label = match state.effective_property_tool() {
        ShotToolKind::Spotlight => copy.prop_spotlight_dim,
        ShotToolKind::Magnifier => copy.prop_magnify_zoom,
        ShotToolKind::Blur => copy.prop_blur_radius,
        ShotToolKind::Watermark => copy.prop_opacity,
        _ => copy.prop_mosaic_size,
    };
    let value = state.effect_strength.clamp(0.0, 1.0);
    let pct_text = format!("{}%", (value * 100.0).round() as u32);
    let slider = MacSlider::new("shot-effect-slider", value)
        .range(0.0..=1.0)
        .width(128.0)
        .label(label)
        .hide_label()
        .size(ControlSize::Small)
        .context(SurfaceContext::OverGlass)
        .on_change(|st: &mut ShotOverlayState, v: f32, _done: bool| {
            let clamped = v.clamp(0.0, 1.0);
            st.effect_strength = clamped;
            if let Some(cb) = &st.callbacks.on_effect_strength {
                cb(clamped);
            }
        })
        .build(theme);

    row()
        .key("shot-effect-strength-row")
        .px(6.0)
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(pal.text_secondary),
        )
        .child(slider)
        .child(
            text(pct_text)
                .font(MacTypography::single_line(MacTextRole::Caption1, true).tabular_nums())
                .color(pal.text_primary),
        )
}

fn build_secondary_capsule(state: &ShotOverlayState, theme: &MacTheme) -> Option<El> {
    let prop_tool = state.effective_property_tool();
    if !prop_tool.shows_secondary_bar() {
        return None;
    }
    let pal = shot_palette(false, state.reduce_transparency);
    let mut bar = row()
        .key("shot-toolbar-secondary")
        .h(SHOT_SECONDARY_TOOLBAR_H_DIP)
        .px(10.0)
        .gap(4.0)
        .center_y()
        .radius(SHOT_SECONDARY_TOOLBAR_H_DIP * 0.5)
        .motion(Spring::NONE);

    if prop_tool.uses_stroke_and_color() {
        bar = bar
            .child(build_stroke_dots(state))
            .child(build_toolbar_separator(
                "shot-sec-sep-color",
                pal.toolbar_divider,
            ))
            .child(build_color_swatches(state));
        if prop_tool.supports_fill_toggle() {
            bar = bar
                .child(build_toolbar_separator(
                    "shot-sec-sep-fill",
                    pal.toolbar_divider,
                ))
                .child(build_fill_toggle(state));
        }
        if prop_tool.supports_corner_radius() {
            bar = bar
                .child(build_toolbar_separator(
                    "shot-sec-sep-radius",
                    pal.toolbar_divider,
                ))
                .child(build_corner_radius_strip(state));
        }
        if prop_tool.supports_arrow_style() {
            bar = bar
                .child(build_toolbar_separator(
                    "shot-sec-sep-arrow",
                    pal.toolbar_divider,
                ))
                .child(build_arrow_style_strip(state));
        }
        if prop_tool.supports_line_style() && !prop_tool.supports_arrow_style() {
            bar = bar
                .child(build_toolbar_separator(
                    "shot-sec-sep-line",
                    pal.toolbar_divider,
                ))
                .child(build_line_style_strip(state));
        }
        if prop_tool.supports_marker_style() {
            bar = bar
                .child(build_toolbar_separator(
                    "shot-sec-sep-marker",
                    pal.toolbar_divider,
                ))
                .child(build_marker_style_strip(state));
        }
        if prop_tool == ShotToolKind::Watermark {
            bar = bar
                .child(build_toolbar_separator(
                    "shot-sec-sep-opacity",
                    pal.toolbar_divider,
                ))
                .child(build_effect_strength_control(state, theme));
        }
    } else if prop_tool.uses_effect_strength() {
        bar = bar.child(build_effect_strength_control(state, theme));
    }

    Some(apply_shot_toolbar_light_glass(
        bar,
        state.reduce_transparency,
        state.blur_percent,
    ))
}

/// Solves placement and renders the dual-tier floating light-tinted Liquid Glass annotation
/// toolbar for `selection`, its hover tooltip, and the optional color picker popover.
pub fn build_shot_toolbar(state: &ShotOverlayState, selection: ShotRectDip) -> (El, ToolbarPlacement) {
    let toolbar_theme = build_shot_theme(false, state.reduce_transparency, state.locale);
    let picker_theme = build_shot_theme(state.theme_dark, state.reduce_transparency, state.locale);
    let show_secondary = state.effective_property_tool().shows_secondary_bar();
    let placement = compute_toolbar_placement(
        selection,
        state.viewport_w_dip,
        state.viewport_h_dip,
        SHOT_PRIMARY_TOOLBAR_W_DIP,
        SHOT_PRIMARY_TOOLBAR_H_DIP,
        SHOT_SECONDARY_TOOLBAR_H_DIP,
        show_secondary,
    );

    let mut layer = el()
        .key("shot-toolbar-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            el().key("shot-toolbar-primary-anchor")
                .absolute(placement.primary_x, placement.primary_y)
                .hit()
                .child(build_primary_capsule(state)),
        );

    if let Some(secondary) = build_secondary_capsule(state, &toolbar_theme) {
        layer = layer.child(
            el().key("shot-toolbar-secondary-anchor")
                .absolute(placement.secondary_x, placement.secondary_y)
                .hit()
                .child(secondary),
        );
    }

    if let Some(tooltip) = build_toolbar_tooltip(state, placement) {
        layer = layer.child(tooltip);
    }

    if let Some(picker) = build_color_picker_popover(state, placement, &picker_theme) {
        layer = layer.child(picker);
    }

    (layer, placement)
}
