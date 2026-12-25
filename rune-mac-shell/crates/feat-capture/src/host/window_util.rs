//! Self-contained Win32 & Rune window handle utilities for `feat-capture` (zero `shell-app`
//! dependency).

use rune::WindowHandle;
use rune::raw_window_handle::RawWindowHandle;

/// Extracts the raw Win32 `HWND` integer value from a Rune [`WindowHandle`].
#[must_use]
pub(crate) fn extract_win32_hwnd(handle: &WindowHandle) -> Option<isize> {
    handle
        .with_raw_handle(|raw| match raw.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}
