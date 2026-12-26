//! Rune `WindowSpec` host registration for `"app_manager"`, non-layered DirectComposition setup,
//! keyboard shortcut routing, and decoupled [`AppMgrHostBridge`] binding.

use std::sync::{Arc, Mutex, Weak};

use nano_config::NanoAppManagerPreferences;
use nano_i18n::UiLocale;
use rune::{AnyWindowSpec, App, AppSpec, WindowOptions, WindowSpec};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, IsWindow, SetWindowLongPtrW, WS_EX_LAYERED,
};

use crate::ui::{
    NANOAPPMGR_DEFAULT_SIZE, NanoAppManagerState, app_manager_view, handle_app_manager_key_shortcut,
};

use super::actions::{handle_appmgr_action, handle_window_control};
use super::bridge::{AppMgrHostBridge, extract_win32_hwnd};
use super::controller::AppMgrWindowController;
use super::projection::{pref_sort_to_ui, project_preferences};

/// Initial configuration passed when constructing the NanoAppManager `App` and controller.
#[derive(Clone, Debug)]
pub struct AppMgrLaunchConfig {
    pub prefs: NanoAppManagerPreferences,
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub tiled_sidebar: bool,
    pub headless: bool,
    pub initial_scene: Option<String>,
}

impl Default for AppMgrLaunchConfig {
    fn default() -> Self {
        Self {
            prefs: NanoAppManagerPreferences::default(),
            locale: UiLocale::ZhCn,
            dark: false,
            reduce_transparency: false,
            reduce_motion: false,
            tiled_sidebar: false,
            headless: false,
            initial_scene: None,
        }
    }
}

impl AppMgrLaunchConfig {
    /// Snapshots preferences, locale, and appearance flags from `bridge`.
    #[must_use]
    pub fn from_bridge(
        bridge: &dyn AppMgrHostBridge,
        headless: bool,
        initial_scene: Option<&str>,
    ) -> Self {
        let (dark, reduce_transparency, reduce_motion, tiled_sidebar) = bridge.appearance();
        Self {
            prefs: bridge.preferences(),
            locale: bridge.locale(),
            dark,
            reduce_transparency,
            reduce_motion,
            tiled_sidebar,
            headless,
            initial_scene: initial_scene.map(str::to_owned),
        }
    }
}

/// Builds the lazy `"app_manager"` Rune [`AnyWindowSpec`] together with its live controller.
pub fn build_window_spec(
    bridge: Arc<dyn AppMgrHostBridge>,
    options: WindowOptions,
    headless: bool,
    initial_scene: Option<&str>,
) -> (AnyWindowSpec, Arc<Mutex<AppMgrWindowController>>) {
    let config = AppMgrLaunchConfig::from_bridge(bridge.as_ref(), headless, initial_scene);
    let (app, controller) = build_app_and_controller(Some(bridge), config);
    let spec = WindowSpec::from_app("app_manager", app)
        .options(options)
        .boxed();
    (spec, controller)
}

/// Constructs the Rune [`App`] and [`AppMgrWindowController`] for NanoAppManager without
/// requiring `shell-app` internals (suitable for both live shell mounting and headless tests).
pub fn build_app_and_controller(
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    config: AppMgrLaunchConfig,
) -> (App<NanoAppManagerState>, Arc<Mutex<AppMgrWindowController>>) {
    let spec = AppSpec {
        scenes: appmgr_scenes(),
        ..AppSpec::new(
            "NanoAppManager",
            NANOAPPMGR_DEFAULT_SIZE,
            NanoAppManagerState::default,
            app_manager_view,
        )
    };
    let mut app = App::new(spec);
    let handle = app.handle();

    let controller = Arc::new(Mutex::new(AppMgrWindowController::new(
        handle.clone(),
        bridge.clone(),
        config.prefs.clone(),
        config.locale,
        config.dark,
        config.reduce_transparency,
        config.reduce_motion,
        config.tiled_sidebar,
        config.headless,
    )));

    let mut initial_state = if config.headless {
        build_headless_initial_state(
            config.dark,
            config.reduce_transparency,
            config.initial_scene.as_deref(),
        )
    } else {
        NanoAppManagerState {
            locale: config.locale,
            dark: config.dark,
            reduce_transparency: config.reduce_transparency,
            reduce_motion: config.reduce_motion,
            tiled_sidebar: config.tiled_sidebar,
            sort_mode: pref_sort_to_ui(config.prefs.default_sort),
            prefs: project_preferences(&config.prefs),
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

    if !config.headless {
        app = attach_live_lifecycle(app, &controller, bridge);
    } else {
        // Keep the controller alive for the lifetime of the headless `App` so `Weak`
        // callback references inside `initial_state` never dangle if the caller drops
        // the returned controller handle.
        let ctrl_keepalive = Arc::clone(&controller);
        app = app.on_window_released(move |_wh| {
            if let Ok(mut ctrl) = ctrl_keepalive.lock() {
                ctrl.on_window_released();
            }
        });
    }

    (app, controller)
}

#[cfg(any(test, feature = "dev-tooling"))]
fn appmgr_scenes() -> &'static [super::scenes::AppMgrSceneEntry] {
    super::scenes::APPMGR_SCENES
}

#[cfg(not(any(test, feature = "dev-tooling")))]
type AppMgrSceneTuple = (&'static str, fn(&mut NanoAppManagerState));

#[cfg(not(any(test, feature = "dev-tooling")))]
fn appmgr_scenes() -> &'static [AppMgrSceneTuple] {
    &[]
}

#[cfg(any(test, feature = "dev-tooling"))]
fn build_headless_initial_state(
    dark: bool,
    reduce_transparency: bool,
    initial_scene: Option<&str>,
) -> NanoAppManagerState {
    let mut st = crate::ui::sample_main_state(dark, reduce_transparency);
    if let Some(scene) = initial_scene {
        super::scenes::apply_initial_appmgr_scene(&mut st, scene);
    }
    st
}

#[cfg(not(any(test, feature = "dev-tooling")))]
fn build_headless_initial_state(
    dark: bool,
    reduce_transparency: bool,
    _initial_scene: Option<&str>,
) -> NanoAppManagerState {
    NanoAppManagerState {
        dark,
        reduce_transparency,
        ..Default::default()
    }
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
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
) -> App<NanoAppManagerState> {
    let ctrl_open = Arc::clone(controller);
    let ctrl_rel = Arc::clone(controller);
    app.windowless()
        .release_gpu_when_closed()
        .on_focus(|state, focused, _| state.window_active = focused)
        .on_window(move |wh| {
            if let Some(hwnd) = extract_win32_hwnd(wh) {
                prepare_appmgr_hwnd(hwnd, bridge.as_deref());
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

/// Applies host standalone preparation and strips `WS_EX_LAYERED` (Gate 17) on NanoAppManager.
fn prepare_appmgr_hwnd(hwnd: isize, bridge: Option<&dyn AppMgrHostBridge>) {
    if hwnd == 0 {
        return;
    }
    if let Some(host) = bridge {
        host.prepare_window(hwnd);
    }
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
