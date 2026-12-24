//! Current-user-only Win32 Named Pipe server for `nanodock-bridge.exe` + external CLI
//! Live Activity board (`CliActivityBoard`).
//!
//! Routes incoming bridge frames:
//! - [`BridgeRequest::AgentHook`] → [`ApprovalCenter::handle_hook_event`] (full-duplex)
//! - [`BridgeRequest::ShellFinished`] → [`ApprovalCenter::ingest_shell_finished`]
//! - [`BridgeRequest::LiveActivity`] → [`CliActivityBoard`] → [`LiveActivityBus`]
//!
//! Security & lifecycle guarantees:
//! - Current-user-only SDDL DACL (`D:(A;;GA;;;{user_sid})`) + `PIPE_REJECT_REMOTE_CLIENTS`;
//!   fail-closed if the security descriptor cannot be constructed (never falls back to default SD).
//! - Pure Win32 `OVERLAPPED` I/O (`ConnectNamedPipe`, `ReadFile`, `WriteFile`,
//!   `GetOverlappedResultEx`) paired with manual-reset events and `CancelIoEx` + blocking
//!   `GetOverlappedResult` draining so stack `OVERLAPPED` structures can never dangle.
//! - Bounded chunked streaming line reads (`<= BRIDGE_MAX_PAYLOAD_BYTES`) with explicit read/write
//!   deadlines and concurrency-bounded client workers (`MAX_ACTIVE_CONNECTIONS = 16`).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use shell_island_ai::ApprovalCenter;
use shell_island_core::{
    BRIDGE_MAX_PAYLOAD_BYTES, BRIDGE_PROTOCOL_VERSION, BridgeFrame, BridgeRequest, BridgeResponse,
    CliActivityPhase, CliActivityUpdate, LiveActivityEntry, LiveActivityKind,
    default_bridge_pipe_name, sanitize_bridge_text, sanitize_bridge_token,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_HANDLE_EOF, ERROR_IO_PENDING, ERROR_MORE_DATA,
    ERROR_NO_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, HANDLE,
    HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::core::{Error as WinError, HSTRING, PCWSTR, PWSTR};

use super::live_activity::LiveActivityBus;

const MAX_ACTIVE_CONNECTIONS: usize = 16;
const READ_CHUNK_BYTES: usize = 8 * 1024;
const BRIDGE_READ_TIMEOUT: Duration = Duration::from_secs(5);
const BRIDGE_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const PIPE_RETRY_BACKOFF_MS: u32 = 250;
const WAIT_IO_EVENT: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
const CLI_ACTIVITY_PREFIX: &str = "cli:";
const CLI_MAX_PER_SOURCE: usize = 3;
const CLI_MAX_TOTAL: usize = 8;
const CLI_DONE_LINGER: Duration = Duration::from_secs(6);
const CLI_FAILED_LINGER: Duration = Duration::from_secs(20);
const CLI_STALE_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone)]
struct CliActivitySlot {
    id: String,
    source: String,
    title: String,
    detail: String,
    progress: f32,
    phase: CliActivityPhase,
    kind: LiveActivityKind,
    keep: bool,
    heard_at: Instant,
    gone_at: Option<Instant>,
}

/// Manages external CLI script live activities (per-source quota, global cap, finish linger,
/// and stale expiration) and mirrors them into [`LiveActivityBus`].
#[derive(Default)]
pub(crate) struct CliActivityBoard {
    slots: Vec<CliActivitySlot>,
}

