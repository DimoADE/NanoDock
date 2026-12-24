//! Rune `WindowSpec` host registration for `"app_manager"`, non-layered DirectComposition setup,
//! keyboard shortcut routing, and `ShellRuntime` callback binding.

use std::sync::{Arc, Mutex, Weak};

use rune::{AnyWindowSpec, App, AppSpec, WindowSpec};
use shell_ui::UiLocale;
use shell_ui::app_manager::{
    NANOAPPMGR_DEFAULT_SIZE, NANOAPPMGR_MIN_SIZE, NanoAppManagerState, app_manager_view,
    handle_app_manager_key_shortcut, sample_main_state,
};
use shell_win32::NanoAppManagerPreferences;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, IsWindow, SetWindowLongPtrW, WS_EX_LAYERED,
};

use crate::app::bootstrap::extract_win32_hwnd;
use crate::app::standalone;
use crate::state::ShellRuntime;

use super::actions::{handle_appmgr_action, handle_window_control};
use super::controller::AppMgrWindowController;
use super::projection::{pref_sort_to_ui, project_preferences};
use super::scenes::{APPMGR_SCENES, apply_initial_appmgr_scene};

/// Builds the lazy `"app_manager"` Rune [`AnyWindowSpec`] and binds all NanoAppManager callbacks
/// onto `runtime`.
pub fn window_spec(
    runtime: &Arc<ShellRuntime>,
    visible: bool,
    headless: bool,
    initial_scene: Option<&str>,
) -> AnyWindowSpec {
    let prefs = runtime.appmgr_preferences();
    let locale = runtime.locale();
    let dark = runtime.effective_dark_theme();
    let reduce_tp = runtime.effective_reduce_transparency();
    let reduce_motion = runtime.effective_reduce_motion();
    let tiled = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .tiled_sidebar;

    let (app, controller) = build_app_and_controller(
        Some(Arc::downgrade(runtime)),
        prefs,
        locale,
        dark,
        reduce_tp,
        reduce_motion,
        tiled,
        headless,
        initial_scene,
    );
    wire_runtime_callbacks(runtime, &controller);

    WindowSpec::from_app("app_manager", app)
        .options(standalone::options(
            runtime,
            NANOAPPMGR_DEFAULT_SIZE,
            NANOAPPMGR_MIN_SIZE,
            visible,
            0,
        ))
        .boxed()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_app_and_controller(
    runtime: Option<Weak<ShellRuntime>>,
    prefs: NanoAppManagerPreferences,
    locale: UiLocale,
    dark: bool,
    reduce_transparency: bool,
    reduce_motion: bool,
    tiled_sidebar: bool,
    headless: bool,
    initial_scene: Option<&str>,
) -> (App<NanoAppManagerState>, Arc<Mutex<AppMgrWindowController>>) {
    let spec = AppSpec {
        scenes: APPMGR_SCENES,
        ..AppSpec::new(
            "NanoAppManager",
            NANOAPPMGR_DEFAULT_SIZE,
            NanoAppManagerState::default,
            app_manager_view,
        )
    };
    let mut app = standalone::app(spec);
    let handle = app.handle();

    let controller = Arc::new(Mutex::new(AppMgrWindowController::new(
        handle.clone(),
        runtime,
        prefs.clone(),
        locale,
        dark,
        reduce_transparency,
        reduce_motion,
        tiled_sidebar,
        headless,
    )));

    let mut initial_state = if headless {
        let mut st = sample_main_state(dark, reduce_transparency);
        if let Some(scene) = initial_scene {
            apply_initial_appmgr_scene(&mut st, scene);
        }
        st
    } else {
        NanoAppManagerState {
            locale,
            dark,
            reduce_transparency,
            reduce_motion,
            tiled_sidebar,
            sort_mode: pref_sort_to_ui(prefs.default_sort),
            prefs: project_preferences(&prefs),
            ..Default::default()
        }
    };

    wire_app_callbacks(&controller, &handle, &mut initial_state);

    app = app
        .init(move || initial_state)
        .on_key_capture(|state, ev, tx| {
            if ev.key != rune::Key::Escape && tx.text_focused() {
                return false;
            }
            let handled = handle_app_manager_key_shortcut(state, &ev.key, ev.mods);
            if state.search_focus_requested {
                state.search_focus_requested = false;
                tx.focus("appmgr-search-input", true);
            }
            handled
        });

    if !headless {
        app = attach_live_lifecycle(app, &controller);
    }

    (app, controller)
}

fn wire_app_callbacks(
    controller: &Arc<Mutex<AppMgrWindowController>>,
    handle: &rune::AppHandle<NanoAppManagerState>,
    initial_state: &mut NanoAppManagerState,
) {
    let ctrl_act = Arc::downgrade(controller);
    let handle_act = handle.clone();
    initial_state.on_action = Some(Arc::new(move |action| {
        let weak = Weak::clone(&ctrl_act);
        handle_act.update(move |state, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                handle_appmgr_action(&mut ctrl, action, Some(state), &weak);
            }
        });
    }));

    let ctrl_win = Arc::downgrade(controller);
    initial_state.on_window_control = Some(Arc::new(move |control| {
        if let Some(arc) = ctrl_win.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            handle_window_control(&mut ctrl, control);
        }
    }));
}

