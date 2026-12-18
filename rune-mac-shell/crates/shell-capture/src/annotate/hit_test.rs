use std::f32::consts::FRAC_PI_4;

use super::render_text::measure_text_box;
use crate::model::{AnnotationItem, AnnotationStyle, PointF, RectF};

/// Snaps `end` relative to `start` onto the nearest 45-degree angle increment (Shift-lock).
#[must_use]
pub fn snap_angle_45(start: PointF, end: PointF) -> PointF {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = dx.hypot(dy);
    if len <= f32::EPSILON {
        return end;
    }
    let angle = dy.atan2(dx);
    let snapped = (angle / FRAC_PI_4).round() * FRAC_PI_4;
    PointF::new(start.x + len * snapped.cos(), start.y + len * snapped.sin())
}

fn dist_point_to_segment(px: f32, py: f32, a: PointF, b: PointF) -> f32 {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= f32::EPSILON {
        return (px - a.x).hypot(py - a.y);
    }
    let t = (((px - a.x) * abx + (py - a.y) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = a.x + t * abx;
    let cy = a.y + t * aby;
    (px - cx).hypot(py - cy)
}

fn hit_polyline(points: &[PointF], x: f32, y: f32, tolerance: f32) -> bool {
    match points {
        [] => false,
        [p] => (x - p.x).hypot(y - p.y) <= tolerance,
        _ => points
            .windows(2)
            .any(|w| dist_point_to_segment(x, y, w[0], w[1]) <= tolerance),
    }
}

fn hit_rect_shape(rect: RectF, style: &AnnotationStyle, x: f32, y: f32, scale: f32) -> bool {
    let r = rect.normalized();
    let tol = (style.stroke_width * 0.5).max(8.0 * scale);
    if style.filled {
        return x >= r.x - tol
            && x <= r.x + r.width + tol
            && y >= r.y - tol
            && y <= r.y + r.height + tol;
    }
    let tl = PointF::new(r.x, r.y);
    let tr = PointF::new(r.x + r.width, r.y);
    let br = PointF::new(r.x + r.width, r.y + r.height);
    let bl = PointF::new(r.x, r.y + r.height);
    dist_point_to_segment(x, y, tl, tr) <= tol
        || dist_point_to_segment(x, y, tr, br) <= tol
        || dist_point_to_segment(x, y, br, bl) <= tol
        || dist_point_to_segment(x, y, bl, tl) <= tol
}

fn hit_ellipse_shape(rect: RectF, style: &AnnotationStyle, x: f32, y: f32, scale: f32) -> bool {
    let r = rect.normalized();
    let rx = (r.width * 0.5).max(1.0);
    let ry = (r.height * 0.5).max(1.0);
    let cx = r.x + rx;
    let cy = r.y + ry;
    let tol = (style.stroke_width * 0.5).max(8.0 * scale);

    let outer_rx = rx + tol;
    let outer_ry = ry + tol;
    let outer_d = ((x - cx) / outer_rx).powi(2) + ((y - cy) / outer_ry).powi(2);
    if outer_d > 1.0 {
        return false;
    }
    if style.filled {
        return true;
    }
    let inner_rx = (rx - tol).max(0.0);
    let inner_ry = (ry - tol).max(0.0);
    if inner_rx <= 0.5 || inner_ry <= 0.5 {
        return true;
    }
    let inner_d = ((x - cx) / inner_rx).powi(2) + ((y - cy) / inner_ry).powi(2);
    inner_d >= 1.0
}

fn hit_arrow_shape(start: PointF, end: PointF, style: &AnnotationStyle, x: f32, y: f32, scale: f32) -> bool {
    let tol = (style.stroke_width * 0.8).max(9.0 * scale);
    if dist_point_to_segment(x, y, start, end) <= tol {
        return true;
    }
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = dx.hypot(dy);
    if !len.is_finite() || len < 1.0 {
        return false;
    }
    let sw = style.stroke_width.clamp(1.5, 48.0);
    let preferred_head = (sw * 4.2).max(12.0);
    let max_head_ratio = if style.arrow_style == 4 { 0.45 } else { 0.65 };
    let head_len = preferred_head.min(len * max_head_ratio).max(0.5);
    let head_scale = (head_len / preferred_head).clamp(0.25, 1.0);
    let head_half_w = ((sw * 2.1).max(6.0) * head_scale).max(2.0);
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let tip_wing_a = PointF::new(
        end.x - ux * head_len + nx * head_half_w,
        end.y - uy * head_len + ny * head_half_w,
    );
    let tip_wing_b = PointF::new(
        end.x - ux * head_len - nx * head_half_w,
        end.y - uy * head_len - ny * head_half_w,
    );
    let head_tol = (4.0 * scale).max(4.0);
    if dist_point_to_segment(x, y, end, tip_wing_a) <= head_tol
        || dist_point_to_segment(x, y, end, tip_wing_b) <= head_tol
        || dist_point_to_segment(x, y, tip_wing_a, tip_wing_b) <= head_tol
    {
        return true;
    }
    if style.arrow_style == 4 {
        let start_wing_a = PointF::new(
            start.x + ux * head_len + nx * head_half_w,
            start.y + uy * head_len + ny * head_half_w,
        );
        let start_wing_b = PointF::new(
            start.x + ux * head_len - nx * head_half_w,
            start.y + uy * head_len - ny * head_half_w,
        );
        return dist_point_to_segment(x, y, start, start_wing_a) <= head_tol
            || dist_point_to_segment(x, y, start, start_wing_b) <= head_tol
            || dist_point_to_segment(x, y, start_wing_a, start_wing_b) <= head_tol;
    }
    false
}

pub(crate) fn step_marker_radius(style: &AnnotationStyle) -> f32 {
    (style.font_size * 0.72).clamp(11.0, 32.0)
}

fn points_bounding_rect(points: &[PointF], pad: f32) -> Option<RectF> {
    let mut iter = points
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite());
    let first = iter.next()?;
    let (mut min_x, mut max_x) = (first.x, first.x);
    let (mut min_y, mut max_y) = (first.y, first.y);
    for p in iter {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    Some(RectF::new(
        min_x - pad,
        min_y - pad,
        (max_x - min_x + pad * 2.0).max(1.0),
        (max_y - min_y + pad * 2.0).max(1.0),
    ))
}

/// Computes the visual axis-aligned bounding box of `item` in selection-local physical pixels.
/// Returns `None` for full-canvas tiled watermarks.
#[must_use]
pub fn item_bounding_rect(item: &AnnotationItem) -> Option<RectF> {
    match item {
        AnnotationItem::Arrow {
            start, end, style, ..
        } => {
            let sw = style.stroke_width.clamp(1.5, 48.0);
            let pad = (sw * 2.1).max(8.0);
            points_bounding_rect(&[*start, *end], pad)
        }
        AnnotationItem::Line {
            start, end, style, ..
        } => {
            let pad = (style.stroke_width * 0.5).max(4.0);
            points_bounding_rect(&[*start, *end], pad)
        }
        AnnotationItem::Polyline { points, style, .. }
        | AnnotationItem::Freehand { points, style, .. } => {
            let pad = (style.stroke_width * 0.5).max(4.0);
            points_bounding_rect(points, pad)
        }
        AnnotationItem::Highlighter { points, style, .. } => {
            let pad = (style.stroke_width * 2.25).clamp(7.0, 36.0);
            points_bounding_rect(points, pad)
        }
        AnnotationItem::Rectangle { rect, style, .. }
        | AnnotationItem::Ellipse { rect, style, .. } => {
            let r = rect.normalized();
            let pad = (style.stroke_width * 0.5).max(2.0);
            Some(RectF::new(
                r.x - pad,
                r.y - pad,
                (r.width + pad * 2.0).max(1.0),
                (r.height + pad * 2.0).max(1.0),
            ))
        }
        AnnotationItem::StepMarker { center, style, .. } => {
            let r = step_marker_radius(style) + 2.0;
            Some(RectF::new(center.x - r, center.y - r, r * 2.0, r * 2.0))
        }
        AnnotationItem::Text {
            origin,
            content,
            style,
            ..
        } => {
            let (w, h) = measure_text_box(content, style.font_size, style.text_bubble);
            Some(RectF::new(origin.x, origin.y, w.max(1.0), h.max(1.0)))
        }
        AnnotationItem::Watermark { .. } => None,
        AnnotationItem::Spotlight { rect, .. }
        | AnnotationItem::Mosaic { rect, .. }
        | AnnotationItem::Blur { rect, .. }
        | AnnotationItem::SolidRedact { rect, .. } => Some(rect.normalized()),
        AnnotationItem::Magnifier { center, radius, .. } => {
            let r = radius.max(8.0) + 2.0;
            Some(RectF::new(center.x - r, center.y - r, r * 2.0, r * 2.0))
        }
    }
}

/// Hit-tests `items` in top-to-bottom paint order with DPI-scaled tolerance and returns the topmost
/// matching item `id`. Full-canvas watermarks are only matched as a lowest-priority fallback when
/// `include_watermark` is `true`, so they never shadow shapes drawn beneath them.
#[must_use]
pub fn hit_test_items_scaled(
    items: &[AnnotationItem],
    x: f32,
    y: f32,
    dpi_scale: f32,
    include_watermark: bool,
) -> Option<u64> {
    let scale = if dpi_scale.is_finite() {
        dpi_scale.clamp(1.0, 4.0)
    } else {
        1.0
    };
    let mut fallback_watermark: Option<u64> = None;

    for item in items.iter().rev() {
        let matched = match item {
            AnnotationItem::Arrow {
                start, end, style, ..
            } => hit_arrow_shape(*start, *end, style, x, y, scale),
            AnnotationItem::Line {
                start, end, style, ..
            } => {
                let tol = (style.stroke_width * 0.8).max(9.0 * scale);
                dist_point_to_segment(x, y, *start, *end) <= tol
            }
            AnnotationItem::Polyline { points, style, .. }
            | AnnotationItem::Freehand { points, style, .. } => {
                let tol = (style.stroke_width * 0.75).max(9.0 * scale);
                hit_polyline(points, x, y, tol)
            }
            AnnotationItem::Highlighter { points, style, .. } => {
                let tol = (style.stroke_width * 2.5).max(10.0 * scale);
                hit_polyline(points, x, y, tol)
            }
            AnnotationItem::Rectangle { rect, style, .. } => {
                hit_rect_shape(*rect, style, x, y, scale)
            }
            AnnotationItem::Ellipse { rect, style, .. } => {
                hit_ellipse_shape(*rect, style, x, y, scale)
            }
            AnnotationItem::StepMarker { center, style, .. } => {
                let r = step_marker_radius(style) + 4.0 * scale;
                (x - center.x).hypot(y - center.y) <= r
            }
            AnnotationItem::Text {
                origin,
                content,
                style,
                ..
            } => {
                let (w, h) = measure_text_box(content, style.font_size, style.text_bubble);
                let pad = 4.0 * scale;
                RectF::new(origin.x - pad, origin.y - pad, w + pad * 2.0, h + pad * 2.0)
                    .contains(x, y)
            }
            AnnotationItem::Watermark { .. } => {
                if include_watermark && fallback_watermark.is_none() {
                    fallback_watermark = Some(item.id());
                }
                false
            }
            AnnotationItem::Spotlight { rect, .. }
            | AnnotationItem::Mosaic { rect, .. }
            | AnnotationItem::Blur { rect, .. }
            | AnnotationItem::SolidRedact { rect, .. } => {
                let r = rect.normalized();
                let pad = 3.0 * scale;
                RectF::new(r.x - pad, r.y - pad, r.width + pad * 2.0, r.height + pad * 2.0)
                    .contains(x, y)
            }
            AnnotationItem::Magnifier { center, radius, .. } => {
                (x - center.x).hypot(y - center.y) <= radius.max(8.0) + 4.0 * scale
            }
        };
        if matched {
            return Some(item.id());
        }
    }
    fallback_watermark
}

/// Hit-tests `items` in top-to-bottom paint order and returns the topmost matching item `id`.
#[must_use]
pub fn hit_test_items(items: &[AnnotationItem], x: f32, y: f32) -> Option<u64> {
    hit_test_items_scaled(items, x, y, 1.0, true)
}
