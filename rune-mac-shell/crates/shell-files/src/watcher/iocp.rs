//! Windows native dual-isolated IOCP directory watcher (`FS-P1-02`).
//!
//! Runs independent I/O Completion Port loops for local volumes (`nanofiles-iocp-local`) and
//! network/WSL volumes (`nanofiles-iocp-net`) so SMB stalls never delay local notifications.
//! Uses `ReadDirectoryChangesExW(ReadDirectoryNotifyExtendedInformation)` to emit [`DirDeltaOp`]
//! without secondary `stat` calls, automatically downgrading per-volume to `ReadDirectoryChangesW`
//! when a driver returns `ERROR_INVALID_FUNCTION`, `ERROR_INVALID_PARAMETER`, or `ERROR_NOT_SUPPORTED`.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_IO_PENDING,
    ERROR_NOT_SUPPORTED, ERROR_NOTIFY_ENUM_DIR, ERROR_OPERATION_ABORTED, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ACTION, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED,
    FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_PINNED, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_ATTRIBUTE_UNPINNED,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE,
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_NOTIFY_EXTENDED_INFORMATION, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetFileAttributesExW, GetFileExInfoStandard, OPEN_EXISTING,
    ReadDirectoryChangesExW, ReadDirectoryChangesW, ReadDirectoryNotifyExtendedInformation,
    WIN32_FILE_ATTRIBUTE_DATA,
};
use windows::Win32::System::IO::{
    CancelIoEx, CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED,
    PostQueuedCompletionStatus,
};
use windows::Win32::System::Threading::INFINITE;
use windows::core::{HRESULT, PCWSTR};

use crate::fs_listing::{filetime_to_unix_secs, is_network_path};
use crate::model::{CloudFileState, DirDeltaOp, FileEntry};
use crate::win_shell::net_probe::{DEFAULT_PROBE_TIMEOUT, global_net_probe};

/// 64 KiB 8-byte-aligned notification buffer per watched directory (8192 * 8 bytes).
const NOTIFY_BUF_U64_LEN: usize = 8192;
const WAKE_CMD_KEY: usize = 0;
const SHUTDOWN_KEY: usize = usize::MAX;
const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_millis(1500);
const NET_REGISTER_ACK_TIMEOUT: Duration = Duration::from_millis(900);
const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
const TICKS_PER_SEC: i64 = 10_000_000;

const NOTIFY_FILTER: FILE_NOTIFY_CHANGE = FILE_NOTIFY_CHANGE(
    FILE_NOTIFY_CHANGE_FILE_NAME.0
        | FILE_NOTIFY_CHANGE_DIR_NAME.0
        | FILE_NOTIFY_CHANGE_ATTRIBUTES.0
        | FILE_NOTIFY_CHANGE_SIZE.0
        | FILE_NOTIFY_CHANGE_LAST_WRITE.0
        | FILE_NOTIFY_CHANGE_CREATION.0,
);

/// Isolation channel separating local disk watches from network/WSL watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WatchChannel {
    Local,
    Network,
}

/// Raw notification emitted by an IOCP worker loop toward the debounce/coalescing layer.
#[derive(Debug, Clone)]
pub enum IocpWatchEvent {
    Delta {
        dir: PathBuf,
        ops: Vec<DirDeltaOp>,
        requires_rescan: bool,
    },
    Overflow {
        dir: PathBuf,
    },
}

pub(crate) type IocpEventSink = Arc<dyn Fn(IocpWatchEvent) + Send + Sync + 'static>;

static PLAIN_ONLY_VOLUMES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn plain_only_volumes() -> &'static Mutex<HashSet<String>> {
    PLAIN_ONLY_VOLUMES.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Classifies `dir` into [`WatchChannel::Local`] or [`WatchChannel::Network`].
#[must_use]
pub fn classify_watch_channel(dir: &Path) -> WatchChannel {
    if is_network_path(dir) {
        WatchChannel::Network
    } else {
        WatchChannel::Local
    }
}

