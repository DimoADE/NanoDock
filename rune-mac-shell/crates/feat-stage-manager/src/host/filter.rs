//! 7-layer window eligibility filter & `owned_popups` tree classifier for Stage Manager.

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::path::Path;

use crate::ui::StageWindowRecord;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromPoint,
    MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetForegroundWindow,
    GetPropW, GetWindowLongW, GetWindow, GetWindowPlacement, GetWindowRect,
    GetWindowThreadProcessId, InternalGetWindowText, IsIconic, IsWindow, IsWindowVisible,
    WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED, WS_CHILD, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, w};

use super::bus::rect_phys_to_dip;
use super::icon_extractor::{query_hwnd_exe_path, query_window_aumid_with_uwp_child, window_class_name};

const MIN_MANAGED_WIDTH_PX: i32 = 96;
const MIN_MANAGED_HEIGHT_PX: i32 = 64;

const PROTECTED_SYSTEM_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "IME",
    "MSCTFIME UI",
    "tooltips_class32",
    "Xaml_WindowedPopupClass",
    "XamlExplorerHostIslandWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "MultitaskingViewFrame",
    "ForegroundStaging",
    "NotifyIconOverflowWindow",
    "Shell_LightDismissOverlay",
    "Shell_InputSwitchTopLevelWindow",
    "Shell_InputSwitchDismissOverlay",
    "TaskListThumbnailWnd",
    "SnapAssist",
];

const PROTECTED_TOOL_KEYWORDS: &[&str] = &[
    "snow_shot",
    "snowshot",
    "snow-shot",
    "snipaste",
    "pixpin",
    "screentogif",
    "screenclippinghost",
    "snippingtool",
    "sharex",
    "lightshot",
    "greenshot",
    "fscapture",
    "flameshot",
    "picpick",
    "qqscreenshot",
    "txscreenshot",
    "wechatscreenshot",
    "powertoys",
    "magnifier",
    "obs64",
    "obs32",
    "bandicam",
    "evcapture",
    "captura",
    "licecap",
    "camtasia",
    "ocam",
];

/// Snapshot attributes fed into the pure 7-layer classifier [`classify_window_eligibility`].
#[derive(Clone, Debug)]
pub struct WindowFilterInput {
    pub hwnd: isize,
    pub is_valid_window: bool,
    pub is_visible: bool,
    pub is_iconic: bool,
    pub is_dwm_cloaked: bool,
    pub is_stage_cloaked: bool,
    pub style: u32,
    pub ex_style: u32,
    pub width_px: i32,
    pub height_px: i32,
    pub is_own_shell_hwnd: bool,
    pub class_name: String,
    pub process_name_lower: String,
    pub title: String,
    pub is_root_window: bool,
    pub has_tasklist_deleted_prop: bool,
    pub is_fullscreen_transparent_mask: bool,
    pub is_fullscreen_covering_monitor: bool,
    pub owner_hwnd: Option<isize>,
}

/// Alias highlighting borderless `WS_POPUP` main-window eligibility checks in tests and filter probes.
#[cfg(test)]
#[inline]
pub fn is_stage_manageable_window(input: &WindowFilterInput) -> WindowEligibility {
    classify_window_eligibility(input)
}

/// Result of the 7-layer window eligibility filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEligibility {
    ManagedTopLevel,
    OwnedPopup { owner_hwnd: isize },
    Excluded(&'static str),
}

