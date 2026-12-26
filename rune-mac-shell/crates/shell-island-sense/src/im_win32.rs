//! Win32 window enumeration, HWND-to-IM process classification, and safe foreground activation
//! helpers for [`crate::im_monitor`].
//!
//! Privacy guarantee: never reads chat content or UI Automation trees; inspects only window
//! class/title/style/geometry metadata and process executable paths.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use shell_island_core::ImAppKind;
use shell_win32::raii::OwnedHandle;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetClassNameW,
    GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowPlacement, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW,
    SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindowAsync, WINDOWPLACEMENT, WM_APP,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WS_CAPTION, WS_CHILD, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{BOOL, PWSTR};

use crate::im_classify::{
    classify_im_exe_name, classify_im_window, classify_im_window_with_exe,
};
use crate::im_monitor::ImWindowSample;
pub use crate::tray_icon_cache::{DEFAULT_TRAY_ICON_CACHE_TTL, TrayIconIdCache};

const MIN_MAIN_WINDOW_PX: i32 = 300;
const DINGTALK_FRAME_CLASS: &str = "StandardFrame_DingTalk";
const FEISHU_FRAME_CLASS: &str = "Chrome_WidgetWin_1";
const QQ_TRAY_HOST_CLASS: &str = "Electron_NotifyIconHostWindow";

/// Safe activation strategy selected for a target IM window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImWakeStrategy {
    /// Window is visible or iconic: restore if iconic and bring to foreground.
    FocusOrRestore,
    /// Hidden standard window (WeCom, DingTalk, WeChat 3.x): show and bring to foreground.
    ShowAndFocus,
    /// WeChat 4.x (`Qt*QWindowIcon` / tray host) hidden in tray: NEVER call `SW_SHOW` directly
    /// (causes a blank white screen); only focus an already-visible main window of the same PID.
    WeChat4HiddenSafe,
    /// Feishu (`Chrome_WidgetWin_1`) hidden in tray: NEVER call `SW_SHOW` directly (freezes on
    /// skeleton loading screen); relaunch single-instance `Feishu.exe`/`Lark.exe` instead.
    FeishuRelaunch,
    /// QQ minimized to tray or tray host: try restoring a main window or notify same-process
    /// `Electron_NotifyIconHostWindow` via `WM_APP + 1`.
    QqTrayActivate,
}

/// Returns `true` for multi-instance IM clients (WeChat / Weixin, QQ / TIM) where spawning the
/// executable while already running can open a duplicate login/chat window instead of waking the
/// existing tray-resident instance.
#[inline]
pub(crate) fn is_relaunch_forbidden_multi_instance_im(app: ImAppKind) -> bool {
    matches!(app, ImAppKind::WeChat | ImAppKind::Qq)
}

/// Decides the safe activation strategy for an IM window from its classification and visibility.
pub(crate) fn choose_im_wake_strategy(
    app: Option<ImAppKind>,
    class_name: &str,
    is_visible: bool,
    is_iconic: bool,
) -> ImWakeStrategy {
    if class_name == QQ_TRAY_HOST_CLASS || (app == Some(ImAppKind::Qq) && !is_visible) {
        return ImWakeStrategy::QqTrayActivate;
    }
    if app == Some(ImAppKind::WeChat)
        && !is_visible
        && (is_qt_window_icon(class_name) || class_name.contains("TrayIcon"))
    {
        return ImWakeStrategy::WeChat4HiddenSafe;
    }
    if app == Some(ImAppKind::Feishu) && !is_visible && class_name == FEISHU_FRAME_CLASS {
        return ImWakeStrategy::FeishuRelaunch;
    }
    if is_visible || is_iconic {
        ImWakeStrategy::FocusOrRestore
    } else {
        ImWakeStrategy::ShowAndFocus
    }
}

