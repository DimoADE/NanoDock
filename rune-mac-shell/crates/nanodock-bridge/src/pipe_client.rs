//! Zero-`tokio` Win32 Named Pipe client with bounded connect & read deadlines so
//! `nanodock-bridge` never hangs an agent or terminal prompt when NanoDock is closed or busy.

use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use shell_island_core::{
    BRIDGE_PROTOCOL_VERSION, BridgeFrame, BridgeRequest, BridgeResponse, default_bridge_pipe_name,
};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::core::PCWSTR;

const CONNECT_RETRY_BUDGET: Duration = Duration::from_millis(600);

/// Classification of Named Pipe open errors used to decide retry vs immediate fail-fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PipeOpenErrorKind {
    Busy,
    NotFound,
    AccessDenied,
    Other,
}

pub(crate) fn classify_pipe_error(err: &io::Error) -> PipeOpenErrorKind {
    if let Some(code) = err.raw_os_error() {
        if code == ERROR_PIPE_BUSY.0 as i32 {
            return PipeOpenErrorKind::Busy;
        }
        if code == ERROR_FILE_NOT_FOUND.0 as i32 {
            return PipeOpenErrorKind::NotFound;
        }
        if code == ERROR_ACCESS_DENIED.0 as i32 {
            return PipeOpenErrorKind::AccessDenied;
        }
    }
    match err.kind() {
        io::ErrorKind::NotFound => PipeOpenErrorKind::NotFound,
        io::ErrorKind::PermissionDenied => PipeOpenErrorKind::AccessDenied,
        _ => PipeOpenErrorKind::Other,
    }
}

/// Encodes a [`BridgeRequest`] into a versioned single-line JSON wire frame ending in `\n`.
pub(crate) fn encode_request_frame(request: BridgeRequest) -> Option<String> {
    let frame = BridgeFrame {
        version: BRIDGE_PROTOCOL_VERSION,
        request,
    };
    let mut line = serde_json::to_string(&frame).ok()?;
    line.push('\n');
    Some(line)
}

/// Parses a single wire-response line into a [`BridgeResponse`].
pub(crate) fn decode_response_line(line: &str) -> Option<BridgeResponse> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<BridgeResponse>(trimmed).ok()
}

/// Sends one [`BridgeRequest`] to NanoDock's per-user Named Pipe and waits up to `timeout`
/// for the single-line JSON [`BridgeResponse`]. Returns `None` on any transport error or timeout.
pub fn send_request(request: BridgeRequest, timeout: Duration) -> Option<BridgeResponse> {
    let pipe_name = default_bridge_pipe_name();
    send_request_to_pipe(&pipe_name, request, timeout)
}

pub(crate) fn send_request_to_pipe(
    pipe_name: &str,
    request: BridgeRequest,
    timeout: Duration,
) -> Option<BridgeResponse> {
    let line = encode_request_frame(request)?;
    let target = pipe_name.to_owned();

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = exchange_once(&target, &line);
        let _ = tx.send(res);
    });
    rx.recv_timeout(timeout).ok().flatten()
}

fn open_pipe_with_retry(pipe_name: &str) -> Option<std::fs::File> {
    let deadline = Instant::now() + CONNECT_RETRY_BUDGET;
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    loop {
        match OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(0)
            .open(pipe_name)
        {
            Ok(file) => return Some(file),
            Err(err) if classify_pipe_error(&err) == PipeOpenErrorKind::Busy => {
                if Instant::now() >= deadline {
                    return None;
                }
                let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 150) };
            }
            Err(_) => return None,
        }
    }
}

pub(crate) fn exchange_over_stream<S: Read + Write>(
    stream: &mut S,
    payload_line: &str,
) -> Option<BridgeResponse> {
    stream.write_all(payload_line.as_bytes()).ok()?;
    stream.flush().ok()?;

    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    let n = reader.read_line(&mut resp_line).ok()?;
    if n == 0 {
        return None;
    }
    decode_response_line(&resp_line)
}

fn exchange_once(pipe_name: &str, payload_line: &str) -> Option<BridgeResponse> {
    let mut file = open_pipe_with_retry(pipe_name)?;
    exchange_over_stream(&mut file, payload_line)
}