/// Evaluates all 7 eligibility layers deterministically for unit tests and live enumeration:
/// 1) Root + valid + visible + not externally DWM-cloaked / `ITaskList_Deleted` / fullscreen transparent mask;
/// 2) Reject `WS_CHILD`, and reject `WS_EX_TOOLWINDOW` / `WS_EX_NOACTIVATE` unless `WS_EX_APPWINDOW`;
/// 3) Admit borderless `WS_POPUP` main apps (e.g. WeChat/Gemini `>= 320×240` or title/sysmenu), else reject `< 96×64`;
/// 4) Reject our own shell windows;
/// 5) Reject protected system classes (IME, tray, desktop wallpaper, XAML popup chrome);
/// 6) Reject screenshot/pin overlays (`Snipaste`, `PixPin`, `ScreenToGif`, `PowerToys`) & transient topmost tools;
/// 7) Bind `GW_OWNER` windows cleanly to their owner as [`WindowEligibility::OwnedPopup`].
pub fn classify_window_eligibility(input: &WindowFilterInput) -> WindowEligibility {
    const WS_POPUP_BIT: u32 = 0x8000_0000;
    const WS_SYSMENU_BIT: u32 = 0x0008_0000;
    const WS_MINIMIZEBOX_BIT: u32 = 0x0002_0000;

    if input.hwnd == 0 || !input.is_valid_window || !input.is_visible || !input.is_root_window {
        return WindowEligibility::Excluded("invisible_or_non_root");
    }
    if input.has_tasklist_deleted_prop {
        return WindowEligibility::Excluded("tasklist_deleted_prop");
    }
    if input.is_fullscreen_transparent_mask && !input.is_stage_cloaked {
        return WindowEligibility::Excluded("fullscreen_transparent_mask");
    }
    if input.is_iconic && !input.is_stage_cloaked {
        return WindowEligibility::Excluded("minimized_in_dock");
    }
    if input.is_dwm_cloaked && !input.is_stage_cloaked {
        return WindowEligibility::Excluded("externally_dwm_cloaked");
    }

    if input.is_own_shell_hwnd {
        return WindowEligibility::Excluded("own_shell_hwnd");
    }

    if (input.style & WS_CHILD.0) != 0 {
        return WindowEligibility::Excluded("ws_child");
    }
    let has_appwindow = (input.ex_style & WS_EX_APPWINDOW.0) != 0;
    let is_tool = (input.ex_style & WS_EX_TOOLWINDOW.0) != 0;
    let is_noactivate = (input.ex_style & WS_EX_NOACTIVATE.0) != 0;
    if (is_tool || is_noactivate) && !has_appwindow {
        return WindowEligibility::Excluded("toolwindow_or_noactivate");
    }

    if PROTECTED_SYSTEM_CLASSES
        .iter()
        .any(|c| input.class_name.eq_ignore_ascii_case(c))
    {
        return WindowEligibility::Excluded("protected_system_class");
    }

    let class_lower = input.class_name.to_ascii_lowercase();
    let is_overlay_exe = !input.process_name_lower.is_empty() && {
        let exe_candidate = if input.process_name_lower.ends_with(".exe") {
            std::borrow::Cow::Borrowed(input.process_name_lower.as_str())
        } else {
            std::borrow::Cow::Owned(format!("{}.exe", input.process_name_lower))
        };
        shell_win32::is_screenshot_or_overlay_exe(exe_candidate.as_ref())
    };
    if is_overlay_exe
        || PROTECTED_TOOL_KEYWORDS
            .iter()
            .any(|kw| input.process_name_lower.contains(kw) || class_lower.contains(kw))
    {
        return WindowEligibility::Excluded("protected_overlay_utility");
    }
    const WS_CAPTION_BIT: u32 = 0x00C0_0000;
    let is_topmost = (input.ex_style & WS_EX_TOPMOST.0) != 0;
    let is_borderless = (input.style & WS_CAPTION_BIT) == 0;
    let is_popup = (input.style & WS_POPUP_BIT) != 0;

    if !input.is_stage_cloaked {
        let is_game_exe = !input.process_name_lower.is_empty() && {
            let exe_candidate = if input.process_name_lower.ends_with(".exe") {
                std::borrow::Cow::Borrowed(input.process_name_lower.as_str())
            } else {
                std::borrow::Cow::Owned(format!("{}.exe", input.process_name_lower))
            };
            shell_win32::is_game_executable(exe_candidate.as_ref())
        };
        let is_game_class = shell_win32::is_game_engine_window_class(&input.class_name);
        if is_game_exe && (input.is_fullscreen_covering_monitor || is_borderless || is_popup) {
            return WindowEligibility::Excluded("fullscreen_game");
        }
        if is_game_class && (input.is_fullscreen_covering_monitor || is_borderless) {
            return WindowEligibility::Excluded("fullscreen_game_engine");
        }
        if input.is_fullscreen_covering_monitor && (is_borderless || is_popup) {
            return WindowEligibility::Excluded("fullscreen_borderless_window");
        }
    }

    if is_topmost && !has_appwindow && (input.owner_hwnd.is_some() || is_borderless) {
        return WindowEligibility::Excluded("topmost_transient");
    }

    if let Some(owner) = input.owner_hwnd
        && owner != 0
        && owner != input.hwnd
    {
        return WindowEligibility::OwnedPopup { owner_hwnd: owner };
    }

    if (input.style & WS_POPUP_BIT) != 0 {
        let large_main_popup = input.width_px >= 320 && input.height_px >= 240;
        let has_chrome_bits = (input.style & (WS_SYSMENU_BIT | WS_MINIMIZEBOX_BIT)) != 0;
        let has_title = !input.title.trim().is_empty();
        if large_main_popup || has_chrome_bits || has_title {
            return WindowEligibility::ManagedTopLevel;
        }
        return WindowEligibility::Excluded("borderless_small_popup");
    }

    if input.width_px < MIN_MANAGED_WIDTH_PX || input.height_px < MIN_MANAGED_HEIGHT_PX {
        return WindowEligibility::Excluded("too_small");
    }

    WindowEligibility::ManagedTopLevel
}

