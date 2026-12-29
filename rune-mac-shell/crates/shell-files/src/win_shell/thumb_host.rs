//! Process-isolated Windows Shell thumbnail extension host (`QL-P2-04`).
//!
//! Runs `IShellItemImageFactory::GetImage` inside a Job-Object-bound STA child process
//! (`--files-thumb-host`) communicating over JSON-Line stdio so third-party thumbnail handlers
//! (PSD, AI, HEIC, RAW, MKV, Blender, Office, 3D models) never crash or wedge NanoFiles and
//! never hydrate online-only cloud placeholders.

use std::io::{self, BufRead, BufReader, Write};
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_RESIZETOFIT,
    SIIGBF_THUMBNAILONLY,
};
use windows::core::HSTRING;

use crate::model::extract_lowercase_ext;
use crate::model::path_ext::strip_extended_prefix;
use crate::portable::JobObjectGuard;

use super::cloud::is_online_only_path;

/// CLI flag used to launch NanoDock in headless isolated Shell thumbnail host mode.
pub const FILES_THUMB_HOST_FLAG: &str = "--files-thumb-host";

/// Maximum thumbnail edge requested from Windows Shell thumbnail providers.
pub const MAX_SHELL_THUMB_EDGE: u32 = 1024;

const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 2;
const DEFAULT_MAX_FAILURES: u32 = 3;
const DEFAULT_CIRCUIT_COOLDOWN_SECS: u64 = 20;

const SHELL_THUMB_FALLBACK_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "flv", "ts", "psd", "ai", "eps", "pdf",
    "svg", "heic", "heif", "avif", "raw", "cr2", "cr3", "nef", "arw", "dng", "blend", "epub",
    "stl", "obj", "fbx", "indd", "docx", "xlsx", "pptx",
];

/// Returns `true` when `path` has a long-tail media, design, RAW, 3D, or document extension
/// where Windows Shell thumbnail handlers provide rich system thumbnails (`QL-P2-04`).
#[must_use]
pub fn is_shell_thumbnail_fallback_extension(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let ext = extract_lowercase_ext(name);
    !ext.is_empty() && SHELL_THUMB_FALLBACK_EXTENSIONS.contains(&ext.as_str())
}

/// JSON-Line request sent to the isolated Windows Shell thumbnail host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ThumbHostRequest {
    Ping,
    ExtractThumbnail { path: PathBuf, target_px: u32 },
    Shutdown,
}

/// JSON-Line response returned by the isolated Windows Shell thumbnail host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "payload", rename_all = "snake_case")]
pub enum ThumbHostResponse {
    Pong,
    Thumbnail { width: u32, height: u32, rgba_b64: String },
    Unavailable,
    Error(String),
}

/// Decoded straight-alpha RGBA8 thumbnail returned by [`IsolatedThumbHostClient::extract_thumbnail`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedShellThumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Serializes a [`ThumbHostRequest`] into a single newline-delimited JSON frame.
pub fn encode_thumb_host_request(req: &ThumbHostRequest) -> io::Result<String> {
    let mut line = serde_json::to_string(req).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("encode thumb request: {e}"))
    })?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line [`ThumbHostRequest`] frame.
pub fn decode_thumb_host_request(line: &str) -> io::Result<ThumbHostRequest> {
    serde_json::from_str(line.trim()).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("invalid thumb request frame: {e}"))
    })
}

/// Serializes a [`ThumbHostResponse`] into a single newline-delimited JSON frame.
pub fn encode_thumb_host_response(resp: &ThumbHostResponse) -> io::Result<String> {
    let mut line = serde_json::to_string(resp).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("encode thumb response: {e}"))
    })?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line [`ThumbHostResponse`] frame.
pub fn decode_thumb_host_response(line: &str) -> io::Result<ThumbHostResponse> {
    serde_json::from_str(line.trim()).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("invalid thumb response frame: {e}"))
    })
}

struct StaThumbComGuard(bool);