/// Classifies a live Win32 `HWND` into `(ImAppKind, identifier)` using
/// `GetWindowThreadProcessId` + `PROCESS_QUERY_LIMITED_INFORMATION` + `QueryFullProcessImageNameW`
/// with window class/title fallback.
///
/// Used as a fallback when `HSHELL_FLASH` arrives without a Dock-cached `app_id`.
pub fn classify_hwnd_im_app(hwnd: isize) -> Option<(ImAppKind, String)> {
    if hwnd == 0 {
        return None;
    }
    let target = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(target)).as_bool() } {
        return None;
    }

    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(target, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }

    let exe_path = query_process_image_path(pid).unwrap_or_default();
    let exe_name = exe_basename(&exe_path).to_owned();
    let class_name = read_window_class(target);
    let class_low = class_name.to_ascii_lowercase();
    if class_low.contains("login") {
        return None;
    }

    // Avoid synchronous cross-thread WM_GETTEXT against our own UI thread.
    let safe_for_title = pid != std::process::id() || tid == unsafe { GetCurrentThreadId() };
    let title = if safe_for_title {
        read_window_title(target)
    } else {
        String::new()
    };

    if let Some(app) = classify_im_exe_name(&exe_name) {
        return Some((app, exe_name));
    }

    let fallback_app = classify_im_window_with_exe(&class_name, &title, &exe_name)
        .or_else(|| classify_im_window(&class_name, &title))?;
    let ident = if !exe_name.is_empty() {
        exe_name
    } else {
        fallback_app.display_name().to_owned()
    };
    Some((fallback_app, ident))
}

/// Backwards-compatible alias for [`focus_im_window`].
pub fn focus_window(hwnd: isize) -> bool {
    focus_im_window(hwnd)
}

/// Safely restores and activates an IM window without `SendMessageW`, applying per-client
/// anti-white-screen / anti-skeleton-freeze / tray-host activation rules.
pub fn focus_im_window(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let target = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(target)).as_bool() } {
        return false;
    }

    let is_visible = unsafe { IsWindowVisible(target).as_bool() };
    let is_iconic = unsafe { IsIconic(target).as_bool() };
    let class_name = read_window_class(target);
    let mut pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(target, Some(&mut pid)) };
    let classified_app = classify_hwnd_im_app(hwnd).map(|(app, _)| app);

    match choose_im_wake_strategy(classified_app, &class_name, is_visible, is_iconic) {
        ImWakeStrategy::FocusOrRestore => {
            if is_iconic {
                let _ = unsafe { ShowWindowAsync(target, SW_RESTORE) };
            }
            let focused = attach_and_focus_hwnd(target, pid);
            // The window is already live and visible/restoring: do not report `false` on a
            // transient Windows foreground lock, or callers could fall back to spawning a duplicate
            // IM process (e.g. a second WeChat window).
            focused || is_visible || is_iconic
        }
        ImWakeStrategy::ShowAndFocus => {
            let _ = unsafe { ShowWindowAsync(target, SW_SHOW) };
            attach_and_focus_hwnd(target, pid)
        }
        ImWakeStrategy::WeChat4HiddenSafe => {
            // Never call SW_SHOW on a hidden WeChat 4.x Qt*QWindowIcon (white screen), and NEVER
            // spawn `Weixin.exe` / `WeChat.exe` (causes duplicate WeChat windows). Focus an
            // already-visible main WeChat window of the same PID if one exists; otherwise return
            // `false` so the host wakes the existing tray-resident WeChat via tray click.
            if let Some(visible_main) = find_visible_main_window_of_pid(pid, ImAppKind::WeChat) {
                if unsafe { IsIconic(visible_main).as_bool() } {
                    let _ = unsafe { ShowWindowAsync(visible_main, SW_RESTORE) };
                }
                let _ = attach_and_focus_hwnd(visible_main, pid);
                return true;
            }
            false
        }
        ImWakeStrategy::FeishuRelaunch => relaunch_single_instance_for_app(pid, ImAppKind::Feishu),
        ImWakeStrategy::QqTrayActivate => activate_qq_from_tray(target, pid, &class_name),
    }
}

