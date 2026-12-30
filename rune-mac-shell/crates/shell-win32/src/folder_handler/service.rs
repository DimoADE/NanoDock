use std::collections::VecDeque;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, FindWindowExW, GetMessageW, GetWindowThreadProcessId,
    HWND_MESSAGE, MSG, MSGFLT_ALLOW, PostMessageW, PostQuitMessage, RegisterClassW,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COPYDATA,
    WNDCLASSW,
};
use windows_core::{PCWSTR, w};

use super::{association, explorer};
use crate::NanoFilesPreferences;

#[cfg(not(test))]
const CLASS: PCWSTR = w!("NanoDock.NanoFiles.FolderHandler.1");
#[cfg(test)]
const CLASS: PCWSTR = w!("NanoDock.Tests.NanoFiles.FolderHandler.1");
const OPEN: usize = 0x4e464f50;
const SHIFT_OPEN: usize = OPEN + 1;
const OPEN_NEW_WINDOW: usize = OPEN + 2;
const SHIFT_OPEN_NEW_WINDOW: usize = OPEN + 3;
const DEFAULT: u8 = 1;
pub(super) const FOLDERS: u8 = 2;
pub(super) const REVEAL: u8 = 4;
pub(super) const SHIFT: u8 = 8;
pub(super) const WIN_E: u8 = 16;

#[derive(Debug, PartialEq, Eq)]
pub enum FolderOpen {
    NewWindow,
    Browse {
        path: PathBuf,
        selection: Vec<PathBuf>,
    },
}

pub(super) type OpenFolder = Arc<dyn Fn(FolderOpen) -> bool + Send + Sync>;
static CALLBACK: Mutex<Option<OpenFolder>> = Mutex::new(None);
static VERB_QUEUE: Mutex<Option<mpsc::SyncSender<FolderRequest>>> = Mutex::new(None);
static CONFIG: Mutex<()> = Mutex::new(());
pub(super) static FLAGS: AtomicU8 = AtomicU8::new(0);

pub(super) fn shift_down() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0 }
}

enum Source {
    Verb(PathBuf),
    Explorer(PathBuf),
}

struct FolderRequest {
    source: Source,
    started: Instant,
}

impl FolderRequest {
    fn duplicates(&self, other: &Self) -> bool {
        let (verb, explorer) = match (&self.source, &other.source) {
            (Source::Verb(verb), Source::Explorer(explorer))
            | (Source::Explorer(explorer), Source::Verb(verb)) => (verb, explorer),
            _ => return false,
        };
        verb.as_os_str().eq_ignore_ascii_case(explorer.as_os_str())
            && self
                .started
                .max(other.started)
                .duration_since(self.started.min(other.started))
                <= Duration::from_millis(750)
    }
}

static LAST_OPEN: Mutex<Option<FolderRequest>> = Mutex::new(None);
// Explorer reports Home only after its window has settled. Another Win+E
// can arrive in that interval, so keep each accepted press separately.
static WIN_E_PRESSES: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
// Track last low-level hook Win+E timestamp so if Windows also fires the
// CLSID opennewwindow verb for the same press we never open two windows.
static LAST_HOOK_WIN_E: Mutex<Option<Instant>> = Mutex::new(None);
const HOME_MATCH_WINDOW: Duration = Duration::from_millis(1200);
const SHELL_NEW_WINDOW_DEDUP: Duration = Duration::from_millis(150);

pub(super) fn has_recent_win_e_press() -> bool {
    WIN_E_PRESSES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|started| started.elapsed() < HOME_MATCH_WINDOW)
}

pub(super) fn consume_win_e_home(created: Instant) -> bool {
    let mut presses = WIN_E_PRESSES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(index) = presses.iter().rposition(|&started| {
        created
            .checked_duration_since(started)
            .is_some_and(|elapsed| elapsed < HOME_MATCH_WINDOW)
    }) else {
        return false;
    };
    presses.remove(index);
    true
}

fn queue_folder(source: Source) -> bool {
    let request = FolderRequest {
        source,
        started: Instant::now(),
    };
    VERB_QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|sender| sender.try_send(request).is_ok())
}

/// Called on the shortcut worker. A new window does not share a directory
/// enumeration with a folder verb and must not wait behind its acknowledgement.
pub fn queue_win_e() -> bool {
    let started = Instant::now();
    let callback = CALLBACK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let accepted = callback.is_some_and(|cb| cb(FolderOpen::NewWindow));
    if accepted {
        *LAST_HOOK_WIN_E.lock().unwrap_or_else(|e| e.into_inner()) = Some(started);
        if FLAGS.load(Ordering::Acquire) & (FOLDERS | WIN_E) != 0 {
            let mut presses = WIN_E_PRESSES.lock().unwrap_or_else(|e| e.into_inner());
            presses.retain(|time| time.elapsed() < HOME_MATCH_WINDOW + explorer::REDIRECT_TIMEOUT);
            presses.push_back(started);
        }
    }
    accepted
}

