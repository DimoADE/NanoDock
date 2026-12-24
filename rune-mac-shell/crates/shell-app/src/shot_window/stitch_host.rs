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

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::{App, AppHandle, AppSpec, Cx, El, WindowHandle, WindowOptions, WindowSpec};
use shell_capture::{
    ExportFormat, GdiRegionCapturer, RgbaBuffer, ScrollStitcher, SelectionRect, StitchUpdate,
    copy_image_to_clipboard, default_save_directory, encode_image, format_file_name,
    save_image_to_file,
};
use shell_compositor::{
    configure_home_indicator_window, configure_hud_overlay_window, position_window_px,
};
use shell_ui::shot::{
    STITCH_TOOLBAR_WIN_H_DIP, STITCH_TOOLBAR_WIN_W_DIP, ShotRectDip, ShotStitchCallbacks,
    ShotStitchDirection, ShotStitchState, ShotStitchToolbarState, compute_stitch_preview_rect,
    compute_stitch_toolbar_placement, shot_stitch_toolbar_view, shot_stitch_view,
};
use shell_win32::{MonitorTopology, NanoShotPreferences};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, HWND_TOPMOST, MSG, PostThreadMessageW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowDisplayAffinity,
    SetWindowPos, WDA_EXCLUDEFROMCAPTURE, WM_HOTKEY, WM_QUIT,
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
    pub(crate) on_pin: ShotImageWithItemsCallback,
    pub(crate) on_export_done: Arc<dyn Fn(RgbaBuffer, bool, Option<PathBuf>) + Send + Sync>,
    pub(crate) on_history_changed: Arc<dyn Fn() + Send + Sync>,
    pub(crate) read_prefs: Arc<dyn Fn() -> NanoShotPreferences + Send + Sync>,
}

struct MonitorOverlayBounds {
    origin_px: (i32, i32),
    size_px: (u32, u32),
    viewport_dip: (f32, f32),
    selection_dip: ShotRectDip,
    dpi_scale: f32,
}

struct ActiveStitchSession {
    hwnd: isize,
    window_handle: Option<WindowHandle>,
    app_handle: AppHandle<ShotStitchState>,
    toolbar_hwnd: isize,
    toolbar_window_handle: Option<WindowHandle>,
    toolbar_app_handle: AppHandle<ShotStitchToolbarState>,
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
        let (toolbar_app, tb_origin_px, tb_size_px) =
            self.build_toolbar_app(rect, &bounds, dark, reduce_tp, locale);
        let toolbar_app_handle = toolbar_app.handle();

        let stop = Arc::new(AtomicBool::new(false));
        let hotkey_tid = Arc::new(AtomicU32::new(0));
        let stitcher: Arc<Mutex<Option<ScrollStitcher>>> = Arc::new(Mutex::new(None));

        {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(ActiveStitchSession {
                hwnd: 0,
                window_handle: None,
                app_handle: app_handle.clone(),
                toolbar_hwnd: 0,
                toolbar_window_handle: None,
                toolbar_app_handle,
                hotkey_tid: Arc::clone(&hotkey_tid),
                stop: Arc::clone(&stop),
                stitcher: Arc::clone(&stitcher),
            });
        }

        let gen_id = STITCH_WINDOW_GEN.fetch_add(1, Ordering::Relaxed);
        let Some(wh) = self.open_overlay_window(gen_id, app, bounds.origin_px, bounds.size_px)
        else {
            return;
        };
        let Some(tb_wh) = self.open_toolbar_window(gen_id, toolbar_app, tb_origin_px, tb_size_px)
        else {
            wh.close();
            return;
        };
        let _ = (wh, tb_wh);

