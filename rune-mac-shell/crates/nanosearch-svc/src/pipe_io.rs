//! Overlapped Named Pipe I/O helpers and thread-safe [`PipeWriter`] for `nanosearch-svc`.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use shell_search::ipc::{
    ClientFrame, MAX_FRAME_BYTES, ServerFrame, decode_client_body, encode_server_frame,
};
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_CONNECTED, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::ConnectNamedPipe;
use windows::Win32::System::Threading::WaitForMultipleObjects;

use crate::security::{OwnedHandle, create_manual_reset_event, reset_event};

/// Poll interval used when checking a raw `AtomicBool` stop flag alongside `stop_event`.
pub const DEFAULT_IO_POLL_MS: u32 = 25;

/// Result of waiting for a client connection on a Named Pipe server instance.
pub enum AcceptOutcome {
    Connected,
    Stopped,
}

/// Thread-safe serialized frame writer bound to a single connected client pipe.
pub struct PipeWriter {
    pipe: Arc<OwnedHandle>,
    write_event: Mutex<OwnedHandle>,
}

impl PipeWriter {
    /// Creates a writer bound to `pipe` with its own dedicated manual-reset write event.
    pub fn new(pipe: Arc<OwnedHandle>) -> io::Result<Self> {
        Ok(Self {
            pipe,
            write_event: Mutex::new(create_manual_reset_event()?),
        })
    }

    /// Encodes and writes a complete [`ServerFrame`] to the client pipe.
    pub fn send_frame(&self, frame: &ServerFrame) -> io::Result<()> {
        let encoded = encode_server_frame(frame)?;
        let event = self.write_event.lock().unwrap_or_else(|e| e.into_inner());
        let mut slice = encoded.as_slice();
        while !slice.is_empty() {
            let chunk_len = slice.len().min(u32::MAX as usize);
            let n = write_overlapped(self.pipe.raw(), event.raw(), &slice[..chunk_len])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "pipe write returned 0 bytes",
                ));
            }
            slice = &slice[n..];
        }
        Ok(())
    }
}

/// Waits for a client to connect to `pipe`, waking immediately on `stop_event` or `stop`.
pub fn accept_client(
    pipe: HANDLE,
    connect_event: HANDLE,
    stop_event: HANDLE,
    stop: &AtomicBool,
    poll_ms: u32,
) -> io::Result<AcceptOutcome> {
    reset_event(connect_event)?;
    let mut overlapped = OVERLAPPED {
        hEvent: connect_event,
        ..Default::default()
    };
    // SAFETY: `pipe` and `connect_event` are valid; `overlapped` outlives the connect call.
    match unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) } {
        Ok(()) => Ok(AcceptOutcome::Connected),
        Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(AcceptOutcome::Connected),
        Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
            wait_connect_or_stop(pipe, &mut overlapped, stop_event, stop, poll_ms)
        }
        Err(err) => Err(io::Error::from_raw_os_error(err.code().0)),
    }
}

fn wait_connect_or_stop(
    pipe: HANDLE,
    overlapped: &mut OVERLAPPED,
    stop_event: HANDLE,
    stop: &AtomicBool,
    poll_ms: u32,
) -> io::Result<AcceptOutcome> {
    let handles = [overlapped.hEvent, stop_event];
    loop {
        if stop.load(Ordering::Acquire) {
            cancel_and_drain(pipe, overlapped);
            return Ok(AcceptOutcome::Stopped);
        }
        // SAFETY: Both event handles remain valid for the duration of the wait.
        let rc = unsafe { WaitForMultipleObjects(&handles, false, poll_ms) };
        if rc == WAIT_OBJECT_0 {
            let mut transferred = 0u32;
            // SAFETY: Connect event signaled; collecting result.
            unsafe { GetOverlappedResult(pipe, overlapped, &mut transferred, false) }
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            return Ok(AcceptOutcome::Connected);
        }
        if rc.0 == WAIT_OBJECT_0.0 + 1 {
            cancel_and_drain(pipe, overlapped);
            return Ok(AcceptOutcome::Stopped);
        }
        if rc != WAIT_TIMEOUT {
            cancel_and_drain(pipe, overlapped);
            return Err(io::Error::last_os_error());
        }
    }
}

/// Reads a single length-prefixed [`ClientFrame`] from `pipe` using cancellable overlapped I/O.
pub fn read_client_frame_overlapped(
    pipe: HANDLE,
    read_event: HANDLE,
    stop_event: HANDLE,
    stop: &AtomicBool,
) -> io::Result<ClientFrame> {
    let mut len_buf = [0u8; 4];
    read_exact_overlapped(pipe, read_event, stop_event, stop, &mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid client frame length {len}"),
        ));
    }
    let mut body = vec![0u8; len];
    read_exact_overlapped(pipe, read_event, stop_event, stop, &mut body)?;
    decode_client_body(&body)
}