fn queue_shell_new_window() -> bool {
    let recently_opened_by_hook = LAST_HOOK_WIN_E
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|at| at.elapsed() <= SHELL_NEW_WINDOW_DEDUP);
    if recently_opened_by_hook {
        return true;
    }
    let callback = CALLBACK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    callback.is_some_and(|cb| cb(FolderOpen::NewWindow))
}

pub(super) fn handoff(path: PathBuf, selection: Vec<PathBuf>, started: Instant) -> bool {
    open(
        FolderRequest {
            source: Source::Explorer(path),
            started,
        },
        selection,
    )
}

fn open(request: FolderRequest, selection: Vec<PathBuf>) -> bool {
    // The engine cancels its previous enumeration on navigation. Hold this
    // lock through acknowledgement to serialize folder and reveal requests.
    let mut last = LAST_OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if selection.is_empty() && last.as_ref().is_some_and(|prev| request.duplicates(prev)) {
        last.take();
        return true;
    }
    let callback = CALLBACK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let folder_only = selection.is_empty();
    let target = match &request.source {
        Source::Explorer(path) | Source::Verb(path) => FolderOpen::Browse {
            path: path.clone(),
            selection,
        },
    };
    let accepted = callback.is_some_and(|cb| cb(target));
    if accepted {
        *last = folder_only.then_some(request);
    }
    accepted
}

fn flags(p: &NanoFilesPreferences) -> u8 {
    if !p.enabled {
        return 0;
    }
    let mut flags = 0;
    if p.default_file_manager {
        flags |= DEFAULT;
    }
    if p.intercept_external_folders {
        flags |= FOLDERS;
    }
    if p.intercept_reveal {
        flags |= REVEAL;
    }
    if p.shift_bypass {
        flags |= SHIFT;
    }
    if p.intercept_win_e {
        flags |= WIN_E;
    }
    flags
}

pub(super) fn clear_flags_on_emergency_restore() {
    FLAGS.store(0, Ordering::Release);
}

pub fn update(prefs: &NanoFilesPreferences) -> windows_core::Result<()> {
    let _guard = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    if CALLBACK.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        return Ok(());
    }
    let next = flags(prefs);
    let before = FLAGS.swap(next, Ordering::AcqRel);
    let prev_folders = before & DEFAULT != 0;
    let next_folders = next & DEFAULT != 0;
    let prev_clsid = before & (DEFAULT | WIN_E) != 0;
    let next_clsid = next & (DEFAULT | WIN_E) != 0;
    if (prev_folders != next_folders || prev_clsid != next_clsid)
        && let Err(err) = association::sync(next_folders, next_clsid)
    {
        if next_folders {
            FLAGS.fetch_and(!DEFAULT, Ordering::AcqRel);
        }
        return Err(err);
    }
    Ok(())
}

pub struct FolderHandler(Receiver);

struct Receiver {
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
    worker: Option<JoinHandle<()>>,
}

impl FolderHandler {
    pub fn start(callback: OpenFolder) -> windows_core::Result<Self> {
        let receiver = Receiver::start(callback)?;
        crate::register_extra_emergency_restore_hook(association::emergency_restore);
        crate::register_extra_emergency_restore_hook(explorer::emergency_restore_in_flight);
        Ok(Self(receiver))
    }
}

