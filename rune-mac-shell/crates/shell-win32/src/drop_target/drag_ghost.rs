//! Compact High-DPI filename pill bitmap renderer for Windows OLE outbound drag ghosts
//! (`IDragSourceHelper` / `SHDRAGIMAGE`).

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP,
    DeleteDC, DeleteObject, DrawTextW, FF_SWISS, FW_BOLD, FW_MEDIUM, GdiFlush, HBITMAP, HDC, HFONT,
    HGDIOBJ, OUT_TT_PRECIS, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::core::PCWSTR;

/// Straight-alpha sRGB RGBA8 bitmap and logical metrics for a compact drag-out pill.
#[derive(Clone, Debug, PartialEq)]
pub struct DragGhostBitmap {
    pub width_px: u32,
    pub height_px: u32,
    pub width_dip: f32,
    pub height_dip: f32,
    pub hotspot_dip: (f32, f32),
    pub rgba: Vec<u8>,
}

const PILL_HEIGHT_DIP: f32 = 30.0;
const PILL_MIN_WIDTH_DIP: f32 = 84.0;
const PILL_MAX_WIDTH_DIP: f32 = 240.0;
const PILL_PAD_X_DIP: f32 = 10.0;
const PILL_GAP_DIP: f32 = 6.0;
const ICON_SIZE_DIP: f32 = 14.0;
const BADGE_HEIGHT_DIP: f32 = 18.0;
const BADGE_MIN_WIDTH_DIP: f32 = 18.0;
const BADGE_PAD_X_DIP: f32 = 5.0;

struct OwnedMemDc(HDC);
impl Drop for OwnedMemDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was created by `CreateCompatibleDC`.
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

struct OwnedGdiObj(HGDIOBJ);
impl Drop for OwnedGdiObj {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is an owned GDI object not currently selected into any DC.
            unsafe {
                let _ = DeleteObject(self.0);
            }
        }
    }
}

struct SelectedGdiObj {
    dc: HDC,
    prev: HGDIOBJ,
}
impl Drop for SelectedGdiObj {
    fn drop(&mut self) {
        if !self.dc.is_invalid() && !self.prev.is_invalid() {
            // SAFETY: Restores the original GDI object before destroying the selected one.
            unsafe {
                let _ = SelectObject(self.dc, self.prev);
            }
        }
    }
}

