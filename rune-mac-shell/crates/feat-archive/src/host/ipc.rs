//! Single-instance NanoArchive IPC (`HWND_MESSAGE` + `WM_COPYDATA`) with a 120ms multi-select
//! batch coalescing window for Explorer cascading context menus.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowExW, GetMessageW, GetWindowThreadProcessId, HWND_MESSAGE, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COPYDATA, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use super::cli_types::ArchiveCliCommand;

/// Multi-select Explorer context-menu batch aggregation window in milliseconds.
pub const BATCH_DEBOUNCE_MS: u64 = 120;

const IPC_MAGIC: usize = 0x4E41_5243; // "NARC"
const MAX_IPC_PAYLOAD_BYTES: usize = 512 * 1024;

#[cfg(not(test))]
const IPC_CLASS: PCWSTR = w!("NanoDock.NanoArchive.Ipc.1");
#[cfg(test)]
const IPC_CLASS: PCWSTR = w!("NanoDock.Tests.NanoArchive.Ipc.1");

/// Wire-serializable NanoArchive command forwarded between short helper processes and the live host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveIpcCommand {
    Open { path: PathBuf },
    Hub,
    ExtractSmart { archive: PathBuf, to: Option<PathBuf> },
    ExtractHere { archive: PathBuf },
    ExtractFolder { archive: PathBuf },
    QuickZip { paths: Vec<PathBuf> },
    Quick7z { paths: Vec<PathBuf> },
    CompressUi { paths: Vec<PathBuf> },
    Test { archive: PathBuf },
}

impl From<ArchiveCliCommand> for ArchiveIpcCommand {
    fn from(action: ArchiveCliCommand) -> Self {
        match action {
            ArchiveCliCommand::Open(path) => Self::Open { path },
            ArchiveCliCommand::Hub => Self::Hub,
            ArchiveCliCommand::ExtractSmart { archive, to } => Self::ExtractSmart { archive, to },
            ArchiveCliCommand::ExtractHere(archive) => Self::ExtractHere { archive },
            ArchiveCliCommand::ExtractFolder(archive) => Self::ExtractFolder { archive },
            ArchiveCliCommand::QuickZip(paths) => Self::QuickZip { paths },
            ArchiveCliCommand::Quick7z(paths) => Self::Quick7z { paths },
            ArchiveCliCommand::CompressUi(paths) => Self::CompressUi { paths },
            ArchiveCliCommand::Test(archive) => Self::Test { archive },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatchKind {
    QuickZip,
    Quick7z,
    CompressUi,
}

impl BatchKind {
    fn into_command(self, paths: Vec<PathBuf>) -> ArchiveIpcCommand {
        match self {
            Self::QuickZip => ArchiveIpcCommand::QuickZip { paths },
            Self::Quick7z => ArchiveIpcCommand::Quick7z { paths },
            Self::CompressUi => ArchiveIpcCommand::CompressUi { paths },
        }
    }
}

struct PendingBatch {
    kind: BatchKind,
    paths: Vec<PathBuf>,
    deadline: Instant,
}

/// Sliding-window (`120ms`) coalescer merging rapid multi-select Explorer right-click invocations
/// (`QuickZip`, `Quick7z`, `CompressUi`) into one batched command while flushing all other
/// commands immediately.
pub struct BatchCoalescer {
    window: Duration,
    pending: Option<PendingBatch>,
}

impl BatchCoalescer {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            pending: None,
        }
    }

    /// Pushes `cmd` at timestamp `now`, returning any commands ready to dispatch immediately.
    pub fn push(&mut self, cmd: ArchiveIpcCommand, now: Instant) -> Vec<ArchiveIpcCommand> {
        let mut ready = Vec::new();
        let incoming = match cmd {
            ArchiveIpcCommand::QuickZip { paths } => Some((BatchKind::QuickZip, paths)),
            ArchiveIpcCommand::Quick7z { paths } => Some((BatchKind::Quick7z, paths)),
            ArchiveIpcCommand::CompressUi { paths } => Some((BatchKind::CompressUi, paths)),
            other => {
                if let Some(prev) = self.pending.take() {
                    ready.push(prev.kind.into_command(prev.paths));
                }
                ready.push(other);
                return ready;
            }
        };

        let Some((kind, paths)) = incoming else {
            return ready;
        };
        if paths.is_empty() {
            return ready;
        }
        if let Some(prev) = self.pending.as_mut() {
            if prev.kind == kind && now < prev.deadline {
                append_dedup_paths(&mut prev.paths, paths);
                prev.deadline = now + self.window;
                return ready;
            }
            if let Some(flushed) = self.pending.take() {
                ready.push(flushed.kind.into_command(flushed.paths));
            }
        }
        let mut deduped = Vec::new();
        append_dedup_paths(&mut deduped, paths);
        self.pending = Some(PendingBatch {
            kind,
            paths: deduped,
            deadline: now + self.window,
        });
        ready
    }

    /// Returns the next flush deadline if a batch is waiting.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|p| p.deadline)
    }

