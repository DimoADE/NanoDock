//! Current-user-only Win32 named-pipe single-instance IPC for `nanodock-tools`.
//!
//! Each [`OutOfProcessToolKind`] binds its deterministic pipe (`\\.\pipe\nanodock-tool-<tool>-<session>`)
//! secured with a current-user-only DACL (`D:(A;;GA;;;{SID})`) and `PIPE_REJECT_REMOTE_CLIENTS`.
//! A second launch of the same tool forwards its [`ToolLaunchRequest`] over the pipe and exits in
//! milliseconds while the live instance brings its window to the foreground with the new payload.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use nano_shell_api::{OutOfProcessToolKind, TOOL_IPC_MAX_LINE_BYTES, ToolLaunchRequest};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_EVENT, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, FlushFileBuffers,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{HSTRING, PCWSTR, PWSTR};

const ACK_BYTES: &[u8] = b"OK";
const WAIT_IO_EVENT: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
const PIPE_CONNECT_WAIT_MS: u32 = 500;
const PIPE_RETRY_BACKOFF_MS: u32 = 100;
const PIPE_BUFFER_BYTES: u32 = 32 * 1024;

struct OwnedPipeHandle(HANDLE);

impl OwnedPipeHandle {
    #[inline]
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedPipeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: Handle is uniquely owned by `OwnedPipeHandle`.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct OwnedEvent(HANDLE);

// SAFETY: Win32 event kernel handles are thread-safe to signal/wait across threads.
unsafe impl Send for OwnedEvent {}
// SAFETY: Win32 event kernel handles are thread-safe to signal/wait across threads.
unsafe impl Sync for OwnedEvent {}

impl OwnedEvent {
    fn new_manual_reset() -> Option<Self> {
        // SAFETY: Standard unnamed manual-reset Win32 event.
        let handle = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        (!handle.is_invalid()).then_some(Self(handle))
    }

    #[inline]
    fn raw(&self) -> HANDLE {
        self.0
    }

    fn signal(&self) {
        // SAFETY: `self.0` is a valid event handle until Drop.
        unsafe {
            let _ = SetEvent(self.0);
        }
    }

