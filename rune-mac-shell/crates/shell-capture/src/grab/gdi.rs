//! GDI display enumeration, one-shot `BitBlt` fallback, and RustPin-derived reusable zero-alloc
//! `GdiRegionCapturer` (with real system cursor compositing) for scroll stitching & recording.

use std::ffi::c_void;
use std::mem::size_of;

use shell_win32::OwnedIconInfo;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush,
    GetDC, GetMonitorInfoW, HBITMAP, HBRUSH, HDC, HGDIOBJ, HMONITOR, MONITORINFOEXW, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, HICON, MONITORINFOF_PRIMARY,
};
use windows_core::BOOL;

use crate::model::{RgbaBuffer, SelectionRect};

#[derive(Debug, Clone)]
pub(crate) struct MonitorDescriptor {
    pub hmonitor: isize,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub scale: f32,
    pub is_primary: bool,
    pub device_name: String,
}

struct ScreenDcGuard(HDC);

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = ReleaseDC(None, self.0);
            }
        }
    }
}

struct MemDcGuard(HDC);

impl Drop for MemDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

struct BitmapGuard(HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0.0));
            }
        }
    }
}

struct SelectGuard {
    dc: HDC,
    prev: HGDIOBJ,
}

impl Drop for SelectGuard {
    fn drop(&mut self) {
        if !self.dc.is_invalid() && !self.prev.is_invalid() {
            unsafe {
                let _ = SelectObject(self.dc, self.prev);
            }
        }
    }
}

unsafe extern "system" fn enum_monitor_cb(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Vec<MonitorDescriptor>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe { GetMonitorInfoW(hmonitor, &mut info.monitorInfo) };
    if !ok.as_bool() {
        return BOOL(1);
    }

    let rc = info.monitorInfo.rcMonitor;
    let width = rc.right.saturating_sub(rc.left).max(0) as u32;
    let height = rc.bottom.saturating_sub(rc.top).max(0) as u32;
    if width == 0 || height == 0 {
        return BOOL(1);
    }

    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let _ = unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let dpi = if dpi_x == 0 { 96 } else { dpi_x };

    let nul_pos = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());
    let device_name = String::from_utf16_lossy(&info.szDevice[..nul_pos]);

    out.push(MonitorDescriptor {
        hmonitor: hmonitor.0 as isize,
        origin_x: rc.left,
        origin_y: rc.top,
        width,
        height,
        dpi,
        scale: (dpi as f32) / 96.0,
        is_primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
        device_name,
    });
    BOOL(1)
}

/// Enumerates all attached physical displays with Per-Monitor V2 coordinates and DPI.
pub(crate) fn enumerate_monitors() -> Vec<MonitorDescriptor> {
    let mut monitors = Vec::new();
    let ptr = (&mut monitors as *mut Vec<MonitorDescriptor>) as isize;
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_monitor_cb), LPARAM(ptr));
    }
    monitors
}

fn make_top_down_bmi(width: u32, height: u32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32), // Top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: Default::default(),
    }
}

/// Captures an arbitrary physical desktop rectangle via GDI `CreateDIBSection` + `BitBlt`.
pub fn capture_rect_gdi(rect: SelectionRect) -> Result<RgbaBuffer, String> {
    let n = rect.normalized();
    let width = n.width();
    let height = n.height();
    if width == 0 || height == 0 {
        return Err("cannot capture empty rectangle".to_string());
    }

    let screen_dc = unsafe { GetDC(Some(HWND::default())) };
    if screen_dc.is_invalid() {
        return Err("GetDC(NULL) failed".to_string());
    }
    let _screen_guard = ScreenDcGuard(screen_dc);

    let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
    if mem_dc.is_invalid() {
        return Err("CreateCompatibleDC failed".to_string());
    }
    let _mem_guard = MemDcGuard(mem_dc);

    let bmi = make_top_down_bmi(width, height);
    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let bitmap = unsafe {
        CreateDIBSection(
            Some(mem_dc),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        )
    }
    .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
    let _bmp_guard = BitmapGuard(bitmap);

    if bits_ptr.is_null() {
        return Err("CreateDIBSection returned null pixel buffer".to_string());
    }

    let prev_obj = unsafe { SelectObject(mem_dc, HGDIOBJ(bitmap.0)) };
    if prev_obj.is_invalid() {
        return Err("SelectObject(DIB) failed".to_string());
    }
    let _select_guard = SelectGuard {
        dc: mem_dc,
        prev: prev_obj,
    };

    unsafe {
        BitBlt(
            mem_dc,
            0,
            0,
            width as i32,
            height as i32,
            Some(screen_dc),
            n.left,
            n.top,
            SRCCOPY | CAPTUREBLT,
        )
    }
    .map_err(|e| format!("BitBlt failed: {e}"))?;

    unsafe {
        let _ = GdiFlush();
    }

    let byte_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "pixel buffer size overflow".to_string())?;
    let src = unsafe { std::slice::from_raw_parts(bits_ptr as *const u8, byte_len) };

    let mut pixels = vec![0u8; byte_len];
    let (src_chunks, _) = src.as_chunks::<4>();
    let (dst_chunks, _) = pixels.as_chunks_mut::<4>();
    for (s, d) in src_chunks.iter().zip(dst_chunks.iter_mut()) {
        *d = [s[2], s[1], s[0], 255];
    }

    Ok(RgbaBuffer {
        width,
        height,
        pixels,
    })
}

