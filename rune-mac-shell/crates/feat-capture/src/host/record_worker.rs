//! Background frame-capture + H.264/GIF encoding worker and session-scoped global `Esc`
//! hotkey listener for [`super::record_host::RecordSessionHost`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rune::AppHandle;
use shell_capture::{
    AudioSource, GdiRegionCapturer, GifRecorder, Mp4Recorder, RecordConfig, RecordFormat,
    RgbaBuffer, SelectionRect,
};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

use crate::ui::{ShotRecordAudio, ShotRecordFormat, ShotRecordState};

use super::overlay_sync::{bgra_to_rgba_buffer, persist_recording_history};
use super::record_border::RecordBorderVisualState;
use super::record_host::RecordSessionHost;

const HOTKEY_ID_RECORD_ESC: i32 = 0x5311;

pub(super) struct RecordThreadArgs {
    pub(super) rect: SelectionRect,
    pub(super) fmt: ShotRecordFormat,
    pub(super) fps: u32,
    pub(super) delay_secs: u8,
    pub(super) audio: ShotRecordAudio,
    pub(super) include_cursor: bool,
    pub(super) save_dir: PathBuf,
    pub(super) history_limit: u32,
    pub(super) app_handle: AppHandle<ShotRecordState>,
    pub(super) on_saved: Arc<dyn Fn(PathBuf, u32, u32, f32) + Send + Sync>,
    pub(super) on_history_changed: Arc<dyn Fn() + Send + Sync>,
    pub(super) weak_host: Weak<RecordSessionHost>,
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

pub(super) fn run_recording_thread(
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
        RecordFormat::Mp4 => {
            match Mp4Recorder::create(&out_path, rec_w, rec_h, config.fps, audio_src) {
                Ok(enc) => ActiveEncoder::Mp4(enc, out_path),
                Err(err) => {
                    shell_win32::log_warn(format!("[nanoshot] Mp4Recorder init failed: {err}"));
                    if let Some(host) = args.weak_host.upgrade() {
                        host.abort_failed_start(format!("MP4 encoder failed: {err}"));
                    }
                    return;
                }
            }
        }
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
        if capturer
            .capture_bgra_into(&mut bgra_buf, args.include_cursor)
            .is_ok()
        {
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
                enc.finish()
                    .ok()
                    .map(|()| (path, false, mp4_dims.0, mp4_dims.1))
            } else {
                drop(enc);
                let _ = std::fs::remove_file(&path);
                None
            }
        }
        ActiveEncoder::Gif(enc, path) => {
            if should_save {
                enc.save_gif(&path)
                    .ok()
                    .map(|()| (path, true, gif_dims.0, gif_dims.1))
            } else {
                None
            }
        }
    };
    if let Some((path, is_gif, w, h)) = saved {
        if persist_recording_history(
            preview_frame,
            &path,
            is_gif,
            w,
            h,
            elapsed_secs,
            args.history_limit,
        ) {
            (args.on_history_changed)();
        }
        (args.on_saved)(path, w, h, elapsed_secs);
    }
}

pub(super) fn stop_record_hotkey_thread(tid_slot: &AtomicU32) {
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
pub(super) fn spawn_record_esc_listener(
    weak_host: Weak<RecordSessionHost>,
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
                let mut prev_down =
                    (unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } as u16) & 0x8000 != 0;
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

fn build_recording_path(save_dir: &Path, fmt: RecordFormat) -> PathBuf {
    let _ = std::fs::create_dir_all(save_dir);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    save_dir.join(format!("NanoShot_Record_{stamp}.{}", fmt.extension()))
}

#[cfg(test)]
mod tests {
    use nano_config::NanoShotPreferences;
    use shell_capture::default_save_directory;

    use crate::host::overlay_sync::resolve_record_save_directory;

    use super::*;

    #[test]
    fn resolve_record_save_directory_prefers_record_dir_then_shot_dir_then_default() {
        let mut prefs = NanoShotPreferences::default();
        assert_eq!(
            resolve_record_save_directory(&prefs),
            default_save_directory()
        );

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
