//! Full-viewport click-through vertical scroll-stitching host (`StitchSessionHost`).
//!
//! Workflow:
//! 1. Reuses the exact user-selected capture rectangle `rect` on its monitor with zero shift:
//!    opens a single click-through (`WS_EX_TRANSPARENT`) and capture-excluded
//!    (`WDA_EXCLUDEFROMCAPTURE`) fullscreen overlay rendering the outer dim mask, the exact
//!    selection border, and a pure auto-growing stitched preview image immediately beside the
//!    selection (right side by default, flipping to the left when right space is insufficient).
//! 2. Mouse wheel input passes straight through the selection cutout to the underlying scrolling
//!    window; a background worker captures frames and stitches vertical scroll increments in real
//!    time (vertical only — horizontal scroll stitching is not supported).
//! 3. Session-scoped Win32 `RegisterHotKey` bindings handle `Esc` (exit/cancel) and `Enter` (save)
//!    reliably even while focus remains on the scrolling target app.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::{App, AppHandle, AppSpec, Cx, El, WindowHandle, WindowOptions, WindowSpec};
use shell_capture::{
    GdiRegionCapturer, RgbaBuffer, ScrollStitcher, SelectionRect, StitchUpdate,
    save_image_to_file,
};
use shell_compositor::{configure_hud_overlay_window, position_window_px};
use shell_ui::shot::{
    ShotRectDip, ShotStitchCallbacks, ShotStitchDirection, ShotStitchState, shot_stitch_view,
};
use shell_win32::{MonitorTopology, NanoShotPreferences};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PostThreadMessageW, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowDisplayAffinity, SetWindowPos,
    WDA_EXCLUDEFROMCAPTURE, WM_HOTKEY, WM_QUIT,
};

use crate::app::bootstrap::extract_win32_hwnd;
use crate::os_services::thread_pool::submit_mta;
use crate::state::ShellRuntime;

use super::capture_bridge::{
    ShotImageWithItemsCallback, export_options_from_prefs, rgba_buffer_into_pixels,
};
use super::overlay_sync::persist_history;

const STITCH_POLL_INTERVAL_MS: u64 = 65;
const STITCH_MAX_HEIGHT_PX: u32 = 24_000;
const STITCH_PREVIEW_MAX_W_PX: u32 = 420;
const STITCH_PREVIEW_MAX_H_PX: u32 = 1600;
const HOTKEY_ID_ESC: i32 = 0x5301;
const HOTKEY_ID_ENTER: i32 = 0x5302;

static STITCH_WINDOW_GEN: AtomicU64 = AtomicU64::new(1);

/// Host callbacks connecting scroll-stitching outputs to `NanoShotController`.
#[derive(Clone)]
pub(crate) struct StitchHostHooks {
    #[allow(dead_code)]
    pub(crate) on_pin: ShotImageWithItemsCallback,
    pub(crate) on_export_done: Arc<dyn Fn(RgbaBuffer, bool, Option<PathBuf>) + Send + Sync>,
    pub(crate) read_prefs: Arc<dyn Fn() -> NanoShotPreferences + Send + Sync>,
}

struct MonitorOverlayBounds {
    origin_px: (i32, i32),
    size_px: (u32, u32),
    viewport_dip: (f32, f32),
    selection_dip: ShotRectDip,
}

struct ActiveStitchSession {
    hwnd: isize,
    window_handle: Option<WindowHandle>,
    app_handle: AppHandle<ShotStitchState>,
    hotkey_tid: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    stitcher: Arc<Mutex<Option<ScrollStitcher>>>,
}

/// Manages one active full-viewport vertical mouse-wheel-driven scroll-stitching session.
pub(crate) struct StitchSessionHost {
    runtime: Arc<ShellRuntime>,
    hooks: StitchHostHooks,
    active: Mutex<Option<ActiveStitchSession>>,
}

