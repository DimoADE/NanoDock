use std::cell::RefCell;

use tiny_skia::{
    BlendMode, Color, FillRule, IntSize, Mask, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

use crate::model::{AnnotationItem, PointF, RectF, RgbaBuffer, RgbaColor};

/// Reusable per-thread scratch buffers for effect rendering (spotlight mask + blur RGB temps).
#[derive(Default)]
struct EffectScratch {
    mask_data: Vec<u8>,
    buf_a: Vec<u8>,
    buf_b: Vec<u8>,
    col_sum: Vec<u32>,
    spotlight_rects: Vec<RectF>,
}

thread_local! {
    static EFFECT_SCRATCH: RefCell<EffectScratch> = RefCell::new(EffectScratch::default());
}

/// Releases effect scratch buffers for the calling thread (called from `clear_render_caches`).
pub(crate) fn clear_effect_scratch_caches() {
    EFFECT_SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.mask_data = Vec::new();
        scratch.buf_a = Vec::new();
        scratch.buf_b = Vec::new();
        scratch.col_sum = Vec::new();
        scratch.spotlight_rects = Vec::new();
    });
}

fn clip_rect_to_u32(rect: RectF, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let r = rect.normalized();
    let x0 = (r.x.floor() as i64).clamp(0, i64::from(width)) as u32;
    let y0 = (r.y.floor() as i64).clamp(0, i64::from(height)) as u32;
    let x1 = (r.right().ceil() as i64).clamp(0, i64::from(width)) as u32;
    let y1 = (r.bottom().ceil() as i64).clamp(0, i64::from(height)) as u32;
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some((x0, y0, x1, y1))
}

/// Applies all `Spotlight` regions as a unified cutout mask over a dimmed full-canvas veil.
pub(crate) fn apply_spotlights(pixmap: &mut Pixmap, items: &[AnnotationItem]) {
    let w = pixmap.width();
    let h = pixmap.height();
    let Some(mask_size) = IntSize::from_wh(w, h) else {
        return;
    };
    let mask_len = (w as usize).saturating_mul(h as usize);
    let mut max_dim = 0.0f32;

    let Some((mut mask, rects)) = EFFECT_SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.spotlight_rects.clear();
        for item in items {
            if let AnnotationItem::Spotlight {
                rect, dim_opacity, ..
            } = item
            {
                scratch.spotlight_rects.push(rect.normalized());
                max_dim = max_dim.max(dim_opacity.clamp(0.05, 0.92));
            }
        }
        if scratch.spotlight_rects.is_empty() {
            return None;
        }
        scratch.mask_data.resize(mask_len, 0);
        scratch.mask_data.fill(255);
        let mask_data = std::mem::take(&mut scratch.mask_data);
        let mask = Mask::from_vec(mask_data, mask_size)?;
        let rects = scratch.spotlight_rects.clone();
        Some((mask, rects))
    }) else {
        return;
    };

    for r in &rects {
        if let Some((x0, y0, x1, y1)) = clip_rect_to_u32(*r, w, h) {
            let mask_data = mask.data_mut();
            for y in y0..y1 {
                let row = (y as usize) * (w as usize);
                mask_data[row + (x0 as usize)..row + (x1 as usize)].fill(0);
            }
        }
    }

    if let Some(full_rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32) {
        let path = PathBuilder::from_rect(full_rect);
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(0, 0, 0, (max_dim * 255.0).round() as u8));
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            Some(&mask),
        );
    }

    // Reclaim the mask allocation into the thread-local scratch for the next repaint.
    let mask_data = mask.take();
    EFFECT_SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.spotlight_rects.clear();
        scratch.mask_data = mask_data;
    });

    // Draw a subtle highlight rim around each illuminated spotlight cutout.
    let mut rim_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    rim_paint.set_color(Color::from_rgba8(255, 255, 255, 180));
    let stroke = Stroke {
        width: 1.5,
        ..Stroke::default()
    };
    for r in &rects {
        if let Some(sk) = tiny_skia::Rect::from_xywh(r.x, r.y, r.width.max(1.0), r.height.max(1.0))
        {
            let p = PathBuilder::from_rect(sk);
            pixmap.stroke_path(&p, &rim_paint, &stroke, Transform::identity(), None);
        }
    }
}