impl StaThumbComGuard {
    fn init() -> Self {
        // SAFETY: Called once at entry of the STA thumbnail worker thread/process.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for StaThumbComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

struct OwnedHBitmapGuard(HBITMAP);

impl Drop for OwnedHBitmapGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: `self.0` was returned by `IShellItemImageFactory::GetImage`.
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0.0));
            }
        }
    }
}

struct ScreenDcGuard(HDC);

impl ScreenDcGuard {
    fn acquire() -> io::Result<Self> {
        // SAFETY: Acquires a screen DC for `GetDIBits`; released in `Drop`.
        let dc = unsafe { GetDC(Some(HWND::default())) };
        if dc.is_invalid() {
            return Err(io::Error::other("GetDC(NULL) failed"));
        }
        Ok(Self(dc))
    }
}

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Releases the screen DC acquired by `GetDC(NULL)`.
            unsafe {
                let _ = ReleaseDC(Some(HWND::default()), self.0);
            }
        }
    }
}

/// CLI entrypoint for `--files-thumb-host`.
pub fn dispatch_files_thumb_host_cli(args: &[String]) -> Option<i32> {
    if !args.iter().any(|arg| arg == FILES_THUMB_HOST_FLAG) {
        return None;
    }
    let _com = StaThumbComGuard::init();
    let stdin = io::stdin();
    let stdout = io::stdout();
    Some(if run_thumb_host_loop(stdin.lock(), stdout.lock()).is_ok() { 0 } else { 1 })
}

/// Processes JSON-Line [`ThumbHostRequest`] frames from `reader` and writes [`ThumbHostResponse`]
/// frames to `writer` until EOF or [`ThumbHostRequest::Shutdown`].
pub fn run_thumb_host_loop<R: BufRead, W: Write>(mut reader: R, mut writer: W) -> io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let (resp, should_exit) = match decode_thumb_host_request(&line) {
            Ok(ThumbHostRequest::Shutdown) => (ThumbHostResponse::Pong, true),
            Ok(req) => (handle_thumb_host_request_sta(req), false),
            Err(err) => (ThumbHostResponse::Error(err.to_string()), false),
        };
        let frame = encode_thumb_host_response(&resp)?;
        writer.write_all(frame.as_bytes())?;
        writer.flush()?;
        if should_exit {
            break;
        }
    }
    Ok(())
}

fn handle_thumb_host_request_sta(req: ThumbHostRequest) -> ThumbHostResponse {
    match catch_unwind(AssertUnwindSafe(|| match req {
        ThumbHostRequest::Ping | ThumbHostRequest::Shutdown => ThumbHostResponse::Pong,
        ThumbHostRequest::ExtractThumbnail { path, target_px } => {
            extract_shell_thumbnail_sta(&path, target_px)
        }
    })) {
        Ok(resp) => resp,
        Err(_) => ThumbHostResponse::Error("isolated thumb host panicked".to_owned()),
    }
}

fn extract_shell_thumbnail_sta(path: &Path, target_px: u32) -> ThumbHostResponse {
    // Strict anti-hydration guard: NEVER invoke Shell thumbnail handlers on OnlineOnly files.
    if is_online_only_path(path) || !path.is_file() {
        return ThumbHostResponse::Unavailable;
    }
    let edge = target_px.clamp(16, MAX_SHELL_THUMB_EDGE) as i32;
    let normalized = strip_extended_prefix(path);
    let wide = HSTRING::from(normalized.as_os_str());

    // SAFETY: STA COM is initialized; creates an `IShellItemImageFactory` for `wide`.
    let Ok(factory) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&wide, None) }) else {
        return ThumbHostResponse::Unavailable;
    };
    let flags = SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK;
    // SAFETY: Requests a thumbnail-only bitmap; fails cleanly when no handler exists.
    let Ok(hbitmap) = (unsafe { factory.GetImage(SIZE { cx: edge, cy: edge }, flags) }) else {
        return ThumbHostResponse::Unavailable;
    };
    if hbitmap.0.is_null() {
        return ThumbHostResponse::Unavailable;
    }
    let _bmp_guard = OwnedHBitmapGuard(hbitmap);

    match read_hbitmap_to_straight_rgba(hbitmap) {
        Ok((width, height, rgba)) => {
            ThumbHostResponse::Thumbnail { width, height, rgba_b64: BASE64_STANDARD.encode(rgba) }
        }
        Err(err) => ThumbHostResponse::Error(err.to_string()),
    }
}