/// Extracts a normalized volume prefix key used for per-volume `plain_only` fallback tracking.
#[must_use]
pub fn volume_prefix_key(dir: &Path) -> String {
    let raw = dir.to_string_lossy().replace('/', "\\");
    let trimmed = raw.trim();
    if trimmed.get(..8).is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\unc\")) {
        return unc_share_prefix_lower(&trimmed[8..]);
    }
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    if let Some(rest) = stripped.strip_prefix(r"\\") {
        return unc_share_prefix_lower(rest);
    }
    let bytes = stripped.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return format!("{}:\\", (bytes[0] as char).to_ascii_lowercase());
    }
    stripped.trim_end_matches('\\').to_ascii_lowercase()
}

fn unc_share_prefix_lower(after_slashes: &str) -> String {
    let mut parts = after_slashes.split('\\').filter(|s| !s.is_empty());
    let host = parts.next().unwrap_or("");
    match parts.next() {
        Some(share) => format!(r"\\{host}\{share}").to_ascii_lowercase(),
        None => format!(r"\\{host}").to_ascii_lowercase(),
    }
}

/// Returns `true` when `dir`'s volume has been downgraded to standard `ReadDirectoryChangesW`.
#[must_use]
pub fn is_volume_plain_only(dir: &Path) -> bool {
    let key = volume_prefix_key(dir);
    plain_only_volumes().lock().ok().is_some_and(|set| set.contains(&key))
}

/// Records `dir`'s volume as `plain_only` so subsequent watches bypass `ReadDirectoryChangesExW`.
pub fn mark_volume_plain_only(dir: &Path) {
    let key = volume_prefix_key(dir);
    if !key.is_empty()
        && let Ok(mut set) = plain_only_volumes().lock()
    {
        set.insert(key);
    }
}

#[derive(Clone, Copy)]
struct SendHandle(HANDLE);

// SAFETY: Win32 IOCP handles are process-wide kernel objects safe to transfer to a worker thread;
// `IocpLoopHandle::drop` closes the handle only after joining the worker thread.
unsafe impl Send for SendHandle {}

enum LoopCmd {
    Register {
        key: String,
        dir: PathBuf,
        ack: mpsc::SyncSender<io::Result<()>>,
    },
    Unregister {
        key: String,
    },
    UnregisterAll,
}

struct IocpLoopHandle {
    iocp: SendHandle,
    cmd_tx: mpsc::Sender<LoopCmd>,
    handle: Option<JoinHandle<()>>,
}

impl IocpLoopHandle {
    fn spawn(channel: WatchChannel, sink: IocpEventSink) -> io::Result<Self> {
        // SAFETY: Creating a standalone IOCP with concurrency 1.
        let iocp = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
            .map_err(win_err_to_io)?;
        let send_iocp = SendHandle(iocp);
        let (cmd_tx, cmd_rx) = mpsc::channel::<LoopCmd>();
        let thread_name = match channel {
            WatchChannel::Local => "nanofiles-iocp-local",
            WatchChannel::Network => "nanofiles-iocp-net",
        };
        let worker_iocp = send_iocp;
        let handle = match thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                let iocp_handle = worker_iocp;
                iocp_worker_loop(iocp_handle.0, cmd_rx, sink);
            })
        {
            Ok(h) => h,
            Err(err) => {
                // SAFETY: Worker thread did not start; release the new IOCP handle.
                unsafe {
                    let _ = CloseHandle(iocp);
                }
                return Err(err);
            }
        };
        Ok(Self {
            iocp: send_iocp,
            cmd_tx,
            handle: Some(handle),
        })
    }

    fn post_cmd(&self, cmd: LoopCmd) {
        if self.cmd_tx.send(cmd).is_ok() {
            // SAFETY: `self.iocp.0` stays open until `Drop` joins the worker thread.
            unsafe {
                let _ = PostQueuedCompletionStatus(self.iocp.0, 0, WAKE_CMD_KEY, None);
            }
        }
    }
}