impl Receiver {
    fn start(callback: OpenFolder) -> windows_core::Result<Self> {
        // The shell helper must learn who owns the request before its IPC timeout.
        // Directory I/O, rendering and fallback all belong to the accepting process.
        let (sender, requests) = mpsc::sync_channel::<FolderRequest>(32);
        let worker = std::thread::Builder::new()
            .name("nanofiles-folder-open".into())
            .spawn(move || {
                for request in requests {
                    match &request.source {
                        Source::Verb(path) if path.is_dir() => {
                            let path = path.clone();
                            if FLAGS.load(Ordering::Acquire) & DEFAULT == 0
                                || !open(request, Vec::new())
                            {
                                explorer::bypass_once(path.clone());
                                let _ = open_in_explorer(&path);
                            }
                        }
                        _ => {}
                    }
                }
            })?;
        let (ready, result) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("nanofiles-folder-handler".into())
            .spawn(move || {
                let _com = crate::ComGuard::init_sta();
                // SAFETY: class and procedure live until process exit. The HWND belongs
                // to this thread, which also handles its teardown.
                unsafe {
                    let instance = GetModuleHandleW(None).unwrap_or_default().into();
                    let class = WNDCLASSW {
                        hInstance: instance,
                        lpszClassName: CLASS,
                        lpfnWndProc: Some(handler_proc),
                        ..Default::default()
                    };
                    let _ = RegisterClassW(&class);
                    let window = CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        CLASS,
                        CLASS,
                        WINDOW_STYLE(0),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        Some(instance),
                        None,
                    );
                    let hwnd = match window {
                        Ok(hwnd) => hwnd,
                        Err(e) => {
                            let _ = ready.send(Err(e));
                            return;
                        }
                    };
                    // Allow medium-integrity shell verb helpers (`--nanofiles-folder` /
                    // `--nanofiles-open`) to forward `WM_COPYDATA` when NanoDock runs elevated.
                    let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
                    let _ = ready.send(Ok(hwnd.0 as isize));
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        DispatchMessageW(&msg);
                    }
                    let _ = DestroyWindow(hwnd);
                }
            })?;
        let hwnd = result
            .recv()
            .map_err(|_| windows_core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))??;
        LAST_OPEN.lock().unwrap_or_else(|e| e.into_inner()).take();
        WIN_E_PRESSES.lock().unwrap_or_else(|e| e.into_inner()).clear();
        LAST_HOOK_WIN_E.lock().unwrap_or_else(|e| e.into_inner()).take();
        *CALLBACK.lock().unwrap_or_else(|e| e.into_inner()) = Some(callback);
        *VERB_QUEUE.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender);
        Ok(Self {
            hwnd,
            thread: Some(thread),
            worker: Some(worker),
        })
    }
}

impl Drop for FolderHandler {
    fn drop(&mut self) {
        let _guard = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
        self.0.deactivate();
        association::restore();
    }
}

impl Receiver {
    fn deactivate(&self) {
        if VERB_QUEUE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .is_none()
        {
            return;
        }
        *CALLBACK.lock().unwrap_or_else(|e| e.into_inner()) = None;
        FLAGS.store(0, Ordering::Release);
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.deactivate();
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        if let Some(worker_handle) = self.worker.take() {
            let _ = worker_handle.join();
        }
    }
}

unsafe extern "system" fn handler_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLOSE {
        unsafe {
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }
    if msg != WM_COPYDATA || l.0 == 0 {
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    let ok = std::panic::catch_unwind(|| {
        // SAFETY: Windows marshals WM_COPYDATA and keeps its bytes live for this call.
        let data = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
        let flags = FLAGS.load(Ordering::Acquire);
        if matches!(data.dwData, OPEN_NEW_WINDOW | SHIFT_OPEN_NEW_WINDOW) {
            if flags & (DEFAULT | WIN_E) == 0
                || (data.dwData == SHIFT_OPEN_NEW_WINDOW && flags & SHIFT != 0)
            {
                return false;
            }
            return queue_shell_new_window();
        }
        if !matches!(data.dwData, OPEN | SHIFT_OPEN)
            || data.lpData.is_null()
            || !(2..=65534).contains(&data.cbData)
            || data.cbData % 2 != 0
        {
            return false;
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) };
        let wide: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|x| u16::from_le_bytes(*x))
            .collect();
        if wide.contains(&0) {
            return false;
        }
        let path = PathBuf::from(OsString::from_wide(&wide));
        if !valid_folder(&path) {
            return false;
        }
        if flags & DEFAULT != 0
            && !(data.dwData == SHIFT_OPEN && flags & SHIFT != 0)
            && queue_folder(Source::Verb(path.clone()))
        {
            return true;
        }
        explorer::bypass_once(path);
        false
    })
    .unwrap_or(false);
    LRESULT(isize::from(ok))
}

pub(super) fn is_home_or_this_pc_spec(raw: &str) -> bool {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed == "." || trimmed == r"\." {
        return true;
    }
    let normalized = trimmed
        .strip_prefix("shell:::")
        .or_else(|| trimmed.strip_prefix("SHELL:::"))
        .unwrap_or(trimmed);
    [
        "::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}", // Home
        "{F874310E-B6B7-47DC-BC84-B9E6B38F5903}",
        "::{679F85CB-0220-4080-B29B-5540CC05AAB6}", // Quick access
        "{679F85CB-0220-4080-B29B-5540CC05AAB6}",
        "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", // This PC
        "{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
        "::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}", // File Explorer CLSID
        "{52205FD8-5DFB-447D-801A-D0B52F2E83E1}",
    ]
    .iter()
    .any(|id| normalized.eq_ignore_ascii_case(id))
}