    /// Flushes the pending batch if `now >= deadline`.
    pub fn flush_due(&mut self, now: Instant) -> Option<ArchiveIpcCommand> {
        if self.pending.as_ref().is_some_and(|p| now >= p.deadline) {
            self.pending.take().map(|p| p.kind.into_command(p.paths))
        } else {
            None
        }
    }

    /// Unconditionally flushes any pending batch (e.g. during shutdown).
    pub fn flush_all(&mut self) -> Option<ArchiveIpcCommand> {
        self.pending.take().map(|p| p.kind.into_command(p.paths))
    }
}

fn append_dedup_paths(dest: &mut Vec<PathBuf>, incoming: Vec<PathBuf>) {
    for p in incoming {
        let key = p.to_string_lossy().to_ascii_lowercase();
        if !dest
            .iter()
            .any(|existing| existing.to_string_lossy().eq_ignore_ascii_case(&key))
        {
            dest.push(p);
        }
    }
}

pub type IpcCommandCallback = Arc<dyn Fn(ArchiveIpcCommand) + Send + Sync>;

struct DispatchState {
    coalescer: BatchCoalescer,
    immediate: VecDeque<ArchiveIpcCommand>,
    shutdown: bool,
}

struct SharedDispatch {
    state: Mutex<DispatchState>,
    cv: Condvar,
}

static ACTIVE_TX: Mutex<Option<Arc<SharedDispatch>>> = Mutex::new(None);

/// Hidden `HWND_MESSAGE` server receiving forwarded `ArchiveIpcCommand` packets over `WM_COPYDATA`.
pub struct ArchiveIpcServer {
    hwnd: isize,
    shared: Arc<SharedDispatch>,
    window_thread: Option<JoinHandle<()>>,
    flush_thread: Option<JoinHandle<()>>,
}

impl ArchiveIpcServer {
    /// Starts the hidden message-window listener and its 120ms batch-coalescing flush worker.
    pub fn start(callback: IpcCommandCallback) -> Result<Self, String> {
        let shared = Arc::new(SharedDispatch {
            state: Mutex::new(DispatchState {
                coalescer: BatchCoalescer::new(Duration::from_millis(BATCH_DEBOUNCE_MS)),
                immediate: VecDeque::new(),
                shutdown: false,
            }),
            cv: Condvar::new(),
        });
        *ACTIVE_TX.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&shared));

        let shared_flush = Arc::clone(&shared);
        let flush_thread = std::thread::Builder::new()
            .name("nanoarchive-ipc-coalescer".into())
            .spawn(move || run_flush_worker(shared_flush, callback))
            .map_err(|e| format!("spawn archive ipc coalescer: {e}"))?;

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<isize, String>>(1);
        let window_thread = std::thread::Builder::new()
            .name("nanoarchive-ipc-wnd".into())
            .spawn(move || run_ipc_message_loop(ready_tx))
            .map_err(|e| format!("spawn archive ipc window thread: {e}"))?;

        let hwnd = ready_rx
            .recv()
            .map_err(|_| "archive ipc window thread exited before signaling readiness".to_owned())??;

        Ok(Self {
            hwnd,
            shared,
            window_thread: Some(window_thread),
            flush_thread: Some(flush_thread),
        })
    }
}

