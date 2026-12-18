//! Read-only Z-ordered enumeration of visible top-level application window rectangles for
//! NanoShot smart window snapping under Per-Monitor DPI V2 awareness.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};
use windows::core::BOOL;

use super::super::enumerate::{
    WindowFilterInput, is_shell_desktop_or_taskbar_class, is_taskbar_eligible_window,
    query_process_exe_and_aumid, read_dwm_cloaked, read_window_class,
    read_window_title_nonblocking,
};
use super::resize::ScreenRectPx;

/// Visible, non-minimized, non-cloaked top-level external application window rectangle in
/// physical screen pixels, ordered from topmost to bottommost Z-order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleWindowRect {
    pub hwnd: isize,
    pub title: String,
    pub rect: ScreenRectPx,
}

/// Enumerates visible, non-minimized (`!IsIconic`), non-cloaked (`DWMWA_CLOAKED == 0`),
/// taskbar-eligible top-level external application windows in Z-order from top to bottom.
///
/// Wraps the scan in [`crate::dpi::ThreadDpiAwarenessGuard::enter_per_monitor_v2`] so coordinates
/// on mixed-DPI multi-monitor setups are exact physical screen pixels without DPI virtualization.
/// Excludes windows belonging to the current process, any HWND listed in `ignore_hwnds`, desktop
/// and taskbar shell classes, and zero-area rectangles.
pub fn enumerate_visible_window_rects(ignore_hwnds: &[isize]) -> Vec<VisibleWindowRect> {
    let _dpi_guard = crate::dpi::ThreadDpiAwarenessGuard::enter_per_monitor_v2();
    let current_pid = unsafe { GetCurrentProcessId() };

    struct SnapScan<'a> {
        current_pid: u32,
        ignore_hwnds: &'a [isize],
        rects: Vec<VisibleWindowRect>,
    }

    unsafe extern "system" fn scan_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let scan = unsafe { &mut *(lparam.0 as *mut SnapScan<'_>) };
        let raw = hwnd.0 as isize;
        if raw == 0 || scan.ignore_hwnds.contains(&raw) {
            return BOOL(1);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }

        let mut host_pid: u32 = 0;
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut host_pid));
        }
        if host_pid == 0 || host_pid == scan.current_pid {
            return BOOL(1);
        }

        let cloaked = read_dwm_cloaked(hwnd);
        if cloaked != 0 {
            return BOOL(1);
        }

        let class_name = read_window_class(hwnd);
        if is_shell_desktop_or_taskbar_class(class_name.as_str()) {
            return BOOL(1);
        }

        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let has_owner = unsafe { GetWindow(hwnd, GW_OWNER) }
            .map(|h| !h.0.is_null())
            .unwrap_or(false);
        let filter = WindowFilterInput {
            is_visible: true,
            has_owner,
            ex_style,
            cloaked,
            is_own_process: false,
            class_name: &class_name,
        };
        if !is_taskbar_eligible_window(&filter) {
            return BOOL(1);
        }

        let mut rc = RECT::default();
        let got_ext = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut rc as *mut RECT as *mut c_void,
                size_of::<RECT>() as u32,
            )
        }
        .is_ok();
        if !got_ext && unsafe { GetWindowRect(hwnd, &mut rc) }.is_err() {
            return BOOL(1);
        }
        let rect = ScreenRectPx::new(rc.left, rc.top, rc.right, rc.bottom);
        if rect.is_empty() {
            return BOOL(1);
        }

        let title = read_window_title_nonblocking(hwnd);
        scan.rects.push(VisibleWindowRect {
            hwnd: raw,
            title,
            rect,
        });
        BOOL(1)
    }

    let mut scan = SnapScan {
        current_pid,
        ignore_hwnds,
        rects: Vec::with_capacity(16),
    };
    unsafe {
        let _ = EnumWindows(
            Some(scan_proc),
            LPARAM(&mut scan as *mut SnapScan<'_> as isize),
        );
    }
    scan.rects
}

