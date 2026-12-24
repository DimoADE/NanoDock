//! Persistent multi-layer GPU background compositor for `allow_screenshots == true`.
//!
//! Keeps a single D3D11 device, `D3d11FrameBridge`, and an LRU pool of WGC window sessions alive
//! across Z-order and coverage transitions (`Window` <-> `Composite` <-> wallpaper) so window
//! drags never tear down active captures, stall on cold starts, or flash partial frames.

use std::collections::HashMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, bounded, select_biased};
use rune::NativeSurface;
use rune::native_surface::windows::D3d11FrameBridge;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureDirtyRegionMode, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
use windows_core::IInspectable;

use super::super::d3d11::{current_target_adapter_luid, shared_bgra_d3d11_device};
use super::super::frame::{
    AcquiredWgcFrame, compute_visible_crop, query_window_raw_and_extended_rects,
};
use super::Target;
use super::crop::{
    CopyPlan, WindowComposer, blit_window_layer, copy_and_clamp_edges, effective_lens,
    ensure_bgra_texture, query_window_copy_plan,
};
use super::source::Source;
use super::stream::{
    ACTIVE_CONTENT_TAIL, MAX_DRAIN_FRAMES, MOTION_TAIL, RateMode, StreamExit, StreamIo,
    WINDOW_DRAG_POLL_INTERVAL, WINDOW_RECHECK_INTERVAL, apply_rate_mode_to_session, changed,
    drain_target_updates, drain_win_events, is_drag_active, is_left_button_down, select_rate_mode,
};
use super::wallpaper::{WallpaperFingerprint, capture_wallpaper_texture_if_changed};

/// Refresh wallpaper crop periodically while on desktop so wallpaper slideshows / changes appear.
/// The fingerprint check inside `capture_wallpaper_texture_if_changed` makes unchanged refreshes
/// a cheap metadata comparison instead of a full CPU resample + GPU upload.
const WALLPAPER_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// Keep recently-seen WGC window sessions warm for rapid back-and-forth drags across the Dock.
const SESSION_POOL_IDLE_TTL: Duration = Duration::from_secs(3);
/// Cap total warm WGC sessions (active + idle) so VRAM stays bounded.
const SESSION_POOL_MAX_ENTRIES: usize = 6;
/// Wait briefly for newly added overlay layers to deliver their first frame before compositing,
/// preventing single-frame flashes where the bottom layer bleeds across the whole Dock.
const FIRST_FRAME_BARRIER_TIMEOUT: Duration = Duration::from_millis(90);

struct LayerSession {
    hwnd: HWND,
    capture: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    item: GraphicsCaptureItem,
    arrived: Option<i64>,
    closed: Option<i64>,
    size: SizeInt32,
    composer: WindowComposer,
    mode: RateMode,
    dirty: bool,
    frame_gen: u64,
    opened_at: Instant,
    last_used: Instant,
    active: bool,
}

impl Drop for LayerSession {
    fn drop(&mut self) {
        if let Some(token) = self.arrived.take() {
            let _ = self.pool.RemoveFrameArrived(token);
        }
        if let Some(token) = self.closed.take() {
            let _ = self.item.RemoveClosed(token);
        }
        let _ = self.capture.Close();
        let _ = self.pool.Close();
    }
}

