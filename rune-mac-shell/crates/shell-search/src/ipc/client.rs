//! Local Named Pipe client (`IpcClient`) for communicating with `nanosearch-svc`.
//!
//! Uses `FILE_FLAG_OVERLAPPED` with RAII handle & event wrappers so reads support
//! deterministic timeouts and clean `CancelIoEx` cancellation without leaking handles.

use std::io;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

use super::protocol::{
    ClientFrame, IpcVolumeInfo, MAX_FRAME_BYTES, PIPE_NAME, PROTOCOL_VERSION, PackedMftRecord,
    ServerFrame, decode_server_body, encode_client_frame,
};
use crate::usn::types::Usn;

/// Default connection timeout (milliseconds) when connecting to [`PIPE_NAME`].
pub const DEFAULT_CONNECT_TIMEOUT_MS: u32 = 2_000;

/// RAII wrapper around a Win32 `HANDLE` that closes it on drop.
struct OwnedHandle(HANDLE);

// SAFETY: Win32 file/pipe/event handles are process-global kernel objects safe to move across threads.
unsafe impl Send for OwnedHandle {}

impl OwnedHandle {
    fn new(handle: HANDLE) -> io::Result<Self> {
        if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    #[inline]
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: Handle is owned exclusively by this wrapper and closed once on drop.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Client connected to the local NanoSearch Named Pipe service.
pub struct IpcClient {
    pipe: OwnedHandle,
    io_event: OwnedHandle,
}

impl IpcClient {
    /// Connects to the default production pipe [`PIPE_NAME`] using [`DEFAULT_CONNECT_TIMEOUT_MS`].
    pub fn connect_default() -> io::Result<Self> {
        Self::connect(PIPE_NAME, DEFAULT_CONNECT_TIMEOUT_MS)
    }

    /// Connects to a Named Pipe by name (e.g. custom pipe name for loopback testing),
    /// waiting up to `timeout_ms` when all server pipe instances are busy.
    pub fn connect(pipe_name: &str, timeout_ms: u32) -> io::Result<Self> {
        let wide = encode_wide(pipe_name);
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        let pipe = open_pipe_with_retry(&wide, deadline)?;
        let io_event = create_manual_reset_event()?;
        Ok(Self { pipe, io_event })
    }

    /// Performs the `Hello` / `HelloAck` protocol handshake and returns the service PID.
    pub fn handshake(&mut self) -> io::Result<u32> {
        self.send(&ClientFrame::Hello {
            version: PROTOCOL_VERSION,
        })?;
        match self.recv()? {
            ServerFrame::HelloAck {
                version,
                service_pid,
            } => {
                if version != PROTOCOL_VERSION {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "incompatible IPC protocol version {version} (expected {PROTOCOL_VERSION})"
                        ),
                    ));
                }
                Ok(service_pid)
            }
            ServerFrame::Error { code, message } => Err(server_error(code, &message)),
            other => Err(unexpected_frame("HelloAck", &other)),
        }
    }

    /// Encodes and writes a single [`ClientFrame`] to the Named Pipe.
    pub fn send(&mut self, frame: &ClientFrame) -> io::Result<()> {
        let bytes = encode_client_frame(frame)?;
        self.write_all(&bytes)
    }

    /// Reads and decodes the next [`ServerFrame`] from the Named Pipe (blocking until data arrives).
    pub fn recv(&mut self) -> io::Result<ServerFrame> {
        self.recv_inner(None)
    }

    /// Reads and decodes the next [`ServerFrame`], returning `ErrorKind::TimedOut` if no
    /// frame header arrives within `timeout_ms`.
    pub fn recv_timeout(&mut self, timeout_ms: u32) -> io::Result<ServerFrame> {
        self.recv_inner(Some(timeout_ms))
    }

    /// Requests the list of eligible local volumes from the service.
    pub fn list_volumes(&mut self, include_removable: bool) -> io::Result<Vec<IpcVolumeInfo>> {
        self.send(&ClientFrame::ListVolumes { include_removable })?;
        match self.recv()? {
            ServerFrame::VolumeList(vols) => Ok(vols),
            ServerFrame::Error { code, message } => Err(server_error(code, &message)),
            other => Err(unexpected_frame("VolumeList", &other)),
        }
    }

    /// Requests a full MFT stream for `volume_guid`, invoking `on_chunk` for each received
    /// [`ServerFrame::MftChunk`] and returning `(journal_id, next_usn)` upon [`ServerFrame::MftDone`].
    pub fn request_mft<F>(&mut self, volume_guid: &str, mut on_chunk: F) -> io::Result<(u64, Usn)>
    where
        F: FnMut(Vec<PackedMftRecord>),
    {
        self.send(&ClientFrame::EnumMft {
            volume_guid: volume_guid.to_string(),
        })?;
        loop {
            match self.recv()? {
                ServerFrame::MftChunk { records, .. } => on_chunk(records),
                ServerFrame::MftDone {
                    journal_id,
                    next_usn,
                    ..
                } => return Ok((journal_id, next_usn)),
                ServerFrame::VolumeRemoved { volume_guid } => {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        format!("volume removed during MFT enum: {volume_guid}"),
                    ));
                }
                ServerFrame::JournalInvalidated {
                    volume_guid,
                    reason,
                } => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("journal invalidated for {volume_guid}: {reason}"),
                    ));
                }
                ServerFrame::Error { code, message } => return Err(server_error(code, &message)),
                other => return Err(unexpected_frame("MftChunk/MftDone", &other)),
            }
        }
    }

    /// Subscribes to live USN Journal delta batches for `volume_guid` starting at `start_usn`.
    pub fn subscribe_usn(
        &mut self,
        volume_guid: &str,
        journal_id: u64,
        start_usn: Usn,
    ) -> io::Result<()> {
        self.send(&ClientFrame::SubscribeUsn {
            volume_guid: volume_guid.to_string(),
            journal_id,
            start_usn,
        })
    }

    /// Cancels an active USN Journal subscription for `volume_guid`.
    pub fn unsubscribe(&mut self, volume_guid: &str) -> io::Result<()> {
        self.send(&ClientFrame::Unsubscribe {
            volume_guid: volume_guid.to_string(),
        })
    }

    fn recv_inner(&mut self, timeout_ms: Option<u32>) -> io::Result<ServerFrame> {
        let mut len_buf = [0u8; 4];
        self.read_exact(&mut len_buf, timeout_ms)?;
        let len = u32::from_le_bytes(len_buf) as usize;
        if len == 0 || len > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid IPC frame length {len}"),
            ));
        }
        let mut body = vec![0u8; len];
        self.read_exact(&mut body, timeout_ms)?;
        decode_server_body(&body)
    }

    fn write_all(&mut self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let chunk_len = buf.len().min(u32::MAX as usize);
            let written = self.write_chunk(&buf[..chunk_len])?;
            if written == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "zero bytes written to Named Pipe",
                ));
            }
            buf = &buf[written..];
        }
        Ok(())
    }

    fn write_chunk(&mut self, chunk: &[u8]) -> io::Result<usize> {
        reset_event(self.io_event.raw())?;
        let mut overlapped = OVERLAPPED {
            hEvent: self.io_event.raw(),
            ..Default::default()
        };
        let mut written = 0u32;
        // SAFETY: `self.pipe` and `self.io_event` are valid handles; `overlapped` outlives the I/O.
        let res = unsafe { WriteFile(self.pipe.raw(), Some(chunk), Some(&mut written), Some(&mut overlapped)) };
        match res {
            Ok(()) => Ok(written as usize),
            Err(err) => {
                if err.code() != ERROR_IO_PENDING.to_hresult() {
                    return Err(map_pipe_error(err));
                }
                wait_overlapped(self.pipe.raw(), &mut overlapped, None)
            }
        }
    }

    fn read_exact(&mut self, mut buf: &mut [u8], timeout_ms: Option<u32>) -> io::Result<()> {
        while !buf.is_empty() {
            let n = self.read_chunk(buf, timeout_ms)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Named Pipe closed before frame completed",
                ));
            }
            buf = &mut buf[n..];
        }
        Ok(())
    }

    fn read_chunk(&mut self, buf: &mut [u8], timeout_ms: Option<u32>) -> io::Result<usize> {
        reset_event(self.io_event.raw())?;
        let mut overlapped = OVERLAPPED {
            hEvent: self.io_event.raw(),
            ..Default::default()
        };
        let mut read = 0u32;
        // SAFETY: `self.pipe` and `self.io_event` are valid; if timeout fires, `wait_overlapped`
        // cancels and awaits completion before `buf` and `overlapped` leave scope.
        let res = unsafe { ReadFile(self.pipe.raw(), Some(buf), Some(&mut read), Some(&mut overlapped)) };
        match res {
            Ok(()) => Ok(read as usize),
            Err(err) => {
                if err.code() != ERROR_IO_PENDING.to_hresult() {
                    return Err(map_pipe_error(err));
                }
                wait_overlapped(self.pipe.raw(), &mut overlapped, timeout_ms)
            }
        }
    }
}

