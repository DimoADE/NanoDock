//! Self-contained Windows.Graphics.Capture (`WGC`) free-threaded capture stream, DWM visible
//! crop calculation, thread-local 5-tile visibility probe, and one-shot BGRA snapshot fallback
//! owned by `feat-stage-manager`.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use shell_win32::{WindowBgraSnapshot, query_resting_normal_rect_px};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext,
    ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsZoomed,
};
use windows_core::{AgileReference, IInspectable, Interface};

const WGC_PIXEL_FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const WGC_BUFFER_COUNT: i32 = 2;
const PROBE_TILE_SIZE: u32 = 16;
const PROBE_TILE_COUNT: u32 = 5;
const MAX_CACHED_PROBE_DIM: u32 = 128;

struct MtaComGuard {
    uninit: bool,
}

impl MtaComGuard {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self { uninit: hr.is_ok() }
    }
}

impl Drop for MtaComGuard {
    fn drop(&mut self) {
        if self.uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[inline]
fn pack_size(w: u32, h: u32) -> u64 {
    (u64::from(w) << 32) | u64::from(h)
}

struct LatestFrameMailbox<T> {
    slot: Mutex<Option<T>>,
    cv: Condvar,
    seq: AtomicU64,
    size_packed: AtomicU64,
    closed: AtomicBool,
}

impl<T> LatestFrameMailbox<T> {
    fn new() -> Self {
        Self {
            slot: Mutex::new(None),
            cv: Condvar::new(),
            seq: AtomicU64::new(0),
            size_packed: AtomicU64::new(0),
            closed: AtomicBool::new(false),
        }
    }

    #[inline]
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn publish(&self, item: T, w: u32, h: u32) -> (u64, Option<T>) {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if self.closed.load(Ordering::Acquire) {
            return (0, Some(item));
        }
        let displaced = guard.replace(item);
        self.size_packed.store(pack_size(w, h), Ordering::Release);
        let next = self.seq.fetch_add(1, Ordering::AcqRel) + 1;
        self.cv.notify_all();
        (next, displaced)
    }

    fn take_latest_with_seq(&self) -> Option<(u64, T)> {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let item = guard.take()?;
        let seq = self.seq.load(Ordering::Acquire);
        Some((seq, item))
    }

    fn wait_for_frame_until(&self, last_seq: u64, deadline: Instant) -> bool {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        while !self.closed.load(Ordering::Acquire) && self.seq.load(Ordering::Acquire) <= last_seq {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (next, res) = self
                .cv
                .wait_timeout(guard, deadline.saturating_duration_since(now))
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
            if res.timed_out() {
                return self.seq.load(Ordering::Acquire) > last_seq;
            }
        }
        !self.closed.load(Ordering::Acquire) && self.seq.load(Ordering::Acquire) > last_seq
    }

    fn close_and_drain(&self) -> Option<T> {
        self.closed.store(true, Ordering::Release);
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let item = guard.take();
        self.cv.notify_all();
        item
    }
}

/// Owned WGC frame acquired by the consumer thread; `Drop` immediately returns the frame buffer.
pub(super) struct AcquiredWgcFrame {
    frame: Direct3D11CaptureFrame,
    width: u32,
    height: u32,
    seq: u64,
}

impl AcquiredWgcFrame {
    pub(super) fn texture(&self) -> Result<ID3D11Texture2D, String> {
        let surface = self
            .frame
            .Surface()
            .map_err(|e| format!("WGC Direct3D11CaptureFrame::Surface failed: {e}"))?;
        let access: IDirect3DDxgiInterfaceAccess = surface
            .cast()
            .map_err(|e| format!("WGC IDirect3DDxgiInterfaceAccess cast failed: {e}"))?;
        unsafe { access.GetInterface::<ID3D11Texture2D>() }
            .map_err(|e| format!("WGC GetInterface<ID3D11Texture2D> failed: {e}"))
    }

    #[inline]
    pub(super) fn content_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    #[inline]
    pub(super) fn seq(&self) -> u64 {
        self.seq
    }

    pub(super) fn visible_crop_for_hwnd(&self, hwnd: isize) -> Option<(u32, u32, u32, u32)> {
        if hwnd == 0 {
            return None;
        }
        let h = HWND(hwnd as *mut c_void);
        if !unsafe { IsWindow(Some(h)) }.as_bool() {
            return None;
        }
        let (raw_rc, vis_rc) = query_window_raw_and_extended_rects(h)?;
        let (eff_w, eff_h) = self.effective_texture_bounds();
        compute_visible_crop(raw_rc, vis_rc, eff_w, eff_h)
    }

    fn effective_texture_bounds(&self) -> (u32, u32) {
        if let Ok(tex) = self.texture() {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe {
                tex.GetDesc(&mut desc);
            }
            if desc.Width > 0 && desc.Height > 0 {
                return (self.width.min(desc.Width), self.height.min(desc.Height));
            }
        }
        (self.width, self.height)
    }
}

impl Drop for AcquiredWgcFrame {
    fn drop(&mut self) {
        let _ = self.frame.Close();
    }
}

/// Active `Windows.Graphics.Capture` free-threaded live window capture stream.
pub(super) struct LiveWindowCapture {
    device: Option<ID3D11Device>,
    direct3d_device: Option<IDirect3DDevice>,
    item: Option<GraphicsCaptureItem>,
    frame_pool: Option<Direct3D11CaptureFramePool>,
    session: Option<GraphicsCaptureSession>,
    frame_arrived_token: Option<i64>,
    closed_token: Option<i64>,
    mailbox: Arc<LatestFrameMailbox<AcquiredWgcFrame>>,
}

impl LiveWindowCapture {
    pub(super) fn start_with_callbacks(
        hwnd: isize,
        d3d_device: Option<&ID3D11Device>,
        on_frame: Option<Arc<dyn Fn() + Send + Sync>>,
        on_closed: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        if hwnd == 0 {
            return Err("invalid target HWND (0)".to_string());
        }
        let target_hwnd = HWND(hwnd as *mut c_void);
        if !unsafe { IsWindow(Some(target_hwnd)) }.as_bool() {
            return Err(format!("target HWND 0x{:X} is not a valid window", hwnd as usize));
        }

        let _com = MtaComGuard::enter();
        if let Ok(false) = GraphicsCaptureSession::IsSupported() {
            return Err("Windows.Graphics.Capture is not supported on this OS".to_string());
        }

        let existing = d3d_device
            .ok_or_else(|| "Stage Manager WGC requires a shared ID3D11Device".to_string())?;
        enable_d3d11_multithread(existing);
        let direct3d_device = wrap_d3d11_as_winrt_device(existing)?;
        let device = existing.clone();
        let agile_device = AgileReference::new(&direct3d_device)
            .map_err(|e| format!("AgileReference<IDirect3DDevice> failed: {e}"))?;

        let interop = windows_core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| format!("IGraphicsCaptureItemInterop factory failed: {e}"))?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(target_hwnd) }
            .map_err(|e| format!("CreateForWindow(0x{:X}) failed: {e}", hwnd as usize))?;

        let initial_size = resolve_initial_pool_size(&item, target_hwnd)?;
        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct3d_device,
            WGC_PIXEL_FORMAT,
            WGC_BUFFER_COUNT,
            initial_size,
        )
        .map_err(|e| format!("CreateFreeThreaded failed: {e}"))?;