pub(super) fn valid_folder(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(_, _)))
        && !path.as_os_str().to_string_lossy().contains('"')
}

fn forward(path: &Path, shift: bool) -> bool {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.is_empty() || wide.len() > 32767 {
        return false;
    }
    let packet = COPYDATASTRUCT {
        dwData: if shift { SHIFT_OPEN } else { OPEN },
        cbData: (wide.len() * 2) as u32,
        lpData: wide.as_mut_ptr().cast(),
    };
    // SAFETY: synchronous message, so both buffers live through the copy.
    unsafe {
        let Ok(hwnd) = FindWindowExW(Some(HWND_MESSAGE), None, CLASS, CLASS) else {
            return false;
        };
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut accepted = 0;
        let result = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&raw const packet) as isize),
            SMTO_ABORTIFHUNG,
            5500,
            Some(&mut accepted),
        );
        result.0 != 0 && accepted == 1
    }
}

fn forward_new_window(shift: bool) -> bool {
    let packet = COPYDATASTRUCT {
        dwData: if shift {
            SHIFT_OPEN_NEW_WINDOW
        } else {
            OPEN_NEW_WINDOW
        },
        cbData: 0,
        lpData: std::ptr::null_mut(),
    };
    unsafe {
        let Ok(hwnd) = FindWindowExW(Some(HWND_MESSAGE), None, CLASS, CLASS) else {
            return false;
        };
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut accepted = 0;
        let result = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&raw const packet) as isize),
            SMTO_ABORTIFHUNG,
            5500,
            Some(&mut accepted),
        );
        result.0 != 0 && accepted == 1
    }
}

fn recover_if_abandoned() {
    // A forced stop can bypass Drop and the panic hook. Only undo our own
    // command, and never undo a live registration on a timeout or Shift bypass.
    if association::any_registered()
        && unsafe { FindWindowExW(Some(HWND_MESSAGE), None, CLASS, CLASS) }.is_err()
    {
        association::restore();
    }
}

fn resolve_helper_target_arg(raw_args: Vec<OsString>) -> Option<OsString> {
    let non_empty: Vec<OsString> = raw_args
        .into_iter()
        .filter(|a| !a.to_string_lossy().trim().is_empty())
        .collect();
    match non_empty.len() {
        0 => None,
        1 => non_empty.into_iter().next(),
        _ => {
            let mut joined = OsString::new();
            for (idx, part) in non_empty.into_iter().enumerate() {
                if idx > 0 {
                    joined.push(" ");
                }
                joined.push(part);
            }
            Some(joined)
        }
    }
}

/// Run before the normal single-instance handoff so a shell verb never replaces the live Dock.
pub fn dispatch_helper() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let flag = args.next()?;
    let is_open_verb = flag.as_os_str() == "--nanofiles-open";
    let is_folder_verb = flag.as_os_str() == "--nanofiles-folder";
    if !is_open_verb && !is_folder_verb {
        return None;
    }
    let shift = shift_down();
    let raw_arg = resolve_helper_target_arg(args.collect());
    let raw_str = raw_arg
        .as_ref()
        .map(|s| s.to_string_lossy().trim().trim_matches('"').to_owned())
        .unwrap_or_default();

    // Home / Quick Access / This PC / empty opennewwindow invocation -> open new NanoFiles window.
    if is_home_or_this_pc_spec(&raw_str) {
        if forward_new_window(shift) {
            return Some(0);
        }
        recover_if_abandoned();
        return Some(i32::from(!open_raw_in_explorer(raw_arg.as_deref())));
    }

    let Some(arg) = raw_arg else {
        return Some(2);
    };
    let clean_arg = arg.to_string_lossy().trim().trim_matches('"').to_owned();
    let path: PathBuf = Path::new(&clean_arg).components().collect();
    if valid_folder(&path) && path.is_dir() {
        if forward(&path, shift) {
            return Some(0);
        }
        recover_if_abandoned();
        return Some(i32::from(!open_in_explorer(&path)));
    }

    // Virtual shell namespaces (Control Panel, Network, Printers, etc.) cannot be browsed
    // natively by NanoFiles — seamlessly hand them back to Windows Explorer like Arke does.
    let raw_trimmed = raw_str.trim_end_matches(r"\.");
    let fallback_arg = if raw_trimmed.is_empty() {
        None
    } else {
        Some(std::ffi::OsStr::new(raw_trimmed))
    };
    Some(i32::from(!open_raw_in_explorer(fallback_arg)))
}

