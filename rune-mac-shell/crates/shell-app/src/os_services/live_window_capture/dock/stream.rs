use crossbeam_channel::{Receiver, bounded, select_biased};
use rune::NativeSurface;
use rune::native_surface::windows::D3d11FrameBridge;
use shell_win32::{BackdropWinEventKind, is_window_movesize_active};
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureDirtyRegionMode,
    GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::{RectInt32, SizeInt32};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GUI_INMOVESIZE, GUITHREADINFO, GetGUIThreadInfo};
use windows_core::IInspectable;

use super::super::d3d11::shared_bgra_d3d11_device;
use super::super::frame::AcquiredWgcFrame;
use super::Target;
use super::composite::run_persistent_window_compositor;
use super::crop::{CopyPlan, copy_and_clamp_edges, ensure_bgra_texture, same_capture_session};
use super::source::{OpenedSource, Source};

pub(super) const MOTION_TAIL: Duration = Duration::from_millis(260);
/// Must stay strictly below the idle cadence (`Idle20` = 50ms) so a single idle-cadence change
/// cannot self-sustain `Active60`: with 45ms, an idle frame arrives after the tail expires and
/// drops the stream back down, while a genuinely 60 FPS-changing target keeps refreshing it.
pub(super) const ACTIVE_CONTENT_TAIL: Duration = Duration::from_millis(45);
pub(super) const WINDOW_DRAG_POLL_INTERVAL: Duration = Duration::from_millis(8);
/// WinEvents (`ZOrderOrVisibility` / `WindowMoved`) already nudge the compositor immediately on
/// Z-order and geometry changes, so the full Z-order walk only needs a slow safety-net cadence.
pub(super) const WINDOW_RECHECK_INTERVAL: Duration = Duration::from_millis(2000);
pub(super) const MAX_DRAIN_FRAMES: usize = 8;

pub(super) enum StreamExit {
    Update(Option<Target>),
}

pub(super) struct StreamIo<'a> {
    pub(super) updates: &'a Receiver<Option<Target>>,
    pub(super) win_events: &'a Receiver<BackdropWinEventKind>,
    pub(super) surface: &'a NativeSurface,
}

struct Session {
    capture: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    item: GraphicsCaptureItem,
    arrived: Option<i64>,
    closed: Option<i64>,
}

impl Drop for Session {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RateMode {
    /// Warm/inactive pooled WGC sessions: ~15 FPS so idle sessions consume negligible DWM work.
    Idle15,
    /// Active-but-static idle cadence: 20 FPS.
    Idle20,
    /// Content inside the capture rect is actively changing: 60 FPS.
    Active60,
    /// Active drag / motion: uncapped, follows DWM VSync natively.
    Realtime,
}

impl RateMode {
    pub(super) fn min_interval(self) -> TimeSpan {
        match self {
            Self::Idle15 => TimeSpan {
                Duration: 10_000_000 / 15,
            },
            Self::Idle20 => TimeSpan {
                Duration: 10_000_000 / 20,
            },
            Self::Active60 => TimeSpan {
                Duration: 10_000_000 / 60,
            },
            // Uncapped: WGC tracks DWM VSync natively across 60/120/144/165/240 Hz displays.
            Self::Realtime => TimeSpan { Duration: 0 },
        }
    }

    /// Software coalesce guard with VSync phase headroom so a 60 Hz frame arriving slightly
    /// early never sleeps across a VSync boundary. Disabled completely during active drags.
    fn software_guard(self) -> Option<Duration> {
        match self {
            Self::Idle15 => Some(Duration::from_millis(58)),
            Self::Idle20 => Some(Duration::from_millis(44)),
            Self::Active60 => Some(Duration::from_millis(13)),
            Self::Realtime => None,
        }
    }
}

fn intersects([x, y, w, h]: [u32; 4], rect: RectInt32) -> bool {
    rect.Width > 0
        && rect.Height > 0
        && rect.X < (x + w) as i32
        && rect.Y < (y + h) as i32
        && rect.X.saturating_add(rect.Width) > x as i32
        && rect.Y.saturating_add(rect.Height) > y as i32
}

/// Returns `true` when the frame's reported dirty regions intersect `crop` (in frame-local
/// coordinates), or when the OS reports no dirty regions at all (conservative: treat as changed).
pub(super) fn changed(
    frame: &Direct3D11CaptureFrame,
    crop: [u32; 4],
) -> windows_core::Result<bool> {
    let regions = frame.DirtyRegions()?;
    let count = regions.Size()?;
    for i in 0..count {
        if intersects(crop, regions.GetAt(i)?) {
            return Ok(true);
        }
    }
    Ok(count == 0)
}

pub(super) fn is_drag_active() -> bool {
    if is_window_movesize_active() {
        return true;
    }
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() && info.flags.contains(GUI_INMOVESIZE)
}

pub(super) fn is_left_button_down() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 }
}

