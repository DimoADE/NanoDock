//! Bidirectional (vertical & horizontal) scrolling screenshot stitcher ported from RustPin
//! (`rustpin-stitch/src/lib.rs`), operating directly on `RgbaBuffer`.

use serde::{Deserialize, Serialize};

use crate::model::RgbaBuffer;

/// Scrolling screenshot stitch direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StitchDirection {
    /// Vertical downward scrolling stitch (default).
    #[default]
    Vertical,
    /// Horizontal rightward scrolling stitch.
    Horizontal,
}

/// Incremental update returned by [`ScrollStitcher::add_frame`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StitchUpdate {
    /// Content did not scroll significantly.
    Unchanged,
    /// Successfully stitched newly revealed pixels along the scroll axis.
    Appended { added_rows: u32, total_length: u32 },
    /// Scroll step exceeded overlap window or lacked reliable overlap.
    NoOverlap,
    /// Frame dimensions did not match the initial selection dimensions.
    SizeMismatch,
}

/// Bidirectional (vertical / horizontal) scrolling screenshot stitching engine.
///
/// Horizontal mode transposes incoming frames into the canonical vertical domain so static
/// sidebar stripping, bottom scrollbar avoidance, and seam optimization are shared with zero
/// duplicate logic, then transposes back on snapshot/preview output.
pub struct ScrollStitcher {
    direction: StitchDirection,
    src_frame_width: u32,
    src_frame_height: u32,
    canonical_width: u32,
    canonical_frame_len: u32,
    body: Vec<u8>,
    body_height: u32,
    footer_height: u32,
    footer: Vec<u8>,
    last_frame: Vec<u8>,
    stitched_frames: usize,
}

impl ScrollStitcher {
    #[must_use]
    pub fn new(first_frame: &RgbaBuffer) -> Self {
        Self::with_direction(first_frame, StitchDirection::Vertical)
    }

    #[must_use]
    pub fn with_direction(first_frame: &RgbaBuffer, direction: StitchDirection) -> Self {
        let src_w = first_frame.width;
        let src_h = first_frame.height;
        let (canonical_width, canonical_frame_len, canonical) = match direction {
            StitchDirection::Vertical => (src_w, src_h, first_frame.pixels.clone()),
            StitchDirection::Horizontal => (
                src_h,
                src_w,
                transpose_rgba(&first_frame.pixels, src_w as usize, src_h as usize),
            ),
        };
        Self {
            direction,
            src_frame_width: src_w,
            src_frame_height: src_h,
            canonical_width,
            canonical_frame_len,
            body: canonical.clone(),
            body_height: canonical_frame_len,
            footer_height: 0,
            footer: Vec::new(),
            last_frame: canonical,
            stitched_frames: 1,
        }
    }

    #[must_use]
    pub const fn direction(&self) -> StitchDirection {
        self.direction
    }

    #[must_use]
    pub const fn frame_width(&self) -> u32 {
        self.src_frame_width
    }

    #[must_use]
    pub const fn frame_height(&self) -> u32 {
        self.src_frame_height
    }

    #[must_use]
    pub const fn total_width(&self) -> u32 {
        match self.direction {
            StitchDirection::Vertical => self.src_frame_width,
            StitchDirection::Horizontal => self.body_height + self.footer_height,
        }
    }

    #[must_use]
    pub const fn total_height(&self) -> u32 {
        match self.direction {
            StitchDirection::Vertical => self.body_height + self.footer_height,
            StitchDirection::Horizontal => self.src_frame_height,
        }
    }

    #[must_use]
    pub const fn stitched_frames(&self) -> usize {
        self.stitched_frames
    }

    /// Feeds a new frame captured from the same physical region and attempts seamless stitching.
    pub fn add_frame(&mut self, frame: &RgbaBuffer) -> StitchUpdate {
        if frame.width != self.src_frame_width || frame.height != self.src_frame_height {
            return StitchUpdate::SizeMismatch;
        }
        let transposed;
        let curr: &[u8] = match self.direction {
            StitchDirection::Vertical => &frame.pixels,
            StitchDirection::Horizontal => {
                transposed = transpose_rgba(
                    &frame.pixels,
                    self.src_frame_width as usize,
                    self.src_frame_height as usize,
                );
                &transposed
            }
        };
        self.add_canonical_frame(curr)
    }