/// Queries live Win32 window state, classifies eligibility, and attaches `owned_popups` to owners,
/// strictly preserving Win32 `EnumWindows` top-to-bottom Z-Order (frontmost first).
pub(super) fn enumerate_stage_windows(
    own_hwnds: &HashSet<isize>,
    stage_cloaked: &HashSet<isize>,
) -> Vec<StageWindowRecord> {
    let mut raw_list: Vec<HWND> = Vec::with_capacity(64);
    unsafe extern "system" fn collect_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        out.push(hwnd);
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(collect_cb), LPARAM(&mut raw_list as *mut Vec<HWND> as isize));
    }

    let mut ordered_roots: Vec<StageWindowRecord> = Vec::with_capacity(raw_list.len().min(64));
    let mut root_indices: HashMap<isize, usize> = HashMap::with_capacity(raw_list.len().min(64));
    let mut pending_popups: Vec<(isize, isize)> = Vec::new();

    for hwnd in raw_list {
        match probe_single_window(hwnd, own_hwnds, stage_cloaked) {
            SingleProbe::Record(rec) => {
                if let std::collections::hash_map::Entry::Vacant(e) = root_indices.entry(rec.hwnd) {
                    let idx = ordered_roots.len();
                    e.insert(idx);
                    ordered_roots.push(rec);
                }
            }
            SingleProbe::OwnedPopup { owner, popup } => {
                pending_popups.push((owner, popup));
            }
            SingleProbe::Skip => {}
        }
    }

    for (owner, popup) in pending_popups {
        if let Some(&idx) = root_indices.get(&owner)
            && !ordered_roots[idx].owned_popups.contains(&popup)
        {
            ordered_roots[idx].owned_popups.push(popup);
        }
    }
    ordered_roots
}

/// Returns the current Win32 foreground window (or its `GA_ROOTOWNER` top-level owner if a modal
/// dialog/popup is focused), used to keep the active window on stage during initial seeding.
pub(super) fn query_foreground_root_owner_hwnd() -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOTOWNER, GetForegroundWindow};
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(fg, GA_ROOTOWNER) };
    let resolved = if !root.0.is_null() { root } else { fg };
    let raw = resolved.0 as isize;
    (raw != 0).then_some(raw)
}

pub(super) enum SingleProbe {
    Record(StageWindowRecord),
    OwnedPopup { owner: isize, popup: isize },
    Skip,
}

