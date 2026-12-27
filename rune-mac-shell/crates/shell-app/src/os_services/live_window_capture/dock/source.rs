use std::ffi::c_void;
use std::mem::size_of;

use windows::Graphics::{Capture::GraphicsCaptureItem, SizeInt32};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, FindWindowW, GW_HWNDNEXT, GW_HWNDPREV, GWL_EXSTYLE, GetClassNameW,
    GetLayeredWindowAttributes, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, LWA_ALPHA, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows_core::{BOOL, PCWSTR, w};

use super::super::frame::query_window_raw_and_extended_rects;
use super::Target;
use super::crop::{crop_rect, effective_lens};

/// Small pixel tolerance on glass pill edges so maximized/snapped windows whose DWM extended
/// frame stops a few pixels shy of the outer pill edge stay eligible and are smoothly clamped.
const LENS_EDGE_TOLERANCE_PX: i32 = 4;
const MAX_ZORDER_WALK_STEPS: usize = 4096;
/// Upper bound on trailing desktop sibling hops when checking for classic Win10/23H2 split `WorkerW` hosts.
const MAX_DESKTOP_SIBLING_SCAN_STEPS: usize = 64;
/// Upper bound on concurrent WGC window layers in a multi-window composite behind the Dock.
const MAX_COMPOSITE_WINDOWS: usize = 4;
/// `LWA_ALPHA` threshold at or below which a layered window is treated as visually transparent
/// (e.g. `alpha = 0` or `alpha = 1` edge-trigger helper windows such as `USBCrossShare`).
const INVISIBLE_LAYERED_ALPHA_MAX: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Monitor,
    /// Fast path: one topmost visible external window behind the Dock covers the entire glass pill.
    Window { hwnd: isize },
    /// True multi-layer background behind the Dock when wallpaper or multiple/partial windows are
    /// visible behind the glass pill. `windows` is ordered **back-to-front** (bottom-most first).
    Composite {
        wallpaper: Option<isize>,
        windows: Vec<isize>,
    },
}

pub(super) enum OpenedSource {
    Monitor {
        item: GraphicsCaptureItem,
        size: SizeInt32,
        crop: [u32; 4],
    },
}

pub(super) fn rect_intersects_lens(rect: RECT, lens: [i32; 4]) -> bool {
    rect.right > lens[0] && rect.bottom > lens[1] && rect.left < lens[2] && rect.top < lens[3]
}

pub(super) fn covers_lens(rect: RECT, lens: [i32; 4]) -> bool {
    rect.left <= lens[0].saturating_add(LENS_EDGE_TOLERANCE_PX)
        && rect.top <= lens[1].saturating_add(LENS_EDGE_TOLERANCE_PX)
        && rect.right >= lens[2].saturating_sub(LENS_EDGE_TOLERANCE_PX)
        && rect.bottom >= lens[3].saturating_sub(LENS_EDGE_TOLERANCE_PX)
}

fn is_dwm_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok();
    ok && cloaked != 0
}

pub(super) fn should_skip_layered_overlay(
    ex_style: u32,
    lwa: Option<(u32, u8)>,
) -> bool {
    if (ex_style & WS_EX_LAYERED.0) == 0 {
        return false;
    }
    // Click-through layered windows are visual overlays/HUDs/edge triggers, never solid app backs.
    if (ex_style & WS_EX_TRANSPARENT.0) != 0 {
        return true;
    }
    match lwa {
        Some((flags, alpha)) => (flags & LWA_ALPHA.0) != 0 && alpha <= INVISIBLE_LAYERED_ALPHA_MAX,
        // `UpdateLayeredWindow` per-pixel alpha non-activating tool overlays (shadows, hints).
        None => (ex_style & WS_EX_TOOLWINDOW.0) != 0 && (ex_style & WS_EX_NOACTIVATE.0) != 0,
    }
}

fn is_non_occluding_layered(hwnd: HWND) -> bool {
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if (ex_style & WS_EX_LAYERED.0) == 0 {
        return false;
    }
    if (ex_style & WS_EX_TRANSPARENT.0) != 0 {
        return true;
    }
    let mut color = COLORREF(0);
    let mut alpha: u8 = 255;
    let mut flags = Default::default();
    let lwa = unsafe {
        GetLayeredWindowAttributes(hwnd, Some(&mut color), Some(&mut alpha), Some(&mut flags))
    }
    .ok()
    .map(|()| (flags.0, alpha));
    should_skip_layered_overlay(ex_style, lwa)
}

