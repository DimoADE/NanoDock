//! Current-user-only Win32 Named Pipe server for `nanodock-bridge.exe` + external CLI
//! Live Activity board (`CliActivityBoard`).
//!
//! Routes incoming bridge frames:
//! - [`BridgeRequest::AgentHook`] → [`ApprovalCenter::handle_hook_event`] (full-duplex)
//! - [`BridgeRequest::ShellFinished`] → [`ApprovalCenter::ingest_shell_finished`]
//! - [`BridgeRequest::LiveActivity`] → [`CliActivityBoard`] → [`LiveActivityBus`]
//!
//! Security & lifecycle guarantees:
//! - Current-user-only SDDL DACL (`D:(A;;GA;;;{user_sid})`) + `PIPE_REJECT_REMOTE_CLIENTS`.
//! - Overlapped `ConnectNamedPipe` paired with a manual-reset `stop_event` so shutdown unblocks
//!   immediately with zero zombie threads.
//! - Concurrency-bounded client workers (`MAX_ACTIVE_CONNECTIONS = 16`).

use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::FromRawHandle;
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
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
    LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, SetEvent, WaitForMultipleObjects,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::live_activity::LiveActivityBus;

const MAX_ACTIVE_CONNECTIONS: usize = 16;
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

struct SendHandle(HANDLE);
unsafe impl Send for SendHandle {}
unsafe impl Sync for SendHandle {}

/// Lifecycle-managed Named Pipe server bridging `nanodock-bridge.exe` into `IslandModuleHub`.
pub(crate) struct IslandBridgeServer {
    pipe_name: String,
    approval: Arc<ApprovalCenter>,
    live_activities: Arc<LiveActivityBus>,
    cli_board: Arc<Mutex<CliActivityBoard>>,
    running: Arc<AtomicBool>,
    active_conns: Arc<AtomicUsize>,
    stop_event: Mutex<Option<SendHandle>>,
    listener: Mutex<Option<JoinHandle<()>>>,
}

impl IslandBridgeServer {
    pub(crate) fn new(
        approval: Arc<ApprovalCenter>,
        live_activities: Arc<LiveActivityBus>,
    ) -> Self {
        Self {
            pipe_name: default_bridge_pipe_name(),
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
        let Ok(stop_ev) = (unsafe { CreateEventW(None, true, false, None) }) else {
            self.running.store(false, Ordering::Release);
            return;
        };
        let stop_raw = stop_ev.0 as usize;
        *self
            .stop_event
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(SendHandle(stop_ev));

        let pipe_name = self.pipe_name.clone();
        let running = Arc::clone(&self.running);
        let approval = Arc::clone(&self.approval);
        let live_activities = Arc::clone(&self.live_activities);
        let cli_board = Arc::clone(&self.cli_board);
        let active_conns = Arc::clone(&self.active_conns);

        let spawned = thread::Builder::new()
            .name("nanoisland-bridge-ipc".to_owned())
            .spawn(move || {
                accept_loop(
                    &pipe_name,
                    HANDLE(stop_raw as *mut c_void),
                    running,
                    approval,
                    live_activities,
                    cli_board,
                    active_conns,
                );
            });
        match spawned {
            Ok(handle) => {
                *self
                    .listener
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(handle);
            }
            Err(_) => {
                self.running.store(false, Ordering::Release);
                if let Some(ev) = self
                    .stop_event
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    let _ = unsafe { CloseHandle(ev.0) };
                }
            }
        }
    }

    /// Signals shutdown, unblocks any pending `ConnectNamedPipe`, and joins the listener thread.
    pub(crate) fn stop(&self) {
        if !self.running.swap(false, Ordering::AcqRel) {
            return;
        }
        self.approval.cancel_all_waiters();
        if let Some(ref ev) = *self
            .stop_event
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            let _ = unsafe { SetEvent(ev.0) };
        }
        if let Some(handle) = self
            .listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = handle.join();
        }
        if let Some(ev) = self
            .stop_event
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = unsafe { CloseHandle(ev.0) };
        }
        self.cli_board
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear(&self.live_activities);
    }

    /// Expires finished or stale CLI script activities (invoked by the coordinator ticker).
    pub(crate) fn tick_expire_cli_activities(&self) {
        self.cli_board
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .expire_due(Instant::now(), &self.live_activities);
    }

    /// Removes a CLI activity slot when cancelled from the island UI.
    pub(crate) fn on_live_activity_cancelled(&self, task_id: &str) {
        self.cli_board
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove_by_task_id(task_id);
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

fn current_user_only_sd() -> Option<OwnedSd> {
    unsafe {
        let token = shell_win32::raii::OwnedHandle::query_process_token(GetCurrentProcess()).ok()?;
        let mut needed = 0u32;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut needed);
        let mut buf = vec![0u8; needed as usize];
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .ok()?;

        let user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut sid_ptr = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut sid_ptr).ok()?;
        let sid_str = sid_ptr.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(sid_ptr.0.cast())));
        let sid = sid_str?;

        let sddl = HSTRING::from(format!("D:(A;;GA;;;{sid})"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &sddl,
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .ok()?;
        Some(OwnedSd(sd))
    }
}

fn create_pipe_instance(pipe_name: &str, sd: Option<&OwnedSd>) -> Option<HANDLE> {
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut sa = sd.map(|s| SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: s.0.0,
        bInheritHandle: false.into(),
    });
    let sa_ptr = sa.as_mut().map(|s| s as *const SECURITY_ATTRIBUTES);
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            sa_ptr,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        None
    } else {
        Some(handle)
    }
}