/// Fast non-blocking eligibility check used by [`super::service::StageManagerHandle::is_enabled_and_should_handle_minimize`]
/// when `T4` has not yet published a freshly opened window into `managed_hwnds`.
///
/// Reuses the exact 7-layer [`classify_window_eligibility`] filter while treating `is_iconic = false`
/// so an in-progress minimize cannot be misclassified as `minimized_in_dock`.
pub(super) fn is_hwnd_eligible_for_stage_minimize(
    hwnd: HWND,
    own_hwnds: &HashSet<isize>,
    managed_hwnds: &HashSet<isize>,
) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0
        || own_hwnds.contains(&raw)
        || shell_win32::folder_handler::is_explorer_handoff_in_flight(raw)
        || !unsafe { IsWindow(Some(hwnd)).as_bool() }
        || !unsafe { IsWindowVisible(hwnd).as_bool() }
    {
        return false;
    }
    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let mut cloaked_val: u32 = 0;
    let dwm_cloaked = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked_val as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked_val != 0;
    let (l, t, r, b) = if is_iconic {
        query_reliable_desktop_rect_px(hwnd, None)
    } else {
        let rc = query_extended_or_window_rect(hwnd);
        (rc.left, rc.top, rc.right, rc.bottom)
    };
    let owner_opt = unsafe { GetWindow(hwnd, GW_OWNER) }
        .ok()
        .map(|o| o.0 as isize)
        .filter(|&o| o != 0);
    let cls = window_class_name(hwnd);
    let exe_path = query_hwnd_exe_path(hwnd);
    let proc_lower = exe_path
        .as_deref()
        .and_then(|p| Path::new(p).file_stem())
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let is_root_window = unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd;
    let has_tasklist_deleted_prop =
        unsafe { !GetPropW(hwnd, w!("ITaskList_Deleted")).is_invalid() };
    let is_fullscreen_transparent_mask = (ex_style & WS_EX_TRANSPARENT.0) != 0
        && (ex_style & WS_EX_LAYERED.0) != 0
        && (ex_style & WS_EX_APPWINDOW.0) == 0;
    let mut owner_pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
    }
    let is_own_process = owner_pid == std::process::id();
    let is_own_shell_hwnd = own_hwnds.contains(&raw)
        || (is_own_process && !shell_win32::is_own_app_window(raw));
    let is_fullscreen_covering_monitor = !is_iconic && is_rect_covering_monitor(hwnd, (l, t, r, b));
    let filter_in = WindowFilterInput {
        hwnd: raw,
        is_valid_window: true,
        is_visible: true,
        is_iconic: false,
        is_dwm_cloaked: dwm_cloaked,
        is_stage_cloaked: false,
        style,
        ex_style,
        width_px: (r - l).max(0),
        height_px: (b - t).max(0),
        is_own_shell_hwnd,
        class_name: cls,
        process_name_lower: proc_lower,
        title: read_window_title_fast(hwnd),
        is_root_window,
        has_tasklist_deleted_prop,
        is_fullscreen_transparent_mask,
        is_fullscreen_covering_monitor,
        owner_hwnd: owner_opt,
    };
    match classify_window_eligibility(&filter_in) {
        WindowEligibility::ManagedTopLevel => true,
        WindowEligibility::OwnedPopup { owner_hwnd } => managed_hwnds.contains(&owner_hwnd),
        WindowEligibility::Excluded(_) => false,
    }
}

pub(super) fn probe_single_window(
    hwnd: HWND,
    own_hwnds: &HashSet<isize>,
    stage_cloaked: &HashSet<isize>,
) -> SingleProbe {
    let raw = hwnd.0 as isize;
    if raw == 0
        || shell_win32::folder_handler::is_explorer_handoff_in_flight(raw)
        || !unsafe { IsWindow(Some(hwnd)).as_bool() }
    {
        return SingleProbe::Skip;
    }
    let is_visible = unsafe { IsWindowVisible(hwnd).as_bool() };
    if !is_visible {
        return SingleProbe::Skip;
    }
    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;

    let mut cloaked_val: u32 = 0;
    let dwm_cloaked = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked_val as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked_val != 0;

    let stage_cloaked_this = stage_cloaked.contains(&raw);
    let (l, t, r, b) = if is_iconic {
        query_reliable_desktop_rect_px(hwnd, None)
    } else {
        let rc = query_extended_or_window_rect(hwnd);
        (rc.left, rc.top, rc.right, rc.bottom)
    };
    let owner_opt = unsafe { GetWindow(hwnd, GW_OWNER) }
        .ok()
        .map(|o| o.0 as isize)
        .filter(|&o| o != 0);
    let cls = window_class_name(hwnd);
    let exe_path = query_hwnd_exe_path(hwnd);
    let proc_lower = exe_path
        .as_deref()
        .and_then(|p| Path::new(p).file_stem())
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    let is_root_window = unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd;
    let has_tasklist_deleted_prop =
        unsafe { !GetPropW(hwnd, w!("ITaskList_Deleted")).is_invalid() };
    let is_fullscreen_transparent_mask = (ex_style & WS_EX_TRANSPARENT.0) != 0
        && (ex_style & WS_EX_LAYERED.0) != 0
        && (ex_style & WS_EX_APPWINDOW.0) == 0;
    let mut owner_pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
    }
    let is_own_process = owner_pid == std::process::id();
    let is_own_shell_hwnd = own_hwnds.contains(&raw)
        || (is_own_process && !shell_win32::is_own_app_window(raw));
    let is_fullscreen_covering_monitor =
        !is_iconic && !stage_cloaked_this && is_rect_covering_monitor(hwnd, (l, t, r, b));
    let filter_in = WindowFilterInput {
        hwnd: raw,
        is_valid_window: true,
        is_visible,
        is_iconic,
        is_dwm_cloaked: dwm_cloaked,
        is_stage_cloaked: stage_cloaked_this,
        style,
        ex_style,
        width_px: if is_iconic && stage_cloaked_this { 800 } else { r - l },
        height_px: if is_iconic && stage_cloaked_this { 600 } else { b - t },
        is_own_shell_hwnd,
        class_name: cls,
        process_name_lower: proc_lower.clone(),
        title: read_window_title_fast(hwnd),
        is_root_window,
        has_tasklist_deleted_prop,
        is_fullscreen_transparent_mask,
        is_fullscreen_covering_monitor,
        owner_hwnd: owner_opt,
    };

    match classify_window_eligibility(&filter_in) {
        WindowEligibility::Excluded(_) => SingleProbe::Skip,
        WindowEligibility::OwnedPopup { owner_hwnd } => {
            SingleProbe::OwnedPopup { owner: owner_hwnd, popup: raw }
        }
        WindowEligibility::ManagedTopLevel => {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let dpi_scale = (dpi as f32 / 96.0).max(1.0);
            let monitor_device = query_monitor_device_name(hwnd);
            let app_key = resolve_app_key_from_parts(hwnd, &proc_lower);
            SingleProbe::Record(StageWindowRecord {
                hwnd: raw,
                owner_pid,
                monitor_device,
                app_key,
                desktop_rect_dip: rect_phys_to_dip(l, t, r, b, dpi_scale),
                dpi_scale,
                is_minimized: is_iconic,
                owned_popups: Vec::new(),
                pre_drag_rect_dip: None,
                origin_stage_id: None,
            })
        }
    }
}

