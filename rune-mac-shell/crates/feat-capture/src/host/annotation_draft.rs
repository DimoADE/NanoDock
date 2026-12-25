//! Pure annotation draft construction, drag update, significance check, selection 8-handle hit
//! testing, and single-key tool shortcut mapping.

use shell_capture::{
    AnnotationItem, AnnotationStyle, AnnotationTool, CapturedMonitor, PointF, RectF, ResizeEdge,
    RgbaColor, SelectionRect,
};

use crate::ui::{SHOT_CORNER_RADIUS_PRESETS, SHOT_STROKE_WIDTHS_DIP, ShotRectDip, ShotToolKind};

use super::capture_bridge::{
    color_idx_to_rgba, effect_strength_to_blur_radius, effect_strength_to_magnifier_zoom,
    effect_strength_to_mosaic_block, effect_strength_to_spotlight_dim,
    mosaic_block_to_effect_strength, resolve_active_rgba, stroke_idx_to_dip,
};
use super::session_state::ShotSessionState;

/// Identifies which single secondary-toolbar property was modified by the user so only that
/// attribute is applied to the currently selected annotation without clobbering unrelated fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectedStyleChange {
    Color,
    StrokeWidth,
    Filled,
    CornerRadius,
    ArrowStyle,
    LineStyle,
    MarkerStyle,
    EffectStrength,
}

/// Maps a domain [`AnnotationTool`] to its UI [`ShotToolKind`].
#[inline]
pub(crate) const fn annotation_tool_to_shot_tool(tool: AnnotationTool) -> ShotToolKind {
    match tool {
        AnnotationTool::Select => ShotToolKind::Select,
        AnnotationTool::Arrow => ShotToolKind::Arrow,
        AnnotationTool::Polyline => ShotToolKind::Polyline,
        AnnotationTool::Freehand => ShotToolKind::Freehand,
        AnnotationTool::Line => ShotToolKind::Line,
        AnnotationTool::Rectangle => ShotToolKind::Rectangle,
        AnnotationTool::Ellipse => ShotToolKind::Ellipse,
        AnnotationTool::StepMarker => ShotToolKind::StepMarker,
        AnnotationTool::Text => ShotToolKind::Text,
        AnnotationTool::Watermark => ShotToolKind::Watermark,
        AnnotationTool::Highlighter => ShotToolKind::Highlighter,
        AnnotationTool::Spotlight => ShotToolKind::Spotlight,
        AnnotationTool::Mosaic => ShotToolKind::Mosaic,
        AnnotationTool::Blur => ShotToolKind::Blur,
        AnnotationTool::SolidRedact => ShotToolKind::SolidRedact,
        AnnotationTool::Magnifier => ShotToolKind::Magnifier,
        AnnotationTool::Eraser => ShotToolKind::Eraser,
    }
}

const HANDLE_HIT_RADIUS_DIP: f32 = 9.0;

/// Maps single-key mnemonics (`1..9`, `H/X/U/B/S/Z/E/V`) to [`ShotToolKind`].
///
/// Deliberately leaves `M` (ruler), `R` (restore last), `L` (scroll stitch), `G` (record),
/// `T`/`O` (OCR), `C` (copy color), and `W/A/S/D` free when selecting.
#[inline]
pub(crate) fn shortcut_char_to_tool(ch: char) -> Option<ShotToolKind> {
    match ch.to_ascii_uppercase() {
        'V' => Some(ShotToolKind::Select),
        '1' => Some(ShotToolKind::Rectangle),
        '2' => Some(ShotToolKind::Ellipse),
        '3' => Some(ShotToolKind::Arrow),
        '4' => Some(ShotToolKind::Polyline),
        '5' => Some(ShotToolKind::Line),
        '6' => Some(ShotToolKind::Freehand),
        '7' => Some(ShotToolKind::StepMarker),
        '8' => Some(ShotToolKind::Text),
        '9' => Some(ShotToolKind::Watermark),
        'H' => Some(ShotToolKind::Highlighter),
        'X' => Some(ShotToolKind::Mosaic),
        'U' => Some(ShotToolKind::Blur),
        'B' => Some(ShotToolKind::SolidRedact),
        'S' => Some(ShotToolKind::Spotlight),
        'Z' => Some(ShotToolKind::Magnifier),
        'E' => Some(ShotToolKind::Eraser),
        _ => None,
    }
}