fn open_pipe_with_retry(wide_name: &[u16], deadline: Instant) -> io::Result<OwnedHandle> {
    let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
    loop {
        // SAFETY: `wide_name` is NUL-terminated UTF-16.
        let opened = unsafe {
            CreateFileW(
                PCWSTR(wide_name.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                flags,
                None,
            )
        };
        match opened {
            Ok(handle) => return OwnedHandle::new(handle),
            Err(err) => {
                let win32 = unsafe { GetLastError() };
                if win32 != ERROR_PIPE_BUSY {
                    return Err(io::Error::from_raw_os_error(err.code().0));
                }
                let now = Instant::now();
                if now >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "timed out waiting for busy Named Pipe",
                    ));
                }
                let rem_ms = deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(1, u128::from(u32::MAX)) as u32;
                // SAFETY: `wide_name` is NUL-terminated UTF-16.
                let waited = unsafe { WaitNamedPipeW(PCWSTR(wide_name.as_ptr()), rem_ms) };
                if !waited.as_bool() {
                    let wait_err = io::Error::last_os_error();
                    if Instant::now() >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            format!("WaitNamedPipeW timed out: {wait_err}"),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}

fn create_manual_reset_event() -> io::Result<OwnedHandle> {
    // SAFETY: Creates an unnamed manual-reset Win32 event owned by the returned RAII handle.
    let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
    OwnedHandle::new(handle)
}

fn reset_event(event: HANDLE) -> io::Result<()> {
    // SAFETY: `event` is a valid event handle owned by `IpcClient`.
    unsafe { ResetEvent(event) }.map_err(|e| io::Error::from_raw_os_error(e.code().0))
}

fn wait_overlapped(
    pipe: HANDLE,
    overlapped: &mut OVERLAPPED,
    timeout_ms: Option<u32>,
) -> io::Result<usize> {
    let wait_ms = timeout_ms.unwrap_or(INFINITE);
    // SAFETY: `overlapped.hEvent` is a valid manual-reset event.
    let wait_rc = unsafe { WaitForSingleObject(overlapped.hEvent, wait_ms) };
    if wait_rc == WAIT_TIMEOUT {
        // Cancel pending I/O and block until kernel releases `overlapped` & caller buffer.
        // SAFETY: Both `pipe` and `overlapped` remain alive until `GetOverlappedResult` returns.
        let _ = unsafe { CancelIoEx(pipe, Some(overlapped as *const OVERLAPPED)) };
        let mut ignored = 0u32;
        let _ = unsafe { GetOverlappedResult(pipe, overlapped, &mut ignored, true) };
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Named Pipe I/O timed out",
        ));
    }
    if wait_rc != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    let mut transferred = 0u32;
    // SAFETY: Event signaled; retrieving final I/O result.
    unsafe { GetOverlappedResult(pipe, overlapped, &mut transferred, true) }
        .map_err(map_pipe_error)?;
    Ok(transferred as usize)
}

fn map_pipe_error(err: windows::core::Error) -> io::Error {
    if err.code() == ERROR_BROKEN_PIPE.to_hresult() {
        io::Error::new(io::ErrorKind::BrokenPipe, "Named Pipe disconnected")
    } else if err.code() == ERROR_OPERATION_ABORTED.to_hresult() {
        io::Error::new(io::ErrorKind::Interrupted, "Named Pipe I/O cancelled")
    } else {
        io::Error::from_raw_os_error(err.code().0)
    }
}

fn server_error(code: u32, message: &str) -> io::Error {
    io::Error::other(format!("nanosearch-svc error ({code}): {message}"))
}

fn unexpected_frame(expected: &str, got: &ServerFrame) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("unexpected IPC frame: expected {expected}, got {got:?}"),
    )
}

fn encode_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
