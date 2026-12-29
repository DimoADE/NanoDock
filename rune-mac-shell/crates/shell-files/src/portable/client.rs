//! Isolated MTP/WPD host client protected by Windows Job Objects, per-request timeouts,
//! and a consecutive-failure circuit breaker.

use std::io::{self, BufRead, BufReader, Write};
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};

use crate::fs_listing::{CompiledFilter, sort_entries};
use crate::model::{BrowseLocation, DirSnapshot, FileEntry, FilterSpec, PortableUri, SortSpec};

use super::wpd_host::{
    PortableDeviceInfo, PortableHostRequest, PortableHostResponse, PortableObjectInfo,
    decode_response_line, encode_request_line, handle_host_request, portable_objects_to_entries,
};

const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 6;
const DEFAULT_MAX_FAILURES: u32 = 3;
const DEFAULT_CIRCUIT_COOLDOWN_SECS: u64 = 15;

/// RAII wrapper around a Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
///
/// Closing or dropping this guard immediately terminates every process assigned to the job,
/// guaranteeing zero orphaned MTP host processes when NanoDock exits or times out.
pub struct JobObjectGuard {
    handle: HANDLE,
}

// SAFETY: Win32 Job Object handles are kernel handles safe to transfer across threads.
unsafe impl Send for JobObjectGuard {}