/// Returns `true` when clicking directly on an existing annotation should pick and move it even
/// while a shape/callout tool is active.
#[inline]
pub(crate) fn tool_allows_direct_pick(tool: ShotToolKind) -> bool {
    !matches!(
        tool,
        ShotToolKind::Eraser | ShotToolKind::Freehand | ShotToolKind::Highlighter
    )
}

/// Converts a selection-local physical pixel rectangle into monitor-local DIP coordinates.
pub(crate) fn local_rect_phys_to_monitor_dip(
    local_rect: RectF,
    sel: SelectionRect,
    mon: &CapturedMonitor,
) -> Option<ShotRectDip> {
    let r = local_rect.normalized();
    if !r.x.is_finite() || !r.y.is_finite() || !r.width.is_finite() || !r.height.is_finite() {
        return None;
    }
    let vx0 = sel.left as f32 + r.x;
    let vy0 = sel.top as f32 + r.y;
    let vx1 = vx0 + r.width;
    let vy1 = vy0 + r.height;
    let mon_l = mon.origin_x as f32;
    let mon_t = mon.origin_y as f32;
    let mon_r = mon_l + mon.width as f32;
    let mon_b = mon_t + mon.height as f32;
    if vx1 <= mon_l || vx0 >= mon_r || vy1 <= mon_t || vy0 >= mon_b {
        return None;
    }
    let scale = mon.scale.clamp(0.5, 4.0);
    let dip = ShotRectDip::new(
        (vx0 - mon_l) / scale,
        (vy0 - mon_t) / scale,
        r.width / scale,
        r.height / scale,
    );
    dip.is_valid().then_some(dip)
}

/// Hit-tests the 8 resize anchor handles around `rect` in logical DIP coordinates.
pub(crate) fn hit_test_selection_handle(rect: ShotRectDip, x: f32, y: f32) -> Option<ResizeEdge> {
    let mx = rect.x + rect.width * 0.5;
    let my = rect.y + rect.height * 0.5;
    let r = rect.right();
    let b = rect.bottom();
    let handles = [
        (ResizeEdge::NorthWest, rect.x, rect.y),
        (ResizeEdge::North, mx, rect.y),
        (ResizeEdge::NorthEast, r, rect.y),
        (ResizeEdge::East, r, my),
        (ResizeEdge::SouthEast, r, b),
        (ResizeEdge::South, mx, b),
        (ResizeEdge::SouthWest, rect.x, b),
        (ResizeEdge::West, rect.x, my),
    ];
    for (edge, hx, hy) in handles {
        if (x - hx).hypot(y - hy) <= HANDLE_HIT_RADIUS_DIP {
            return Some(edge);
        }
    }
    None
}

/// Creates a live draft [`AnnotationItem`] anchored at `anchor` for drag-based tools.
pub(crate) fn create_draft_item(
    tool: ShotToolKind,
    anchor: PointF,
    style: AnnotationStyle,
    effect_strength: f32,
    watermark_text: &str,
) -> AnnotationItem {
    let empty_rect = RectF::new(anchor.x, anchor.y, 0.0, 0.0);
    match tool {
        ShotToolKind::Arrow => AnnotationItem::Arrow {
            id: 0,
            start: anchor,
            end: anchor,
            style,
        },
        ShotToolKind::Polyline => AnnotationItem::Polyline {
            id: 0,
            points: vec![anchor, anchor],
            style,
        },
        ShotToolKind::Line => AnnotationItem::Line {
            id: 0,
            start: anchor,
            end: anchor,
            style,
        },
        ShotToolKind::Freehand => AnnotationItem::Freehand {
            id: 0,
            points: vec![anchor],
            style,
        },
        ShotToolKind::Highlighter => AnnotationItem::Highlighter {
            id: 0,
            points: vec![anchor],
            style,
        },
        ShotToolKind::Ellipse => AnnotationItem::Ellipse {
            id: 0,
            rect: empty_rect,
            style,
        },
        ShotToolKind::Watermark => AnnotationItem::Watermark {
            id: 0,
            text: if watermark_text.trim().is_empty() {
                "NanoShot".to_owned()
            } else {
                watermark_text.trim().to_owned()
            },
            offset: anchor,
            style,
        },
        ShotToolKind::Spotlight => AnnotationItem::Spotlight {
            id: 0,
            rect: empty_rect,
            dim_opacity: effect_strength_to_spotlight_dim(effect_strength),
        },
        ShotToolKind::Mosaic => AnnotationItem::Mosaic {
            id: 0,
            rect: empty_rect,
            block_size: effect_strength_to_mosaic_block(effect_strength),
        },
        ShotToolKind::Blur => AnnotationItem::Blur {
            id: 0,
            rect: empty_rect,
            radius: effect_strength_to_blur_radius(effect_strength),
        },
        ShotToolKind::SolidRedact => AnnotationItem::SolidRedact {
            id: 0,
            rect: empty_rect,
            color: style.color,
        },
        ShotToolKind::Magnifier => AnnotationItem::Magnifier {
            id: 0,
            center: anchor,
            radius: 28.0,
            zoom: effect_strength_to_magnifier_zoom(effect_strength),
            source_offset: PointF::new(0.0, 0.0),
        },
        _ => AnnotationItem::Rectangle {
            id: 0,
            rect: empty_rect,
            style,
        },
    }
}

