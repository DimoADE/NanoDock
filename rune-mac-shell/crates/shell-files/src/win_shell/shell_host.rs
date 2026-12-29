//! Out-of-process isolated Windows Shell extension host (`OP-P1-06`).
//!
//! Runs third-party `IContextMenu` COM extensions inside a Job-Object-bound child process
//! (`--files-shell-host`) communicating over JSON-Line stdio so crashing or wedged shell
//! extensions are killed after 3 seconds and degrade cleanly to NanoFiles' pure self-drawn menu.

use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

use crate::model::ShellMenuItem;
use crate::portable::JobObjectGuard;

use super::context_menu::{
    CachedContextMenu, invoke_system_context_menu_sta, query_system_context_menu_sta,
};

/// CLI flag used to launch NanoDock in headless isolated shell-extension host mode.
pub const FILES_SHELL_HOST_FLAG: &str = "--files-shell-host";

const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 3;
const DEFAULT_MAX_FAILURES: u32 = 2;
const DEFAULT_CIRCUIT_COOLDOWN_SECS: u64 = 15;

/// JSON-Line request sent to the isolated Windows Shell extension host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ShellHostRequest {
    Ping,
    QueryContextMenu { path: PathBuf },
    InvokeContextMenu { path: PathBuf, command_id: u32 },
    Shutdown,
}

/// JSON-Line response returned by the isolated Windows Shell extension host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "payload", rename_all = "snake_case")]
pub enum ShellHostResponse {
    Pong,
    ContextMenu(Vec<ShellMenuItem>),
    Invoked,
    Error(String),
}

/// Serializes a [`ShellHostRequest`] into a single newline-delimited JSON frame.
pub fn encode_shell_host_request(req: &ShellHostRequest) -> io::Result<String> {
    let mut line = serde_json::to_string(req).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to encode shell host request: {e}"),
        )
    })?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line [`ShellHostRequest`] frame.
pub fn decode_shell_host_request(line: &str) -> io::Result<ShellHostRequest> {
    serde_json::from_str(line.trim()).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid shell host request frame: {e}"),
        )
    })
}

/// Serializes a [`ShellHostResponse`] into a single newline-delimited JSON frame.
pub fn encode_shell_host_response(resp: &ShellHostResponse) -> io::Result<String> {
    let mut line = serde_json::to_string(resp).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to encode shell host response: {e}"),
        )
    })?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line [`ShellHostResponse`] frame.
pub fn decode_shell_host_response(line: &str) -> io::Result<ShellHostResponse> {
    serde_json::from_str(line.trim()).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid shell host response frame: {e}"),
        )
    })
}

struct StaHostComGuard(bool);