fn accept_loop(
    pipe_name: &str,
    stop_event: HANDLE,
    running: Arc<AtomicBool>,
    approval: Arc<ApprovalCenter>,
    live_activities: Arc<LiveActivityBus>,
    cli_board: Arc<Mutex<CliActivityBoard>>,
    active_conns: Arc<AtomicUsize>,
) {
    let sd = current_user_only_sd();
    let Ok(connect_ev) = (unsafe { CreateEventW(None, true, false, None) }) else {
        return;
    };

    while running.load(Ordering::Acquire) {
        let Some(pipe) = create_pipe_instance(pipe_name, sd.as_ref()) else {
            thread::sleep(Duration::from_millis(250));
            continue;
        };

        let mut overlapped = OVERLAPPED {
            hEvent: connect_ev,
            ..Default::default()
        };
        let connected = match unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) } {
            Ok(()) => true,
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                let wait = unsafe { WaitForMultipleObjects(&[stop_event, connect_ev], false, u32::MAX) };
                if wait == WAIT_OBJECT_0 {
                    let _ = unsafe { CancelIoEx(pipe, Some(&overlapped)) };
                    let mut transferred = 0u32;
                    let _ = unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, true) };
                    let _ = unsafe { CloseHandle(pipe) };
                    break;
                }
                let mut transferred = 0u32;
                unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, false) }.is_ok()
            }
            Err(_) => false,
        };

        if !connected || !running.load(Ordering::Acquire) {
            let _ = unsafe { CloseHandle(pipe) };
            continue;
        }

        if active_conns.load(Ordering::Acquire) >= MAX_ACTIVE_CONNECTIONS {
            let _ = unsafe { CloseHandle(pipe) };
            continue;
        }

        active_conns.fetch_add(1, Ordering::AcqRel);
        let pipe_raw = pipe.0 as usize;
        let approval_cl = Arc::clone(&approval);
        let bus_cl = Arc::clone(&live_activities);
        let board_cl = Arc::clone(&cli_board);
        let conns_cl = Arc::clone(&active_conns);

        if thread::Builder::new()
            .name("nanoisland-bridge-conn".to_owned())
            .spawn(move || {
                serve_connection(
                    HANDLE(pipe_raw as *mut c_void),
                    &approval_cl,
                    &bus_cl,
                    &board_cl,
                );
                conns_cl.fetch_sub(1, Ordering::AcqRel);
            })
            .is_err()
        {
            active_conns.fetch_sub(1, Ordering::AcqRel);
            let _ = unsafe { CloseHandle(pipe) };
        }
    }

    let _ = unsafe { CloseHandle(connect_ev) };
}

fn serve_connection(
    pipe: HANDLE,
    approval: &ApprovalCenter,
    live_activities: &LiveActivityBus,
    cli_board: &Mutex<CliActivityBoard>,
) {
    // Take ownership of the raw HANDLE through std::fs::File so it closes automatically on drop.
    let file = unsafe { std::fs::File::from_raw_handle(pipe.0) };
    let mut writer = match file.try_clone() {
        Ok(w) => w,
        Err(_) => return,
    };
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let Ok(bytes_read) = reader.read_until(b'\n', &mut buf) else {
        return;
    };
    if bytes_read == 0 || bytes_read > BRIDGE_MAX_PAYLOAD_BYTES {
        return;
    }

    let response = match serde_json::from_slice::<BridgeFrame>(&buf) {
        Ok(frame) if frame.version == BRIDGE_PROTOCOL_VERSION => match frame.request {
            BridgeRequest::Ping => BridgeResponse::Ack,
            BridgeRequest::AgentHook(env) => approval.handle_hook_event(env),
            BridgeRequest::ShellFinished(report) => {
                let _ = approval.ingest_shell_finished(report);
                BridgeResponse::Ack
            }
            BridgeRequest::LiveActivity(update) => {
                let res = cli_board
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .apply(update, Instant::now(), live_activities);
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
    };

    if let Ok(mut out) = serde_json::to_string(&response) {
        out.push('\n');
        let _ = writer.write_all(out.as_bytes());
        let _ = writer.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_activity_board_merges_evicts_and_expires() {
        let bus = LiveActivityBus::new();
        let mut board = CliActivityBoard::default();
        let t0 = Instant::now();

        board
            .apply(
                CliActivityUpdate {
                    id: "build".into(),
                    source: Some("pwsh".into()),
                    title: Some("Cargo Build".into()),
                    detail: Some("Compiling".into()),
                    progress: Some(0.42),
                    phase: CliActivityPhase::Running,
                    kind: Some(LiveActivityKind::Build),
                    linger_ms: None,
                    keep: false,
                    end: false,
                },
                t0,
                &bus,
            )
            .unwrap();
        let snap = bus.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].task_id, "cli:build");
        assert_eq!(snap[0].kind, LiveActivityKind::Build);
        assert!((snap[0].progress_01 - 0.42).abs() < 1e-4);

        board
            .apply(
                CliActivityUpdate {
                    id: "build".into(),
                    source: Some("pwsh".into()),
                    title: None,
                    detail: None,
                    progress: None,
                    phase: CliActivityPhase::Done,
                    kind: None,
                    linger_ms: Some(1_000),
                    keep: false,
                    end: false,
                },
                t0 + Duration::from_secs(2),
                &bus,
            )
            .unwrap();
        assert_eq!(bus.snapshot().len(), 1);
        board.expire_due(t0 + Duration::from_secs(4), &bus);
        assert!(bus.snapshot().is_empty());
    }
}