impl LayerSession {
    fn open(
        interop: &IGraphicsCaptureItemInterop,
        wrapped: &IDirect3DDevice,
        hwnd: HWND,
        initial_mode: RateMode,
        frame_tx: Sender<()>,
        closed_tx: Sender<isize>,
    ) -> Result<Self, String> {
        let win_error = |err: windows_core::Error| err.to_string();
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForWindow(hwnd) }.map_err(win_error)?;
        let size = item.Size().map_err(win_error)?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err("layer window has empty capture dimensions".into());
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            wrapped,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .map_err(win_error)?;
        let capture = pool.CreateCaptureSession(&item).map_err(win_error)?;
        let now = Instant::now();
        let mut layer = Self {
            hwnd,
            capture,
            pool,
            item,
            arrived: None,
            closed: None,
            size,
            composer: WindowComposer::new(
                unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0
                    && shell_win32::is_own_app_window(hwnd.0 as isize),
            ),
            mode: initial_mode,
            dirty: false,
            frame_gen: 0,
            opened_at: now,
            last_used: now,
            active: true,
        };
        layer
            .capture
            .SetIsCursorCaptureEnabled(false)
            .map_err(win_error)?;
        layer.capture.SetIsBorderRequired(false).map_err(win_error)?;
        // Report-only dirty regions let `drain_frames` skip frames whose changes do not touch the
        // Dock pill. Older Windows builds without `IGraphicsCaptureSession4` fall back to
        // `dirty = false` (every frame treated as relevant).
        layer.dirty = layer
            .capture
            .SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportOnly)
            .is_ok();
        layer.arrived = Some(
            layer
                .pool
                .FrameArrived(
                    &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(
                        move |_, _| {
                            let _ = frame_tx.try_send(());
                            Ok(())
                        },
                    ),
                )
                .map_err(win_error)?,
        );
        let raw_hwnd = hwnd.0 as isize;
        layer.closed = Some(
            layer
                .item
                .Closed(
                    &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                        let _ = closed_tx.try_send(raw_hwnd);
                        Ok(())
                    }),
                )
                .map_err(win_error)?,
        );
        let _ = layer
            .capture
            .SetMinUpdateInterval(initial_mode.min_interval());
        layer.capture.StartCapture().map_err(win_error)?;
        Ok(layer)
    }

    fn drain_frames(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        wrapped: &IDirect3DDevice,
        target: Target,
    ) -> Result<bool, String> {
        let win_error = |err: windows_core::Error| err.to_string();
        let mut newest: Option<(AcquiredWgcFrame, SizeInt32)> = None;
        let has_cached = self.composer.cached_texture().is_some();
        for _ in 0..MAX_DRAIN_FRAMES {
            let Ok(frame) = self.pool.TryGetNextFrame() else {
                break;
            };
            let content = frame.ContentSize().map_err(win_error)?;
            if content.Width <= 0 || content.Height <= 0 {
                let _ = frame.Close();
                return Err("capture dimensions invalid".into());
            }
            // Dirty-region filtering: when the OS reports dirty rects and none intersect the
            // target capture rect (window-local pixels), drop the frame without copying it,
            // without bumping `frame_gen`, and without waking the Dock UI.
            let relevant = !self.dirty
                || !has_cached
                || target_crop_in_frame(
                    self.hwnd,
                    target,
                    [content.Width as u32, content.Height as u32],
                )
                .is_some_and(|crop| changed(&frame, crop).unwrap_or(true));
            if !relevant {
                let _ = frame.Close();
                continue;
            }
            newest = Some((
                AcquiredWgcFrame {
                    frame,
                    width: content.Width as u32,
                    height: content.Height as u32,
                    seq: self.frame_gen,
                },
                content,
            ));
        }
        let Some((frame, content)) = newest else {
            return Ok(false);
        };
        let tex = frame.texture()?;
        let cached = self.composer.cache_frame(
            device,
            context,
            &tex,
            [content.Width as u32, content.Height as u32],
            |size| {
                let [left, top, right, bottom] = effective_lens(target);
                let lens = Target {
                    pos: (left, top),
                    size: (right.checked_sub(left)?, bottom.checked_sub(top)?),
                    ..target
                };
                let (_, plan) =
                    query_window_copy_plan(self.hwnd, lens, (size[0] as i32, size[1] as i32))?;
                Some(plan.source_rect())
            },
        )?;
        drop(tex);
        drop(frame);
        if content != self.size {
            self.pool
                .Recreate(
                    wrapped,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    content,
                )
                .map_err(win_error)?;
            self.size = content;
        }
        if cached.is_some() {
            self.frame_gen = self.frame_gen.wrapping_add(1);
            return Ok(true);
        }
        Ok(false)
    }
}

