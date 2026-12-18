//! Explorer taskbar HWND discovery, PID ownership validation, and class-name matching.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetShellWindow, GetWindowThreadProcessId, IsWindow,
};
use windows::core::{PCWSTR, w};

#[inline]
pub(crate) fn is_own_process_hwnd(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid != 0 && pid == unsafe { GetCurrentProcessId() }
}

/// Returns `true` when `path` refers to Windows' `explorer.exe` shell binary.
pub(crate) fn is_explorer_exe_path(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))
}

pub(in crate::explorer_guard) fn is_explorer_exe_hwnd(hwnd: HWND) -> bool {
    if hwnd.0.is_null() || is_own_process_hwnd(hwnd) {
        return false;
    }
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return false;
    }
    crate::window_tracker::query_process_exe_and_aumid(pid)
        .0
        .as_deref()
        .is_some_and(is_explorer_exe_path)
}

/// Returns the Explorer PID owning Windows' desktop shell window (`GetShellWindow()`),
/// excluding our own process so tray discovery never accidentally targets proxy windows or
/// non-Explorer hosts.
pub fn shell_owner_pid() -> Option<u32> {
    let shell_hwnd = unsafe { GetShellWindow() };
    if shell_hwnd.0.is_null() || !unsafe { IsWindow(Some(shell_hwnd)) }.as_bool() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(shell_hwnd, Some(&mut pid));
    }
    if pid != 0 && pid != unsafe { GetCurrentProcessId() } {
        Some(pid)
    } else {
        None
    }
}

pub(in crate::explorer_guard) fn is_valid_explorer_tray_hwnd(
    hwnd: HWND,
    expected_shell_pid: Option<u32>,
) -> bool {
    if hwnd.0.is_null() || is_own_process_hwnd(hwnd) {
        return false;
    }
    if let Some(shell_pid) = expected_shell_pid {
        let mut pid: u32 = 0;
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        return pid == shell_pid;
    }
    true
}

/// Finds Windows Explorer's primary taskbar (`Shell_TrayWnd`), validating Explorer's
/// `GetShellWindow()` PID (with `explorer.exe` binary-name fallback when `GetShellWindow()` PID
/// temporarily diverges) and skipping any `Shell_TrayWnd` proxy window owned by us.
pub fn find_explorer_primary_tray_hwnd() -> Option<HWND> {
    let expected_pid = shell_owner_pid();
    let mut prev: Option<HWND> = None;
    let mut fallback: Option<HWND> = None;
    let mut guard_iters = 0usize;
    unsafe {
        while guard_iters < 64 {
            guard_iters += 1;
            let Ok(h) = FindWindowExW(None, prev, w!("Shell_TrayWnd"), PCWSTR::null()) else {
                break;
            };
            if h.0.is_null() {
                break;
            }
            if is_valid_explorer_tray_hwnd(h, expected_pid) {
                return Some(h);
            }
            if fallback.is_none() && expected_pid.is_some() && is_explorer_exe_hwnd(h) {
                fallback = Some(h);
            }
            prev = Some(h);
        }
    }
    fallback
}

#[inline]
pub(in crate::explorer_guard) fn utf16_eq_ascii(units: &[u16], ascii: &str) -> bool {
    units.len() == ascii.len()
        && units
            .iter()
            .zip(ascii.bytes())
            .all(|(&u, b)| u == u16::from(b))
}

pub(in crate::explorer_guard) fn is_tray_window_class(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut buf = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return false;
    }
    let slice = &buf[..len];
    utf16_eq_ascii(slice, "Shell_TrayWnd") || utf16_eq_ascii(slice, "Shell_SecondaryTrayWnd")
}

/// Verifies that an untracked top-level window is a genuine Windows Explorer taskbar
/// (`Shell_TrayWnd` or `Shell_SecondaryTrayWnd` owned by `shell_owner_pid()` or `explorer.exe`),
/// rejecting own-process proxy windows and third-party class-name spoofs.
pub(crate) fn is_discoverable_explorer_tray_hwnd(hwnd: HWND) -> bool {
    if !is_tray_window_class(hwnd) {
        return false;
    }
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 || pid == crate::window_tracker::current_process_id_cached() {
        return false;
    }
    if let Some(shell_pid) = shell_owner_pid()
        && pid == shell_pid
    {
        return true;
    }
    is_explorer_exe_hwnd(hwnd)
}