impl CliActivityBoard {
    pub(crate) fn apply(
        &mut self,
        update: CliActivityUpdate,
        now: Instant,
        bus: &LiveActivityBus,
    ) -> Result<(), String> {
        let Some(id) = sanitize_bridge_token(&update.id, 48) else {
            return Err("invalid activity id".to_owned());
        };
        let task_id = format!("{CLI_ACTIVITY_PREFIX}{id}");
        if update.end {
            self.slots.retain(|s| s.id != id);
            let _ = bus.finish_activity(&task_id);
            return Ok(());
        }

        let source = update
            .source
            .as_deref()
            .and_then(|s| sanitize_bridge_token(s, 32))
            .unwrap_or_else(|| "script".to_owned());

        let pos = match self.slots.iter().position(|s| s.id == id) {
            Some(idx) => idx,
            None => {
                while self.slots.iter().filter(|s| s.source == source).count() >= CLI_MAX_PER_SOURCE
                {
                    if let Some(evicted_id) = self.evict(|s| s.source == source) {
                        let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{evicted_id}"));
                    } else {
                        break;
                    }
                }
                while self.slots.len() >= CLI_MAX_TOTAL {
                    if let Some(evicted_id) = self.evict(|_| true) {
                        let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{evicted_id}"));
                    } else {
                        break;
                    }
                }
                self.slots.push(CliActivitySlot {
                    id: id.clone(),
                    source: source.clone(),
                    title: id.clone(),
                    detail: String::new(),
                    progress: 0.0,
                    phase: CliActivityPhase::Running,
                    kind: LiveActivityKind::Script,
                    keep: false,
                    heard_at: now,
                    gone_at: None,
                });
                self.slots.len() - 1
            }
        };

        let slot = &mut self.slots[pos];
        if slot.phase != CliActivityPhase::Running && update.phase == CliActivityPhase::Running {
            slot.gone_at = None;
            slot.progress = 0.0;
        }
        if let Some(title) = update.title.as_deref() {
            let clean = sanitize_bridge_text(title, 64);
            if !clean.is_empty() {
                slot.title = clean;
            }
        }
        if let Some(detail) = update.detail.as_deref() {
            slot.detail = sanitize_bridge_text(detail, 96);
        }
        if let Some(progress) = update.progress
            && progress.is_finite()
        {
            slot.progress = progress.clamp(0.0, 1.0);
        }
        if let Some(kind) = update.kind {
            slot.kind = kind;
        }
        slot.keep = update.keep;
        slot.heard_at = now;
        slot.phase = update.phase;
        if update.phase != CliActivityPhase::Running {
            if update.phase == CliActivityPhase::Done && update.progress.is_none() {
                slot.progress = 1.0;
            }
            let linger = update
                .linger_ms
                .map(|ms| Duration::from_millis(ms.min(60_000)))
                .unwrap_or(if update.phase == CliActivityPhase::Done {
                    CLI_DONE_LINGER
                } else {
                    CLI_FAILED_LINGER
                });
            slot.gone_at = Some(now + linger);
        }

        let detail = match slot.phase {
            CliActivityPhase::Running => slot.detail.clone(),
            CliActivityPhase::Done => {
                if slot.detail.is_empty() {
                    "已完成".to_owned()
                } else {
                    format!("已完成 · {}", slot.detail)
                }
            }
            CliActivityPhase::Failed => {
                if slot.detail.is_empty() {
                    "执行失败".to_owned()
                } else {
                    format!("失败 · {}", slot.detail)
                }
            }
        };
        bus.upsert_activity(LiveActivityEntry {
            task_id,
            kind: slot.kind,
            title: slot.title.clone(),
            detail,
            progress_01: slot.progress,
            cancellable: true,
        });
        Ok(())
    }

    pub(crate) fn expire_due(&mut self, now: Instant, bus: &LiveActivityBus) {
        let mut expired = Vec::new();
        self.slots.retain(|slot| {
            let gone = slot.gone_at.is_some_and(|at| at <= now)
                || (slot.phase == CliActivityPhase::Running
                    && !slot.keep
                    && now.saturating_duration_since(slot.heard_at) >= CLI_STALE_TIMEOUT);
            if gone {
                expired.push(slot.id.clone());
            }
            !gone
        });
        for id in expired {
            let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{id}"));
        }
    }

    pub(crate) fn remove_by_task_id(&mut self, task_id: &str) {
        if let Some(id) = task_id.strip_prefix(CLI_ACTIVITY_PREFIX) {
            self.slots.retain(|s| s.id != id);
        }
    }

    pub(crate) fn clear(&mut self, bus: &LiveActivityBus) {
        for slot in self.slots.drain(..) {
            let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{}", slot.id));
        }
    }

    fn evict(&mut self, pred: impl Fn(&CliActivitySlot) -> bool) -> Option<String> {
        let idx = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| pred(s))
            .min_by_key(|(_, s)| (s.phase == CliActivityPhase::Running, s.heard_at))
            .map(|(i, _)| i)?;
        Some(self.slots.remove(idx).id)
    }
}

fn lock_unpoisoned<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn close_valid_handle(handle: HANDLE) {
    if !handle.is_invalid() && !handle.0.is_null() {
        let _ = unsafe { CloseHandle(handle) };
    }
}