    fn add_canonical_frame(&mut self, curr: &[u8]) -> StitchUpdate {
        let w = self.canonical_width as usize;
        let h = self.canonical_frame_len as usize;
        if w < 16 || h < 16 {
            return StitchUpdate::NoOverlap;
        }

        let x_start = (w / 20).min(12);
        let x_end = if w > 80 { w - 22 } else { w };

        if self.last_frame == curr {
            return StitchUpdate::Unchanged;
        }

        let max_static = h / 3;
        let static_top = detect_static_top(&self.last_frame, curr, w, max_static, x_start, x_end);
        let static_bottom =
            detect_static_bottom(&self.last_frame, curr, w, h, max_static, x_start, x_end);

        let active_top = static_top;
        let active_bottom = h.saturating_sub(static_bottom);
        if active_bottom <= active_top + 12 {
            return StitchUpdate::Unchanged;
        }
        let active_h = active_bottom - active_top;

        let max_dy = (active_h * 85 / 100).min(active_h - 12);
        let Some(dy) = find_best_vertical_offset(
            &self.last_frame,
            curr,
            w,
            active_top,
            active_bottom,
            x_start,
            x_end,
            max_dy,
        ) else {
            return StitchUpdate::Unchanged;
        };

        let row_bytes = w * 4;
        let prev_body_end = h - self.footer_height as usize;
        let overlap_end = active_bottom.min(prev_body_end).saturating_sub(dy);
        if overlap_end <= active_top {
            return StitchUpdate::NoOverlap;
        }
        let seam = choose_best_seam(
            &self.last_frame,
            curr,
            w,
            active_top,
            overlap_end,
            dy,
            x_start,
            x_end,
        );
        let prev_frame_start = (self.body_height + self.footer_height) as usize - h;
        let keep_rows = prev_frame_start + seam + dy;

        self.body.truncate(keep_rows * row_bytes);
        self.body
            .extend_from_slice(&curr[seam * row_bytes..active_bottom * row_bytes]);
        self.body_height = (keep_rows + active_bottom - seam) as u32;
        self.footer_height = static_bottom as u32;
        self.footer.clear();
        self.footer
            .extend_from_slice(&curr[active_bottom * row_bytes..]);

        self.last_frame.copy_from_slice(curr);
        self.stitched_frames += 1;

        StitchUpdate::Appended {
            added_rows: dy as u32,
            total_length: self.body_height + self.footer_height,
        }
    }

    /// Exports the full stitched [`RgbaBuffer`] in real screen orientation without consuming self.
    #[must_use]
    pub fn snapshot(&self) -> RgbaBuffer {
        let canonical_len = self.body_height + self.footer_height;
        let mut canonical = Vec::with_capacity(self.body.len() + self.footer.len());
        canonical.extend_from_slice(&self.body);
        canonical.extend_from_slice(&self.footer);
        match self.direction {
            StitchDirection::Vertical => RgbaBuffer {
                width: self.canonical_width,
                height: canonical_len,
                pixels: canonical,
            },
            StitchDirection::Horizontal => RgbaBuffer {
                width: canonical_len,
                height: self.canonical_width,
                pixels: transpose_rgba(
                    &canonical,
                    self.canonical_width as usize,
                    canonical_len as usize,
                ),
            },
        }
    }

    fn row_slice(&self, y: usize) -> Option<&[u8]> {
        let row_bytes = self.canonical_width as usize * 4;
        let bh = self.body_height as usize;
        if y < bh {
            self.body.get(y * row_bytes..(y + 1) * row_bytes)
        } else {
            let fy = y - bh;
            if fy < self.footer_height as usize {
                self.footer.get(fy * row_bytes..(fy + 1) * row_bytes)
            } else {
                None
            }
        }
    }

    /// Renders a live downsampled RGBA thumbnail preview fitting within `(max_w, max_h)`.
    #[must_use]
    pub fn render_thumbnail(&self, max_w: u32, max_h: u32) -> RgbaBuffer {
        let total_w = self.total_width().max(1);
        let total_h = self.total_height().max(1);
        let scale = (max_w as f32 / total_w as f32)
            .min(max_h as f32 / total_h as f32)
            .min(1.0);
        let dst_w = ((total_w as f32 * scale).round() as u32).clamp(1, max_w.max(1));
        let dst_h = ((total_h as f32 * scale).round() as u32).clamp(1, max_h.max(1));
        let mut dst = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
        let canonical_len = (self.body_height + self.footer_height) as usize;
        self.render_preview_into(
            &mut dst,
            dst_w as usize,
            0,
            0,
            dst_w as usize,
            dst_h as usize,
            0,
            canonical_len,
        );
        RgbaBuffer {
            width: dst_w,
            height: dst_h,
            pixels: dst,
        }
    }