/// Maps the screen-space capture `target` rect into window-frame-local pixel coordinates for
/// dirty-region intersection tests. Returns `None` when the target does not overlap the window.
fn target_crop_in_frame(hwnd: HWND, target: Target, frame_size: [u32; 2]) -> Option<[u32; 4]> {
    if frame_size[0] == 0 || frame_size[1] == 0 || target.size.0 <= 0 || target.size.1 <= 0 {
        return None;
    }
    let (raw, visible) = query_window_raw_and_extended_rects(hwnd)?;
    let (vx, vy, _, _) = compute_visible_crop(raw, visible, frame_size[0], frame_size[1])?;
    let origin_x = visible.left - vx as i32;
    let origin_y = visible.top - vy as i32;
    let fw = frame_size[0] as i32;
    let fh = frame_size[1] as i32;
    let x0 = target.pos.0.saturating_sub(origin_x).clamp(0, fw);
    let y0 = target.pos.1.saturating_sub(origin_y).clamp(0, fh);
    let x1 = target
        .pos
        .0
        .saturating_add(target.size.0)
        .saturating_sub(origin_x)
        .clamp(0, fw);
    let y1 = target
        .pos
        .1
        .saturating_add(target.size.1)
        .saturating_sub(origin_y)
        .clamp(0, fh);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some([
        x0 as u32,
        y0 as u32,
        (x1 - x0) as u32,
        (y1 - y0) as u32,
    ])
}

/// Returns `true` when the active scene has enough cached frames to composite without flashing a
/// lower window across the entire Dock while an upper window's first WGC frame is still in flight.
pub(super) fn layers_ready_for_compose(
    has_wallpaper: bool,
    layer_states: &[(bool, Duration)],
    barrier_timeout: Duration,
) -> bool {
    if !has_wallpaper {
        let Some(&(base_ready, _)) = layer_states.first() else {
            return false;
        };
        if !base_ready {
            return false;
        }
    }
    layer_states
        .iter()
        .all(|&(has_frame, age)| has_frame || age >= barrier_timeout)
}

/// Selects idle session keys to evict from the warm WGC pool (expired TTL first, then oldest LRU
/// until the pool fits within `max_entries`).
pub(super) fn select_idle_evictions(
    entries: &[(isize, bool, Duration)],
    idle_ttl: Duration,
    max_entries: usize,
) -> Vec<isize> {
    let mut evict = Vec::new();
    let mut remaining_idle: Vec<(isize, Duration)> = Vec::new();
    let mut kept = 0usize;
    for &(hwnd, active, idle_age) in entries {
        if active {
            kept += 1;
        } else if idle_age >= idle_ttl {
            evict.push(hwnd);
        } else {
            remaining_idle.push((hwnd, idle_age));
            kept += 1;
        }
    }
    if kept > max_entries {
        remaining_idle.sort_by_key(|a| std::cmp::Reverse(a.1));
        for (hwnd, _) in remaining_idle.into_iter().take(kept - max_entries) {
            evict.push(hwnd);
        }
    }
    evict
}

type LayerSignature = (isize, u64, Option<CopyPlan>);
type CompositeSignature = (Option<isize>, u64, Vec<LayerSignature>);

struct PersistentCompositor {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    device_luid: Option<u64>,
    bridge: D3d11FrameBridge,
    wrapped: IDirect3DDevice,
    interop: IGraphicsCaptureItemInterop,
    frame_tx: Sender<()>,
    closed_tx: Sender<isize>,
    wallpaper_fp: Option<WallpaperFingerprint>,
    wallpaper_hwnd: Option<isize>,
    wallpaper_target_pos: (i32, i32),
    wallpaper_target_size: (i32, i32),
    wallpaper_tex: Option<ID3D11Texture2D>,
    wallpaper_gen: u64,
    last_wallpaper_refresh: Instant,
    staging: Option<(ID3D11Texture2D, [u32; 2])>,
    pool: HashMap<isize, LayerSession>,
    active_wallpaper: Option<isize>,
    active_windows: Vec<isize>,
    serial: u64,
    last_signature: Option<CompositeSignature>,
    last_change: Instant,
    motion_until: Instant,
}