impl StitchSessionHost {
    pub(crate) fn new(runtime: Arc<ShellRuntime>, hooks: StitchHostHooks) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            hooks,
            active: Mutex::new(None),
        })
    }

    /// Starts a new vertical scroll-stitching session on the monitor containing `rect`.
    pub(crate) fn start_on_ui_thread(self: &Arc<Self>, rect: SelectionRect) {
        self.close();
        let rect = rect.normalized();
        if rect.width() < 24 || rect.height() < 24 {
            return;
        }

        let bounds = compute_monitor_stitch_bounds(rect);
        let dark = self.runtime.effective_dark_theme();
        let reduce_tp = self.runtime.effective_reduce_transparency();
        let locale = self.runtime.locale();

        let initial_state = ShotStitchState {
            direction: ShotStitchDirection::Vertical,
            capturing: true,
            frame_count: 1,
            output_width: rect.width(),
            output_height: rect.height(),
            viewport_w_dip: bounds.viewport_dip.0,
            viewport_h_dip: bounds.viewport_dip.1,
            selection_dip: Some(bounds.selection_dip),
            thumbnail: None,
            status_text: String::new(),
            theme_dark: dark,
            reduce_transparency: reduce_tp,
            blur_percent: 25,
            use_external_backdrop: false,
            locale,
            callbacks: ShotStitchCallbacks::default(),
        };

        let app_spec = AppSpec::new(
            "NanoShot Scroll Stitch",
            bounds.viewport_dip,
            ShotStitchState::default,
            stitch_host_view,
        );
        let app = App::new(app_spec)
            .compositor(macos_optical::OpticalCompositor::new())
            .frame_latency(1)
            .init(move || initial_state);
        let app_handle = app.handle();

        let stop = Arc::new(AtomicBool::new(false));
        let hotkey_tid = Arc::new(AtomicU32::new(0));
        let stitcher: Arc<Mutex<Option<ScrollStitcher>>> = Arc::new(Mutex::new(None));

        {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(ActiveStitchSession {
                hwnd: 0,
                window_handle: None,
                app_handle: app_handle.clone(),
                hotkey_tid: Arc::clone(&hotkey_tid),
                stop: Arc::clone(&stop),
                stitcher: Arc::clone(&stitcher),
            });
        }

        let weak_host = Arc::downgrade(self);
        let gen_id = STITCH_WINDOW_GEN.fetch_add(1, Ordering::Relaxed);
        let origin_px = bounds.origin_px;
        let size_px = bounds.size_px;

        let opts = WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .always_on_top(true)
            .visible(true)
            .resizable(false)
            .position(origin_px)
            .physical_size(size_px)
            .min_size((0.0, 0.0))
            .windows(|w| {
                w.tool_window(true)
                    .no_activate(true)
                    .composition_topmost(true)
            });

        let win_spec = WindowSpec::from_app(format!("nanoshot_stitch_{gen_id}"), app)
            .options(opts)
            .on_created(move |wh| {
                if let Some(host) = weak_host.upgrade()
                    && let Some(hwnd) = extract_win32_hwnd(&wh)
                {
                    host.attach_overlay_hwnd(hwnd, origin_px, size_px);
                }
            });

        let wh = rune::open_window(win_spec);
        let should_close = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sess) = guard.as_mut() {
                sess.window_handle = Some(wh.clone());
                false
            } else {
                true
            }
        };
        if should_close {
            wh.close();
            return;
        }

        spawn_stitch_hotkey_listener(Arc::downgrade(self), Arc::clone(&stop), hotkey_tid);
        spawn_stitch_worker(rect, stop, stitcher, app_handle);
    }

    fn attach_overlay_hwnd(&self, hwnd: isize, origin_px: (i32, i32), size_px: (u32, u32)) {
        self.runtime.register_own_hwnd(hwnd);
        // Fullscreen click-through HUD style: wheel & pointer events pass straight through to
        // the scrolling app beneath, and WDA_EXCLUDEFROMCAPTURE hides mask/border/preview from
        // GdiRegionCapturer.
        let _ = configure_hud_overlay_window(hwnd);
        let _ = position_window_px(
            hwnd,
            origin_px.0,
            origin_px.1,
            size_px.0 as i32,
            size_px.1 as i32,
        );
        unsafe {
            let h = HWND(hwnd as *mut _);
            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
            let _ = SetWindowPos(
                h,
                None,
                origin_px.0,
                origin_px.1,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            );
        }
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut() {
            sess.hwnd = hwnd;
        }
    }

    fn finish_and_save(&self) {
        let image = self.take_final_image_and_close();
        let Some(img) = image else {
            return;
        };
        let prefs = (self.hooks.read_prefs)();
        let on_done = Arc::clone(&self.hooks.on_export_done);
        submit_mta(move || {
            persist_history(&img, &[], None, "", prefs.history_limit);
            let opts = export_options_from_prefs(&prefs);
            if let Ok(path) = save_image_to_file(&img, &opts) {
                on_done(img, false, Some(path));
            }
        });
    }

    fn take_final_image_and_close(&self) -> Option<RgbaBuffer> {
        let mut taken = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        taken.stop.store(true, Ordering::Release);
        stop_hotkey_thread(&taken.hotkey_tid);
        let final_img = taken
            .stitcher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .map(|st| st.snapshot());
        close_stitch_session(&self.runtime, &mut taken);
        final_img
    }

    /// Cancels any active scroll-stitching session and destroys its fullscreen overlay window.
    pub(crate) fn close(&self) {
        let taken = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(mut sess) = taken {
            sess.stop.store(true, Ordering::Release);
            stop_hotkey_thread(&sess.hotkey_tid);
            close_stitch_session(&self.runtime, &mut sess);
        }
    }
}