/// Applies true block-average mosaic pixelation inside `rect` sampled from `source`.
pub(crate) fn apply_mosaic(
    pixmap: &mut Pixmap,
    source: &RgbaBuffer,
    rect: RectF,
    block_size: u32,
) {
    let w = pixmap.width().min(source.width);
    let h = pixmap.height().min(source.height);
    let Some((x0, y0, x1, y1)) = clip_rect_to_u32(rect, w, h) else {
        return;
    };
    let step = block_size.clamp(2, 128);
    let dst_w = pixmap.width() as usize;
    let dst = pixmap.data_mut();

    let mut by = y0;
    while by < y1 {
        let tile_y1 = (by + step).min(y1);
        let mut bx = x0;
        while bx < x1 {
            let tile_x1 = (bx + step).min(x1);
            let mut sum_r = 0u64;
            let mut sum_g = 0u64;
            let mut sum_b = 0u64;
            let mut count = 0u64;

            for y in by..tile_y1 {
                for x in bx..tile_x1 {
                    if let Some(px) = source.pixel_at(x, y) {
                        sum_r += u64::from(px[0]);
                        sum_g += u64::from(px[1]);
                        sum_b += u64::from(px[2]);
                        count += 1;
                    }
                }
            }
            if let (Some(avg_r), Some(avg_g), Some(avg_b)) = (
                sum_r.checked_div(count),
                sum_g.checked_div(count),
                sum_b.checked_div(count),
            ) {
                let (avg_r, avg_g, avg_b) = (avg_r as u8, avg_g as u8, avg_b as u8);
                for y in by..tile_y1 {
                    for x in bx..tile_x1 {
                        let off = (y as usize * dst_w + x as usize) * 4;
                        dst[off] = avg_r;
                        dst[off + 1] = avg_g;
                        dst[off + 2] = avg_b;
                        dst[off + 3] = 255;
                    }
                }
            }
            bx = tile_x1;
        }
        by = tile_y1;
    }
}