    /// Downsamples a slice of the stitched image into RGBA `dst`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_preview_into(
        &self,
        dst: &mut [u8],
        dst_stride_px: usize,
        dst_x: usize,
        dst_y: usize,
        dst_w: usize,
        dst_h: usize,
        src_axis_start: usize,
        src_axis_len: usize,
    ) {
        let canonical_w = self.canonical_width as usize;
        let canonical_len = (self.body_height + self.footer_height) as usize;
        if canonical_w == 0 || canonical_len == 0 || dst_w == 0 || dst_h == 0 || src_axis_len == 0 {
            return;
        }
        let clamped_start = src_axis_start.min(canonical_len.saturating_sub(1));
        let clamped_len = src_axis_len.min(canonical_len - clamped_start).max(1);

        match self.direction {
            StitchDirection::Vertical => {
                for py in 0..dst_h {
                    let sy0 = clamped_start + (py * clamped_len) / dst_h;
                    let sy1 = (clamped_start + ((py + 1) * clamped_len) / dst_h).min(canonical_len);
                    let sy_mid = ((sy0 + sy1) / 2).min(canonical_len - 1);
                    let Some(row0) = self.row_slice(sy0) else {
                        continue;
                    };
                    let row1 = self.row_slice(sy_mid).unwrap_or(row0);
                    let dst_row_off = (dst_y + py) * dst_stride_px * 4;
                    for px in 0..dst_w {
                        let sx0 = (px * canonical_w) / dst_w;
                        let sx1 = (((px + 1) * canonical_w) / dst_w)
                            .saturating_sub(1)
                            .max(sx0)
                            .min(canonical_w - 1);
                        let a = sx0 * 4;
                        let b = sx1 * 4;
                        let out = dst_row_off + (dst_x + px) * 4;
                        if out + 4 <= dst.len() {
                            blend_quad_pixel(&mut dst[out..out + 4], row0, row1, a, b);
                        }
                    }
                }
            }
            StitchDirection::Horizontal => {
                for px in 0..dst_w {
                    let sx0 = clamped_start + (px * clamped_len) / dst_w;
                    let sx1 = (clamped_start + ((px + 1) * clamped_len) / dst_w).min(canonical_len);
                    let sx_mid = ((sx0 + sx1) / 2).min(canonical_len - 1);
                    let Some(col0) = self.row_slice(sx0) else {
                        continue;
                    };
                    let col1 = self.row_slice(sx_mid).unwrap_or(col0);
                    for py in 0..dst_h {
                        let sy0 = (py * canonical_w) / dst_h;
                        let sy1 = (((py + 1) * canonical_w) / dst_h)
                            .saturating_sub(1)
                            .max(sy0)
                            .min(canonical_w - 1);
                        let a = sy0 * 4;
                        let b = sy1 * 4;
                        let out = ((dst_y + py) * dst_stride_px + (dst_x + px)) * 4;
                        if out + 4 <= dst.len() {
                            blend_quad_pixel(&mut dst[out..out + 4], col0, col1, a, b);
                        }
                    }
                }
            }
        }
    }
}

#[inline]
fn blend_quad_pixel(dst: &mut [u8], r0: &[u8], r1: &[u8], a: usize, b: usize) {
    dst[0] = ((u16::from(r0[a]) + u16::from(r0[b]) + u16::from(r1[a]) + u16::from(r1[b])) / 4) as u8;
    dst[1] = ((u16::from(r0[a + 1]) + u16::from(r0[b + 1]) + u16::from(r1[a + 1]) + u16::from(r1[b + 1])) / 4) as u8;
    dst[2] = ((u16::from(r0[a + 2]) + u16::from(r0[b + 2]) + u16::from(r1[a + 2]) + u16::from(r1[b + 2])) / 4) as u8;
    dst[3] = 255;
}

fn transpose_rgba(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    const TILE: usize = 32;
    let mut dst = vec![0u8; w * h * 4];
    let (src_px, _) = src.as_chunks::<4>();
    let (dst_px, _) = dst.as_chunks_mut::<4>();
    for ty in (0..h).step_by(TILE) {
        let y_end = (ty + TILE).min(h);
        for tx in (0..w).step_by(TILE) {
            let x_end = (tx + TILE).min(w);
            for y in ty..y_end {
                let src_row = &src_px[y * w + tx..y * w + x_end];
                for (dx, &px) in src_row.iter().enumerate() {
                    let x = tx + dx;
                    dst_px[x * h + y] = px;
                }
            }
        }
    }
    dst
}