fn stop_hotkey_thread(tid_slot: &AtomicU32) {
    let tid = tid_slot.swap(0, Ordering::AcqRel);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn close_stitch_session(runtime: &ShellRuntime, sess: &mut ActiveStitchSession) {
    sess.app_handle.update(|st, _| {
        st.thumbnail = None;
    });
    if let Some(wh) = sess.window_handle.take() {
        wh.close();
    }
    if sess.hwnd != 0 {
        runtime.unregister_own_hwnd(sess.hwnd);
    }
}

/// Spawns a tiny session-scoped Win32 message-loop thread that captures `Esc` (exit) and `Enter`
/// (save) globally via `RegisterHotKey`, ensuring both keys work reliably while the user scrolls
/// another application with the mouse wheel.
fn spawn_stitch_hotkey_listener(
    weak_host: std::sync::Weak<StitchSessionHost>,
    stop: Arc<AtomicBool>,
    tid_slot: Arc<AtomicU32>,
) {
    let _ = std::thread::Builder::new()
        .name("nanoshot-stitch-keys".into())
        .spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            if stop.load(Ordering::Acquire) {
                return;
            }
            tid_slot.store(tid, Ordering::Release);
            let esc_ok = unsafe {
                RegisterHotKey(None, HOTKEY_ID_ESC, MOD_NOREPEAT, u32::from(VK_ESCAPE.0))
            }
            .is_ok();
            let enter_ok = unsafe {
                RegisterHotKey(None, HOTKEY_ID_ENTER, MOD_NOREPEAT, u32::from(VK_RETURN.0))
            }
            .is_ok();

            let mut msg = MSG::default();
            while !stop.load(Ordering::Acquire) {
                let status = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
                if status <= 0 {
                    break;
                }
                if msg.message == WM_HOTKEY {
                    let id = msg.wParam.0 as i32;
                    if id == HOTKEY_ID_ESC {
                        if let Some(host) = weak_host.upgrade() {
                            host.close();
                        }
                        break;
                    }
                    if id == HOTKEY_ID_ENTER {
                        if let Some(host) = weak_host.upgrade() {
                            host.finish_and_save();
                        }
                        break;
                    }
                }
            }

            if esc_ok {
                unsafe {
                    let _ = UnregisterHotKey(None, HOTKEY_ID_ESC);
                }
            }
            if enter_ok {
                unsafe {
                    let _ = UnregisterHotKey(None, HOTKEY_ID_ENTER);
                }
            }
            let _ = tid_slot.compare_exchange(tid, 0, Ordering::AcqRel, Ordering::Acquire);
        });
}

/// Passively captures the selected region at ~15 Hz as the user scrolls downward with their mouse
/// wheel, stitching newly revealed vertical slices and growing the live side preview image.
fn spawn_stitch_worker(
    rect: SelectionRect,
    stop: Arc<AtomicBool>,
    stitcher_slot: Arc<Mutex<Option<ScrollStitcher>>>,
    app_handle: AppHandle<ShotStitchState>,
) {
    submit_mta(move || {
        // Allow the frozen capture overlay to vanish cleanly before grabbing frame 0.
        std::thread::sleep(Duration::from_millis(60));
        if stop.load(Ordering::Acquire) {
            return;
        }
        let Ok(mut capturer) = GdiRegionCapturer::new(rect) else {
            return;
        };
        let Ok(first) = capturer.capture_rgba(false) else {
            return;
        };
        let first_stitcher = ScrollStitcher::new(&first);
        let first_thumb = rgba_buffer_into_pixels(
            first_stitcher.render_thumbnail(STITCH_PREVIEW_MAX_W_PX, STITCH_PREVIEW_MAX_H_PX),
        );
        let (init_w, init_h) = (first.width, first.height);
        *stitcher_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(first_stitcher);
        app_handle.update(move |st, _| {
            st.output_width = init_w;
            st.output_height = init_h;
            st.frame_count = 1;
            st.thumbnail = first_thumb;
        });

        while !stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(STITCH_POLL_INTERVAL_MS));
            if stop.load(Ordering::Acquire) {
                break;
            }
            let Ok(frame) = capturer.capture_rgba(false) else {
                continue;
            };

            let update = {
                let mut guard = stitcher_slot.lock().unwrap_or_else(|e| e.into_inner());
                let Some(st) = guard.as_mut() else {
                    break;
                };
                if st.total_height() >= STITCH_MAX_HEIGHT_PX {
                    None
                } else {
                    match st.add_frame(&frame) {
                        StitchUpdate::Appended { .. } => {
                            let preview = st.render_thumbnail(
                                STITCH_PREVIEW_MAX_W_PX,
                                STITCH_PREVIEW_MAX_H_PX,
                            );
                            Some((
                                st.stitched_frames(),
                                (st.total_width(), st.total_height()),
                                rgba_buffer_into_pixels(preview),
                            ))
                        }
                        StitchUpdate::Unchanged
                        | StitchUpdate::NoOverlap
                        | StitchUpdate::SizeMismatch => None,
                    }
                }
            };

            if let Some((frames, (ow, oh), thumb)) = update {
                app_handle.update(move |st, _| {
                    st.frame_count = frames;
                    st.output_width = ow;
                    st.output_height = oh;
                    if thumb.is_some() {
                        st.thumbnail = thumb;
                    }
                });
            }
        }
    });
}

