//! Multi-source clipboard reading for Pin (image / HEX color swatch / text card) and lossless
//! pin image geometry transforms (90° CW/CCW rotation, horizontal/vertical mirror) ported from RustPin.

use std::mem::size_of;

use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT};
use windows_core::w;

use crate::model::{PointF, RgbaBuffer, RgbaColor};

/// Decoded clipboard payload ready to be pinned onto the desktop.
#[derive(Debug, Clone)]
pub enum ClipboardPinContent {
    Image(RgbaBuffer),
    HexColor { hex: String, rgba: [u8; 4] },
    Text(String),
}

/// Parses a `#RGB`, `#RRGGBB`, or `#RRGGBBAA` hex color token.
#[must_use]
pub fn parse_hex_color(raw: &str) -> Option<(String, [u8; 4])> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rgba = match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            [r, g, b, 255]
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            [r, g, b, 255]
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            [r, g, b, a]
        }
        _ => return None,
    };
    let canonical = format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]);
    Some((canonical, rgba))
}

struct ReadClipGuard;

impl Drop for ReadClipGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// Reads the current Windows clipboard as an image, HEX color swatch, or plain text card.
#[must_use]
pub fn read_clipboard_pin_content() -> Option<ClipboardPinContent> {
    let png_fmt = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    unsafe { OpenClipboard(None) }.ok()?;
    let _guard = ReadClipGuard;

    if png_fmt != 0
        && unsafe { IsClipboardFormatAvailable(png_fmt) }.is_ok()
        && let Some(bytes) = read_clipboard_bytes(png_fmt)
        && let Ok(img) = image::load_from_memory(&bytes)
    {
        let rgba = img.to_rgba8();
        return Some(ClipboardPinContent::Image(RgbaBuffer {
            width: rgba.width(),
            height: rgba.height(),
            pixels: rgba.into_raw(),
        }));
    }

    for fmt in [u32::from(CF_DIBV5.0), u32::from(CF_DIB.0)] {
        if unsafe { IsClipboardFormatAvailable(fmt) }.is_ok()
            && let Some(bytes) = read_clipboard_bytes(fmt)
            && let Some(buf) = decode_dib_bytes(&bytes)
        {
            return Some(ClipboardPinContent::Image(buf));
        }
    }

    let text_fmt = u32::from(CF_UNICODETEXT.0);
    if unsafe { IsClipboardFormatAvailable(text_fmt) }.is_ok()
        && let Some(bytes) = read_clipboard_bytes(text_fmt)
    {
        let u16s: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&v| v != 0)
            .collect();
        let text = String::from_utf16_lossy(&u16s).trim().to_owned();
        if !text.is_empty() {
            if let Some((hex, rgba)) = parse_hex_color(&text) {
                return Some(ClipboardPinContent::HexColor { hex, rgba });
            }
            return Some(ClipboardPinContent::Text(text));
        }
    }

    None
}

fn read_clipboard_bytes(format: u32) -> Option<Vec<u8>> {
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    let hglobal = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(hglobal) };
    if size == 0 {
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, size) };
    let out = slice.to_vec();
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }
    Some(out)
}

fn decode_dib_bytes(bytes: &[u8]) -> Option<RgbaBuffer> {
    if bytes.len() < size_of::<BITMAPINFOHEADER>() {
        return None;
    }
    let hdr = unsafe { std::ptr::read_unaligned(bytes.as_ptr() as *const BITMAPINFOHEADER) };
    let header_size = hdr.biSize as usize;
    let width = hdr.biWidth.unsigned_abs();
    let height = hdr.biHeight.unsigned_abs();
    let top_down = hdr.biHeight < 0;
    let bpp = hdr.biBitCount;
    if width == 0 || height == 0 || (bpp != 32 && bpp != 24) {
        return None;
    }
    let extra_masks = if hdr.biCompression == 3 && header_size == size_of::<BITMAPINFOHEADER>() {
        12usize
    } else {
        0
    };
    let pixel_offset = header_size.checked_add(extra_masks)?;
    let src = bytes.get(pixel_offset..)?;
    let bytes_per_px = (bpp / 8) as usize;
    let src_stride = (width as usize * bytes_per_px).div_ceil(4) * 4;
    if src.len() < src_stride.checked_mul(height as usize)? {
        return None;
    }

    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    for y in 0..height as usize {
        let src_y = if top_down { y } else { height as usize - 1 - y };
        let s_row = src_y * src_stride;
        let d_row = y * (width as usize) * 4;
        for x in 0..width as usize {
            let s = s_row + x * bytes_per_px;
            let d = d_row + x * 4;
            pixels[d] = src[s + 2];
            pixels[d + 1] = src[s + 1];
            pixels[d + 2] = src[s];
            pixels[d + 3] = 255;
        }
    }
    Some(RgbaBuffer {
        width,
        height,
        pixels,
    })
}