/// Opens or brings to foreground an IM application even when `hwnd == 0` (WPN toast) or when the
/// client is minimized/hidden into the system tray.
pub fn focus_im_app(app: ImAppKind, hwnd: isize) -> bool {
    if hwnd != 0 && focus_im_window(hwnd) {
        return true;
    }
    let live = enumerate_live_im_windows();
    // `enumerate_live_im_windows` places visible/main frames before tray-host fallbacks.
    for sample in live.iter().filter(|s| s.app == app) {
        if sample.hwnd != hwnd && focus_im_window(sample.hwnd) {
            return true;
        }
    }
    if is_relaunch_forbidden_multi_instance_im(app) {
        return false;
    }
    // Last-resort single-instance activation via any running process matching `app` (strictly
    // single-instance clients such as Feishu/WeCom/DingTalk; WeChat & QQ are woken via tray).
    let proc_map = snapshot_process_exe_map();
    for (pid, exe_name) in proc_map {
        if classify_im_exe_name(&exe_name) == Some(app)
            && relaunch_single_instance_for_app(pid, app)
        {
            return true;
        }
    }
    false
}

fn attach_and_focus_hwnd(target: HWND, target_pid: u32) -> bool {
    shell_win32::allow_set_foreground_window_any();
    if target_pid != 0 {
        let _ = shell_win32::force_grant_window_foreground(target.0 as isize, target_pid);
    }
    unsafe {
        if !IsWindow(Some(target)).as_bool() {
            return false;
        }
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(target, None);
        let cur_tid = GetCurrentThreadId();

        let attached_fg =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let attached_target = target_tid != 0
            && target_tid != cur_tid
            && target_tid != fg_tid
            && AttachThreadInput(cur_tid, target_tid, true).as_bool();

        let _ = BringWindowToTop(target);
        let focused = SetForegroundWindow(target).as_bool();

        if attached_target {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
        focused
    }
}

fn relaunch_single_instance_for_app(pid: u32, expected_app: ImAppKind) -> bool {
    if is_relaunch_forbidden_multi_instance_im(expected_app) {
        return false;
    }
    let Some(exe_path) = query_process_image_path(pid) else {
        return false;
    };
    let base = exe_basename(&exe_path);
    if classify_im_exe_name(base) != Some(expected_app) {
        return false;
    }
    let path = Path::new(&exe_path);
    if !path.is_file() {
        return false;
    }
    let mut cmd = Command::new(path);
    if let Some(parent) = path.parent() {
        cmd.current_dir(parent);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

fn activate_qq_from_tray(target: HWND, pid: u32, class_name: &str) -> bool {
    if let Some(visible_main) = find_visible_main_window_of_pid(pid, ImAppKind::Qq) {
        if unsafe { IsIconic(visible_main).as_bool() } {
            let _ = unsafe { ShowWindowAsync(visible_main, SW_RESTORE) };
        }
        let _ = attach_and_focus_hwnd(visible_main, pid);
        return true;
    }

    let tray_host = if class_name == QQ_TRAY_HOST_CLASS {
        Some(target)
    } else {
        find_tray_host_of_pid(pid, QQ_TRAY_HOST_CLASS)
    };
    if let Some(host) = tray_host
        && let Some(icons) = try_get_cached_or_trigger_async_probe(host)
        && let [icon_id] = icons.as_slice()
    {
        let mut posted = true;
        for event in [
            WM_LBUTTONDOWN,
            WM_LBUTTONUP,
            WM_LBUTTONDBLCLK,
            WM_LBUTTONUP,
        ] {
            if unsafe {
                PostMessageW(
                    Some(host),
                    WM_APP + 1,
                    WPARAM(*icon_id as usize),
                    LPARAM(event as isize),
                )
            }
            .is_err()
            {
                posted = false;
                break;
            }
        }
        if posted {
            return true;
        }
        tray_icon_cache().invalidate(host.0 as isize);
    }

    // Classic QQ (`TXGuiFoundation`) hidden main window fallback when no Electron tray host exists.
    if class_name == "TXGuiFoundation" {
        let _ = unsafe { ShowWindowAsync(target, SW_RESTORE) };
        return attach_and_focus_hwnd(target, pid);
    }
    false
}

static TRAY_ICON_ID_CACHE: OnceLock<TrayIconIdCache> = OnceLock::new();

fn tray_icon_cache() -> &'static TrayIconIdCache {
    TRAY_ICON_ID_CACHE.get_or_init(|| TrayIconIdCache::new(DEFAULT_TRAY_ICON_CACHE_TTL))
}

/// Returns cached tray icon IDs for `host` in O(1), or triggers a deduplicated background probe
/// without blocking the caller on 257 synchronous `Shell_NotifyIconGetRect` RPC calls.
fn try_get_cached_or_trigger_async_probe(host: HWND) -> Option<Vec<u32>> {
    let raw_hwnd = host.0 as isize;
    tray_icon_cache().try_get_cached_or_trigger_async_probe(raw_hwnd, |hwnd_val| {
        discover_tray_host_icon_ids_blocking(HWND(hwnd_val as *mut c_void))
    })
}

fn discover_tray_host_icon_ids_blocking(host: HWND) -> Vec<u32> {
    if host.0.is_null() || !unsafe { IsWindow(Some(host)).as_bool() } {
        return Vec::new();
    }
    let mut ids = Vec::new();
    for id in 0..=256u32 {
        let ident = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: host,
            uID: id,
            ..Default::default()
        };
        if unsafe { Shell_NotifyIconGetRect(&ident) }.is_ok() {
            ids.push(id);
            if ids.len() > 1 {
                break;
            }
        }
    }
    ids
}

fn find_visible_main_window_of_pid(pid: u32, app: ImAppKind) -> Option<HWND> {
    if pid == 0 {
        return None;
    }
    struct Search {
        pid: u32,
        app: ImAppKind,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut w_pid = 0u32;
        let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut w_pid)) };
        if w_pid != search.pid {
            return TRUE;
        }
        if !unsafe { IsWindowVisible(hwnd).as_bool() }
            || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok()
        {
            return TRUE;
        }
        let class = read_window_class(hwnd);
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if is_im_main_frame(search.app, &class, style, ex_style) && is_main_window_sized(hwnd) {
            search.found = Some(hwnd);
            return BOOL(0);
        }
        TRUE
    }
    let mut search = Search {
        pid,
        app,
        found: None,
    };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.found
}

