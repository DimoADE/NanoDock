//! Borderless first-launch welcome splash (`Hello Nano's World`) and shared core-component
//! selection mapping used by Settings -> "组件管理".

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use shell_ui::onboarding::{
    ONBOARDING_SIZE_DIP, OnboardingState, onboarding_poll, onboarding_view,
};
use shell_win32::allow_set_foreground_window_any;

use crate::state::ShellRuntime;

static WELCOME_HANDOFF_ARMED: AtomicBool = AtomicBool::new(false);

fn trigger_first_run_settings_handoff(runtime: &ShellRuntime) {
    if !WELCOME_HANDOFF_ARMED.swap(false, Ordering::AcqRel) {
        return;
    }
    if !runtime.is_onboarding_completed() {
        runtime.open_first_run_components_settings();
    }
}

fn welcome_window_options(runtime: &ShellRuntime, visible: bool) -> rune::WindowOptions {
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
            ("onboarding-welcome-dark", |s: &mut OnboardingState| {
                s.dark = true;
                s.reduced = false;
                s.elapsed = 1.25;
            }),
            ("onboarding-welcome-light", |s: &mut OnboardingState| {
                s.dark = false;
                s.reduced = false;
                s.elapsed = 1.25;
            }),
            ("onboarding-welcome-rt", |s: &mut OnboardingState| {
                s.dark = true;
                s.reduced = true;
                s.elapsed = 1.25;
            }),
        ],
        poll: Some(onboarding_poll),
        ..rune::AppSpec::new(
            "Hello Nano's World",
            ONBOARDING_SIZE_DIP,
            OnboardingState::default,
            onboarding_view,
        )
    };
    let mut app = rune::App::new(spec)
        .compositor(macos_optical::OpticalCompositor::new())
        .frame_latency(1);
    if !runtime.is_headless {
        let rt_rel = Arc::downgrade(runtime);
        app = app
            .windowless()
            .release_gpu_when_closed()
            .on_window_released(move |_handle| {
                if let Some(rt) = rt_rel.upgrade() {
                    trigger_first_run_settings_handoff(&rt);
                }
            });
    }
    let _ = runtime.windows.onboarding_window.set(app.handle());
    rune::WindowSpec::from_app("onboarding", app)
        .options(welcome_window_options(runtime, visible))
        .boxed()
}

/// Opens the centered borderless `Hello Nano's World` welcome splash and transitions directly
/// into the Settings "组件管理" page once the splash finishes.
pub(crate) fn open_welcome_splash(runtime: &Arc<ShellRuntime>) {
    let Some(handle) = OnceLock::get(&runtime.windows.onboarding_window).cloned() else {
        runtime.open_first_run_components_settings();
        return;
    };
    let locale = runtime.locale();
    let dark = runtime.effective_dark_theme();
    let reduced = runtime.effective_reduce_transparency();
    let reduce_motion = runtime.effective_reduce_motion();
    let rt_finish = Arc::clone(runtime);

    WELCOME_HANDOFF_ARMED.store(true, Ordering::Release);
    handle.update(move |state, _| {
        state.reset_for_open(locale, dark, reduced, reduce_motion);
        let rt_cb = Arc::clone(&rt_finish);
        state.on_finish = Some(Arc::new(move || {
            trigger_first_run_settings_handoff(&rt_cb);
        }));
    });
    allow_set_foreground_window_any();
    handle.open();
}

/// Automatically displays the borderless `Hello Nano's World` welcome splash once on fresh
/// installations, then opens Settings -> "组件管理" in first-run locked mode.
pub(crate) fn maybe_open_on_first_run(runtime: &Arc<ShellRuntime>, is_benchmark: bool) {
    if runtime.is_headless || is_benchmark {
        return;
    }
    if runtime.is_onboarding_completed() {
        return;
    }
    open_welcome_splash(runtime);
}