impl Drop for IocpLoopHandle {
    fn drop(&mut self) {
        // SAFETY: Signal graceful shutdown on the IOCP before joining the worker thread.
        unsafe {
            let _ = PostQueuedCompletionStatus(self.iocp.0, 0, SHUTDOWN_KEY, None);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        // SAFETY: Worker thread has terminated; close the IOCP handle once.
        unsafe {
            let _ = CloseHandle(self.iocp.0);
        }
    }
}

/// Dual-isolated IOCP watcher backend owning lazy local and network IOCP worker loops.
pub(crate) struct IocpWatcherEngine {
    sink: IocpEventSink,
    local: Option<IocpLoopHandle>,
    network: Option<IocpLoopHandle>,
    dir_channels: HashMap<String, WatchChannel>,
}

impl IocpWatcherEngine {
    pub(crate) fn new(sink: IocpEventSink) -> Self {
        Self {
            sink,
            local: None,
            network: None,
            dir_channels: HashMap::new(),
        }
    }

    pub(crate) fn watch_dir(&mut self, dir: &Path, key: String) -> io::Result<()> {
        let channel = classify_watch_channel(dir);
        if channel == WatchChannel::Network {
            global_net_probe().probe_path(dir, DEFAULT_PROBE_TIMEOUT)?;
        }

        let (ack_tx, ack_rx) = mpsc::sync_channel::<io::Result<()>>(1);
        let cmd = LoopCmd::Register {
            key: key.clone(),
            dir: dir.to_path_buf(),
            ack: ack_tx,
        };
        self.ensure_channel(channel)?.post_cmd(cmd);

        let res = match channel {
            WatchChannel::Local => ack_rx
                .recv()
                .map_err(|_| io::Error::other("local IOCP worker exited unexpectedly"))?,
            WatchChannel::Network => match ack_rx.recv_timeout(NET_REGISTER_ACK_TIMEOUT) {
                Ok(inner) => inner,
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    Err(io::Error::other("network IOCP worker exited unexpectedly"))
                }
            },
        };
        if res.is_ok() {
            self.dir_channels.insert(key, channel);
        }
        res
    }

    pub(crate) fn unwatch_dir(&mut self, key: &str) {
        let Some(channel) = self.dir_channels.remove(key) else {
            return;
        };
        let target = match channel {
            WatchChannel::Local => self.local.as_ref(),
            WatchChannel::Network => self.network.as_ref(),
        };
        if let Some(loop_handle) = target {
            loop_handle.post_cmd(LoopCmd::Unregister { key: key.to_owned() });
        }
    }

    pub(crate) fn unwatch_all(&mut self) {
        self.dir_channels.clear();
        if let Some(local) = &self.local {
            local.post_cmd(LoopCmd::UnregisterAll);
        }
        if let Some(network) = &self.network {
            network.post_cmd(LoopCmd::UnregisterAll);
        }
    }

    fn ensure_channel(&mut self, channel: WatchChannel) -> io::Result<&IocpLoopHandle> {
        let slot = match channel {
            WatchChannel::Local => &mut self.local,
            WatchChannel::Network => &mut self.network,
        };
        if slot.is_none() {
            *slot = Some(IocpLoopHandle::spawn(channel, Arc::clone(&self.sink))?);
        }
        slot.as_ref().ok_or_else(|| io::Error::other("IOCP loop unavailable"))
    }
}

struct PendingIoBuf {
    overlapped: Box<OVERLAPPED>,
    buffer: Box<[u64]>,
}

struct WatchSlot {
    dir: PathBuf,
    key: String,
    dir_handle: HANDLE,
    io: Option<PendingIoBuf>,
    use_plain: bool,
    io_pending: bool,
    closing: bool,
}

impl WatchSlot {
    fn new(dir: PathBuf, key: String, dir_handle: HANDLE) -> Self {
        let use_plain = is_volume_plain_only(&dir);
        Self {
            dir,
            key,
            dir_handle,
            io: Some(PendingIoBuf {
                overlapped: Box::new(OVERLAPPED::default()),
                buffer: vec![0u64; NOTIFY_BUF_U64_LEN].into_boxed_slice(),
            }),
            use_plain,
            io_pending: false,
            closing: false,
        }
    }

    fn abandon_pending_io(mut self) {
        if self.io_pending
            && let Some(io) = self.io.take()
        {
            std::mem::forget(io);
        }
        self.io_pending = false;
    }
}

