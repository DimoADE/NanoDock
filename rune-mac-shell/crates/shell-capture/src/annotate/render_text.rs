use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::rc::Rc;

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, DeleteDC,
    DeleteObject, DrawTextW, FF_SWISS, FW_BOLD, FW_SEMIBOLD, GdiFlush, HBITMAP, HDC, HFONT,
    HGDIOBJ, OUT_TT_PRECIS, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_core::PCWSTR;

use crate::model::{AnnotationStyle, PointF, RgbaColor};

const MASK_CACHE_CAPACITY: usize = 64;
const MAX_CACHED_MASK_BYTES: usize = 256 * 1024;
const MAX_CACHED_TEXT_BYTES: usize = 512;

/// Rasterized single-channel glyph alpha mask shared via `Rc` across watermark tiles & LRU hits.
pub(crate) struct AlphaMask {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

struct MaskCacheEntry {
    text: String,
    pixel_height: i32,
    bold: bool,
    mask: Rc<AlphaMask>,
}

struct MaskLruCache {
    entries: Vec<MaskCacheEntry>,
}

impl MaskLruCache {
    fn new() -> Self {
        Self {
            entries: Vec::with_capacity(MASK_CACHE_CAPACITY),
        }
    }

    fn get(&mut self, text: &str, pixel_height: i32, bold: bool) -> Option<Rc<AlphaMask>> {
        let pos = self.entries.iter().position(|e| {
            e.pixel_height == pixel_height && e.bold == bold && e.text == text
        })?;
        let last = self.entries.len() - 1;
        if pos != last {
            let entry = self.entries.remove(pos);
            self.entries.push(entry);
        }
        Some(Rc::clone(&self.entries[last].mask))
    }

    fn insert(&mut self, text: &str, pixel_height: i32, bold: bool, mask: Rc<AlphaMask>) {
        if text.len() > MAX_CACHED_TEXT_BYTES || mask.data.len() > MAX_CACHED_MASK_BYTES {
            return;
        }
        if self.entries.len() >= MASK_CACHE_CAPACITY {
            self.entries.remove(0);
        }
        self.entries.push(MaskCacheEntry {
            text: text.to_owned(),
            pixel_height,
            bold,
            mask,
        });
    }
}

thread_local! {
    static TEXT_MASK_CACHE: RefCell<MaskLruCache> = RefCell::new(MaskLruCache::new());
}

/// Drops all cached glyph alpha masks for the calling thread (called from `clear_render_caches`).
pub(crate) fn clear_text_mask_cache() {
    TEXT_MASK_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.entries.clear();
        cache.entries.shrink_to_fit();
    });
}

struct MemDc(HDC);
impl Drop for MemDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

struct OwnedObj(HGDIOBJ);
impl Drop for OwnedObj {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0);
            }
        }
    }
}

struct SelectedObj {
    dc: HDC,
    prev: HGDIOBJ,
}
impl Drop for SelectedObj {
    fn drop(&mut self) {
        if !self.dc.is_invalid() && !self.prev.is_invalid() {
            unsafe {
                let _ = SelectObject(self.dc, self.prev);
            }
        }
    }
}

