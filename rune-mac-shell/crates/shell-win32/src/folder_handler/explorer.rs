//! Inspect only newly created folder windows. Pre-cloak fresh Explorer `CabinetWClass` frames
//! synchronously on `EVENT_OBJECT_CREATE` (0-alpha layered + DWM transitions disabled) so
//! third-party folder/reveal launches and Win+E fallbacks never flash native Explorer on screen.
//! Every rejected, bypassed, virtual-namespace, or Shift-held path drops the RAII pre-cloak guard
//! immediately, restoring Explorer untouched.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    Folder2, IShellFolderViewDual, IShellWindows, IWebBrowser2, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
};
use windows_core::Interface;

use super::service::{self, FLAGS, FOLDERS, REVEAL, SHIFT, WIN_E};

static BYPASS: Mutex<Vec<(Instant, PathBuf)>> = Mutex::new(Vec::new());
static WORKERS: AtomicUsize = AtomicUsize::new(0);
static IN_FLIGHT_COUNT: AtomicUsize = AtomicUsize::new(0);
static IN_FLIGHT_HWNDS: OnceLock<Mutex<HashMap<isize, bool>>> = OnceLock::new();

pub(super) const REDIRECT_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(12);
const HOME_SETTLE_DELAY: Duration = Duration::from_millis(120);
const SELECT_WAIT_DELAY: Duration = Duration::from_millis(150);
const REVEAL_ONLY_NO_SELECTION_TIMEOUT: Duration = Duration::from_millis(750);
const MAX_CONCURRENT_WORKERS: usize = 12;

fn in_flight_slot() -> &'static Mutex<HashMap<isize, bool>> {
    IN_FLIGHT_HWNDS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Lock-free fast check returning `true` while `hwnd` is a newly created Explorer `CabinetWClass`
/// currently being inspected or handed off to NanoFiles (so Stage Manager never adopts or switches
/// to the transient Explorer frame).
#[inline]
pub fn is_explorer_handoff_in_flight(hwnd: isize) -> bool {
    if hwnd == 0 || IN_FLIGHT_COUNT.load(Ordering::Acquire) == 0 {
        return false;
    }
    in_flight_slot()
        .try_lock()
        .is_ok_and(|map| map.contains_key(&hwnd))
}

struct InFlightGuard(isize);

impl InFlightGuard {
    fn try_claim(raw: isize, pre_cloaked: bool) -> Option<Self> {
        let mut map = in_flight_slot().lock().unwrap_or_else(|e| e.into_inner());
        if map.contains_key(&raw) {
            return None;
        }
        map.insert(raw, pre_cloaked);
        IN_FLIGHT_COUNT.store(map.len(), Ordering::Release);
        Some(Self(raw))
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut map = in_flight_slot().lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&self.0);
        IN_FLIGHT_COUNT.store(map.len(), Ordering::Release);
    }
}

fn apply_empty_window_region(raw: isize) -> bool {
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut _);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let rgn = unsafe { CreateRectRgn(0, 0, 0, 0) };
    if rgn.is_invalid() {
        return false;
    }
    // SAFETY: On non-zero return Windows assumes ownership of `rgn`; on zero return we free it.
    let applied = unsafe { SetWindowRgn(hwnd, Some(rgn), true) } != 0;
    if !applied {
        unsafe {
            let _ = DeleteObject(rgn.into());
        }
    }
    applied
}

fn clear_window_region(raw: isize) {
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut _);
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        unsafe {
            let _ = SetWindowRgn(hwnd, None, true);
        }
    }
}

pub(super) fn emergency_restore_in_flight() {
    if IN_FLIGHT_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let snapshot: Vec<isize> = in_flight_slot()
        .try_lock()
        .map(|map| map.keys().copied().collect())
        .unwrap_or_default();
    for raw in snapshot {
        clear_window_region(raw);
        let _ = set_dwm_transitions_disabled(raw, false);
    }
}

fn set_dwm_transitions_disabled(raw: isize, disabled: bool) -> bool {
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut _);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let val: i32 = i32::from(disabled);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&raw const val).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    }
    .is_ok()
}

/// RAII zero-flash pre-cloak for a newly created `CabinetWClass` window.
///
/// Combines `DWMWA_TRANSITIONS_FORCEDISABLED` (zero DWM open/close animation ghosting) with
/// `WS_EX_LAYERED` + `LWA_ALPHA = 0` tracked in the global emergency-restore ledger. Dropping
/// this guard cleanly restores both attributes whenever the window is allowed through; if the
/// window is closed after handoff, dropping it after close leaves zero visual flash.
struct PreCloakGuard {
    raw: isize,
    layered: Option<crate::LayeredRestoreToken>,
    dwm_transitions_disabled: bool,
    empty_rgn_applied: bool,
}