impl Drop for WatchSlot {
    fn drop(&mut self) {
        if !self.dir_handle.is_invalid() {
            // SAFETY: `self.dir_handle` is owned exclusively by this slot and closed once.
            unsafe {
                let _ = CloseHandle(self.dir_handle);
            }
            self.dir_handle = INVALID_HANDLE_VALUE;
        }
    }
}

struct WorkerState {
    next_id: usize,
    slots: HashMap<usize, WatchSlot>,
    key_to_id: HashMap<String, usize>,
}

fn iocp_worker_loop(iocp: HANDLE, cmd_rx: mpsc::Receiver<LoopCmd>, sink: IocpEventSink) {
    let mut state = WorkerState {
        next_id: 1,
        slots: HashMap::new(),
        key_to_id: HashMap::new(),
    };

    loop {
        let mut bytes_transferred = 0u32;
        let mut completion_key = 0usize;
        let mut overlapped_ptr: *mut OVERLAPPED = std::ptr::null_mut();

        // SAFETY: `iocp` remains open for the entire lifetime of this worker loop.
        let status = unsafe {
            GetQueuedCompletionStatus(
                iocp,
                &mut bytes_transferred,
                &mut completion_key,
                &mut overlapped_ptr,
                INFINITE,
            )
        };

        match status {
            Ok(()) if overlapped_ptr.is_null() => {
                if completion_key == SHUTDOWN_KEY {
                    cancel_all_slots(&mut state);
                    drain_cancelled_slots(iocp, &mut state.slots);
                    break;
                }
                if completion_key == WAKE_CMD_KEY {
                    drain_commands(iocp, &cmd_rx, &mut state);
                }
            }
            Ok(()) => handle_io_completion(completion_key, bytes_transferred, Ok(()), &mut state, &sink),
            Err(err) if !overlapped_ptr.is_null() => {
                handle_io_completion(completion_key, bytes_transferred, Err(err), &mut state, &sink);
            }
            Err(_) => {
                cancel_all_slots(&mut state);
                drain_cancelled_slots(iocp, &mut state.slots);
                break;
            }
        }
    }
}

fn drain_commands(iocp: HANDLE, cmd_rx: &mpsc::Receiver<LoopCmd>, state: &mut WorkerState) {
    while let Ok(cmd) = cmd_rx.try_recv() {
        match cmd {
            LoopCmd::Register { key, dir, ack } => {
                let _ = ack.send(register_slot(iocp, key, dir, state));
            }
            LoopCmd::Unregister { key } => cancel_slot_by_key(&key, state),
            LoopCmd::UnregisterAll => cancel_all_slots(state),
        }
    }
}

fn register_slot(iocp: HANDLE, key: String, dir: PathBuf, state: &mut WorkerState) -> io::Result<()> {
    cancel_slot_by_key(&key, state);
    let dir_handle = open_watch_dir_handle(&dir)?;
    let watch_id = allocate_watch_id(state);

    // SAFETY: Associates the overlapped directory handle with this thread's IOCP.
    if let Err(err) = unsafe { CreateIoCompletionPort(dir_handle, Some(iocp), watch_id, 0) } {
        // SAFETY: Handle failed association and has no pending I/O; close immediately.
        unsafe {
            let _ = CloseHandle(dir_handle);
        }
        return Err(win_err_to_io(err));
    }

    let mut slot = WatchSlot::new(dir, key.clone(), dir_handle);
    arm_slot_read(&mut slot)?;
    state.slots.insert(watch_id, slot);
    state.key_to_id.insert(key, watch_id);
    Ok(())
}

fn allocate_watch_id(state: &mut WorkerState) -> usize {
    loop {
        let candidate = state.next_id;
        state.next_id = if candidate >= SHUTDOWN_KEY - 1 { 1 } else { candidate + 1 };
        if candidate != WAKE_CMD_KEY && candidate != SHUTDOWN_KEY && !state.slots.contains_key(&candidate) {
            return candidate;
        }
    }
}

fn cancel_slot_by_key(key: &str, state: &mut WorkerState) {
    let Some(id) = state.key_to_id.remove(key) else {
        return;
    };
    let should_remove = if let Some(slot) = state.slots.get_mut(&id) {
        slot.closing = true;
        if slot.io_pending {
            cancel_slot_io(slot);
            false
        } else {
            true
        }
    } else {
        false
    };
    if should_remove {
        state.slots.remove(&id);
    }
}