/// Updates an in-flight draft [`AnnotationItem`] as the pointer drags to `cur`.
pub(crate) fn update_draft_item(item: &mut AnnotationItem, anchor: PointF, cur: PointF) {
    match item {
        AnnotationItem::Arrow { end, .. } | AnnotationItem::Line { end, .. } => *end = cur,
        AnnotationItem::Polyline { points, .. } => {
            if let Some(last) = points.last_mut() {
                *last = cur;
            }
        }
        AnnotationItem::Freehand { points, .. } | AnnotationItem::Highlighter { points, .. } => {
            let far_enough = points
                .last()
                .is_none_or(|p| (cur.x - p.x).hypot(cur.y - p.y) >= 1.5);
            if far_enough {
                points.push(cur);
            }
        }
        AnnotationItem::Rectangle { rect, .. }
        | AnnotationItem::Ellipse { rect, .. }
        | AnnotationItem::Spotlight { rect, .. }
        | AnnotationItem::Mosaic { rect, .. }
        | AnnotationItem::Blur { rect, .. }
        | AnnotationItem::SolidRedact { rect, .. } => {
            *rect = RectF::from_points(anchor, cur);
        }
        AnnotationItem::Watermark { offset, .. } => {
            *offset = cur;
        }
        AnnotationItem::Magnifier { radius, .. } => {
            *radius = (cur.x - anchor.x).hypot(cur.y - anchor.y).clamp(24.0, 260.0);
        }
        AnnotationItem::StepMarker { .. } | AnnotationItem::Text { .. } => {}
    }
}

/// Returns `true` when `item` has non-trivial geometry worth committing to the undo stack.
pub(crate) fn is_draft_item_meaningful(item: &AnnotationItem) -> bool {
    match item {
        AnnotationItem::Arrow { start, end, .. } | AnnotationItem::Line { start, end, .. } => {
            (end.x - start.x).hypot(end.y - start.y) >= 3.0
        }
        AnnotationItem::Polyline { points, .. } => {
            points.len() >= 2
                && points
                    .windows(2)
                    .any(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y) >= 3.0)
        }
        AnnotationItem::Freehand { points, .. } | AnnotationItem::Highlighter { points, .. } => {
            points.len() >= 2
        }
        AnnotationItem::Rectangle { rect, .. }
        | AnnotationItem::Ellipse { rect, .. }
        | AnnotationItem::Spotlight { rect, .. }
        | AnnotationItem::Mosaic { rect, .. }
        | AnnotationItem::Blur { rect, .. }
        | AnnotationItem::SolidRedact { rect, .. } => {
            let n = rect.normalized();
            n.width >= 3.0 && n.height >= 3.0
        }
        AnnotationItem::Magnifier { radius, .. } => *radius >= 16.0,
        AnnotationItem::StepMarker { .. }
        | AnnotationItem::Text { .. }
        | AnnotationItem::Watermark { .. } => true,
    }
}

#[inline]
const fn stroke_idx_to_font_dip(idx: usize) -> f32 {
    match idx {
        0 => 15.0,
        1 => 20.0,
        _ => 26.0,
    }
}

#[inline]
fn stroke_phys_to_idx(stroke_width: f32, scale: f32) -> usize {
    let dip = stroke_width / scale.clamp(0.5, 4.0);
    if dip <= (SHOT_STROKE_WIDTHS_DIP[0] + SHOT_STROKE_WIDTHS_DIP[1]) * 0.5 {
        0
    } else if dip <= (SHOT_STROKE_WIDTHS_DIP[1] + SHOT_STROKE_WIDTHS_DIP[2]) * 0.5 {
        1
    } else {
        2
    }
}