#[allow(clippy::too_many_arguments)]
fn choose_best_seam(
    prev: &[u8],
    curr: &[u8],
    w: usize,
    active_top: usize,
    overlap_end: usize,
    dy: usize,
    x0: usize,
    x1: usize,
) -> usize {
    let overlap_h = overlap_end - active_top;
    if overlap_h <= 4 {
        return active_top + overlap_h / 2;
    }

    let bottom_margin = (overlap_h / 3).min(24);
    let top_margin = (overlap_h / 4).min(12);
    let hi = overlap_end.saturating_sub(bottom_margin).max(active_top);
    let lo = (active_top + top_margin).min(hi).max(hi.saturating_sub(120));

    let last_valid = overlap_end - 1;
    let mut best_y = hi;
    let mut best_cost = f32::MAX;
    for y in lo..=hi {
        let y_prev = y.saturating_sub(1).max(active_top);
        let y_next = (y + 1).min(last_valid);
        let d0 = row_mean_diff(prev, curr, w, y_prev + dy, y_prev, x0, x1, 2);
        let d1 = row_mean_diff(prev, curr, w, y + dy, y, x0, x1, 2);
        let d2 = row_mean_diff(prev, curr, w, y_next + dy, y_next, x0, x1, 2);
        let local_diff = (d0 + d1 * 2.0 + d2) * 0.25;
        let activity = row_horizontal_activity(curr, w, y, x0, x1);
        let cost = local_diff * 8.0 + activity * 0.25;
        if cost < best_cost {
            best_cost = cost;
            best_y = y;
        }
    }
    best_y
}

fn row_horizontal_activity(buf: &[u8], w: usize, row: usize, x0: usize, x1: usize) -> f32 {
    if x1 <= x0 + 2 {
        return 0.0;
    }
    let off = row * w * 4;
    let mut sum = 0u64;
    let mut count = 0u64;
    let mut x = x0;
    while x + 2 < x1 {
        let p0 = off + x * 4;
        let p1 = off + (x + 2) * 4;
        sum += u64::from(buf[p0].abs_diff(buf[p1]));
        sum += u64::from(buf[p0 + 1].abs_diff(buf[p1 + 1]));
        sum += u64::from(buf[p0 + 2].abs_diff(buf[p1 + 2]));
        count += 3;
        x += 2;
    }
    if count == 0 {
        0.0
    } else {
        sum as f32 / count as f32
    }
}

#[allow(clippy::too_many_arguments)]
fn row_mean_diff(
    a: &[u8],
    b: &[u8],
    w: usize,
    row_a: usize,
    row_b: usize,
    x0: usize,
    x1: usize,
    step: usize,
) -> f32 {
    let off_a = row_a * w * 4;
    let off_b = row_b * w * 4;
    let mut sum = 0u64;
    let mut count = 0u64;
    let mut x = x0;
    while x < x1 {
        let pa = off_a + x * 4;
        let pb = off_b + x * 4;
        sum += u64::from(a[pa].abs_diff(b[pb]));
        sum += u64::from(a[pa + 1].abs_diff(b[pb + 1]));
        sum += u64::from(a[pa + 2].abs_diff(b[pb + 2]));
        count += 3;
        x += step;
    }
    if count == 0 {
        0.0
    } else {
        sum as f32 / count as f32
    }
}

fn detect_static_top(a: &[u8], b: &[u8], w: usize, max_rows: usize, x0: usize, x1: usize) -> usize {
    let mut top = 0;
    while top < max_rows && row_mean_diff(a, b, w, top, top, x0, x1, 2) < 0.25 {
        top += 1;
    }
    top
}

fn detect_static_bottom(
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    max_rows: usize,
    x0: usize,
    x1: usize,
) -> usize {
    let mut bottom = 0;
    while bottom < max_rows {
        let y = h - 1 - bottom;
        if row_mean_diff(a, b, w, y, y, x0, x1, 2) < 0.25 {
            bottom += 1;
        } else {
            break;
        }
    }
    bottom
}