        spawn_stitch_hotkey_listener(Arc::downgrade(self), Arc::clone(&stop), hotkey_tid);
        spawn_stitch_worker(rect, stop, stitcher, app_handle);
    }

    fn build_toolbar_app(
        self: &Arc<Self>,
        rect: SelectionRect,
        bounds: &MonitorOverlayBounds,
        dark: bool,
        reduce_tp: bool,
        locale: shell_ui::UiLocale,
    ) -> (App<ShotStitchToolbarState>, (i32, i32), (u32, u32)) {
        let preview_rect = compute_stitch_preview_rect(
            bounds.selection_dip,
            bounds.viewport_dip.0,
            bounds.viewport_dip.1,
            rect.width().max(1),
            rect.height().max(1),
        );
        let placement = compute_stitch_toolbar_placement(
            bounds.selection_dip,
            preview_rect,
            bounds.viewport_dip.0,
            bounds.viewport_dip.1,
        );
        let scale = bounds.dpi_scale.clamp(0.5, 4.0);
        let tb_origin_px = (
            bounds.origin_px.0 + (placement.x_dip * scale).round() as i32,
            bounds.origin_px.1 + (placement.y_dip * scale).round() as i32,
        );
        let tb_size_px = (
            (STITCH_TOOLBAR_WIN_W_DIP * scale).round().max(160.0) as u32,
            (STITCH_TOOLBAR_WIN_H_DIP * scale).round().max(48.0) as u32,
        );

        let init_tb = ShotStitchToolbarState {
            hovered_button: None,
            tooltip_below: placement.tooltip_below,
            theme_dark: dark,
            reduce_transparency: reduce_tp,
            locale,
            callbacks: self.build_toolbar_callbacks(),
        };
        let tb_spec = AppSpec::new(
            "NanoShot Scroll Stitch Toolbar",
            (STITCH_TOOLBAR_WIN_W_DIP, STITCH_TOOLBAR_WIN_H_DIP),
            ShotStitchToolbarState::default,
            stitch_toolbar_host_view,
        );
        let tb_app = App::new(tb_spec)
            .compositor(macos_optical::OpticalCompositor::new())
            .frame_latency(1)
            .init(move || init_tb);
        (tb_app, tb_origin_px, tb_size_px)
    }

    fn build_toolbar_callbacks(self: &Arc<Self>) -> ShotStitchCallbacks {
        let w_cancel = Arc::downgrade(self);
        let w_save = Arc::downgrade(self);
        let w_pin = Arc::downgrade(self);
        let w_copy = Arc::downgrade(self);
        ShotStitchCallbacks {
            on_cancel: Some(Arc::new(move || {
                if let Some(h) = w_cancel.upgrade() {
                    h.close();
                }
            })),
            on_save: Some(Arc::new(move || {
                if let Some(h) = w_save.upgrade() {
                    h.finish_and_save_as();
                }
            })),
            on_pin: Some(Arc::new(move || {
                if let Some(h) = w_pin.upgrade() {
                    h.finish_and_pin();
                }
            })),
            on_copy: Some(Arc::new(move || {
                if let Some(h) = w_copy.upgrade() {
                    h.finish_and_copy();
                }
            })),
            ..ShotStitchCallbacks::default()
        }
    }

    fn open_overlay_window(
        self: &Arc<Self>,
        gen_id: u64,
        app: App<ShotStitchState>,
        origin_px: (i32, i32),
        size_px: (u32, u32),
    ) -> Option<WindowHandle> {
        let weak_host = Arc::downgrade(self);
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
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut() {
            sess.window_handle = Some(wh.clone());
            Some(wh)
        } else {
            drop(guard);
            wh.close();
            None
        }
    }

    fn open_toolbar_window(
        self: &Arc<Self>,
        gen_id: u64,
        app: App<ShotStitchToolbarState>,
        origin_px: (i32, i32),
        size_px: (u32, u32),
    ) -> Option<WindowHandle> {
        let weak_host = Arc::downgrade(self);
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
        let win_spec = WindowSpec::from_app(format!("nanoshot_stitch_tb_{gen_id}"), app)
            .options(opts)
            .on_created(move |wh| {
                if let Some(host) = weak_host.upgrade()
                    && let Some(hwnd) = extract_win32_hwnd(&wh)
                {
                    host.attach_toolbar_hwnd(hwnd, origin_px, size_px);
                }
            });
        let wh = rune::open_window(win_spec);
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut() {
            sess.toolbar_window_handle = Some(wh.clone());
            Some(wh)
        } else {
            drop(guard);
            wh.close();
            None
        }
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
        let tb_hwnd = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sess) = guard.as_mut() {
                sess.hwnd = hwnd;
                sess.toolbar_hwnd
            } else {
                0
            }
        };
        if tb_hwnd != 0 {
            unsafe {
                let _ = SetWindowPos(
                    HWND(tb_hwnd as *mut _),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        }
    }

    fn attach_toolbar_hwnd(&self, hwnd: isize, origin_px: (i32, i32), size_px: (u32, u32)) {
        self.runtime.register_own_hwnd(hwnd);
        // Non-activating topmost clickable tool window (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW |
        // WS_EX_TOPMOST`, NO `WS_EX_TRANSPARENT`) so the 4 icon buttons receive clicks without
        // stealing focus from the scrolling app, while WDA_EXCLUDEFROMCAPTURE keeps it out of
        // captured scroll frames.
        let _ = configure_home_indicator_window(hwnd);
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
                Some(HWND_TOPMOST),
                origin_px.0,
                origin_px.1,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            );
        }
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut() {
            sess.toolbar_hwnd = hwnd;
        }
    }

    fn finish_and_copy(&self) {
        let Some(img) = self.take_final_image_and_close() else {
            return;
        };
        let prefs = (self.hooks.read_prefs)();
        let on_done = Arc::clone(&self.hooks.on_export_done);
        let on_hist = Arc::clone(&self.hooks.on_history_changed);
        submit_mta(move || {
            let copied = copy_image_to_clipboard(&img).is_ok();
            let saved_path = if prefs.copy_also_saves {
                let opts = export_options_from_prefs(&prefs);
                save_image_to_file(&img, &opts).ok()
            } else {
                None
            };
            persist_history(&img, &[], None, "", prefs.history_limit);
            on_hist();
            if copied || saved_path.is_some() {
                on_done(img, copied, saved_path);
            }
        });
    }

    fn finish_and_pin(&self) {
        let Some(img) = self.take_final_image_and_close() else {
            return;
        };
        let prefs = (self.hooks.read_prefs)();
        let on_pin = Arc::clone(&self.hooks.on_pin);
        let on_hist = Arc::clone(&self.hooks.on_history_changed);
        let hist_img = img.clone();
        submit_mta(move || {
            persist_history(&hist_img, &[], None, "", prefs.history_limit);
            on_hist();
        });
        on_pin(img, Vec::new(), None, None);
    }

    fn finish_and_save_as(&self) {
        let Some(img) = self.take_final_image_and_close() else {
            return;
        };
        let prefs = (self.hooks.read_prefs)();
        let runtime = Arc::clone(&self.runtime);
        let on_done = Arc::clone(&self.hooks.on_export_done);
        let on_hist = Arc::clone(&self.hooks.on_history_changed);
        let _ = std::thread::Builder::new()
            .name("nanoshot-stitch-save-as".into())
            .spawn(move || {
                let initial_dir = if prefs.save_directory.trim().is_empty() {
                    default_save_directory()
                } else {
                    PathBuf::from(prefs.save_directory.trim())
                };
                let unix_secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let default_fmt = match prefs.image_format {
                    1 => ExportFormat::Jpeg,
                    2 => ExportFormat::WebP,
                    _ => ExportFormat::Png,
                };
                let default_name =
                    format_file_name("NanoShot_Scroll_{YYYYMMDD}_{HHMMSS}", unix_secs, default_fmt);
                let Some(dest_path) =
                    runtime.pick_shot_save_file(Some(initial_dir), &default_name, prefs.image_format)
                else {
                    return;
                };
                let fmt = export_format_from_path(&dest_path, default_fmt);
                let Ok(bytes) = encode_image(&img, fmt, prefs.jpeg_quality.clamp(60, 100)) else {
                    return;
                };
                if let Some(parent) = dest_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&dest_path, bytes).is_ok() {
                    persist_history(&img, &[], None, "", prefs.history_limit);
                    on_hist();
                    on_done(img, false, Some(dest_path));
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

impl Drop for StitchSessionHost {
    fn drop(&mut self) {
        self.close();
    }
}

fn export_format_from_path(path: &Path, fallback: ExportFormat) -> ExportFormat {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => ExportFormat::Jpeg,
        Some("webp") => ExportFormat::WebP,
        Some("png") => ExportFormat::Png,
        _ => fallback,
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
    sess.toolbar_app_handle.update(|st, _| {
        st.hovered_button = None;
    });
    if let Some(tb_wh) = sess.toolbar_window_handle.take() {
        tb_wh.close();
    }
    if sess.toolbar_hwnd != 0 {
        runtime.unregister_own_hwnd(sess.toolbar_hwnd);
        sess.toolbar_hwnd = 0;
    }
    if let Some(wh) = sess.window_handle.take() {
        wh.close();
    }
    if sess.hwnd != 0 {
        runtime.unregister_own_hwnd(sess.hwnd);
        sess.hwnd = 0;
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
                            host.finish_and_copy();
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
        dpi_scale: scale,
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

fn stitch_toolbar_host_view(
    state: &ShotStitchToolbarState,
    _cx: &mut Cx<ShotStitchToolbarState>,
) -> El {
    shot_stitch_toolbar_view(state)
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