/// Applies an irreversible opaque solid-color redaction rectangle.
pub(crate) fn apply_solid_redact(pixmap: &mut Pixmap, rect: RectF, color: RgbaColor) {
    let Some((x0, y0, x1, y1)) = clip_rect_to_u32(rect, pixmap.width(), pixmap.height()) else {
        return;
    };
    if let Some(sk) =
        tiny_skia::Rect::from_xywh(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32)
    {
        let path = PathBuilder::from_rect(sk);
        let mut paint = Paint {
            blend_mode: BlendMode::Source,
            ..Paint::default()
        };
        paint.set_color(Color::from_rgba8(color.r, color.g, color.b, 255));
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Applies a smooth 3-pass separable Gaussian-approximation blur inside `rect` sampled from `source`.
pub(crate) fn apply_blur(pixmap: &mut Pixmap, source: &RgbaBuffer, rect: RectF, radius: u32) {
    let w = pixmap.width().min(source.width);
    let h = pixmap.height().min(source.height);
    let Some((x0, y0, x1, y1)) = clip_rect_to_u32(rect, w, h) else {
        return;
    };
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    let r = (radius.clamp(2, 32) as usize).min(rw.max(rh));

    // Reuse thread-local RGB scratch buffers instead of reallocating up to tens of MB per repaint.
    EFFECT_SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        let EffectScratch {
            buf_a,
            buf_b,
            col_sum,
            ..
        } = &mut *scratch;
        buf_a.resize(rw * rh * 3, 0);
        buf_b.resize(rw * rh * 3, 0);
        col_sum.resize(rw * 3, 0);

        let src_w = source.width as usize;
        let src_h = source.height as usize;
        if source.pixels.len() >= src_w.saturating_mul(src_h).saturating_mul(4) {
            let x0_u = x0 as usize;
            let y0_u = y0 as usize;
            for y in 0..rh {
                let src_start = ((y0_u + y) * src_w + x0_u) * 4;
                let src_row = &source.pixels[src_start..src_start + rw * 4];
                let dst_row = &mut buf_a[y * rw * 3..(y + 1) * rw * 3];
                for (sp, dp) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<3>().0.iter_mut())
                {
                    dp[0] = sp[0];
                    dp[1] = sp[1];
                    dp[2] = sp[2];
                }
            }
        } else {
            for y in 0..rh {
                for x in 0..rw {
                    let px = source
                        .pixel_at(x0 + x as u32, y0 + y as u32)
                        .unwrap_or([0, 0, 0, 255]);
                    let off = (y * rw + x) * 3;
                    buf_a[off] = px[0];
                    buf_a[off + 1] = px[1];
                    buf_a[off + 2] = px[2];
                }
            }
        }

        for _ in 0..3 {
            box_blur_h(buf_a, buf_b, rw, rh, r);
            box_blur_v(buf_b, buf_a, rw, rh, r, col_sum);
        }

        let dst_w = pixmap.width() as usize;
        let dst = pixmap.data_mut();
        let x0_u = x0 as usize;
        let y0_u = y0 as usize;
        for y in 0..rh {
            let src_row = &buf_a[y * rw * 3..(y + 1) * rw * 3];
            let dst_start = ((y0_u + y) * dst_w + x0_u) * 4;
            let dst_row = &mut dst[dst_start..dst_start + rw * 4];
            for (sp, dp) in src_row
                .as_chunks::<3>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
            {
                dp[0] = sp[0];
                dp[1] = sp[1];
                dp[2] = sp[2];
                dp[3] = 255;
            }
        }
    });
}