/// Probes a single HWND cleanly for `desktop_rect_dip`, `monitor_device`, `dpi_scale`, and
/// `is_minimized` updates without blocking UI threads.
pub(super) fn is_rect_covering_monitor(hwnd: HWND, rect_px: (i32, i32, i32, i32)) -> bool {
    if hwnd.0.is_null() || rect_px.2 <= rect_px.0 || rect_px.3 <= rect_px.1 {
        return false;
    }
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if hmon.is_invalid() {
        return false;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(hmon, &mut info).as_bool() } {
        return false;
    }
    let m = info.rcMonitor;
    shell_win32::rect_covers_monitor_with_tolerance(rect_px, (m.left, m.top, m.right, m.bottom), 2)
}

/// Snapshot inputs for the pure fullscreen-game / exclusive-fullscreen classifier
/// [`is_fullscreen_game_or_exclusive_probe`].
#[derive(Clone, Copy, Debug)]
pub(super) struct FullscreenGameProbe<'a> {
    pub(super) covers_monitor: bool,
    pub(super) is_d3d_exclusive_fullscreen: bool,
    pub(super) class_name: &'a str,
    pub(super) exe_file_name: Option<&'a str>,
    pub(super) ex_style: u32,
}

/// Additional dedicated 3D game-engine window classes beyond `shell_win32::is_game_engine_window_class`.
#[inline]
fn is_extra_game_engine_window_class(class_name: &str) -> bool {
    const EXTRA_GAME_CLASSES: &[&str] = &[
        "Godot_Engine",
        "Respawn001",
        "W2ViewportClass",
        "LWJGL",
    ];
    EXTRA_GAME_CLASSES
        .iter()
        .any(|c| class_name.eq_ignore_ascii_case(c))
}

/// Pure classifier deciding whether a visible, non-shell top-level window has explicit
/// fullscreen-game or exclusive D3D fullscreen evidence (warranting full Stage Manager
/// sidebar hide with zero wake strip).
///
/// Ordinary borderless / `WS_POPUP` fullscreen apps (Wails/WebView2, Electron variants,
/// terminals, editors, media players, custom UI frameworks) return `false` so they fall into
/// the regular fullscreen path (14px `WakeStrip`, hover edge to summon the sidebar).
pub(super) fn is_fullscreen_game_or_exclusive_probe(probe: &FullscreenGameProbe<'_>) -> bool {
    if !probe.covers_monitor {
        return false;
    }
    if PROTECTED_SYSTEM_CLASSES
        .iter()
        .any(|c| probe.class_name.eq_ignore_ascii_case(c))
    {
        return false;
    }
    if (probe.ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0)) != 0 {
        return false;
    }
    if probe.is_d3d_exclusive_fullscreen {
        return true;
    }
    if let Some(name) = probe.exe_file_name
        && !name.is_empty()
        && shell_win32::is_game_executable(name)
    {
        return true;
    }
    shell_win32::is_game_engine_window_class(probe.class_name)
        || is_extra_game_engine_window_class(probe.class_name)
}

