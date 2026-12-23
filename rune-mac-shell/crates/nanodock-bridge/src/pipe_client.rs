//! Zero-`tokio` Win32 Named Pipe client with bounded connect & read deadlines so
//! `nanodock-bridge` never hangs an agent or terminal prompt when NanoDock is closed or busy.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use shell_island_core::{
    BRIDGE_PROTOCOL_VERSION, BridgeFrame, BridgeRequest, BridgeResponse, default_bridge_pipe_name,
};
use windows::Win32::Foundation::ERROR_PIPE_BUSY;
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::core::PCWSTR;

const CONNECT_RETRY_BUDGET: Duration = Duration::from_millis(600);

/// Sends one [`BridgeRequest`] to NanoDock's per-user Named Pipe and waits up to `timeout`
/// for the single-line JSON [`BridgeResponse`]. Returns `None` on any transport error or timeout.
pub fn send_request(request: BridgeRequest, timeout: Duration) -> Option<BridgeResponse> {
    let pipe_name = default_bridge_pipe_name();
    let frame = BridgeFrame {
        version: BRIDGE_PROTOCOL_VERSION,
        request,
    };
    let mut line = serde_json::to_string(&frame).ok()?;
    line.push('\n');

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = exchange_once(&pipe_name, &line);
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
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                if Instant::now() >= deadline {
                    return None;
                }
                let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 150) };
            }
            Err(_) => return None,
        }
    }
}

fn exchange_once(pipe_name: &str, payload_line: &str) -> Option<BridgeResponse> {
    let mut file = open_pipe_with_retry(pipe_name)?;
    file.write_all(payload_line.as_bytes()).ok()?;
    file.flush().ok()?;

    let mut reader = BufReader::new(file);
    let mut resp_line = String::new();
    let n = reader.read_line(&mut resp_line).ok()?;
    if n == 0 {
        return None;
    }
    serde_json::from_str::<BridgeResponse>(resp_line.trim()).ok()
}