/// Captures a single display rectangle via GDI `CreateDIBSection` + `BitBlt(SRCCOPY | CAPTUREBLT)`.
pub(crate) fn capture_monitor_gdi(desc: &MonitorDescriptor) -> Result<RgbaBuffer, String> {
    capture_rect_gdi(SelectionRect::from_xywh(
        desc.origin_x,
        desc.origin_y,
        desc.width as i32,
        desc.height as i32,
    ))
}

/// Reusable zero-allocation GDI region capturer (ported from RustPin `GdiRegionCapturer`) for
/// high-FPS recording and bidirectional scroll stitching, with optional real cursor compositing.
pub struct GdiRegionCapturer {
    bounds: SelectionRect,
    width: u32,
    height: u32,
    // Field drop order: `Drop` restores `prev` before `_dib`, `mem_dc`, `screen_dc` release.
    _dib: BitmapGuard,
    mem_dc: MemDcGuard,
    screen_dc: ScreenDcGuard,
    prev: HGDIOBJ,
    bits: *const u8,
    byte_len: usize,
}

impl GdiRegionCapturer {
    /// Creates a reusable capturer for physical desktop rectangle `bounds`.
    pub fn new(bounds: SelectionRect) -> Result<Self, String> {
        let n = bounds.normalized();
        let width = n.width();
        let height = n.height();
        if width == 0 || height == 0 {
            return Err("cannot create GdiRegionCapturer for empty region".to_string());
        }

        let screen_raw = unsafe { GetDC(Some(HWND::default())) };
        if screen_raw.is_invalid() {
            return Err("GetDC(NULL) failed".to_string());
        }
        let screen_dc = ScreenDcGuard(screen_raw);

        let mem_raw = unsafe { CreateCompatibleDC(Some(screen_dc.0)) };
        if mem_raw.is_invalid() {
            return Err("CreateCompatibleDC failed".to_string());
        }
        let mem_dc = MemDcGuard(mem_raw);

        let bmi = make_top_down_bmi(width, height);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib_raw = unsafe {
            CreateDIBSection(Some(mem_dc.0), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        }
        .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
        if bits.is_null() {
            let _ = BitmapGuard(dib_raw);
            return Err("CreateDIBSection returned null buffer".to_string());
        }
        let dib = BitmapGuard(dib_raw);
        let prev = unsafe { SelectObject(mem_dc.0, HGDIOBJ(dib.0.0)) };
        if prev.is_invalid() {
            return Err("SelectObject(DIB) failed".to_string());
        }
        let byte_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "region pixel buffer overflow".to_string())?;

        Ok(Self {
            bounds: n,
            width,
            height,
            _dib: dib,
            mem_dc,
            screen_dc,
            prev,
            bits: bits as *const u8,
            byte_len,
        })
    }

    #[must_use]
    pub const fn bounds(&self) -> SelectionRect {
        self.bounds
    }

    /// Captures the region into raw BGRA bytes (`dst_bgra`), optionally compositing the live
    /// Windows system cursor via RAII `OwnedIconInfo`. Zero per-frame GDI allocations.
    pub fn capture_bgra_into(
        &mut self,
        dst_bgra: &mut Vec<u8>,
        draw_cursor: bool,
    ) -> Result<(), String> {
        unsafe {
            BitBlt(
                self.mem_dc.0,
                0,
                0,
                self.width as i32,
                self.height as i32,
                Some(self.screen_dc.0),
                self.bounds.left,
                self.bounds.top,
                SRCCOPY | CAPTUREBLT,
            )
        }
        .map_err(|e| format!("BitBlt failed: {e}"))?;

        if draw_cursor {
            draw_system_cursor(self.mem_dc.0, self.bounds, self.width, self.height);
        }

        unsafe {
            let _ = GdiFlush();
        }

        if dst_bgra.len() != self.byte_len {
            dst_bgra.resize(self.byte_len, 0);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(self.bits, dst_bgra.as_mut_ptr(), self.byte_len);
        }
        Ok(())
    }

    /// Captures the region into an [`RgbaBuffer`] (straight RGBA8 with opaque alpha).
    pub fn capture_rgba(&mut self, draw_cursor: bool) -> Result<RgbaBuffer, String> {
        let mut bgra = Vec::with_capacity(self.byte_len);
        self.capture_bgra_into(&mut bgra, draw_cursor)?;
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        Ok(RgbaBuffer {
            width: self.width,
            height: self.height,
            pixels: bgra,
        })
    }
}

impl Drop for GdiRegionCapturer {
    fn drop(&mut self) {
        if !self.mem_dc.0.is_invalid() && !self.prev.is_invalid() {
            unsafe {
                let _ = SelectObject(self.mem_dc.0, self.prev);
            }
        }
    }
}

fn draw_system_cursor(mem_dc: HDC, bounds: SelectionRect, width: u32, height: u32) {
    let mut ci = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetCursorInfo(&mut ci) }.is_err()
        || (ci.flags.0 & CURSOR_SHOWING.0) == 0
        || ci.hCursor.is_invalid()
    {
        return;
    }
    let hicon = HICON(ci.hCursor.0);
    let (hx, hy) = OwnedIconInfo::from_hicon(hicon)
        .map(|info| (info.x_hotspot as i32, info.y_hotspot as i32))
        .unwrap_or((0, 0));

    let cx = ci.ptScreenPos.x - bounds.left - hx;
    let cy = ci.ptScreenPos.y - bounds.top - hy;
    if cx > width as i32 + 64 || cy > height as i32 + 64 || cx < -64 || cy < -64 {
        return;
    }
    unsafe {
        let _ = DrawIconEx(
            mem_dc,
            cx,
            cy,
            hicon,
            0,
            0,
            0,
            Some(HBRUSH::default()),
            DI_NORMAL,
        );
    }
}