fn read_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn read_window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

/// Excludes NanoDock's own shell overlay surfaces (including lingering cross-PID or secondary
/// instances) so the Dock Liquid Glass backdrop never captures another Dock surface and creates
/// mirrored icon reflections.
pub(super) fn is_nanodock_shell_overlay_title(title: &str) -> bool {
    matches!(
        title,
        "NanoDock"
            | "Rune Dock"
            | "Rune MenuBar"
            | "Rune Popover"
            | "Rune Spotlight"
            | "Rune Apps Launcher"
            | "Rune Desktop Widgets"
            | "Rune Volume HUD"
            | "Rune Toast Banner"
            | "NanoIsland"
    )
}

fn is_non_occluding_transient_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "SysShadow"
            | "tooltips_class32"
            | "IME"
            | "Default IME"
            | "MSCTFIME UI"
            | "CiceroUIWndFrame"
            | "ApplicationFrameInputSinkWindow"
            | "EdgeUiInputTopWndClass"
            | "PseudoConsoleWindow"
            | "Shell_Dim"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "#32768"
    )
}

fn is_desktop_wallpaper_class(class_name: &str) -> bool {
    matches!(class_name, "Progman" | "WorkerW")
}

/// Pure predicate identifying a visible third-party live wallpaper child window hosted inside
/// `Progman` or `WorkerW` (e.g. Wallpaper Engine `WPEDesktopDX11Window`, Lively Wallpaper,
/// Sucrose) that overlaps `lens`.
///
/// Native Explorer desktop windows (`SHELLDLL_DefView`, `SysListView32`, `WorkerW`, etc.) share
/// `desktop_pid` and are ignored; NanoDock's own windows share `self_pid` and are also ignored.
pub(super) fn is_live_wallpaper_child_candidate(
    child_pid: u32,
    desktop_pid: u32,
    self_pid: u32,
    class_name: &str,
    rect: RECT,
    lens: [i32; 4],
) -> bool {
    if child_pid == 0 || child_pid == desktop_pid || child_pid == self_pid {
        return false;
    }
    if is_non_occluding_transient_class(class_name) || is_desktop_wallpaper_class(class_name) {
        return false;
    }
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return false;
    }
    rect_intersects_lens(rect, lens)
}

struct LiveWallpaperProbeCtx {
    desktop_pid: u32,
    self_pid: u32,
    lens: [i32; 4],
    found: bool,
}

unsafe extern "system" fn enum_live_wallpaper_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let ctx = unsafe { &mut *(lparam.0 as *mut LiveWallpaperProbeCtx) };
        if ctx.found {
            return BOOL(0);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut child_pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut child_pid)) };
        if child_pid == 0 || child_pid == ctx.desktop_pid || child_pid == ctx.self_pid {
            return BOOL(1);
        }
        if is_dwm_cloaked(hwnd) {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
            return BOOL(1);
        }
        let class_name = read_class_name(hwnd);
        if is_live_wallpaper_child_candidate(
            child_pid,
            ctx.desktop_pid,
            ctx.self_pid,
            &class_name,
            rect,
            ctx.lens,
        ) {
            ctx.found = true;
            return BOOL(0);
        }
        BOOL(1)
    }))
    .unwrap_or(BOOL(0))
}

fn desktop_host_has_live_wallpaper_child(host: HWND, lens: [i32; 4], self_pid: u32) -> bool {
    if host.0.is_null() || !unsafe { IsWindowVisible(host) }.as_bool() {
        return false;
    }
    let mut desktop_pid = 0u32;
    unsafe { GetWindowThreadProcessId(host, Some(&mut desktop_pid)) };
    if desktop_pid == 0 {
        return false;
    }
    let mut ctx = LiveWallpaperProbeCtx {
        desktop_pid,
        self_pid,
        lens,
        found: false,
    };
    let _ = unsafe {
        EnumChildWindows(
            Some(host),
            Some(enum_live_wallpaper_child_proc),
            LPARAM((&mut ctx as *mut LiveWallpaperProbeCtx) as isize),
        )
    };
    ctx.found
}

