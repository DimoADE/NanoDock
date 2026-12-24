//! Self-contained Win32 & Rune window helpers for NanoArchive (zero `shell-app` dependency).

use nano_i18n::UiLocale;
use rune::raw_window_handle::RawWindowHandle;
use rune::{AppHandle, WindowHandle, WindowOptions};
use shell_compositor::get_hwnd_dpi_scale;
use shell_ui::{MENUBAR_HEIGHT_DIP, TOAST_BANNER_MARGIN_RIGHT_DIP, TOAST_BANNER_TOP_GAP_DIP};
use shell_win32::SystemLocale;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT,
    HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsWindow, IsZoomed,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPos, WM_NCDESTROY, WM_NCHITTEST, WS_EX_LAYERED, WS_THICKFRAME,
};

use crate::ui::{
    NANOARCHIVE_HUD_CARD_WIDTH_DIP, NANOARCHIVE_HUD_SHADOW_MARGIN_DIP, NANOARCHIVE_HUD_SIZE,
};

use super::bridge::ArchiveHostDisplayMetrics;

/// Extracts the raw Win32 `HWND` integer value from a Rune [`WindowHandle`].
pub fn extract_win32_hwnd(handle: &WindowHandle) -> Option<isize> {
    handle
        .with_raw_handle(|raw| match raw.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Brings an existing NanoArchive window to the foreground, restoring it first if minimized,
/// without triggering synthetic `SendInput` Alt pulses.
pub fn present_window_handle<S: 'static>(handle: &AppHandle<S>, hwnd: isize) {
    if hwnd != 0 && shell_win32::is_live_window(hwnd) {
        let _ = shell_win32::restore_window_preserve_others(hwnd);
        handle.show();
        return;
    }
    handle.open();
    handle.show();
}

/// Converts a detected [`SystemLocale`] to [`UiLocale`].
#[must_use]
pub const fn system_to_ui_locale(locale: SystemLocale) -> UiLocale {
    match locale {
        SystemLocale::ZhCn => UiLocale::ZhCn,
        SystemLocale::ZhTw => UiLocale::ZhTw,
        SystemLocale::ZhHk => UiLocale::ZhHk,
        SystemLocale::EnUs => UiLocale::EnUs,
    }
}

/// Builds centered, borderless, resizable Rune [`WindowOptions`] for `"archive"` and
/// `"archive_wizard"`.
pub fn standalone_window_options(
    metrics: ArchiveHostDisplayMetrics,
    logical: (f32, f32),
    minimum: (f32, f32),
    visible: bool,
    headless: bool,
) -> WindowOptions {
    let scale = metrics.scale.max(0.5);
    let w = (logical.0 * scale).round() as u32;
    let h = (logical.1 * scale).round() as u32;
    let x = metrics.monitor_origin.0 + metrics.monitor_size_px.0.saturating_sub(w) as i32 / 2;
    let y = metrics.monitor_origin.1 + metrics.monitor_size_px.1.saturating_sub(h) as i32 / 2;
    let mut opts = WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(false)
        .resizable(true)
        .min_size(minimum)
        .position((x, y))
        .visible(visible)
        .windows(|win| {
            win.tool_window(false)
                .skip_taskbar(false)
                .no_activate(false)
                .composition_topmost(false)
                .undecorated_shadow(false)
        });
    opts.physical_size = (!headless).then_some((w, h));
    opts
}

/// Builds top-right notification-lane [`WindowOptions`] for the Liquid Glass `"archive_hud"`.
pub fn hud_window_options(
    metrics: ArchiveHostDisplayMetrics,
    visible: bool,
    headless: bool,
) -> WindowOptions {
    let scale = metrics.scale.max(0.5);
    let w_px = (NANOARCHIVE_HUD_SIZE.0 * scale).round() as u32;
    let h_px = (NANOARCHIVE_HUD_SIZE.1 * scale).round() as u32;
    let card_w_px = (NANOARCHIVE_HUD_CARD_WIDTH_DIP * scale).round() as i32;
    let margin_right_px = (TOAST_BANNER_MARGIN_RIGHT_DIP * scale).round() as i32;
    let top_inset_px = ((MENUBAR_HEIGHT_DIP + TOAST_BANNER_TOP_GAP_DIP) * scale).round() as i32;
    let shadow_px = (NANOARCHIVE_HUD_SHADOW_MARGIN_DIP * scale).round() as i32;

    // Align the visible Liquid Glass card with the top-right system notification lane:
    // right edge at `monitor_right - 16pt`, top edge at `monitor_top + menubar + 12pt`,
    // then expand outward by the transparent `36pt` shadow breathing margin.
    let card_left =
        metrics.monitor_origin.0 + (metrics.monitor_size_px.0 as i32) - margin_right_px - card_w_px;
    let card_top = metrics.monitor_origin.1 + top_inset_px;
    let win_x = (card_left - shadow_px).max(metrics.monitor_origin.0);
    let win_y = (card_top - shadow_px).max(metrics.monitor_origin.1);
    let mut opts = WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(true)
        .resizable(false)
        .position((win_x, win_y))
        .visible(visible)
        .windows(|w| {
            w.tool_window(true)
                .skip_taskbar(true)
                .no_activate(true)
                .composition_topmost(true)
                .undecorated_shadow(false)
        });
    opts.physical_size = (!headless).then_some((w_px, h_px));
    opts
}

/// Strips `WS_EX_LAYERED` (Gate 17) and installs borderless resize hit-testing on resizable
/// NanoArchive HWNDs (`archive` and `archive_wizard`) when not already prepared by the host.
pub fn prepare_archive_hwnd(hwnd: isize, host_prepared: bool) {
    if hwnd == 0 {
        return;
    }
    if !host_prepared {
        prepare_resizable_borderless_hwnd(hwnd);
    }
    strip_layered_style(hwnd);
}

/// Strips `WS_EX_LAYERED` (Gate 17) without adding resize handles (used for the fixed-size HUD).
pub fn strip_layered_style(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let hwnd_win = HWND(hwnd as *mut _);
    // SAFETY: `IsWindow` validates `hwnd_win` before modifying extended styles.
    unsafe {
        if !IsWindow(Some(hwnd_win)).as_bool() {
            return;
        }
        let ex_style = GetWindowLongPtrW(hwnd_win, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_LAYERED.0) != 0 {
            SetWindowLongPtrW(hwnd_win, GWL_EXSTYLE, (ex_style & !WS_EX_LAYERED.0) as isize);
        }
    }
}

fn prepare_resizable_borderless_hwnd(raw: isize) {
    shell_win32::apply_process_icon_to_hwnd(raw);
    let hwnd = HWND(raw as *mut _);
    // SAFETY: Rune supplies a live HWND on its owning UI thread; the subclass callback owns no
    // borrowed state and removes itself on `WM_NCDESTROY`.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        if (style & WS_THICKFRAME.0) == 0 {
            SetWindowLongPtrW(hwnd, GWL_STYLE, (style | WS_THICKFRAME.0) as isize);
        }
        let _ = SetWindowSubclass(hwnd, Some(archive_resize_proc), 1, 0);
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

unsafe extern "system" fn archive_resize_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: Runs on the HWND's UI thread until `WM_NCDESTROY`.
    unsafe {
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(archive_resize_proc), id);
        } else if message == WM_NCHITTEST && !IsZoomed(hwnd).as_bool() {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                let x = i32::from(lparam.0 as i16);
                let y = i32::from((lparam.0 >> 16) as i16);
                let dpi = (get_hwnd_dpi_scale(hwnd.0 as isize).max(0.5) * 96.0).round() as u32;
                if let Some(hit) = resize_hit(rect, x, y, dpi) {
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