/// Returns `true` when `hwnd` is a visible, non-shell fullscreen game or exclusive D3D
/// fullscreen window (`QUNS_RUNNING_D3D_FULL_SCREEN`, known game executable, or dedicated
/// game-engine window class covering `rcMonitor`).
pub(super) fn is_hwnd_fullscreen_game_or_exclusive(
    hwnd: HWND,
    own_hwnds: &HashSet<isize>,
) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0
        || own_hwnds.contains(&raw)
        || !unsafe { IsWindow(Some(hwnd)).as_bool() }
        || !unsafe { IsWindowVisible(hwnd).as_bool() }
        || unsafe { IsIconic(hwnd).as_bool() }
    {
        return false;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == std::process::id() && !shell_win32::is_own_app_window(raw) {
        return false;
    }
    let cls = window_class_name(hwnd);
    if PROTECTED_SYSTEM_CLASSES
        .iter()
        .any(|c| cls.eq_ignore_ascii_case(c))
    {
        return false;
    }
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0)) != 0 {
        return false;
    }
    let rc = query_extended_or_window_rect(hwnd);
    let covers_mon = is_rect_covering_monitor(hwnd, (rc.left, rc.top, rc.right, rc.bottom));
    if !covers_mon {
        return false;
    }
    let is_d3d_exclusive_fullscreen = unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
    let exe_path = if is_d3d_exclusive_fullscreen {
        None
    } else {
        query_hwnd_exe_path(hwnd)
    };
    let exe_file_name = exe_path
        .as_deref()
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str());
    is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
        covers_monitor: covers_mon,
        is_d3d_exclusive_fullscreen,
        class_name: &cls,
        exe_file_name,
        ex_style,
    })
}

/// Fast O(1) `T4`-local check returning the Win32 display device name(s) (e.g. `\\.\DISPLAY1`)
/// currently owned by a foreground fullscreen app or game, independent of main-UI-thread topology
/// lag or transient exclusive-fullscreen resolution changes.
pub(super) fn query_live_fullscreen_monitor_devices(own_hwnds: &HashSet<isize>) -> HashSet<String> {
    let mut devices = HashSet::new();
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return devices;
    }
    let d3d_fs = unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
    if d3d_fs || is_hwnd_fullscreen_game_or_exclusive(fg, own_hwnds) {
        let dev = query_monitor_device_name(fg);
        if !dev.is_empty() {
            devices.insert(dev);
        }
    }
    devices
}

pub(super) fn query_extended_or_window_rect(hwnd: HWND) -> RECT {
    let mut rc = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rc as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !ok || rc.right <= rc.left || rc.bottom <= rc.top {
        unsafe {
            let _ = GetWindowRect(hwnd, &mut rc);
        }
    }
    rc
}