fn find_tray_host_of_pid(pid: u32, expected_class: &'static str) -> Option<HWND> {
    if pid == 0 {
        return None;
    }
    struct Search {
        pid: u32,
        expected_class: &'static str,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut w_pid = 0u32;
        let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut w_pid)) };
        if w_pid == search.pid && read_window_class(hwnd) == search.expected_class {
            search.found = Some(hwnd);
            return BOOL(0);
        }
        TRUE
    }
    let mut search = Search {
        pid,
        expected_class,
        found: None,
    };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.found
}

struct SnapshotHandleGuard(HANDLE);

impl Drop for SnapshotHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub(crate) fn is_window_alive(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsWindow(Some(HWND(hwnd as *mut c_void))).as_bool() }
}

/// Returns the owning Win32 process ID for a live `HWND`, or `0` for synthetic/invalid handles.
pub(crate) fn window_pid(hwnd: isize) -> u32 {
    if hwnd == 0 {
        return 0;
    }
    let target = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(target)).as_bool() } {
        return 0;
    }
    let mut pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(target, Some(&mut pid)) };
    pid
}

/// Returns `false` for live Win32 windows that must NOT trigger an IM flash alert:
/// - hidden non-iconic helper/tray message windows (e.g. WeChat 4.x `Qt51514WxTrayIconMessageWindowClass`
///   or hidden `"Weixin"` helper dialogs),
/// - windows whose owning PID matches the current foreground window (the user is already inside
///   that IM client), or
/// - non-main classes (`login` / `tray` / `tooltip` / `toast` / `splash`).
///
/// Synthetic non-Win32 test handles (`!IsWindow`) return `true` for deterministic unit testing.
pub(crate) fn is_live_flash_eligible_window(hwnd: isize) -> bool {
    if hwnd == 0 {
        return true;
    }
    let target = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(target)).as_bool() } {
        return true;
    }
    let is_visible = unsafe { IsWindowVisible(target).as_bool() };
    let is_iconic = unsafe { IsIconic(target).as_bool() };
    if !is_visible && !is_iconic {
        return false;
    }
    let mut target_pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(target, Some(&mut target_pid)) };
    let fg = unsafe { GetForegroundWindow() };
    if !fg.0.is_null() {
        if fg == target {
            return false;
        }
        let mut fg_pid = 0u32;
        let _ = unsafe { GetWindowThreadProcessId(fg, Some(&mut fg_pid)) };
        if target_pid != 0 && target_pid == fg_pid {
            return false;
        }
    }
    let class_low = read_window_class(target).to_ascii_lowercase();
    !crate::im_classify::is_non_main_im_window_class(&class_low)
}