    fn reset(&self) -> bool {
        // SAFETY: `self.0` is a valid event handle until Drop.
        unsafe { ResetEvent(self.0).is_ok() }
    }
}

impl Drop for OwnedEvent {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Event handle is uniquely owned by `OwnedEvent`.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct OwnedSd(PSECURITY_DESCRIPTOR);

impl Drop for OwnedSd {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

fn current_user_only_sd() -> Result<OwnedSd, String> {
    // SAFETY: Queries current process token user SID and constructs a current-user-only DACL.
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
            .map_err(|err| format!("invalid UTF-16 SID string: {err}"));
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

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn create_pipe_instance(pipe_name: &str, sd: &OwnedSd) -> Option<OwnedPipeHandle> {
    if sd.0.0.is_null() {
        return None;
    }
    let wide = to_wide_null(pipe_name);
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0.0,
        bInheritHandle: false.into(),
    };
    // SAFETY: `wide` and `sa` stay valid for the duration of `CreateNamedPipeW`.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUFFER_BYTES,
            PIPE_BUFFER_BYTES,
            0,
            Some(&sa),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        None
    } else {
        Some(OwnedPipeHandle(handle))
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
    // SAFETY: Overlapped I/O is either completed synchronously or cancelled & drained before
    // `overlapped` leaves this stack frame.
    match unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) } {
        Ok(()) => ConnectOutcome::Connected,
        Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => ConnectOutcome::Connected,
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            let wait = unsafe {
                WaitForMultipleObjects(&[stop_event, connect_ev.raw()], false, INFINITE)
            };
            if wait == WAIT_IO_EVENT {
                let mut transferred = 0u32;
                let res = unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, false) };
                if res.is_ok() {
                    ConnectOutcome::Connected
                } else {
                    ConnectOutcome::Failed
                }
            } else {
                unsafe {
                    let _ = CancelIoEx(pipe, Some(&overlapped));
                    let mut transferred = 0u32;
                    let _ = GetOverlappedResult(pipe, &overlapped, &mut transferred, true);
                }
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

fn read_line_overlapped(
    pipe: HANDLE,
    io_ev: &OwnedEvent,
    stop_event: HANDLE,
) -> Option<String> {
    let mut buf = Vec::with_capacity(256);
    let mut chunk = [0u8; 512];
    loop {
        if !io_ev.reset() {
            return None;
        }
        let mut overlapped = OVERLAPPED {
            hEvent: io_ev.raw(),
            ..Default::default()
        };
        let mut bytes_read = 0u32;
        // SAFETY: `chunk` and `overlapped` remain pinned on the stack until I/O finishes or is
        // cancelled and drained via `GetOverlappedResult(..., true)`.
        let read_res = unsafe { ReadFile(pipe, Some(&mut chunk), None, Some(&mut overlapped)) };
        let ok = match read_res {
            Ok(()) => {
                unsafe { GetOverlappedResult(pipe, &overlapped, &mut bytes_read, true) }.is_ok()
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                let wait = unsafe { WaitForMultipleObjects(&[stop_event, io_ev.raw()], false, 2_000) };
                if wait == WAIT_IO_EVENT {
                    unsafe { GetOverlappedResult(pipe, &overlapped, &mut bytes_read, false) }.is_ok()
                } else {
                    unsafe {
                        let _ = CancelIoEx(pipe, Some(&overlapped));
                        let _ = GetOverlappedResult(pipe, &overlapped, &mut bytes_read, true);
                    }
                    return None;
                }
            }
            Err(_) => false,
        };
        if !ok || bytes_read == 0 {
            break;
        }
        let n = bytes_read as usize;
        if buf.len().saturating_add(n) > TOOL_IPC_MAX_LINE_BYTES + 2 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            buf.truncate(pos);
            break;
        }
    }
    String::from_utf8(buf).ok()
}

fn write_ack_overlapped(pipe: HANDLE, io_ev: &OwnedEvent) {
    if !io_ev.reset() {
        return;
    }
    let mut overlapped = OVERLAPPED {
        hEvent: io_ev.raw(),
        ..Default::default()
    };
    let mut written = 0u32;
    // SAFETY: `ACK_BYTES` is `'static` and `overlapped` is drained before returning.
    unsafe {
        let res = WriteFile(pipe, Some(ACK_BYTES), None, Some(&mut overlapped));
        match res {
            Ok(()) => {
                let _ = GetOverlappedResult(pipe, &overlapped, &mut written, true);
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                let wait = WaitForSingleObject(io_ev.raw(), 1_000);
                if wait == WAIT_OBJECT_0 {
                    let _ = GetOverlappedResult(pipe, &overlapped, &mut written, false);
                } else {
                    let _ = CancelIoEx(pipe, Some(&overlapped));
                    let _ = GetOverlappedResult(pipe, &overlapped, &mut written, true);
                }
            }
            Err(_) => {}
        }
        let _ = FlushFileBuffers(pipe);
    }
}

/// Active named-pipe server listening for single-instance activations of one tool process.
pub(crate) struct ActivationServer {
    running: Arc<AtomicBool>,
    stop_event: Arc<OwnedEvent>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ActivationServer {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        self.stop_event.signal();
        if let Some(join_handle) = self.thread.take() {
            let _ = join_handle.join();
        }
    }
}

/// Starts a background current-user-only named-pipe activation server for `tool` in `session_tag`.
///
/// Waits until the first kernel pipe instance has been created before returning so immediate
/// follow-up launches can connect without racing startup.
pub(crate) fn start_activation_server(
    tool: OutOfProcessToolKind,
    session_tag: &str,
) -> Result<(ActivationServer, Receiver<ToolLaunchRequest>), String> {
    let pipe_name = tool.pipe_name(session_tag);
    let running = Arc::new(AtomicBool::new(true));
    let stop_event = Arc::new(
        OwnedEvent::new_manual_reset()
            .ok_or_else(|| "CreateEventW failed for activation stop event".to_owned())?,
    );
    let (tx, rx) = mpsc::channel::<ToolLaunchRequest>();
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

    let running_bg = Arc::clone(&running);
    let stop_bg = Arc::clone(&stop_event);
    let thread = thread::Builder::new()
        .name(format!("nanodock-tool-ipc-{}", tool.as_cli_name()))
        .spawn(move || {
            run_server_loop(&pipe_name, running_bg, stop_bg, tx, ready_tx);
        })
        .map_err(|e| format!("failed to spawn tool IPC listener: {e}"))?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok((
            ActivationServer {
                running,
                stop_event,
                thread: Some(thread),
            },
            rx,
        )),
        Ok(Err(err)) => {
            running.store(false, Ordering::Release);
            stop_event.signal();
            let join_handle = thread;
            let _ = join_handle.join();
            Err(err)
        }
        Err(_) => Err("tool IPC listener exited before reporting readiness".to_owned()),
    }
}