struct OwnedEvent(HANDLE);
unsafe impl Send for OwnedEvent {}
unsafe impl Sync for OwnedEvent {}

impl OwnedEvent {
    fn new_manual_reset() -> Option<Self> {
        unsafe { CreateEventW(None, true, false, None) }.ok().map(Self)
    }
    fn raw(&self) -> HANDLE {
        self.0
    }
    fn signal(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
    fn reset(&self) -> bool {
        unsafe { ResetEvent(self.0) }.is_ok()
    }
}

impl Drop for OwnedEvent {
    fn drop(&mut self) {
        close_valid_handle(self.0);
    }
}

struct PipeHandle(HANDLE);
unsafe impl Send for PipeHandle {}

impl PipeHandle {
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for PipeHandle {
    fn drop(&mut self) {
        close_valid_handle(self.0);
    }
}

struct ActiveConnGuard(Arc<AtomicUsize>);

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Ensures any pending overlapped I/O associated with a stack `OVERLAPPED` structure is cancelled
/// and completely drained by the kernel before the stack frame can exit or unwind.
struct PendingIoGuard<'a> {
    handle: HANDLE,
    overlapped: &'a OVERLAPPED,
    armed: bool,
}

impl<'a> PendingIoGuard<'a> {
    fn new(handle: HANDLE, overlapped: &'a OVERLAPPED) -> Self {
        Self {
            handle,
            overlapped,
            armed: true,
        }
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PendingIoGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            cancel_and_drain_overlapped(self.handle, self.overlapped);
        }
    }
}

fn cancel_and_drain_overlapped(handle: HANDLE, overlapped: &OVERLAPPED) {
    let _ = unsafe { CancelIoEx(handle, Some(overlapped)) };
    let mut transferred = 0u32;
    let _ = unsafe { GetOverlappedResult(handle, overlapped, &mut transferred, true) };
}

#[derive(Clone)]
struct ServerContext {
    stop_event: Arc<OwnedEvent>,
    running: Arc<AtomicBool>,
    approval: Arc<ApprovalCenter>,
    live_activities: Arc<LiveActivityBus>,
    cli_board: Arc<Mutex<CliActivityBoard>>,
    active_conns: Arc<AtomicUsize>,
}

/// Lifecycle-managed Named Pipe server bridging `nanodock-bridge.exe` into `IslandModuleHub`.
pub(crate) struct IslandBridgeServer {
    pipe_name: String,
    approval: Arc<ApprovalCenter>,
    live_activities: Arc<LiveActivityBus>,
    cli_board: Arc<Mutex<CliActivityBoard>>,
    running: Arc<AtomicBool>,
    active_conns: Arc<AtomicUsize>,
    stop_event: Mutex<Option<Arc<OwnedEvent>>>,
    listener: Mutex<Option<JoinHandle<()>>>,
}

impl IslandBridgeServer {
    pub(crate) fn new(
        approval: Arc<ApprovalCenter>,
        live_activities: Arc<LiveActivityBus>,
    ) -> Self {
        Self::with_pipe_name(default_bridge_pipe_name(), approval, live_activities)
    }

    pub(crate) fn with_pipe_name(
        pipe_name: String,
        approval: Arc<ApprovalCenter>,
        live_activities: Arc<LiveActivityBus>,
    ) -> Self {
        Self {
            pipe_name,
            approval,
            live_activities,
            cli_board: Arc::new(Mutex::new(CliActivityBoard::default())),
            running: Arc::new(AtomicBool::new(false)),
            active_conns: Arc::new(AtomicUsize::new(0)),
            stop_event: Mutex::new(None),
            listener: Mutex::new(None),
        }
    }

    /// Starts the Named Pipe listener thread if not already running.
    pub(crate) fn start(&self) {
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(stop_ev) = OwnedEvent::new_manual_reset().map(Arc::new) else {
            self.running.store(false, Ordering::Release);
            return;
        };
        *lock_unpoisoned(&self.stop_event) = Some(Arc::clone(&stop_ev));

        let pipe_name = self.pipe_name.clone();
        let ctx = ServerContext {
            stop_event: stop_ev,
            running: Arc::clone(&self.running),
            approval: Arc::clone(&self.approval),
            live_activities: Arc::clone(&self.live_activities),
            cli_board: Arc::clone(&self.cli_board),
            active_conns: Arc::clone(&self.active_conns),
        };

        let spawned = thread::Builder::new()
            .name("nanoisland-bridge-ipc".to_owned())
            .spawn(move || accept_loop(&pipe_name, ctx, current_user_only_sd));
        match spawned {
            Ok(handle) => *lock_unpoisoned(&self.listener) = Some(handle),
            Err(_) => {
                self.running.store(false, Ordering::Release);
                let _ = lock_unpoisoned(&self.stop_event).take();
            }
        }
    }