impl PersistentCompositor {
    fn sync_scene(&mut self, target: Target, surface: &NativeSurface, moving: bool) {
        let now = Instant::now();
        let resolved = Source::resolve(target);
        let (wallpaper, windows) = match resolved {
            Some(Source::Window { hwnd }) => (None, vec![hwnd]),
            Some(Source::Composite { wallpaper, windows }) => (wallpaper, windows),
            Some(Source::Monitor) | None => (None, Vec::new()),
        };

        self.active_wallpaper = wallpaper;
        self.active_windows = windows;

        // Mark all pooled layers inactive, then re-activate / incrementally open the active set.
        for layer in self.pool.values_mut() {
            layer.active = false;
        }
        let initial_mode = if moving {
            RateMode::Realtime
        } else {
            RateMode::Idle20
        };
        for &raw_hwnd in &self.active_windows {
            if let Some(layer) = self.pool.get_mut(&raw_hwnd) {
                layer.active = true;
                layer.last_used = now;
                if moving {
                    apply_rate_mode_to_session(&layer.capture, &mut layer.mode, RateMode::Realtime);
                }
            } else if let Ok(layer) = LayerSession::open(
                &self.interop,
                &self.wrapped,
                HWND(raw_hwnd as *mut c_void),
                initial_mode,
                self.frame_tx.clone(),
                self.closed_tx.clone(),
            ) {
                self.pool.insert(raw_hwnd, layer);
            }
        }
        // Throttle idle warm sessions to Idle15 so they consume negligible DWM/GPU work.
        for layer in self.pool.values_mut() {
            if !layer.active {
                apply_rate_mode_to_session(&layer.capture, &mut layer.mode, RateMode::Idle15);
            }
        }
        self.evict_idle_sessions(now);

        if let Some(wp_hwnd) = self.active_wallpaper {
            self.ensure_wallpaper(target, wp_hwnd, false, false);
        }

        if self.active_wallpaper.is_none() && self.active_windows.is_empty() {
            self.last_signature = None;
            surface.clear();
        }
    }

    fn evict_idle_sessions(&mut self, now: Instant) {
        let snapshot: Vec<(isize, bool, Duration)> = self
            .pool
            .iter()
            .map(|(&hwnd, l)| (hwnd, l.active, now.saturating_duration_since(l.last_used)))
            .collect();
        for hwnd in select_idle_evictions(&snapshot, SESSION_POOL_IDLE_TTL, SESSION_POOL_MAX_ENTRIES)
        {
            self.pool.remove(&hwnd);
        }
    }

    fn ensure_wallpaper(
        &mut self,
        target: Target,
        wp_hwnd: isize,
        periodic_refresh: bool,
        force_query: bool,
    ) {
        let geom_matches = self.wallpaper_hwnd == Some(wp_hwnd)
            && self.wallpaper_target_pos == target.pos
            && self.wallpaper_target_size == target.size;
        let periodic_due = periodic_refresh
            && self.last_wallpaper_refresh.elapsed() >= WALLPAPER_REFRESH_INTERVAL;
        let needs_capture =
            self.wallpaper_tex.is_none() || !geom_matches || force_query || periodic_due;
        if !needs_capture {
            return;
        }
        self.last_wallpaper_refresh = Instant::now();
        match capture_wallpaper_texture_if_changed(
            &self.device,
            target,
            HWND(wp_hwnd as *mut c_void),
            &mut self.wallpaper_fp,
        ) {
            Ok(Some(tex)) => {
                self.wallpaper_tex = Some(tex);
                self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
                self.wallpaper_hwnd = Some(wp_hwnd);
                self.wallpaper_target_pos = target.pos;
                self.wallpaper_target_size = target.size;
            }
            Ok(None) => {
                // Wallpaper fingerprint unchanged: keep the existing GPU texture AND
                // `wallpaper_gen`, so the composite signature does not change and no
                // re-composite / UI wake happens.
                self.wallpaper_hwnd = Some(wp_hwnd);
                self.wallpaper_target_pos = target.pos;
                self.wallpaper_target_size = target.size;
            }
            Err(_) => {
                if self.wallpaper_tex.is_none() {
                    self.wallpaper_fp = None;
                }
            }
        }
    }