/// Detects whether a third-party live wallpaper engine (Wallpaper Engine, Lively, Sucrose, etc.)
/// is actively rendering behind `lens` under either:
/// - Windows 11 24H2+ `Progman -> WorkerW (WS_CHILD) -> WPEDesktopDX11Window`, or
/// - Windows 10 / 11 23H2 split top-level `WorkerW` behind the `SHELLDLL_DefView` `WorkerW`.
///
/// Static `IDesktopWallpaper` reads the hidden native Windows wallpaper file and cannot see these
/// cross-process `WS_CHILD | WS_EX_NOREDIRECTIONBITMAP` swapchains (which WGC `CreateForWindow`
/// also rejects with `E_INVALIDARG`). Returning `true` lets the Dock/Overlay yield to Windows
/// DirectComposition `HostBackdropController`, compositing the real live wallpaper at native VSync
/// while keeping `allow_screenshots = true` and zero desktop icon flicker.
fn detect_live_wallpaper_for_lens(
    encountered_desktop: Option<isize>,
    progman: Option<isize>,
    lens: [i32; 4],
    self_pid: u32,
) -> bool {
    let mut hosts: Vec<isize> = Vec::with_capacity(4);
    let push_unique = |list: &mut Vec<isize>, raw: isize| {
        if raw != 0 && !list.contains(&raw) {
            list.push(raw);
        }
    };
    if let Some(first) = encountered_desktop {
        push_unique(&mut hosts, first);
        // Walk trailing siblings at the bottom of Z-order to catch Win10/23H2 split `WorkerW`
        // placed behind the `SHELLDLL_DefView` `WorkerW`.
        let mut cursor = HWND(first as *mut c_void);
        for _ in 0..MAX_DESKTOP_SIBLING_SCAN_STEPS {
            let Ok(next) = (unsafe { GetWindow(cursor, GW_HWNDNEXT) }) else {
                break;
            };
            cursor = next;
            if cursor.0.is_null() {
                break;
            }
            if !unsafe { IsWindowVisible(cursor) }.as_bool() {
                continue;
            }
            let cls = read_class_name(cursor);
            if is_desktop_wallpaper_class(&cls) {
                push_unique(&mut hosts, cursor.0 as isize);
            }
        }
    }
    if let Some(pm) = progman {
        push_unique(&mut hosts, pm);
    }
    hosts
        .into_iter()
        .any(|raw| desktop_host_has_live_wallpaper_child(HWND(raw as *mut c_void), lens, self_pid))
}

#[derive(Clone, Copy, Debug)]
struct ZOrderCandidate {
    hwnd: isize,
    visible: RECT,
    is_desktop: bool,
}

fn plan_zorder_scene(
    lens: [i32; 4],
    candidates_front_to_back: &[ZOrderCandidate],
    fallback_desktop: Option<isize>,
    live_wallpaper_visible: bool,
) -> Option<Source> {
    let mut front_to_back_windows: Vec<isize> = Vec::new();
    let mut desktop_hwnd: Option<isize> = None;
    let mut covered_by_base = false;

    for candidate in candidates_front_to_back {
        if candidate.is_desktop {
            desktop_hwnd = Some(candidate.hwnd);
            break;
        }
        if !rect_intersects_lens(candidate.visible, lens) {
            continue;
        }
        if covers_lens(candidate.visible, lens) {
            if front_to_back_windows.is_empty() {
                return Some(Source::Window {
                    hwnd: candidate.hwnd,
                });
            }
            // Keep up to `MAX_COMPOSITE_WINDOWS - 1` topmost partial overlays plus this full base.
            front_to_back_windows.truncate(MAX_COMPOSITE_WINDOWS - 1);
            front_to_back_windows.push(candidate.hwnd);
            covered_by_base = true;
            break;
        }
        if front_to_back_windows.len() < MAX_COMPOSITE_WINDOWS {
            front_to_back_windows.push(candidate.hwnd);
        }
    }

    // Reverse to back-to-front draw order for GPU compositing.
    front_to_back_windows.reverse();
    let wallpaper = if covered_by_base {
        None
    } else {
        if live_wallpaper_visible {
            // Desktop background is exposed behind `lens` and owned by a live wallpaper engine
            // (e.g. Wallpaper Engine). Yield to DirectComposition `HostBackdropController` so
            // DWM composites the real animated wallpaper (plus any partial windows) instead of
            // overwriting it with the hidden native Windows static wallpaper file.
            return None;
        }
        desktop_hwnd.or(fallback_desktop)
    };
    if wallpaper.is_none() && front_to_back_windows.is_empty() {
        return None;
    }
    Some(Source::Composite {
        wallpaper,
        windows: front_to_back_windows,
    })
}

