//! Process-isolated GPU-accelerated Video & Audio preview host (`QL-P2-01`).
//!
//! Runs Media Foundation (`IMFSourceReader`) with optional D3D11 DXGI video decoding inside a
//! Job-Object-bound child process (`--files-video-host`) communicating over JSON-Line stdio so
//! corrupted codecs, stalled parsers, or broken GPU drivers are killed on timeout and never
//! crash or block NanoFiles.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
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
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11CreateDevice, ID3D11Device, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_SOURCE_READER_D3D_MANAGER, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_STREAMTICK, MF_VERSION, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video,
    MFSTARTUP_NOSOCKET, MFShutdown, MFStartup, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{GUID, HSTRING, Interface};

use crate::model::{MediaPlaybackMeta, extract_lowercase_ext};
use crate::portable::JobObjectGuard;

use super::cloud::is_online_only_path;

/// CLI flag used to launch NanoDock in headless isolated video/audio preview host mode.
pub const FILES_VIDEO_HOST_FLAG: &str = "--files-video-host";
/// Hard upper bound on decoded preview frame edge length to keep IPC payloads compact.
pub const MAX_VIDEO_FRAME_EDGE: u32 = 1280;

const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 4;
const DEFAULT_MAX_FAILURES: u32 = 2;
const DEFAULT_CIRCUIT_COOLDOWN_SECS: u64 = 15;
const HNS_PER_MS: u64 = 10_000;
const MAX_SAMPLE_READ_ATTEMPTS: usize = 32;

/// JSON-Line request sent to the isolated Media Foundation video/audio preview host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VideoHostRequest {
    Ping,
    Probe { path: PathBuf, max_poster_edge: u32 },
    DecodeFrameAt { path: PathBuf, position_ms: u64, max_edge: u32 },
    Shutdown,
}

/// JSON-Line response returned by the isolated Media Foundation video/audio preview host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "payload", rename_all = "snake_case")]
pub enum VideoHostResponse {
    Pong,
    MediaInfo {
        duration_ms: Option<u64>,
        width: u32,
        height: u32,
        is_video: bool,
        has_audio: bool,
        poster_width: u32,
        poster_height: u32,
        poster_rgba_b64: String,
    },
    Frame {
        position_ms: u64,
        duration_ms: Option<u64>,
        width: u32,
        height: u32,
        rgba_b64: String,
    },
    Error(String),
}

/// Decoded straight-alpha RGBA8 video frame returned by [`IsolatedVideoHostClient::decode_frame_at`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedVideoFrame {
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Serializes a [`VideoHostRequest`] into a single newline-delimited JSON frame.
pub fn encode_video_host_request(req: &VideoHostRequest) -> io::Result<String> {
    let mut line = serde_json::to_string(req)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("encode video req: {e}")))?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line [`VideoHostRequest`] frame.
pub fn decode_video_host_request(line: &str) -> io::Result<VideoHostRequest> {
    serde_json::from_str(line.trim())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("decode video req: {e}")))
}

/// Serializes a [`VideoHostResponse`] into a single newline-delimited JSON frame.
pub fn encode_video_host_response(resp: &VideoHostResponse) -> io::Result<String> {
    let mut line = serde_json::to_string(resp)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("encode video resp: {e}")))?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line [`VideoHostResponse`] frame.
pub fn decode_video_host_response(line: &str) -> io::Result<VideoHostResponse> {
    serde_json::from_str(line.trim())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("decode video resp: {e}")))
}

struct MfGuard(bool);
impl MfGuard {
    fn startup() -> Option<Self> {
        // SAFETY: Initializes Media Foundation; paired with `MFShutdown` on Drop.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.ok().map(|()| Self(true))
    }
}
impl Drop for MfGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the successful `MFStartup` call above.
            unsafe { let _ = MFShutdown(); }
        }
    }
}

struct VideoWorkerRuntime {
    com_initialized: bool,
    mf: Option<MfGuard>,
    dxgi_manager: Option<IMFDXGIDeviceManager>,
}
impl VideoWorkerRuntime {
    fn init() -> Self {
        // SAFETY: Initializes MTA COM on this worker thread; paired with `CoUninitialize` in Drop.
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let mf = MfGuard::startup();
        let dxgi_manager = mf.as_ref().and_then(|_| try_create_dxgi_device_manager());
        Self { com_initialized, mf, dxgi_manager }
    }
}
impl Drop for VideoWorkerRuntime {
    fn drop(&mut self) {
        self.dxgi_manager = None;
        self.mf = None;
        if self.com_initialized {
            // SAFETY: Matches `CoInitializeEx` after COM/MF objects are dropped.
            unsafe { CoUninitialize() };
        }
    }
}