fn query_process_image_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    if len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn exe_basename(path: &str) -> &str {
    path.trim().rsplit(['\\', '/']).next().unwrap_or("")
}

fn read_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

fn read_window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

fn is_qt_window_icon(class_name: &str) -> bool {
    class_name.starts_with("Qt") && class_name.ends_with("QWindowIcon")
}

fn has_frame_style(class_name: &str, style: u32, ex_style: u32) -> bool {
    if style & WS_CHILD.0 != 0 || ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0 {
        return false;
    }
    let frame = (WS_SYSMENU | WS_MINIMIZEBOX).0;
    let resizable = (WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX).0;
    let frameless_main = (WS_POPUP | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
    (style & frame == frame)
        || ((class_name.starts_with("Qt") || class_name == FEISHU_FRAME_CLASS)
            && (style & resizable == resizable || style & frameless_main == frameless_main))
}

fn is_im_main_frame(app: ImAppKind, class_name: &str, style: u32, ex_style: u32) -> bool {
    if style & WS_CHILD.0 != 0 || ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0 {
        return false;
    }
    match app {
        ImAppKind::WeChat => {
            (class_name == "WeChatMainWndForPC"
                || class_name == "mmui::MainWindow"
                || is_qt_window_icon(class_name))
                && has_frame_style(class_name, style, ex_style)
        }
        ImAppKind::Qq => {
            matches!(class_name, FEISHU_FRAME_CLASS | "TXGuiFoundation")
                && has_frame_style(class_name, style, ex_style)
        }
        ImAppKind::WeCom => class_name == "WeWorkWindow",
        ImAppKind::Feishu => {
            class_name == FEISHU_FRAME_CLASS && has_frame_style(class_name, style, ex_style)
        }
        ImAppKind::DingTalk => {
            (class_name == DINGTALK_FRAME_CLASS || is_qt_window_icon(class_name))
                && has_frame_style(class_name, style, ex_style)
        }
    }
}

fn is_im_tray_host_class(app: ImAppKind, class_name: &str) -> bool {
    match app {
        ImAppKind::Qq => class_name == QQ_TRAY_HOST_CLASS,
        ImAppKind::WeChat => class_name.contains("TrayIcon"),
        _ => false,
    }
}

fn is_main_window_sized(hwnd: HWND) -> bool {
    let mut rect = RECT::default();
    if unsafe { IsIconic(hwnd).as_bool() } {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(hwnd, &mut placement) }.is_err() {
            return false;
        }
        rect = placement.rcNormalPosition;
    } else if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return false;
    }
    (rect.right - rect.left) >= MIN_MAIN_WINDOW_PX
        && (rect.bottom - rect.top) >= MIN_MAIN_WINDOW_PX
}

fn snapshot_process_exe_map() -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return map;
    };
    let _guard = SnapshotHandleGuard(snap);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap, &mut entry) }.is_err() {
        return map;
    }
    loop {
        let nul = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if nul > 0 {
            let name = String::from_utf16_lossy(&entry.szExeFile[..nul]);
            if !name.is_empty() {
                map.insert(entry.th32ProcessID, name);
            }
        }
        if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
            break;
        }
    }
    map
}

struct EnumImCtx {
    fg_hwnd: isize,
    collect_im: bool,
    collect_screen_share: bool,
    pid_exe_map: HashMap<u32, String>,
    main_samples: Vec<(u32, ImWindowSample)>,
    tray_hosts: Vec<(u32, ImWindowSample)>,
    screen_share_windows: Vec<(String, String)>,
}