fn cancel_all_slots(state: &mut WorkerState) {
    state.key_to_id.clear();
    let mut immediate = Vec::new();
    for (&id, slot) in &mut state.slots {
        slot.closing = true;
        if slot.io_pending {
            cancel_slot_io(slot);
        } else {
            immediate.push(id);
        }
    }
    for id in immediate {
        state.slots.remove(&id);
    }
}

fn cancel_slot_io(slot: &WatchSlot) {
    if let Some(io) = &slot.io {
        // SAFETY: Cancels the in-flight `ReadDirectoryChanges*` bound to `slot.dir_handle`.
        unsafe {
            let _ = CancelIoEx(slot.dir_handle, Some(std::ptr::from_ref(&*io.overlapped)));
        }
    }
}

fn drain_cancelled_slots(iocp: HANDLE, slots: &mut HashMap<usize, WatchSlot>) {
    slots.retain(|_, slot| slot.io_pending);
    let deadline = Instant::now() + SHUTDOWN_DRAIN_TIMEOUT;
    while !slots.is_empty() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            for (_, slot) in slots.drain() {
                slot.abandon_pending_io();
            }
            break;
        }
        let wait_ms = u32::try_from(remaining.as_millis()).unwrap_or(200).clamp(1, 200);
        let (mut bytes, mut key, mut ov) = (0u32, 0usize, std::ptr::null_mut::<OVERLAPPED>());
        // SAFETY: Draining cancelled I/O packets on this thread's live IOCP handle.
        let _ = unsafe { GetQueuedCompletionStatus(iocp, &mut bytes, &mut key, &mut ov, wait_ms) };
        if !ov.is_null()
            && let Some(slot) = slots.get_mut(&key)
        {
            slot.io_pending = false;
            slots.remove(&key);
        }
    }
}

fn handle_io_completion(
    watch_id: usize,
    bytes_transferred: u32,
    io_result: windows::core::Result<()>,
    state: &mut WorkerState,
    sink: &IocpEventSink,
) {
    let Some(slot) = state.slots.get_mut(&watch_id) else {
        return;
    };
    slot.io_pending = false;
    if slot.closing {
        state.slots.remove(&watch_id);
        return;
    }

    match io_result {
        Ok(()) => {
            dispatch_completed_buffer(slot, bytes_transferred, sink);
            if arm_slot_read(slot).is_err() {
                let dir = slot.dir.clone();
                remove_dead_slot(watch_id, state);
                sink(IocpWatchEvent::Overflow { dir });
            }
        }
        Err(err) => handle_completion_error(watch_id, err.code(), state, sink),
    }
}

fn dispatch_completed_buffer(slot: &WatchSlot, bytes_transferred: u32, sink: &IocpEventSink) {
    if bytes_transferred == 0 {
        sink(IocpWatchEvent::Overflow { dir: slot.dir.clone() });
        return;
    }
    let Some(io) = &slot.io else {
        return;
    };
    let valid_len = (bytes_transferred as usize).min(io.buffer.len() * std::mem::size_of::<u64>());
    // SAFETY: `io.buffer` is initialized `u64` storage covering at least `valid_len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(io.buffer.as_ptr().cast::<u8>(), valid_len) };

    if slot.use_plain {
        let (ops, requires_rescan) = parse_plain_notify_buffer(&slot.dir, bytes);
        if requires_rescan || !ops.is_empty() {
            sink(IocpWatchEvent::Delta { dir: slot.dir.clone(), ops, requires_rescan });
        }
    } else {
        let ops = parse_extended_notify_buffer(&slot.dir, bytes);
        if !ops.is_empty() {
            sink(IocpWatchEvent::Delta {
                dir: slot.dir.clone(),
                ops,
                requires_rescan: false,
            });
        }
    }
}