#[inline]
fn font_phys_to_stroke_idx(font_size: f32, scale: f32) -> usize {
    let dip = font_size / scale.clamp(0.5, 4.0);
    if dip <= 17.5 {
        0
    } else if dip <= 23.0 {
        1
    } else {
        2
    }
}

#[inline]
fn corner_radius_phys_to_dip(phys_radius: f32, scale: f32) -> f32 {
    if phys_radius >= 900.0 {
        return 999.0;
    }
    let dip = (phys_radius / scale.clamp(0.5, 4.0)).max(0.0);
    for &preset in &SHOT_CORNER_RADIUS_PRESETS[..3] {
        if (dip - preset).abs() < 1.0 {
            return preset;
        }
    }
    dip
}

#[inline]
fn match_palette_color_idx(color: RgbaColor) -> Option<usize> {
    (0..8usize).find(|&idx| color_idx_to_rgba(idx) == color)
}

#[inline]
fn effect_strength_to_watermark_opacity(strength: f32) -> f32 {
    0.05 + strength.clamp(0.0, 1.0) * 0.85
}

#[inline]
fn watermark_opacity_to_effect_strength(opacity: f32) -> f32 {
    ((opacity.clamp(0.05, 0.90) - 0.05) / 0.85).clamp(0.0, 1.0)
}

#[inline]
fn blur_radius_to_effect_strength(radius: u32) -> f32 {
    let clamped = radius.clamp(4, 24) as f32;
    ((clamped - 4.0) / 20.0).clamp(0.0, 1.0)
}

#[inline]
fn spotlight_dim_to_effect_strength(dim_opacity: f32) -> f32 {
    ((dim_opacity.clamp(0.25, 0.85) - 0.25) / 0.60).clamp(0.0, 1.0)
}

#[inline]
fn magnifier_zoom_to_effect_strength(zoom: f32) -> f32 {
    ((zoom.clamp(1.5, 4.0) - 1.5) / 2.5).clamp(0.0, 1.0)
}

impl ShotSessionState {
    /// Returns the UI tool kind corresponding to the currently selected annotation, if any.
    #[must_use]
    pub(crate) fn selected_annotation_tool(&self) -> Option<ShotToolKind> {
        let id = self.selected_annotation_id?;
        self.doc
            .item_by_id(id)
            .map(|it| annotation_tool_to_shot_tool(it.tool()))
    }

    /// Resolves the DPI scale of the monitor hosting the active selection (or hover fallback).
    #[must_use]
    pub(crate) fn active_selection_dpi_scale(&self) -> f32 {
        if let Some(sel) = self.selection
            && let Some(mon) = self.canvas.monitor_at(sel.left, sel.top)
        {
            return mon.scale.clamp(0.5, 4.0);
        }
        self.canvas
            .monitors
            .get(self.last_hover_mon_idx)
            .or_else(|| self.canvas.monitors.first())
            .map_or(1.0, |m| m.scale.clamp(0.5, 4.0))
    }

