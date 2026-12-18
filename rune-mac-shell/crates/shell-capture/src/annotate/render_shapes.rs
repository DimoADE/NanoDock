use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke,
    StrokeDash, Transform,
};

use super::hit_test::step_marker_radius;
use super::render_text::{
    blit_alpha_mask, draw_centered_fallback_label, draw_centered_label, rasterize_gdi_alpha_mask,
};
use crate::model::{AnnotationStyle, PointF, RectF, RgbaBuffer, RgbaColor};

pub(crate) fn color_from_rgba(c: RgbaColor) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

/// Converts a straight-alpha [`RgbaBuffer`] into a premultiplied [`tiny_skia::Pixmap`],
/// returning `(pixmap, is_fully_opaque)`.
pub(crate) fn rgba_buffer_to_pixmap_with_opacity(buf: &RgbaBuffer) -> Option<(Pixmap, bool)> {
    let mut pixmap = Pixmap::new(buf.width, buf.height)?;
    let dst = pixmap.data_mut();
    let (src_chunks, _) = buf.pixels.as_chunks::<4>();
    let (dst_chunks, _) = dst.as_chunks_mut::<4>();

    let mut all_alpha = 0xFFu8;
    for (s, d) in src_chunks.iter().zip(dst_chunks.iter_mut()) {
        all_alpha &= s[3];
        *d = *s;
    }

    if all_alpha == 255 {
        return Some((pixmap, true));
    }

    for d in dst_chunks.iter_mut() {
        let a = u16::from(d[3]);
        if a == 0 {
            *d = [0; 4];
        } else if a < 255 {
            d[0] = ((u16::from(d[0]) * a + 127) / 255) as u8;
            d[1] = ((u16::from(d[1]) * a + 127) / 255) as u8;
            d[2] = ((u16::from(d[2]) * a + 127) / 255) as u8;
        }
    }
    Some((pixmap, false))
}

/// Zero-copy conversion for a premultiplied [`tiny_skia::Pixmap`] known to be fully opaque (`a == 255`).
pub(crate) fn opaque_pixmap_into_rgba_buffer(pixmap: Pixmap) -> RgbaBuffer {
    let width = pixmap.width();
    let height = pixmap.height();
    let pixels = pixmap.take();
    RgbaBuffer {
        width,
        height,
        pixels,
    }
}

/// Converts a premultiplied [`tiny_skia::Pixmap`] back into a straight-alpha [`RgbaBuffer`].
pub(crate) fn pixmap_to_rgba_buffer(pixmap: &Pixmap) -> RgbaBuffer {
    let width = pixmap.width();
    let height = pixmap.height();
    let src = pixmap.data();
    let mut pixels = vec![0u8; src.len()];
    let (src_chunks, _) = src.as_chunks::<4>();
    let (dst_chunks, _) = pixels.as_chunks_mut::<4>();
    for (s, d) in src_chunks.iter().zip(dst_chunks.iter_mut()) {
        let a = u16::from(s[3]);
        if a == 0 {
            continue;
        }
        if a == 255 {
            *d = *s;
        } else {
            let half = a / 2;
            let r = (u16::from(s[0]) * 255 + half) / a;
            let g = (u16::from(s[1]) * 255 + half) / a;
            let b = (u16::from(s[2]) * 255 + half) / a;
            d[0] = r.min(255) as u8;
            d[1] = g.min(255) as u8;
            d[2] = b.min(255) as u8;
            d[3] = s[3];
        }
    }
    RgbaBuffer {
        width,
        height,
        pixels,
    }
}

fn make_styled_stroke(sw: f32, line_style: u8, cap: LineCap, join: LineJoin) -> Stroke {
    let dash = match line_style {
        1 => StrokeDash::new(vec![sw * 3.2, sw * 2.0], 0.0),
        2 => StrokeDash::new(vec![sw * 0.5, sw * 2.2], 0.0),
        3 => StrokeDash::new(vec![sw * 3.5, sw * 1.6, sw * 0.6, sw * 1.6], 0.0),
        4 => StrokeDash::new(
            vec![sw * 3.5, sw * 1.4, sw * 0.6, sw * 1.4, sw * 0.6, sw * 1.4],
            0.0,
        ),
        _ => None,
    };
    Stroke {
        width: sw,
        line_cap: cap,
        line_join: join,
        dash,
        ..Stroke::default()
    }
}