impl PreCloakGuard {
    fn engage(raw: isize) -> Self {
        if let Ok(mut map) = in_flight_slot().try_lock()
            && let Some(flag) = map.get_mut(&raw)
        {
            *flag = true;
        }
        let dwm_transitions_disabled = set_dwm_transitions_disabled(raw, true);
        let layered = crate::genie_guards::try_cloak_via_layered_zero_alpha(raw);
        let empty_rgn_applied = apply_empty_window_region(raw);
        Self {
            raw,
            layered,
            dwm_transitions_disabled,
            empty_rgn_applied,
        }
    }
}

impl Drop for PreCloakGuard {
    fn drop(&mut self) {
        if self.empty_rgn_applied {
            clear_window_region(self.raw);
        }
        self.layered.take();
        if self.dwm_transitions_disabled {
            let _ = set_dwm_transitions_disabled(self.raw, false);
        }
    }
}

pub(super) fn bypass_once(path: PathBuf) {
    let mut paths = BYPASS.lock().unwrap_or_else(|e| e.into_inner());
    paths.retain(|(at, _)| at.elapsed() < Duration::from_secs(5));
    paths.push((Instant::now(), path));
}

fn bypassed(path: &std::path::Path) -> bool {
    let mut paths = BYPASS.lock().unwrap_or_else(|e| e.into_inner());
    paths.retain(|(at, _)| at.elapsed() < Duration::from_secs(5));
    if let Some(index) = paths
        .iter()
        .position(|(_, p)| p.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
    {
        paths.swap_remove(index);
        return true;
    }
    false
}

fn is_folder_window(hwnd: HWND, pid: u32) -> bool {
    let mut class = [0u16; 32];
    let mut owner = 0;
    let len = unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        GetClassNameW(hwnd, &mut class)
    };
    owner == pid
        && len > 0
        && class[..len as usize]
            .iter()
            .copied()
            .eq("CabinetWClass".encode_utf16())
}

fn is_explorer_process(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if let Some(tray) = crate::explorer_guard::find_explorer_primary_tray_hwnd() {
        let mut tray_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(tray, Some(&mut tray_pid));
        }
        if tray_pid != 0 && tray_pid == pid {
            return true;
        }
    }
    let (exe, _) = crate::window_tracker::query_process_exe_and_aumid(pid);
    exe.as_deref()
        .and_then(std::path::Path::file_name)
        .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))
}

#[derive(Debug, PartialEq, Eq)]
struct Location {
    dir: PathBuf,
    selection: Vec<PathBuf>,
}

impl Location {
    fn is_home(&self) -> bool {
        self.selection.is_empty()
            && [
                "::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}", // Home
                "::{679F85CB-0220-4080-B29B-5540CC05AAB6}", // Quick access
                "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", // This PC
            ]
            .iter()
            .any(|id| self.dir.as_os_str().eq_ignore_ascii_case(id))
    }

    fn accepted(&self, flags: u8) -> bool {
        let kind = if self.selection.is_empty() {
            FOLDERS
        } else {
            REVEAL
        };
        let norm_dir: PathBuf = self.dir.components().collect();
        flags & kind != 0
            && service::valid_folder(&self.dir)
            && self.selection.iter().all(|p| {
                p.parent().is_some_and(|parent| {
                    let norm_parent: PathBuf = parent.components().collect();
                    norm_parent
                        .as_os_str()
                        .eq_ignore_ascii_case(norm_dir.as_os_str())
                })
            })
    }
}

fn read_location(raw: isize) -> Option<(IWebBrowser2, Location)> {
    // SAFETY: COM is initialized on this worker. All interfaces and returned
    // automation strings stay on this thread, including the final Quit call.
    unsafe {
        let windows: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
        let mut matching = None;
        for i in 0..windows.Count().ok()? {
            let Ok(browser) = windows
                .Item(&VARIANT::from(i))
                .and_then(|d| d.cast::<IWebBrowser2>())
            else {
                continue;
            };
            if browser.HWND().is_ok_and(|hwnd| hwnd.0 == raw) {
                // Several tabs can share one HWND. Never close a multi-tab window.
                if matching.is_some() {
                    return None;
                }
                matching = Some(browser);
            }
        }
        let browser = matching?;
        let view = browser
            .Document()
            .ok()?
            .cast::<IShellFolderViewDual>()
            .ok()?;
        let folder = view.Folder().ok()?.cast::<Folder2>().ok()?.Self_().ok()?;
        let filesystem = folder.IsFileSystem().ok()?.as_bool();
        let dir = PathBuf::from(folder.Path().ok()?.to_string());
        let selected = view.SelectedItems().ok()?;
        let count = selected.Count().ok()?;
        if !(0..=1024).contains(&count) {
            return None;
        }
        let mut selection = Vec::with_capacity(count as usize);
        for i in 0..count {
            let item = selected.Item(&VARIANT::from(i)).ok()?;
            selection.push(PathBuf::from(item.Path().ok()?.to_string()));
        }
        let location = Location { dir, selection };
        (filesystem || location.is_home()).then_some((browser, location))
    }
}