/// Attempts to create a D3D11 video-capable hardware device matched to the default DXGI adapter
/// LUID and wrap it in an `IMFDXGIDeviceManager`, falling back to CPU decode on headless/CI hosts.
fn try_create_dxgi_device_manager() -> Option<IMFDXGIDeviceManager> {
    let device = create_d3d11_video_device()?;
    if let Ok(mt) = device.cast::<ID3D11Multithread>() {
        // SAFETY: Enables multithread protection required by Media Foundation DXGI manager.
        unsafe {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
    let mut reset_token = 0u32;
    let mut manager: Option<IMFDXGIDeviceManager> = None;
    // SAFETY: `reset_token` and `manager` are valid out-parameters.
    unsafe { MFCreateDXGIDeviceManager(&mut reset_token, &mut manager) }.ok()?;
    let manager = manager?;
    // SAFETY: Binds our live `ID3D11Device` using the reset token from `MFCreateDXGIDeviceManager`.
    unsafe { manager.ResetDevice(&device, reset_token) }.ok()?;
    Some(manager)
}

fn try_create_d3d11_device(
    adapter: Option<&IDXGIAdapter>,
    driver_type: D3D_DRIVER_TYPE,
) -> Option<ID3D11Device> {
    let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
    let mut dev_opt: Option<ID3D11Device> = None;
    // SAFETY: `adapter` + `driver_type` follow D3D11 rules (`UNKNOWN` with adapter, `HARDWARE` with None).
    let res = unsafe {
        D3D11CreateDevice(
            adapter, driver_type, HMODULE::default(), flags, Some(&levels),
            D3D11_SDK_VERSION, Some(&mut dev_opt), None, None,
        )
    };
    res.ok().and(dev_opt)
}

fn create_d3d11_video_device() -> Option<ID3D11Device> {
    if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
        && let Ok(adapter1) = unsafe { factory.EnumAdapters1(0) }
        && let Ok(desc) = unsafe { adapter1.GetDesc1() }
    {
        let _luid = (desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
        if let Ok(adapter) = adapter1.cast::<IDXGIAdapter>()
            && let Some(dev) = try_create_d3d11_device(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN)
        {
            return Some(dev);
        }
    }
    try_create_d3d11_device(None, D3D_DRIVER_TYPE_HARDWARE)
}

/// CLI entrypoint for `--files-video-host`.
pub fn dispatch_files_video_host_cli(args: &[String]) -> Option<i32> {
    if !args.iter().any(|arg| arg == FILES_VIDEO_HOST_FLAG) {
        return None;
    }
    let (stdin, stdout) = (io::stdin(), io::stdout());
    Some(if run_video_host_loop(stdin.lock(), stdout.lock()).is_ok() { 0 } else { 1 })
}

/// Processes JSON-Line [`VideoHostRequest`] frames from `reader` and writes [`VideoHostResponse`]
/// frames to `writer` until EOF or [`VideoHostRequest::Shutdown`].
pub fn run_video_host_loop<R: BufRead, W: Write>(mut reader: R, mut writer: W) -> io::Result<()> {
    let runtime = VideoWorkerRuntime::init();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let (resp, should_exit) = match decode_video_host_request(&line) {
            Ok(VideoHostRequest::Shutdown) => (VideoHostResponse::Pong, true),
            Ok(req) => (handle_video_host_request(req, &runtime), false),
            Err(err) => (VideoHostResponse::Error(err.to_string()), false),
        };
        let frame = encode_video_host_response(&resp)?;
        writer.write_all(frame.as_bytes())?;
        writer.flush()?;
        if should_exit {
            break;
        }
    }
    Ok(())
}

fn handle_video_host_request(req: VideoHostRequest, runtime: &VideoWorkerRuntime) -> VideoHostResponse {
    match catch_unwind(AssertUnwindSafe(|| match req {
        VideoHostRequest::Ping | VideoHostRequest::Shutdown => VideoHostResponse::Pong,
        VideoHostRequest::Probe { path, max_poster_edge } => {
            exec_mf_guarded(&path, runtime, |reader| probe_media_mf(&reader, max_poster_edge))
        }
        VideoHostRequest::DecodeFrameAt { path, position_ms, max_edge } => {
            exec_mf_guarded(&path, runtime, |reader| decode_frame_mf(&reader, position_ms, max_edge))
        }
    })) {
        Ok(resp) => resp,
        Err(_) => VideoHostResponse::Error("isolated video host panicked".to_owned()),
    }
}

fn exec_mf_guarded<F>(path: &Path, runtime: &VideoWorkerRuntime, f: F) -> VideoHostResponse
where
    F: FnOnce(IMFSourceReader) -> io::Result<VideoHostResponse>,
{
    if is_online_only_path(path) {
        return VideoHostResponse::Error("refusing to hydrate online-only cloud media file".to_owned());
    }
    if runtime.mf.is_none() {
        return VideoHostResponse::Error("Media Foundation is unavailable".to_owned());
    }
    if !path.is_file() {
        return VideoHostResponse::Error(format!("media file not found: {}", path.display()));
    }
    create_source_reader(path, runtime.dxgi_manager.as_ref())
        .and_then(f)
        .unwrap_or_else(|err| VideoHostResponse::Error(err.to_string()))
}

fn create_source_reader(
    path: &Path,
    dxgi_manager: Option<&IMFDXGIDeviceManager>,
) -> io::Result<IMFSourceReader> {
    let url = HSTRING::from(path.as_os_str());
    if let Some(mgr) = dxgi_manager
        && let Ok(attrs) = create_reader_attributes(Some(mgr))
        && let Ok(reader) = unsafe { MFCreateSourceReaderFromURL(&url, Some(&attrs)) }
    {
        return Ok(reader);
    }
    let attrs = create_reader_attributes(None)?;
    // SAFETY: `url` is a valid HSTRING path and `attrs` is a valid `IMFAttributes` instance.
    unsafe { MFCreateSourceReaderFromURL(&url, Some(&attrs)) }
        .map_err(|e| io::Error::other(format!("MFCreateSourceReaderFromURL failed: {e}")))
}

fn create_reader_attributes(dxgi_manager: Option<&IMFDXGIDeviceManager>) -> io::Result<IMFAttributes> {
    let mut attrs: Option<IMFAttributes> = None;
    // SAFETY: Creates an `IMFAttributes` store for source reader configuration.
    unsafe { MFCreateAttributes(&mut attrs, if dxgi_manager.is_some() { 2 } else { 1 }) }
        .map_err(|e| io::Error::other(format!("MFCreateAttributes failed: {e}")))?;
    let attrs = attrs.ok_or_else(|| io::Error::other("MFCreateAttributes returned null"))?;
    // SAFETY: Enables color conversion to RGB32 on the source reader.
    unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) }
        .map_err(|e| io::Error::other(format!("SetUINT32(VIDEO_PROCESSING) failed: {e}")))?;
    if let Some(mgr) = dxgi_manager {
        // SAFETY: Attaches the optional D3D11 DXGI device manager for hardware decoding.
        let _ = unsafe { attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, mgr) };
    }
    Ok(attrs)
}

