//! Floating Nano Liquid Glass region screen-recording host (`RecordSessionHost`).
//!
//! Spawns a borderless Liquid Glass recording control capsule (excluded from capture via
//! `WDA_EXCLUDEFROMCAPTURE`), optionally spawns the click-through Key/Mouse HUD overlay, and runs
//! `GdiRegionCapturer` + `Mp4Recorder` (H.264 + WASAPI audio) or `GifRecorder` (GIF89a) on a
//! dedicated background thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rune::{
    App, AppHandle, AppSpec, Cx, El, Key, KeyEvent, Spring, Tx, WindowHandle, WindowOptions,
    WindowSpec, el,
};
use shell_capture::{
    AudioSource, GdiRegionCapturer, GifRecorder, Mp4Recorder, RecordConfig, RecordFormat,
    RgbaBuffer, SelectionRect,
};
use shell_compositor::{configure_spotlight_window, position_window_px};
use shell_ui::shot::{
    SHOT_RECORD_COUNTDOWN_PRESETS, SHOT_RECORD_FPS_PRESETS, ShotRecordAudio, ShotRecordCallbacks,
    ShotRecordFormat, ShotRecordState, shot_record_view,
};
use shell_win32::{MonitorTopology, NanoShotPreferences};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PostThreadMessageW, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowDisplayAffinity, SetWindowPos, WDA_EXCLUDEFROMCAPTURE,
    WM_HOTKEY, WM_QUIT,
};

use crate::app::bootstrap::extract_win32_hwnd;
use crate::state::ShellRuntime;

use super::overlay_sync::{
    bgra_to_rgba_buffer, persist_recording_history, resolve_record_save_directory,
};
use super::record_border::{ActiveRecordBorder, RecordBorderVisualState};
use super::record_hud::ActiveRecordHud;

const RECORD_BAR_W_DIP: f32 = 680.0;
const RECORD_BAR_H_DIP: f32 = 74.0;
const HOTKEY_ID_RECORD_ESC: i32 = 0x5311;

static RECORD_WINDOW_GEN: AtomicU64 = AtomicU64::new(1);

/// Host callbacks connecting recording completion events to `NanoShotController`.
#[derive(Clone)]
pub(crate) struct RecordHostHooks {
    pub(crate) on_recording_saved: Arc<dyn Fn(PathBuf, u32, u32, f32) + Send + Sync>,
    pub(crate) on_history_changed: Arc<dyn Fn() + Send + Sync>,
    pub(crate) on_set_record_save_dir: Arc<dyn Fn(PathBuf) + Send + Sync>,
    pub(crate) read_prefs: Arc<dyn Fn() -> NanoShotPreferences + Send + Sync>,
}

struct ActiveRecordSession {
    rect: SelectionRect,
    dpi_scale: f32,
    hwnd: isize,
    window_handle: Option<WindowHandle>,
    app_handle: AppHandle<ShotRecordState>,
    hud: Option<ActiveRecordHud>,
    border: Option<ActiveRecordBorder>,
    border_state: RecordBorderVisualState,
    format: ShotRecordFormat,
    fps_idx: usize,
    countdown_idx: usize,
    audio: ShotRecordAudio,
    include_cursor: bool,
    show_hud: bool,
    show_selection_border: bool,
    save_dir_override: Option<PathBuf>,
    running_stop: Option<Arc<AtomicBool>>,
    running_save: Option<Arc<AtomicBool>>,
    running_paused: Option<Arc<AtomicBool>>,
    hotkey_stop: Arc<AtomicBool>,
    hotkey_tid: Arc<AtomicU32>,
}

/// Manages one active NanoShot region screen-recording session.
pub(crate) struct RecordSessionHost {
    runtime: Arc<ShellRuntime>,
    hooks: RecordHostHooks,
    active: Mutex<Option<ActiveRecordSession>>,
}