pub(super) fn select_rate_mode(motion_active: bool, content_active: bool) -> RateMode {
    if motion_active {
        RateMode::Realtime
    } else if content_active {
        RateMode::Active60
    } else {
        RateMode::Idle20
    }
}

pub(super) fn apply_rate_mode_to_session(
    capture: &GraphicsCaptureSession,
    current: &mut RateMode,
    next: RateMode,
) {
    if *current != next {
        *current = next;
        let _ = capture.SetMinUpdateInterval(next.min_interval());
    }
}

fn apply_rate_mode(session: &Session, current: &mut RateMode, next: RateMode) {
    apply_rate_mode_to_session(&session.capture, current, next);
}

struct CaptureRig {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    bridge: D3d11FrameBridge,
    _wrapped: IDirect3DDevice,
    session: Session,
    dirty: bool,
    frames: Receiver<()>,
    closed: Receiver<()>,
}

fn setup_capture_rig(item: GraphicsCaptureItem, size: SizeInt32) -> Result<CaptureRig, String> {
    let win_error = |err: windows_core::Error| err.to_string();
    let shared = shared_bgra_d3d11_device()?;
    let device = shared.device;
    let context = shared.context;
    let wrapped = shared.wrapped;
    let bridge = D3d11FrameBridge::new(&device)?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &wrapped,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        size,
    )
    .map_err(win_error)?;
    let capture = pool.CreateCaptureSession(&item).map_err(win_error)?;
    let mut session = Session {
        capture,
        pool,
        item,
        arrived: None,
        closed: None,
    };
    session
        .capture
        .SetIsCursorCaptureEnabled(false)
        .map_err(win_error)?;
    session
        .capture
        .SetIsBorderRequired(false)
        .map_err(win_error)?;
    let dirty = session
        .capture
        .SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportOnly)
        .is_ok();
    let (signal, frames) = bounded(1);
    let (close, closed) = bounded(1);
    session.arrived = Some(
        session
            .pool
            .FrameArrived(
                &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |_, _| {
                    let _ = signal.try_send(());
                    Ok(())
                }),
            )
            .map_err(win_error)?,
    );
    session.closed = Some(
        session
            .item
            .Closed(
                &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                    let _ = close.try_send(());
                    Ok(())
                }),
            )
            .map_err(win_error)?,
    );
    let _ = session
        .capture
        .SetMinUpdateInterval(RateMode::Idle20.min_interval());
    session.capture.StartCapture().map_err(win_error)?;
    Ok(CaptureRig {
        device,
        context,
        bridge,
        _wrapped: wrapped,
        session,
        dirty,
        frames,
        closed,
    })
}

pub(super) fn drain_win_events(
    first: BackdropWinEventKind,
    rx: &Receiver<BackdropWinEventKind>,
) -> (bool, bool) {
    let mut saw_zorder = first == BackdropWinEventKind::ZOrderOrVisibility;
    let mut saw_move = first == BackdropWinEventKind::WindowMoved;
    for ev in rx.try_iter() {
        match ev {
            BackdropWinEventKind::ZOrderOrVisibility => saw_zorder = true,
            BackdropWinEventKind::WindowMoved => saw_move = true,
        }
    }
    (saw_zorder, saw_move)
}

pub(super) fn drain_target_updates(
    target: &mut Target,
    first: Option<Target>,
    updates: &Receiver<Option<Target>>,
) -> Option<StreamExit> {
    let mut latest = first;
    for next in updates.try_iter() {
        latest = next;
    }
    if let Some(next) = latest
        && same_capture_session(*target, next)
    {
        target.lens = next.lens;
        return None;
    }
    Some(StreamExit::Update(latest))
}

