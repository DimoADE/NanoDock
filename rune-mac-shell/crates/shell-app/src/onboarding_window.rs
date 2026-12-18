//! Standalone first-launch component onboarding window (`"onboarding"`):
//! opens automatically once on a fresh install (`preferences.onboarding_completed == false`),
//! defaults all 7 ecosystem components to enabled, loads real screenshots/recordings from
//! `assets/onboarding/` (or repo `src/images/`), and applies the user's choices live.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use image::AnimationDecoder;
use image::codecs::webp::WebPDecoder;
use image::imageops::{FilterType, resize};
use rune::Pixels;
use shell_ui::onboarding::{
    ONBOARDING_SIZE_DIP, OnboardingComponent, OnboardingPhase, OnboardingPreviewFrame,
    OnboardingSelection, OnboardingState, onboarding_poll, onboarding_view,
};
use shell_win32::{allow_set_foreground_window_any, log_warn};

use crate::state::ShellRuntime;

const STATIC_PREVIEW_MAX_W: u32 = 960;
const ANIM_PREVIEW_MAX_W: u32 = 768;
const ANIM_MAX_FRAMES: usize = 48;

fn onboarding_window_options(
    runtime: &ShellRuntime,
    visible: bool,
) -> rune::WindowOptions {
    let layout = runtime.current_layout();
    let scale = (layout.scale as f32).max(0.5);
    let size = (
        (ONBOARDING_SIZE_DIP.0 * scale).round() as u32,
        (ONBOARDING_SIZE_DIP.1 * scale).round() as u32,
    );
    let pos = (
        layout.monitor_origin.0 + layout.monitor_size_px.0.saturating_sub(size.0) as i32 / 2,
        layout.monitor_origin.1 + layout.monitor_size_px.1.saturating_sub(size.1) as i32 / 2,
    );
    let mut opts = rune::WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(false)
        .resizable(true)
        .position(pos)
        .visible(visible)
        .windows(|w| {
            w.tool_window(false)
                .skip_taskbar(false)
                .no_activate(false)
                .composition_topmost(false)
                .undecorated_shadow(false)
        });
    opts.physical_size = (!runtime.is_headless).then_some(size);
    opts
}

pub(crate) fn window_spec(runtime: &Arc<ShellRuntime>, visible: bool) -> rune::AnyWindowSpec {
    let spec = rune::AppSpec {
        scenes: &[
            ("onboarding-dark", |s: &mut OnboardingState| {
                s.dark = true;
                s.reduced = false;
                s.phase = OnboardingPhase::Setup;
            }),
            ("onboarding-light", |s: &mut OnboardingState| {
                s.dark = false;
                s.reduced = false;
                s.phase = OnboardingPhase::Setup;
            }),
            ("onboarding-rt", |s: &mut OnboardingState| {
                s.dark = true;
                s.reduced = true;
                s.phase = OnboardingPhase::Setup;
            }),
            ("onboarding-welcome-dark", |s: &mut OnboardingState| {
                s.dark = true;
                s.reduced = false;
                s.phase = OnboardingPhase::Welcome { elapsed: 1.15 };
            }),
        ],
        poll: Some(onboarding_poll),
        ..rune::AppSpec::new(
            "NanoDock · Welcome Setup",
            ONBOARDING_SIZE_DIP,
            OnboardingState::default,
            onboarding_view,
        )
    };
    let mut app = rune::App::new(spec)
        .compositor(macos_optical::OpticalCompositor::new())
        .frame_latency(1);
    if !runtime.is_headless {
        app = app.windowless().release_gpu_when_closed();
    }
    let _ = runtime.onboarding_window.set(app.handle());
    rune::WindowSpec::from_app("onboarding", app)
        .options(onboarding_window_options(runtime, visible))
        .boxed()
}

