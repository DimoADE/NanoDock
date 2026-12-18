//! Pure annotation draft construction, drag update, significance check, selection 8-handle hit
//! testing, and single-key tool shortcut mapping.

use shell_capture::{
    AnnotationItem, AnnotationStyle, CapturedMonitor, PointF, RectF, ResizeEdge, SelectionRect,
};
use shell_ui::shot::{ShotRectDip, ShotToolKind};

use super::capture_bridge::{
    effect_strength_to_blur_radius, effect_strength_to_magnifier_zoom,
    effect_strength_to_mosaic_block, effect_strength_to_spotlight_dim,
};

const HANDLE_HIT_RADIUS_DIP: f32 = 9.0;

/// Maps single-key mnemonics (`1..9`, `H/X/U/B/S/Z/E/V`) to [`ShotToolKind`].
///
/// Deliberately leaves `M` (ruler), `R` (restore last), `L` (scroll stitch), `G` (record),
/// `T`/`O` (OCR), `C` (copy color), and `W/A/S/D` free when selecting!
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