fn handle_completion_error(
    watch_id: usize,
    code: HRESULT,
    state: &mut WorkerState,
    sink: &IocpEventSink,
) {
    if code == ERROR_OPERATION_ABORTED.to_hresult() {
        remove_dead_slot(watch_id, state);
        return;
    }
    let Some(slot) = state.slots.get_mut(&watch_id) else {
        return;
    };
    let dir = slot.dir.clone();
    if !slot.use_plain && is_extended_unsupported_hresult(code) {
        mark_volume_plain_only(&slot.dir);
        slot.use_plain = true;
        sink(IocpWatchEvent::Overflow { dir });
        if arm_slot_read(slot).is_err() {
            remove_dead_slot(watch_id, state);
        }
        return;
    }
    if code == ERROR_NOTIFY_ENUM_DIR.to_hresult() {
        sink(IocpWatchEvent::Overflow { dir });
        if arm_slot_read(slot).is_err() {
            remove_dead_slot(watch_id, state);
        }
        return;
    }
    remove_dead_slot(watch_id, state);
    sink(IocpWatchEvent::Overflow { dir });
}

fn remove_dead_slot(watch_id: usize, state: &mut WorkerState) {
    if let Some(slot) = state.slots.remove(&watch_id)
        && state.key_to_id.get(&slot.key).copied() == Some(watch_id)
    {
        state.key_to_id.remove(&slot.key);
    }
}

fn arm_slot_read(slot: &mut WatchSlot) -> io::Result<()> {
    let Some(io) = slot.io.as_mut() else {
        return Err(io::Error::other("watch buffer missing"));
    };
    *io.overlapped = OVERLAPPED::default();
    let buf_ptr = io.buffer.as_mut_ptr().cast();
    let buf_len = (io.buffer.len() * std::mem::size_of::<u64>()) as u32;
    let ov_ptr = std::ptr::from_mut(&mut *io.overlapped);

    if !slot.use_plain {
        // SAFETY: `slot.dir_handle` is bound to the IOCP; `io.buffer` and `io.overlapped` stay
        // heap-pinned until the completion packet arrives.
        let res = unsafe {
            ReadDirectoryChangesExW(
                slot.dir_handle,
                buf_ptr,
                buf_len,
                false,
                NOTIFY_FILTER,
                None,
                Some(ov_ptr),
                None,
                ReadDirectoryNotifyExtendedInformation,
            )
        };
        if is_ok_or_io_pending(&res) {
            slot.io_pending = true;
            return Ok(());
        }
        if let Err(err) = res {
            if is_extended_unsupported_hresult(err.code()) {
                mark_volume_plain_only(&slot.dir);
                slot.use_plain = true;
                *io.overlapped = OVERLAPPED::default();
            } else {
                return Err(win_err_to_io(err));
            }
        }
    }

    // SAFETY: Standard `ReadDirectoryChangesW` fallback on volumes without extended info support.
    let res = unsafe {
        ReadDirectoryChangesW(
            slot.dir_handle,
            buf_ptr,
            buf_len,
            false,
            NOTIFY_FILTER,
            None,
            Some(ov_ptr),
            None,
        )
    };
    match res {
        Err(err) if err.code() != ERROR_IO_PENDING.to_hresult() => Err(win_err_to_io(err)),
        _ => {
            slot.io_pending = true;
            Ok(())
        }
    }
}

fn is_ok_or_io_pending(res: &windows::core::Result<()>) -> bool {
    match res {
        Ok(()) => true,
        Err(err) => err.code() == ERROR_IO_PENDING.to_hresult(),
    }
}

fn open_watch_dir_handle(dir: &Path) -> io::Result<HANDLE> {
    create_overlapped_dir_handle(dir).or_else(|first_err| {
        std::fs::canonicalize(dir)
            .ok()
            .filter(|canon| canon != dir)
            .and_then(|canon| create_overlapped_dir_handle(&canon).ok())
            .ok_or(first_err)
    })
}

fn create_overlapped_dir_handle(dir: &Path) -> io::Result<HANDLE> {
    let wide = to_win32_wide(dir);
    // SAFETY: `wide` is NUL-terminated UTF-16; opens an overlapped directory handle for notify.
    unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )
    }
    .map_err(win_err_to_io)
}