        let session = match frame_pool.CreateCaptureSession(&item) {
            Ok(s) => s,
            Err(e) => {
                let _ = frame_pool.Close();
                return Err(format!("CreateCaptureSession failed: {e}"));
            }
        };
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);

        let mailbox = Arc::new(LatestFrameMailbox::<AcquiredWgcFrame>::new());
        let closed_token = register_item_closed_handler(&item, &mailbox, on_closed);
        let token = match register_frame_arrived_handler(
            &frame_pool,
            &mailbox,
            agile_device,
            initial_size,
            on_frame,
        ) {
            Ok(tok) => tok,
            Err(e) => {
                if let Some(ctok) = closed_token {
                    let _ = item.RemoveClosed(ctok);
                }
                let _ = session.Close();
                let _ = frame_pool.Close();
                return Err(e);
            }
        };

        if let Err(e) = session.StartCapture() {
            let _ = frame_pool.RemoveFrameArrived(token);
            if let Some(ctok) = closed_token {
                let _ = item.RemoveClosed(ctok);
            }
            let _ = session.Close();
            let _ = frame_pool.Close();
            return Err(format!("StartCapture failed: {e}"));
        }

        Ok(Self {
            device: Some(device),
            direct3d_device: Some(direct3d_device),
            item: Some(item),
            frame_pool: Some(frame_pool),
            session: Some(session),
            frame_arrived_token: Some(token),
            closed_token,
            mailbox,
        })
    }

    #[inline]
    pub(super) fn take_latest_frame(&self) -> Option<AcquiredWgcFrame> {
        self.mailbox.take_latest_with_seq().map(|(seq, mut frame)| {
            frame.seq = seq;
            frame
        })
    }

    pub(super) fn close(&mut self) {
        let drained = self.mailbox.close_and_drain();
        drop(drained);

        let _com = MtaComGuard::enter();
        if let (Some(item), Some(tok)) = (self.item.as_ref(), self.closed_token.take()) {
            let _ = item.RemoveClosed(tok);
        }
        if let (Some(pool), Some(tok)) = (self.frame_pool.as_ref(), self.frame_arrived_token.take())
        {
            let _ = pool.RemoveFrameArrived(tok);
        }
        if let Some(session) = self.session.take() {
            let _ = session.Close();
        }
        if let Some(pool) = self.frame_pool.take() {
            let _ = pool.Close();
        }
        self.item = None;
        self.direct3d_device = None;
        self.device = None;
    }
}