impl RecordSessionHost {
    pub(crate) fn new(runtime: Arc<ShellRuntime>, hooks: RecordHostHooks) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            hooks,
            active: Mutex::new(None),
        })
    }

    /// Opens the floating Liquid Glass region recording control bar for `rect` on the UI thread.
    pub(crate) fn start_on_ui_thread(self: &Arc<Self>, rect: SelectionRect) {
        self.close();
        let rect = rect.normalized();
        if rect.width() < 24 || rect.height() < 24 {
            return;
        }

        let prefs = (self.hooks.read_prefs)();
        let (origin_px, size_px, dpi_scale) = compute_record_bar_placement(rect);
        let format = if prefs.record_format == 1 {
            ShotRecordFormat::Gif
        } else {
            ShotRecordFormat::Mp4
        };
        let fps_idx = fps_to_idx(prefs.record_fps);
        let countdown_idx = countdown_to_idx(prefs.record_delay_secs);
        let audio = match prefs.record_audio_source {
            1 => ShotRecordAudio::System,
            2 => ShotRecordAudio::Mic,
            3 => ShotRecordAudio::Both,
            _ => ShotRecordAudio::None,
        };
        let include_cursor = prefs.record_show_cursor;
        let show_hud = prefs.record_show_input_hud;
        let show_selection_border = prefs.record_show_selection_border;
        let save_dir_display = resolve_record_save_directory(&prefs)
            .to_string_lossy()
            .into_owned();

        let initial_state = ShotRecordState {
            recording: false,
            paused: false,
            countdown_remaining: 0,
            elapsed_secs: 0.0,
            frame_count: 0,
            format,
            fps_idx,
            countdown_idx,
            audio,
            include_cursor,
            show_hud,
            region_w: rect.width(),
            region_h: rect.height(),
            save_dir_display,
            save_dir_hovered: false,
            status_text: String::new(),
            theme_dark: self.runtime.effective_dark_theme(),
            reduce_transparency: self.runtime.effective_reduce_transparency(),
            locale: self.runtime.locale(),
            callbacks: self.build_callbacks(),
        };

        let app_spec = AppSpec::new(
            "NanoShot Recorder",
            (RECORD_BAR_W_DIP, RECORD_BAR_H_DIP),
            ShotRecordState::default,
            record_host_view,
        );
        let app = App::new(app_spec)
            .compositor(macos_optical::OpticalCompositor::new())
            .frame_latency(1)
            .init(move || initial_state);
        let app_handle = app.handle();

        let hotkey_stop = Arc::new(AtomicBool::new(false));
        let hotkey_tid = Arc::new(AtomicU32::new(0));
        {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(ActiveRecordSession {
                rect,
                dpi_scale,
                hwnd: 0,
                window_handle: None,
                app_handle,
                hud: None,
                border: None,
                border_state: RecordBorderVisualState::Idle,
                format,
                fps_idx,
                countdown_idx,
                audio,
                include_cursor,
                show_hud,
                show_selection_border,
                save_dir_override: None,
                running_stop: None,
                running_save: None,
                running_paused: None,
                hotkey_stop: Arc::clone(&hotkey_stop),
                hotkey_tid: Arc::clone(&hotkey_tid),
            });
        }

        let weak_host = Arc::downgrade(self);
        let gen_id = RECORD_WINDOW_GEN.fetch_add(1, Ordering::Relaxed);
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
                    .no_activate(false)
                    .composition_topmost(true)
            });

        let win_spec = WindowSpec::from_app(format!("nanoshot_record_{gen_id}"), app)
            .options(opts)
            .on_created(move |wh| {
                if let Some(host) = weak_host.upgrade()
                    && let Some(hwnd) = extract_win32_hwnd(&wh)
                {
                    if host.attach_hwnd(hwnd, origin_px, size_px) {
                        wh.focus();
                    } else {
                        wh.close();
                    }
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
            hotkey_stop.store(true, Ordering::Release);
            wh.close();
            return;
        }
        spawn_record_esc_listener(Arc::downgrade(self), hotkey_stop, hotkey_tid);
    }

    fn attach_hwnd(&self, hwnd: isize, origin_px: (i32, i32), size_px: (u32, u32)) -> bool {
        let border_launch = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_mut() else {
                return false;
            };
            sess.hwnd = hwnd;
            if sess.show_selection_border && sess.border.is_none() {
                Some((sess.rect, sess.border_state))
            } else {
                None
            }
        };

        self.runtime.register_own_hwnd(hwnd);
        let _ = configure_spotlight_window(hwnd);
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

        if let Some((rect, border_state)) = border_launch {
            let border = ActiveRecordBorder::start(
                Arc::clone(&self.runtime),
                rect,
                border_state,
                hwnd,
            );
            let mut stale_border = None;
            {
                let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(sess) = guard.as_mut()
                    && sess.hwnd == hwnd
                    && sess.show_selection_border
                    && sess.border.is_none()
                {
                    sess.border = Some(border);
                } else {
                    stale_border = Some(border);
                }
            }
            drop(stale_border);
        }
        true
    }

    fn build_callbacks(self: &Arc<Self>) -> ShotRecordCallbacks {
        let (w_fmt, w_fps, w_cd, w_aud) = (
            Arc::downgrade(self),
            Arc::downgrade(self),
            Arc::downgrade(self),
            Arc::downgrade(self),
        );
        let (w_cur, w_hud, w_dir, w_go, w_pause, w_cancel) = (
            Arc::downgrade(self),
            Arc::downgrade(self),
            Arc::downgrade(self),
            Arc::downgrade(self),
            Arc::downgrade(self),
            Arc::downgrade(self),
        );
        ShotRecordCallbacks {
            on_set_format: Some(Arc::new(move |fmt| {
                if let Some(h) = w_fmt.upgrade() { h.update_session(|s| s.format = fmt); }
            })),
            on_set_fps: Some(Arc::new(move |idx| {
                if let Some(h) = w_fps.upgrade() {
                    h.update_session(|s| s.fps_idx = idx.min(SHOT_RECORD_FPS_PRESETS.len() - 1));
                }
            })),
            on_set_countdown: Some(Arc::new(move |idx| {
                if let Some(h) = w_cd.upgrade() {
                    h.update_session(|s| s.countdown_idx = idx.min(SHOT_RECORD_COUNTDOWN_PRESETS.len() - 1));
                }
            })),
            on_set_audio: Some(Arc::new(move |audio| {
                if let Some(h) = w_aud.upgrade() { h.update_session(|s| s.audio = audio); }
            })),
            on_toggle_cursor: Some(Arc::new(move |enabled| {
                if let Some(h) = w_cur.upgrade() { h.update_session(|s| s.include_cursor = enabled); }
            })),
            on_toggle_hud: Some(Arc::new(move |enabled| {
                if let Some(h) = w_hud.upgrade() { h.update_session(|s| s.show_hud = enabled); }
            })),
            on_choose_save_dir: Some(Arc::new(move || {
                if let Some(h) = w_dir.upgrade() { h.choose_save_dir_async(); }
            })),
            on_start_or_stop: Some(Arc::new(move || {
                if let Some(h) = w_go.upgrade() { h.toggle_start_or_stop(); }
            })),
            on_toggle_pause: Some(Arc::new(move || {
                if let Some(h) = w_pause.upgrade() { h.toggle_pause(); }
            })),
            on_cancel: Some(Arc::new(move || {
                if let Some(h) = w_cancel.upgrade() { h.close(); }
            })),
        }
    }

    fn choose_save_dir_async(self: &Arc<Self>) {
        let initial_dir = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_ref() else {
                return;
            };
            if sess.running_stop.is_some() {
                return;
            }
            sess.save_dir_override
                .clone()
                .unwrap_or_else(|| resolve_record_save_directory(&(self.hooks.read_prefs)()))
        };
        let weak_host = Arc::downgrade(self);
        let runtime = Arc::clone(&self.runtime);
        let on_set_dir = Arc::clone(&self.hooks.on_set_record_save_dir);
        let _ = std::thread::Builder::new()
            .name("nanoshot-record-dir-pick".into())
            .spawn(move || {
                let Some(picked) = runtime.pick_shot_record_directory(Some(initial_dir)) else {
                    return;
                };
                let display = picked.to_string_lossy().into_owned();
                if let Some(host) = weak_host.upgrade() {
                    let mut guard = host.active.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(sess) = guard.as_mut() {
                        sess.save_dir_override = Some(picked.clone());
                        sess.app_handle.update(move |st, _| {
                            st.save_dir_display = display;
                        });
                    }
                }
                on_set_dir(picked);
            });
    }

    fn update_session(&self, f: impl FnOnce(&mut ActiveRecordSession)) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut() {
            f(sess);
        }
    }

    fn set_border_state(&self, state: RecordBorderVisualState) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut() {
            sess.border_state = state;
            if let Some(border) = sess.border.as_ref() {
                border.set_visual_state(state);
            }
        }
    }

    /// Applies live [`NanoShotPreferences`] updates (e.g. toggling the selection border) to any
    /// currently open recording session.
    pub(crate) fn sync_preferences(&self, prefs: &NanoShotPreferences) {
        let want_border = prefs.record_show_selection_border;
        let next_dir_display = resolve_record_save_directory(prefs)
            .to_string_lossy()
            .into_owned();
        let mut dropped_border: Option<ActiveRecordBorder> = None;
        let mut spawn_args: Option<(SelectionRect, RecordBorderVisualState, isize)> = None;
        {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sess) = guard.as_mut() {
                sess.show_selection_border = want_border;
                if sess.save_dir_override.is_none() {
                    sess.app_handle.update(move |st, _| {
                        st.save_dir_display = next_dir_display;
                    });
                }
                if !want_border {
                    dropped_border = sess.border.take();
                } else if sess.border.is_none() && sess.hwnd != 0 {
                    spawn_args = Some((sess.rect, sess.border_state, sess.hwnd));
                }
            }
        }
        drop(dropped_border);
        if let Some((rect, state, bar_hwnd)) = spawn_args {
            let border = ActiveRecordBorder::start(
                Arc::clone(&self.runtime),
                rect,
                state,
                bar_hwnd,
            );
            let mut stale_border = None;
            {
                let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(sess) = guard.as_mut()
                    && sess.hwnd == bar_hwnd
                    && sess.show_selection_border
                    && sess.border.is_none()
                {
                    sess.border = Some(border);
                } else {
                    stale_border = Some(border);
                }
            }
            drop(stale_border);
        }
    }

    fn toggle_pause(&self) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut()
            && let Some(paused_flag) = &sess.running_paused
        {
            let next = !paused_flag.load(Ordering::Acquire);
            paused_flag.store(next, Ordering::Release);
            let next_border = if next {
                RecordBorderVisualState::Paused
            } else {
                RecordBorderVisualState::Recording
            };
            sess.border_state = next_border;
            if let Some(border) = sess.border.as_ref() {
                border.set_visual_state(next_border);
            }
        }
    }

    fn toggle_start_or_stop(self: &Arc<Self>) {
        let is_running = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .as_ref()
                .is_some_and(|s| s.running_stop.is_some())
        };
        if is_running {
            self.stop_and_save();
        } else {
            self.begin_recording_worker();
        }
    }

    fn begin_recording_worker(self: &Arc<Self>) {
        let launch = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_mut() else {
                return;
            };
            if sess.show_hud && sess.hud.is_none() {
                sess.hud = Some(ActiveRecordHud::start_on_ui_thread(
                    Arc::clone(&self.runtime),
                    sess.rect,
                    sess.dpi_scale,
                    sess.hwnd,
                ));
            }
            let stop = Arc::new(AtomicBool::new(false));
            let save = Arc::new(AtomicBool::new(false));
            let paused = Arc::new(AtomicBool::new(false));
            sess.running_stop = Some(Arc::clone(&stop));
            sess.running_save = Some(Arc::clone(&save));
            sess.running_paused = Some(Arc::clone(&paused));
            (
                sess.rect,
                sess.format,
                SHOT_RECORD_FPS_PRESETS[sess.fps_idx.min(SHOT_RECORD_FPS_PRESETS.len() - 1)],
                SHOT_RECORD_COUNTDOWN_PRESETS
                    [sess.countdown_idx.min(SHOT_RECORD_COUNTDOWN_PRESETS.len() - 1)],
                sess.audio,
                sess.include_cursor,
                sess.save_dir_override.clone(),
                sess.app_handle.clone(),
                stop,
                save,
                paused,
            )
        };

        let (
            rect,
            fmt,
            fps,
            delay_secs,
            audio,
            include_cursor,
            save_dir_override,
            app_handle,
            stop,
            save,
            paused,
        ) = launch;
        let prefs = (self.hooks.read_prefs)();
        let on_saved = Arc::clone(&self.hooks.on_recording_saved);
        let on_history_changed = Arc::clone(&self.hooks.on_history_changed);
        let save_dir = save_dir_override.unwrap_or_else(|| resolve_record_save_directory(&prefs));
        let history_limit = prefs.history_limit;

        let weak_host = Arc::downgrade(self);
        let _ = std::thread::Builder::new()
            .name("nanoshot-recorder".into())
            .spawn(move || {
                run_recording_thread(
                    RecordThreadArgs {
                        rect,
                        fmt,
                        fps,
                        delay_secs,
                        audio,
                        include_cursor,
                        save_dir,
                        history_limit,
                        app_handle,
                        on_saved,
                        on_history_changed,
                        weak_host,
                    },
                    stop,
                    save,
                    paused,
                );
            });
    }

    fn abort_failed_start(&self, status: String) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut() {
            sess.running_stop = None;
            sess.running_save = None;
            sess.running_paused = None;
            sess.border_state = RecordBorderVisualState::Idle;
            if let Some(border) = sess.border.as_ref() {
                border.set_visual_state(RecordBorderVisualState::Idle);
            }
            if let Some(hud) = sess.hud.take() {
                hud.close();
            }
            sess.app_handle.update(move |st, _| {
                st.recording = false;
                st.paused = false;
                st.countdown_remaining = 0;
                st.status_text = status;
            });
        }
    }

    fn stop_and_save(&self) {
        self.finish_active_session(true);
    }

    /// Cancels any active recording session without saving and destroys its floating windows.
    pub(crate) fn close(&self) {
        self.finish_active_session(false);
    }

    fn finish_active_session(&self, save_output: bool) {
        let taken = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(mut sess) = taken {
            sess.hotkey_stop.store(true, Ordering::Release);
            stop_record_hotkey_thread(&sess.hotkey_tid);
            if save_output && let Some(save) = sess.running_save.take() {
                save.store(true, Ordering::Release);
            }
            if let Some(stop) = sess.running_stop.take() {
                stop.store(true, Ordering::Release);
            }
            if let Some(mut border) = sess.border.take() {
                border.stop();
            }
            if let Some(hud) = sess.hud.take() {
                hud.close();
            }
            close_record_window(&self.runtime, sess.hwnd, sess.window_handle);
        }
    }
}