fn find_progman_hwnd() -> Option<isize> {
    let hwnd = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.ok()?;
    (!hwnd.0.is_null()).then_some(hwnd.0 as isize)
}

/// Returns `true` when any visible, non-transient external application window sits **above**
/// `target_hwnd` in Win32 Z-order (`GW_HWNDPREV`) and overlaps `lens`. Used by `wallpaper_only`
/// surfaces (Desktop Widgets) so live-wallpaper `Source::Monitor` capture activates ONLY when the
/// live wallpaper is unobstructed behind the cards and yields immediately when an app covers them.
fn has_overlying_window_for_lens(target_hwnd: isize, lens: [i32; 4], self_pid: u32) -> bool {
    if target_hwnd == 0 {
        return true;
    }
    let mut hwnd = HWND(target_hwnd as *mut c_void);
    for _ in 0..MAX_ZORDER_WALK_STEPS {
        let Ok(prev) = (unsafe { GetWindow(hwnd, GW_HWNDPREV) }) else {
            break;
        };
        hwnd = prev;
        if hwnd.0.is_null() {
            break;
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            continue;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0
            || (pid == self_pid && !shell_win32::is_own_app_window(hwnd.0 as isize))
        {
            continue;
        }
        if is_dwm_cloaked(hwnd) || is_non_occluding_layered(hwnd) {
            continue;
        }
        let class_name = read_class_name(hwnd);
        if is_non_occluding_transient_class(&class_name)
            || is_desktop_wallpaper_class(&class_name)
        {
            continue;
        }
        if is_nanodock_shell_overlay_title(&read_window_title(hwnd)) {
            continue;
        }
        let Some((_, visible)) = query_window_raw_and_extended_rects(hwnd) else {
            continue;
        };
        if visible.right <= visible.left || visible.bottom <= visible.top {
            continue;
        }
        if rect_intersects_lens(visible, lens) {
            return true;
        }
    }
    false
}

impl Source {
    /// Monitor capture needs display exclusion. With screenshots allowed, walk the Z-order
    /// immediately behind the Dock and build the true visual background covering the glass pill
    /// (single-window fast path, desktop wallpaper, or multi-window GPU composite) regardless of
    /// which window currently holds keyboard focus.
    pub(super) fn resolve(target: Target) -> Option<Self> {
        if target.wallpaper_only {
            // Desktop-layer surfaces (e.g. Desktop Widgets) sit strictly below all normal and
            // fullscreen app windows. For static wallpapers they render straight from
            // `IDesktopWallpaper` without ever capturing overlying app windows. When a third-party
            // live wallpaper engine (Wallpaper Engine / Lively / Sucrose) owns the desktop, allow
            // `Source::Monitor` ONLY while `!allow_screenshots` and ZERO external app windows
            // overlap `lens`, yielding cleanly to DWM `HostBackdrop` the moment any app overlaps.
            let lens = effective_lens(target);
            let progman = find_progman_hwnd();
            let self_pid = std::process::id();
            if detect_live_wallpaper_for_lens(progman, progman, lens, self_pid) {
                if !target.allow_screenshots
                    && !has_overlying_window_for_lens(target.hwnd, lens, self_pid)
                {
                    return Some(Self::Monitor);
                }
                return None;
            }
            return Some(Self::Composite {
                wallpaper: progman.or(Some(target.hwnd)),
                windows: Vec::new(),
            });
        }
        if !target.allow_screenshots {
            return Some(Self::Monitor);
        }
        if target.hwnd == 0 {
            return None;
        }
        let lens = effective_lens(target);
        let self_pid = std::process::id();
        let mut hwnd = HWND(target.hwnd as *mut c_void);
        let mut candidates = Vec::new();
        for _ in 0..MAX_ZORDER_WALK_STEPS {
            let Ok(next) = (unsafe { GetWindow(hwnd, GW_HWNDNEXT) }) else {
                break;
            };
            hwnd = next;
            if hwnd.0.is_null() {
                break;
            }
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
                continue;
            }
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid == 0
                || (pid == self_pid && !shell_win32::is_own_app_window(hwnd.0 as isize))
            {
                continue;
            }
            if is_dwm_cloaked(hwnd) || is_non_occluding_layered(hwnd) {
                continue;
            }
            let Some((_, visible)) = query_window_raw_and_extended_rects(hwnd) else {
                continue;
            };
            if visible.right <= visible.left || visible.bottom <= visible.top {
                continue;
            }
            if !rect_intersects_lens(visible, lens) {
                continue;
            }
            let class_name = read_class_name(hwnd);
            if is_non_occluding_transient_class(&class_name) {
                continue;
            }
            if is_nanodock_shell_overlay_title(&read_window_title(hwnd)) {
                continue;
            }
            let is_desktop = is_desktop_wallpaper_class(&class_name);
            candidates.push(ZOrderCandidate {
                hwnd: hwnd.0 as isize,
                visible,
                is_desktop,
            });
            if is_desktop || covers_lens(visible, lens) {
                break;
            }
        }
        let covered_by_app = candidates
            .iter()
            .any(|c| !c.is_desktop && covers_lens(c.visible, lens));
        let encountered_desktop = candidates.iter().find(|c| c.is_desktop).map(|c| c.hwnd);
        let progman = find_progman_hwnd();
        let live_wallpaper_visible = !covered_by_app
            && detect_live_wallpaper_for_lens(encountered_desktop, progman, lens, self_pid);
        plan_zorder_scene(lens, &candidates, progman, live_wallpaper_visible)
    }

    pub(super) fn open(&self, target: Target) -> Result<OpenedSource, String> {
        let win_error = |e: windows_core::Error| e.to_string();
        let interop = windows_core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(win_error)?;
        match self {
            Self::Monitor => {
                // A newly opened or migrating popover may still be on the old
                // display while the UI thread queues its position and resize.
                let bounds = RECT {
                    left: target.pos.0,
                    top: target.pos.1,
                    right: target.pos.0.saturating_add(target.size.0),
                    bottom: target.pos.1.saturating_add(target.size.1),
                };
                let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL) };
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                    return Err("monitor unavailable".into());
                }
                let item: GraphicsCaptureItem =
                    unsafe { interop.CreateForMonitor(monitor) }.map_err(win_error)?;
                let size = item.Size().map_err(win_error)?;
                let origin = (info.rcMonitor.left, info.rcMonitor.top);
                let crop = crop_rect(target, origin, (size.Width, size.Height))
                    .ok_or("invalid Dock crop")?;
                Ok(OpenedSource::Monitor { item, size, crop })
            }
            Self::Window { .. } | Self::Composite { .. } => {
                Err("window and composite sources use persistent GPU compositor".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rc(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn screenshots_require_pill_coverage_even_on_secondary_displays() {
        let target = Target {
            hwnd: 1,
            active: true,
            allow_screenshots: true,
            wallpaper_only: false,
            pos: (-1200, 900),
            size: (1000, 180),
            lens: [-1160, 1000, -240, 1070],
        };
        let lens = effective_lens(target);
        let mut rect = rc(-1920, 950, 0, 1070);
        assert!(covers_lens(rect, lens));
        // Still covered within the 4px edge clamp tolerance.
        rect.bottom = 1066;
        assert!(covers_lens(rect, lens));
        // Beyond tolerance, rejected for single-window fast path.
        rect.bottom = 1065;
        assert!(!covers_lens(rect, lens));

        assert!(!rect_intersects_lens(rc(-1920, 0, 0, 900), lens));

        let hidden = Target {
            allow_screenshots: false,
            ..target
        };
        assert!(matches!(Source::resolve(hidden), Some(Source::Monitor)));
    }

    #[test]
    fn zorder_scene_picks_real_background_across_focus_partial_split_and_desktop() {
        let lens = [720, 2040, 3120, 2152];
        // 1. Focused floating app above Dock + maximized browser behind -> single-window fast path.
        let candidates = [
            ZOrderCandidate {
                hwnd: 10,
                visible: rc(688, 375, 3145, 1954),
                is_desktop: false,
            },
            ZOrderCandidate {
                hwnd: 20,
                visible: rc(0, 0, 3840, 2160),
                is_desktop: false,
            },
        ];
        assert_eq!(
            plan_zorder_scene(lens, &candidates, Some(99), false),
            Some(Source::Window { hwnd: 20 })
        );

        // 2. Floating app partially overlaps Dock above maximized browser -> back-to-front composite.
        let partial_over_browser = [
            ZOrderCandidate {
                hwnd: 10,
                visible: rc(688, 375, 2000, 2100),
                is_desktop: false,
            },
            ZOrderCandidate {
                hwnd: 20,
                visible: rc(0, 0, 3840, 2160),
                is_desktop: false,
            },
        ];
        assert_eq!(
            plan_zorder_scene(lens, &partial_over_browser, Some(99), false),
            Some(Source::Composite {
                wallpaper: None,
                windows: vec![20, 10],
            })
        );

        // 3. Two side-by-side windows + desktop wallpaper -> wallpaper base + back-to-front windows.
        let split_screen = [
            ZOrderCandidate {
                hwnd: 11,
                visible: rc(0, 0, 1920, 2160),
                is_desktop: false,
            },
            ZOrderCandidate {
                hwnd: 12,
                visible: rc(1920, 0, 3840, 2160),
                is_desktop: false,
            },
            ZOrderCandidate {
                hwnd: 99,
                visible: rc(0, 0, 3840, 2160),
                is_desktop: true,
            },
        ];
        assert_eq!(
            plan_zorder_scene(lens, &split_screen, Some(99), false),
            Some(Source::Composite {
                wallpaper: Some(99),
                windows: vec![12, 11],
            })
        );

        // 4. Floating app above Dock over pure desktop wallpaper -> wallpaper-only composite.
        let desktop_only = [
            ZOrderCandidate {
                hwnd: 10,
                visible: rc(688, 375, 3145, 1954),
                is_desktop: false,
            },
            ZOrderCandidate {
                hwnd: 99,
                visible: rc(0, 0, 3840, 2160),
                is_desktop: true,
            },
        ];
        assert_eq!(
            plan_zorder_scene(lens, &desktop_only, Some(99), false),
            Some(Source::Composite {
                wallpaper: Some(99),
                windows: vec![],
            })
        );

        // 5. Live wallpaper engine active behind exposed desktop (pure or split) -> yield to DWM
        //    HostBackdrop (`None`), while maximized/covering apps still keep WGC refraction!
        assert_eq!(plan_zorder_scene(lens, &desktop_only, Some(99), true), None);
        assert_eq!(plan_zorder_scene(lens, &split_screen, Some(99), true), None);
        assert_eq!(
            plan_zorder_scene(lens, &candidates, Some(99), true),
            Some(Source::Window { hwnd: 20 })
        );
        assert_eq!(
            plan_zorder_scene(lens, &partial_over_browser, Some(99), true),
            Some(Source::Composite {
                wallpaper: None,
                windows: vec![20, 10],
            })
        );
    }

    #[test]
    fn live_wallpaper_child_candidate_filters_explorer_self_and_offscreen_windows() {
        let lens = [720, 2040, 3120, 2152];
        let (exp, me, wpe) = (9464, 6052, 10068);
        let full = rc(0, 0, 3840, 2160);
        let cases = [
            (wpe, "WPEDesktopDX11Window", full, true),
            (exp, "SHELLDLL_DefView", full, false),
            (exp, "WorkerW", full, false),
            (me, "RuneWindow", full, false),
            (wpe, "Default IME", full, false),
            (wpe, "WPEDesktopDX11Window", rc(-1920, 0, 0, 1080), false),
        ];
        for (pid, cls, rect, expected) in cases {
            assert_eq!(is_live_wallpaper_child_candidate(pid, exp, me, cls, rect, lens), expected);
        }
    }

    #[test]
    fn layered_overlay_filter_skips_click_through_and_near_invisible_windows() {
        assert!(should_skip_layered_overlay(
            WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0,
            None
        ));
        assert!(should_skip_layered_overlay(
            WS_EX_LAYERED.0,
            Some((LWA_ALPHA.0, 1))
        ));
        assert!(should_skip_layered_overlay(
            WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0,
            None
        ));
        assert!(!should_skip_layered_overlay(
            WS_EX_LAYERED.0,
            Some((LWA_ALPHA.0, 255))
        ));
        assert!(!should_skip_layered_overlay(0, None));
    }
}