impl Drop for LiveWindowCapture {
    fn drop(&mut self) {
        self.close();
    }
}

fn enable_d3d11_multithread(device: &ID3D11Device) {
    if let Ok(mt10) = device.cast::<ID3D10Multithread>() {
        unsafe {
            let _ = mt10.SetMultithreadProtected(true);
        }
        return;
    }
    if let Ok(mt11) = device.cast::<ID3D11Multithread>() {
        unsafe {
            let _ = mt11.SetMultithreadProtected(true);
        }
    }
}

fn wrap_d3d11_as_winrt_device(device: &ID3D11Device) -> Result<IDirect3DDevice, String> {
    let dxgi_device: IDXGIDevice = device
        .cast()
        .map_err(|e| format!("ID3D11Device -> IDXGIDevice failed: {e}"))?;
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
        .map_err(|e| format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}"))?;
    inspectable
        .cast::<IDirect3DDevice>()
        .map_err(|e| format!("IInspectable -> IDirect3DDevice failed: {e}"))
}

fn resolve_initial_pool_size(
    item: &GraphicsCaptureItem,
    hwnd: HWND,
) -> Result<SizeInt32, String> {
    if let Ok(sz) = item.Size()
        && sz.Width > 0
        && sz.Height > 0
    {
        return Ok(sz);
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
        let w = rc.right.saturating_sub(rc.left);
        let h = rc.bottom.saturating_sub(rc.top);
        if w > 0 && h > 0 {
            return Ok(SizeInt32 {
                Width: w,
                Height: h,
            });
        }
    }
    Err("window has zero capture size".to_string())
}

fn register_item_closed_handler(
    item: &GraphicsCaptureItem,
    mailbox: &Arc<LatestFrameMailbox<AcquiredWgcFrame>>,
    on_closed: Option<Arc<dyn Fn() + Send + Sync>>,
) -> Option<i64> {
    let cb = on_closed?;
    let mailbox_cb = Arc::clone(mailbox);
    let handler = TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
        if !mailbox_cb.is_closed() {
            cb();
        }
        Ok(())
    });
    item.Closed(&handler).ok()
}

