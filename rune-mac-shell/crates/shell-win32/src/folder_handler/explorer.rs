//! Inspect only newly created folder windows. Keep the original until NanoFiles
//! acknowledges the exact directory and selection, and verify both again before closing.
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    Folder2, IShellFolderViewDual, IShellWindows, IWebBrowser2, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowThreadProcessId, IsWindowVisible,
};
use windows_core::Interface;

use super::service::{self, FLAGS, FOLDERS, REVEAL, SHIFT, WIN_E};

static BYPASS: Mutex<Vec<(Instant, PathBuf)>> = Mutex::new(Vec::new());
static WORKERS: AtomicUsize = AtomicUsize::new(0);
pub(super) const REDIRECT_TIMEOUT: Duration = Duration::from_secs(2);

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
        flags & kind != 0
            && service::valid_folder(&self.dir)
            && self.selection.iter().all(|p| {
                p.parent().is_some_and(|parent| {
                    parent
                        .as_os_str()
                        .eq_ignore_ascii_case(self.dir.as_os_str())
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
    for _ in 0..20 {
        if !is_folder_window(hwnd, pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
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

fn redirect(raw: isize, pid: u32, created: Instant) {
    let _com = crate::ComGuard::init_sta();
    let hwnd = HWND(raw as *mut _);
    if crate::raii::is_window_uipi_elevated(raw) {
        return;
    }
    let (exe, _) = crate::window_tracker::query_process_exe_and_aumid(pid);
    if !exe
        .as_deref()
        .and_then(std::path::Path::file_name)
        .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))
    {
        return;
    }
    if !is_folder_window(hwnd, pid) {
        return;
    }
    let mut previous = None;
    let mut cloak = None;
    // Explorer registers its automation object and applies /select after creating the HWND.
    while created.elapsed() < REDIRECT_TIMEOUT {
        std::thread::sleep(Duration::from_millis(35));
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
            if created.elapsed() < Duration::from_millis(250) {
                continue;
            }
            if flags & (FOLDERS | WIN_E) != 0 && service::consume_win_e_home(created) {
                close_transferred_view(raw, pid, &location);
            }
            return;
        }
        if location.selection.is_empty() && flags & FOLDERS == 0 {
            // A slow /select may arrive well after the directory first becomes visible.
            continue;
        }
        if !location.accepted(flags) {
            return;
        }
        if previous.as_ref() != Some(&location) {
            // Keep Explorer live for COM selection and rollback. Dropping this
            // token restores its original appearance on every rejected path.
            if cloak.is_none() && is_folder_window(hwnd, pid) {
                cloak = crate::try_cloak_via_layered_alpha(raw);
            }
            previous = Some(location);
            continue;
        }
        if location.selection.is_empty() && created.elapsed() < Duration::from_millis(240) {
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
    if WORKERS
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < 4).then_some(n + 1)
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
    let raw = hwnd.0 as isize;
    let created = Instant::now();
    let _ = std::thread::Builder::new()
        .name("nanofiles-explorer".into())
        .spawn(move || {
            let _guard = guard;
            redirect(raw, pid, created);
        });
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
}