impl StaHostComGuard {
    fn init() -> Self {
        // SAFETY: Called once at entry of the isolated shell-host process main thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for StaHostComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the successful `CoInitializeEx` on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// CLI entrypoint for `--files-shell-host`.
///
/// Returns `None` if [`FILES_SHELL_HOST_FLAG`] is not present in `args`. Otherwise initializes
/// STA COM, serves JSON-Line context-menu requests over stdin/stdout, and returns `Some(0)`.
pub fn dispatch_files_shell_host_cli(args: &[String]) -> Option<i32> {
    if !args.iter().any(|arg| arg == FILES_SHELL_HOST_FLAG) {
        return None;
    }
    let _com = StaHostComGuard::init();
    let stdin = io::stdin();
    let stdout = io::stdout();
    let res = run_shell_host_loop(stdin.lock(), stdout.lock());
    Some(if res.is_ok() { 0 } else { 1 })
}

/// Processes JSON-Line [`ShellHostRequest`] frames from `reader` and writes [`ShellHostResponse`]
/// frames to `writer` until EOF or [`ShellHostRequest::Shutdown`].
pub fn run_shell_host_loop<R: BufRead, W: Write>(mut reader: R, mut writer: W) -> io::Result<()> {
    let mut cache: Option<CachedContextMenu> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let (resp, should_exit) = match decode_shell_host_request(&line) {
            Ok(ShellHostRequest::Shutdown) => (ShellHostResponse::Invoked, true),
            Ok(req) => (handle_shell_host_request_sta(req, &mut cache), false),
            Err(err) => (ShellHostResponse::Error(err.to_string()), false),
        };
        let frame = encode_shell_host_response(&resp)?;
        writer.write_all(frame.as_bytes())?;
        writer.flush()?;
        if should_exit {
            break;
        }
    }
    Ok(())
}

fn handle_shell_host_request_sta(
    req: ShellHostRequest,
    cache: &mut Option<CachedContextMenu>,
) -> ShellHostResponse {
    match catch_unwind(AssertUnwindSafe(|| match req {
        ShellHostRequest::Ping => ShellHostResponse::Pong,
        ShellHostRequest::QueryContextMenu { path } => {
            match query_system_context_menu_sta(&path, cache) {
                Ok(items) => ShellHostResponse::ContextMenu(items),
                Err(err) => ShellHostResponse::Error(err.to_string()),
            }
        }
        ShellHostRequest::InvokeContextMenu { path, command_id } => {
            match invoke_system_context_menu_sta(&path, command_id, cache) {
                Ok(()) => ShellHostResponse::Invoked,
                Err(err) => ShellHostResponse::Error(err.to_string()),
            }
        }
        ShellHostRequest::Shutdown => ShellHostResponse::Invoked,
    })) {
        Ok(resp) => resp,
        Err(_) => ShellHostResponse::Error("isolated shell host panicked".to_owned()),
    }
}

/// Configuration for [`IsolatedShellHostClient`].
#[derive(Debug, Clone)]
pub struct ShellHostConfig {
    /// Executable invoked with `--files-shell-host`. When `None`, runs inside a timeout-guarded
    /// ephemeral STA worker thread.
    pub host_exe: Option<PathBuf>,
    pub request_timeout: Duration,
    pub max_consecutive_failures: u32,
    pub circuit_cooldown: Duration,
}

impl Default for ShellHostConfig {
    fn default() -> Self {
        Self {
            host_exe: None,
            request_timeout: Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_SECS),
            max_consecutive_failures: DEFAULT_MAX_FAILURES,
            circuit_cooldown: Duration::from_secs(DEFAULT_CIRCUIT_COOLDOWN_SECS),
        }
    }
}

/// Diagnostic snapshot of [`IsolatedShellHostClient`]'s fault-isolation circuit breaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellHostCircuitState {
    pub consecutive_failures: u32,
    pub is_open: bool,
    pub spawn_count: u64,
    pub timeout_count: u64,
}

struct ChildShellHost {
    job: JobObjectGuard,
    child: Child,
    stdin: ChildStdin,
    response_rx: mpsc::Receiver<io::Result<String>>,
    reader_handle: Option<JoinHandle<()>>,
}

impl ChildShellHost {
    fn spawn(exe: &Path) -> io::Result<Self> {
        let job = JobObjectGuard::new_kill_on_close()?;
        let mut child = Command::new(exe)
            .arg(FILES_SHELL_HOST_FLAG)
            .creation_flags(CREATE_NO_WINDOW_FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;

        if let Err(err) = job.assign_child(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("shell host stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("shell host stdout unavailable"))?;

        let (tx, rx) = mpsc::channel();
        let reader_handle = thread::Builder::new()
            .name("nanofiles-shell-host-rx".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {
                            if tx.send(Ok(line.clone())).is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(Err(err));
                            break;
                        }
                    }
                }
            })?;

        Ok(Self {
            job,
            child,
            stdin,
            response_rx: rx,
            reader_handle: Some(reader_handle),
        })
    }