fn open_raw_in_explorer(arg: Option<&std::ffi::OsStr>) -> bool {
    let mut windows_dir = [0u16; 32768];
    let len = unsafe {
        windows::Win32::System::SystemInformation::GetWindowsDirectoryW(Some(&mut windows_dir))
    } as usize;
    if len == 0 || len >= windows_dir.len() {
        return false;
    }
    let explorer = PathBuf::from(OsString::from_wide(&windows_dir[..len])).join("explorer.exe");
    let mut cmd = std::process::Command::new(explorer);
    if let Some(target) = arg
        && !target.is_empty()
    {
        cmd.arg(target);
    }
    cmd.spawn().is_ok()
}

fn open_in_explorer(path: &Path) -> bool {
    open_raw_in_explorer(Some(path.as_os_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_window_handles_unicode_paths_bypass_and_shutdown() {
        let _serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("NanoFiles 目录 {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let (release, pause) = mpsc::channel();
        let pause = Mutex::new(pause);
        let receiver = Receiver::start(Arc::new(move |request| {
            if request == FolderOpen::NewWindow {
                tx.send(request).unwrap();
                return true;
            }
            tx.send(request).unwrap();
            // Simulate a slow first frame. IPC must finish before the UI responds.
            pause
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(2))
                .unwrap();
            true
        }))
        .unwrap();
        assert!(!forward(&dir, false));
        FLAGS.store(DEFAULT | SHIFT, Ordering::Release);
        assert!(!forward(&dir, true));
        assert!(!forward(Path::new("relative"), false));
        assert!(rx.try_recv().is_err());
        assert!(forward(&dir, false));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            FolderOpen::Browse {
                path: dir.clone(),
                selection: vec![]
            }
        );
        release.send(()).unwrap();
        assert!(handoff(dir.clone(), vec![], Instant::now()));
        assert!(
            rx.try_recv().is_err(),
            "one shell action must not create two tabs"
        );
        FLAGS.store(DEFAULT | FOLDERS, Ordering::Release);
        assert!(forward(&dir, true));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            FolderOpen::Browse {
                path: dir.clone(),
                selection: vec![]
            }
        );
        // The previous folder request is still waiting on its first frame.
        // Every press must independently reach NanoFiles during that wait.
        let mut created = Vec::new();
        for _ in 0..6 {
            assert!(queue_win_e());
            created.push(Instant::now());
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(2)).unwrap(),
                FolderOpen::NewWindow
            );
        }
        release.send(()).unwrap();
        assert!(!consume_win_e_home(Instant::now() + Duration::from_secs(2)));
        for time in created {
            assert!(consume_win_e_home(time));
        }
        assert!(!consume_win_e_home(Instant::now()));
        let selected = vec![dir.join("selected.txt")];
        release.send(()).unwrap();
        assert!(handoff(dir.clone(), selected.clone(), Instant::now()));
        assert_eq!(
            rx.try_recv().unwrap(),
            FolderOpen::Browse {
                path: dir.clone(),
                selection: selected
            }
        );
        receiver.deactivate();
        assert!(!queue_win_e());
        drop(receiver);
        assert!(!forward(&dir, false));
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn shell_verb_preserves_drive_roots_and_share_paths() {
        for raw in [r"C:\", r"C:\Test Folder", r"\\server\share\测试"] {
            let arg = format!(r"{raw}\.");
            let path: PathBuf = Path::new(&arg).components().collect();
            assert_eq!(path, Path::new(raw));
            assert!(valid_folder(&path));
        }
        assert_eq!(
            resolve_helper_target_arg(vec![
                OsString::from(r"C:\AI"),
                OsString::from(r"Projects\Demo\."),
                OsString::from("  "),
            ]),
            Some(OsString::from(r"C:\AI Projects\Demo\."))
        );
        assert_eq!(resolve_helper_target_arg(vec![OsString::from(" ")]), None);
    }

    #[test]
    fn home_and_this_pc_specs_route_to_new_window_while_control_panel_falls_back() {
        for home in [
            "",
            ".",
            r"\.",
            "::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}",
            "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
            "::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}",
        ] {
            assert!(is_home_or_this_pc_spec(home), "expected home spec: {home}");
        }
        for other in [
            r"C:\Users",
            "::{26EE0668-A00A-44D7-9371-BEB064C98683}", // Control Panel
            "::{645FF040-5081-101B-9F08-00AA002F954E}", // Recycle Bin
        ] {
            assert!(
                !is_home_or_this_pc_spec(other),
                "unexpected home spec: {other}"
            );
        }
    }
}