fn wait_for_close(hwnd: HWND, pid: u32) -> bool {
    for _ in 0..25 {
        if !is_folder_window(hwnd, pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    !is_folder_window(hwnd, pid)
}

fn close_transferred_view(raw: isize, pid: u32, location: &Location) {
    let hwnd = HWND(raw as *mut _);
    // Quit is unreliable on tabbed Windows 11 Explorer. Address the original
    // frame directly, but only while it still hosts the one verified view.
    for attempt in 0..2 {
        let flags = FLAGS.load(Ordering::Acquire);
        if !(location.accepted(flags) || location.is_home() && flags & (FOLDERS | WIN_E) != 0)
            || !is_folder_window(hwnd, pid)
        {
            return;
        }
        let Some((browser, current)) = read_location(raw) else {
            return;
        };
        if current != *location || !is_folder_window(hwnd, pid) {
            return;
        }
        if attempt == 0 {
            let _ = crate::window_tracker::post_polite_close_to_hwnd(raw);
        } else {
            unsafe {
                let _ = browser.Quit();
            }
        }
        if wait_for_close(hwnd, pid) {
            return;
        }
    }
    crate::log_warn("[NanoFiles] Transferred Explorer view did not close");
}

fn redirect(raw: isize, pid: u32, created: Instant, mut cloak: Option<PreCloakGuard>) {
    let _com = crate::ComGuard::init_sta();
    let hwnd = HWND(raw as *mut _);
    if !is_folder_window(hwnd, pid) {
        return;
    }
    let mut previous = None;
    let mut first_poll = true;
    // Explorer registers its automation object and applies /select after creating the HWND.
    while created.elapsed() < REDIRECT_TIMEOUT {
        if first_poll {
            first_poll = false;
        } else {
            std::thread::sleep(POLL_INTERVAL);
        }
        let flags = FLAGS.load(Ordering::Acquire);
        if flags & (FOLDERS | REVEAL | WIN_E) == 0
            || !is_folder_window(hwnd, pid)
            || flags & SHIFT != 0 && service::shift_down()
        {
            return;
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            continue;
        }
        // Reassert zero-alpha in case Explorer reset window styles on ShowWindow.
        if cloak.is_some() {
            crate::genie_guards::reassert_layered_zero_alpha(raw);
        }
        let Some((_, location)) = read_location(raw) else {
            continue;
        };
        if bypassed(&location.dir) {
            return;
        }
        if location.is_home() {
            // Shell navigation can briefly report Home while loading a real
            // directory. Match only a fresh, confirmed Win+E and a stable view.
            if previous.as_ref() != Some(&location) {
                previous = Some(location);
                continue;
            }
            if created.elapsed() < HOME_SETTLE_DELAY {
                continue;
            }
            if flags & (FOLDERS | WIN_E) != 0 && service::consume_win_e_home(created) {
                let _home_cloak = (cloak.is_none() && is_folder_window(hwnd, pid))
                    .then(|| PreCloakGuard::engage(raw));
                close_transferred_view(raw, pid, &location);
            }
            return;
        }
        if location.selection.is_empty() && flags & FOLDERS == 0 {
            // A slow /select may arrive after the directory first becomes visible.
            // Stop waiting early once it is clear no selection is coming so a plain
            // Explorer window uncloaks promptly.
            if created.elapsed() >= REVEAL_ONLY_NO_SELECTION_TIMEOUT {
                return;
            }
            continue;
        }
        if !location.accepted(flags) {
            return;
        }
        if cloak.is_none() && is_folder_window(hwnd, pid) {
            cloak = Some(PreCloakGuard::engage(raw));
        }
        if previous.as_ref() != Some(&location) {
            previous = Some(location);
            continue;
        }
        // When both FOLDERS and REVEAL are active and selection is still empty, give
        // `/select` or `SHOpenFolderAndSelectItems` a brief window to apply the selection.
        // Once a selection is already present, hand off immediately with zero extra wait.
        if location.selection.is_empty()
            && flags & REVEAL != 0
            && created.elapsed() < SELECT_WAIT_DELAY
        {
            continue;
        }
        if location.dir.is_dir()
            && service::handoff(location.dir.clone(), location.selection.clone(), created)
        {
            close_transferred_view(raw, pid, &location);
        }
        return;
    }
}

pub(crate) fn on_created(hwnd: HWND, pid: u32) {
    let flags = FLAGS.load(Ordering::Acquire);
    if flags & (FOLDERS | REVEAL | WIN_E) == 0
        || !is_folder_window(hwnd, pid)
        || flags & SHIFT != 0 && service::shift_down()
    {
        return;
    }
    let raw = hwnd.0 as isize;
    if crate::raii::is_window_uipi_elevated(raw) || !is_explorer_process(pid) {
        return;
    }
    let should_pre_cloak = (flags & (FOLDERS | REVEAL) != 0)
        || (flags & WIN_E != 0 && service::has_recent_win_e_press());
    let Some(in_flight) = InFlightGuard::try_claim(raw, should_pre_cloak) else {
        return;
    };
    if WORKERS
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < MAX_CONCURRENT_WORKERS).then_some(n + 1)
        })
        .is_err()
    {
        return;
    }
    struct Worker;
    impl Drop for Worker {
        fn drop(&mut self) {
            WORKERS.fetch_sub(1, Ordering::AcqRel);
        }
    }
    let guard = Worker;
    // Engage zero-alpha + empty-region pre-cloak *synchronously* on EVENT_OBJECT_CREATE before
    // Explorer calls ShowWindow, eliminating the visible Win11 WinUI 3 Explorer flash on
    // third-party folder/reveal launches and any Win+E fallback.
    let pre_cloak = should_pre_cloak.then(|| PreCloakGuard::engage(raw));
    let created = Instant::now();
    // On spawn failure the moved closure (along with pre_cloak, in_flight, and guard) drops immediately.
    let _ = std::thread::Builder::new()
        .name("nanofiles-explorer".into())
        .spawn(move || {
            let _guard = guard;
            let _in_flight = in_flight;
            redirect(raw, pid, created, pre_cloak);
        });
}