impl Drop for ArchiveIpcServer {
    fn drop(&mut self) {
        *ACTIVE_TX.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Ok(mut st) = self.shared.state.lock() {
            st.shutdown = true;
        }
        self.shared.cv.notify_all();
        if self.hwnd != 0 {
            // SAFETY: `self.hwnd` was created on `window_thread` and is torn down via `WM_CLOSE`.
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd as *mut _)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        if let Some(handle) = self.window_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.flush_thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_flush_worker(shared: Arc<SharedDispatch>, callback: IpcCommandCallback) {
    loop {
        let mut to_dispatch: Vec<ArchiveIpcCommand> = Vec::new();
        {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                while let Some(cmd) = st.immediate.pop_front() {
                    to_dispatch.push(cmd);
                }
                if let Some(cmd) = st.coalescer.flush_due(Instant::now()) {
                    to_dispatch.push(cmd);
                }
                if !to_dispatch.is_empty() {
                    break;
                }
                if st.shutdown {
                    if let Some(cmd) = st.coalescer.flush_all() {
                        to_dispatch.push(cmd);
                    }
                    break;
                }
                if let Some(deadline) = st.coalescer.next_deadline() {
                    let wait = deadline.saturating_duration_since(Instant::now());
                    let (next_st, _) = shared
                        .cv
                        .wait_timeout(st, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    st = next_st;
                } else {
                    st = shared.cv.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
        if to_dispatch.is_empty() {
            return;
        }
        for cmd in to_dispatch {
            callback(cmd);
        }
    }
}

fn enqueue_received_command(cmd: ArchiveIpcCommand) -> bool {
    let shared = ACTIVE_TX
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(shared) = shared else {
        return false;
    };
    {
        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let immediate = st.coalescer.push(cmd, Instant::now());
        st.immediate.extend(immediate);
    }
    shared.cv.notify_all();
    true
}

fn run_ipc_message_loop(ready_tx: mpsc::SyncSender<Result<isize, String>>) {
    // SAFETY: Hidden message-only window class and WndProc live for the duration of the process.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default().into();
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: IPC_CLASS,
            lpfnWndProc: Some(ipc_wnd_proc),
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            IPC_CLASS,
            IPC_CLASS,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        ) {
            Ok(h) => h,
            Err(err) => {
                let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {err}")));
                return;
            }
        };
        let _ = ready_tx.send(Ok(hwnd.0 as isize));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn ipc_wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLOSE {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    if msg != WM_COPYDATA || l.0 == 0 {
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    let accepted = std::panic::catch_unwind(|| {
        // SAFETY: Windows marshals WM_COPYDATA for the duration of this synchronous callback.
        let cds = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
        if cds.dwData != IPC_MAGIC
            || cds.lpData.is_null()
            || cds.cbData == 0
            || (cds.cbData as usize) > MAX_IPC_PAYLOAD_BYTES
        {
            return false;
        }
        let slice = unsafe { std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize) };
        let Ok(cmd) = serde_json::from_slice::<ArchiveIpcCommand>(slice) else {
            return false;
        };
        enqueue_received_command(cmd)
    })
    .unwrap_or(false);
    LRESULT(isize::from(accepted))
}

/// Attempts to forward `cmd` to an already-running NanoDock / NanoArchive instance via `WM_COPYDATA`.
///
/// Returns `true` when accepted by a live host so the short helper process can exit in `< 20ms`.
pub fn try_forward_to_running_instance(cmd: &ArchiveIpcCommand) -> bool {
    let Ok(mut payload) = serde_json::to_vec(cmd) else {
        return false;
    };
    if payload.is_empty() || payload.len() > MAX_IPC_PAYLOAD_BYTES {
        return false;
    }
    let packet = COPYDATASTRUCT {
        dwData: IPC_MAGIC,
        cbData: payload.len() as u32,
        lpData: payload.as_mut_ptr().cast(),
    };
    // SAFETY: Synchronous `SendMessageTimeoutW` keeps `packet` and `payload` alive until return.
    unsafe {
        let Ok(hwnd) = FindWindowExW(Some(HWND_MESSAGE), None, IPC_CLASS, IPC_CLASS) else {
            return false;
        };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut accepted = 0usize;
        let sent = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&raw const packet) as isize),
            SMTO_ABORTIFHUNG,
            5_000,
            Some(&mut accepted),
        );
        sent.0 != 0 && accepted == 1
    }
}