fn compute_monitor_stitch_bounds_from_metrics(
    rect: SelectionRect,
    mon_origin: (i32, i32),
    mon_size: (i32, i32),
    scale: f32,
) -> MonitorOverlayBounds {
    let scale = scale.clamp(0.5, 4.0);
    let mon_w_px = mon_size.0.max(1);
    let mon_h_px = mon_size.1.max(1);
    let vw = (mon_w_px as f32 / scale).max(1.0);
    let vh = (mon_h_px as f32 / scale).max(1.0);

    // Exact same virtual-phys -> monitor-DIP projection as OverlaySessionHost so the selection
    // frame and outer dim mask never shift by even a single pixel.
    let sel_x = (rect.left - mon_origin.0) as f32 / scale;
    let sel_y = (rect.top - mon_origin.1) as f32 / scale;
    let sel_w = rect.width() as f32 / scale;
    let sel_h = rect.height() as f32 / scale;

    MonitorOverlayBounds {
        origin_px: mon_origin,
        size_px: (mon_w_px as u32, mon_h_px as u32),
        viewport_dip: (vw, vh),
        selection_dip: ShotRectDip::new(sel_x, sel_y, sel_w, sel_h),
    }
}

fn compute_monitor_stitch_bounds(rect: SelectionRect) -> MonitorOverlayBounds {
    let topo = MonitorTopology::enumerate_live();
    let cx = rect.left + (rect.width() as i32) / 2;
    let cy = rect.top + (rect.height() as i32) / 2;
    let target = topo
        .monitor_at_point(cx, cy)
        .or_else(|| topo.monitor_at_point(rect.left, rect.top))
        .or_else(|| topo.primary());
    let Some(desc) = target else {
        return compute_monitor_stitch_bounds_from_metrics(rect, (0, 0), (1920, 1080), 1.0);
    };
    compute_monitor_stitch_bounds_from_metrics(
        rect,
        desc.metrics.origin_phys,
        desc.metrics.size_phys,
        desc.metrics.scale,
    )
}

fn stitch_host_view(state: &ShotStitchState, _cx: &mut Cx<ShotStitchState>) -> El {
    shot_stitch_view(state)
}

#[cfg(test)]
mod tests {
    use shell_ui::shot::compute_stitch_preview_rect;

    use super::*;

    #[test]
    fn monitor_bounds_preserve_exact_selection_dip_and_preview_grows_beside_selection() {
        let sel_phys = SelectionRect::new(300, 180, 1200, 780);
        let bounds = compute_monitor_stitch_bounds_from_metrics(sel_phys, (0, 0), (2880, 1620), 1.5);
        assert_eq!(bounds.origin_px, (0, 0));
        assert_eq!(bounds.size_px, (2880, 1620));
        assert!((bounds.selection_dip.x - 200.0).abs() < 0.01);
        assert!((bounds.selection_dip.y - 120.0).abs() < 0.01);
        assert!((bounds.selection_dip.width - 600.0).abs() < 0.01);
        assert!((bounds.selection_dip.height - 400.0).abs() < 0.01);

        // Initial preview sits to the right and grows taller as output_height increases.
        let p1 = compute_stitch_preview_rect(
            bounds.selection_dip,
            bounds.viewport_dip.0,
            bounds.viewport_dip.1,
            900,
            600,
        );
        let p2 = compute_stitch_preview_rect(
            bounds.selection_dip,
            bounds.viewport_dip.0,
            bounds.viewport_dip.1,
            900,
            1800,
        );
        assert!(p1.x > bounds.selection_dip.right());
        assert!(p2.height > p1.height);

        // When selection sits near right edge, preview flips cleanly to the left side.
        let right_edge_sel = ShotRectDip::new(1100.0, 120.0, 780.0, 420.0);
        let p_left = compute_stitch_preview_rect(right_edge_sel, 1920.0, 1080.0, 780, 1400);
        assert!(p_left.right() < right_edge_sel.x);
    }
}