/// Returns the topmost (first in Z-order) non-empty visible window rectangle containing physical
/// screen point `(x, y)`, if any.
pub fn find_window_rect_at_point(
    rects: &[VisibleWindowRect],
    x: i32,
    y: i32,
) -> Option<&VisibleWindowRect> {
    rects
        .iter()
        .find(|item| !item.rect.is_empty() && item.rect.contains_point(x, y))
}

/// Resolves a concise human-readable application name for an external window handle `hwnd`
/// using the cached process image lookup (e.g. `Code.exe` -> `"VS Code"`).
pub fn resolve_window_app_name(hwnd: isize) -> Option<String> {
    if hwnd == 0 {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    let (exe_path, _) = query_process_exe_and_aumid(pid);
    let stem = exe_path?
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    Some(friendly_app_display_name(&stem))
}

fn friendly_app_display_name(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "code" | "code - insiders" => "VS Code".to_owned(),
        "chrome" => "Chrome".to_owned(),
        "msedge" => "Edge".to_owned(),
        "firefox" => "Firefox".to_owned(),
        "arc" => "Arc".to_owned(),
        "windowsterminal" => "Terminal".to_owned(),
        "powershell" | "pwsh" => "PowerShell".to_owned(),
        "cmd" => "Command Prompt".to_owned(),
        "wechat" | "weixin" => "微信".to_owned(),
        "qq" => "QQ".to_owned(),
        "feishu" | "lark" => "飞书".to_owned(),
        "dingtalk" => "钉钉".to_owned(),
        "explorer" => "Explorer".to_owned(),
        "notepad" => "Notepad".to_owned(),
        "figma" => "Figma".to_owned(),
        "slack" => "Slack".to_owned(),
        "discord" => "Discord".to_owned(),
        "notion" => "Notion".to_owned(),
        "obsidian" => "Obsidian".to_owned(),
        _ => stem.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_win(hwnd: isize, title: &str, l: i32, t: i32, r: i32, b: i32) -> VisibleWindowRect {
        VisibleWindowRect {
            hwnd,
            title: title.to_owned(),
            rect: ScreenRectPx::new(l, t, r, b),
        }
    }

    #[test]
    fn find_window_rect_at_point_returns_topmost_z_order_hit() {
        let rects = vec![
            mk_win(1, "Empty Top", 0, 0, 0, 500),
            mk_win(2, "Front Dialog", 200, 100, 600, 400),
            mk_win(3, "Back Browser", 0, 0, 1280, 720),
            mk_win(4, "Left Monitor Window", -1920, 0, -100, 1080),
        ];

        // Inside overlap of Front Dialog and Back Browser -> picks Front Dialog (higher Z-order).
        let hit_overlap = find_window_rect_at_point(&rects, 300, 200).expect("overlap hit");
        assert_eq!(hit_overlap.hwnd, 2);
        assert_eq!(hit_overlap.title, "Front Dialog");

        // Top-left edge inclusive, right/bottom edges exclusive (matches ScreenRectPx::contains_point).
        assert_eq!(find_window_rect_at_point(&rects, 200, 100).map(|w| w.hwnd), Some(2));
        assert_eq!(find_window_rect_at_point(&rects, 600, 400).map(|w| w.hwnd), Some(3));

        // Outside Front Dialog but inside Back Browser -> picks Back Browser.
        assert_eq!(find_window_rect_at_point(&rects, 50, 50).map(|w| w.hwnd), Some(3));

        // Negative virtual-desktop coordinates on a left secondary monitor.
        assert_eq!(find_window_rect_at_point(&rects, -500, 300).map(|w| w.hwnd), Some(4));

        // Outside all windows -> None.
        assert!(find_window_rect_at_point(&rects, 2000, 2000).is_none());
        assert!(find_window_rect_at_point(&[], 100, 100).is_none());
    }

    #[test]
    fn enumerate_visible_window_rects_returns_non_empty_valid_rects() {
        let rects = enumerate_visible_window_rects(&[]);
        for item in &rects {
            assert_ne!(item.hwnd, 0);
            assert!(!item.rect.is_empty());
        }
    }
}