    /// Signals shutdown, unblocks any pending `ConnectNamedPipe` or active I/O, and joins the
    /// listener thread.
    pub(crate) fn stop(&self) {
        let was_running = self.running.swap(false, Ordering::AcqRel);
        let stop_ev = lock_unpoisoned(&self.stop_event).take();
        let listener = lock_unpoisoned(&self.listener).take();
        if !was_running && stop_ev.is_none() && listener.is_none() {
            return;
        }
        self.approval.cancel_all_waiters();
        if let Some(ref ev) = stop_ev {
            ev.signal();
        }
        if let Some(handle) = listener {
            let _ = handle.join();
        }
        drop(stop_ev);
        lock_unpoisoned(&self.cli_board).clear(&self.live_activities);
    }

    /// Expires finished or stale CLI script activities (invoked by the coordinator ticker).
    pub(crate) fn tick_expire_cli_activities(&self) {
        lock_unpoisoned(&self.cli_board).expire_due(Instant::now(), &self.live_activities);
    }

    /// Removes a CLI activity slot when cancelled from the island UI.
    pub(crate) fn on_live_activity_cancelled(&self, task_id: &str) {
        lock_unpoisoned(&self.cli_board).remove_by_task_id(task_id);
    }
}

impl Drop for IslandBridgeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct OwnedSd(PSECURITY_DESCRIPTOR);

impl Drop for OwnedSd {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
        }
    }
}

fn current_user_only_sd() -> Result<OwnedSd, String> {
    unsafe {
        let token = shell_win32::raii::OwnedHandle::query_process_token(GetCurrentProcess())
            .map_err(|err| format!("query_process_token failed: {err}"))?;
        let mut needed = 0u32;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut needed);
        let needed_len = needed as usize;
        if needed_len < size_of::<TOKEN_USER>() {
            return Err(format!("invalid TokenUser buffer length {needed_len}"));
        }

        let mut aligned_buf = vec![0u64; needed_len.div_ceil(size_of::<u64>())];
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(aligned_buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .map_err(|err| format!("GetTokenInformation(TokenUser) failed: {err}"))?;

        let user = &*(aligned_buf.as_ptr().cast::<TOKEN_USER>());
        let mut sid_ptr = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut sid_ptr)
            .map_err(|err| format!("ConvertSidToStringSidW failed: {err}"))?;
        let sid_res = sid_ptr
            .to_string()
            .map_err(|err| format!("invalid UTF-16 user SID string: {err}"));
        let _ = LocalFree(Some(HLOCAL(sid_ptr.0.cast())));
        let sid = sid_res?;

        let sddl = HSTRING::from(format!("D:(A;;GA;;;{sid})"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None)
            .map_err(|err| format!("ConvertStringSecurityDescriptor failed: {err}"))?;
        if sd.0.is_null() {
            return Err("ConvertStringSecurityDescriptor returned null descriptor".to_owned());
        }
        Ok(OwnedSd(sd))
    }
}

fn create_pipe_instance(pipe_name: &str, sd: &OwnedSd) -> Option<PipeHandle> {
    if sd.0.0.is_null() {
        return None;
    }
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0.0,
        bInheritHandle: false.into(),
    };
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            Some(&sa),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        None
    } else {
        Some(PipeHandle(handle))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectOutcome {
    Connected,
    Stopped,
    Failed,
}

fn connect_named_pipe_overlapped(
    pipe: HANDLE,
    connect_ev: &OwnedEvent,
    stop_event: HANDLE,
) -> ConnectOutcome {
    if !connect_ev.reset() {
        return ConnectOutcome::Failed;
    }
    let mut overlapped = OVERLAPPED {
        hEvent: connect_ev.raw(),
        ..Default::default()
    };
    match unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) } {
        Ok(()) => ConnectOutcome::Connected,
        Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => ConnectOutcome::Connected,
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            let mut pending = PendingIoGuard::new(pipe, &overlapped);
            let wait =
                unsafe { WaitForMultipleObjects(&[stop_event, connect_ev.raw()], false, INFINITE) };
            if wait == WAIT_IO_EVENT {
                let mut transferred = 0u32;
                let res = unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, false) };
                pending.disarm();
                if res.is_ok() {
                    ConnectOutcome::Connected
                } else {
                    ConnectOutcome::Failed
                }
            } else {
                cancel_and_drain_overlapped(pipe, &overlapped);
                pending.disarm();
                if wait == WAIT_OBJECT_0 {
                    ConnectOutcome::Stopped
                } else {
                    ConnectOutcome::Failed
                }
            }
        }
        Err(_) => ConnectOutcome::Failed,
    }
}