fn register_frame_arrived_handler(
    frame_pool: &Direct3D11CaptureFramePool,
    mailbox: &Arc<LatestFrameMailbox<AcquiredWgcFrame>>,
    agile_device: AgileReference<IDirect3DDevice>,
    initial_size: SizeInt32,
    on_frame: Option<Arc<dyn Fn() + Send + Sync>>,
) -> Result<i64, String> {
    let pool_size = Arc::new(AtomicU64::new(pack_size(
        initial_size.Width as u32,
        initial_size.Height as u32,
    )));
    let mailbox_cb = Arc::clone(mailbox);
    let handler = TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(
        move |sender, _| {
            if mailbox_cb.is_closed() {
                return Ok(());
            }
            let Some(pool) = sender.as_ref() else {
                return Ok(());
            };
            let Ok(frame) = pool.TryGetNextFrame() else {
                return Ok(());
            };
            let Ok(content_size) = frame.ContentSize() else {
                let _ = frame.Close();
                return Ok(());
            };
            if content_size.Width <= 0 || content_size.Height <= 0 {
                let _ = frame.Close();
                return Ok(());
            }
            let width = content_size.Width as u32;
            let height = content_size.Height as u32;
            let acquired = AcquiredWgcFrame {
                frame,
                width,
                height,
                seq: 0,
            };
            let (_seq, displaced) = mailbox_cb.publish(acquired, width, height);
            drop(displaced);
            if let Some(cb) = &on_frame {
                cb();
            }
            let current_packed = pack_size(width, height);
            if current_packed != pool_size.load(Ordering::Acquire)
                && !mailbox_cb.is_closed()
                && let Ok(dev) = agile_device.resolve()
                && pool
                    .Recreate(&dev, WGC_PIXEL_FORMAT, WGC_BUFFER_COUNT, content_size)
                    .is_ok()
            {
                pool_size.store(current_packed, Ordering::Release);
            }
            Ok(())
        },
    );
    frame_pool
        .FrameArrived(&handler)
        .map_err(|e| format!("FrameArrived registration failed: {e}"))
}

fn query_window_raw_and_extended_rects(hwnd: HWND) -> Option<(RECT, RECT)> {
    let mut raw_rc = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut raw_rc) }.ok()?;
    let mut vis_rc = RECT::default();
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut vis_rc).cast::<c_void>(),
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    Some((raw_rc, if dwm_ok { vis_rc } else { raw_rc }))
}

fn compute_visible_crop(
    raw_rc: RECT,
    vis_rc: RECT,
    content_w: u32,
    content_h: u32,
) -> Option<(u32, u32, u32, u32)> {
    if content_w == 0 || content_h == 0 {
        return None;
    }
    let raw_w = raw_rc.right.checked_sub(raw_rc.left)?;
    let raw_h = raw_rc.bottom.checked_sub(raw_rc.top)?;
    let vis_w = vis_rc.right.checked_sub(vis_rc.left)?;
    let vis_h = vis_rc.bottom.checked_sub(vis_rc.top)?;
    if raw_w <= 0 || raw_h <= 0 || vis_w <= 0 || vis_h <= 0 {
        return None;
    }

    let raw_w_u = raw_w as u32;
    let raw_h_u = raw_h as u32;
    let vis_w_u = vis_w as u32;
    let vis_h_u = vis_h as u32;

    if content_w.abs_diff(vis_w_u) <= 2
        && content_h.abs_diff(vis_h_u) <= 2
        && (raw_w_u > vis_w_u + 2 || raw_h_u > vis_h_u + 2)
    {
        return Some((0, 0, content_w, content_h));
    }

    let crop_x = vis_rc.left.saturating_sub(raw_rc.left).max(0) as u32;
    let crop_y = vis_rc.top.saturating_sub(raw_rc.top).max(0) as u32;
    if crop_x >= content_w || crop_y >= content_h {
        return Some((0, 0, content_w, content_h));
    }
    let crop_w = vis_w_u.min(content_w - crop_x).max(1);
    let crop_h = vis_h_u.min(content_h - crop_y).max(1);
    Some((crop_x, crop_y, crop_w, crop_h))
}

