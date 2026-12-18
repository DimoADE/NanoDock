//! Captures a screen-aligned crop of the live desktop wallpaper (`Progman` / `WorkerW`) into a
//! client-sized opaque BGRA8 `ID3D11Texture2D` for glass refraction when no single window covers
//! the entire Dock pill.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    ID3D11Device, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC,
    HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};
use windows_core::{PCWSTR, w};

use super::Target;

struct ScreenDc(HDC);
impl ScreenDc {
    fn acquire() -> Option<Self> {
        let dc = unsafe { GetDC(None) };
        (!dc.is_invalid()).then_some(Self(dc))
    }
}
impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseDC(None, self.0);
        }
    }
}

struct CompatDc(HDC);
impl CompatDc {
    fn create(reference: HDC) -> Option<Self> {
        let dc = unsafe { CreateCompatibleDC(Some(reference)) };
        (!dc.is_invalid()).then_some(Self(dc))
    }
}
impl Drop for CompatDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

struct OwnedBitmap(HBITMAP);
impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0.0));
        }
    }
}

struct SelectedObj {
    dc: HDC,
    prev: HGDIOBJ,
}
impl SelectedObj {
    fn select(dc: HDC, obj: HGDIOBJ) -> Self {
        let prev = unsafe { SelectObject(dc, obj) };
        Self { dc, prev }
    }
}
impl Drop for SelectedObj {
    fn drop(&mut self) {
        if !self.prev.is_invalid() {
            unsafe {
                let _ = SelectObject(self.dc, self.prev);
            }
        }
    }
}

/// Computes `(src_origin, dst_origin, copy_size)` for intersecting `target` with `desktop_rc`.
pub(super) fn wallpaper_overlap(
    target: Target,
    desktop_rc: RECT,
) -> Option<([i32; 2], [i32; 2], [i32; 2])> {
    let (tw, th) = target.size;
    if tw <= 0 || th <= 0 || desktop_rc.right <= desktop_rc.left || desktop_rc.bottom <= desktop_rc.top {
        return None;
    }
    let tx0 = target.pos.0;
    let ty0 = target.pos.1;
    let tx1 = tx0.checked_add(tw)?;
    let ty1 = ty0.checked_add(th)?;
    let ix0 = tx0.max(desktop_rc.left);
    let iy0 = ty0.max(desktop_rc.top);
    let ix1 = tx1.min(desktop_rc.right);
    let iy1 = ty1.min(desktop_rc.bottom);
    if ix1 <= ix0 || iy1 <= iy0 {
        return None;
    }
    Some((
        [ix0 - desktop_rc.left, iy0 - desktop_rc.top],
        [ix0 - tx0, iy0 - ty0],
        [ix1 - ix0, iy1 - iy0],
    ))
}

fn clamp_bgra_edges(buf: &mut [u8], w: usize, h: usize, dx: usize, dy: usize, cw: usize, ch: usize) {
    let stride = w * 4;
    let y_end = (dy + ch).min(h);
    let x_end = (dx + cw).min(w);
    if x_end <= dx || y_end <= dy {
        return;
    }
    for y in dy..y_end {
        let row = &mut buf[y * stride..(y + 1) * stride];
        let left_px = [row[dx * 4], row[dx * 4 + 1], row[dx * 4 + 2], 255];
        for x in 0..dx {
            row[x * 4..x * 4 + 4].copy_from_slice(&left_px);
        }
        let rx = (x_end - 1) * 4;
        let right_px = [row[rx], row[rx + 1], row[rx + 2], 255];
        for x in x_end..w {
            row[x * 4..x * 4 + 4].copy_from_slice(&right_px);
        }
        for x in dx..x_end {
            row[x * 4 + 3] = 255;
        }
    }
    if dy > 0 {
        let seed = buf[dy * stride..(dy + 1) * stride].to_vec();
        for y in 0..dy {
            buf[y * stride..(y + 1) * stride].copy_from_slice(&seed);
        }
    }
    if y_end < h {
        let seed = buf[(y_end - 1) * stride..y_end * stride].to_vec();
        for y in y_end..h {
            buf[y * stride..(y + 1) * stride].copy_from_slice(&seed);
        }
    }
}

