use std::mem::size_of;
use std::ptr::copy_nonoverlapping;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};
use windows_core::w;

use super::file_export::encode_png_fast;
use crate::model::RgbaBuffer;

const CLIPBOARD_BACKOFF_MS: [u64; 5] = [4, 8, 12, 20, 32];
const LCS_SRGB: u32 = 0x7352_4742; // 'sRGB'

struct ClipboardGuard;

impl ClipboardGuard {
    fn open_with_retry() -> Result<Self, String> {
        for (attempt, &delay_ms) in CLIPBOARD_BACKOFF_MS.iter().enumerate() {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            if attempt + 1 < CLIPBOARD_BACKOFF_MS.len() {
                thread::sleep(Duration::from_millis(delay_ms));
            }
        }
        Err("OpenClipboard failed after 5 exponential-backoff retries".to_string())
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// Owns an `HGLOBAL` allocation until transferred to Windows via `SetClipboardData`.
struct GlobalMemGuard {
    handle: HGLOBAL,
    owned: bool,
}

impl GlobalMemGuard {
    fn alloc_with<F>(len: usize, fill: F) -> Result<Self, String>
    where
        F: FnOnce(&mut [u8]),
    {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, len) }
            .map_err(|e| format!("GlobalAlloc({len}) failed: {e}"))?;
        let guard = Self {
            handle,
            owned: true,
        };

        let ptr = unsafe { GlobalLock(guard.handle) };
        if ptr.is_null() {
            return Err("GlobalLock returned null".to_string());
        }
        unsafe {
            let dst = std::slice::from_raw_parts_mut(ptr as *mut u8, len);
            fill(dst);
            let _ = GlobalUnlock(guard.handle);
        }
        Ok(guard)
    }

    fn alloc_and_copy(bytes: &[u8]) -> Result<Self, String> {
        Self::alloc_with(bytes.len(), |dst| unsafe {
            copy_nonoverlapping(bytes.as_ptr(), dst.as_mut_ptr(), bytes.len());
        })
    }

    fn set_to_clipboard(mut self, format: u32) -> Result<(), String> {
        let raw = HANDLE(self.handle.0);
        unsafe { SetClipboardData(format, Some(raw)) }
            .map_err(|e| format!("SetClipboardData(format={format}) failed: {e}"))?;
        // Ownership transferred to the OS clipboard; do NOT free on Drop.
        self.owned = false;
        Ok(())
    }
}

impl Drop for GlobalMemGuard {
    fn drop(&mut self) {
        if self.owned && !self.handle.0.is_null() {
            unsafe {
                let _ = GlobalFree(Some(self.handle));
            }
        }
    }
}

fn dibv5_total_len(image: &RgbaBuffer) -> Result<(usize, usize), String> {
    let pixel_bytes = (image.width as usize)
        .checked_mul(image.height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "DIBV5 pixel buffer size overflow".to_string())?;
    let header_len = size_of::<BITMAPV5HEADER>();
    let total = header_len
        .checked_add(pixel_bytes)
        .ok_or_else(|| "DIBV5 total buffer size overflow".to_string())?;
    Ok((total, pixel_bytes))
}

fn write_dibv5_into(image: &RgbaBuffer, pixel_bytes: usize, dst: &mut [u8]) {
    let header_len = size_of::<BITMAPV5HEADER>();
    let header = BITMAPV5HEADER {
        bV5Size: header_len as u32,
        bV5Width: image.width as i32,
        bV5Height: image.height as i32, // Bottom-up DIB for broad app compatibility
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: pixel_bytes as u32,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: LCS_SRGB,
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };

    let header_slice = unsafe {
        std::slice::from_raw_parts((&header as *const BITMAPV5HEADER) as *const u8, header_len)
    };
    dst[..header_len].copy_from_slice(header_slice);

    let row_stride = (image.width as usize) * 4;
    let dst_pixels = &mut dst[header_len..header_len + pixel_bytes];
    for (src_row, dst_row) in image
        .pixels
        .chunks_exact(row_stride)
        .rev()
        .zip(dst_pixels.chunks_exact_mut(row_stride))
    {
        for (sp, dp) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            dp[0] = sp[2];
            dp[1] = sp[1];
            dp[2] = sp[0];
            dp[3] = sp[3];
        }
    }
}

/// Copies an [`RgbaBuffer`] to the Windows clipboard as both `CF_DIBV5` (alpha-preserving) and
/// registered `"PNG"` format for maximum compatibility across apps.
pub fn copy_image_to_clipboard(image: &RgbaBuffer) -> Result<(), String> {
    if image.is_empty() {
        return Err("cannot copy empty image to clipboard".to_string());
    }
    let (dib_len, pixel_bytes) = dibv5_total_len(image)?;
    // Write DIBV5 directly into the locked HGLOBAL to avoid a redundant full-image intermediate Vec.
    let dib_mem = GlobalMemGuard::alloc_with(dib_len, |dst| {
        write_dibv5_into(image, pixel_bytes, dst);
    })?;
    let png_fmt = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let png_mem = if png_fmt != 0 {
        let png_bytes = encode_png_fast(image)?;
        Some(GlobalMemGuard::alloc_and_copy(&png_bytes)?)
    } else {
        None
    };

    let _clip = ClipboardGuard::open_with_retry()?;
    unsafe { EmptyClipboard() }.map_err(|e| format!("EmptyClipboard failed: {e}"))?;

    dib_mem.set_to_clipboard(u32::from(CF_DIBV5.0))?;
    if let Some(mem) = png_mem {
        mem.set_to_clipboard(png_fmt)?;
    }

    Ok(())
}

/// Copies UTF-8 text to the Windows clipboard as `CF_UNICODETEXT` with exponential backoff retry.
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * 2;
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, byte_len) };

    let _clip = ClipboardGuard::open_with_retry()?;
    unsafe { EmptyClipboard() }.map_err(|e| format!("EmptyClipboard failed: {e}"))?;

    let mem = GlobalMemGuard::alloc_and_copy(bytes)?;
    mem.set_to_clipboard(u32::from(CF_UNICODETEXT.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_dibv5_into_writes_bottom_up_bgra_and_header() {
        let mut img = RgbaBuffer::new_filled(2, 2, [0, 0, 0, 255]);
        img.set_pixel(0, 0, [10, 20, 30, 40]); // top-left -> becomes bottom row in bottom-up DIB
        img.set_pixel(1, 0, [50, 60, 70, 80]);
        img.set_pixel(0, 1, [90, 100, 110, 120]); // bottom-left -> becomes first row
        img.set_pixel(1, 1, [130, 140, 150, 160]);

        let (total_len, pixel_bytes) = dibv5_total_len(&img).unwrap();
        let mut buf = vec![0u8; total_len];
        write_dibv5_into(&img, pixel_bytes, &mut buf);

        let hdr_len = size_of::<BITMAPV5HEADER>();
        let hdr = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const BITMAPV5HEADER) };
        assert_eq!(hdr.bV5Size, hdr_len as u32);
        assert_eq!(hdr.bV5Width, 2);
        assert_eq!(hdr.bV5Height, 2);
        assert_eq!(hdr.bV5BitCount, 32);
        assert_eq!(hdr.bV5SizeImage, 16);

        let px = &buf[hdr_len..];
        assert_eq!(
            px,
            &[
                110, 100, 90, 120, 150, 140, 130, 160, // y=1 row (BGRA)
                30, 20, 10, 40, 70, 60, 50, 80, // y=0 row (BGRA)
            ]
        );
    }
}