fn read_hbitmap_to_straight_rgba(hbitmap: HBITMAP) -> io::Result<(u32, u32, Vec<u8>)> {
    let mut bm = BITMAP::default();
    // SAFETY: Queries dimensions of the valid GDI `HBITMAP`.
    let copied = unsafe {
        GetObjectW(HGDIOBJ(hbitmap.0), size_of::<BITMAP>() as i32, Some((&raw mut bm).cast()))
    };
    if copied == 0 || bm.bmWidth <= 0 || bm.bmHeight == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty thumbnail bitmap"));
    }
    let width = bm.bmWidth as u32;
    let height = bm.bmHeight.unsigned_abs();
    let byte_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "thumbnail size overflow"))?;

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        bmiColors: Default::default(),
    };
    let dc = ScreenDcGuard::acquire()?;
    let mut bgra = vec![0u8; byte_len];
    // SAFETY: `bgra` has `width * height * 4` writable bytes matching the 32bpp top-down `bmi`.
    let scanlines = unsafe {
        GetDIBits(dc.0, hbitmap, 0, height, Some(bgra.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS)
    };
    if scanlines == 0 {
        return Err(io::Error::other("GetDIBits failed for shell thumbnail"));
    }
    Ok((width, height, bgra_dib_to_straight_rgba(&bgra, bm.bmBitsPixel)))
}

/// Converts a 32bpp `GetDIBits` BGRA buffer into straight-alpha RGBA8 pixels.
#[must_use]
pub fn bgra_dib_to_straight_rgba(bgra: &[u8], source_bpp: u16) -> Vec<u8> {
    let mut out = vec![0u8; (bgra.len() / 4) * 4];
    let has_any_alpha = source_bpp >= 32 && bgra.as_chunks::<4>().0.iter().any(|px| px[3] != 0);
    for (src, dst) in bgra.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()) {
        let (b, g, r) = (src[0], src[1], src[2]);
        let a = if has_any_alpha { src[3] } else { 255 };
        if a == 0 {
            dst.fill(0);
        } else if a == 255 {
            dst[0] = r;
            dst[1] = g;
            dst[2] = b;
            dst[3] = 255;
        } else {
            let af = u16::from(a);
            dst[0] = ((u16::from(r) * 255 + af / 2) / af).min(255) as u8;
            dst[1] = ((u16::from(g) * 255 + af / 2) / af).min(255) as u8;
            dst[2] = ((u16::from(b) * 255 + af / 2) / af).min(255) as u8;
            dst[3] = a;
        }
    }
    out
}

/// Configuration for [`IsolatedThumbHostClient`].
#[derive(Debug, Clone)]
pub struct ThumbHostConfig {
    pub host_exe: Option<PathBuf>,
    pub request_timeout: Duration,
    pub max_consecutive_failures: u32,
    pub circuit_cooldown: Duration,
}

impl Default for ThumbHostConfig {
    fn default() -> Self {
        Self {
            host_exe: None,
            request_timeout: Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_SECS),
            max_consecutive_failures: DEFAULT_MAX_FAILURES,
            circuit_cooldown: Duration::from_secs(DEFAULT_CIRCUIT_COOLDOWN_SECS),
        }
    }
}

/// Diagnostic snapshot of [`IsolatedThumbHostClient`]'s fault-isolation circuit breaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbHostCircuitState {
    pub consecutive_failures: u32,
    pub is_open: bool,
    pub spawn_count: u64,
    pub timeout_count: u64,
}