fn capture_desktop_crop_bgra(target: Target, preferred_hwnd: HWND) -> Option<Vec<u8>> {
    let hwnd = if !preferred_hwnd.0.is_null() {
        preferred_hwnd
    } else {
        unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.ok()?
    };
    if hwnd.0.is_null() {
        return None;
    }
    let mut rc = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rc) }.ok()?;
    let ([sx, sy], [dx, dy], [cw, ch]) = wallpaper_overlap(target, rc)?;
    let src_w = rc.right - rc.left;
    let src_h = rc.bottom - rc.top;
    let (dst_w, dst_h) = (target.size.0 as usize, target.size.1 as usize);

    let screen_dc = ScreenDc::acquire()?;
    let src_dc = CompatDc::create(screen_dc.0)?;
    let dst_dc = CompatDc::create(screen_dc.0)?;

    let src_bmp = unsafe { CreateCompatibleBitmap(screen_dc.0, src_w, src_h) };
    if src_bmp.0.is_null() {
        return None;
    }
    let _src_guard = OwnedBitmap(src_bmp);
    let _src_sel = SelectedObj::select(src_dc.0, HGDIOBJ(src_bmp.0));
    // PW_RENDERFULLCONTENT = 2 renders DWM-backed desktop wallpaper reliably on Win10/11.
    if !unsafe { PrintWindow(hwnd, src_dc.0, PRINT_WINDOW_FLAGS(2)) }.as_bool() {
        return None;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: dst_w as i32,
            biHeight: -(dst_h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let dst_bmp = unsafe {
        CreateDIBSection(Some(dst_dc.0), &bmi, DIB_RGB_COLORS, &mut ptr, None, 0)
    }
    .ok()?;
    if dst_bmp.0.is_null() || ptr.is_null() {
        return None;
    }
    let _dst_guard = OwnedBitmap(dst_bmp);
    let _dst_sel = SelectedObj::select(dst_dc.0, HGDIOBJ(dst_bmp.0));
    unsafe {
        BitBlt(dst_dc.0, dx, dy, cw, ch, Some(src_dc.0), sx, sy, SRCCOPY).ok()?;
        let _ = GdiFlush();
    }
    let len = dst_w.checked_mul(dst_h)?.checked_mul(4)?;
    let mut bgra = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) }.to_vec();
    clamp_bgra_edges(&mut bgra, dst_w, dst_h, dx as usize, dy as usize, cw as usize, ch as usize);
    // Reject all-black capture (e.g. blank WorkerW when Progman holds the real wallpaper).
    if !bgra.as_chunks::<4>().0.iter().any(|px| (px[0] | px[1] | px[2]) != 0) {
        return None;
    }
    Some(bgra)
}

/// Captures the wallpaper region beneath `target` into a default-usage BGRA8 GPU texture.
pub(super) fn capture_wallpaper_texture(
    device: &ID3D11Device,
    target: Target,
    desktop_hwnd: HWND,
) -> Result<ID3D11Texture2D, String> {
    let mut bgra = capture_desktop_crop_bgra(target, desktop_hwnd);
    if bgra.is_none()
        && let Ok(progman) = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }
        && progman != desktop_hwnd
    {
        bgra = capture_desktop_crop_bgra(target, progman);
    }
    let bgra = bgra.ok_or_else(|| "desktop wallpaper crop unavailable".to_string())?;
    let (w, h) = (target.size.0 as u32, target.size.1 as u32);
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: bgra.as_ptr().cast(),
        SysMemPitch: w * 4,
        SysMemSlicePitch: 0,
    };
    let mut tex = None;
    unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)) }
        .map_err(|e| format!("create D3D11 wallpaper texture: {e}"))?;
    tex.ok_or_else(|| "create D3D11 wallpaper texture: null".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_overlap_handles_negative_multimonitor_and_edge_clamping() {
        let target = Target {
            hwnd: 1,
            pos: (-1200, 900),
            size: (800, 180),
            lens: [-1160, 1000, -440, 1070],
            allow_screenshots: true,
            active: true,
        };
        let desktop = RECT {
            left: -1920,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(
            wallpaper_overlap(target, desktop),
            Some(([720, 900], [0, 0], [800, 180]))
        );

        let mut buf = vec![0u8; 4 * 3 * 4];
        // Populate inner 2x1 slice at (dx=1, dy=1) with non-zero RGB and zero alpha.
        let i0 = (4 + 1) * 4;
        let i1 = (4 + 2) * 4;
        buf[i0..i0 + 4].copy_from_slice(&[10, 20, 30, 0]);
        buf[i1..i1 + 4].copy_from_slice(&[40, 50, 60, 0]);
        clamp_bgra_edges(&mut buf, 4, 3, 1, 1, 2, 1);
        for y in 0..3 {
            assert_eq!(&buf[y * 16..y * 16 + 4], &[10, 20, 30, 255]);
            assert_eq!(&buf[y * 16 + 4..y * 16 + 8], &[10, 20, 30, 255]);
            assert_eq!(&buf[y * 16 + 8..y * 16 + 12], &[40, 50, 60, 255]);
            assert_eq!(&buf[y * 16 + 12..y * 16 + 16], &[40, 50, 60, 255]);
        }
    }
}