/// Renders a clean macOS-style color swatch card (`240×140`) for pinning a clipboard HEX color.
#[must_use]
pub fn render_color_swatch_card(hex: &str, rgba: [u8; 4]) -> RgbaBuffer {
    let w = 240u32;
    let h = 140u32;
    let mut buf = RgbaBuffer::new_filled(w, h, [28, 28, 32, 255]);
    for y in 0..92u32 {
        for x in 0..w {
            buf.set_pixel(x, y, [rgba[0], rgba[1], rgba[2], 255]);
        }
    }
    let rgb = format!("RGB({}, {}, {})", rgba[0], rgba[1], rgba[2]);
    let label = format!("{hex}  {rgb}");
    let style = crate::model::AnnotationStyle {
        color: RgbaColor::WHITE,
        font_size: 14.0,
        text_bubble: false,
        ..Default::default()
    };
    let item = crate::model::AnnotationItem::Text {
        id: 1,
        origin: PointF::new(14.0, 106.0),
        content: label,
        style,
    };
    crate::annotate::composite_annotations(&buf, &[item])
}

/// Renders a compact Nano-styled floating note card for pinning clipboard plain text.
#[must_use]
pub fn render_text_pin_card(content: &str, dark: bool) -> RgbaBuffer {
    let lines: Vec<String> = content
        .lines()
        .take(18)
        .map(|l| l.chars().take(64).collect())
        .collect();
    let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(12);
    let w = ((max_chars as u32 * 10 + 40).clamp(240, 640)) & !1;
    let h = ((lines.len() as u32 * 24 + 36).clamp(96, 520)) & !1;
    let bg = if dark {
        [28, 30, 36, 255]
    } else {
        [248, 249, 252, 255]
    };
    let fg = if dark {
        RgbaColor::rgb(242, 244, 248)
    } else {
        RgbaColor::rgb(24, 26, 30)
    };
    let buf = RgbaBuffer::new_filled(w, h, bg);
    let style = crate::model::AnnotationStyle {
        color: fg,
        font_size: 16.0,
        text_bubble: false,
        ..Default::default()
    };
    let items: Vec<crate::model::AnnotationItem> = lines
        .into_iter()
        .enumerate()
        .map(|(idx, line)| crate::model::AnnotationItem::Text {
            id: idx as u64 + 1,
            origin: PointF::new(16.0, 16.0 + idx as f32 * 24.0),
            content: line,
            style,
        })
        .collect();
    crate::annotate::composite_annotations(&buf, &items)
}

/// Rotates an [`RgbaBuffer`] 90 degrees clockwise (for Pin `R`).
#[must_use]
pub fn rotate_rgba_cw(src: &RgbaBuffer) -> RgbaBuffer {
    const TILE: usize = 32;
    let w = src.width as usize;
    let h = src.height as usize;
    let nw = src.height;
    let nh = src.width;
    let mut pixels = vec![0u8; src.pixels.len()];
    let (src_px, _) = src.pixels.as_chunks::<4>();
    let (dst_px, _) = pixels.as_chunks_mut::<4>();

    for ty in (0..h).step_by(TILE) {
        let y_end = (ty + TILE).min(h);
        for tx in (0..w).step_by(TILE) {
            let x_end = (tx + TILE).min(w);
            for y in ty..y_end {
                let nx = h - 1 - y;
                let src_row = &src_px[y * w + tx..y * w + x_end];
                for (dx, &px) in src_row.iter().enumerate() {
                    let ny = tx + dx;
                    dst_px[ny * h + nx] = px;
                }
            }
        }
    }
    RgbaBuffer {
        width: nw,
        height: nh,
        pixels,
    }
}