/// Parses raw `FILE_NOTIFY_EXTENDED_INFORMATION` records into [`DirDeltaOp`] entries with zero
/// secondary filesystem `stat` calls.
#[must_use]
pub fn parse_extended_notify_buffer(dir: &Path, bytes: &[u8]) -> Vec<DirDeltaOp> {
    let header_min = std::mem::offset_of!(FILE_NOTIFY_EXTENDED_INFORMATION, FileName);
    let (ops, _) = walk_notify_records::<FILE_NOTIFY_EXTENDED_INFORMATION, _>(
        dir,
        bytes,
        header_min,
        |info| (info.NextEntryOffset, info.FileNameLength, info.Action),
        |info, child_path, name| {
            Some(build_file_entry(
                child_path,
                name,
                info.FileAttributes,
                u64::try_from(info.FileSize).unwrap_or(0),
                nt_ticks_to_unix_secs(info.LastModificationTime),
                nt_ticks_to_unix_secs(info.CreationTime),
            ))
        },
    );
    ops
}

/// Parses standard `FILE_NOTIFY_INFORMATION` records (plain-mode fallback) into [`DirDeltaOp`]
/// entries using zero-hydration `GetFileAttributesExW` metadata lookup when needed.
#[must_use]
pub fn parse_plain_notify_buffer(dir: &Path, bytes: &[u8]) -> (Vec<DirDeltaOp>, bool) {
    let header_min = std::mem::offset_of!(FILE_NOTIFY_INFORMATION, FileName);
    walk_notify_records::<FILE_NOTIFY_INFORMATION, _>(
        dir,
        bytes,
        header_min,
        |info| (info.NextEntryOffset, info.FileNameLength, info.Action),
        |_info, child_path, name| stat_file_entry_no_hydrate(&child_path, name),
    )
}

fn walk_notify_records<T: Default, F>(
    dir: &Path,
    bytes: &[u8],
    header_min: usize,
    meta: impl Fn(&T) -> (u32, u32, FILE_ACTION),
    build_entry: F,
) -> (Vec<DirDeltaOp>, bool)
where
    F: Fn(&T, PathBuf, String) -> Option<FileEntry>,
{
    let mut ops = Vec::new();
    let mut requires_rescan = false;
    let mut pending_old: Option<PathBuf> = None;
    let mut offset = 0usize;

    while offset.saturating_add(header_min) <= bytes.len() {
        let mut info = T::default();
        // SAFETY: `header_min == offset_of!(T, FileName) <= size_of::<T>()` and bounds are
        // verified above; copying only the fixed prefix safely handles 1-char filenames.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr().add(offset),
                std::ptr::from_mut(&mut info).cast::<u8>(),
                header_min,
            );
        }
        let (next_entry_offset, name_len_u32, action) = meta(&info);
        let name_start = offset + header_min;
        let name_len = name_len_u32 as usize;
        if name_start.saturating_add(name_len) > bytes.len() {
            break;
        }
        let (os_name, name) = decode_utf16_le(&bytes[name_start..name_start + name_len]);
        if !name.is_empty() {
            apply_notify_action(
                action,
                dir.join(&os_name),
                &mut pending_old,
                &mut ops,
                &mut requires_rescan,
                |p| build_entry(&info, p, name),
            );
        }
        if next_entry_offset == 0 {
            break;
        }
        let next = offset.saturating_add(next_entry_offset as usize);
        if next <= offset {
            break;
        }
        offset = next;
    }

    if let Some(unmatched) = pending_old.take() {
        ops.push(DirDeltaOp::Remove { path: unmatched });
    }
    (ops, requires_rescan)
}