fn query_duration_ms(reader: &IMFSourceReader) -> Option<u64> {
    // SAFETY: Queries `MF_PD_DURATION` (100ns units) from the presentation descriptor.
    let prop = unsafe {
        reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
    }
    .ok()?;
    let hns = u64::try_from(&prop)
        .ok()
        .or_else(|| i64::try_from(&prop).ok().and_then(|v| u64::try_from(v).ok()))?;
    Some(hns / HNS_PER_MS)
}

fn configure_video_rgb32(reader: &IMFSourceReader) -> io::Result<(u32, u32, i32)> {
    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: Requests decoded RGB32 frames from the first video stream.
    let out_type: IMFMediaType = unsafe { MFCreateMediaType() }
        .map_err(|e| io::Error::other(format!("MFCreateMediaType failed: {e}")))?;
    unsafe {
        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| io::Error::other(format!("SetGUID(MAJOR_TYPE) failed: {e}")))?;
        out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|e| io::Error::other(format!("SetGUID(RGB32) failed: {e}")))?;
        reader.SetCurrentMediaType(video_stream, None, &out_type)
            .map_err(|e| io::Error::other(format!("SetCurrentMediaType(RGB32) failed: {e}")))?;
    }
    read_video_geometry(reader)
}

fn read_video_geometry(reader: &IMFSourceReader) -> io::Result<(u32, u32, i32)> {
    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: Queries negotiated RGB32 media type for frame size and default stride.
    let current = unsafe { reader.GetCurrentMediaType(video_stream) }
        .map_err(|e| io::Error::other(format!("GetCurrentMediaType failed: {e}")))?;
    let packed = unsafe { current.GetUINT64(&MF_MT_FRAME_SIZE) }
        .map_err(|e| io::Error::other(format!("GetUINT64(MF_MT_FRAME_SIZE) failed: {e}")))?;
    let (width, height) = ((packed >> 32) as u32, (packed & 0xFFFF_FFFF) as u32);
    if width == 0 || height == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "zero video dimensions"));
    }
    let stride = unsafe { current.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map(|raw| raw as i32)
        .unwrap_or_else(|_| (width.saturating_mul(4)) as i32);
    Ok((width, height, stride))
}

