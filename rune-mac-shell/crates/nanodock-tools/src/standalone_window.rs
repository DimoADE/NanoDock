//! Resizable borderless desktop window helpers for standalone `nanodock-tools` windows.
//!
//! Matches `shell-app`'s `standalone::prepare_window` and `standalone::options` so out-of-process
//! tool windows render and resize identically to in-shell windows.

use rune::WindowOptions;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT,
    HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WM_NCDESTROY,
    WM_NCHITTEST, WS_THICKFRAME,
};

/// Physical display placement snapshot for centering and scaling standalone tool windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DisplayMetrics {
    pub monitor_origin: (i32, i32),
    pub monitor_size_px: (u32, u32),
    pub scale: f32,
}

impl DisplayMetrics {
    /// Queries primary monitor physical metrics via `shell-win32`.
    #[must_use]
    pub(crate) fn query_primary() -> Self {
        let mon = shell_win32::query_primary_monitor_metrics();
        Self {
            monitor_origin: mon.origin_phys,
            monitor_size_px: (mon.size_phys.0.max(1) as u32, mon.size_phys.1.max(1) as u32),
            scale: (mon.scale as f32).max(0.5),
        }
    }
}

/// Prepares a live standalone tool HWND with process icon, borderless DWM suppression,
/// `WS_THICKFRAME` resize semantics, and custom rounded-edge `WM_NCHITTEST` hit-testing.
pub(crate) fn prepare_window(raw: isize) {
    if raw == 0 {
        return;
    }
    shell_win32::apply_process_icon_to_hwnd(raw);
    let hwnd = HWND(raw as *mut _);
    // SAFETY: Rune supplies a live HWND on its owning UI thread; the subclass holds no borrowed
    // state and removes itself on `WM_NCDESTROY`.
    unsafe {
        if shell_compositor::is_win11_or_newer() {
            let color = DWMWA_COLOR_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const color).cast(),
                size_of_val(&color) as u32,
            );
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        if (style & WS_THICKFRAME.0) == 0 {
            SetWindowLongPtrW(hwnd, GWL_STYLE, (style | WS_THICKFRAME.0) as isize);
        }
        if !SetWindowSubclass(hwnd, Some(resize_proc), 1, 0).as_bool() {
            shell_win32::log_warn("[nanodock-tools] Failed to install window resize hit testing");
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_FRAMECHANGED
                | SWP_NOOWNERZORDER,
        );
    }
}

/// Builds centered, borderless, resizable Rune [`WindowOptions`] for standalone tool windows.
#[must_use]
pub(crate) fn window_options(
    metrics: DisplayMetrics,
    logical: (f32, f32),
    minimum: (f32, f32),
    visible: bool,
    cascade: usize,
) -> WindowOptions {
    let scale = metrics.scale.max(0.5);
    let size = (
        (logical.0 * scale).round() as u32,
        (logical.1 * scale).round() as u32,
    );
    let offset = ((cascade % 6) as f32 * 26.0 * scale).round() as i32;
    let place = |origin: i32, available: u32, extent: u32| {
        let margin = available.saturating_sub(extent) as i32 / 2;
        origin + margin + offset.min(margin)
    };
    let pos = (
        place(metrics.monitor_origin.0, metrics.monitor_size_px.0, size.0),
        place(metrics.monitor_origin.1, metrics.monitor_size_px.1, size.1),
    );
    let mut options = WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(false)
        .resizable(true)
        .min_size(minimum)
        .position(pos)
        .visible(visible)
        .windows(|w| {
            w.tool_window(false)
                .skip_taskbar(false)
                .no_activate(false)
                .composition_topmost(false)
                .undecorated_shadow(false)
        });
    options.physical_size = Some(size);
    options
}

unsafe extern "system" fn resize_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: Runs on the HWND's UI thread until `WM_NCDESTROY` removes the subclass.
    unsafe {
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(resize_proc), id);
        } else if message == WM_NCHITTEST && !IsZoomed(hwnd).as_bool() {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                let x = i32::from(lparam.0 as i16);
                let y = i32::from((lparam.0 >> 16) as i16);
                if let Some(hit) = resize_hit(rect, x, y, GetDpiForWindow(hwnd)) {
                    return LRESULT(hit as isize);
                }
            }
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

fn resize_hit(rect: RECT, x: i32, y: i32, dpi: u32) -> Option<u32> {
    if !(rect.left..rect.right).contains(&x) || !(rect.top..rect.bottom).contains(&y) {
        return None;
    }
    let scale_dip = |dip: i32| (dip * dpi.max(96) as i32 + 48) / 96;
    let edge = scale_dip(8);
    let top_right_edge = scale_dip(5);
    let corner = scale_dip(16);
    let corner_diag = scale_dip(22);
    let left = x - rect.left;
    let right = rect.right - 1 - x;
    let top = y - rect.top;
    let bottom = rect.bottom - 1 - y;

    if left + top < corner_diag {
        return Some(HTTOPLEFT);
    }
    if left + bottom < corner_diag {
        return Some(HTBOTTOMLEFT);
    }
    if right + bottom < corner_diag {
        return Some(HTBOTTOMRIGHT);
    }
    if right < corner && top < corner && right.min(top) < top_right_edge {
        return Some(HTTOPRIGHT);
    }
    if left.min(right).min(top).min(bottom) >= edge {
        return None;
    }
    let caption_w = scale_dip(126);
    if right < caption_w && top < edge && top >= top_right_edge && right >= top_right_edge {
        return None;
    }
    Some(match (left < corner, right < corner, top < corner, bottom < corner) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => HTLEFT,
        (_, true, _, _) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        _ => HTBOTTOM,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_hit_handles_edges_corners_and_caption_strip() {
        let rect = RECT {
            left: -1600,
            top: -900,
            right: -100,
            bottom: -100,
        };
        assert_eq!(resize_hit(rect, -1599, -500, 168), Some(HTLEFT));
        assert_eq!(resize_hit(rect, -101, -500, 168), Some(HTRIGHT));
        assert_eq!(resize_hit(rect, -800, -899, 168), Some(HTTOP));
        assert_eq!(resize_hit(rect, -800, -101, 168), Some(HTBOTTOM));
        assert_eq!(resize_hit(rect, -110, -110, 96), Some(HTBOTTOMRIGHT));
        assert_eq!(resize_hit(rect, -115, -888, 96), None);
        assert_eq!(resize_hit(rect, -800, -500, 96), None);
    }
}