fn attach_live_lifecycle(
    app: App<NanoAppManagerState>,
    controller: &Arc<Mutex<AppMgrWindowController>>,
) -> App<NanoAppManagerState> {
    let ctrl_open = Arc::clone(controller);
    let ctrl_rel = Arc::clone(controller);
    app.windowless()
        .release_gpu_when_closed()
        .on_focus(|state, focused, _| state.window_active = focused)
        .on_window(move |wh| {
            if let Some(hwnd) = extract_win32_hwnd(wh) {
                prepare_appmgr_hwnd(hwnd);
                let weak = Arc::downgrade(&ctrl_open);
                if let Ok(mut ctrl) = ctrl_open.lock() {
                    ctrl.attach_hwnd(wh, hwnd);
                    if !ctrl.has_loaded_once {
                        ctrl.trigger_async_refresh(&weak);
                    }
                }
            }
        })
        .on_window_released(move |_wh| {
            if let Ok(mut ctrl) = ctrl_rel.lock() {
                ctrl.on_window_released();
            }
        })
}

fn wire_runtime_callbacks(
    runtime: &Arc<ShellRuntime>,
    controller: &Arc<Mutex<AppMgrWindowController>>,
) {
    let weak_open = Arc::downgrade(controller);
    let _ = runtime.hooks.appmgr_open_cb.set(Arc::new(move |focus_app, start_uninstall| {
        if let Some(arc) = weak_open.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            ctrl.open_window(focus_app, start_uninstall, &weak_open);
        }
    }));

    let weak_prefs = Arc::downgrade(controller);
    let _ = runtime.hooks.appmgr_prefs_sync_cb.set(Arc::new(move |prefs| {
        if let Some(arc) = weak_prefs.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            ctrl.apply_preferences(prefs, &weak_prefs);
        }
    }));

    let weak_app = Arc::downgrade(controller);
    let _ = runtime
        .hooks.appmgr_appearance_sync_cb
        .set(Arc::new(move |dark, reduce_tp, reduce_motion, locale, tiled| {
            if let Some(arc) = weak_app.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.sync_appearance(dark, reduce_tp, reduce_motion, locale, tiled);
            }
        }));

    let weak_shut = Arc::downgrade(controller);
    let _ = runtime.hooks.appmgr_shutdown_cb.set(Arc::new(move || {
        if let Some(arc) = weak_shut.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            ctrl.shutdown();
        }
    }));
}

/// Strips `WS_EX_LAYERED` (Gate 17) and installs borderless resize hit-testing on NanoAppManager.
fn prepare_appmgr_hwnd(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    standalone::prepare_window(hwnd);
    let hwnd_win = HWND(hwnd as *mut _);
    // SAFETY: `IsWindow` validates `hwnd_win` before modifying extended styles.
    unsafe {
        if !IsWindow(Some(hwnd_win)).as_bool() {
            return;
        }
        let ex_style = GetWindowLongPtrW(hwnd_win, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_LAYERED.0) != 0 {
            SetWindowLongPtrW(hwnd_win, GWL_EXSTYLE, (ex_style & !WS_EX_LAYERED.0) as isize);
        }
    }
}