    fn set_active_modes(&mut self, mode: RateMode) {
        for &hwnd in &self.active_windows {
            if let Some(layer) = self.pool.get_mut(&hwnd) {
                apply_rate_mode_to_session(&layer.capture, &mut layer.mode, mode);
            }
        }
    }

    fn drain_all_frames(&mut self, target: Target) -> bool {
        let mut any_active_new = false;
        let mut broken = Vec::new();
        for (&hwnd, layer) in &mut self.pool {
            match layer.drain_frames(&self.device, &self.context, &self.wrapped, target) {
                Ok(true) if layer.active => any_active_new = true,
                Ok(_) => {}
                Err(_) => broken.push(hwnd),
            }
        }
        for hwnd in broken {
            self.pool.remove(&hwnd);
        }
        any_active_new
    }

    fn compose_and_push(&mut self, target: Target, surface: &NativeSurface) -> Result<(), String> {
        let (dst_w, dst_h) = (target.size.0 as u32, target.size.1 as u32);
        if dst_w == 0 || dst_h == 0 {
            return Ok(());
        }
        let now = Instant::now();
        let has_wallpaper = self.active_wallpaper.is_some() && self.wallpaper_tex.is_some();

        let mut layer_states: Vec<(bool, Duration)> = Vec::with_capacity(self.active_windows.len());
        let mut plans: Vec<Option<CopyPlan>> = Vec::with_capacity(self.active_windows.len());
        let mut sig_layers: Vec<LayerSignature> = Vec::with_capacity(self.active_windows.len());

        for &hwnd in &self.active_windows {
            if let Some(layer) = self.pool.get(&hwnd) {
                let has_frame =
                    layer.composer.confirmed_visible() && layer.composer.cached_texture().is_some();
                let age = now.saturating_duration_since(layer.opened_at);
                layer_states.push((has_frame, age));
                let plan = has_frame
                    .then(|| layer.composer.cached_size())
                    .flatten()
                    .and_then(|[cw, ch]| {
                        query_window_copy_plan(layer.hwnd, target, (cw as i32, ch as i32))
                            .map(|(_, p)| p)
                    });
                plans.push(plan);
                sig_layers.push((hwnd, layer.frame_gen, plan));
            } else {
                layer_states.push((false, FIRST_FRAME_BARRIER_TIMEOUT));
                plans.push(None);
                sig_layers.push((hwnd, 0, None));
            }
        }

        if !has_wallpaper && self.active_windows.is_empty() {
            return Ok(());
        }
        if !layers_ready_for_compose(has_wallpaper, &layer_states, FIRST_FRAME_BARRIER_TIMEOUT) {
            return Ok(());
        }
        if !has_wallpaper && plans.first().copied().flatten().is_none() {
            return Ok(());
        }
        if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
            return Err("D3D11 device lost during backdrop compose".into());
        }

        let wp_sig = if has_wallpaper { self.wallpaper_gen } else { 0 };
        let signature: CompositeSignature = (self.active_wallpaper, wp_sig, sig_layers);
        if self.last_signature.as_ref() == Some(&signature) {
            return Ok(());
        }

        if self.serial > 0
            && let Some(err) = surface.last_error()
        {
            return Err(err);
        }

        // Zero-extra-copy fast path when a single full-covering window fills the entire target.
        if !has_wallpaper
            && self.active_windows.len() == 1
            && let Some(CopyPlan::Direct { crop }) = plans[0]
            && let Some(base_tex) = self
                .pool
                .get(&self.active_windows[0])
                .and_then(|l| l.composer.cached_texture())
        {
            let shared = self.bridge.import_slice_rect(&self.context, base_tex, 0, crop)?;
            self.serial += 1;
            self.last_signature = Some(signature);
            self.last_change = now;
            surface.push_shared(shared, self.serial)?;
            return Ok(());
        }