fn resolve_preview_image_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for candidate in [exe_dir.join("assets").join("onboarding"), exe_dir.join("images")] {
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
        for ancestor in exe_dir.ancestors().take(6) {
            let src_images = ancestor.join("src").join("images");
            if src_images.is_dir() {
                return Some(src_images);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(4) {
            let src_images = ancestor.join("src").join("images");
            if src_images.is_dir() {
                return Some(src_images);
            }
        }
    }
    None
}

fn rgba_to_pixels_scaled(rgba: image::RgbaImage, max_w: u32) -> Pixels {
    let (w, h) = rgba.dimensions();
    if w > max_w && w > 0 && h > 0 {
        let nw = max_w;
        let nh = ((h as f64 * (max_w as f64 / w as f64)).round() as u32).max(1);
        let scaled = resize(&rgba, nw, nh, FilterType::Triangle);
        Pixels::from_rgba(nw, nh, scaled.into_raw())
    } else {
        Pixels::from_rgba(w, h, rgba.into_raw())
    }
}

fn decode_preview_file(path: &Path) -> Vec<OnboardingPreviewFrame> {
    let is_webp = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("webp"));

    if is_webp
        && let Ok(file) = File::open(path)
        && let Ok(decoder) = WebPDecoder::new(BufReader::new(file))
        && decoder.has_animation()
    {
        let mut raw_frames: Vec<(image::RgbaImage, u32)> = Vec::new();
        for frame_res in decoder.into_frames() {
            let Ok(frame) = frame_res else {
                break;
            };
            let (num, den) = frame.delay().numer_denom_ms();
            let delay_ms = (num / den.max(1)).clamp(25, 500);
            raw_frames.push((frame.into_buffer(), delay_ms));
            if raw_frames.len() >= 180 {
                break;
            }
        }
        if !raw_frames.is_empty() {
            let step = (raw_frames.len() / ANIM_MAX_FRAMES).max(1);
            let mut out = Vec::with_capacity(raw_frames.len().div_ceil(step));
            let mut idx = 0;
            while idx < raw_frames.len() {
                let mut acc_ms = 0u32;
                let end = (idx + step).min(raw_frames.len());
                for item in &raw_frames[idx..end] {
                    acc_ms = acc_ms.saturating_add(item.1);
                }
                let img = raw_frames[idx].0.clone();
                out.push(OnboardingPreviewFrame {
                    pixels: rgba_to_pixels_scaled(img, ANIM_PREVIEW_MAX_W),
                    duration_ms: acc_ms.clamp(33, 800),
                });
                idx = end;
            }
            return out;
        }
    }

    if let Ok(dyn_img) = image::open(path) {
        return vec![OnboardingPreviewFrame {
            pixels: rgba_to_pixels_scaled(dyn_img.to_rgba8(), STATIC_PREVIEW_MAX_W),
            duration_ms: 0,
        }];
    }
    Vec::new()
}

fn spawn_preview_loader(handle: rune::AppHandle<OnboardingState>) {
    let Some(dir) = resolve_preview_image_dir() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("onboarding-preview-loader".into())
        .spawn(move || {
            for comp in OnboardingComponent::ALL {
                let path = dir.join(comp.preview_filename());
                if !path.is_file() {
                    continue;
                }
                let frames = decode_preview_file(&path);
                if frames.is_empty() {
                    continue;
                }
                handle.update(move |state, _| {
                    state.set_preview_frames(comp, frames);
                });
            }
        });
}

fn current_selection_from_runtime(runtime: &ShellRuntime) -> OnboardingSelection {
    let store = runtime
        .settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let p = &store.settings().preferences;
    OnboardingSelection {
        nanodock_taskbar: p.hide_taskbar,
        nanocenter_start_menu: p.intercept_win_start_menu,
        nanofiles: p.files.enabled,
        nanomonitor: p.nano_monitor.enabled,
        nanoshot: p.shot.enabled,
        nanoarchive: p.archive.enabled,
        nanoappmanager: p.app_manager.enabled,
    }
}

fn commit_onboarding_selection(runtime: &Arc<ShellRuntime>, sel: OnboardingSelection) {
    let (previous, next) = {
        let mut store = runtime
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let previous = store.settings().clone();
        let mut cfg = previous.clone();
        cfg.preferences.onboarding_completed = true;
        cfg.preferences.hide_taskbar = sel.nanodock_taskbar;
        cfg.preferences.intercept_win_start_menu = sel.nanocenter_start_menu;
        cfg.preferences.files.enabled = sel.nanofiles;
        cfg.preferences.files.intercept_dock_finder = sel.nanofiles;
        cfg.preferences.nano_monitor.enabled = sel.nanomonitor;
        cfg.preferences.nano_monitor.intercept_ctrl_shift_esc = sel.nanomonitor;
        cfg.preferences.shot.enabled = sel.nanoshot;
        cfg.preferences.archive.enabled = sel.nanoarchive;
        cfg.preferences.app_manager.enabled = sel.nanoappmanager;
        if let Err(err) = store.update(cfg.clone()) {
            log_warn(format!("Onboarding settings save failed: {err}"));
        }
        (previous, store.settings().clone())
    };
    runtime.apply_settings_changes(&previous, &next);
    runtime.refresh_settings_window();
}

/// Opens the centered first-launch NanoDock component onboarding window.
pub(crate) fn open_onboarding_window(runtime: &Arc<ShellRuntime>) {
    let Some(handle) = OnceLock::get(&runtime.onboarding_window).cloned() else {
        return;
    };
    let locale = runtime.locale();
    let dark = runtime.effective_dark_theme();
    let reduced = runtime.effective_reduce_transparency();
    let reduce_motion = runtime.effective_reduce_motion();
    let selection = current_selection_from_runtime(runtime);
    let rt_commit = Arc::clone(runtime);

    handle.update(move |state, _| {
        state.reset_for_open(locale, dark, reduced, reduce_motion, selection);
        let rt_cb = Arc::clone(&rt_commit);
        state.on_complete = Some(Arc::new(move |chosen| {
            commit_onboarding_selection(&rt_cb, chosen);
        }));
    });
    spawn_preview_loader(handle.clone());
    allow_set_foreground_window_any();
    handle.open();
}

/// Automatically displays the component onboarding window once on fresh installations.
pub(crate) fn maybe_open_on_first_run(runtime: &Arc<ShellRuntime>, is_benchmark: bool) {
    if runtime.is_headless || is_benchmark {
        return;
    }
    let already_done = runtime
        .settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .onboarding_completed;
    if already_done {
        return;
    }
    open_onboarding_window(runtime);
}