/// Fast-path reinforcement on `EVENT_OBJECT_SHOW`: only acts on fresh `CabinetWClass` HWNDs
/// already owned by an active `on_created` worker so existing/restored Explorer windows are
/// never touched.
pub(crate) fn on_shown(hwnd: HWND, _pid: u32) {
    if IN_FLIGHT_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let raw = hwnd.0 as isize;
    let pre_cloaked = in_flight_slot()
        .try_lock()
        .is_ok_and(|map| map.get(&raw).copied().unwrap_or(false));
    if pre_cloaked {
        let _ = set_dwm_transitions_disabled(raw, true);
        crate::genie_guards::reassert_layered_zero_alpha(raw);
        let _ = apply_empty_window_region(raw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folders_and_reveals_are_independent_and_shell_namespaces_are_ignored() {
        let mut location = Location {
            dir: r"C:\Work".into(),
            selection: vec![],
        };
        assert!(location.accepted(FOLDERS));
        assert!(!location.accepted(REVEAL));
        location.selection.push(r"C:\Work\资料.zip".into());
        assert!(location.accepted(REVEAL));
        assert!(!location.accepted(FOLDERS));
        let trailing_slash_dir = Location {
            dir: r"C:\Work\".into(),
            selection: vec![r"C:\Work\资料.zip".into()],
        };
        assert!(trailing_slash_dir.accepted(REVEAL));
        location.selection.push(r"C:\Elsewhere\a".into());
        assert!(!location.accepted(FOLDERS | REVEAL));
        for invalid in [
            "shell:Downloads",
            "::ThisPC",
            "C:relative",
            r"\\.\PhysicalDrive0",
        ] {
            assert!(!service::valid_folder(std::path::Path::new(invalid)));
        }
    }

    #[test]
    fn in_flight_guard_tracks_and_releases_explorer_handoff_state() {
        let synthetic_hwnd = 0x7711_2233_isize;
        assert!(!is_explorer_handoff_in_flight(0));
        assert!(!is_explorer_handoff_in_flight(synthetic_hwnd));
        let guard = InFlightGuard::try_claim(synthetic_hwnd, true)
            .expect("first claim must succeed");
        assert!(is_explorer_handoff_in_flight(synthetic_hwnd));
        assert!(
            InFlightGuard::try_claim(synthetic_hwnd, true).is_none(),
            "duplicate claim on the same in-flight HWND must be rejected"
        );
        drop(guard);
        assert!(!is_explorer_handoff_in_flight(synthetic_hwnd));
    }
}