#[allow(clippy::too_many_arguments)]
fn find_best_vertical_offset(
    prev: &[u8],
    curr: &[u8],
    w: usize,
    active_top: usize,
    active_bottom: usize,
    x0: usize,
    x1: usize,
    max_dy: usize,
) -> Option<usize> {
    let active_h = active_bottom - active_top;
    let strip_x_step = (x1 - x0).div_ceil(96).max(3);
    let (prev_strip, row_len) =
        extract_row_strip(prev, w, active_top, active_h, x0, x1, strip_x_step);
    let (curr_strip, _) = extract_row_strip(curr, w, active_top, active_h, x0, x1, strip_x_step);
    if row_len == 0 {
        return None;
    }

    let zero_shift_score = strip_overlap_score(&prev_strip, &curr_strip, row_len, 0, active_h, 48);
    if zero_shift_score < 0.12 {
        return None;
    }

    let mut best_dy = 0;
    let mut best_score = f32::MAX;
    let mut runner_up = f32::MAX;
    for dy in 1..=max_dy {
        let error = strip_overlap_score(&prev_strip, &curr_strip, row_len, dy, active_h - dy, 40);
        if error < best_score {
            runner_up = best_score;
            best_score = error;
            best_dy = dy;
        } else {
            runner_up = runner_up.min(error);
        }
    }

    if runner_up - best_score < (best_score * 0.15).max(0.04) {
        return None;
    }

    let score = |dy, x_step, rows| {
        overlap_score(
            prev,
            curr,
            w,
            active_top,
            dy,
            active_h - dy,
            x0,
            x1,
            x_step,
            rows,
        )
    };
    let verify_rows = active_h.min(180);
    let verified_score = score(best_dy, 2, verify_rows);
    let verified_zero = score(0, 2, verify_rows);
    if verified_score < 8.0 && verified_score * 1.45 + 0.08 < verified_zero {
        return Some(best_dy);
    }

    let overlap = active_h - best_dy;
    let core_overlap = overlap * 3 / 4;
    if core_overlap >= 24 {
        let core_rows = core_overlap.min(160);
        let core_score = overlap_score(
            prev,
            curr,
            w,
            active_top,
            best_dy,
            core_overlap,
            x0,
            x1,
            2,
            core_rows,
        );
        let core_zero = overlap_score(
            prev,
            curr,
            w,
            active_top,
            0,
            core_overlap,
            x0,
            x1,
            2,
            core_rows,
        );
        if core_score < 1.5 && core_score * 1.45 + 0.08 < core_zero {
            return Some(best_dy);
        }
    }
    None
}

fn extract_row_strip(
    buf: &[u8],
    w: usize,
    active_top: usize,
    active_h: usize,
    x0: usize,
    x1: usize,
    x_step: usize,
) -> (Vec<u8>, usize) {
    let cols = if x1 > x0 {
        (x1 - x0).div_ceil(x_step)
    } else {
        0
    };
    let row_len = cols * 3;
    let mut strip = Vec::with_capacity(active_h * row_len);
    for r in 0..active_h {
        let row_off = (active_top + r) * w * 4;
        let mut x = x0;
        while x < x1 {
            let p = row_off + x * 4;
            strip.push(buf[p]);
            strip.push(buf[p + 1]);
            strip.push(buf[p + 2]);
            x += x_step;
        }
    }
    (strip, row_len)
}

#[inline]
fn strip_overlap_score(
    prev_strip: &[u8],
    curr_strip: &[u8],
    row_len: usize,
    dy: usize,
    overlap: usize,
    sample_rows: usize,
) -> f32 {
    if overlap == 0 || row_len == 0 {
        return f32::MAX;
    }
    let stride = (overlap / sample_rows).max(1);
    let mut sum = 0u64;
    let mut rows_checked = 0u64;
    let mut r = 0;
    while r < overlap {
        let a_off = (dy + r) * row_len;
        let b_off = r * row_len;
        let a_row = &prev_strip[a_off..a_off + row_len];
        let b_row = &curr_strip[b_off..b_off + row_len];
        let mut row_sum = 0u32;
        for (&pa, &pb) in a_row.iter().zip(b_row.iter()) {
            row_sum += u32::from(pa.abs_diff(pb));
        }
        sum += u64::from(row_sum);
        rows_checked += 1;
        r += stride;
    }
    if rows_checked == 0 {
        f32::MAX
    } else {
        sum as f32 / (rows_checked * row_len as u64) as f32
    }
}

#[allow(clippy::too_many_arguments)]
fn overlap_score(
    prev: &[u8],
    curr: &[u8],
    w: usize,
    active_top: usize,
    dy: usize,
    overlap: usize,
    x0: usize,
    x1: usize,
    x_step: usize,
    sample_rows: usize,
) -> f32 {
    let stride = (overlap / sample_rows).max(1);
    let mut sum = 0.0f32;
    let mut count = 0u32;
    let mut r = 0;
    while r < overlap {
        sum += row_mean_diff(
            prev,
            curr,
            w,
            active_top + dy + r,
            active_top + r,
            x0,
            x1,
            x_step,
        );
        count += 1;
        r += stride;
    }
    if count == 0 {
        f32::MAX
    } else {
        sum / count as f32
    }
}
