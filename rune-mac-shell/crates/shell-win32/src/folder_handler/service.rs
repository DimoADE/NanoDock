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
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowExW, GetMessageW, GetWindowThreadProcessId, HWND_MESSAGE, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COPYDATA, WNDCLASSW,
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
const DEFAULT: u8 = 1;
pub(super) const FOLDERS: u8 = 2;
pub(super) const REVEAL: u8 = 4;
pub(super) const SHIFT: u8 = 8;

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
const HOME_MATCH_WINDOW: Duration = Duration::from_millis(750);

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
    if accepted && FLAGS.load(Ordering::Acquire) & FOLDERS != 0 {
        let mut presses = WIN_E_PRESSES.lock().unwrap_or_else(|e| e.into_inner());
        presses.retain(|time| time.elapsed() < HOME_MATCH_WINDOW + explorer::REDIRECT_TIMEOUT);
        presses.push_back(started);
    }
    accepted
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
    flags
}

pub fn update(prefs: &NanoFilesPreferences) -> windows_core::Result<()> {
    let _guard = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    if CALLBACK.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        return Ok(());
    }
    let next = flags(prefs);
    let before = FLAGS.swap(next, Ordering::AcqRel);
    if (next ^ before) & DEFAULT != 0
        && let Err(err) = association::set(next & DEFAULT != 0)
    {
        FLAGS.fetch_and(!DEFAULT, Ordering::AcqRel);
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
        let flags = FLAGS.load(Ordering::Acquire);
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

fn recover_if_abandoned() {
    // A forced stop can bypass Drop and the panic hook. Only undo our own
    // command, and never undo a live registration on a timeout or Shift bypass.
    if association::registered()
        && unsafe { FindWindowExW(Some(HWND_MESSAGE), None, CLASS, CLASS) }.is_err()
    {
        association::restore();
    }
}

/// Run before the normal single-instance handoff so a shell verb never replaces the live Dock.
pub fn dispatch_helper() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.as_os_str() != "--nanofiles-folder" {
        return None;
    }
    let Some(arg) = args.next() else {
        return Some(2);
    };
    let shift = shift_down();
    let path: PathBuf = Path::new(&arg).components().collect();
    if args.next().is_some() || !valid_folder(&path) || !path.is_dir() {
        return Some(2);
    }
    if forward(&path, shift) {
        return Some(0);
    }
    recover_if_abandoned();
    Some(i32::from(!open_in_explorer(&path)))
}

fn open_in_explorer(path: &Path) -> bool {
    let mut windows_dir = [0u16; 32768];
    let len = unsafe {
        windows::Win32::System::SystemInformation::GetWindowsDirectoryW(Some(&mut windows_dir))
    } as usize;
    if len == 0 || len >= windows_dir.len() {
        return false;
    }
    let explorer = PathBuf::from(OsString::from_wide(&windows_dir[..len])).join("explorer.exe");
    std::process::Command::new(explorer)
        .arg(path)
        .spawn()
        .is_ok()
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
    }
}