/// Computes `ceil(2^24 / div)` so `((sum * inv) >> 24)` equals `sum / div` exactly for all
/// `div in 1..=65` and `sum in 0..=255 * div`.
#[inline]
const fn box_blur_inv(div: u32) -> u32 {
    (1u32 << 24).div_ceil(div)
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let div = (2 * r + 1) as u32;
    let inv = box_blur_inv(div);
    let row_bytes = w * 3;
    let r_plus_1 = (r + 1) as u32;
    let last_px = (w - 1) * 3;

    for y in 0..h {
        let row_start = y * row_bytes;
        let srow = &src[row_start..row_start + row_bytes];
        let drow = &mut dst[row_start..row_start + row_bytes];

        let mut sr = u32::from(srow[0]) * r_plus_1;
        let mut sg = u32::from(srow[1]) * r_plus_1;
        let mut sb = u32::from(srow[2]) * r_plus_1;
        for i in 1..=r {
            let off = i.min(w - 1) * 3;
            sr += u32::from(srow[off]);
            sg += u32::from(srow[off + 1]);
            sb += u32::from(srow[off + 2]);
        }

        if w > 2 * r + 1 {
            let first_r = u32::from(srow[0]);
            let first_g = u32::from(srow[1]);
            let first_b = u32::from(srow[2]);
            let last_r = u32::from(srow[last_px]);
            let last_g = u32::from(srow[last_px + 1]);
            let last_b = u32::from(srow[last_px + 2]);

            // Left border: leaving pixel is clamped at 0.
            for x in 0..r {
                let out = x * 3;
                drow[out] = ((sr * inv) >> 24) as u8;
                drow[out + 1] = ((sg * inv) >> 24) as u8;
                drow[out + 2] = ((sb * inv) >> 24) as u8;

                let ent = (x + r + 1) * 3;
                sr = sr + u32::from(srow[ent]) - first_r;
                sg = sg + u32::from(srow[ent + 1]) - first_g;
                sb = sb + u32::from(srow[ent + 2]) - first_b;
            }

            // Interior: both leaving and entering pixels are in-bounds without clamping.
            let mid_end = w - 1 - r;
            for x in r..mid_end {
                let out = x * 3;
                drow[out] = ((sr * inv) >> 24) as u8;
                drow[out + 1] = ((sg * inv) >> 24) as u8;
                drow[out + 2] = ((sb * inv) >> 24) as u8;

                let lv = (x - r) * 3;
                let ent = (x + r + 1) * 3;
                sr = sr + u32::from(srow[ent]) - u32::from(srow[lv]);
                sg = sg + u32::from(srow[ent + 1]) - u32::from(srow[lv + 1]);
                sb = sb + u32::from(srow[ent + 2]) - u32::from(srow[lv + 2]);
            }

            // Right border: entering pixel is clamped at w - 1.
            for x in mid_end..w {
                let out = x * 3;
                drow[out] = ((sr * inv) >> 24) as u8;
                drow[out + 1] = ((sg * inv) >> 24) as u8;
                drow[out + 2] = ((sb * inv) >> 24) as u8;

                let lv = (x - r) * 3;
                sr = sr + last_r - u32::from(srow[lv]);
                sg = sg + last_g - u32::from(srow[lv + 1]);
                sb = sb + last_b - u32::from(srow[lv + 2]);
            }
        } else {
            for x in 0..w {
                let out = x * 3;
                drow[out] = ((sr * inv) >> 24) as u8;
                drow[out + 1] = ((sg * inv) >> 24) as u8;
                drow[out + 2] = ((sb * inv) >> 24) as u8;

                let lv = x.saturating_sub(r) * 3;
                let ent = (x + r + 1).min(w - 1) * 3;
                sr = sr + u32::from(srow[ent]) - u32::from(srow[lv]);
                sg = sg + u32::from(srow[ent + 1]) - u32::from(srow[lv + 1]);
                sb = sb + u32::from(srow[ent + 2]) - u32::from(srow[lv + 2]);
            }
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, col_sum: &mut [u32]) {
    if w == 0 || h == 0 {
        return;
    }
    let div = (2 * r + 1) as u32;
    let inv = box_blur_inv(div);
    let row_bytes = w * 3;
    let r_plus_1 = (r + 1) as u32;
    let sums = &mut col_sum[..row_bytes];

    // Seed vertical window for y = 0 in strictly row-major order.
    let first_row = &src[..row_bytes];
    for (acc, &v) in sums.iter_mut().zip(first_row.iter()) {
        *acc = u32::from(v) * r_plus_1;
    }
    for i in 1..=r {
        let sy = i.min(h - 1);
        let srow = &src[sy * row_bytes..(sy + 1) * row_bytes];
        for (acc, &v) in sums.iter_mut().zip(srow.iter()) {
            *acc += u32::from(v);
        }
    }

    for y in 0..h {
        let drow = &mut dst[y * row_bytes..(y + 1) * row_bytes];
        for (d, &acc) in drow.iter_mut().zip(sums.iter()) {
            *d = ((acc * inv) >> 24) as u8;
        }

        if y + 1 < h {
            let leave_y = y.saturating_sub(r);
            let enter_y = (y + r + 1).min(h - 1);
            if leave_y != enter_y {
                let leave_row = &src[leave_y * row_bytes..(leave_y + 1) * row_bytes];
                let enter_row = &src[enter_y * row_bytes..(enter_y + 1) * row_bytes];
                for ((acc, &ent), &lv) in sums
                    .iter_mut()
                    .zip(enter_row.iter())
                    .zip(leave_row.iter())
                {
                    *acc = *acc + u32::from(ent) - u32::from(lv);
                }
            }
        }
    }
}

fn sample_bilinear(source: &RgbaBuffer, fx: f32, fy: f32) -> [u8; 4] {
    if source.width == 0 || source.height == 0 {
        return [0, 0, 0, 255];
    }
    let max_x = (source.width - 1) as f32;
    let max_y = (source.height - 1) as f32;
    let cx = fx.clamp(0.0, max_x);
    let cy = fy.clamp(0.0, max_y);

    let x0 = cx.floor() as u32;
    let y0 = cy.floor() as u32;
    let x1 = (x0 + 1).min(source.width - 1);
    let y1 = (y0 + 1).min(source.height - 1);
    let tx = cx - x0 as f32;
    let ty = cy - y0 as f32;

    let p00 = source.pixel_at(x0, y0).unwrap_or([0, 0, 0, 255]);
    let p10 = source.pixel_at(x1, y0).unwrap_or(p00);
    let p01 = source.pixel_at(x0, y1).unwrap_or(p00);
    let p11 = source.pixel_at(x1, y1).unwrap_or(p00);

    let mut out = [255u8; 4];
    for ch in 0..3 {
        let top = (p00[ch] as f32) * (1.0 - tx) + (p10[ch] as f32) * tx;
        let bot = (p01[ch] as f32) * (1.0 - tx) + (p11[ch] as f32) * tx;
        out[ch] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Renders a circular loupe magnifier sampling `source` around `center + source_offset`.
pub(crate) fn apply_magnifier(
    pixmap: &mut Pixmap,
    source: &RgbaBuffer,
    center: PointF,
    radius: f32,
    zoom: f32,
    source_offset: PointF,
) {
    let r = radius.clamp(8.0, 512.0);
    let z = zoom.clamp(1.1, 12.0);

    // Subtle outer drop shadow ring.
    if let Some(shadow) = PathBuilder::from_circle(center.x, center.y + 2.0, r + 3.0) {
        let mut sp = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        sp.set_color(Color::from_rgba8(0, 0, 0, 75));
        pixmap.fill_path(&shadow, &sp, FillRule::Winding, Transform::identity(), None);
    }

    let w = pixmap.width() as i32;
    let h = pixmap.height() as i32;
    let x0 = ((center.x - r - 1.0).floor() as i32).clamp(0, w);
    let y0 = ((center.y - r - 1.0).floor() as i32).clamp(0, h);
    let x1 = ((center.x + r + 1.0).ceil() as i32).clamp(0, w);
    let y1 = ((center.y + r + 1.0).ceil() as i32).clamp(0, h);

    let src_cx = center.x + source_offset.x;
    let src_cy = center.y + source_offset.y;
    let dst_w = pixmap.width() as usize;
    let dst = pixmap.data_mut();

    for py in y0..y1 {
        for px in x0..x1 {
            let dx = (px as f32 + 0.5) - center.x;
            let dy = (py as f32 + 0.5) - center.y;
            let dist = dx.hypot(dy);
            let cov = (r - dist + 0.5).clamp(0.0, 1.0);
            if cov <= 0.001 {
                continue;
            }
            let sx = src_cx + dx / z;
            let sy = src_cy + dy / z;
            let sampled = sample_bilinear(source, sx, sy);

            let idx = ((py as usize) * dst_w + (px as usize)) * 4;
            if cov >= 0.999 {
                dst[idx] = sampled[0];
                dst[idx + 1] = sampled[1];
                dst[idx + 2] = sampled[2];
                dst[idx + 3] = 255;
            } else {
                let inv = 1.0 - cov;
                dst[idx] = ((sampled[0] as f32) * cov + (dst[idx] as f32) * inv).round() as u8;
                dst[idx + 1] =
                    ((sampled[1] as f32) * cov + (dst[idx + 1] as f32) * inv).round() as u8;
                dst[idx + 2] =
                    ((sampled[2] as f32) * cov + (dst[idx + 2] as f32) * inv).round() as u8;
                dst[idx + 3] = ((255.0 * cov) + (dst[idx + 3] as f32) * inv)
                    .round()
                    .min(255.0) as u8;
            }
        }
    }

    // Crisp outer glass bezel (dark outer hairline + bright white inner ring).
    if let Some(ring) = PathBuilder::from_circle(center.x, center.y, r) {
        let mut white_rim = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        white_rim.set_color(Color::from_rgba8(255, 255, 255, 240));
        let white_stroke = Stroke {
            width: 3.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(
            &ring,
            &white_rim,
            &white_stroke,
            Transform::identity(),
            None,
        );

        if let Some(outer_ring) = PathBuilder::from_circle(center.x, center.y, r + 1.5) {
            let mut dark_rim = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            dark_rim.set_color(Color::from_rgba8(20, 20, 24, 150));
            let dark_stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            pixmap.stroke_path(
                &outer_ring,
                &dark_rim,
                &dark_stroke,
                Transform::identity(),
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
        let div = (2 * r + 1) as u32;
        for y in 0..h {
            let row = y * w * 3;
            for x in 0..w {
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                for k in 0..(2 * r + 1) {
                    let sx = (x + k).saturating_sub(r).min(w - 1);
                    let off = row + sx * 3;
                    sr += u32::from(src[off]);
                    sg += u32::from(src[off + 1]);
                    sb += u32::from(src[off + 2]);
                }
                let out = row + x * 3;
                dst[out] = (sr / div) as u8;
                dst[out + 1] = (sg / div) as u8;
                dst[out + 2] = (sb / div) as u8;
            }
        }
    }

    fn naive_box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
        let div = (2 * r + 1) as u32;
        for x in 0..w {
            for y in 0..h {
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                for k in 0..(2 * r + 1) {
                    let sy = (y + k).saturating_sub(r).min(h - 1);
                    let off = (sy * w + x) * 3;
                    sr += u32::from(src[off]);
                    sg += u32::from(src[off + 1]);
                    sb += u32::from(src[off + 2]);
                }
                let out = (y * w + x) * 3;
                dst[out] = (sr / div) as u8;
                dst[out + 1] = (sg / div) as u8;
                dst[out + 2] = (sb / div) as u8;
            }
        }
    }

    #[test]
    fn box_blur_inv_matches_exact_integer_division() {
        for r in 0u32..=32 {
            let div = 2 * r + 1;
            let inv = box_blur_inv(div);
            for sum in 0..=(255 * div) {
                assert_eq!((sum * inv) >> 24, sum / div, "div={div} sum={sum}");
            }
        }
    }

    #[test]
    fn sliding_window_3pass_blur_matches_naive_reference() {
        let cases = [
            (64usize, 48usize, 2usize),
            (64, 48, 7),
            (64, 48, 16),
            (64, 48, 32),
            (5, 40, 12), // r >= w
            (40, 5, 12), // r >= h
            (1, 1, 1),
            (2, 3, 3),
            (17, 17, 8), // w == 2*r + 1 boundary
            (18, 18, 8), // w == 2*r + 2 boundary
        ];

        for &(w, h, r) in &cases {
            let mut input = vec![0u8; w * h * 3];
            let mut state = 0x1234_5678u32 ^ ((w as u32) << 8) ^ (h as u32);
            for byte in &mut input {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *byte = (state >> 24) as u8;
            }

            let mut fast_a = input.clone();
            let mut fast_b = vec![0u8; input.len()];
            let mut col_sum = vec![0u32; w * 3];

            let mut ref_a = input;
            let mut ref_b = vec![0u8; fast_a.len()];

            for _ in 0..3 {
                box_blur_h(&fast_a, &mut fast_b, w, h, r);
                box_blur_v(&fast_b, &mut fast_a, w, h, r, &mut col_sum);

                naive_box_blur_h(&ref_a, &mut ref_b, w, h, r);
                naive_box_blur_v(&ref_b, &mut ref_a, w, h, r);
            }

            for (i, (&got, &want)) in fast_a.iter().zip(ref_a.iter()).enumerate() {
                assert!(
                    got.abs_diff(want) <= 1,
                    "case {w}x{h} r={r} byte {i}: got {got}, want {want}"
                );
                assert_eq!(got, want, "case {w}x{h} r={r} byte {i}: expected exact match");
            }
        }
    }
}