fn apply_notify_action<F>(
    action: FILE_ACTION,
    child_path: PathBuf,
    pending_old: &mut Option<PathBuf>,
    ops: &mut Vec<DirDeltaOp>,
    requires_rescan: &mut bool,
    build_entry: F,
) where
    F: FnOnce(PathBuf) -> Option<FileEntry>,
{
    match action {
        FILE_ACTION_RENAMED_OLD_NAME => {
            if let Some(prev) = pending_old.replace(child_path) {
                ops.push(DirDeltaOp::Remove { path: prev });
            }
        }
        FILE_ACTION_RENAMED_NEW_NAME => {
            let from = pending_old.take();
            match build_entry(child_path) {
                Some(entry) => match from {
                    Some(old) => ops.push(DirDeltaOp::Rename { from: old, to: entry }),
                    None => ops.push(DirDeltaOp::Upsert(entry)),
                },
                None => {
                    if let Some(old) = from {
                        ops.push(DirDeltaOp::Remove { path: old });
                    }
                    *requires_rescan = true;
                }
            }
        }
        FILE_ACTION_ADDED | FILE_ACTION_MODIFIED => match build_entry(child_path) {
            Some(entry) => ops.push(DirDeltaOp::Upsert(entry)),
            None => *requires_rescan = true,
        },
        FILE_ACTION_REMOVED => ops.push(DirDeltaOp::Remove { path: child_path }),
        _ => {}
    }
}

fn stat_file_entry_no_hydrate(path: &Path, name: String) -> Option<FileEntry> {
    let wide = to_win32_wide(path);
    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: `wide` is NUL-terminated UTF-16; `GetFileAttributesExW` never hydrates placeholders.
    unsafe {
        GetFileAttributesExW(
            PCWSTR(wide.as_ptr()),
            GetFileExInfoStandard,
            std::ptr::from_mut(&mut data).cast(),
        )
    }
    .ok()?;
    let size = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
    Some(build_file_entry(
        path.to_path_buf(),
        name,
        data.dwFileAttributes,
        size,
        filetime_to_unix_secs(data.ftLastWriteTime),
        filetime_to_unix_secs(data.ftCreationTime),
    ))
}

fn build_file_entry(
    path: PathBuf,
    name: String,
    attrs: u32,
    raw_size: u64,
    modified: i64,
    created: i64,
) -> FileEntry {
    let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
    let mut entry = FileEntry::new(
        path,
        name,
        is_dir,
        (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0,
        (!is_dir).then_some(raw_size),
        modified,
        created,
        (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0,
        (attrs & FILE_ATTRIBUTE_SYSTEM.0) != 0,
        (attrs & FILE_ATTRIBUTE_READONLY.0) != 0,
    );
    entry.cloud_state = cloud_state_from_attrs(attrs);
    entry
}

fn cloud_state_from_attrs(attrs: u32) -> CloudFileState {
    let online_mask = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
        | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
        | FILE_ATTRIBUTE_OFFLINE.0;
    if (attrs & online_mask) != 0 {
        CloudFileState::OnlineOnly
    } else if (attrs & FILE_ATTRIBUTE_PINNED.0) != 0 {
        CloudFileState::Pinned
    } else if (attrs & FILE_ATTRIBUTE_UNPINNED.0) != 0 {
        CloudFileState::LocallyAvailable
    } else {
        CloudFileState::Local
    }
}

fn nt_ticks_to_unix_secs(ticks: i64) -> i64 {
    if ticks <= 0 {
        0
    } else {
        (ticks / TICKS_PER_SEC) - WINDOWS_TO_UNIX_EPOCH_SECS
    }
}

fn decode_utf16_le(raw: &[u8]) -> (OsString, String) {
    let wide: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    let os_name = OsString::from_wide(&wide);
    let name = os_name.to_string_lossy().into_owned();
    (os_name, name)
}

fn is_extended_unsupported_hresult(code: HRESULT) -> bool {
    code == ERROR_INVALID_FUNCTION.to_hresult()
        || code == ERROR_INVALID_PARAMETER.to_hresult()
        || code == ERROR_NOT_SUPPORTED.to_hresult()
}

fn win_err_to_io(err: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(err.code().0)
}

fn to_win32_wide(path: &Path) -> Vec<u16> {
    let raw = path.to_string_lossy();
    let needs_ext = raw.len() >= 248 && !raw.starts_with(r"\\?\") && !raw.starts_with(r"\\.\");
    if needs_ext {
        let normalized = raw.replace('/', "\\");
        let extended = if let Some(rest) = normalized.strip_prefix(r"\\") {
            format!(r"\\?\UNC\{rest}")
        } else {
            format!(r"\\?\{normalized}")
        };
        return std::ffi::OsStr::new(&extended)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
    }
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}