fn accept_loop(
    pipe_name: &str,
    ctx: ServerContext,
    sd_provider: impl FnOnce() -> Result<OwnedSd, String>,
) {
    let sd = match sd_provider() {
        Ok(sd) => sd,
        Err(err) => {
            let msg = format!(
                "[island-bridge] refusing to start named pipe server '{pipe_name}': \
                 failed to construct current-user-only security descriptor ({err}); failing closed"
            );
            shell_win32::log_error(&msg);
            eprintln!("{msg}");
            ctx.running.store(false, Ordering::Release);
            return;
        }
    };
    let Some(connect_ev) = OwnedEvent::new_manual_reset() else {
        let msg = format!(
            "[island-bridge] refusing to start named pipe server '{pipe_name}': \
             CreateEventW failed for overlapped connect event"
        );
        shell_win32::log_error(&msg);
        eprintln!("{msg}");
        ctx.running.store(false, Ordering::Release);
        return;
    };

    while ctx.running.load(Ordering::Acquire) {
        let Some(pipe) = create_pipe_instance(pipe_name, &sd) else {
            let wait = unsafe { WaitForSingleObject(ctx.stop_event.raw(), PIPE_RETRY_BACKOFF_MS) };
            if wait == WAIT_OBJECT_0 {
                break;
            }
            continue;
        };

        match connect_named_pipe_overlapped(pipe.raw(), &connect_ev, ctx.stop_event.raw()) {
            ConnectOutcome::Connected => {}
            ConnectOutcome::Stopped => break,
            ConnectOutcome::Failed => continue,
        }

        if !ctx.running.load(Ordering::Acquire) {
            break;
        }
        if ctx.active_conns.load(Ordering::Acquire) >= MAX_ACTIVE_CONNECTIONS {
            continue;
        }

        ctx.active_conns.fetch_add(1, Ordering::AcqRel);
        let conn_guard = ActiveConnGuard(Arc::clone(&ctx.active_conns));
        let worker_ctx = ctx.clone();

        let _ = thread::Builder::new()
            .name("nanoisland-bridge-conn".to_owned())
            .spawn(move || {
                let _guard = conn_guard;
                serve_connection(pipe, &worker_ctx);
            });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PipeIoError {
    Eof,
    TimedOut,
    Cancelled,
    PayloadTooLarge,
    Failed,
}

fn classify_win_error(err: &WinError) -> PipeIoError {
    let code = err.code();
    if code == ERROR_BROKEN_PIPE.to_hresult()
        || code == ERROR_HANDLE_EOF.to_hresult()
        || code == ERROR_NO_DATA.to_hresult()
        || code == ERROR_PIPE_NOT_CONNECTED.to_hresult()
    {
        PipeIoError::Eof
    } else if code == WIN32_ERROR(WAIT_TIMEOUT.0).to_hresult() {
        PipeIoError::TimedOut
    } else if code == ERROR_OPERATION_ABORTED.to_hresult() {
        PipeIoError::Cancelled
    } else {
        PipeIoError::Failed
    }
}

fn duration_to_wait_ms(duration: Duration) -> u32 {
    if duration.is_zero() {
        return 0;
    }
    duration
        .as_millis()
        .clamp(1, u128::from(INFINITE.saturating_sub(1))) as u32
}

fn overlapped_transferred_now(pipe: HANDLE, overlapped: &OVERLAPPED) -> Result<usize, PipeIoError> {
    let mut transferred = 0u32;
    match unsafe { GetOverlappedResultEx(pipe, overlapped, &mut transferred, 0, false) } {
        Ok(()) => Ok(transferred as usize),
        Err(err) if err.code() == ERROR_MORE_DATA.to_hresult() => Ok(transferred as usize),
        Err(err) => Err(classify_win_error(&err)),
    }
}

fn complete_overlapped_io(
    pipe: HANDLE,
    overlapped: &OVERLAPPED,
    io_event: &OwnedEvent,
    stop_event: Option<HANDLE>,
    timeout: Duration,
) -> Result<usize, PipeIoError> {
    let mut pending = PendingIoGuard::new(pipe, overlapped);
    let timeout_ms = duration_to_wait_ms(timeout);

    if let Some(stop_ev) = stop_event {
        let wait =
            unsafe { WaitForMultipleObjects(&[stop_ev, io_event.raw()], false, timeout_ms) };
        if wait == WAIT_IO_EVENT {
            let res = overlapped_transferred_now(pipe, overlapped);
            pending.disarm();
            return res;
        }
        cancel_and_drain_overlapped(pipe, overlapped);
        pending.disarm();
        return if wait == WAIT_OBJECT_0 {
            Err(PipeIoError::Cancelled)
        } else if wait == WAIT_TIMEOUT {
            Err(PipeIoError::TimedOut)
        } else {
            Err(PipeIoError::Failed)
        };
    }

    let mut transferred = 0u32;
    match unsafe { GetOverlappedResultEx(pipe, overlapped, &mut transferred, timeout_ms, false) } {
        Ok(()) => {
            pending.disarm();
            Ok(transferred as usize)
        }
        Err(err) if err.code() == ERROR_MORE_DATA.to_hresult() => {
            pending.disarm();
            Ok(transferred as usize)
        }
        Err(err) => {
            cancel_and_drain_overlapped(pipe, overlapped);
            pending.disarm();
            Err(classify_win_error(&err))
        }
    }
}

fn read_chunk_overlapped(
    pipe: HANDLE,
    io_event: &OwnedEvent,
    stop_event: Option<HANDLE>,
    buf: &mut [u8],
    timeout: Duration,
) -> Result<usize, PipeIoError> {
    if !io_event.reset() {
        return Err(PipeIoError::Failed);
    }
    let mut overlapped = OVERLAPPED {
        hEvent: io_event.raw(),
        ..Default::default()
    };
    match unsafe { ReadFile(pipe, Some(buf), None, Some(&mut overlapped)) } {
        Ok(()) => overlapped_transferred_now(pipe, &overlapped),
        Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
            complete_overlapped_io(pipe, &overlapped, io_event, stop_event, timeout)
        }
        Err(err) if err.code() == ERROR_MORE_DATA.to_hresult() => {
            overlapped_transferred_now(pipe, &overlapped)
        }
        Err(err) => Err(classify_win_error(&err)),
    }
}

fn append_bounded(buf: &mut Vec<u8>, slice: &[u8], max_bytes: usize) -> Result<(), PipeIoError> {
    let needed = buf.len().saturating_add(slice.len());
    if needed > max_bytes {
        return Err(PipeIoError::PayloadTooLarge);
    }
    if needed > buf.capacity() {
        let next_cap = buf
            .capacity()
            .saturating_mul(2)
            .max(needed)
            .min(max_bytes);
        buf.reserve_exact(next_cap - buf.len());
    }
    buf.extend_from_slice(slice);
    Ok(())
}

fn read_bounded_line_overlapped(
    pipe: HANDLE,
    io_event: &OwnedEvent,
    stop_event: Option<HANDLE>,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Vec<u8>, PipeIoError> {
    if max_bytes == 0 {
        return Err(PipeIoError::PayloadTooLarge);
    }
    let deadline = Instant::now() + timeout;
    let mut chunk = vec![0u8; READ_CHUNK_BYTES.min(max_bytes)];
    let mut buf = Vec::with_capacity(4096.min(max_bytes));

    loop {
        if let Some(stop_ev) = stop_event
            && unsafe { WaitForSingleObject(stop_ev, 0) } == WAIT_OBJECT_0
        {
            return Err(PipeIoError::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(PipeIoError::TimedOut);
        }
        let remaining_budget = max_bytes.saturating_sub(buf.len());
        if remaining_budget == 0 {
            return Err(PipeIoError::PayloadTooLarge);
        }
        let to_read = remaining_budget.min(chunk.len());
        let remaining_time = deadline.saturating_duration_since(now);

        match read_chunk_overlapped(
            pipe,
            io_event,
            stop_event,
            &mut chunk[..to_read],
            remaining_time,
        ) {
            Ok(0) | Err(PipeIoError::Eof) => {
                return if buf.is_empty() {
                    Err(PipeIoError::Eof)
                } else {
                    Ok(buf)
                };
            }
            Ok(n) => {
                let data = &chunk[..n];
                if let Some(nl_pos) = data.iter().position(|&b| b == b'\n') {
                    append_bounded(&mut buf, &data[..=nl_pos], max_bytes)?;
                    return Ok(buf);
                }
                append_bounded(&mut buf, data, max_bytes)?;
                if buf.len() >= max_bytes {
                    return Err(PipeIoError::PayloadTooLarge);
                }
            }
            Err(err) => return Err(err),
        }
    }
}

fn write_all_overlapped(
    pipe: HANDLE,
    io_event: &OwnedEvent,
    stop_event: Option<HANDLE>,
    data: &[u8],
    timeout: Duration,
) -> Result<(), PipeIoError> {
    let deadline = Instant::now() + timeout;
    let mut offset = 0usize;

    while offset < data.len() {
        if let Some(stop_ev) = stop_event
            && unsafe { WaitForSingleObject(stop_ev, 0) } == WAIT_OBJECT_0
        {
            return Err(PipeIoError::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(PipeIoError::TimedOut);
        }
        if !io_event.reset() {
            return Err(PipeIoError::Failed);
        }

        let remaining_time = deadline.saturating_duration_since(now);
        let end = offset.saturating_add((data.len() - offset).min(u32::MAX as usize));
        let mut overlapped = OVERLAPPED {
            hEvent: io_event.raw(),
            ..Default::default()
        };
        let written = match unsafe {
            WriteFile(pipe, Some(&data[offset..end]), None, Some(&mut overlapped))
        } {
            Ok(()) => overlapped_transferred_now(pipe, &overlapped)?,
            Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
                complete_overlapped_io(pipe, &overlapped, io_event, stop_event, remaining_time)?
            }
            Err(err) => return Err(classify_win_error(&err)),
        };

        if written == 0 {
            return Err(PipeIoError::Failed);
        }
        offset = offset.saturating_add(written);
    }
    Ok(())
}

fn dispatch_bridge_frame(raw: &[u8], ctx: &ServerContext) -> BridgeResponse {
    match serde_json::from_slice::<BridgeFrame>(raw) {
        Ok(frame) if frame.version == BRIDGE_PROTOCOL_VERSION => match frame.request {
            BridgeRequest::Ping => BridgeResponse::Ack,
            BridgeRequest::AgentHook(env) => ctx.approval.handle_hook_event(env),
            BridgeRequest::ShellFinished(report) => {
                let _ = ctx.approval.ingest_shell_finished(report);
                BridgeResponse::Ack
            }
            BridgeRequest::LiveActivity(update) => {
                let res = lock_unpoisoned(&ctx.cli_board).apply(
                    update,
                    Instant::now(),
                    &ctx.live_activities,
                );
                match res {
                    Ok(()) => BridgeResponse::Ack,
                    Err(message) => BridgeResponse::Error { message },
                }
            }
        },
        Ok(frame) => BridgeResponse::Error {
            message: format!("unsupported protocol version {}", frame.version),
        },
        Err(err) => BridgeResponse::Error {
            message: format!("invalid frame: {err}"),
        },
    }
}

fn serve_connection(pipe: PipeHandle, ctx: &ServerContext) {
    let Some(io_event) = OwnedEvent::new_manual_reset() else {
        return;
    };
    let Ok(buf) = read_bounded_line_overlapped(
        pipe.raw(),
        &io_event,
        Some(ctx.stop_event.raw()),
        BRIDGE_MAX_PAYLOAD_BYTES,
        BRIDGE_READ_TIMEOUT,
    ) else {
        return;
    };
    if buf.is_empty() || !ctx.running.load(Ordering::Acquire) {
        return;
    }

    let response = dispatch_bridge_frame(&buf, ctx);
    if !ctx.running.load(Ordering::Acquire) {
        return;
    }

    if let Ok(mut out) = serde_json::to_string(&response) {
        out.push('\n');
        let _ = write_all_overlapped(
            pipe.raw(),
            &io_event,
            Some(ctx.stop_event.raw()),
            out.as_bytes(),
            BRIDGE_WRITE_TIMEOUT,
        );
    }
}

#[cfg(test)]
#[path = "bridge_server_tests.rs"]
mod tests;