/// Enumerates live IM windows and/or screen-share indicators in a **single** `EnumWindows` pass
/// (halving top-level window enumeration & cross-process `GetWindowTextW` overhead when both IM
/// and Privacy monitors are enabled, and skipping `CreateToolhelp32Snapshot` when IM is off).
pub(crate) fn enumerate_im_and_screen_share(
    collect_im: bool,
    collect_screen_share: bool,
) -> (Vec<ImWindowSample>, Option<String>) {
    if !collect_im && !collect_screen_share {
        return (Vec::new(), None);
    }
    let fg_hwnd = if collect_im {
        unsafe { GetForegroundWindow().0 as isize }
    } else {
        0
    };
    let mut ctx = EnumImCtx {
        fg_hwnd,
        collect_im,
        collect_screen_share,
        pid_exe_map: if collect_im {
            snapshot_process_exe_map()
        } else {
            HashMap::new()
        },
        main_samples: Vec::new(),
        tray_hosts: Vec::new(),
        screen_share_windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_im_window_proc), LPARAM(&raw mut ctx as isize));
    }

    let screen_share = if collect_screen_share {
        crate::privacy::detect_screen_share_from_windows(&ctx.screen_share_windows)
    } else {
        None
    };

    if !collect_im {
        return (Vec::new(), screen_share);
    }

    // DingTalk 9.x keeps hidden Qt helper dialogs alongside `StandardFrame_DingTalk`; drop
    // auxiliary Qt dialogs whenever that PID already exposes its `StandardFrame_DingTalk` frame.
    let dingtalk_std_pids: HashSet<u32> = ctx
        .main_samples
        .iter()
        .filter(|(_, s)| s.app == ImAppKind::DingTalk && s.class_name == DINGTALK_FRAME_CLASS)
        .map(|(pid, _)| *pid)
        .collect();

    // Collapse multiple windows belonging to the same `(app, pid)` into a single canonical
    // instance (one logged-in WeChat/QQ/Feishu account == one process PID), preferring:
    // foreground > visible non-iconic > iconic > hidden, and standard main-frame titles.
    let mut best_by_pid: HashMap<(ImAppKind, u32), (u8, ImWindowSample)> = HashMap::new();
    for (pid, sample) in ctx.main_samples {
        if sample.app == ImAppKind::DingTalk
            && sample.class_name != DINGTALK_FRAME_CLASS
            && dingtalk_std_pids.contains(&pid)
        {
            continue;
        }
        let rank = sample_instance_priority(&sample);
        match best_by_pid.get_mut(&(sample.app, pid)) {
            Some((prev_rank, prev_sample)) => {
                if rank > *prev_rank {
                    *prev_rank = rank;
                    *prev_sample = sample;
                }
            }
            None => {
                best_by_pid.insert((sample.app, pid), (rank, sample));
            }
        }
    }

    // Track which (app, pid) pairs already have a visible/iconic/hidden main window so tray-host
    // windows never duplicate an existing instance into a second account slot.
    let mut covered_pids: HashSet<(ImAppKind, u32)> = HashSet::with_capacity(best_by_pid.len());
    let mut out = Vec::with_capacity(best_by_pid.len() + ctx.tray_hosts.len());
    for ((app, pid), (_, sample)) in best_by_pid {
        covered_pids.insert((app, pid));
        out.push(sample);
    }
    for (pid, host) in ctx.tray_hosts {
        if covered_pids.insert((host.app, pid)) {
            out.push(host);
        }
    }
    (out, screen_share)
}

fn sample_instance_priority(sample: &ImWindowSample) -> u8 {
    let mut score = 0u8;
    if sample.is_foreground {
        score += 8;
    }
    if !sample.is_iconic {
        score += 4;
    }
    if sample.app == ImAppKind::WeChat
        && (sample.title.trim() == "微信"
            || sample.title.trim().starts_with("微信 ")
            || sample.title.trim().starts_with("微信(")
            || sample.title.trim().starts_with("微信（")
            || sample.class_name == "WeChatMainWndForPC"
            || sample.class_name == "mmui::MainWindow")
    {
        score += 2;
    }
    if !sample.title.trim().is_empty() {
        score += 1;
    }
    score
}