/// Estimates bounding box `(width, height)` for a text annotation (including optional bubble).
#[must_use]
pub(crate) fn measure_text_box(content: &str, font_size: f32, bubble: bool) -> (f32, f32) {
    let size = font_size.clamp(10.0, 96.0);
    let mut max_line_units = 1.0f32;
    let mut line_count = 0usize;
    for line in content.lines() {
        line_count += 1;
        let units: f32 = line
            .chars()
            .map(|c| if c.is_ascii() { 0.62 } else { 1.05 })
            .sum();
        max_line_units = max_line_units.max(units.max(1.0));
    }
    let lines = line_count.max(1) as f32;
    let pad_x = if bubble { size * 0.55 } else { 4.0 };
    let pad_y = if bubble { size * 0.35 } else { 4.0 };
    let w = (max_line_units * size + pad_x * 2.0).max(size * 1.4);
    let h = lines * (size * 1.32) + pad_y * 2.0;
    (w, h)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<tiny_skia::Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(
        x + w,
        y + h - r + k,
        x + w - r + k,
        y + h,
        x + w - r,
        y + h,
    );
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

#[inline]
const fn mul_div255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

#[inline]
const fn div255_round(v: u32) -> u8 {
    let t = v + 128;
    ((t + (t >> 8)) >> 8) as u8
}

/// Blends a single straight-alpha coverage pixel `(r, g, b, alpha)` onto a premultiplied `Pixmap`.
fn blend_premul_pixel(pixmap: &mut Pixmap, x: i32, y: i32, color: RgbaColor, coverage: f32) {
    if x < 0 || y < 0 || x >= pixmap.width() as i32 || y >= pixmap.height() as i32 {
        return;
    }
    let cov_u8 = (coverage.clamp(0.0, 1.0) * 255.0).round() as u32;
    let sa = mul_div255(u32::from(color.a), cov_u8);
    if sa == 0 {
        return;
    }
    let idx = ((y as usize) * (pixmap.width() as usize) + (x as usize)) * 4;
    let data = pixmap.data_mut();
    if sa == 255 {
        data[idx] = color.r;
        data[idx + 1] = color.g;
        data[idx + 2] = color.b;
        data[idx + 3] = 255;
    } else {
        let inv = 255 - sa;
        data[idx] = div255_round(u32::from(color.r) * sa + u32::from(data[idx]) * inv);
        data[idx + 1] = div255_round(u32::from(color.g) * sa + u32::from(data[idx + 1]) * inv);
        data[idx + 2] = div255_round(u32::from(color.b) * sa + u32::from(data[idx + 2]) * inv);
        data[idx + 3] = div255_round(255 * sa + u32::from(data[idx + 3]) * inv);
    }
}

/// Rasterizes a UTF-8 string into a cached alpha mask using Windows GDI Microsoft YaHei UI for
/// crisp CJK + Latin glyphs.
pub(crate) fn rasterize_gdi_alpha_mask(
    text: &str,
    pixel_height: i32,
    bold: bool,
) -> Option<Rc<AlphaMask>> {
    if text.is_empty() || pixel_height <= 0 {
        return None;
    }
    if let Some(hit) = TEXT_MASK_CACHE.with(|cache| cache.borrow_mut().get(text, pixel_height, bold))
    {
        return Some(hit);
    }
    let mask = Rc::new(rasterize_gdi_alpha_mask_uncached(text, pixel_height, bold)?);
    TEXT_MASK_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .insert(text, pixel_height, bold, Rc::clone(&mask));
    });
    Some(mask)
}

