//! Hardened single-threaded STA COM worker for Windows Shell operations (`OP-P0-05`).
//!
//! Strictly isolated from `shell-app`'s MTA pool:
//! - Initializes `COINIT_APARTMENTTHREADED` once per worker thread.
//! - Pumps Win32 STA messages via `MsgWaitForMultipleObjects` (`QS_ALLINPUT`, 100ms timeout) +
//!   `PeekMessageW(..., PM_REMOVE)` + `TranslateMessage` + `DispatchMessageW` so COM marshaling
//!   and Shell dialogs never deadlock.
//! - Wraps every handler invocation in `catch_unwind`, enforces per-request `recv_timeout`, and
//!   automatically respawns a fresh STA thread if the worker exits or disconnects.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    TranslateMessage, WM_QUIT,
};

use crate::model::{OpenWithApp, ShellMenuItem, TerminalKind};
use crate::vfs::ensure_os_shell_safe_path;

use super::actions::{
    delete_to_trash_sta, eject_disk_sta, open_file_sta, open_in_terminal, open_with_app_sta,
    open_with_dialog_sta, query_open_with_apps_sta, show_properties_sta,
};
use super::context_menu::{
    CachedContextMenu, invoke_system_context_menu_sta, query_system_context_menu_sta,
    show_native_context_menu_sta,
};
use super::taskbar_progress::{TaskbarProgressState, apply_taskbar_progress};

const STA_CHANNEL_BOUND: usize = 64;
const STA_WAIT_TIMEOUT_MS: u32 = 100;
const DEFAULT_NORMAL_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(120);

/// Diagnostic health counters for [`StaShellWorker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StaWorkerStats {
    pub respawn_count: u64,
    pub timeout_count: u64,
}

/// RAII manual-reset Win32 event shared between callers and the STA message loop.
struct WinEventGuard {
    handle: HANDLE,
}

// SAFETY: Win32 Event kernel handles are safe to signal and wait across threads.
unsafe impl Send for WinEventGuard {}
// SAFETY: `SetEvent` / `ResetEvent` are thread-safe kernel operations on a valid event handle.
unsafe impl Sync for WinEventGuard {}

impl WinEventGuard {
    fn new_manual_reset() -> io::Result<Self> {
        // SAFETY: Creates an unnamed manual-reset Win32 Event initialized to non-signaled.
        let handle = unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| io::Error::other(format!("CreateEventW failed: {e}")))?;
        Ok(Self { handle })
    }

    fn signal(&self) {
        // SAFETY: `self.handle` is a valid event handle until `Drop`.
        unsafe {
            let _ = SetEvent(self.handle);
        }
    }

    fn reset(&self) {
        // SAFETY: `self.handle` is a valid event handle until `Drop`.
        unsafe {
            let _ = ResetEvent(self.handle);
        }
    }
}

impl Drop for WinEventGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: Closes the event handle exactly once when the last `Arc` drops.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

struct StaComGuard(bool);