    fn exchange(
        &mut self,
        request: &ShellHostRequest,
        timeout: Duration,
    ) -> io::Result<ShellHostResponse> {
        let frame = encode_shell_host_request(request)?;
        self.stdin.write_all(frame.as_bytes())?;
        self.stdin.flush()?;
        match self.response_rx.recv_timeout(timeout) {
            Ok(Ok(line)) => decode_shell_host_response(&line),
            Ok(Err(err)) => Err(err),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "isolated shell extension host timed out",
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "isolated shell extension host exited unexpectedly",
            )),
        }
    }

    fn kill_and_reap(mut self) {
        self.job.terminate();
        let _ = self.child.kill();
        let _ = self.child.wait();
        drop(self.stdin);
        if let Some(handle) = self.reader_handle.take() {
            let _ = handle.join();
        }
    }
}

struct ShellHostInner {
    process: Option<ChildShellHost>,
    consecutive_failures: u32,
    circuit_open_until: Option<Instant>,
    spawn_count: u64,
    timeout_count: u64,
}

/// Fault-isolated client for third-party Windows Shell context menu extensions (`OP-P1-06`).
pub struct IsolatedShellHostClient {
    config: ShellHostConfig,
    inner: Mutex<ShellHostInner>,
}

impl Default for IsolatedShellHostClient {
    fn default() -> Self {
        Self::new(ShellHostConfig::default())
    }
}

impl IsolatedShellHostClient {
    /// Creates a new isolated shell host client configured by `config`.
    #[must_use]
    pub fn new(config: ShellHostConfig) -> Self {
        Self {
            config,
            inner: Mutex::new(ShellHostInner {
                process: None,
                consecutive_failures: 0,
                circuit_open_until: None,
                spawn_count: 0,
                timeout_count: 0,
            }),
        }
    }

    /// Returns a diagnostic snapshot of the circuit breaker and host lifecycle counters.
    #[must_use]
    pub fn circuit_state(&self) -> ShellHostCircuitState {
        let Ok(guard) = self.inner.lock() else {
            return ShellHostCircuitState {
                consecutive_failures: self.config.max_consecutive_failures,
                is_open: true,
                spawn_count: 0,
                timeout_count: 0,
            };
        };
        let is_open = guard
            .circuit_open_until
            .is_some_and(|until| Instant::now() < until);
        ShellHostCircuitState {
            consecutive_failures: guard.consecutive_failures,
            is_open,
            spawn_count: guard.spawn_count,
            timeout_count: guard.timeout_count,
        }
    }

