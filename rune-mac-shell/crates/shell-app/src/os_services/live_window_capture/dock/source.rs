use std::ffi::c_void;
use std::mem::size_of;

use windows::Graphics::{Capture::GraphicsCaptureItem, SizeInt32};
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GW_HWNDNEXT, GWL_EXSTYLE, GetClassNameW, GetLayeredWindowAttributes, GetWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, LWA_ALPHA,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows_core::{PCWSTR, w};

use super::super::frame::query_window_raw_and_extended_rects;
use super::Target;
use super::crop::{crop_rect, effective_lens};

/// Small pixel tolerance on glass pill edges so maximized/snapped windows whose DWM extended
/// frame stops a few pixels shy of the outer pill edge stay eligible and are smoothly clamped.
const LENS_EDGE_TOLERANCE_PX: i32 = 4;
const MAX_ZORDER_WALK_STEPS: usize = 4096;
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

impl Source {
    /// Monitor capture needs display exclusion. With screenshots allowed, walk the Z-order
    /// immediately behind the Dock and build the true visual background covering the glass pill
    /// (single-window fast path, desktop wallpaper, or multi-window GPU composite) regardless of
    /// which window currently holds keyboard focus.
    pub(super) fn resolve(target: Target) -> Option<Self> {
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
        plan_zorder_scene(lens, &candidates, find_progman_hwnd())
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
            plan_zorder_scene(lens, &candidates, Some(99)),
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
            plan_zorder_scene(lens, &partial_over_browser, Some(99)),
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
            plan_zorder_scene(lens, &split_screen, Some(99)),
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
            plan_zorder_scene(lens, &desktop_only, Some(99)),
            Some(Source::Composite {
                wallpaper: Some(99),
                windows: vec![],
            })
        );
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