impl StaComGuard {
    fn init() -> Self {
        // SAFETY: Called once at the entry of the private STA worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for StaComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the successful `CoInitializeEx` call on the same thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

enum StaRequest {
    Ping(SyncSender<io::Result<()>>),
    DeleteToTrash(Vec<PathBuf>, SyncSender<io::Result<()>>),
    OpenFile(PathBuf, SyncSender<io::Result<()>>),
    OpenWithDialog(PathBuf, SyncSender<io::Result<()>>),
    QueryOpenWithApps(PathBuf, SyncSender<io::Result<Vec<OpenWithApp>>>),
    OpenWithApp(PathBuf, String, SyncSender<io::Result<()>>),
    EjectDisk(PathBuf, SyncSender<io::Result<()>>),
    ShowProperties(PathBuf, SyncSender<io::Result<()>>),
    OpenInTerminal(PathBuf, TerminalKind, SyncSender<io::Result<()>>),
    QueryContextMenu(PathBuf, SyncSender<io::Result<Vec<ShellMenuItem>>>),
    InvokeContextMenu(PathBuf, u32, SyncSender<io::Result<()>>),
    ShowNativeContextMenu(PathBuf, i32, i32, SyncSender<io::Result<bool>>),
    SetTaskbarProgress(isize, TaskbarProgressState, SyncSender<io::Result<()>>),
    #[cfg(test)]
    TestPanic(SyncSender<io::Result<()>>),
    #[cfg(test)]
    TestSleep(Duration, SyncSender<io::Result<()>>),
    Shutdown,
}

struct StaWorkerInner {
    tx: SyncSender<StaRequest>,
    wake_event: Arc<WinEventGuard>,
    handle: Option<JoinHandle<()>>,
}

impl StaWorkerInner {
    fn spawn() -> io::Result<Self> {
        let wake_event = Arc::new(WinEventGuard::new_manual_reset()?);
        let worker_event = Arc::clone(&wake_event);
        let (tx, rx) = mpsc::sync_channel::<StaRequest>(STA_CHANNEL_BOUND);
        let handle = thread::Builder::new()
            .name("nanofiles-sta-shell".into())
            .spawn(move || run_sta_loop(rx, worker_event))?;
        Ok(Self {
            tx,
            wake_event,
            handle: Some(handle),
        })
    }

    fn shutdown_and_join(mut self) {
        let _ = self.tx.try_send(StaRequest::Shutdown);
        self.wake_event.signal();
        drop(self.tx);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Handle to the hardened private single-threaded STA Windows Shell worker.
pub struct StaShellWorker {
    inner: Mutex<Option<StaWorkerInner>>,
    respawn_count: AtomicU64,
    timeout_count: AtomicU64,
    normal_timeout: Duration,
    interactive_timeout: Duration,
}

impl StaShellWorker {
    /// Spawns the dedicated STA Shell worker thread with default timeouts (15s / 120s).
    pub fn spawn() -> io::Result<Self> {
        Self::spawn_with_timeouts(DEFAULT_NORMAL_TIMEOUT, DEFAULT_INTERACTIVE_TIMEOUT)
    }

    /// Spawns the dedicated STA Shell worker thread with explicit timeouts.
    pub fn spawn_with_timeouts(
        normal_timeout: Duration,
        interactive_timeout: Duration,
    ) -> io::Result<Self> {
        let inner = StaWorkerInner::spawn()?;
        Ok(Self {
            inner: Mutex::new(Some(inner)),
            respawn_count: AtomicU64::new(0),
            timeout_count: AtomicU64::new(0),
            normal_timeout,
            interactive_timeout,
        })
    }

    /// Returns respawn and timeout counters observed by this worker.
    #[must_use]
    pub fn stats(&self) -> StaWorkerStats {
        StaWorkerStats {
            respawn_count: self.respawn_count.load(Ordering::Relaxed),
            timeout_count: self.timeout_count.load(Ordering::Relaxed),
        }
    }

    /// Verifies that the STA message-pumping loop is responsive, respawning automatically if dead.
    pub fn health_check(&self) -> io::Result<()> {
        self.dispatch(self.normal_timeout, StaRequest::Ping)
    }

    /// Stops any existing STA thread and spawns a fresh worker immediately.
    pub fn respawn(&self) -> io::Result<()> {
        let old = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| io::Error::other("STA Shell worker lock poisoned"))?;
            let prev = guard.take();
            let fresh = StaWorkerInner::spawn()?;
            self.respawn_count.fetch_add(1, Ordering::Relaxed);
            *guard = Some(fresh);
            prev
        };
        if let Some(worker) = old {
            worker.shutdown_and_join();
        }
        Ok(())
    }

    /// Moves files or directories into the Windows Recycle Bin via `IFileOperation`.
    pub fn delete_to_trash(&self, paths: Vec<PathBuf>) -> io::Result<()> {
        for path in &paths {
            let _ = ensure_os_shell_safe_path(path)?;
        }
        self.dispatch(self.normal_timeout, |r| StaRequest::DeleteToTrash(paths, r))
    }

    /// Opens a file or folder with its default Windows Shell association.
    pub fn open_file(&self, path: PathBuf) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.normal_timeout, |r| StaRequest::OpenFile(path, r))
    }