    /// Resets the fault-isolation circuit breaker so extensions can be queried again immediately.
    pub fn reset_circuit(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.consecutive_failures = 0;
            guard.circuit_open_until = None;
        }
    }

    /// Pre-warms the isolated child process when `host_exe` is configured and verifies `Ping`.
    pub fn ensure_warm_standby(&self) -> io::Result<()> {
        self.ping()
    }

    /// Sends a liveness `Ping` to the isolated host.
    pub fn ping(&self) -> io::Result<()> {
        match self.send_request(ShellHostRequest::Ping)? {
            ShellHostResponse::Pong => Ok(()),
            ShellHostResponse::Error(msg) => Err(io::Error::other(msg)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected shell host response to Ping",
            )),
        }
    }

    /// Queries third-party Windows Shell context menu items for `path`.
    ///
    /// Degrades cleanly to `Ok(Vec::new())` (pure self-drawn NanoFiles menu) when the circuit
    /// breaker is open or when the isolated host crashes or times out.
    pub fn query_context_menu(&self, path: &Path) -> io::Result<Vec<ShellMenuItem>> {
        if self.circuit_state().is_open {
            return Ok(Vec::new());
        }
        match self.send_request(ShellHostRequest::QueryContextMenu {
            path: path.to_path_buf(),
        }) {
            Ok(ShellHostResponse::ContextMenu(items)) => Ok(items),
            Ok(ShellHostResponse::Error(_)) => Ok(Vec::new()),
            Ok(_) => Ok(Vec::new()),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::BrokenPipe
                        | io::ErrorKind::UnexpectedEof
                ) =>
            {
                Ok(Vec::new())
            }
            Err(_) if self.circuit_state().is_open => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    /// Invokes a previously queried shell context menu command offset for `path`.
    pub fn invoke_context_menu(&self, path: &Path, command_id: u32) -> io::Result<()> {
        match self.send_request(ShellHostRequest::InvokeContextMenu {
            path: path.to_path_buf(),
            command_id,
        })? {
            ShellHostResponse::Invoked => Ok(()),
            ShellHostResponse::Error(msg) => Err(io::Error::other(msg)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected shell host response to InvokeContextMenu",
            )),
        }
    }

    /// Gracefully shuts down and reaps any active child host process.
    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(mut child) = guard.process.take()
        {
            let _ = child.exchange(&ShellHostRequest::Shutdown, Duration::from_millis(200));
            child.kill_and_reap();
        }
    }

    /// Sends a raw [`ShellHostRequest`] through the isolated host process or bounded STA thread.
    pub fn send_request(&self, req: ShellHostRequest) -> io::Result<ShellHostResponse> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("shell host client lock poisoned"))?;
        if let Some(until) = guard.circuit_open_until {
            if Instant::now() < until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "isolated shell host circuit breaker is open",
                ));
            }
            guard.circuit_open_until = None;
            guard.consecutive_failures = 0;
        }

        if let Some(exe) = &self.config.host_exe {
            let max_attempts = 2usize;
            let mut last_err = None;
            for attempt in 0..max_attempts {
                if guard.process.is_none() {
                    match ChildShellHost::spawn(exe) {
                        Ok(child) => {
                            guard.spawn_count = guard.spawn_count.saturating_add(1);
                            guard.process = Some(child);
                        }
                        Err(err) => {
                            self.record_failure(&mut guard, err.kind() == io::ErrorKind::TimedOut);
                            return Err(err);
                        }
                    }
                }
                let exchange_res = guard
                    .process
                    .as_mut()
                    .ok_or_else(|| io::Error::other("shell host child missing"))?
                    .exchange(&req, self.config.request_timeout);
                match exchange_res {
                    Ok(resp) => {
                        guard.consecutive_failures = 0;
                        return Ok(resp);
                    }
                    Err(err) => {
                        if let Some(dead) = guard.process.take() {
                            dead.kill_and_reap();
                        }
                        let timed_out = err.kind() == io::ErrorKind::TimedOut;
                        self.record_failure(&mut guard, timed_out);
                        last_err = Some(err);
                        if guard.circuit_open_until.is_some() || attempt + 1 >= max_attempts {
                            break;
                        }
                    }
                }
            }
            Err(last_err.unwrap_or_else(|| io::Error::other("isolated shell host request failed")))
        } else {
            let res = run_in_process_sta_with_timeout(req, self.config.request_timeout);
            match res {
                Ok(resp) => {
                    guard.consecutive_failures = 0;
                    Ok(resp)
                }
                Err(err) => {
                    self.record_failure(&mut guard, err.kind() == io::ErrorKind::TimedOut);
                    Err(err)
                }
            }
        }
    }

    fn record_failure(&self, guard: &mut ShellHostInner, timed_out: bool) {
        guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
        if timed_out {
            guard.timeout_count = guard.timeout_count.saturating_add(1);
        }
        if guard.consecutive_failures >= self.config.max_consecutive_failures.max(1) {
            guard.circuit_open_until = Some(Instant::now() + self.config.circuit_cooldown);
        }
    }
}

impl Drop for IsolatedShellHostClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_in_process_sta_with_timeout(
    req: ShellHostRequest,
    timeout: Duration,
) -> io::Result<ShellHostResponse> {
    let (tx, rx) = mpsc::channel();
    let handle = thread::Builder::new()
        .name("nanofiles-shell-host-sta".into())
        .spawn(move || {
            let _com = StaHostComGuard::init();
            let mut cache = None;
            let _ = tx.send(handle_shell_host_request_sta(req, &mut cache));
        })?;
    match rx.recv_timeout(timeout) {
        Ok(resp) => {
            let _ = handle.join();
            Ok(resp)
        }
        Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "in-process shell host STA probe timed out",
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = handle.join();
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "in-process shell host STA probe terminated unexpectedly",
            ))
        }
    }
}