fn build_rounded_rect_path(r: RectF, radius: f32) -> Option<Path> {
    let w = r.width.max(0.5);
    let h = r.height.max(0.5);
    let cr = radius.max(0.0).min(w.min(h) * 0.5);
    if cr <= 0.5 {
        return tiny_skia::Rect::from_xywh(r.x, r.y, w, h).map(PathBuilder::from_rect);
    }
    const K: f32 = 0.552_284_8;
    let c = cr * K;
    let x0 = r.x;
    let y0 = r.y;
    let x1 = r.x + w;
    let y1 = r.y + h;

    let mut pb = PathBuilder::new();
    pb.move_to(x0 + cr, y0);
    pb.line_to(x1 - cr, y0);
    pb.cubic_to(x1 - cr + c, y0, x1, y0 + cr - c, x1, y0 + cr);
    pb.line_to(x1, y1 - cr);
    pb.cubic_to(x1, y1 - cr + c, x1 - cr + c, y1, x1 - cr, y1);
    pb.line_to(x0 + cr, y1);
    pb.cubic_to(x0 + cr - c, y1, x0, y1 - cr + c, x0, y1 - cr);
    pb.line_to(x0, y0 + cr);
    pb.cubic_to(x0, y0 + cr - c, x0 + cr - c, y0, x0 + cr, y0);
    pb.close();
    pb.finish()
}