    /// Displays the Windows "Open With" dialog for `path`.
    pub fn open_with_dialog(&self, path: PathBuf) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.interactive_timeout, |r| StaRequest::OpenWithDialog(path, r))
    }

    /// Queries Windows Shell associated applications ("Open With" list) for `path`.
    pub fn query_open_with_apps(&self, path: PathBuf) -> io::Result<Vec<OpenWithApp>> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.normal_timeout, |r| StaRequest::QueryOpenWithApps(path, r))
    }

    /// Opens `path` using a specific Windows Shell handler returned by [`Self::query_open_with_apps`].
    pub fn open_with_app(&self, path: PathBuf, handler_id: String) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.normal_timeout, |r| StaRequest::OpenWithApp(path, handler_id, r))
    }

    /// Asks the Windows shell to safely eject a removable or optical drive.
    pub fn eject_disk(&self, path: PathBuf) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.normal_timeout, |r| StaRequest::EjectDisk(path, r))
    }

    /// Displays the native Windows Properties dialog for `path`.
    pub fn show_properties(&self, path: PathBuf) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.interactive_timeout, |r| StaRequest::ShowProperties(path, r))
    }

    /// Opens `dir` in the requested terminal (`WindowsTerminal`, `PowerShell`, or `Cmd`).
    pub fn open_in_terminal(&self, dir: PathBuf, terminal: TerminalKind) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&dir)?;
        self.dispatch(self.normal_timeout, |r| StaRequest::OpenInTerminal(dir, terminal, r))
    }

    /// On-demand query of Windows Shell context menu extensions for `path`.
    pub fn query_system_context_menu(&self, path: PathBuf) -> io::Result<Vec<ShellMenuItem>> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.normal_timeout, |r| StaRequest::QueryContextMenu(path, r))
    }

    /// Invokes a previously queried system context menu command ID for `path`.
    pub fn invoke_system_context_menu(&self, path: PathBuf, command_id: u32) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.normal_timeout, |r| StaRequest::InvokeContextMenu(path, command_id, r))
    }

    /// Displays the native Windows Shell context menu (`TrackPopupMenuEx`) at physical screen
    /// coordinates `(screen_x_px, screen_y_px)` and invokes any command selected by the user.
    pub fn show_native_context_menu(
        &self,
        path: PathBuf,
        screen_x_px: i32,
        screen_y_px: i32,
    ) -> io::Result<bool> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.dispatch(self.interactive_timeout, |r| {
            StaRequest::ShowNativeContextMenu(path, screen_x_px, screen_y_px, r)
        })
    }

    /// Updates the Windows taskbar button progress state for `hwnd` on the STA thread.
    pub fn set_taskbar_progress(&self, hwnd: isize, state: TaskbarProgressState) -> io::Result<()> {
        if hwnd == 0 {
            return Ok(());
        }
        self.dispatch(self.normal_timeout, |r| StaRequest::SetTaskbarProgress(hwnd, state, r))
    }

    fn dispatch<T>(
        &self,
        timeout: Duration,
        build: impl FnOnce(SyncSender<io::Result<T>>) -> StaRequest,
    ) -> io::Result<T> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_with_respawn(build(reply_tx))?;

        match reply_rx.recv_timeout(timeout) {
            Ok(res) => res,
            Err(RecvTimeoutError::Timeout) => {
                self.timeout_count.fetch_add(1, Ordering::Relaxed);
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "STA Shell worker request timed out",
                ))
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.invalidate_dead_worker();
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "STA Shell worker dropped reply",
                ))
            }
        }
    }

    fn send_with_respawn(&self, mut req: StaRequest) -> io::Result<()> {
        for attempt in 0..2 {
            let (tx, wake_event) = self.acquire_channel()?;
            match tx.send(req) {
                Ok(()) => {
                    wake_event.signal();
                    return Ok(());
                }
                Err(mpsc::SendError(unsent)) => {
                    req = unsent;
                    self.invalidate_dead_worker();
                    if attempt == 1 {
                        return Err(io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "STA Shell worker disconnected after respawn",
                        ));
                    }
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "STA Shell worker unavailable",
        ))
    }

    fn acquire_channel(&self) -> io::Result<(SyncSender<StaRequest>, Arc<WinEventGuard>)> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("STA Shell worker lock poisoned"))?;
        if guard.is_none() {
            let fresh = StaWorkerInner::spawn()?;
            self.respawn_count.fetch_add(1, Ordering::Relaxed);
            *guard = Some(fresh);
        }
        let worker = guard
            .as_ref()
            .ok_or_else(|| io::Error::other("STA Shell worker missing"))?;
        Ok((worker.tx.clone(), Arc::clone(&worker.wake_event)))
    }

    fn invalidate_dead_worker(&self) {
        let dead = self.inner.lock().ok().and_then(|mut guard| guard.take());
        if let Some(mut worker) = dead {
            worker.wake_event.signal();
            drop(worker.tx);
            if let Some(handle) = worker.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for StaShellWorker {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(worker) = guard.take()
        {
            worker.shutdown_and_join();
        }
    }
}

fn run_sta_loop(rx: mpsc::Receiver<StaRequest>, wake_event: Arc<WinEventGuard>) {
    let _com = StaComGuard::init();
    let mut menu_cache: Option<CachedContextMenu> = None;

    loop {
        wake_event.reset();
        let mut should_exit = false;
        loop {
            match rx.try_recv() {
                Ok(StaRequest::Shutdown) | Err(TryRecvError::Disconnected) => {
                    should_exit = true;
                    break;
                }
                Ok(req) => {
                    execute_request_guarded(req, &mut menu_cache);
                    pump_sta_messages();
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        if should_exit {
            break;
        }

        let wait_handles = [wake_event.handle];
        // SAFETY: Waits on the live manual-reset event or any queued STA window/COM message.
        unsafe {
            let _ = MsgWaitForMultipleObjects(
                Some(&wait_handles),
                false,
                STA_WAIT_TIMEOUT_MS,
                QS_ALLINPUT,
            );
        }
        pump_sta_messages();
    }
}

fn pump_sta_messages() {
    let mut msg = MSG::default();
    // SAFETY: Pumps queued Win32 messages on this STA thread so COM marshaling and Shell dialogs
    // never stall.
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_QUIT {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn run_guarded<T>(f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(res) => res,
        Err(_) => Err(io::Error::other("STA Shell worker panicked")),
    }
}

fn execute_request_guarded(req: StaRequest, menu_cache: &mut Option<CachedContextMenu>) {
    match req {
        StaRequest::Ping(r) => { let _ = r.send(Ok(())); }
        StaRequest::DeleteToTrash(p, r) => { let _ = r.send(run_guarded(|| delete_to_trash_sta(&p))); }
        StaRequest::OpenFile(p, r) => { let _ = r.send(run_guarded(|| open_file_sta(&p))); }
        StaRequest::OpenWithDialog(p, r) => { let _ = r.send(run_guarded(|| open_with_dialog_sta(&p))); }
        StaRequest::QueryOpenWithApps(p, r) => { let _ = r.send(run_guarded(|| query_open_with_apps_sta(&p))); }
        StaRequest::OpenWithApp(p, id, r) => { let _ = r.send(run_guarded(|| open_with_app_sta(&p, &id))); }
        StaRequest::EjectDisk(p, r) => { let _ = r.send(run_guarded(|| eject_disk_sta(&p))); }
        StaRequest::ShowProperties(p, r) => { let _ = r.send(run_guarded(|| show_properties_sta(&p))); }
        StaRequest::OpenInTerminal(d, t, r) => { let _ = r.send(run_guarded(|| open_in_terminal(&d, t))); }
        StaRequest::QueryContextMenu(p, r) => {
            let _ = r.send(run_guarded(|| query_system_context_menu_sta(&p, menu_cache)));
        }
        StaRequest::InvokeContextMenu(p, id, r) => {
            let _ = r.send(run_guarded(|| invoke_system_context_menu_sta(&p, id, menu_cache)));
        }
        StaRequest::ShowNativeContextMenu(p, x, y, r) => {
            let _ = r.send(run_guarded(|| show_native_context_menu_sta(&p, x, y, menu_cache)));
        }
        StaRequest::SetTaskbarProgress(hwnd, state, r) => {
            let _ = r.send(run_guarded(|| apply_taskbar_progress(hwnd, state)));
        }
        #[cfg(test)]
        StaRequest::TestPanic(r) => {
            let _ = r.send(run_guarded::<()>(|| panic!("simulated STA handler panic")));
        }
        #[cfg(test)]
        StaRequest::TestSleep(delay, r) => {
            let _ = r.send(run_guarded(|| {
                thread::sleep(delay);
                Ok(())
            }));
        }
        StaRequest::Shutdown => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sta_worker_catches_handler_panic_without_killing_thread() {
        let worker = StaShellWorker::spawn().expect("spawn STA worker");
        let err = worker
            .dispatch(Duration::from_secs(2), StaRequest::TestPanic)
            .expect_err("panic must return io::Error");
        assert!(err.to_string().contains("STA Shell worker panicked"));
        worker.health_check().expect("worker remains healthy");
        assert_eq!(worker.stats().respawn_count, 0);
    }

    #[test]
    fn sta_worker_enforces_request_timeout_and_auto_respawns() {
        let worker = StaShellWorker::spawn_with_timeouts(
            Duration::from_millis(60),
            Duration::from_millis(120),
        )
        .expect("spawn STA worker");

        let err = worker
            .dispatch(Duration::from_millis(50), |reply| {
                StaRequest::TestSleep(Duration::from_millis(180), reply)
            })
            .expect_err("slow request must time out");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(worker.stats().timeout_count, 1);

        worker.invalidate_dead_worker();
        worker
            .health_check()
            .expect("auto-respawned worker responds");
        assert_eq!(worker.stats().respawn_count, 1);
    }
}