struct ChildThumbHost {
    job: JobObjectGuard,
    child: Child,
    stdin: ChildStdin,
    response_rx: mpsc::Receiver<io::Result<String>>,
    reader_handle: Option<JoinHandle<()>>,
}

impl ChildThumbHost {
    fn spawn(exe: &Path) -> io::Result<Self> {
        let job = JobObjectGuard::new_kill_on_close()?;
        let mut child = Command::new(exe)
            .arg(FILES_THUMB_HOST_FLAG)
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
        let stdin = child.stdin.take().ok_or_else(|| io::Error::other("thumb host stdin unavailable"))?;
        let stdout = child.stdout.take().ok_or_else(|| io::Error::other("thumb host stdout unavailable"))?;

        let (tx, rx) = mpsc::channel();
        let reader_handle = thread::Builder::new()
            .name("nanofiles-thumb-host-rx".into())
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
        Ok(Self { job, child, stdin, response_rx: rx, reader_handle: Some(reader_handle) })
    }

    fn exchange(&mut self, request: &ThumbHostRequest, timeout: Duration) -> io::Result<ThumbHostResponse> {
        let frame = encode_thumb_host_request(request)?;
        self.stdin.write_all(frame.as_bytes())?;
        self.stdin.flush()?;
        match self.response_rx.recv_timeout(timeout) {
            Ok(Ok(line)) => decode_thumb_host_response(&line),
            Ok(Err(err)) => Err(err),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                Err(io::Error::new(io::ErrorKind::TimedOut, "isolated shell thumbnail host timed out"))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "isolated shell thumbnail host exited unexpectedly"))
            }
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

struct ThumbHostInner {
    process: Option<ChildThumbHost>,
    consecutive_failures: u32,
    circuit_open_until: Option<Instant>,
    spawn_count: u64,
    timeout_count: u64,
}

/// Fault-isolated client for Windows Shell thumbnail extension providers (`QL-P2-04`).
pub struct IsolatedThumbHostClient {
    config: ThumbHostConfig,
    inner: Mutex<ThumbHostInner>,
}

impl Default for IsolatedThumbHostClient {
    fn default() -> Self {
        Self::new(ThumbHostConfig::default())
    }
}

impl IsolatedThumbHostClient {
    #[must_use]
    pub fn new(config: ThumbHostConfig) -> Self {
        Self {
            config,
            inner: Mutex::new(ThumbHostInner {
                process: None, consecutive_failures: 0, circuit_open_until: None,
                spawn_count: 0, timeout_count: 0,
            }),
        }
    }

    #[must_use]
    pub fn circuit_state(&self) -> ThumbHostCircuitState {
        let Ok(guard) = self.inner.lock() else {
            return ThumbHostCircuitState {
                consecutive_failures: self.config.max_consecutive_failures,
                is_open: true, spawn_count: 0, timeout_count: 0,
            };
        };
        ThumbHostCircuitState {
            consecutive_failures: guard.consecutive_failures,
            is_open: guard.circuit_open_until.is_some_and(|until| Instant::now() < until),
            spawn_count: guard.spawn_count,
            timeout_count: guard.timeout_count,
        }
    }