/// Renders an arrow supporting 7 RustPin head/shaft styles (`style.arrow_style` 0..=6).
pub(crate) fn draw_arrow(pixmap: &mut Pixmap, start: PointF, end: PointF, style: &AnnotationStyle) {
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() {
        return;
    }
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = dx.hypot(dy);
    if !len.is_finite() || len < 1.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;

    let raw_sw = if style.stroke_width.is_finite() {
        style.stroke_width
    } else {
        3.0
    };
    let sw = raw_sw.clamp(1.5, 48.0);
    let preferred_head = (sw * 4.2).max(12.0);
    let max_head_ratio = if style.arrow_style == 4 { 0.45 } else { 0.65 };
    let head_len = preferred_head.min(len * max_head_ratio).max(0.5);
    let head_scale = (head_len / preferred_head).clamp(0.25, 1.0);
    let head_half_w = ((sw * 2.1).max(6.0) * head_scale).max(2.0);
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(color_from_rgba(style.color));

    match style.arrow_style {
        // 1: Classic shaft + solid triangle head
        1 => {
            let neck = PointF::new(end.x - ux * head_len * 0.85, end.y - uy * head_len * 0.85);
            draw_line(pixmap, start, neck, style);
            fill_triangle_head(pixmap, &paint, end, ux, uy, nx, ny, head_len, head_half_w);
        }
        // 2: Open chevron wireframe arrow
        2 => {
            draw_line(pixmap, start, end, style);
            let mut pb = PathBuilder::new();
            pb.move_to(end.x - ux * head_len + nx * head_half_w, end.y - uy * head_len + ny * head_half_w);
            pb.line_to(end.x, end.y);
            pb.line_to(end.x - ux * head_len - nx * head_half_w, end.y - uy * head_len - ny * head_half_w);
            if let Some(p) = pb.finish() {
                let st = make_styled_stroke(sw, 0, LineCap::Round, LineJoin::Round);
                pixmap.stroke_path(&p, &paint, &st, Transform::identity(), None);
            }
        }
        // 3: Swallowtail barbed head
        3 => {
            let neck = PointF::new(end.x - ux * head_len * 0.68, end.y - uy * head_len * 0.68);
            draw_line(pixmap, start, neck, style);
            let mut pb = PathBuilder::new();
            pb.move_to(end.x, end.y);
            pb.line_to(end.x - ux * head_len + nx * head_half_w, end.y - uy * head_len + ny * head_half_w);
            pb.line_to(neck.x, neck.y);
            pb.line_to(end.x - ux * head_len - nx * head_half_w, end.y - uy * head_len - ny * head_half_w);
            pb.close();
            if let Some(p) = pb.finish() {
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        // 4: Double-headed arrow
        4 => {
            let s_neck = PointF::new(start.x + ux * head_len * 0.8, start.y + uy * head_len * 0.8);
            let e_neck = PointF::new(end.x - ux * head_len * 0.8, end.y - uy * head_len * 0.8);
            draw_line(pixmap, s_neck, e_neck, style);
            fill_triangle_head(pixmap, &paint, end, ux, uy, nx, ny, head_len, head_half_w);
            fill_triangle_head(pixmap, &paint, start, -ux, -uy, -nx, -ny, head_len, head_half_w);
        }
        // 5: Diamond tip
        5 => {
            let neck = PointF::new(end.x - ux * head_len, end.y - uy * head_len);
            draw_line(pixmap, start, neck, style);
            let mid_x = end.x - ux * head_len * 0.5;
            let mid_y = end.y - uy * head_len * 0.5;
            let mut pb = PathBuilder::new();
            pb.move_to(end.x, end.y);
            pb.line_to(mid_x + nx * head_half_w * 0.75, mid_y + ny * head_half_w * 0.75);
            pb.line_to(neck.x, neck.y);
            pb.line_to(mid_x - nx * head_half_w * 0.75, mid_y - ny * head_half_w * 0.75);
            pb.close();
            if let Some(p) = pb.finish() {
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        // 6: Dot origin + solid triangle tip
        6 => {
            if let Some(dot) = PathBuilder::from_circle(start.x, start.y, (sw * 1.35).max(4.0)) {
                pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
            }
            let neck = PointF::new(end.x - ux * head_len * 0.85, end.y - uy * head_len * 0.85);
            draw_line(pixmap, start, neck, style);
            fill_triangle_head(pixmap, &paint, end, ux, uy, nx, ny, head_len, head_half_w);
        }
        // 0 (default): Tapered shaft with crisp triangular head
        _ => {
            let neck_half_w = ((sw * 0.72).max(1.8) * head_scale).min(head_half_w * 0.75);
            let tail_half_w = ((sw * 0.30).max(0.9) * head_scale).min(neck_half_w);
            let neck_x = end.x - ux * head_len;
            let neck_y = end.y - uy * head_len;
            let mut pb = PathBuilder::new();
            pb.move_to(start.x + nx * tail_half_w, start.y + ny * tail_half_w);
            pb.line_to(neck_x + nx * neck_half_w, neck_y + ny * neck_half_w);
            pb.line_to(neck_x + nx * head_half_w, neck_y + ny * head_half_w);
            pb.line_to(end.x, end.y);
            pb.line_to(neck_x - nx * head_half_w, neck_y - ny * head_half_w);
            pb.line_to(neck_x - nx * neck_half_w, neck_y - ny * neck_half_w);
            pb.line_to(start.x - nx * tail_half_w, start.y - ny * tail_half_w);
            pb.close();
            if let Some(path) = pb.finish() {
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_triangle_head(
    pixmap: &mut Pixmap,
    paint: &Paint<'_>,
    tip: PointF,
    ux: f32,
    uy: f32,
    nx: f32,
    ny: f32,
    head_len: f32,
    head_half_w: f32,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(tip.x, tip.y);
    pb.line_to(tip.x - ux * head_len + nx * head_half_w, tip.y - uy * head_len + ny * head_half_w);
    pb.line_to(tip.x - ux * head_len - nx * head_half_w, tip.y - uy * head_len - ny * head_half_w);
    pb.close();
    if let Some(p) = pb.finish() {
        pixmap.fill_path(&p, paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Renders a multi-vertex polyline honoring `style.line_style`.
pub(crate) fn draw_polyline(pixmap: &mut Pixmap, points: &[PointF], style: &AnnotationStyle) {
    let valid: Vec<PointF> = points
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    if valid.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(valid[0].x, valid[0].y);
    for p in &valid[1..] {
        pb.line_to(p.x, p.y);
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(color_from_rgba(style.color));
        let raw_sw = if style.stroke_width.is_finite() {
            style.stroke_width
        } else {
            3.0
        };
        let stroke = make_styled_stroke(
            raw_sw.clamp(1.0, 64.0),
            style.line_style,
            LineCap::Round,
            LineJoin::Round,
        );
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Renders a quadratic-Bezier smoothed freehand stroke.
pub(crate) fn draw_freehand(pixmap: &mut Pixmap, points: &[PointF], style: &AnnotationStyle) {
    let valid: Vec<PointF> = points
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    if valid.is_empty() {
        return;
    }
    let raw_sw = if style.stroke_width.is_finite() {
        style.stroke_width
    } else {
        3.0
    };
    let sw = raw_sw.clamp(1.0, 64.0);
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(color_from_rgba(style.color));

    if valid.len() == 1 {
        if let Some(dot) = PathBuilder::from_circle(valid[0].x, valid[0].y, sw * 0.5) {
            pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
        }
        return;
    }

    let mut pb = PathBuilder::new();
    pb.move_to(valid[0].x, valid[0].y);
    if valid.len() == 2 {
        pb.line_to(valid[1].x, valid[1].y);
    } else {
        for i in 1..valid.len() - 1 {
            let mid_x = (valid[i].x + valid[i + 1].x) * 0.5;
            let mid_y = (valid[i].y + valid[i + 1].y) * 0.5;
            pb.quad_to(valid[i].x, valid[i].y, mid_x, mid_y);
        }
        let last = valid[valid.len() - 1];
        pb.line_to(last.x, last.y);
    }

    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width: sw,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Renders a straight anti-aliased line segment honoring `style.line_style`.
pub(crate) fn draw_line(pixmap: &mut Pixmap, start: PointF, end: PointF, style: &AnnotationStyle) {
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(start.x, start.y);
    pb.line_to(end.x, end.y);
    if let Some(path) = pb.finish() {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(color_from_rgba(style.color));
        let raw_sw = if style.stroke_width.is_finite() {
            style.stroke_width
        } else {
            3.0
        };
        let stroke = make_styled_stroke(
            raw_sw.clamp(1.0, 64.0),
            style.line_style,
            LineCap::Round,
            LineJoin::Round,
        );
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Renders an axis-aligned rectangle (with optional rounded corners / capsule) and styled stroke.
pub(crate) fn draw_rectangle(pixmap: &mut Pixmap, rect: RectF, style: &AnnotationStyle) {
    let r = rect.normalized();
    let Some(path) = build_rounded_rect_path(r, style.corner_radius) else {
        return;
    };

    if style.filled {
        let fill_a = ((style.color.a as f32) * style.fill_opacity.clamp(0.0, 1.0)).round() as u8;
        let mut fill_paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        fill_paint.set_color(Color::from_rgba8(
            style.color.r,
            style.color.g,
            style.color.b,
            fill_a,
        ));
        pixmap.fill_path(
            &path,
            &fill_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let mut stroke_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    stroke_paint.set_color(color_from_rgba(style.color));
    let stroke = make_styled_stroke(
        style.stroke_width.clamp(1.0, 64.0),
        style.line_style,
        if style.corner_radius > 0.5 { LineCap::Round } else { LineCap::Square },
        if style.corner_radius > 0.5 { LineJoin::Round } else { LineJoin::Miter },
    );
    pixmap.stroke_path(&path, &stroke_paint, &stroke, Transform::identity(), None);
}

/// Renders an anti-aliased ellipse inscribed in `rect` with optional fill and styled stroke.
pub(crate) fn draw_ellipse(pixmap: &mut Pixmap, rect: RectF, style: &AnnotationStyle) {
    let r = rect.normalized();
    let Some(sk_rect) = tiny_skia::Rect::from_xywh(r.x, r.y, r.width.max(0.5), r.height.max(0.5))
    else {
        return;
    };
    let Some(path) = PathBuilder::from_oval(sk_rect) else {
        return;
    };

    if style.filled {
        let fill_a = ((style.color.a as f32) * style.fill_opacity.clamp(0.0, 1.0)).round() as u8;
        let mut fill_paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        fill_paint.set_color(Color::from_rgba8(
            style.color.r,
            style.color.g,
            style.color.b,
            fill_a,
        ));
        pixmap.fill_path(
            &path,
            &fill_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let mut stroke_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    stroke_paint.set_color(color_from_rgba(style.color));
    let stroke = make_styled_stroke(
        style.stroke_width.clamp(1.0, 64.0),
        style.line_style,
        LineCap::Round,
        LineJoin::Round,
    );
    pixmap.stroke_path(&path, &stroke_paint, &stroke, Transform::identity(), None);
}

fn format_step_label(number: u32, marker_style: u8) -> String {
    let n = number.clamp(1, 99);
    match marker_style {
        1 => {
            // Circled numeral ring style (outlined badge with digits)
            n.to_string()
        }
        2 => {
            let idx = (n - 1) % 26;
            ((b'a' + idx as u8) as char).to_string()
        }
        3 => {
            let idx = (n - 1) % 26;
            ((b'A' + idx as u8) as char).to_string()
        }
        4 => to_roman(n),
        _ => n.to_string(),
    }
}

fn to_roman(mut n: u32) -> String {
    const TABLE: [(u32, &str); 9] = [
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
        (0, ""),
    ];
    let mut out = String::new();
    for &(val, sym) in &TABLE[..8] {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}

/// Renders a numbered circular step marker supporting 5 RustPin numbering styles (`1/①/a/A/I`).
pub(crate) fn draw_step_marker(
    pixmap: &mut Pixmap,
    center: PointF,
    number: u32,
    style: &AnnotationStyle,
) {
    let radius = step_marker_radius(style);
    let outlined = style.marker_style == 1;
    if let Some(circle) = PathBuilder::from_circle(center.x, center.y, radius) {
        let mut fill = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        if outlined {
            fill.set_color(Color::from_rgba8(255, 255, 255, 235));
            pixmap.fill_path(&circle, &fill, FillRule::Winding, Transform::identity(), None);
            let mut ring = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            ring.set_color(color_from_rgba(style.color));
            let stroke = Stroke {
                width: 2.5,
                ..Stroke::default()
            };
            pixmap.stroke_path(&circle, &ring, &stroke, Transform::identity(), None);
        } else {
            fill.set_color(color_from_rgba(style.color));
            pixmap.fill_path(&circle, &fill, FillRule::Winding, Transform::identity(), None);
            let mut rim = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            rim.set_color(Color::WHITE);
            let stroke = Stroke {
                width: 2.0,
                ..Stroke::default()
            };
            pixmap.stroke_path(&circle, &rim, &stroke, Transform::identity(), None);
        }
    }

    let text = format_step_label(number, style.marker_style);
    let label_size = if text.len() >= 3 {
        radius * 0.88
    } else if text.len() == 2 {
        radius * 1.05
    } else {
        radius * 1.25
    };
    let digit_color = if outlined {
        style.color
    } else {
        let lum = 0.299 * (style.color.r as f32)
            + 0.587 * (style.color.g as f32)
            + 0.114 * (style.color.b as f32);
        if lum > 180.0 {
            RgbaColor::BLACK
        } else {
            RgbaColor::WHITE
        }
    };
    draw_centered_label(pixmap, center, &text, label_size, digit_color);
}

/// Renders a tiled diagonal watermark across the canvas, draggable via `offset`.
pub(crate) fn draw_watermark(
    pixmap: &mut Pixmap,
    content: &str,
    offset: PointF,
    style: &AnnotationStyle,
) {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return;
    }
    let w = pixmap.width() as f32;
    let h = pixmap.height() as f32;
    let spacing = style.watermark_spacing.clamp(72.0, 480.0);
    let opacity = style.watermark_opacity.clamp(0.05, 0.90);
    let alpha = (255.0 * opacity).round() as u8;
    let color = style.color.with_alpha(alpha);
    let font_size = style.font_size.clamp(12.0, 48.0);
    let font_px = font_size.clamp(10.0, 64.0).round() as i32;

    // Rasterize the watermark text mask once outside the tiling loop and reuse for all tiles.
    let cached_mask = rasterize_gdi_alpha_mask(trimmed, font_px, true);

    // Tile across a staggered grid; offset shifts the tiling phase smoothly.
    let ox = offset.x.rem_euclid(spacing);
    let oy = offset.y.rem_euclid(spacing);
    let mut row_idx = 0i32;
    let mut y = -spacing + oy;
    if let Some(mask) = cached_mask {
        let half_w = (mask.width as f32) * 0.5;
        let half_h = (mask.height as f32) * 0.5;
        while y < h + spacing {
            let stagger = if row_idx % 2 == 0 { 0.0 } else { spacing * 0.5 };
            let mut x = -spacing + ox + stagger;
            let tile_y = (y - half_h).round() as i32;
            while x < w + spacing {
                let tile_x = (x - half_w).round() as i32;
                blit_alpha_mask(
                    pixmap,
                    tile_x,
                    tile_y,
                    mask.width,
                    mask.height,
                    &mask.data,
                    color,
                );
                x += spacing;
            }
            y += spacing * 0.72;
            row_idx += 1;
        }
    } else {
        while y < h + spacing {
            let stagger = if row_idx % 2 == 0 { 0.0 } else { spacing * 0.5 };
            let mut x = -spacing + ox + stagger;
            while x < w + spacing {
                draw_centered_fallback_label(pixmap, PointF::new(x, y), trimmed, font_size, color);
                x += spacing;
            }
            y += spacing * 0.72;
            row_idx += 1;
        }
    }
}

/// Renders a wide translucent highlighter stroke using Multiply blend on opaque canvases.
pub(crate) fn draw_highlighter(
    pixmap: &mut Pixmap,
    points: &[PointF],
    style: &AnnotationStyle,
    use_multiply: bool,
) {
    if points.is_empty() {
        return;
    }
    let width = (style.stroke_width * 4.5).clamp(14.0, 72.0);
    let mut paint = Paint {
        anti_alias: true,
        blend_mode: if use_multiply {
            BlendMode::Multiply
        } else {
            BlendMode::SourceOver
        },
        ..Paint::default()
    };
    paint.set_color(Color::from_rgba8(
        style.color.r,
        style.color.g,
        style.color.b,
        if use_multiply { 115 } else { 96 },
    ));

    let mut pb = PathBuilder::new();
    pb.move_to(points[0].x, points[0].y);
    if points.len() == 1 {
        pb.line_to(points[0].x + 0.1, points[0].y);
    } else {
        for p in &points[1..] {
            pb.line_to(p.x, p.y);
        }
    }
    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}