/// Rotates an [`RgbaBuffer`] 90 degrees counter-clockwise (for Pin `Shift+R`).
#[must_use]
pub fn rotate_rgba_ccw(src: &RgbaBuffer) -> RgbaBuffer {
    const TILE: usize = 32;
    let w = src.width as usize;
    let h = src.height as usize;
    let nw = src.height;
    let nh = src.width;
    let mut pixels = vec![0u8; src.pixels.len()];
    let (src_px, _) = src.pixels.as_chunks::<4>();
    let (dst_px, _) = pixels.as_chunks_mut::<4>();

    for ty in (0..h).step_by(TILE) {
        let y_end = (ty + TILE).min(h);
        for tx in (0..w).step_by(TILE) {
            let x_end = (tx + TILE).min(w);
            for y in ty..y_end {
                let src_row = &src_px[y * w + tx..y * w + x_end];
                for (dx, &px) in src_row.iter().enumerate() {
                    let ny = w - 1 - (tx + dx);
                    dst_px[ny * h + y] = px;
                }
            }
        }
    }
    RgbaBuffer {
        width: nw,
        height: nh,
        pixels,
    }
}

/// Mirrors an [`RgbaBuffer`] horizontally (for Pin `H`).
#[must_use]
pub fn flip_rgba_horizontal(src: &RgbaBuffer) -> RgbaBuffer {
    let w = src.width as usize;
    let h = src.height as usize;
    let mut pixels = vec![0u8; src.pixels.len()];
    let (src_px, _) = src.pixels.as_chunks::<4>();
    let (dst_px, _) = pixels.as_chunks_mut::<4>();
    for y in 0..h {
        let src_row = &src_px[y * w..(y + 1) * w];
        let dst_row = &mut dst_px[y * w..(y + 1) * w];
        for (dst_slot, &px) in dst_row.iter_mut().rev().zip(src_row.iter()) {
            *dst_slot = px;
        }
    }
    RgbaBuffer {
        width: src.width,
        height: src.height,
        pixels,
    }
}

/// Mirrors an [`RgbaBuffer`] vertically (for Pin `V`).
#[must_use]
pub fn flip_rgba_vertical(src: &RgbaBuffer) -> RgbaBuffer {
    let w = src.width as usize;
    let h = src.height as usize;
    let row_bytes = w * 4;
    let mut pixels = vec![0u8; src.pixels.len()];
    for y in 0..h {
        let s = y * row_bytes;
        let d = (h - 1 - y) * row_bytes;
        pixels[d..d + row_bytes].copy_from_slice(&src.pixels[s..s + row_bytes]);
    }
    RgbaBuffer {
        width: src.width,
        height: src.height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colors_and_rotates_buffers() {
        assert_eq!(parse_hex_color("#0af"), Some(("#00AAFF".to_owned(), [0, 170, 255, 255])));
        assert_eq!(parse_hex_color("#FF3B30"), Some(("#FF3B30".to_owned(), [255, 59, 48, 255])));
        assert!(parse_hex_color("hello").is_none());

        let mut buf = RgbaBuffer::new_filled(2, 3, [0, 0, 0, 255]);
        buf.set_pixel(0, 0, [255, 0, 0, 255]);
        let cw = rotate_rgba_cw(&buf);
        assert_eq!((cw.width, cw.height), (3, 2));
        assert_eq!(cw.pixel_at(2, 0), Some([255, 0, 0, 255]));
        let back = rotate_rgba_ccw(&cw);
        assert_eq!(back, buf);
        let fh = flip_rgba_horizontal(&buf);
        assert_eq!(fh.pixel_at(1, 0), Some([255, 0, 0, 255]));
        let fv = flip_rgba_vertical(&buf);
        assert_eq!(fv.pixel_at(0, 2), Some([255, 0, 0, 255]));

        // Multi-tile rotation roundtrip with non-multiple-of-32 dimensions (73x45).
        let mut big = RgbaBuffer::new_filled(73, 45, [0, 0, 0, 255]);
        for y in 0..45u32 {
            for x in 0..73u32 {
                big.set_pixel(x, y, [(x * 3) as u8, (y * 5) as u8, (x ^ y) as u8, 255]);
            }
        }
        let big_cw = rotate_rgba_cw(&big);
        assert_eq!((big_cw.width, big_cw.height), (45, 73));
        assert_eq!(big_cw.pixel_at(44, 0), big.pixel_at(0, 0));
        assert_eq!(big_cw.pixel_at(0, 72), big.pixel_at(72, 44));
        assert_eq!(rotate_rgba_ccw(&big_cw), big);
        let big_cw4 = rotate_rgba_cw(&rotate_rgba_cw(&rotate_rgba_cw(&big_cw)));
        assert_eq!(big_cw4, big);
    }
}
