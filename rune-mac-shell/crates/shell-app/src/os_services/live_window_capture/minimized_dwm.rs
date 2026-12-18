//! Offscreen DWM Thumbnail + WGC fallback capture for already-minimized GPU/CEF/Electron windows.
//!
//! When a window was minimized before NanoDock started (or before foreground pre-capture ran),
//! `PrintWindow` often fails or returns blank frames for paused hardware-accelerated surfaces
//! (such as Steam's `SDL_app`/CEF window). Windows DWM still retains the window's last live
//! compositor texture and exposes it via `DwmRegisterThumbnail`; we host that thumbnail briefly
//! on a non-activating, click-through offscreen `STATIC` window outside the virtual screen and
//! grab one WGC frame, then immediately tear down the thumbnail and host HWND via RAII.

use std::ffi::c_void;
use std::time::Duration;

use shell_win32::downscale_bgra_to_rgba_thumbnail;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmFlush, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetSystemMetrics, IsIconic, IsWindow, SM_CXVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowPos, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use super::session::capture_single_bgra_frame;

struct OffscreenThumbnailHost {
    host: HWND,
    thumbnail: isize,
}

impl Drop for OffscreenThumbnailHost {
    fn drop(&mut self) {
        unsafe {
            if self.thumbnail != 0 {
                let _ = DwmUnregisterThumbnail(self.thumbnail);
            }
            if !self.host.0.is_null() {
                let _ = DestroyWindow(self.host);
            }
        }
    }
}

/// Computes bounded thumbnail dimensions `(w, h)` preserving aspect ratio within `max_w x max_h`.
pub(crate) fn fit_thumbnail_size(src_w: i32, src_h: i32, max_w: u32, max_h: u32) -> Option<(u32, u32)> {
    if src_w <= 16 || src_h <= 16 || max_w == 0 || max_h == 0 {
        return None;
    }
    let scale = (f64::from(max_w) / f64::from(src_w))
        .min(f64::from(max_h) / f64::from(src_h))
        .min(1.0);
    let w = (f64::from(src_w) * scale).round().clamp(1.0, f64::from(max_w)) as u32;
    let h = (f64::from(src_h) * scale).round().clamp(1.0, f64::from(max_h)) as u32;
    Some((w, h))
}

/// Captures an RGBA8 thumbnail (`<= max_w x max_h`) of an already-minimized window via DWM
/// thumbnail composition + one-shot WGC readback.
pub fn capture_minimized_dwm_thumbnail_rgba(
    source_hwnd: isize,
    max_w: u32,
    max_h: u32,
    timeout: Duration,
) -> Option<(u32, u32, Vec<u8>)> {
    if source_hwnd == 0 || max_w == 0 || max_h == 0 || timeout.is_zero() {
        return None;
    }
    let source = HWND(source_hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(source)) }.as_bool() || !unsafe { IsIconic(source) }.as_bool() {
        return None;
    }

    // Place the temporary thumbnail host strictly outside the virtual desktop so it never flashes
    // on any monitor while remaining eligible for DWM composition and WGC window capture.
    let off_x = unsafe {
        GetSystemMetrics(SM_XVIRTUALSCREEN).saturating_add(GetSystemMetrics(SM_CXVIRTUALSCREEN))
    }
    .saturating_add(256);
    let off_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };

    let host = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
            w!("STATIC"),
            None,
            WS_POPUP,
            off_x,
            off_y,
            16,
            16,
            None,
            None,
            None,
            None,
        )
    }
    .ok()?;

    let mut guard = OffscreenThumbnailHost { host, thumbnail: 0 };
    let thumb = unsafe { DwmRegisterThumbnail(host, source) }.ok()?;
    guard.thumbnail = thumb;

    let src_size = unsafe { DwmQueryThumbnailSourceSize(thumb) }.ok()?;
    let (dst_w, dst_h) = fit_thumbnail_size(src_size.cx, src_size.cy, max_w, max_h)?;

    unsafe {
        let _ = SetWindowPos(
            host,
            None,
            off_x,
            off_y,
            dst_w as i32,
            dst_h as i32,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: dst_w as i32,
                bottom: dst_h as i32,
            },
            opacity: 255,
            fVisible: true.into(),
            ..Default::default()
        };
        DwmUpdateThumbnailProperties(thumb, &props).ok()?;
        let _ = ShowWindow(host, SW_SHOWNOACTIVATE);
        let _ = DwmFlush();
    }

    let snap = capture_single_bgra_frame(host.0 as isize, timeout)?;
    drop(guard);
    downscale_bgra_to_rgba_thumbnail(&snap, max_w, max_h)
}

#[cfg(test)]
mod tests {
    use super::fit_thumbnail_size;

    #[test]
    fn fit_thumbnail_size_preserves_aspect_and_rejects_degenerate_bounds() {
        assert_eq!(fit_thumbnail_size(1920, 1080, 384, 260), Some((384, 216)));
        assert_eq!(fit_thumbnail_size(800, 1200, 384, 260), Some((173, 260)));
        assert_eq!(fit_thumbnail_size(200, 150, 384, 260), Some((200, 150)));
        assert_eq!(fit_thumbnail_size(10, 10, 384, 260), None);
        assert_eq!(fit_thumbnail_size(1920, 1080, 0, 260), None);
    }
}