/// Non-blocking title lookup via `InternalGetWindowText` (never sends `WM_GETTEXT` across processes).
pub(crate) fn read_window_title_fast(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { InternalGetWindowText(hwnd, &mut buf) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

#[inline]
fn is_valid_desktop_rect_px(l: i32, t: i32, r: i32, b: i32) -> bool {
    l > -16_000 && t > -16_000 && (r - l) >= 32 && (b - t) >= 32
}

/// Converts `WINDOWPLACEMENT::rcNormalPosition` (workspace coordinates relative to
/// `rcWork - rcMonitor`) into physical screen pixel coordinates `(left, top, right, bottom)`.
#[inline]
pub fn workspace_normal_rect_to_screen_px(
    normal_rc: (i32, i32, i32, i32),
    monitor_rc: (i32, i32, i32, i32),
    work_rc: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let ox = work_rc.0 - monitor_rc.0;
    let oy = work_rc.1 - monitor_rc.1;
    (
        normal_rc.0 + ox,
        normal_rc.1 + oy,
        normal_rc.2 + ox,
        normal_rc.3 + oy,
    )
}

/// Compensates a target visible (`DWMWA_EXTENDED_FRAME_BOUNDS`) screen rectangle into the outer
/// `GetWindowRect` bounds expected by `SetWindowPos` so invisible DWM resize margins (~7-10px)
/// never shrink or shift the window on restore.
#[inline]
pub fn compensate_dwm_frame_for_set_window_pos(
    target_vis_px: (i32, i32, i32, i32),
    raw_rc_px: (i32, i32, i32, i32),
    ext_rc_px: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let pad_l = (ext_rc_px.0 - raw_rc_px.0).clamp(0, 32);
    let pad_t = (ext_rc_px.1 - raw_rc_px.1).clamp(0, 32);
    let pad_r = (raw_rc_px.2 - ext_rc_px.2).clamp(0, 32);
    let pad_b = (raw_rc_px.3 - ext_rc_px.3).clamp(0, 32);
    (
        target_vis_px.0 - pad_l,
        target_vis_px.1 - pad_t,
        target_vis_px.2 + pad_r,
        target_vis_px.3 + pad_b,
    )
}

/// Resolves `wp.rcNormalPosition` into physical screen coordinates by adding the target
/// monitor's `rcWork - rcMonitor` offset (fixing vertical shift caused by top MenuBar workarea).
pub(super) fn query_window_normal_screen_rect_px(
    hwnd: HWND,
    wp: &WINDOWPLACEMENT,
    saved_fallback: Option<(i32, i32, i32, i32)>,
) -> Option<(i32, i32, i32, i32)> {
    let r = wp.rcNormalPosition;
    if !is_valid_desktop_rect_px(r.left, r.top, r.right, r.bottom) {
        return None;
    }
    let probe_rc = saved_fallback
        .filter(|&(l, t, r, b)| is_valid_desktop_rect_px(l, t, r, b))
        .map(|(left, top, right, bottom)| RECT { left, top, right, bottom })
        .unwrap_or(r);
    let hmon = unsafe { MonitorFromRect(&probe_rc, MONITOR_DEFAULTTONEAREST) };
    let hmon = if hmon.is_invalid() {
        unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }
    } else {
        hmon
    };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
        Some(workspace_normal_rect_to_screen_px(
            (r.left, r.top, r.right, r.bottom),
            (mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right, mi.rcMonitor.bottom),
            (mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom),
        ))
    } else {
        Some((r.left, r.top, r.right, r.bottom))
    }
}

/// Pure resolver for an iconic window's post-restore desktop rectangle.
///
/// When `WPF_RESTORETOMAXIMIZED` is armed, the window will restore directly to its monitor's
/// `rcWork`, NOT its floating `rcNormalPosition` or a pre-maximize `saved_fallback`.
pub(super) fn resolve_iconic_restore_rect_px(
    restore_to_max: bool,
    monitor_work_rect: Option<(i32, i32, i32, i32)>,
    saved_fallback: Option<(i32, i32, i32, i32)>,
    normal_rect: Option<(i32, i32, i32, i32)>,
) -> (i32, i32, i32, i32) {
    if restore_to_max
        && let Some((l, t, r, b)) = monitor_work_rect
        && is_valid_desktop_rect_px(l, t, r, b)
    {
        return (l, t, r, b);
    }
    if let Some((l, t, r, b)) = saved_fallback
        && is_valid_desktop_rect_px(l, t, r, b)
    {
        return (l, t, r, b);
    }
    if let Some((l, t, r, b)) = normal_rect
        && is_valid_desktop_rect_px(l, t, r, b)
    {
        return (l, t, r, b);
    }
    saved_fallback.unwrap_or((100, 100, 900, 680))
}

/// Queries a valid desktop rectangle in physical pixels, refusing OS minimized coordinates
/// `(-32000, -32000)` by honoring `WPF_RESTORETOMAXIMIZED` monitor `rcWork`, `saved_fallback`,
/// or `GetWindowPlacement::rcNormalPosition`.
pub(super) fn query_reliable_desktop_rect_px(
    hwnd: HWND,
    saved_fallback: Option<(i32, i32, i32, i32)>,
) -> (i32, i32, i32, i32) {
    if !unsafe { IsIconic(hwnd).as_bool() } {
        let rc = query_extended_or_window_rect(hwnd);
        if is_valid_desktop_rect_px(rc.left, rc.top, rc.right, rc.bottom) {
            return (rc.left, rc.top, rc.right, rc.bottom);
        }
    }
    let mut wp = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let have_wp = unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_ok();
    let restore_to_max = have_wp && (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0;
    let normal_rect = have_wp
        .then(|| query_window_normal_screen_rect_px(hwnd, &wp, saved_fallback))
        .flatten();
    let monitor_work_rect = restore_to_max.then(|| {
        let probe_rc = saved_fallback
            .filter(|&(l, t, r, b)| is_valid_desktop_rect_px(l, t, r, b))
            .map(|(left, top, right, bottom)| RECT { left, top, right, bottom })
            .or_else(|| {
                let r = wp.rcNormalPosition;
                is_valid_desktop_rect_px(r.left, r.top, r.right, r.bottom).then_some(r)
            });
        let hmon = match probe_rc {
            Some(rc) => unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST) },
            None => unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) },
        };
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() }
            .then_some((mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom))
    }).flatten();
    resolve_iconic_restore_rect_px(restore_to_max, monitor_work_rect, saved_fallback, normal_rect)
}