        let staging = ensure_bgra_texture(&self.device, &mut self.staging, [dst_w, dst_h])?;
        let start_idx = if has_wallpaper {
            if let Some(wp) = &self.wallpaper_tex {
                unsafe { self.context.CopyResource(staging, wp) };
            }
            0
        } else {
            let base_tex = self
                .pool
                .get(&self.active_windows[0])
                .and_then(|l| l.composer.cached_texture())
                .expect("checked ready above");
            match plans[0].expect("checked non-none above") {
                CopyPlan::Direct { crop } => {
                    blit_window_layer(&self.context, base_tex, staging, CopyPlan::Direct { crop });
                }
                CopyPlan::Padded { src, dst, dst_size } => {
                    copy_and_clamp_edges(&self.context, base_tex, staging, src, dst, dst_size);
                }
            }
            1
        };

        for (&hwnd, plan) in self.active_windows.iter().zip(plans.iter()).skip(start_idx) {
            if let (Some(tex), Some(plan)) = (
                self.pool
                    .get(&hwnd)
                    .and_then(|l| l.composer.cached_texture()),
                *plan,
            ) {
                blit_window_layer(&self.context, tex, staging, plan);
            }
        }

        let shared = self.bridge.import_slice(&self.context, staging, 0)?;
        self.serial += 1;
        self.last_signature = Some(signature);
        self.last_change = now;
        surface.push_shared(shared, self.serial)?;
        Ok(())
    }
}