/// Enumerates live IM windows including visible, minimized, tray-hidden main windows, and
/// tray-host fallback windows (for processes that destroy/hide their main frame when sent to tray).
pub(crate) fn enumerate_live_im_windows() -> Vec<ImWindowSample> {
    enumerate_im_and_screen_share(true, false).0
}

unsafe extern "system" fn enum_im_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let raw_hwnd = hwnd.0 as isize;
    if raw_hwnd == 0 {
        return TRUE;
    }

    let mut pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // Never call `GetWindowTextW` on our own process's HWNDs from a background thread:
    // Windows sends synchronous `WM_GETTEXT` to the UI thread, causing ABBA deadlocks.
    if pid == 0 || pid == std::process::id() {
        return TRUE;
    }

    let is_visible = unsafe { IsWindowVisible(hwnd).as_bool() };
    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumImCtx) };

    // Fast path: skip hidden windows unless IM monitoring needs tray-hidden IM main frames.
    if !is_visible && !is_iconic {
        if !ctx.collect_im {
            return TRUE;
        }
        let exe_name = ctx.pid_exe_map.get(&pid).map(String::as_str).unwrap_or("");
        let Some(app) = classify_im_exe_name(exe_name) else {
            return TRUE;
        };
        if unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok() {
            return TRUE;
        }
        let class_name = read_window_class(hwnd);
        if class_name.is_empty() {
            return TRUE;
        }
        if is_im_tray_host_class(app, &class_name) {
            ctx.tray_hosts.push((
                pid,
                ImWindowSample {
                    hwnd: raw_hwnd,
                    app,
                    class_name,
                    title: app.display_name().to_owned(),
                    is_foreground: false,
                    is_iconic: true,
                },
            ));
            return TRUE;
        }
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if is_im_main_frame(app, &class_name, style, ex_style) && is_main_window_sized(hwnd) {
            let title = read_window_title(hwnd);
            if app == ImAppKind::Feishu && !is_feishu_main_title(&title) {
                return TRUE;
            }
            ctx.main_samples.push((
                pid,
                ImWindowSample {
                    hwnd: raw_hwnd,
                    app,
                    class_name,
                    title,
                    is_foreground: false,
                    is_iconic: true,
                },
            ));
        }
        return TRUE;
    }

    let class_name = read_window_class(hwnd);
    if class_name.is_empty() && !ctx.collect_screen_share {
        return TRUE;
    }
    let title = read_window_title(hwnd);
    if ctx.collect_screen_share && is_visible && !title.is_empty() {
        ctx.screen_share_windows
            .push((class_name.clone(), title.clone()));
    }
    if ctx.collect_im && !class_name.is_empty() {
        let exe_name = ctx.pid_exe_map.get(&pid).map(String::as_str).unwrap_or("");
        if let Some(app) = classify_im_window_with_exe(&class_name, &title, exe_name) {
            let has_owner = unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok();
            let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
            let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
            let is_tool_or_noact =
                style & WS_CHILD.0 != 0 || ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0;
            // Reject owned dialogs, tool/popup overlays, and non-main helper windows (e.g. WeChat
            // popped-out image viewers or mini-programs) so only primary app frames register.
            if !has_owner
                && !is_tool_or_noact
                && is_im_main_frame(app, &class_name, style, ex_style)
                && (is_iconic || is_main_window_sized(hwnd))
            {
                ctx.main_samples.push((
                    pid,
                    ImWindowSample {
                        hwnd: raw_hwnd,
                        app,
                        class_name,
                        title,
                        is_foreground: raw_hwnd == ctx.fg_hwnd,
                        is_iconic,
                    },
                ));
            }
        }
    }
    TRUE
}

fn is_feishu_main_title(title: &str) -> bool {
    let trimmed = title.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("feishu")
        || trimmed.eq_ignore_ascii_case("lark")
        || trimmed == "飞书"
        || trimmed.starts_with("飞书")
}
