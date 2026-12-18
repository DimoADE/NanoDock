//! UI-thread-owned, non-activating DWM preview behind the Dock thumbnails.

use std::cell::RefCell;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, IsWindow, LWA_ALPHA, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

thread_local! {
    static PREVIEW: RefCell<Option<Preview>> = const { RefCell::new(None) };
}

struct Preview {
    window: HWND,
    thumbnail: isize,
}

impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            if self.thumbnail != 0 {
                let _ = DwmUnregisterThumbnail(self.thumbnail);
                self.thumbnail = 0;
            }
            if !self.window.0.is_null() && IsWindow(Some(self.window)).as_bool() {
                let _ = DestroyWindow(self.window);
            }
        }
    }
}

fn preview_bounds(work: RECT, source_width: i32, source_height: i32) -> Option<RECT> {
    let width = work.right - work.left;
    let height = work.bottom - work.top;
    if width <= 0 || height <= 0 || source_width <= 0 || source_height <= 0 {
        return None;
    }
    let scale = (f64::from(width) / f64::from(source_width))
        .min(f64::from(height) / f64::from(source_height))
        .min(1.0);
    let w = (f64::from(source_width) * scale).round().max(1.0) as i32;
    let h = (f64::from(source_height) * scale).round().max(1.0) as i32;
    let left = work.left + (width - w) / 2;
    let top = work.top + (height - h) / 2;
    Some(RECT { left, top, right: left + w, bottom: top + h })
}

impl Preview {
    fn create_hidden_host(x: i32, y: i32) -> Option<Self> {
        unsafe {
            let window = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                w!("STATIC"),
                None,
                WS_POPUP,
                x,
                y,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .ok()?;
            let preview = Self {
                window,
                thumbnail: 0,
            };
            SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA).ok()?;
            Some(preview)
        }
    }

    fn hide(&mut self) {
        unsafe {
            if self.thumbnail != 0 {
                let _ = DwmUnregisterThumbnail(self.thumbnail);
                self.thumbnail = 0;
            }
            if !self.window.0.is_null() && IsWindow(Some(self.window)).as_bool() {
                let _ = ShowWindow(self.window, SW_HIDE);
            }
        }
    }

    fn show(&mut self, bubble: HWND, source: HWND) -> bool {
        self.hide();
        // Both HWNDs are borrowed. The preview reuses its hidden destination window across hover
        // visits to avoid repeated `CreateWindowExW`/`DestroyWindow` churn.
        unsafe {
            if !IsWindow(Some(bubble)).as_bool() || !IsWindow(Some(source)).as_bool() {
                return false;
            }
            let monitor = MonitorFromWindow(bubble, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).ok().is_err() {
                return false;
            }
            let Ok(thumb) = DwmRegisterThumbnail(self.window, source) else {
                return false;
            };
            self.thumbnail = thumb;
            let Ok(size) = DwmQueryThumbnailSourceSize(thumb) else {
                self.hide();
                return false;
            };
            let Some(bounds) = preview_bounds(info.rcWork, size.cx, size.cy) else {
                self.hide();
                return false;
            };
            let width = bounds.right - bounds.left;
            let height = bounds.bottom - bounds.top;
            if DwmUpdateThumbnailProperties(
                thumb,
                &DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
                    rcDestination: RECT {
                        left: 0,
                        top: 0,
                        right: width,
                        bottom: height,
                    },
                    fVisible: true.into(),
                    ..Default::default()
                },
            )
            .is_err()
            {
                self.hide();
                return false;
            }
            if SetWindowPos(
                self.window,
                Some(bubble),
                bounds.left,
                bounds.top,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .is_err()
            {
                self.hide();
                return false;
            }
            true
        }
    }
}

/// Show the entire source at up to its native size without restoring or focusing it.
/// Call on the popover's UI thread. Passing `None` hides the preview and releases the DWM
/// thumbnail while keeping the hidden target window reusable for subsequent hover visits.
pub fn show_window_preview(bubble: isize, source: Option<isize>) {
    PREVIEW.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(hwnd) = source else {
            if let Some(preview) = guard.as_mut() {
                preview.hide();
            }
            return;
        };
        let bubble_hwnd = HWND(bubble as *mut _);
        let source_hwnd = HWND(hwnd as *mut _);
        let needs_create = guard
            .as_ref()
            .is_none_or(|p| p.window.0.is_null() || !unsafe { IsWindow(Some(p.window)) }.as_bool());
        if needs_create {
            *guard = Preview::create_hidden_host(0, 0);
        }
        if let Some(preview) = guard.as_mut() {
            let _ = preview.show(bubble_hwnd, source_hwnd);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_preview_preserves_native_size_and_fits_portrait_and_wide_windows() {
        let work = RECT { left: -1600, top: 40, right: 0, bottom: 1040 };
        assert_eq!(
            preview_bounds(work, 800, 600),
            Some(RECT { left: -1200, top: 240, right: -400, bottom: 840 })
        );
        assert_eq!(
            preview_bounds(work, 900, 1800),
            Some(RECT { left: -1050, top: 40, right: -550, bottom: 1040 })
        );
        assert_eq!(
            preview_bounds(work, 3200, 1200),
            Some(RECT { left: -1600, top: 240, right: 0, bottom: 840 })
        );
        assert_eq!(preview_bounds(work, 0, 1200), None);
    }
}