fn create_staging_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
) -> Option<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut out = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut out)) }.ok()?;
    out
}

struct CachedProbeStaging {
    device: ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    texture: ID3D11Texture2D,
}

thread_local! {
    static PROBE_STAGING_CACHE: RefCell<Option<CachedProbeStaging>> = const { RefCell::new(None) };
}

fn acquire_cached_probe_staging(
    device: &ID3D11Device,
    min_w: u32,
    min_h: u32,
    format: DXGI_FORMAT,
) -> Option<ID3D11Texture2D> {
    if min_w == 0 || min_h == 0 {
        return None;
    }
    let dev_raw = device.as_raw();
    if min_w <= MAX_CACHED_PROBE_DIM && min_h <= MAX_CACHED_PROBE_DIM {
        if let Some(hit) = PROBE_STAGING_CACHE.with(|slot| {
            slot.borrow().as_ref().and_then(|c| {
                (c.device.as_raw() == dev_raw
                    && c.format == format
                    && c.width >= min_w
                    && c.height >= min_h)
                    .then(|| c.texture.clone())
            })
        }) {
            return Some(hit);
        }
        let alloc_w = min_w.clamp(PROBE_TILE_SIZE * PROBE_TILE_COUNT, MAX_CACHED_PROBE_DIM);
        let alloc_h = min_h.clamp(PROBE_TILE_SIZE, MAX_CACHED_PROBE_DIM);
        let texture = create_staging_texture(device, alloc_w, alloc_h, format)?;
        PROBE_STAGING_CACHE.with(|slot| {
            *slot.borrow_mut() = Some(CachedProbeStaging {
                device: device.clone(),
                width: alloc_w,
                height: alloc_h,
                format,
                texture: texture.clone(),
            });
        });
        return Some(texture);
    }
    create_staging_texture(device, min_w, min_h, format)
}

fn bgra_buffer_has_visible_content(bgra: &[u8], width: u32, height: u32, row_pitch: u32) -> bool {
    let Some(row_bytes) = (width as usize).checked_mul(4) else {
        return false;
    };
    let pitch = row_pitch as usize;
    if width == 0 || height == 0 || pitch < row_bytes {
        return false;
    }
    let Some(min_len) = (height as usize)
        .checked_sub(1)
        .and_then(|r| r.checked_mul(pitch))
        .and_then(|off| off.checked_add(row_bytes))
    else {
        return false;
    };
    if bgra.len() < min_len {
        return false;
    }
    for y in 0..(height as usize) {
        let row = &bgra[y * pitch..y * pitch + row_bytes];
        for px in row.as_chunks::<4>().0 {
            if px[3] > 0 && (px[0] > 0 || px[1] > 0 || px[2] > 0) {
                return true;
            }
        }
    }
    false
}

/// Fast GPU-to-staging 5-tile probe checking whether `tex` contains visible non-transparent RGB.
pub(super) fn check_frame_has_visible_content(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> bool {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        tex.GetDesc(&mut desc);
    }
    let eff_w = width.min(desc.Width);
    let eff_h = height.min(desc.Height);
    if eff_w == 0 || eff_h == 0 {
        return false;
    }
    let format = if desc.Format.0 == 0 {
        DXGI_FORMAT_B8G8R8A8_UNORM
    } else {
        desc.Format
    };
    let Some((stage_w, stage_h, staging)) =
        copy_probe_tiles(device, context, tex, eff_w, eff_h, format)
    else {
        return false;
    };

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    if unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.is_err() {
        PROBE_STAGING_CACHE.with(|slot| *slot.borrow_mut() = None);
        return false;
    }
    let visible = if mapped.pData.is_null() {
        false
    } else {
        let pitch = mapped.RowPitch as usize;
        match (stage_h as usize).checked_mul(pitch) {
            Some(byte_len) if byte_len > 0 => {
                let slice =
                    unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), byte_len) };
                bgra_buffer_has_visible_content(slice, stage_w, stage_h, mapped.RowPitch)
            }
            _ => false,
        }
    };
    unsafe {
        context.Unmap(&staging, 0);
    }
    visible
}