fn run_monitor_stream(
    mut target: Target,
    mut rig: CaptureRig,
    size: SizeInt32,
    plan: CopyPlan,
    io: StreamIo<'_>,
) -> Result<StreamExit, String> {
    let crop = plan.source_rect();
    let mut staging = None;
    let win_error = |err: windows_core::Error| err.to_string();
    let mut mode = RateMode::Idle20;
    let mut serial = 0u64;
    let mut last_change = Instant::now();
    let mut earliest = last_change;
    let mut motion_until = Instant::now();
    loop {
        select_biased! {
            recv(io.updates) -> update => {
                if let Some(exit) = drain_target_updates(&mut target, update.unwrap_or(None), io.updates) {
                    return Ok(exit);
                }
                continue;
            }
            recv(rig.closed) -> _ => return Err("display capture closed".into()),
            recv(io.win_events) -> ev => {
                if let Ok(first) = ev {
                    let (_, saw_move) = drain_win_events(first, io.win_events);
                    if saw_move || is_drag_active() {
                        motion_until = Instant::now() + MOTION_TAIL;
                        earliest = Instant::now();
                        apply_rate_mode(&rig.session, &mut mode, RateMode::Realtime);
                    }
                }
                continue;
            }
            recv(rig.frames) -> _ => {}
        }
        let now = Instant::now();
        let motion_active = now < motion_until || is_drag_active();
        if motion_active {
            apply_rate_mode(&rig.session, &mut mode, RateMode::Realtime);
        } else if let Some(delay) = earliest.checked_duration_since(now) {
            select_biased! {
                recv(io.updates) -> update => {
                    if let Some(exit) = drain_target_updates(&mut target, update.unwrap_or(None), io.updates) {
                        return Ok(exit);
                    }
                }
                recv(rig.closed) -> _ => return Err("display capture closed".into()),
                recv(io.win_events) -> ev => {
                    if let Ok(first) = ev {
                        let (_, saw_move) = drain_win_events(first, io.win_events);
                        if saw_move || is_drag_active() {
                            motion_until = Instant::now() + MOTION_TAIL;
                            apply_rate_mode(&rig.session, &mut mode, RateMode::Realtime);
                        }
                    }
                }
                default(delay) => {}
            }
        }
        let mut newest = None;
        let mut relevant = !rig.dirty || serial == 0;
        for _ in 0..MAX_DRAIN_FRAMES {
            let Ok(frame) = rig.session.pool.TryGetNextFrame() else {
                break;
            };
            let content = frame.ContentSize().map_err(win_error)?;
            if content != size {
                return Err("capture dimensions changed".into());
            }
            relevant |= rig.dirty && changed(&frame, crop).unwrap_or(true);
            newest = Some(AcquiredWgcFrame {
                frame,
                width: size.Width as u32,
                height: size.Height as u32,
                seq: serial,
            });
        }
        let Some(frame) = newest else { continue };
        let content_active = relevant && serial > 0 && last_change.elapsed() < ACTIVE_CONTENT_TAIL;
        let next_mode = select_rate_mode(Instant::now() < motion_until || is_drag_active(), content_active);
        apply_rate_mode(&rig.session, &mut mode, next_mode);
        if !relevant {
            continue;
        }
        last_change = Instant::now();
        earliest = mode
            .software_guard()
            .map_or(last_change, |guard| last_change + guard);
        if serial > 0
            && let Some(err) = io.surface.last_error()
        {
            return Err(err);
        }
        let source = frame.texture()?;
        let texture = match plan {
            CopyPlan::Direct { crop } => rig.bridge.import_slice_rect(&rig.context, &source, 0, crop)?,
            CopyPlan::Padded { src, dst, dst_size } => {
                let tex = ensure_bgra_texture(&rig.device, &mut staging, dst_size)?;
                copy_and_clamp_edges(&rig.context, &source, tex, src, dst, dst_size);
                rig.bridge.import_slice(&rig.context, tex, 0)?
            }
        };
        serial += 1;
        io.surface.push_shared(texture, serial)?;
    }
}