fn probe_media_mf(reader: &IMFSourceReader, max_poster_edge: u32) -> io::Result<VideoHostResponse> {
    let duration_ms = query_duration_ms(reader);
    let (v_stream, a_stream) = (
        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
        MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
    );
    // SAFETY: Probes stream presence via native media type queries.
    let is_video = unsafe { reader.GetNativeMediaType(v_stream, 0) }.is_ok();
    let has_audio = unsafe { reader.GetNativeMediaType(a_stream, 0) }.is_ok();
    if !is_video {
        return Ok(VideoHostResponse::MediaInfo {
            duration_ms, width: 0, height: 0, is_video: false, has_audio,
            poster_width: 0, poster_height: 0, poster_rgba_b64: String::new(),
        });
    }

    let (width, height, stride) = configure_video_rgb32(reader)?;
    let poster_edge = max_poster_edge.clamp(16, MAX_VIDEO_FRAME_EDGE);
    let poster_ts = duration_ms.map_or(0, |d| (d / 10).min(1_000));
    let poster = read_single_video_frame(reader, poster_ts, width, height, stride, poster_edge)
        .or_else(|_| read_single_video_frame(reader, 0, width, height, stride, poster_edge));
    let (poster_width, poster_height, poster_rgba_b64) = match poster {
        Ok((pw, ph, rgba, _)) => (pw, ph, BASE64_STANDARD.encode(rgba)),
        Err(_) => (0, 0, String::new()),
    };
    Ok(VideoHostResponse::MediaInfo {
        duration_ms, width, height, is_video: true, has_audio,
        poster_width, poster_height, poster_rgba_b64,
    })
}

fn decode_frame_mf(reader: &IMFSourceReader, position_ms: u64, max_edge: u32) -> io::Result<VideoHostResponse> {
    let duration_ms = query_duration_ms(reader);
    let (width, height, stride) = configure_video_rgb32(reader)?;
    let target_edge = max_edge.clamp(16, MAX_VIDEO_FRAME_EDGE);
    let clamped_pos = duration_ms.map_or(position_ms, |d| position_ms.min(d));
    let (out_w, out_h, rgba, actual_pos_ms) =
        read_single_video_frame(reader, clamped_pos, width, height, stride, target_edge)?;
    Ok(VideoHostResponse::Frame {
        position_ms: actual_pos_ms, duration_ms, width: out_w, height: out_h,
        rgba_b64: BASE64_STANDARD.encode(rgba),
    })
}