struct TextAlphaMask {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

/// Renders a compact, anti-aliased rounded pill containing only the item icon, truncated filename,
/// and optional multi-selection count badge for native Windows drag-out ghost feedback.
pub fn render_compact_drag_ghost_pill(
    label: &str,
    count: usize,
    is_dir: bool,
    dark: bool,
    scale: f32,
) -> Option<DragGhostBitmap> {
    let clean_label = label.trim();
    let display_label = if clean_label.is_empty() {
        "Item"
    } else {
        clean_label
    };
    let s = if scale.is_finite() {
        scale.clamp(1.0, 3.0)
    } else {
        1.0
    };

    let font_px = (12.5 * s).round().clamp(11.0, 40.0) as i32;
    let badge_font_px = (10.5 * s).round().clamp(9.0, 32.0) as i32;

    let badge_text = (count > 1).then(|| count.to_string());
    let badge_mask = badge_text
        .as_deref()
        .and_then(|txt| rasterize_gdi_text_mask(txt, badge_font_px, true, None));
    let badge_w_dip = badge_mask.as_ref().map_or(0.0, |m| {
        ((m.width as f32 / s) + BADGE_PAD_X_DIP * 2.0).max(BADGE_MIN_WIDTH_DIP)
    });

    let fixed_chrome_w_dip = PILL_PAD_X_DIP * 2.0
        + ICON_SIZE_DIP
        + PILL_GAP_DIP
        + if badge_mask.is_some() {
            PILL_GAP_DIP + badge_w_dip
        } else {
            0.0
        };
    let max_text_w_dip = (PILL_MAX_WIDTH_DIP - fixed_chrome_w_dip).max(36.0);
    let max_text_w_px = (max_text_w_dip * s).round().max(24.0) as i32;

    let text_mask = rasterize_gdi_text_mask(display_label, font_px, false, Some(max_text_w_px));
    let text_w_dip = text_mask
        .as_ref()
        .map_or(48.0, |m| (m.width as f32 / s).min(max_text_w_dip));

    let width_dip = (fixed_chrome_w_dip + text_w_dip).clamp(PILL_MIN_WIDTH_DIP, PILL_MAX_WIDTH_DIP);
    let height_dip = PILL_HEIGHT_DIP;
    let width_px = (width_dip * s).round().max(16.0) as u32;
    let height_px = (height_dip * s).round().max(16.0) as u32;

    let mut rgba = vec![0u8; (width_px as usize) * (height_px as usize) * 4];

    let bg = if dark {
        [38u8, 40, 48, 240]
    } else {
        [250u8, 251, 254, 244]
    };
    let border = if dark {
        [64u8, 156, 255, 165]
    } else {
        [0u8, 122, 255, 130]
    };
    let text_rgb = if dark { [244u8, 246, 250] } else { [24u8, 26, 32] };
    let icon_rgb = if is_dir {
        if dark { [74u8, 174, 255] } else { [28u8, 146, 244] }
    } else if dark {
        [148u8, 163, 184]
    } else {
        [71u8, 85, 105]
    };
    let badge_bg = if dark {
        [10u8, 132, 255, 245]
    } else {
        [0u8, 122, 255, 242]
    };

    draw_rounded_pill_shell(
        &mut rgba,
        width_px,
        height_px,
        height_px as f32 * 0.5,
        (1.0 * s).max(1.0),
        bg,
        border,
    );

    let icon_x = (PILL_PAD_X_DIP * s).round() as i32;
    let icon_sz = (ICON_SIZE_DIP * s).round() as i32;
    let icon_y = ((height_px as i32) - icon_sz) / 2;
    if is_dir {
        draw_folder_glyph(&mut rgba, width_px, height_px, icon_x, icon_y, icon_sz, icon_rgb);
    } else {
        draw_document_glyph(&mut rgba, width_px, height_px, icon_x, icon_y, icon_sz, icon_rgb);
    }

    if let Some(mask) = &text_mask {
        let tx = ((PILL_PAD_X_DIP + ICON_SIZE_DIP + PILL_GAP_DIP) * s).round() as i32;
        let ty = ((height_px as i32) - (mask.height as i32)) / 2;
        blit_alpha_mask(&mut rgba, width_px, height_px, mask, tx, ty, text_rgb);
    }

    if let Some(bmask) = &badge_mask {
        let bw_px = (badge_w_dip * s).round().max(12.0);
        let bh_px = (BADGE_HEIGHT_DIP * s).round().max(12.0);
        let bx = (width_px as f32) - (PILL_PAD_X_DIP * s) - bw_px;
        let by = ((height_px as f32) - bh_px) * 0.5;
        fill_rounded_rect(&mut rgba, width_px, height_px, bx, by, bw_px, bh_px, bh_px * 0.5, badge_bg);
        let btx = (bx + (bw_px - bmask.width as f32) * 0.5).round() as i32;
        let bty = (by + (bh_px - bmask.height as f32) * 0.5).round() as i32;
        blit_alpha_mask(&mut rgba, width_px, height_px, bmask, btx, bty, [255, 255, 255]);
    }

    Some(DragGhostBitmap {
        width_px,
        height_px,
        width_dip,
        height_dip,
        hotspot_dip: (20.0, height_dip * 0.5),
        rgba,
    })
}

fn rasterize_gdi_text_mask(
    text: &str,
    pixel_height: i32,
    bold: bool,
    max_width_px: Option<i32>,
) -> Option<TextAlphaMask> {
    if text.is_empty() || pixel_height <= 0 {
        return None;
    }
    // SAFETY: `CreateCompatibleDC(None)` allocates a memory DC compatible with the screen; freed by `OwnedMemDc`.
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let _dc_guard = OwnedMemDc(dc);

    let face: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
    let weight = if bold { FW_BOLD.0 } else { FW_MEDIUM.0 } as i32;
    // SAFETY: `face` is NUL-terminated UTF-16; returned `HFONT` is owned by `_font_guard`.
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
    let _font_guard = OwnedGdiObj(HGDIOBJ(font.0));
    let prev_font = unsafe { SelectObject(dc, HGDIOBJ(font.0)) };
    let _sel_font = SelectedGdiObj { dc, prev: prev_font };

    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut calc_rc = RECT::default();
    // SAFETY: Valid DC, writable UTF-16 slice, and `RECT` for measurement.
    unsafe {
        let _ = DrawTextW(
            dc,
            &mut wide,
            &mut calc_rc,
            DT_CALCRECT | DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    let measured_w = (calc_rc.right - calc_rc.left).max(1);
    let measured_h = (calc_rc.bottom - calc_rc.top).max(pixel_height);
    let target_w = max_width_px.map_or(measured_w, |cap| measured_w.min(cap)).clamp(1, 1024);
    let buf_w = target_w + 4;
    let buf_h = (measured_h + 4).clamp(4, 256);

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
    // SAFETY: Allocates a 32bpp top-down DIB section; owned by `_bmp_guard`.
    let bmp: HBITMAP =
        unsafe { CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }.ok()?;
    let _bmp_guard = OwnedGdiObj(HGDIOBJ(bmp.0));
    if bits_ptr.is_null() {
        return None;
    }
    let prev_bmp = unsafe { SelectObject(dc, HGDIOBJ(bmp.0)) };
    let _sel_bmp = SelectedGdiObj { dc, prev: prev_bmp };

    let byte_len = (buf_w as usize) * (buf_h as usize) * 4;
    // SAFETY: `CreateDIBSection` guarantees `buf_w * buf_h * 4` writable bytes at `bits_ptr`.
    let slice = unsafe { std::slice::from_raw_parts_mut(bits_ptr.cast::<u8>(), byte_len) };
    slice.fill(0);

    let mut draw_rc = RECT {
        left: 2,
        top: 2,
        right: buf_w - 2,
        bottom: buf_h - 2,
    };
    let flags = DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
    // SAFETY: Draws white anti-aliased text onto black DIB background, then flushes GDI batch.
    unsafe {
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetBkColor(dc, windows::Win32::Foundation::COLORREF(0));
        let _ = SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
        let _ = DrawTextW(dc, &mut wide, &mut draw_rc, flags);
        let _ = GdiFlush();
    }

    let bw = buf_w as usize;
    let bh = buf_h as usize;
    let mut min_x = bw;
    let mut min_y = bh;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    for y in 0..bh {
        for x in 0..bw {
            let idx = (y * bw + x) * 4;
            let cov = slice[idx].max(slice[idx + 1]).max(slice[idx + 2]);
            if cov > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        return None;
    }

    let out_w = (max_x - min_x + 1) as u32;
    let out_h = (max_y - min_y + 1) as u32;
    let mut alpha = Vec::with_capacity((out_w * out_h) as usize);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let idx = (y * bw + x) * 4;
            let cov = ((u16::from(slice[idx]) + u16::from(slice[idx + 1]) + u16::from(slice[idx + 2]))
                / 3) as u8;
            alpha.push(cov);
        }
    }
    Some(TextAlphaMask {
        width: out_w,
        height: out_h,
        alpha,
    })
}

fn sdf_rounded_box(px: f32, py: f32, cx: f32, cy: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let r = radius.min(half_w).min(half_h).max(0.0);
    let qx = (px - cx).abs() - (half_w - r);
    let qy = (py - cy).abs() - (half_h - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn blend_pixel_straight(dst: &mut [u8], src: [u8; 4]) {
    let sa = f32::from(src[3]) / 255.0;
    if sa <= 0.0 {
        return;
    }
    let da = f32::from(dst[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-5 {
        dst.copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    for c in 0..3 {
        let out_c = (f32::from(src[c]) * sa + f32::from(dst[c]) * da * (1.0 - sa)) / out_a;
        dst[c] = out_c.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn draw_rounded_pill_shell(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    radius: f32,
    border_w: f32,
    fill: [u8; 4],
    border: [u8; 4],
) {
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let hw = (w as f32 * 0.5 - 0.5).max(1.0);
    let hh = (h as f32 * 0.5 - 0.5).max(1.0);
    for y in 0..h {
        for x in 0..w {
            let d = sdf_rounded_box(x as f32 + 0.5, y as f32 + 0.5, cx, cy, hw, hh, radius);
            let outer_cov = (0.5 - d).clamp(0.0, 1.0);
            if outer_cov <= 0.0 {
                continue;
            }
            let idx = ((y * w + x) * 4) as usize;
            let fill_a = (f32::from(fill[3]) * outer_cov).round() as u8;
            blend_pixel_straight(&mut rgba[idx..idx + 4], [fill[0], fill[1], fill[2], fill_a]);

            let inner_cov = (0.5 - (d + border_w)).clamp(0.0, 1.0);
            let ring_cov = (outer_cov - inner_cov).clamp(0.0, 1.0);
            if ring_cov > 0.0 {
                let b_a = (f32::from(border[3]) * ring_cov).round() as u8;
                blend_pixel_straight(
                    &mut rgba[idx..idx + 4],
                    [border[0], border[1], border[2], b_a],
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded_rect(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    x0: f32,
    y0: f32,
    rw: f32,
    rh: f32,
    radius: f32,
    color: [u8; 4],
) {
    let min_x = (x0.floor() as i32 - 1).max(0) as u32;
    let min_y = (y0.floor() as i32 - 1).max(0) as u32;
    let max_x = ((x0 + rw).ceil() as i32 + 1).min(w as i32) as u32;
    let max_y = ((y0 + rh).ceil() as i32 + 1).min(h as i32) as u32;
    let cx = x0 + rw * 0.5;
    let cy = y0 + rh * 0.5;
    let hw = (rw * 0.5).max(0.5);
    let hh = (rh * 0.5).max(0.5);
    for y in min_y..max_y {
        for x in min_x..max_x {
            let d = sdf_rounded_box(x as f32 + 0.5, y as f32 + 0.5, cx, cy, hw, hh, radius);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let idx = ((y * w + x) * 4) as usize;
            let a = (f32::from(color[3]) * cov).round() as u8;
            blend_pixel_straight(&mut rgba[idx..idx + 4], [color[0], color[1], color[2], a]);
        }
    }
}

fn draw_folder_glyph(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    x: i32,
    y: i32,
    sz: i32,
    rgb: [u8; 3],
) {
    let s = sz as f32;
    let fx = x as f32;
    let fy = y as f32;
    let tab_color = [
        (f32::from(rgb[0]) * 0.86) as u8,
        (f32::from(rgb[1]) * 0.86) as u8,
        (f32::from(rgb[2]) * 0.86) as u8,
        255,
    ];
    fill_rounded_rect(rgba, w, h, fx + s * 0.06, fy + s * 0.14, s * 0.44, s * 0.28, s * 0.12, tab_color);
    fill_rounded_rect(
        rgba,
        w,
        h,
        fx + s * 0.04,
        fy + s * 0.28,
        s * 0.92,
        s * 0.60,
        s * 0.16,
        [rgb[0], rgb[1], rgb[2], 255],
    );
}

fn draw_document_glyph(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    x: i32,
    y: i32,
    sz: i32,
    rgb: [u8; 3],
) {
    let s = sz as f32;
    let fx = x as f32;
    let fy = y as f32;
    fill_rounded_rect(
        rgba,
        w,
        h,
        fx + s * 0.16,
        fy + s * 0.08,
        s * 0.68,
        s * 0.84,
        s * 0.14,
        [rgb[0], rgb[1], rgb[2], 235],
    );
    let inner = [255u8, 255, 255, 190];
    fill_rounded_rect(rgba, w, h, fx + s * 0.28, fy + s * 0.34, s * 0.44, (s * 0.09).max(1.0), 1.0, inner);
    fill_rounded_rect(rgba, w, h, fx + s * 0.28, fy + s * 0.52, s * 0.44, (s * 0.09).max(1.0), 1.0, inner);
    fill_rounded_rect(rgba, w, h, fx + s * 0.28, fy + s * 0.70, s * 0.30, (s * 0.09).max(1.0), 1.0, inner);
}

fn blit_alpha_mask(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    mask: &TextAlphaMask,
    dst_x: i32,
    dst_y: i32,
    rgb: [u8; 3],
) {
    for my in 0..mask.height {
        let py = dst_y + my as i32;
        if py < 0 || py >= h as i32 {
            continue;
        }
        for mx in 0..mask.width {
            let px = dst_x + mx as i32;
            if px < 0 || px >= w as i32 {
                continue;
            }
            let cov = mask.alpha[(my * mask.width + mx) as usize];
            if cov == 0 {
                continue;
            }
            let idx = ((py as u32 * w + px as u32) * 4) as usize;
            blend_pixel_straight(&mut rgba[idx..idx + 4], [rgb[0], rgb[1], rgb[2], cov]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_drag_ghost_pill_renders_compact_non_empty_rgba() {
        let single = render_compact_drag_ghost_pill("测试文档.txt", 1, false, false, 1.5)
            .expect("single drag pill renders");
        assert!(single.width_dip >= PILL_MIN_WIDTH_DIP && single.width_dip <= PILL_MAX_WIDTH_DIP);
        assert_eq!(single.height_dip, PILL_HEIGHT_DIP);
        assert_eq!(single.rgba.len(), (single.width_px * single.height_px * 4) as usize);
        assert!(single.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 200));

        let multi = render_compact_drag_ghost_pill("VeryLongFolderNameForTestingDragGhostTruncation", 5, true, true, 2.0)
            .expect("multi drag pill renders");
        assert!(multi.width_dip <= PILL_MAX_WIDTH_DIP);
        assert_eq!(multi.height_px, (PILL_HEIGHT_DIP * 2.0) as u32);
    }
}
