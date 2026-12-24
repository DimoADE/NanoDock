//! Centered borderless Liquid Glass update prompt window (`"update_prompt"`).
//!
//! Opened when the user clicks the top-right NanoDock update reminder notification card.

use std::sync::{Arc, OnceLock};

use shell_ui::update_prompt::{
    UPDATE_PROMPT_SIZE_DIP, UpdatePromptAction, UpdatePromptPhase, UpdatePromptState,
    update_prompt_view,
};
use shell_win32::allow_set_foreground_window_any;

use crate::state::ShellRuntime;

use super::model::{AvailableUpdate, CURRENT_VERSION, UpdateStatus};
use super::service::{
    download_and_install_update, set_auto_install_updates, skip_available_version,
};

fn prompt_window_options(runtime: &ShellRuntime, visible: bool) -> rune::WindowOptions {
    let layout = runtime.current_layout();
    let scale = (layout.scale as f32).max(0.5);
    let size = (
        (UPDATE_PROMPT_SIZE_DIP.0 * scale).round() as u32,
        (UPDATE_PROMPT_SIZE_DIP.1 * scale).round() as u32,
    );
    let pos = (
        layout.monitor_origin.0 + layout.monitor_size_px.0.saturating_sub(size.0) as i32 / 2,
        layout.monitor_origin.1 + layout.monitor_size_px.1.saturating_sub(size.1) as i32 / 2,
    );
    let mut opts = rune::WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(true)
        .resizable(false)
        .position(pos)
        .visible(visible)
        .windows(|w| {
            w.tool_window(true)
                .skip_taskbar(true)
                .no_activate(false)
                .composition_topmost(true)
                .undecorated_shadow(false)
        });
    opts.physical_size = (!runtime.is_headless).then_some(size);
    opts
}

pub(crate) fn window_spec(runtime: &Arc<ShellRuntime>, visible: bool) -> rune::AnyWindowSpec {
    let spec = rune::AppSpec {
        scenes: &[
            ("update-prompt-light", |s: &mut UpdatePromptState| {
                *s = UpdatePromptState::sample(shell_ui::UiLocale::ZhCn, false, false);
            }),
            ("update-prompt-dark", |s: &mut UpdatePromptState| {
                *s = UpdatePromptState::sample(shell_ui::UiLocale::ZhCn, true, false);
            }),
            ("update-prompt-rt", |s: &mut UpdatePromptState| {
                *s = UpdatePromptState::sample(shell_ui::UiLocale::ZhCn, true, true);
            }),
        ],
        ..rune::AppSpec::new(
            "NanoDock Update",
            UPDATE_PROMPT_SIZE_DIP,
            UpdatePromptState::default,
            update_prompt_view,
        )
    };
    let mut app = rune::App::new(spec)
        .compositor(macos_optical::OpticalCompositor::new())
        .frame_latency(1);
    if !runtime.is_headless {
        app = app.windowless().release_gpu_when_closed();
    }
    let _ = runtime.windows.update_prompt_window.set(app.handle());
    rune::WindowSpec::from_app("update_prompt", app)
        .options(prompt_window_options(runtime, visible))
        .boxed()
}

fn phase_from_status(status: &UpdateStatus) -> UpdatePromptPhase {
    match status {
        UpdateStatus::Downloading { percent, .. } => UpdatePromptPhase::Downloading {
            percent: *percent,
        },
        UpdateStatus::Verifying { .. } => UpdatePromptPhase::Verifying,
        UpdateStatus::Installing { .. } => UpdatePromptPhase::Installing,
        UpdateStatus::Error { message, .. } => UpdatePromptPhase::Error(message.clone()),
        _ => UpdatePromptPhase::Ready,
    }
}

/// Opens (or brings to front) the centered update modal showing version info and release notes.
pub(crate) fn open_update_prompt(
    runtime: &Arc<ShellRuntime>,
    update: &AvailableUpdate,
    status: &UpdateStatus,
) -> bool {
    let Some(handle) = OnceLock::get(&runtime.windows.update_prompt_window).cloned() else {
        return false;
    };
    let locale = runtime.locale();
    let dark = runtime.effective_dark_theme();
    let reduce_transparency = runtime.effective_reduce_transparency();
    let auto_install = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .auto_install_updates;

    let target_version = update.version.clone();
    let target_tag = update.tag.clone();
    let published_at = update.published_at.clone();
    let release_notes = update.notes.clone();
    let phase = phase_from_status(status);
    let rt_action = Arc::clone(runtime);

    handle.update(move |state, _| {
        state.locale = locale;
        state.dark = dark;
        state.reduce_transparency = reduce_transparency;
        state.current_version = CURRENT_VERSION.to_owned();
        state.target_version = target_version;
        state.target_tag = target_tag;
        state.published_at = published_at;
        state.release_notes = release_notes;
        state.auto_install_next_time = auto_install;
        state.phase = phase;
        let rt_cb = Arc::clone(&rt_action);
        state.on_action = Some(Arc::new(move |action| match action {
            UpdatePromptAction::ToggleAutoInstall(enabled) => {
                if let Err(err) = set_auto_install_updates(&rt_cb, enabled) {
                    shell_win32::log_warn(format!("failed to persist auto_install_updates: {err}"));
                }
            }
            UpdatePromptAction::SkipVersion {
                auto_install_next_time,
            } => {
                let _ = set_auto_install_updates(&rt_cb, auto_install_next_time);
                if let Err(err) = skip_available_version(&rt_cb) {
                    shell_win32::log_warn(format!("failed to skip available version: {err}"));
                }
            }
            UpdatePromptAction::UpdateAndRestart {
                auto_install_next_time,
            } => {
                let _ = set_auto_install_updates(&rt_cb, auto_install_next_time);
                if let Err(err) = download_and_install_update(&rt_cb) {
                    shell_win32::log_warn(format!("failed to start update download: {err}"));
                    sync_update_prompt_status(
                        &rt_cb,
                        &UpdateStatus::Error {
                            message: err,
                            last_available: None,
                        },
                    );
                }
            }
            UpdatePromptAction::Close => {}
        }));
    });

    // Re-center on the active primary monitor in case display scale or resolution changed.
    let layout = runtime.current_layout();
    let scale = (layout.scale as f32).max(0.5);
    let size = (
        (UPDATE_PROMPT_SIZE_DIP.0 * scale).round() as u32,
        (UPDATE_PROMPT_SIZE_DIP.1 * scale).round() as u32,
    );
    let pos = (
        layout.monitor_origin.0 + layout.monitor_size_px.0.saturating_sub(size.0) as i32 / 2,
        layout.monitor_origin.1 + layout.monitor_size_px.1.saturating_sub(size.1) as i32 / 2,
    );
    handle.set_position(pos);
    allow_set_foreground_window_any();
    handle.open();
    true
}

/// Pushes live download/verify/install/error progress to the open update prompt window.
pub(crate) fn sync_update_prompt_status(runtime: &ShellRuntime, status: &UpdateStatus) {
    let Some(handle) = OnceLock::get(&runtime.windows.update_prompt_window).cloned() else {
        return;
    };
    if !handle.is_visible() {
        return;
    }
    let phase = phase_from_status(status);
    handle.update(move |state, _| {
        state.phase = phase;
    });
}