fn read_single_video_frame(
    reader: &IMFSourceReader,
    position_ms: u64,
    mut width: u32,
    mut height: u32,
    mut stride: i32,
    max_edge: u32,
) -> io::Result<(u32, u32, Vec<u8>, u64)> {
    let pos_hns = i64::try_from(position_ms.saturating_mul(HNS_PER_MS)).unwrap_or(i64::MAX);
    let seek_prop = PROPVARIANT::from(pos_hns);
    // SAFETY: Seeks to `pos_hns` using `GUID_NULL` (100ns time format).
    let _ = unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &seek_prop) };

    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    for _ in 0..MAX_SAMPLE_READ_ATTEMPTS {
        let (mut flags, mut timestamp_hns, mut sample_opt) = (0u32, 0i64, None::<IMFSample>);
        // SAFETY: Reads the next decoded RGB32 sample from the video stream.
        unsafe {
            reader.ReadSample(
                video_stream, 0, None, Some(&mut flags), Some(&mut timestamp_hns), Some(&mut sample_opt),
            )
        }
        .map_err(|e| io::Error::other(format!("IMFSourceReader::ReadSample failed: {e}")))?;

        if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0
            && let Ok((w, h, s)) = read_video_geometry(reader)
        {
            (width, height, stride) = (w, h, s);
        }
        if let Some(sample) = sample_opt {
            let rgba = extract_sample_rgba(&sample, width, height, stride)?;
            let (out_w, out_h, scaled) = downscale_rgba_bilinear(&rgba, width, height, max_edge);
            let actual_ms = u64::try_from(timestamp_hns.max(0))
                .map(|hns| hns / HNS_PER_MS)
                .unwrap_or(position_ms);
            return Ok((out_w, out_h, scaled, actual_ms));
        }
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            break;
        }
        if (flags & MF_SOURCE_READERF_STREAMTICK.0 as u32) != 0 {
            continue;
        }
    }
    Err(io::Error::new(io::ErrorKind::UnexpectedEof, "no video frame decoded from media stream"))
}

struct MediaBufferLockGuard<'a> {
    buffer: &'a IMFMediaBuffer,
    ptr: *mut u8,
    current_len: usize,
}
impl<'a> MediaBufferLockGuard<'a> {
    fn lock(buffer: &'a IMFMediaBuffer) -> io::Result<Self> {
        let (mut ptr, mut current_len) = (std::ptr::null_mut(), 0u32);
        // SAFETY: Locks `buffer` for CPU read access; unlocked in `Drop`.
        unsafe { buffer.Lock(&mut ptr, None, Some(&mut current_len)) }
            .map_err(|e| io::Error::other(format!("IMFMediaBuffer::Lock failed: {e}")))?;
        if ptr.is_null() {
            unsafe { let _ = buffer.Unlock(); }
            return Err(io::Error::other("IMFMediaBuffer::Lock returned null"));
        }
        Ok(Self { buffer, ptr, current_len: current_len as usize })
    }
    fn as_slice(&self) -> &[u8] {
        // SAFETY: `self.ptr` is valid for `self.current_len` readable bytes while locked.
        unsafe { std::slice::from_raw_parts(self.ptr, self.current_len) }
    }
}
impl Drop for MediaBufferLockGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: Pairs with the successful `Lock` above.
        unsafe { let _ = self.buffer.Unlock(); }
    }
}

fn extract_sample_rgba(sample: &IMFSample, width: u32, height: u32, stride: i32) -> io::Result<Vec<u8>> {
    // SAFETY: Converts sample buffers into a single contiguous CPU-readable buffer.
    let buffer = unsafe { sample.ConvertToContiguousBuffer() }
        .map_err(|e| io::Error::other(format!("ConvertToContiguousBuffer failed: {e}")))?;
    let lock = MediaBufferLockGuard::lock(&buffer)?;
    bgra_stride_to_rgba(lock.as_slice(), width, height, stride)
}

/// Converts a Media Foundation `MFVideoFormat_RGB32` (BGRA/BGRX) frame with positive (top-down)
/// or negative (bottom-up) stride into opaque top-down RGBA8 bytes.
pub fn bgra_stride_to_rgba(src: &[u8], width: u32, height: u32, stride: i32) -> io::Result<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    let row_bytes = w.checked_mul(4).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "row overflow"))?;
    let effective_stride = (stride.unsigned_abs() as usize).max(row_bytes);
    let required = effective_stride
        .checked_mul(h)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame size overflow"))?;
    if src.len() < required {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("video buffer too small: got {}, need {required}", src.len()),
        ));
    }

    let bottom_up = stride < 0;
    let out_len = row_bytes
        .checked_mul(h)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "rgba overflow"))?;
    let mut out = vec![0u8; out_len];
    for dst_y in 0..h {
        let src_y = if bottom_up { h - 1 - dst_y } else { dst_y };
        let src_row = &src[src_y * effective_stride..src_y * effective_stride + row_bytes];
        let dst_row = &mut out[dst_y * row_bytes..(dst_y + 1) * row_bytes];
        for (s_px, d_px) in src_row.as_chunks::<4>().0.iter().zip(dst_row.as_chunks_mut::<4>().0.iter_mut()) {
            d_px[0] = s_px[2];
            d_px[1] = s_px[1];
            d_px[2] = s_px[0];
            d_px[3] = 255;
        }
    }
    Ok(out)
}