pub(super) fn run_persistent_window_compositor(
    mut target: Target,
    io: StreamIo<'_>,
) -> Result<StreamExit, String> {
    let win_error = |err: windows_core::Error| err.to_string();
    let shared = shared_bgra_d3d11_device()?;
    let device = shared.device;
    let context = shared.context;
    let wrapped = shared.wrapped;
    let device_luid = shared.adapter_luid;
    let bridge = D3d11FrameBridge::new(&device)?;
    let interop = windows_core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(win_error)?;

    let (frame_tx, frames_rx) = bounded::<()>(1);
    let (closed_tx, closed_rx) = bounded::<isize>(8);
    let now = Instant::now();

    let mut st = PersistentCompositor {
        device,
        context,
        device_luid,
        bridge,
        wrapped,
        interop,
        frame_tx,
        closed_tx,
        wallpaper_fp: None,
        wallpaper_hwnd: None,
        wallpaper_target_pos: (0, 0),
        wallpaper_target_size: (0, 0),
        wallpaper_tex: None,
        wallpaper_gen: 0,
        last_wallpaper_refresh: now,
        staging: None,
        pool: HashMap::new(),
        active_wallpaper: None,
        active_windows: Vec::new(),
        serial: 0,
        last_signature: None,
        last_change: now,
        motion_until: now,
    };

    st.sync_scene(target, io.surface, is_drag_active() || is_left_button_down());
    st.compose_and_push(target, io.surface)?;

    let recheck = crossbeam_channel::tick(WINDOW_RECHECK_INTERVAL);
    let drag_tick = crossbeam_channel::tick(WINDOW_DRAG_POLL_INTERVAL);
    let never = crossbeam_channel::never::<Instant>();

    loop {
        if st.device_luid != current_target_adapter_luid() {
            return Ok(StreamExit::Update(Some(target)));
        }
        let moving =
            Instant::now() < st.motion_until || is_drag_active() || is_left_button_down();
        let poll = if moving { &drag_tick } else { &never };
        select_biased! {
            recv(io.updates) -> update => {
                if let Some(exit) = drain_target_updates(&mut target, update.unwrap_or(None), io.updates) {
                    return Ok(exit);
                }
                st.sync_scene(target, io.surface, moving);
                st.compose_and_push(target, io.surface)?;
            }
            recv(closed_rx) -> closed_hwnd => {
                if let Ok(first) = closed_hwnd {
                    st.pool.remove(&first);
                    for next in closed_rx.try_iter() {
                        st.pool.remove(&next);
                    }
                    st.sync_scene(target, io.surface, moving);
                    st.compose_and_push(target, io.surface)?;
                }
            }
            recv(io.win_events) -> ev => {
                if let Ok(first) = ev {
                    let (saw_zorder, saw_move) = drain_win_events(first, io.win_events);
                    let now_moving = if saw_move {
                        st.motion_until = Instant::now() + MOTION_TAIL;
                        true
                    } else {
                        moving
                    };
                    if saw_zorder || saw_move {
                        st.sync_scene(target, io.surface, now_moving);
                        if now_moving {
                            st.set_active_modes(RateMode::Realtime);
                        }
                        st.compose_and_push(target, io.surface)?;
                    }
                }
            }
            recv(frames_rx) -> _ => {
                if st.drain_all_frames(target) {
                    // Only escalate to Active60 while changed frames keep composing within
                    // ACTIVE_CONTENT_TAIL (< idle cadence), so idle mode can never self-sustain
                    // 60 FPS and always decays back down once content stops changing.
                    let content_active =
                        st.serial > 0 && st.last_change.elapsed() < ACTIVE_CONTENT_TAIL;
                    let motion_active = Instant::now() < st.motion_until || is_drag_active();
                    st.set_active_modes(select_rate_mode(motion_active, content_active));
                    st.compose_and_push(target, io.surface)?;
                }
            }
            recv(poll) -> _ => {
                st.sync_scene(target, io.surface, true);
                st.compose_and_push(target, io.surface)?;
            }
            recv(recheck) -> _ => {
                // The worker loop exits this stream while the target is hidden/paused; guard
                // defensively so a paused target never triggers a Z-order walk or wallpaper query.
                if target.active {
                    st.sync_scene(target, io.surface, moving);
                    if let Some(wp_hwnd) = st.active_wallpaper {
                        st.ensure_wallpaper(target, wp_hwnd, true, false);
                    }
                    st.compose_and_push(target, io.surface)?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_frame_barrier_waits_for_upper_overlay_to_prevent_full_dock_flash() {
        let timeout = Duration::from_millis(90);
        // Bottom fullscreen window A ready, upper window B still waiting (10ms old) -> hold frame.
        assert!(!layers_ready_for_compose(
            false,
            &[(true, Duration::from_millis(20)), (false, Duration::from_millis(10))],
            timeout,
        ));
        // Once both A and B have frames -> ready to compose.
        assert!(layers_ready_for_compose(
            false,
            &[(true, Duration::from_millis(25)), (true, Duration::from_millis(16))],
            timeout,
        ));
        // If upper window B stalls past timeout -> degrade gracefully instead of freezing forever.
        assert!(layers_ready_for_compose(
            false,
            &[(true, Duration::from_millis(120)), (false, Duration::from_millis(95))],
            timeout,
        ));
        // Without wallpaper, never compose if bottom-most base window A itself has no frame yet.
        assert!(!layers_ready_for_compose(
            false,
            &[(false, Duration::from_millis(120)), (true, Duration::from_millis(120))],
            timeout,
        ));
        // With wallpaper base, wait for fresh overlay until ready or timed out.
        assert!(!layers_ready_for_compose(
            true,
            &[(false, Duration::from_millis(15))],
            timeout,
        ));
        assert!(layers_ready_for_compose(true, &[], timeout));
    }

    #[test]
    fn session_pool_evicts_expired_and_oldest_idle_entries_only() {
        let ttl = Duration::from_secs(3);
        let entries = [
            (1, true, Duration::from_millis(0)),
            (2, true, Duration::from_millis(0)),
            (3, false, Duration::from_secs(4)),     // expired -> evict
            (4, false, Duration::from_millis(500)), // fresh idle
            (5, false, Duration::from_secs(2)),     // older idle -> LRU evict when cap=3
        ];
        let evicted = select_idle_evictions(&entries, ttl, 3);
        assert_eq!(evicted, vec![3, 5]);
    }
}