fn resolve_app_key_from_parts(hwnd: HWND, proc_lower: &str) -> String {
    if let Some(spec) = shell_win32::own_app_window_spec(hwnd.0 as isize) {
        let key = spec.app_id.trim().to_ascii_lowercase();
        if !key.is_empty() {
            return key;
        }
    }
    query_window_aumid_with_uwp_child(hwnd)
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if !proc_lower.is_empty() {
                proc_lower.to_string()
            } else {
                format!("hwnd:{}", hwnd.0 as isize)
            }
        })
}

/// Resolves the canonical lowercase Stage Manager `app_key` for an external top-level HWND.
pub fn resolve_window_app_key(hwnd: HWND) -> String {
    let proc_lower = query_hwnd_exe_path(hwnd)
        .as_deref()
        .and_then(|p| Path::new(p).file_stem())
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    resolve_app_key_from_parts(hwnd, &proc_lower)
}

pub fn query_monitor_device_name(hwnd: HWND) -> String {
    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let mut rc = RECT::default();
    let has_rc = unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok();
    let use_normal_center = is_iconic || !has_rc || rc.left <= -10_000 || rc.top <= -10_000;
    let hmon = if use_normal_center {
        let mut wp = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_ok() {
            let nr = wp.rcNormalPosition;
            if nr.left > -10_000 && nr.top > -10_000 && nr.right > nr.left && nr.bottom > nr.top {
                let pt = POINT {
                    x: (nr.left + nr.right) / 2,
                    y: (nr.top + nr.bottom) / 2,
                };
                unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) }
            } else {
                unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }
            }
        } else {
            unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }
        }
    } else {
        unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }
    };
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe { GetMonitorInfoW(hmon, (&mut mi as *mut MONITORINFOEXW).cast::<MONITORINFO>()) }
        .as_bool();
    if !ok {
        return "\\\\.\\DISPLAY1".to_string();
    }
    let len = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
    let name = String::from_utf16_lossy(&mi.szDevice[..len]);
    if name.is_empty() { "\\\\.\\DISPLAY1".to_string() } else { name }
}

#[cfg(test)]
mod own_app_key_tests {
    use super::*;

    #[test]
    fn own_app_windows_resolve_distinct_stage_app_keys_instead_of_shell_app() {
        let hwnd_files = 0x7700_1001_isize;
        let hwnd_monitor = 0x7700_1002_isize;
        let hwnd_appmgr = 0x7700_1003_isize;
        shell_win32::register_own_app_window(
            hwnd_files,
            shell_win32::OwnAppWindowSpec::new(shell_win32::OWN_APP_ID_FILES, "NanoFiles"),
        );
        shell_win32::register_own_app_window(
            hwnd_monitor,
            shell_win32::OwnAppWindowSpec::new(shell_win32::OWN_APP_ID_MONITOR, "NanoMonitor"),
        );
        shell_win32::register_own_app_window(
            hwnd_appmgr,
            shell_win32::OwnAppWindowSpec::new(shell_win32::OWN_APP_ID_APPMGR, "NanoAppManager"),
        );

        let key_files = resolve_app_key_from_parts(HWND(hwnd_files as *mut _), "shell-app");
        let key_monitor = resolve_app_key_from_parts(HWND(hwnd_monitor as *mut _), "shell-app");
        let key_appmgr = resolve_app_key_from_parts(HWND(hwnd_appmgr as *mut _), "shell-app");

        shell_win32::unregister_own_app_window(hwnd_files);
        shell_win32::unregister_own_app_window(hwnd_monitor);
        shell_win32::unregister_own_app_window(hwnd_appmgr);

        assert_eq!(key_files, shell_win32::OWN_APP_ID_FILES);
        assert_eq!(key_monitor, shell_win32::OWN_APP_ID_MONITOR);
        assert_eq!(key_appmgr, shell_win32::OWN_APP_ID_APPMGR);
        assert_ne!(key_files, key_monitor);
    }
}
