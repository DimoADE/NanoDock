//! Rune `WindowSpec` builder and `--snap` preview scenes for the radial quick-menu overlay.

use std::sync::{Arc, Mutex};

use rune::{AnyWindowSpec, App, AppSpec, WindowSpec};
use shell_ui::{RADIAL_CANVAS_SIZE_DIP, RadialMenuState, radial_menu_view};

use crate::app::bootstrap::{extract_win32_hwnd, shell_overlay_window_options};
use crate::state::ShellRuntime;

use super::controller::RadialMenuController;

static ACTIVE_RADIAL_MENU: Mutex<Option<Arc<Mutex<RadialMenuController>>>> = Mutex::new(None);

/// Returns the live strongly-typed [`RadialMenuController`] without any `dyn Any` downcasting.
#[must_use]
pub fn active_radial_controller() -> Option<Arc<Mutex<RadialMenuController>>> {
    ACTIVE_RADIAL_MENU
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Releases the static [`RadialMenuController`] slot during shell teardown so neither live nor
/// headless sessions retain stale controller state across restarts.
pub fn clear_radial_controller() {
    *ACTIVE_RADIAL_MENU
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
}

/// Synchronizes Reduce Transparency backdrop state onto the mounted radial quick-menu overlay.
pub fn sync_radial_backdrop(rt_flag: bool) {
    if let Some(ctrl_arc) = active_radial_controller()
        && let Ok(mut ctrl) = ctrl_arc.lock()
    {
        ctrl.sync_reduce_transparency_backdrop(rt_flag);
    }
}

/// Builds the windowless `"radial_menu"` overlay `WindowSpec` and registers its strongly-typed
/// controller slot.
pub fn radial_menu_window_spec(
    runtime: &Arc<ShellRuntime>,
    is_headless: bool,
    initially_visible: bool,
) -> AnyWindowSpec {
    let spec = AppSpec {
        scenes: &[
            ("radial-dark", |s: &mut RadialMenuState| {
                *s = RadialMenuState::demo_snapshot(true, false, Some(0));
            }),
            ("radial-light", |s: &mut RadialMenuState| {
                *s = RadialMenuState::demo_snapshot(false, false, Some(1));
            }),
            ("radial-rt", |s: &mut RadialMenuState| {
                *s = RadialMenuState::demo_snapshot(true, true, Some(2));
            }),
            ("radial-idle", |s: &mut RadialMenuState| {
                *s = RadialMenuState::demo_snapshot(true, false, None);
            }),
        ],
        ..AppSpec::new(
            "NanoDock Radial Menu",
            (RADIAL_CANVAS_SIZE_DIP, RADIAL_CANVAS_SIZE_DIP),
            RadialMenuState::default,
            radial_menu_view,
        )
    };

    let mut app = App::new(spec)
        .init(RadialMenuState::default)
        .compositor(macos_optical::OpticalCompositor::new());
    let handle = app.handle();
    let controller = Arc::new(Mutex::new(RadialMenuController::new(handle, !is_headless)));
    *ACTIVE_RADIAL_MENU
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&controller));

    if !is_headless {
        let ctrl_open = Arc::clone(&controller);
        let rt_open = Arc::clone(runtime);
        let ctrl_close = Arc::clone(&controller);
        let rt_close = Arc::clone(runtime);
        app = app
            .windowless()
            .release_gpu_when_closed()
            .on_window(move |wh| {
                if let Some(hwnd) = extract_win32_hwnd(wh)
                    && let Ok(mut ctrl) = ctrl_open.lock()
                {
                    ctrl.attach_hwnd(wh, hwnd, &rt_open);
                }
            })
            .on_window_released(move |_wh| {
                if let Ok(mut ctrl) = ctrl_close.lock() {
                    ctrl.on_hwnd_released(&rt_close);
                }
            });
    }

    let layout = runtime.current_layout();
    let headless_size_px = is_headless.then(|| {
        let scale = (layout.scale as f32).max(0.5);
        let px = (RADIAL_CANVAS_SIZE_DIP * scale).ceil().max(1.0) as u32;
        (px, px)
    });

    WindowSpec::from_app("radial_menu", app)
        .options(shell_overlay_window_options(
            layout.monitor_origin,
            headless_size_px,
            true,
            initially_visible,
        ))
        .boxed()
}