    pub fn reset_circuit(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.consecutive_failures = 0;
            guard.circuit_open_until = None;
        }
    }

    pub fn ping(&self) -> io::Result<()> {
        match self.send_request(ThumbHostRequest::Ping)? {
            ThumbHostResponse::Pong => Ok(()),
            ThumbHostResponse::Error(msg) => Err(io::Error::other(msg)),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected thumb host Ping response")),
        }
    }

    /// Extracts a system Shell thumbnail for `path`, degrading gracefully to `Ok(None)` on
    /// `OnlineOnly` placeholders, missing handlers, timeouts, crashes, or an open circuit.
    pub fn extract_thumbnail(&self, path: &Path, target_px: u32) -> io::Result<Option<ExtractedShellThumbnail>> {
        if is_online_only_path(path) || self.circuit_state().is_open {
            return Ok(None);
        }
        let clamped_px = target_px.clamp(16, MAX_SHELL_THUMB_EDGE);
        let Ok(resp) = self.send_request(ThumbHostRequest::ExtractThumbnail {
            path: path.to_path_buf(), target_px: clamped_px,
        }) else {
            return Ok(None);
        };
        match resp {
            ThumbHostResponse::Thumbnail { width, height, rgba_b64 } => {
                let expected = (width as usize)
                    .checked_mul(height as usize)
                    .and_then(|px| px.checked_mul(4))
                    .unwrap_or(0);
                let Ok(rgba) = BASE64_STANDARD.decode(&rgba_b64) else {
                    return Ok(None);
                };
                if width == 0 || height == 0 || rgba.len() != expected {
                    return Ok(None);
                }
                Ok(Some(ExtractedShellThumbnail { width, height, rgba }))
            }
            ThumbHostResponse::Unavailable | ThumbHostResponse::Error(_) | ThumbHostResponse::Pong => Ok(None),
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(mut child) = guard.process.take()
        {
            let _ = child.exchange(&ThumbHostRequest::Shutdown, Duration::from_millis(200));
            child.kill_and_reap();
        }
    }

    pub fn send_request(&self, req: ThumbHostRequest) -> io::Result<ThumbHostResponse> {
        let mut guard = self.inner.lock().map_err(|_| io::Error::other("thumb host lock poisoned"))?;
        if let Some(until) = guard.circuit_open_until {
            if Instant::now() < until {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "isolated thumb host circuit breaker is open"));
            }
            guard.circuit_open_until = None;
            guard.consecutive_failures = 0;
        }
        if let Some(exe) = &self.config.host_exe {
            let mut last_err = None;
            for attempt in 0..2usize {
                if guard.process.is_none() {
                    match ChildThumbHost::spawn(exe) {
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
                let res = guard
                    .process
                    .as_mut()
                    .ok_or_else(|| io::Error::other("thumb host child missing"))?
                    .exchange(&req, self.config.request_timeout);
                match res {
                    Ok(resp) => {
                        guard.consecutive_failures = 0;
                        return Ok(resp);
                    }
                    Err(err) => {
                        if let Some(dead) = guard.process.take() {
                            dead.kill_and_reap();
                        }
                        self.record_failure(&mut guard, err.kind() == io::ErrorKind::TimedOut);
                        last_err = Some(err);
                        if guard.circuit_open_until.is_some() || attempt + 1 >= 2 {
                            break;
                        }
                    }
                }
            }
            Err(last_err.unwrap_or_else(|| io::Error::other("isolated thumb host request failed")))
        } else {
            match run_in_process_thumb_with_timeout(req, self.config.request_timeout) {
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

    fn record_failure(&self, guard: &mut ThumbHostInner, timed_out: bool) {
        guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
        if timed_out {
            guard.timeout_count = guard.timeout_count.saturating_add(1);
        }
        if guard.consecutive_failures >= self.config.max_consecutive_failures.max(1) {
            guard.circuit_open_until = Some(Instant::now() + self.config.circuit_cooldown);
        }
    }
}

impl Drop for IsolatedThumbHostClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_in_process_thumb_with_timeout(req: ThumbHostRequest, timeout: Duration) -> io::Result<ThumbHostResponse> {
    let (tx, rx) = mpsc::channel();
    let handle = thread::Builder::new()
        .name("nanofiles-thumb-host-sta".into())
        .spawn(move || {
            let _com = StaThumbComGuard::init();
            let _ = tx.send(handle_thumb_host_request_sta(req));
        })?;
    match rx.recv_timeout(timeout) {
        Ok(resp) => {
            let _ = handle.join();
            Ok(resp)
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Err(io::Error::new(io::ErrorKind::TimedOut, "in-process thumb host STA probe timed out"))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = handle.join();
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "in-process thumb host STA probe exited"))
        }
    }
}