    /// Synchronizes session toolbar controls to reflect the currently selected annotation's
    /// attributes (color, stroke/font size, fill, corner radius, arrow/line/marker style, effect).
    pub(crate) fn sync_style_from_selected_annotation(&mut self, dpi_scale: f32) {
        let Some(id) = self.selected_annotation_id else {
            return;
        };
        let Some(item) = self.doc.item_by_id(id).cloned() else {
            return;
        };
        let scale = dpi_scale.clamp(0.5, 4.0);

        if let Some(color) = item.primary_color() {
            self.custom_color_rgba = [color.r, color.g, color.b, color.a];
            if let Some(idx) = match_palette_color_idx(color) {
                self.color_idx = idx;
                self.custom_color_active = false;
            } else {
                self.custom_color_active = true;
            }
        }

        match &item {
            AnnotationItem::Rectangle { style, .. } => {
                self.stroke_width_idx = stroke_phys_to_idx(style.stroke_width, scale);
                self.filled = style.filled;
                self.corner_radius = corner_radius_phys_to_dip(style.corner_radius, scale);
                self.line_style_idx = (style.line_style as usize).min(4);
            }
            AnnotationItem::Ellipse { style, .. } => {
                self.stroke_width_idx = stroke_phys_to_idx(style.stroke_width, scale);
                self.filled = style.filled;
                self.line_style_idx = (style.line_style as usize).min(4);
            }
            AnnotationItem::Arrow { style, .. } => {
                self.stroke_width_idx = stroke_phys_to_idx(style.stroke_width, scale);
                self.arrow_style_idx = (style.arrow_style as usize).min(6);
                self.line_style_idx = (style.line_style as usize).min(4);
            }
            AnnotationItem::Polyline { style, .. } | AnnotationItem::Line { style, .. } => {
                self.stroke_width_idx = stroke_phys_to_idx(style.stroke_width, scale);
                self.line_style_idx = (style.line_style as usize).min(4);
            }
            AnnotationItem::Freehand { style, .. }
            | AnnotationItem::Highlighter { style, .. } => {
                self.stroke_width_idx = stroke_phys_to_idx(style.stroke_width, scale);
            }
            AnnotationItem::StepMarker { style, .. } => {
                self.stroke_width_idx = font_phys_to_stroke_idx(style.font_size, scale);
                self.marker_style_idx = (style.marker_style as usize).min(4);
            }
            AnnotationItem::Text { style, .. } => {
                self.stroke_width_idx = font_phys_to_stroke_idx(style.font_size, scale);
            }
            AnnotationItem::Watermark { style, .. } => {
                self.stroke_width_idx = font_phys_to_stroke_idx(style.font_size, scale);
                self.effect_strength = watermark_opacity_to_effect_strength(style.watermark_opacity);
            }
            AnnotationItem::Mosaic { block_size, .. } => {
                self.effect_strength = mosaic_block_to_effect_strength(*block_size);
            }
            AnnotationItem::Blur { radius, .. } => {
                self.effect_strength = blur_radius_to_effect_strength(*radius);
            }
            AnnotationItem::Spotlight { dim_opacity, .. } => {
                self.effect_strength = spotlight_dim_to_effect_strength(*dim_opacity);
            }
            AnnotationItem::Magnifier { zoom, .. } => {
                self.effect_strength = magnifier_zoom_to_effect_strength(*zoom);
            }
            AnnotationItem::SolidRedact { .. } => {}
        }
    }

    /// Applies `change` from the current session toolbar parameters onto the selected annotation,
    /// recording an undo snapshot when the item actually changes and keeping it selected.
    pub(crate) fn apply_style_change_to_selected(&mut self, change: SelectedStyleChange) -> bool {
        let Some(id) = self.selected_annotation_id else {
            return false;
        };
        let scale = self.active_selection_dpi_scale();
        let color = resolve_active_rgba(
            self.color_idx,
            self.custom_color_rgba,
            self.custom_color_active,
        );
        let stroke_w = (stroke_idx_to_dip(self.stroke_width_idx) * scale).max(1.5);
        let font_sz = (stroke_idx_to_font_dip(self.stroke_width_idx) * scale).max(12.0);
        let filled = self.filled;
        let phys_radius = if self.corner_radius >= 900.0 {
            999.0
        } else {
            (self.corner_radius * scale).max(0.0)
        };
        let arrow_style = self.arrow_style_idx.min(6) as u8;
        let line_style = self.line_style_idx.min(4) as u8;
        let marker_style = self.marker_style_idx.min(4) as u8;
        let mosaic_block = effect_strength_to_mosaic_block(self.effect_strength);
        let blur_radius = effect_strength_to_blur_radius(self.effect_strength);
        let spotlight_dim = effect_strength_to_spotlight_dim(self.effect_strength);
        let magnifier_zoom = effect_strength_to_magnifier_zoom(self.effect_strength);
        let watermark_opacity = effect_strength_to_watermark_opacity(self.effect_strength);

        self.doc.mutate_item(id, |item| match change {
            SelectedStyleChange::Color => item.set_primary_color(color),
            SelectedStyleChange::StrokeWidth => item.set_stroke_and_font_size(stroke_w, font_sz),
            SelectedStyleChange::Filled => item.set_filled(filled),
            SelectedStyleChange::CornerRadius => item.set_corner_radius(phys_radius),
            SelectedStyleChange::ArrowStyle => item.set_arrow_style(arrow_style),
            SelectedStyleChange::LineStyle => item.set_line_style(line_style),
            SelectedStyleChange::MarkerStyle => item.set_marker_style(marker_style),
            SelectedStyleChange::EffectStrength => item.set_effect_params(
                mosaic_block,
                blur_radius,
                spotlight_dim,
                magnifier_zoom,
                watermark_opacity,
            ),
        })
    }
}