fn run_server_loop(
    pipe_name: &str,
    running: Arc<AtomicBool>,
    stop_event: Arc<OwnedEvent>,
    tx: Sender<ToolLaunchRequest>,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
) {
    let sd = match current_user_only_sd() {
        Ok(sd) => sd,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    let Some(connect_ev) = OwnedEvent::new_manual_reset() else {
        let _ = ready_tx.send(Err("CreateEventW failed for connect event".to_owned()));
        return;
    };
    let Some(io_ev) = OwnedEvent::new_manual_reset() else {
        let _ = ready_tx.send(Err("CreateEventW failed for IO event".to_owned()));
        return;
    };

    let Some(mut next_pipe) = create_pipe_instance(pipe_name, &sd) else {
        let _ = ready_tx.send(Err(format!(
            "CreateNamedPipeW failed for initial instance `{pipe_name}`"
        )));
        return;
    };
    let _ = ready_tx.send(Ok(()));

    while running.load(Ordering::Acquire) {
        let pipe = next_pipe;
        match connect_named_pipe_overlapped(pipe.raw(), &connect_ev, stop_event.raw()) {
            ConnectOutcome::Connected => {
                if let Some(line) = read_line_overlapped(pipe.raw(), &io_ev, stop_event.raw())
                    && let Ok(req) = ToolLaunchRequest::decode_ipc_line(&line)
                {
                    let _ = tx.send(req);
                    write_ack_overlapped(pipe.raw(), &io_ev);
                }
                // SAFETY: Disconnects client before closing the pipe instance handle.
                unsafe {
                    let _ = DisconnectNamedPipe(pipe.raw());
                }
            }
            ConnectOutcome::Stopped => break,
            ConnectOutcome::Failed => {}
        }
        drop(pipe);
        if !running.load(Ordering::Acquire) {
            break;
        }
        next_pipe = loop {
            if let Some(p) = create_pipe_instance(pipe_name, &sd) {
                break p;
            }
            // SAFETY: Wait on stop event with backoff before retrying pipe creation.
            let wait = unsafe { WaitForSingleObject(stop_event.raw(), PIPE_RETRY_BACKOFF_MS) };
            if wait == WAIT_OBJECT_0 || !running.load(Ordering::Acquire) {
                return;
            }
        };
    }
}

fn open_client_pipe(pipe_name: &str) -> Option<OwnedPipeHandle> {
    let wide = to_wide_null(pipe_name);
    for attempt in 0..2 {
        // SAFETY: `wide` stays valid for the synchronous `CreateFileW` call.
        match unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        } {
            Ok(h) if !h.is_invalid() && h != INVALID_HANDLE_VALUE => {
                return Some(OwnedPipeHandle(h));
            }
            Err(e) if attempt == 0 && e.code() == ERROR_PIPE_BUSY.to_hresult() => {
                // SAFETY: Wait briefly for a busy server pipe instance to free up.
                let waited =
                    unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), PIPE_CONNECT_WAIT_MS) };
                if !waited.as_bool() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    None
}

/// Attempts to forward `req` to an already running instance of `req.tool` in `session_tag`.
///
/// Returns `true` when the running server acknowledged receipt so the caller can exit cleanly.
#[must_use]
pub(crate) fn try_forward_to_existing(req: &ToolLaunchRequest, session_tag: &str) -> bool {
    let wire = req.encode_ipc_line();
    if wire.is_empty() || wire.len() > TOOL_IPC_MAX_LINE_BYTES {
        return false;
    }
    let mut payload = wire.into_bytes();
    payload.push(b'\n');

    let pipe_name = req.tool.pipe_name(session_tag);
    let Some(pipe) = open_client_pipe(&pipe_name) else {
        return false;
    };

    // SAFETY: Grants foreground activation rights to the live tool process, writes the wire line,
    // flushes, and waits for the 2-byte server ack.
    unsafe {
        let mut server_pid = 0u32;
        if GetNamedPipeServerProcessId(pipe.raw(), &mut server_pid).is_ok() && server_pid != 0 {
            let _ = AllowSetForegroundWindow(server_pid);
        }
        let mut written = 0u32;
        if WriteFile(pipe.raw(), Some(&payload), Some(&mut written), None).is_err()
            || (written as usize) != payload.len()
        {
            return false;
        }
        let _ = FlushFileBuffers(pipe.raw());
        let mut ack = [0u8; 2];
        let mut read = 0u32;
        ReadFile(pipe.raw(), Some(&mut ack), Some(&mut read), None).is_ok()
            && read == 2
            && ack == ACK_BYTES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn unique_session_tag(label: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("test-{label}-{}-{nanos}", std::process::id())
    }

    #[test]
    fn named_pipe_activation_round_trip_delivers_payload() {
        let session = unique_session_tag("rt");
        let (server, rx) =
            start_activation_server(OutOfProcessToolKind::Files, &session).expect("start server");

        let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Files);
        req.session_tag = Some(session.clone());
        req.initial_path = Some(r"C:\Users\测试\A&B=C".to_owned());
        req.dark_theme = Some(true);
        req.reduce_transparency = Some(false);
        req.locale = Some("zh-CN".to_owned());

        assert!(try_forward_to_existing(&req, &session));

        let received = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("receive activation");
        assert_eq!(received, req);

        // Second consecutive activation over the same server pipe also succeeds.
        let mut req2 = ToolLaunchRequest::new(OutOfProcessToolKind::Files);
        req2.session_tag = Some(session.clone());
        req2.initial_path = Some(r"D:\Projects".to_owned());
        assert!(try_forward_to_existing(&req2, &session));
        let received2 = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("receive second activation");
        assert_eq!(received2, req2);

        drop(server);
    }

    #[test]
    fn forward_returns_false_when_no_server_is_running() {
        let session = unique_session_tag("absent");
        let req = ToolLaunchRequest::new(OutOfProcessToolKind::Search);
        assert!(!try_forward_to_existing(&req, &session));
    }
}