impl JobObjectGuard {
    /// Creates an anonymous Windows Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub fn new_kill_on_close() -> io::Result<Self> {
        // SAFETY: Creates an unnamed Job Object owned by this process.
        let handle = unsafe { CreateJobObjectW(None, None) }
            .map_err(|e| io::Error::other(format!("CreateJobObjectW failed: {e}")))?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `info` is a valid initialized `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
        let set_res = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(err) = set_res {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(io::Error::other(format!(
                "SetInformationJobObject(KILL_ON_JOB_CLOSE) failed: {err}"
            )));
        }
        Ok(Self { handle })
    }

    /// Assigns a spawned child process to this Job Object via its raw handle.
    pub fn assign_child(&self, child: &Child) -> io::Result<()> {
        let proc_handle = HANDLE(child.as_raw_handle());
        // SAFETY: `self.handle` is a valid Job Object and `proc_handle` belongs to `child`.
        unsafe { AssignProcessToJobObject(self.handle, proc_handle) }
            .map_err(|e| io::Error::other(format!("AssignProcessToJobObject failed: {e}")))
    }

    /// Immediately terminates every process inside this Job Object.
    pub fn terminate(&self) {
        // SAFETY: `self.handle` is a live Job Object handle.
        unsafe {
            let _ = TerminateJobObject(self.handle, 1);
        }
    }
}

impl Drop for JobObjectGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: Closes the Job Object handle once, automatically terminating bound children.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Configuration for [`PortableHostClient`].
#[derive(Debug, Clone)]
pub struct PortableHostConfig {
    /// Optional external helper executable invoked with `host_args` to run `run_portable_host_stdio`.
    /// When `None`, requests execute in a timeout-guarded in-process probe thread.
    pub host_exe: Option<PathBuf>,
    pub host_args: Vec<String>,
    pub request_timeout: Duration,
    pub max_consecutive_failures: u32,
    pub circuit_cooldown: Duration,
}

impl Default for PortableHostConfig {
    fn default() -> Self {
        Self {
            host_exe: None,
            host_args: Vec::new(),
            request_timeout: Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_SECS),
            max_consecutive_failures: DEFAULT_MAX_FAILURES,
            circuit_cooldown: Duration::from_secs(DEFAULT_CIRCUIT_COOLDOWN_SECS),
        }
    }
}

/// Diagnostic snapshot of the client's fault-isolation circuit breaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CircuitBreakerSnapshot {
    pub consecutive_failures: u32,
    pub is_open: bool,
}

struct ChildHostProcess {
    job: JobObjectGuard,
    child: Child,
    stdin: ChildStdin,
    response_rx: mpsc::Receiver<io::Result<String>>,
    reader_handle: Option<JoinHandle<()>>,
}

impl ChildHostProcess {
    fn spawn(exe: &Path, args: &[String]) -> io::Result<Self> {
        let job = JobObjectGuard::new_kill_on_close()?;
        let mut child = Command::new(exe)
            .args(args)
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
            .ok_or_else(|| io::Error::other("portable host stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("portable host stdout unavailable"))?;

        let (tx, rx) = mpsc::channel();
        let reader_handle = thread::Builder::new()
            .name("nanofiles-mtp-ipc-rx".into())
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
        request: &PortableHostRequest,
        timeout: Duration,
    ) -> io::Result<PortableHostResponse> {
        let frame = encode_request_line(request)?;
        self.stdin.write_all(frame.as_bytes())?;
        self.stdin.flush()?;
        match self.response_rx.recv_timeout(timeout) {
            Ok(Ok(line)) => decode_response_line(&line),
            Ok(Err(err)) => Err(err),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "portable device host timed out waiting for WPD driver",
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "portable device host exited unexpectedly",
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

struct HostClientInner {
    process: Option<ChildHostProcess>,
    consecutive_failures: u32,
    circuit_open_until: Option<Instant>,
}

/// Fault-isolated client for enumerating and reading Windows Portable Devices (MTP/PTP).
pub struct PortableHostClient {
    config: PortableHostConfig,
    inner: Mutex<HostClientInner>,
}

impl Default for PortableHostClient {
    fn default() -> Self {
        Self::new(PortableHostConfig::default())
    }
}

impl PortableHostClient {
    /// Creates a new [`PortableHostClient`] using `config`.
    #[must_use]
    pub fn new(config: PortableHostConfig) -> Self {
        Self {
            config,
            inner: Mutex::new(HostClientInner {
                process: None,
                consecutive_failures: 0,
                circuit_open_until: None,
            }),
        }
    }

    /// Returns the current circuit-breaker state.
    #[must_use]
    pub fn circuit_state(&self) -> CircuitBreakerSnapshot {
        let Ok(guard) = self.inner.lock() else {
            return CircuitBreakerSnapshot {
                consecutive_failures: self.config.max_consecutive_failures,
                is_open: true,
            };
        };
        let is_open = guard
            .circuit_open_until
            .is_some_and(|until| Instant::now() < until);
        CircuitBreakerSnapshot {
            consecutive_failures: guard.consecutive_failures,
            is_open,
        }
    }

    /// Manually resets the circuit breaker after a user reconnects a device.
    pub fn reset_circuit(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.consecutive_failures = 0;
            guard.circuit_open_until = None;
        }
    }

    /// Gracefully stops any running child host process.
    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(mut proc_host) = guard.process.take()
        {
            let _ = proc_host.exchange(
                &PortableHostRequest::Shutdown,
                Duration::from_millis(250),
            );
            proc_host.kill_and_reap();
        }
    }

    /// Lists all attached MTP/WPD devices.
    pub fn list_devices(&self) -> io::Result<Vec<PortableDeviceInfo>> {
        match self.send_request(PortableHostRequest::ListDevices)? {
            PortableHostResponse::Devices { devices } => Ok(devices),
            PortableHostResponse::Error { message } => Err(io::Error::other(message)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected portable host response to ListDevices",
            )),
        }
    }

    /// Lists direct child objects under `parent_object_id` on `device_id`.
    pub fn list_objects(
        &self,
        device_id: &str,
        parent_object_id: &str,
    ) -> io::Result<Vec<PortableObjectInfo>> {
        match self.send_request(PortableHostRequest::ListObjects {
            device_id: device_id.to_owned(),
            parent_object_id: parent_object_id.to_owned(),
        })? {
            PortableHostResponse::Objects { objects } => Ok(objects),
            PortableHostResponse::Error { message } => Err(io::Error::other(message)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected portable host response to ListObjects",
            )),
        }
    }

    /// Lists a [`PortableUri`] directory into a filtered and sorted [`DirSnapshot`].
    pub fn list_snapshot(
        &self,
        uri: &PortableUri,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
    ) -> io::Result<DirSnapshot> {
        let objects = self.list_objects(&uri.device_id, &uri.object_id)?;
        let raw_entries = portable_objects_to_entries(uri, &objects);
        let compiled = CompiledFilter::new(filter);
        let mut entries: Vec<FileEntry> = raw_entries
            .into_iter()
            .filter(|entry| compiled.matches_entry(entry))
            .collect();
        sort_entries(&mut entries, sort);

        let total_size_bytes = entries.iter().filter_map(|e| e.size_bytes).sum();
        let total_count = entries.len();
        Ok(DirSnapshot {
            generation,
            location: BrowseLocation::Portable(uri.clone()),
            entries,
            total_count,
            total_size_bytes,
            is_network_path: false,
            truncated: false,
            is_partial: false,
            is_similar_fallback: false,
        })
    }

    /// Streams an object from an MTP device into a local destination file.
    pub fn read_object_to_file(
        &self,
        device_id: &str,
        object_id: &str,
        dest_path: &Path,
        max_bytes: Option<u64>,
    ) -> io::Result<u64> {
        match self.send_request(PortableHostRequest::ReadObjectToFile {
            device_id: device_id.to_owned(),
            object_id: object_id.to_owned(),
            dest_path: dest_path.to_path_buf(),
            max_bytes,
        })? {
            PortableHostResponse::ReadComplete { bytes_written } => Ok(bytes_written),
            PortableHostResponse::Error { message } => Err(io::Error::other(message)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected portable host response to ReadObjectToFile",
            )),
        }
    }

    /// Sends a raw [`PortableHostRequest`] through the isolated host (or bounded in-process probe).
    pub fn send_request(&self, req: PortableHostRequest) -> io::Result<PortableHostResponse> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("portable client lock poisoned"))?;
        if let Some(until) = guard.circuit_open_until {
            if Instant::now() < until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "portable device host circuit breaker is open after repeated timeouts",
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
                    guard.process = Some(ChildHostProcess::spawn(exe, &self.config.host_args)?);
                }
                let exchange_res = guard
                    .process
                    .as_mut()
                    .ok_or_else(|| io::Error::other("portable host missing"))?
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
                        self.record_failure(&mut guard);
                        last_err = Some(err);
                        if guard.circuit_open_until.is_some() || attempt + 1 >= max_attempts {
                            break;
                        }
                    }
                }
            }
            Err(last_err.unwrap_or_else(|| io::Error::other("portable host request failed")))
        } else {
            let timeout = self.config.request_timeout;
            let res = run_in_process_with_timeout(req, timeout);
            match res {
                Ok(resp) => {
                    guard.consecutive_failures = 0;
                    Ok(resp)
                }
                Err(err) => {
                    self.record_failure(&mut guard);
                    Err(err)
                }
            }
        }
    }

    fn record_failure(&self, guard: &mut HostClientInner) {
        guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
        if guard.consecutive_failures >= self.config.max_consecutive_failures.max(1) {
            guard.circuit_open_until = Some(Instant::now() + self.config.circuit_cooldown);
        }
    }
}

impl Drop for PortableHostClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_in_process_with_timeout(
    req: PortableHostRequest,
    timeout: Duration,
) -> io::Result<PortableHostResponse> {
    let (tx, rx) = mpsc::channel();
    let handle = thread::Builder::new()
        .name("nanofiles-wpd-probe".into())
        .spawn(move || {
            let _ = tx.send(handle_host_request(req));
        })?;
    match rx.recv_timeout(timeout) {
        Ok(resp) => {
            let _ = handle.join();
            Ok(resp)
        }
        Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "in-process WPD probe timed out",
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = handle.join();
            Err(io::Error::other("in-process WPD probe terminated unexpectedly"))
        }
    }
}