/// Bilinearly downscales an RGBA8 frame so its longest edge is at most `max_edge` (clamped to
/// `<= MAX_VIDEO_FRAME_EDGE`). Returns the original pixels unchanged if already within bounds.
#[must_use]
pub fn downscale_rgba_bilinear(src: &[u8], src_w: u32, src_h: u32, max_edge: u32) -> (u32, u32, Vec<u8>) {
    let clamped_max = max_edge.clamp(1, MAX_VIDEO_FRAME_EDGE);
    if src_w == 0 || src_h == 0 {
        return (0, 0, Vec::new());
    }
    let longest = src_w.max(src_h);
    if longest <= clamped_max {
        return (src_w, src_h, src.to_vec());
    }

    let scale = f64::from(clamped_max) / f64::from(longest);
    let dst_w = ((f64::from(src_w) * scale).round() as u32).max(1);
    let dst_h = ((f64::from(src_h) * scale).round() as u32).max(1);
    let (sw, sh, dw, dh) = (src_w as usize, src_h as usize, dst_w as usize, dst_h as usize);
    let mut dst = vec![0u8; dw * dh * 4];

    for y in 0..dh {
        let fy = ((y as f64 + 0.5) * (sh as f64) / (dh as f64) - 0.5).clamp(0.0, (sh - 1) as f64);
        let (y0, y1) = (fy.floor() as usize, (fy.floor() as usize + 1).min(sh - 1));
        let (wy, wy0) = (fy - (y0 as f64), 1.0 - (fy - (y0 as f64)));
        for x in 0..dw {
            let fx = ((x as f64 + 0.5) * (sw as f64) / (dw as f64) - 0.5).clamp(0.0, (sw - 1) as f64);
            let (x0, x1) = (fx.floor() as usize, (fx.floor() as usize + 1).min(sw - 1));
            let (wx, wx0) = (fx - (x0 as f64), 1.0 - (fx - (x0 as f64)));
            let (i00, i10, i01, i11, out_i) = (
                (y0 * sw + x0) * 4, (y0 * sw + x1) * 4,
                (y1 * sw + x0) * 4, (y1 * sw + x1) * 4,
                (y * dw + x) * 4,
            );
            for c in 0..4 {
                let top = f64::from(src[i00 + c]) * wx0 + f64::from(src[i10 + c]) * wx;
                let bot = f64::from(src[i01 + c]) * wx0 + f64::from(src[i11 + c]) * wx;
                dst[out_i + c] = (top * wy0 + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (dst_w, dst_h, dst)
}

/// Configuration for [`IsolatedVideoHostClient`].
#[derive(Debug, Clone)]
pub struct VideoHostConfig {
    pub host_exe: Option<PathBuf>,
    pub request_timeout: Duration,
    pub max_consecutive_failures: u32,
    pub circuit_cooldown: Duration,
}
impl Default for VideoHostConfig {
    fn default() -> Self {
        Self {
            host_exe: None,
            request_timeout: Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_SECS),
            max_consecutive_failures: DEFAULT_MAX_FAILURES,
            circuit_cooldown: Duration::from_secs(DEFAULT_CIRCUIT_COOLDOWN_SECS),
        }
    }
}

/// Diagnostic snapshot of [`IsolatedVideoHostClient`]'s fault-isolation circuit breaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoHostCircuitState {
    pub consecutive_failures: u32,
    pub is_open: bool,
    pub spawn_count: u64,
    pub timeout_count: u64,
}

struct ChildVideoHost {
    job: JobObjectGuard,
    child: Child,
    stdin: ChildStdin,
    response_rx: mpsc::Receiver<io::Result<String>>,
    reader_handle: Option<JoinHandle<()>>,
}
impl ChildVideoHost {
    fn spawn(exe: &Path) -> io::Result<Self> {
        let job = JobObjectGuard::new_kill_on_close()?;
        let mut child = Command::new(exe)
            .arg(FILES_VIDEO_HOST_FLAG)
            .creation_flags(CREATE_NO_WINDOW_FLAG)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn()?;
        if let Err(err) = job.assign_child(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        let stdin = child.stdin.take().ok_or_else(|| io::Error::other("video host stdin unavailable"))?;
        let stdout = child.stdout.take().ok_or_else(|| io::Error::other("video host stdout unavailable"))?;
        let (tx, rx) = mpsc::channel();
        let reader_handle = thread::Builder::new().name("nanofiles-video-host-rx".into()).spawn(move || {
            let (mut reader, mut line) = (BufReader::new(stdout), String::new());
            while let Ok(n) = reader.read_line(&mut line) {
                if n == 0 || tx.send(Ok(line.clone())).is_err() {
                    break;
                }
                line.clear();
            }
        })?;
        Ok(Self { job, child, stdin, response_rx: rx, reader_handle: Some(reader_handle) })
    }

    fn exchange(&mut self, request: &VideoHostRequest, timeout: Duration) -> io::Result<VideoHostResponse> {
        let frame = encode_video_host_request(request)?;
        self.stdin.write_all(frame.as_bytes())?;
        self.stdin.flush()?;
        match self.response_rx.recv_timeout(timeout) {
            Ok(Ok(line)) => decode_video_host_response(&line),
            Ok(Err(err)) => Err(err),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(io::ErrorKind::TimedOut, "isolated video host timed out")),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "isolated video host exited")),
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

struct VideoHostInner {
    process: Option<ChildVideoHost>,
    consecutive_failures: u32,
    circuit_open_until: Option<Instant>,
    spawn_count: u64,
    timeout_count: u64,
}

/// Fault-isolated client for GPU/CPU Media Foundation video & audio previews (`QL-P2-01`).
pub struct IsolatedVideoHostClient {
    config: VideoHostConfig,
    inner: Mutex<VideoHostInner>,
}
impl Default for IsolatedVideoHostClient {
    fn default() -> Self { Self::new(VideoHostConfig::default()) }
}
impl IsolatedVideoHostClient {
    #[must_use]
    pub fn new(config: VideoHostConfig) -> Self {
        Self {
            config,
            inner: Mutex::new(VideoHostInner {
                process: None, consecutive_failures: 0, circuit_open_until: None, spawn_count: 0, timeout_count: 0,
            }),
        }
    }

    #[must_use]
    pub fn circuit_state(&self) -> VideoHostCircuitState {
        let Ok(g) = self.inner.lock() else {
            return VideoHostCircuitState {
                consecutive_failures: self.config.max_consecutive_failures, is_open: true, spawn_count: 0, timeout_count: 0,
            };
        };
        VideoHostCircuitState {
            consecutive_failures: g.consecutive_failures,
            is_open: g.circuit_open_until.is_some_and(|until| Instant::now() < until),
            spawn_count: g.spawn_count,
            timeout_count: g.timeout_count,
        }
    }

    pub fn reset_circuit(&self) {
        if let Ok(mut g) = self.inner.lock() {
            (g.consecutive_failures, g.circuit_open_until) = (0, None);
        }
    }

    pub fn ping(&self) -> io::Result<()> {
        match self.send_request(VideoHostRequest::Ping)? {
            VideoHostResponse::Pong => Ok(()),
            VideoHostResponse::Error(msg) => Err(io::Error::other(msg)),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected Ping response")),
        }
    }

    pub fn probe_media(&self, path: &Path, max_poster_edge: u32) -> io::Result<MediaPlaybackMeta> {
        if is_online_only_path(path) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refusing to hydrate online-only cloud media file"));
        }
        let edge = max_poster_edge.clamp(16, MAX_VIDEO_FRAME_EDGE);
        match self.send_request(VideoHostRequest::Probe { path: path.to_path_buf(), max_poster_edge: edge })? {
            VideoHostResponse::MediaInfo {
                duration_ms, width, height, is_video, has_audio, poster_width, poster_height, poster_rgba_b64,
            } => {
                let poster_rgba = if poster_rgba_b64.is_empty() {
                    Vec::new()
                } else {
                    decode_validated_rgba(&poster_rgba_b64, poster_width, poster_height)?
                };
                let size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                let extension = path.file_name().and_then(|n| n.to_str()).map(extract_lowercase_ext).unwrap_or_default();
                let (pw, ph) = if poster_rgba.is_empty() { (0, 0) } else { (poster_width, poster_height) };
                Ok(MediaPlaybackMeta {
                    path: path.to_path_buf(), extension, size_bytes, duration_ms, width, height,
                    is_video, has_audio, poster_width: pw, poster_height: ph, poster_rgba,
                })
            }
            VideoHostResponse::Error(msg) => Err(io::Error::other(msg)),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected Probe response")),
        }
    }

    pub fn decode_frame_at(&self, path: &Path, position_ms: u64, max_edge: u32) -> io::Result<DecodedVideoFrame> {
        if is_online_only_path(path) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refusing to hydrate online-only cloud media file"));
        }
        let edge = max_edge.clamp(16, MAX_VIDEO_FRAME_EDGE);
        match self.send_request(VideoHostRequest::DecodeFrameAt { path: path.to_path_buf(), position_ms, max_edge: edge })? {
            VideoHostResponse::Frame { position_ms: pos, duration_ms, width, height, rgba_b64 } => {
                Ok(DecodedVideoFrame { position_ms: pos, duration_ms, width, height, rgba: decode_validated_rgba(&rgba_b64, width, height)? })
            }
            VideoHostResponse::Error(msg) => Err(io::Error::other(msg)),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected DecodeFrameAt response")),
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut g) = self.inner.lock() && let Some(mut child) = g.process.take() {
            let _ = child.exchange(&VideoHostRequest::Shutdown, Duration::from_millis(200));
            child.kill_and_reap();
        }
    }

    pub fn send_request(&self, req: VideoHostRequest) -> io::Result<VideoHostResponse> {
        let mut g = self.inner.lock().map_err(|_| io::Error::other("video host lock poisoned"))?;
        if let Some(until) = g.circuit_open_until {
            if Instant::now() < until {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "isolated video host circuit breaker is open"));
            }
            (g.circuit_open_until, g.consecutive_failures) = (None, 0);
        }
        let Some(exe) = &self.config.host_exe else {
            return run_in_process_video_with_timeout(req, self.config.request_timeout).inspect(|_| g.consecutive_failures = 0)
                .inspect_err(|err| self.record_failure(&mut g, err.kind() == io::ErrorKind::TimedOut));
        };
        let mut last_err = None;
        for attempt in 0..2usize {
            if g.process.is_none() {
                let child = ChildVideoHost::spawn(exe).inspect_err(|e| self.record_failure(&mut g, e.kind() == io::ErrorKind::TimedOut))?;
                g.spawn_count = g.spawn_count.saturating_add(1);
                g.process = Some(child);
            }
            match g.process.as_mut().ok_or_else(|| io::Error::other("video child missing"))?.exchange(&req, self.config.request_timeout) {
                Ok(resp) => { g.consecutive_failures = 0; return Ok(resp); }
                Err(err) => {
                    if let Some(dead) = g.process.take() { dead.kill_and_reap(); }
                    self.record_failure(&mut g, err.kind() == io::ErrorKind::TimedOut);
                    last_err = Some(err);
                    if g.circuit_open_until.is_some() || attempt + 1 >= 2 { break; }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| io::Error::other("isolated video host request failed")))
    }

    fn record_failure(&self, g: &mut VideoHostInner, timed_out: bool) {
        g.consecutive_failures = g.consecutive_failures.saturating_add(1);
        if timed_out { g.timeout_count = g.timeout_count.saturating_add(1); }
        if g.consecutive_failures >= self.config.max_consecutive_failures.max(1) {
            g.circuit_open_until = Some(Instant::now() + self.config.circuit_cooldown);
        }
    }
}
impl Drop for IsolatedVideoHostClient {
    fn drop(&mut self) { self.shutdown(); }
}

fn decode_validated_rgba(b64: &str, width: u32, height: u32) -> io::Result<Vec<u8>> {
    let expected = (width as usize).checked_mul(height as usize).and_then(|px| px.checked_mul(4))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame dimension overflow"))?;
    let bytes = BASE64_STANDARD.decode(b64)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid base64 frame: {e}")))?;
    if bytes.len() != expected {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("frame len mismatch: {} != {expected}", bytes.len())));
    }
    Ok(bytes)
}

fn run_in_process_video_with_timeout(req: VideoHostRequest, timeout: Duration) -> io::Result<VideoHostResponse> {
    let (tx, rx) = mpsc::channel();
    let handle = thread::Builder::new().name("nanofiles-video-host-worker".into()).spawn(move || {
        let runtime = VideoWorkerRuntime::init();
        let _ = tx.send(handle_video_host_request(req, &runtime));
    })?;
    match rx.recv_timeout(timeout) {
        Ok(resp) => { let _ = handle.join(); Ok(resp) }
        Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(io::ErrorKind::TimedOut, "in-process video host timed out")),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = handle.join();
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "in-process video host exited"))
        }
    }
}