pub(super) fn stream(
    target: Target,
    source: Source,
    updates: &Receiver<Option<Target>>,
    win_events: &Receiver<BackdropWinEventKind>,
    surface: &NativeSurface,
) -> Result<StreamExit, String> {
    let io = StreamIo {
        updates,
        win_events,
        surface,
    };
    if target.allow_screenshots {
        return run_persistent_window_compositor(target, io);
    }
    match source.open(target)? {
        OpenedSource::Monitor { item, size, plan } => {
            let rig = setup_capture_rig(item, size)?;
            run_monitor_stream(target, rig, size, plan, io)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_services::live_window_capture::dock::crop::{crop_rect, plan_monitor_copy};
    use windows::Win32::Foundation::RECT;

    #[test]
    fn monitor_copy_preserves_parent_pixels_when_reserved_canvas_crosses_either_edge() {
        let mut monitor = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let mut target = Target {
            allow_screenshots: false,
            pos: (1464, 170),
            size: (468, 259),
            monitor_anchor: Some([1464, 170, 1732, 429]),
            hwnd: 1,
            active: true,
            lens: [1464, 170, 1732, 429],
        };
        let size = (1920, 1080);
        let plan = |t, m| plan_monitor_copy(t, m, size);
        assert_eq!(
            plan(target, monitor),
            Some(CopyPlan::Padded {
                src: [1464, 170, 456, 259],
                dst: [0, 0],
                dst_size: [468, 259],
            })
        );
        assert_eq!(plan(Target { monitor_anchor: None, ..target }, monitor), None);
        target.size.0 = 440;
        assert_eq!(plan(target, monitor), Some(CopyPlan::Direct { crop: [1464, 170, 440, 259] }));

        monitor.left = -1920;
        monitor.right = 0;
        target.pos.0 = -1932;
        target.monitor_anchor = Some([-1760, 170, -1492, 429]);
        assert_eq!(
            plan(target, monitor),
            Some(CopyPlan::Padded {
                src: [0, 170, 428, 259],
                dst: [12, 0],
                dst_size: [440, 259],
            })
        );
        let old = target;
        target.monitor_anchor = Some([-1932, 170, -1664, 429]);
        assert!(!same_capture_session(old, target));
        assert_eq!(plan(target, monitor), None);
    }

    #[test]
    fn screen_crop_and_damage_use_monitor_local_physical_pixels() {
        let target = Target {
            hwnd: 1,
            active: true,
            allow_screenshots: true,
            pos: (-1440, 860),
            size: (900, 220),
            lens: [-1400, 960, -580, 1070],
            monitor_anchor: None,
        };
        let crop = crop_rect(target, (-1920, 0), (1920, 1080)).unwrap();
        assert_eq!(crop, [480, 860, 900, 220]);
        assert!(crop_rect(target, (0, 0), (1920, 1080)).is_none());
        let mut damage = RectInt32 {
            X: 0,
            Y: 860,
            Width: 480,
            Height: 1,
        };
        assert!(!intersects(crop, damage));
        damage.Width += 1;
        assert!(intersects(crop, damage));
        damage.Y = 1080;
        assert!(!intersects(crop, damage));
    }

    #[test]
    fn rate_mode_disables_software_sleep_during_window_motion() {
        assert_eq!(select_rate_mode(true, false), RateMode::Realtime);
        assert_eq!(RateMode::Realtime.min_interval().Duration, 0);
        assert!(RateMode::Realtime.software_guard().is_none());
        assert_eq!(select_rate_mode(false, true), RateMode::Active60);
        assert_eq!(select_rate_mode(false, false), RateMode::Idle20);
        assert!(RateMode::Idle15.min_interval().Duration > RateMode::Idle20.min_interval().Duration);
        assert!(RateMode::Idle20.min_interval().Duration > RateMode::Active60.min_interval().Duration);
        // The content tail must be shorter than the idle cadence so idle mode cannot
        // self-sustain Active60. (`TimeSpan::Duration` is in 100-nanosecond ticks.)
        assert!(
            ACTIVE_CONTENT_TAIL
                < Duration::from_nanos(RateMode::Idle20.min_interval().Duration as u64 * 100)
        );
    }
}