fn read_exact_overlapped(
    pipe: HANDLE,
    read_event: HANDLE,
    stop_event: HANDLE,
    stop: &AtomicBool,
    mut buf: &mut [u8],
) -> io::Result<()> {
    while !buf.is_empty() {
        let n = read_chunk_overlapped(pipe, read_event, stop_event, stop, buf)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "client EOF"));
        }
        buf = &mut buf[n..];
    }
    Ok(())
}

fn read_chunk_overlapped(
    pipe: HANDLE,
    read_event: HANDLE,
    stop_event: HANDLE,
    stop: &AtomicBool,
    buf: &mut [u8],
) -> io::Result<usize> {
    reset_event(read_event)?;
    let mut overlapped = OVERLAPPED {
        hEvent: read_event,
        ..Default::default()
    };
    let mut read = 0u32;
    // SAFETY: `pipe` and `read_event` are valid; `cancel_and_drain` guarantees `buf` outlives I/O.
    match unsafe { ReadFile(pipe, Some(buf), Some(&mut read), Some(&mut overlapped)) } {
        Ok(()) => Ok(read as usize),
        Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
            wait_read_or_stop(pipe, &mut overlapped, stop_event, stop)
        }
        Err(err) => Err(map_pipe_err(err)),
    }
}

fn wait_read_or_stop(
    pipe: HANDLE,
    overlapped: &mut OVERLAPPED,
    stop_event: HANDLE,
    stop: &AtomicBool,
) -> io::Result<usize> {
    let handles = [overlapped.hEvent, stop_event];
    loop {
        if stop.load(Ordering::Acquire) {
            cancel_and_drain(pipe, overlapped);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "server stopping"));
        }
        // SAFETY: Event handles remain valid for the duration of this wait.
        let rc = unsafe { WaitForMultipleObjects(&handles, false, DEFAULT_IO_POLL_MS) };
        if rc == WAIT_OBJECT_0 {
            let mut transferred = 0u32;
            // SAFETY: Read event signaled; collecting result.
            unsafe { GetOverlappedResult(pipe, overlapped, &mut transferred, false) }
                .map_err(map_pipe_err)?;
            return Ok(transferred as usize);
        }
        if rc.0 == WAIT_OBJECT_0.0 + 1 {
            cancel_and_drain(pipe, overlapped);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "server stopping"));
        }
        if rc != WAIT_TIMEOUT {
            cancel_and_drain(pipe, overlapped);
            return Err(io::Error::last_os_error());
        }
    }
}

fn write_overlapped(pipe: HANDLE, write_event: HANDLE, chunk: &[u8]) -> io::Result<usize> {
    reset_event(write_event)?;
    let mut overlapped = OVERLAPPED {
        hEvent: write_event,
        ..Default::default()
    };
    let mut written = 0u32;
    // SAFETY: `pipe` and `write_event` are valid and `overlapped` outlives the call.
    match unsafe { WriteFile(pipe, Some(chunk), Some(&mut written), Some(&mut overlapped)) } {
        Ok(()) => Ok(written as usize),
        Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
            let mut transferred = 0u32;
            // SAFETY: Blocking wait for overlapped write completion before returning.
            unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, true) }
                .map_err(map_pipe_err)?;
            Ok(transferred as usize)
        }
        Err(err) => Err(map_pipe_err(err)),
    }
}

fn cancel_and_drain(pipe: HANDLE, overlapped: &mut OVERLAPPED) {
    // SAFETY: Blocks until kernel completes/aborts the overlapped I/O so caller buffers are safe.
    let _ = unsafe { CancelIoEx(pipe, Some(overlapped as *const OVERLAPPED)) };
    let mut ignored = 0u32;
    let _ = unsafe { GetOverlappedResult(pipe, overlapped, &mut ignored, true) };
}

fn map_pipe_err(err: windows::core::Error) -> io::Error {
    if err.code() == ERROR_BROKEN_PIPE.to_hresult() {
        io::Error::new(io::ErrorKind::BrokenPipe, "client pipe disconnected")
    } else if err.code() == ERROR_OPERATION_ABORTED.to_hresult() {
        io::Error::new(io::ErrorKind::Interrupted, "pipe I/O aborted")
    } else {
        io::Error::from_raw_os_error(err.code().0)
    }
}