fn copy_probe_tiles(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    eff_w: u32,
    eff_h: u32,
    format: DXGI_FORMAT,
) -> Option<(u32, u32, ID3D11Texture2D)> {
    if eff_w <= MAX_CACHED_PROBE_DIM && eff_h <= MAX_CACHED_PROBE_DIM {
        let st = acquire_cached_probe_staging(device, eff_w, eff_h, format)?;
        let src_box = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: eff_w,
            bottom: eff_h,
            back: 1,
        };
        unsafe {
            context.CopySubresourceRegion(&st, 0, 0, 0, 0, tex, 0, Some(&src_box));
        }
        return Some((eff_w, eff_h, st));
    }
    let tile = PROBE_TILE_SIZE.min(eff_w).min(eff_h);
    let sw = tile * PROBE_TILE_COUNT;
    let sh = tile;
    let st = acquire_cached_probe_staging(device, sw, sh, format)?;
    let max_x = eff_w - tile;
    let max_y = eff_h - tile;
    let origins = [
        (
            (eff_w / 2).saturating_sub(tile / 2).min(max_x),
            (eff_h / 12).clamp(8, 24).min(max_y),
        ),
        (
            (eff_w / 2).saturating_sub(tile / 2).min(max_x),
            (eff_h / 2).saturating_sub(tile / 2).min(max_y),
        ),
        ((eff_w / 4).min(max_x), (eff_h / 4).min(max_y)),
        (
            ((eff_w * 3) / 4).saturating_sub(tile).min(max_x),
            (eff_h / 4).min(max_y),
        ),
        (
            (eff_w / 2).saturating_sub(tile / 2).min(max_x),
            ((eff_h * 3) / 4).saturating_sub(tile).min(max_y),
        ),
    ];
    for (idx, (ox, oy)) in origins.into_iter().enumerate() {
        let src_box = D3D11_BOX {
            left: ox,
            top: oy,
            front: 0,
            right: ox + tile,
            bottom: oy + tile,
            back: 1,
        };
        unsafe {
            context.CopySubresourceRegion(
                &st,
                0,
                (idx as u32) * tile,
                0,
                0,
                tex,
                0,
                Some(&src_box),
            );
        }
    }
    Some((sw, sh, st))
}

fn readback_cropped_bgra(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
) -> Option<Vec<u8>> {
    if crop_w == 0 || crop_h == 0 {
        return None;
    }
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        tex.GetDesc(&mut desc);
    }
    if crop_x.checked_add(crop_w)? > desc.Width || crop_y.checked_add(crop_h)? > desc.Height {
        return None;
    }
    let format = if desc.Format.0 == 0 {
        DXGI_FORMAT_B8G8R8A8_UNORM
    } else {
        desc.Format
    };
    let staging = create_staging_texture(device, crop_w, crop_h, format)?;
    let src_box = D3D11_BOX {
        left: crop_x,
        top: crop_y,
        front: 0,
        right: crop_x + crop_w,
        bottom: crop_y + crop_h,
        back: 1,
    };
    unsafe {
        context.CopySubresourceRegion(&staging, 0, 0, 0, 0, tex, 0, Some(&src_box));
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.ok()?;
    let row_bytes = (crop_w as usize).checked_mul(4);
    let out_len = row_bytes.and_then(|rb| rb.checked_mul(crop_h as usize));
    let pitch = mapped.RowPitch as usize;
    let result = match (row_bytes, out_len) {
        (Some(rb), Some(total)) if !mapped.pData.is_null() && pitch >= rb => {
            let mut out = vec![0u8; total];
            let src_base = mapped.pData.cast::<u8>();
            for y in 0..(crop_h as usize) {
                let src_row = unsafe { std::slice::from_raw_parts(src_base.add(y * pitch), rb) };
                out[y * rb..(y + 1) * rb].copy_from_slice(src_row);
            }
            Some(out)
        }
        _ => None,
    };
    unsafe {
        context.Unmap(&staging, 0);
    }
    result
}