struct RecordThreadArgs {
    rect: SelectionRect,
    fmt: ShotRecordFormat,
    fps: u32,
    delay_secs: u8,
    audio: ShotRecordAudio,
    include_cursor: bool,
    save_dir: PathBuf,
    history_limit: u32,
    app_handle: AppHandle<ShotRecordState>,
    on_saved: Arc<dyn Fn(PathBuf, u32, u32, f32) + Send + Sync>,
    on_history_changed: Arc<dyn Fn() + Send + Sync>,
    weak_host: std::sync::Weak<RecordSessionHost>,
}

enum ActiveEncoder {
    Mp4(Mp4Recorder, PathBuf),
    Gif(GifRecorder, PathBuf),
}

fn run_countdown_phase(args: &RecordThreadArgs, stop: &AtomicBool) -> bool {
    if args.delay_secs > 0
        && let Some(host) = args.weak_host.upgrade()
    {
        host.set_border_state(RecordBorderVisualState::Countdown);
    }
    for rem in (1..=args.delay_secs).rev() {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        args.app_handle.update(move |st, _| {
            st.countdown_remaining = rem;
            st.status_text.clear();
        });
        let step_deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < step_deadline {
            if stop.load(Ordering::Acquire) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    !stop.load(Ordering::Acquire)
}

fn run_recording_thread(
    args: RecordThreadArgs,
    stop: Arc<AtomicBool>,
    save_on_stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
) {
    if !run_countdown_phase(&args, &stop) {
        return;
    }

    let rec_fmt = match args.fmt {
        ShotRecordFormat::Mp4 => RecordFormat::Mp4,
        ShotRecordFormat::Gif => RecordFormat::Gif,
    };
    let audio_src = match args.audio {
        ShotRecordAudio::None => AudioSource::None,
        ShotRecordAudio::System => AudioSource::System,
        ShotRecordAudio::Mic => AudioSource::Microphone,
        ShotRecordAudio::Both => AudioSource::Both,
    };
    let out_path = build_recording_path(&args.save_dir, rec_fmt);
    let (src_w, src_h) = (args.rect.width(), args.rect.height());
    let (rec_w, rec_h) = ((src_w & !1).max(2), (src_h & !1).max(2));
    let config = RecordConfig {
        fps: args.fps.clamp(10, 60),
        delay_secs: u32::from(args.delay_secs),
        ..RecordConfig::default()
    };

    let mut capturer = match GdiRegionCapturer::new(args.rect) {
        Ok(c) => c,
        Err(err) => {
            shell_win32::log_warn(format!("[nanoshot] GdiRegionCapturer init failed: {err}"));
            if let Some(host) = args.weak_host.upgrade() {
                host.abort_failed_start(format!("Capture init failed: {err}"));
            }
            return;
        }
    };
    let mut encoder = match rec_fmt {
        RecordFormat::Mp4 => match Mp4Recorder::create(&out_path, rec_w, rec_h, config.fps, audio_src) {
            Ok(enc) => ActiveEncoder::Mp4(enc, out_path),
            Err(err) => {
                shell_win32::log_warn(format!("[nanoshot] Mp4Recorder init failed: {err}"));
                if let Some(host) = args.weak_host.upgrade() {
                    host.abort_failed_start(format!("MP4 encoder failed: {err}"));
                }
                return;
            }
        },
        RecordFormat::Gif => ActiveEncoder::Gif(GifRecorder::new(src_w, src_h, config), out_path),
    };

    args.app_handle.update(|st, _| {
        st.countdown_remaining = 0;
        st.recording = true;
        st.elapsed_secs = 0.0;
        st.status_text.clear();
    });
    if let Some(host) = args.weak_host.upgrade() {
        host.set_border_state(RecordBorderVisualState::Recording);
    }

    let frame_interval = Duration::from_secs_f64(1.0 / f64::from(args.fps.clamp(10, 60)));
    let delay_ms = (1000 / args.fps.clamp(10, 60)).max(16);
    let (mut elapsed_secs, mut frame_count) = (0.0f32, 0u64);
    let mut last_ui_tick = Instant::now();
    let mut bgra_buf = Vec::new();
    let mut preview_frame: Option<RgbaBuffer> = None;

    while !stop.load(Ordering::Acquire) {
        let tick_start = Instant::now();
        let is_paused = paused.load(Ordering::Acquire);
        if let ActiveEncoder::Mp4(ref enc, _) = encoder {
            enc.set_paused(is_paused);
        }
        if is_paused {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        if capturer.capture_bgra_into(&mut bgra_buf, args.include_cursor).is_ok() {
            if preview_frame.is_none() {
                preview_frame = bgra_to_rgba_buffer(&bgra_buf, src_w, src_h);
            }
            match &mut encoder {
                ActiveEncoder::Mp4(enc, _) => {
                    let _ = enc.push_bgra_frame(&bgra_buf, src_w, src_h, delay_ms);
                }
                ActiveEncoder::Gif(enc, _) => {
                    let _ = enc.push_bgra_frame(&bgra_buf, src_w, src_h, delay_ms);
                }
            }
            frame_count = frame_count.saturating_add(1);
            elapsed_secs += frame_interval.as_secs_f32();
            if last_ui_tick.elapsed() >= Duration::from_millis(200) {
                last_ui_tick = Instant::now();
                let (secs, frames) = (elapsed_secs, frame_count);
                args.app_handle.update(move |st, _| {
                    st.elapsed_secs = secs;
                    st.frame_count = frames;
                });
            }
        }
        if let Some(rem) = frame_interval.checked_sub(tick_start.elapsed()) {
            std::thread::sleep(rem);
        }
    }

    let should_save = save_on_stop.load(Ordering::Acquire) && frame_count > 0;
    finalize_recording_output(
        encoder,
        should_save,
        (rec_w, rec_h),
        (src_w, src_h),
        elapsed_secs,
        preview_frame.as_ref(),
        &args,
    );
}

fn finalize_recording_output(
    encoder: ActiveEncoder,
    should_save: bool,
    mp4_dims: (u32, u32),
    gif_dims: (u32, u32),
    elapsed_secs: f32,
    preview_frame: Option<&RgbaBuffer>,
    args: &RecordThreadArgs,
) {
    let saved = match encoder {
        ActiveEncoder::Mp4(enc, path) => {
            if should_save {
                enc.finish().ok().map(|()| (path, false, mp4_dims.0, mp4_dims.1))
            } else {
                drop(enc);
                let _ = std::fs::remove_file(&path);
                None
            }
        }
        ActiveEncoder::Gif(enc, path) => {
            if should_save {
                enc.save_gif(&path).ok().map(|()| (path, true, gif_dims.0, gif_dims.1))
            } else {
                None
            }
        }
    };
    if let Some((path, is_gif, w, h)) = saved {
        if persist_recording_history(preview_frame, &path, is_gif, w, h, elapsed_secs, args.history_limit) {
            (args.on_history_changed)();
        }
        (args.on_saved)(path, w, h, elapsed_secs);
    }
}

fn stop_record_hotkey_thread(tid_slot: &AtomicU32) {
    let tid = tid_slot.swap(0, Ordering::AcqRel);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

/// Spawns a session-scoped Win32 listener capturing `Esc` globally while the region recording
/// control bar is open (idle, countdown, or actively recording) even when focus belongs to a
/// recorded application. Uses `RegisterHotKey` with an edge-triggered `GetAsyncKeyState` fallback
/// if another process already owns bare `Esc`.
fn spawn_record_esc_listener(
    weak_host: std::sync::Weak<RecordSessionHost>,
    stop: Arc<AtomicBool>,
    tid_slot: Arc<AtomicU32>,
) {
    let _ = std::thread::Builder::new()
        .name("nanoshot-record-keys".into())
        .spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            if stop.load(Ordering::Acquire) {
                return;
            }
            tid_slot.store(tid, Ordering::Release);
            let esc_ok = unsafe {
                RegisterHotKey(
                    None,
                    HOTKEY_ID_RECORD_ESC,
                    MOD_NOREPEAT,
                    u32::from(VK_ESCAPE.0),
                )
            }
            .is_ok();

            if esc_ok {
                let mut msg = MSG::default();
                while !stop.load(Ordering::Acquire) {
                    let status = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
                    if status <= 0 {
                        break;
                    }
                    if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID_RECORD_ESC {
                        if let Some(host) = weak_host.upgrade() {
                            host.close();
                        }
                        break;
                    }
                }
                unsafe {
                    let _ = UnregisterHotKey(None, HOTKEY_ID_RECORD_ESC);
                }
            } else {
                // Prime latch so an Esc held from selection teardown doesn't fire immediately.
                let mut prev_down = (unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } as u16)
                    & 0x8000
                    != 0;
                while !stop.load(Ordering::Acquire) {
                    let raw = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } as u16;
                    let down = (raw & 0x8000) != 0;
                    let latch = (raw & 0x0001) != 0;
                    if (down && !prev_down) || (!prev_down && latch) {
                        if let Some(host) = weak_host.upgrade() {
                            host.close();
                        }
                        break;
                    }
                    prev_down = down;
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
            let _ = tid_slot.compare_exchange(tid, 0, Ordering::AcqRel, Ordering::Acquire);
        });
}

fn build_recording_path(save_dir: &PathBuf, fmt: RecordFormat) -> PathBuf {
    let _ = std::fs::create_dir_all(save_dir);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    save_dir.join(format!("NanoShot_Record_{stamp}.{}", fmt.extension()))
}

fn close_record_window(runtime: &ShellRuntime, hwnd: isize, window_handle: Option<WindowHandle>) {
    if let Some(wh) = window_handle {
        wh.close();
    }
    if hwnd != 0 {
        runtime.unregister_own_hwnd(hwnd);
    }
}

fn compute_record_bar_placement(rect: SelectionRect) -> ((i32, i32), (u32, u32), f32) {
    let topo = MonitorTopology::enumerate_live();
    let target = topo
        .monitor_at_point(rect.left, rect.top)
        .or_else(|| topo.primary());
    let Some(desc) = target else {
        return (
            (rect.left, rect.bottom + 12),
            (RECORD_BAR_W_DIP as u32, RECORD_BAR_H_DIP as u32),
            1.0,
        );
    };
    let scale = desc.metrics.scale.clamp(0.5, 4.0);
    let w_px = (RECORD_BAR_W_DIP * scale).round().max(320.0) as i32;
    let h_px = (RECORD_BAR_H_DIP * scale).round().max(48.0) as i32;
    let mon_left = desc.metrics.origin_phys.0;
    let mon_top = desc.metrics.origin_phys.1;
    let mon_right = mon_left + desc.metrics.size_phys.0;
    let mon_bottom = mon_top + desc.metrics.size_phys.1;
    let gap = (12.0 * scale).round() as i32;

    let centered_x = rect.left + (rect.width() as i32 - w_px) / 2;
    let x = centered_x.clamp(mon_left + gap, (mon_right - w_px - gap).max(mon_left + gap));
    let y = if rect.bottom + gap + h_px <= mon_bottom - gap {
        rect.bottom + gap
    } else if rect.top - gap - h_px >= mon_top + gap {
        rect.top - gap - h_px
    } else {
        (mon_bottom - h_px - gap).max(mon_top + gap)
    };
    ((x, y), (w_px as u32, h_px as u32), scale)
}

fn fps_to_idx(fps: u32) -> usize {
    SHOT_RECORD_FPS_PRESETS
        .iter()
        .position(|&p| p == fps)
        .unwrap_or(2)
}

fn countdown_to_idx(secs: u32) -> usize {
    SHOT_RECORD_COUNTDOWN_PRESETS
        .iter()
        .position(|&p| u32::from(p) == secs)
        .unwrap_or(1)
}

fn record_host_view(state: &ShotRecordState, _cx: &mut Cx<ShotRecordState>) -> El {
    el().key("shot-record-host-wrap")
        .w(RECORD_BAR_W_DIP)
        .h(RECORD_BAR_H_DIP)
        .center()
        .focusable(true)
        .no_focus_ring()
        .motion(Spring::NONE)
        .on_key_preview(|st: &mut ShotRecordState, ev: &KeyEvent, _tx: &mut Tx| {
            if ev.key == Key::Escape {
                if let Some(cb) = &st.callbacks.on_cancel {
                    cb();
                }
                true
            } else {
                false
            }
        })
        .child(shot_record_view(state))
}

#[cfg(test)]
mod tests {
    use shell_capture::default_save_directory;

    use super::*;

    #[test]
    fn resolve_record_save_directory_prefers_record_dir_then_shot_dir_then_default() {
        let mut prefs = NanoShotPreferences::default();
        assert_eq!(resolve_record_save_directory(&prefs), default_save_directory());

        prefs.save_directory = r"D:\Screenshots".to_owned();
        assert_eq!(
            resolve_record_save_directory(&prefs),
            PathBuf::from(r"D:\Screenshots")
        );

        prefs.record_save_directory = r"E:\Videos\NanoShot".to_owned();
        assert_eq!(
            resolve_record_save_directory(&prefs),
            PathBuf::from(r"E:\Videos\NanoShot")
        );
    }

    #[test]
    fn bgra_to_rgba_buffer_swaps_channels_with_opaque_alpha() {
        let bgra = [30u8, 20, 10, 0, 60, 50, 40, 128];
        let rgba = bgra_to_rgba_buffer(&bgra, 2, 1).expect("convert 2x1 bgra");
        assert_eq!(rgba.pixels, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }
}