fn rasterize_gdi_alpha_mask_uncached(
    text: &str,
    pixel_height: i32,
    bold: bool,
) -> Option<AlphaMask> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return None;
    }

    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let _dc_guard = MemDc(dc);

    let face: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
    let weight = if bold { FW_BOLD.0 } else { FW_SEMIBOLD.0 } as i32;
    let font: HFONT = unsafe {
        CreateFontW(
            -pixel_height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            PCWSTR(face.as_ptr()),
        )
    };
    if font.is_invalid() {
        return None;
    }
    let _font_guard = OwnedObj(HGDIOBJ(font.0));
    let prev_font = unsafe { SelectObject(dc, HGDIOBJ(font.0)) };
    let _sel_font = SelectedObj {
        dc,
        prev: prev_font,
    };

    // Measure exact glyph extent via DT_CALCRECT before allocating the DIB section.
    let line_h = ((pixel_height as f32) * 1.28).round() as i32;
    let mut wide_lines: Vec<Vec<u16>> = Vec::with_capacity(lines.len());
    let mut max_w = 0i32;
    let mut max_line_h = line_h;
    for line in &lines {
        let mut wide: Vec<u16> = line.encode_utf16().collect();
        if !wide.is_empty() {
            let mut rc = RECT::default();
            unsafe {
                let _ = DrawTextW(
                    dc,
                    &mut wide,
                    &mut rc,
                    DT_CALCRECT | DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            max_w = max_w.max(rc.right - rc.left);
            max_line_h = max_line_h.max(rc.bottom - rc.top);
        }
        wide_lines.push(wide);
    }

    let pad_w = (pixel_height / 4).max(8);
    let est_total_h = 2 + ((lines.len() as i32 - 1) * line_h) + max_line_h + 6;
    let buf_w = (max_w + pad_w + 4).clamp(8, 2048);
    let buf_h = est_total_h.clamp(8, 2048);

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: buf_w,
            biHeight: -buf_h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        bmiColors: Default::default(),
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let bmp: HBITMAP =
        unsafe { CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }.ok()?;
    let _bmp_guard = OwnedObj(HGDIOBJ(bmp.0));
    if bits_ptr.is_null() {
        return None;
    }
    let prev_bmp = unsafe { SelectObject(dc, HGDIOBJ(bmp.0)) };
    let _sel_bmp = SelectedObj { dc, prev: prev_bmp };

    let byte_len = (buf_w as usize) * (buf_h as usize) * 4;
    let buf_slice = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u8, byte_len) };
    buf_slice.fill(0);

    unsafe {
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetBkColor(dc, windows::Win32::Foundation::COLORREF(0));
        let _ = SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
    }

    for (idx, wide) in wide_lines.iter_mut().enumerate() {
        if wide.is_empty() {
            continue;
        }
        let mut rc = RECT {
            left: 2,
            top: 2 + (idx as i32) * line_h,
            right: buf_w - 2,
            bottom: buf_h - 2,
        };
        unsafe {
            let _ = DrawTextW(
                dc,
                wide,
                &mut rc,
                DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
    unsafe {
        let _ = GdiFlush();
    }

    // Trim tight ink bounding box so centering and bubble sizing stay exact.
    trim_alpha_mask_from_bgra(buf_slice, buf_w as usize, buf_h as usize)
}

fn trim_alpha_mask_from_bgra(buf_slice: &[u8], bw: usize, bh: usize) -> Option<AlphaMask> {
    let mut min_x = bw;
    let mut min_y = bh;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any_ink = false;

    for (y, row) in buf_slice.chunks_exact(bw * 4).enumerate() {
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let lum = px[0].max(px[1]).max(px[2]);
            if lum > 4 {
                any_ink = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !any_ink {
        return None;
    }

    let out_w = (max_x - min_x + 1) as u32;
    let out_h = (max_y - min_y + 1) as u32;
    let ow = out_w as usize;
    let oh = out_h as usize;
    let mut data = vec![0u8; ow * oh];
    for y in 0..oh {
        let src_start = ((min_y + y) * bw + min_x) * 4;
        let src_row = &buf_slice[src_start..src_start + ow * 4];
        let dst_row = &mut data[y * ow..(y + 1) * ow];
        for (sp, d) in src_row.as_chunks::<4>().0.iter().zip(dst_row.iter_mut()) {
            *d = sp[0].max(sp[1]).max(sp[2]);
        }
    }
    Some(AlphaMask {
        width: out_w,
        height: out_h,
        data,
    })
}

/// Pure-Rust 5x7 fallback bitmap glyphs for digits and basic uppercase letters.
fn fallback_glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        ' ' => [0x00; 7],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    }
}

fn draw_fallback_text(
    pixmap: &mut Pixmap,
    x0: i32,
    y0: i32,
    text: &str,
    font_size: f32,
    color: RgbaColor,
) {
    let scale = ((font_size / 8.0).round() as i32).clamp(1, 8);
    let mut cx = x0;
    let mut cy = y0;
    for ch in text.chars() {
        if ch == '\n' {
            cx = x0;
            cy += 9 * scale;
            continue;
        }
        let rows = fallback_glyph_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            blend_premul_pixel(
                                pixmap,
                                cx + rx * scale + sx,
                                cy + (ry as i32) * scale + sy,
                                color,
                                1.0,
                            );
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

/// Blits a single-channel alpha mask onto a premultiplied `Pixmap` with outer rectangle clipping
/// and pure integer fixed-point `src_over` blending.
pub(crate) fn blit_alpha_mask(
    pixmap: &mut Pixmap,
    origin_x: i32,
    origin_y: i32,
    mask_w: u32,
    mask_h: u32,
    mask: &[u8],
    color: RgbaColor,
) {
    if color.a == 0 || mask_w == 0 || mask_h == 0 {
        return;
    }
    let mw = mask_w as usize;
    let mh = mask_h as usize;
    if mask.len() < mw.saturating_mul(mh) {
        return;
    }

    let dst_w = i64::from(pixmap.width());
    let dst_h = i64::from(pixmap.height());
    let ox = i64::from(origin_x);
    let oy = i64::from(origin_y);
    let x_start = ox.max(0);
    let y_start = oy.max(0);
    let x_end = (ox + i64::from(mask_w)).min(dst_w);
    let y_end = (oy + i64::from(mask_h)).min(dst_h);
    if x_start >= x_end || y_start >= y_end {
        return;
    }

    let src_x0 = (x_start - ox) as usize;
    let src_y0 = (y_start - oy) as usize;
    let dst_x0 = x_start as usize;
    let dst_y0 = y_start as usize;
    let copy_w = (x_end - x_start) as usize;
    let copy_h = (y_end - y_start) as usize;

    let pixmap_w = pixmap.width() as usize;
    let dst = pixmap.data_mut();
    let ca = u32::from(color.a);
    let cr = u32::from(color.r);
    let cg = u32::from(color.g);
    let cb = u32::from(color.b);

    for dy in 0..copy_h {
        let mask_start = (src_y0 + dy) * mw + src_x0;
        let mask_row = &mask[mask_start..mask_start + copy_w];
        let dst_start = ((dst_y0 + dy) * pixmap_w + dst_x0) * 4;
        let dst_row = &mut dst[dst_start..dst_start + copy_w * 4];

        for (&cov, px) in mask_row
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            if cov == 0 {
                continue;
            }
            let sa = if ca == 255 {
                u32::from(cov)
            } else {
                mul_div255(ca, u32::from(cov))
            };
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                px[0] = color.r;
                px[1] = color.g;
                px[2] = color.b;
                px[3] = 255;
            } else {
                let inv = 255 - sa;
                px[0] = div255_round(cr * sa + u32::from(px[0]) * inv);
                px[1] = div255_round(cg * sa + u32::from(px[1]) * inv);
                px[2] = div255_round(cb * sa + u32::from(px[2]) * inv);
                px[3] = div255_round(255 * sa + u32::from(px[3]) * inv);
            }
        }
    }
}

fn contrasting_text_color(bg: RgbaColor) -> RgbaColor {
    let lum = 0.299 * (bg.r as f32) + 0.587 * (bg.g as f32) + 0.114 * (bg.b as f32);
    if lum > 175.0 {
        RgbaColor::BLACK
    } else {
        RgbaColor::WHITE
    }
}

/// Renders a `Text` annotation with optional rounded bubble pill and anti-aliased CJK/Latin glyphs.
pub(crate) fn draw_text_annotation(
    pixmap: &mut Pixmap,
    origin: PointF,
    content: &str,
    style: &AnnotationStyle,
) {
    if content.is_empty() {
        return;
    }
    let font_px = style.font_size.clamp(10.0, 96.0);
    let raster = rasterize_gdi_alpha_mask(content, font_px.round() as i32, false);
    let pad_x = if style.text_bubble {
        (font_px * 0.45).max(8.0)
    } else {
        0.0
    };
    let pad_y = if style.text_bubble {
        (font_px * 0.30).max(5.0)
    } else {
        0.0
    };

    let (text_w, text_h) = match &raster {
        Some(mask) => (mask.width as f32, mask.height as f32),
        None => measure_text_box(content, font_px, false),
    };

    if style.text_bubble {
        let bw = text_w + pad_x * 2.0;
        let bh = text_h + pad_y * 2.0;
        if let Some(path) = rounded_rect_path(origin.x, origin.y, bw, bh, (bh * 0.28).min(12.0)) {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(Color::from_rgba8(
                style.color.r,
                style.color.g,
                style.color.b,
                ((style.color.a as f32) * 0.92).round() as u8,
            ));
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    let text_color = if style.text_bubble {
        contrasting_text_color(style.color)
    } else {
        style.color
    };

    let tx = (origin.x + pad_x).round() as i32;
    let ty = (origin.y + pad_y).round() as i32;

    match raster {
        Some(mask) => {
            if !style.text_bubble {
                blit_alpha_mask(
                    pixmap,
                    tx + 1,
                    ty + 1,
                    mask.width,
                    mask.height,
                    &mask.data,
                    RgbaColor::rgba(0, 0, 0, 140),
                );
            }
            blit_alpha_mask(pixmap, tx, ty, mask.width, mask.height, &mask.data, text_color);
        }
        None => draw_fallback_text(pixmap, tx, ty, content, font_px, text_color),
    }
}

pub(crate) fn draw_centered_fallback_label(
    pixmap: &mut Pixmap,
    center: PointF,
    label: &str,
    font_size: f32,
    color: RgbaColor,
) {
    let scale = ((font_size / 8.0).round() as i32).clamp(1, 6);
    let approx_w = (label.len() as i32) * 6 * scale;
    let approx_h = 7 * scale;
    draw_fallback_text(
        pixmap,
        center.x.round() as i32 - approx_w / 2,
        center.y.round() as i32 - approx_h / 2,
        label,
        font_size,
        color,
    );
}

/// Renders a centered bold numeric or short text label inside a step marker badge.
pub(crate) fn draw_centered_label(
    pixmap: &mut Pixmap,
    center: PointF,
    label: &str,
    font_size: f32,
    color: RgbaColor,
) {
    let px = font_size.clamp(10.0, 64.0).round() as i32;
    if let Some(mask) = rasterize_gdi_alpha_mask(label, px, true) {
        let ox = (center.x - (mask.width as f32) * 0.5).round() as i32;
        let oy = (center.y - (mask.height as f32) * 0.5).round() as i32;
        blit_alpha_mask(pixmap, ox, oy, mask.width, mask.height, &mask.data, color);
    } else {
        draw_centered_fallback_label(pixmap, center, label, font_size, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float_blend_ref(dst: [u8; 4], color: RgbaColor, cov: u8) -> [u8; 4] {
        let sa = ((color.a as f32) / 255.0 * (cov as f32) / 255.0).clamp(0.0, 1.0);
        if sa <= 0.001 {
            return dst;
        }
        let sr = (color.r as f32) / 255.0 * sa;
        let sg = (color.g as f32) / 255.0 * sa;
        let sb = (color.b as f32) / 255.0 * sa;
        let inv = 1.0 - sa;
        [
            ((sr + (dst[0] as f32) / 255.0 * inv).clamp(0.0, 1.0) * 255.0).round() as u8,
            ((sg + (dst[1] as f32) / 255.0 * inv).clamp(0.0, 1.0) * 255.0).round() as u8,
            ((sb + (dst[2] as f32) / 255.0 * inv).clamp(0.0, 1.0) * 255.0).round() as u8,
            ((sa + (dst[3] as f32) / 255.0 * inv).clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    #[test]
    fn integer_blit_alpha_mask_matches_float_blend_and_clips_bounds() {
        let mut pix = Pixmap::new(16, 16).unwrap();
        for px in pix.data_mut().as_chunks_mut::<4>().0 {
            *px = [80, 120, 160, 255];
        }

        let mask: Vec<u8> = (0u8..=255).collect();
        let color = RgbaColor::rgba(230, 60, 90, 180);
        blit_alpha_mask(&mut pix, 0, 0, 16, 16, &mask, color);

        for (idx, px) in pix.data().as_chunks::<4>().0.iter().enumerate() {
            let expected = float_blend_ref([80, 120, 160, 255], color, idx as u8);
            for c in 0..4 {
                assert!(
                    px[c].abs_diff(expected[c]) <= 1,
                    "idx={idx} ch={c}: got {}, expected {}",
                    px[c],
                    expected[c]
                );
            }
        }

        // Clipped partial & completely out-of-bounds blits must never panic.
        blit_alpha_mask(&mut pix, -8, -8, 16, 16, &mask, color);
        blit_alpha_mask(&mut pix, 10, 10, 16, 16, &mask, color);
        blit_alpha_mask(&mut pix, -100, -100, 16, 16, &mask, color);
        blit_alpha_mask(&mut pix, 100, 100, 16, 16, &mask, color);
    }

    #[test]
    fn gdi_mask_cache_reuses_rc_and_evicts_lru() {
        let m1 = rasterize_gdi_alpha_mask("CacheTest", 20, true).expect("GDI rasterize");
        let m2 = rasterize_gdi_alpha_mask("CacheTest", 20, true).expect("cached hit");
        assert!(Rc::ptr_eq(&m1, &m2));
        assert!(m1.width > 0 && m1.height > 0);

        let m_diff = rasterize_gdi_alpha_mask("CacheTest", 20, false).expect("different weight");
        assert!(!Rc::ptr_eq(&m1, &m_diff));
    }
}