/// Captures a single fresh cropped BGRA frame using `d3d_device` within `timeout`.
pub(super) fn capture_single_bgra_frame_with_device(
    hwnd: isize,
    d3d_device: Option<&ID3D11Device>,
    timeout: Duration,
) -> Option<WindowBgraSnapshot> {
    if hwnd == 0 || timeout.is_zero() {
        return None;
    }
    let h = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(h)) }.as_bool() || unsafe { IsIconic(h) }.as_bool() {
        return None;
    }
    let _com = MtaComGuard::enter();
    let mut capture = LiveWindowCapture::start_with_callbacks(hwnd, d3d_device, None, None).ok()?;
    let device = capture.device.clone()?;
    let context = unsafe { device.GetImmediateContext() }.ok()?;
    let deadline = Instant::now() + timeout;
    let mut seen_seq = 0u64;
    let mut fallback: Option<WindowBgraSnapshot> = None;
    let mut final_snap: Option<WindowBgraSnapshot> = None;

    loop {
        if let Some(frame) = capture.take_latest_frame() {
            seen_seq = frame.seq().max(seen_seq);
            if let Some((snap, has_visible)) =
                snapshot_from_wgc_frame(hwnd, h, &device, &context, &frame)
            {
                if has_visible {
                    final_snap = Some(snap);
                    drop(frame);
                    break;
                }
                fallback = Some(snap);
            }
            drop(frame);
        }
        if Instant::now() >= deadline
            || !capture.mailbox.wait_for_frame_until(seen_seq, deadline)
        {
            break;
        }
    }
    capture.close();
    final_snap.or(fallback)
}

fn snapshot_from_wgc_frame(
    hwnd: isize,
    h: HWND,
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    frame: &AcquiredWgcFrame,
) -> Option<(WindowBgraSnapshot, bool)> {
    let tex = frame.texture().ok()?;
    let (eff_w, eff_h) = frame.effective_texture_bounds();
    let fallback_rc = RECT {
        left: 0,
        top: 0,
        right: eff_w as i32,
        bottom: eff_h as i32,
    };
    let (raw_rc, vis_rc) =
        query_window_raw_and_extended_rects(h).unwrap_or((fallback_rc, fallback_rc));
    let (cx, cy, cw, ch) =
        compute_visible_crop(raw_rc, vis_rc, eff_w, eff_h).unwrap_or((0, 0, eff_w, eff_h));
    let mut bgra = readback_cropped_bgra(device, context, &tex, cx, cy, cw, ch)?;
    let has_visible = bgra_buffer_has_visible_content(&bgra, cw, ch, cw.saturating_mul(4));
    let has_alpha = has_visible || bgra.as_chunks::<4>().0.iter().any(|px| px[3] > 0);
    if !has_alpha {
        return None;
    }
    for px in bgra.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(h, Some(&mut pid));
    }
    let is_maximized = unsafe { IsZoomed(h) }.as_bool();
    let vis_w = vis_rc.right.saturating_sub(vis_rc.left);
    let vis_h = vis_rc.bottom.saturating_sub(vis_rc.top);
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(1);
    Some((
        WindowBgraSnapshot {
            bgra,
            width: cw,
            height: ch,
            x_px: vis_rc.left,
            y_px: vis_rc.top,
            w_px: if vis_w > 0 { vis_w } else { cw as i32 },
            h_px: if vis_h > 0 { vis_h } else { ch as i32 },
            pid,
            is_maximized,
            seq,
            normal_rect_px: query_resting_normal_rect_px(hwnd),
        },
        has_visible,
    ))
}
