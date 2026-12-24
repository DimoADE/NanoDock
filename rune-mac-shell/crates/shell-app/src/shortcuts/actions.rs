//! Runtime action triggers for the 5 global shortcuts (Dock, Tray, Launcher, Notifications, Radial Menu).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use shell_compositor::inject_alt_menu_mask_keyup;
use shell_win32::{
    ParsedShortcut, SHORTCUT_MOD_ALT, SHORTCUT_MOD_CTRL, SHORTCUT_MOD_SHIFT, SHORTCUT_MOD_WIN,
    ShortcutAction, ShortcutTrigger, get_cursor_pos_px,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_RWIN,
    VK_SHIFT,
};

use crate::popovers::{PopoverController, toggle_notification_center_from_hotkey};
use crate::radial_menu::RadialMenuController;
use crate::spotlight::SpotlightController;
use crate::state::{ShellRuntime, ShotTriggerAction};

fn resolve_radial_controller(
    runtime: &ShellRuntime,
) -> Option<&Mutex<RadialMenuController>> {
    OnceLock::get(&runtime.hooks.radial_menu_controller)?
        .downcast_ref::<Mutex<RadialMenuController>>()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[inline]
pub(crate) fn is_vk_down(vk: i32) -> bool {
    (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
}

/// Samples live modifier flags (`SHORTCUT_MOD_*`) synchronously via `GetAsyncKeyState`.
pub(crate) fn current_live_modifiers() -> u32 {
    let mut mods = 0u32;
    if is_vk_down(VK_MENU.0 as i32) {
        mods |= SHORTCUT_MOD_ALT;
    }
    if is_vk_down(VK_CONTROL.0 as i32) {
        mods |= SHORTCUT_MOD_CTRL;
    }
    if is_vk_down(VK_SHIFT.0 as i32) {
        mods |= SHORTCUT_MOD_SHIFT;
    }
    if is_vk_down(VK_LWIN.0 as i32) || is_vk_down(VK_RWIN.0 as i32) {
        mods |= SHORTCUT_MOD_WIN;
    }
    mods
}

/// Dispatches one of the instant global shortcut actions.
pub(crate) fn trigger_instant_action(
    action: ShortcutAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    match action {
        ShortcutAction::OpenDock => trigger_open_dock(runtime),
        ShortcutAction::OpenTray => trigger_open_tray(runtime),
        ShortcutAction::OpenLauncher => trigger_open_launcher(runtime),
        ShortcutAction::OpenNotifications => {
            trigger_open_notifications(runtime, popovers, spotlight);
        }
        ShortcutAction::OpenSpotlight => {
            trigger_open_spotlight(runtime, popovers, spotlight);
        }
        ShortcutAction::OpenFiles => trigger_open_files(runtime),
        ShortcutAction::CaptureScreenshot => {
            trigger_shot_if_enabled(runtime, ShotTriggerAction::Capture);
        }
        ShortcutAction::OpenShotHistory => {
            trigger_shot_if_enabled(runtime, ShotTriggerAction::ToggleHistory);
        }
        ShortcutAction::OpenMonitor => {
            runtime.open_monitor_window(None);
        }
        ShortcutAction::OpenSearch => {
            runtime.open_search_window(None);
        }
        ShortcutAction::OpenArchive => {
            if runtime.archive_preferences().enabled {
                runtime.open_archive_hub();
            }
        }
        ShortcutAction::OpenAppManager => {
            if runtime.appmgr_preferences().enabled {
                runtime.open_app_manager_window(None, false);
            }
        }
        ShortcutAction::ToggleIsland => {
            runtime.toggle_nano_island();
        }
        ShortcutAction::RadialMenu => {}
    }
}

fn trigger_shot_if_enabled(runtime: &Arc<ShellRuntime>, action: ShotTriggerAction) {
    let enabled = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .shot
        .enabled;
    if enabled {
        runtime.trigger_shot_action(action);
    }
}

fn trigger_open_dock(runtime: &Arc<ShellRuntime>) {
    let topology = runtime.current_monitor_topology();
    let monitor_id = get_cursor_pos_px()
        .and_then(|(cx, cy)| topology.monitor_at_point(cx, cy))
        .map(|m| m.hmonitor)
        .filter(|&id| id != 0)
        .unwrap_or_else(|| runtime.active_dock_monitor());
    runtime.request_home_indicator_dock_wake(monitor_id, now_ms());
}

fn trigger_open_tray(runtime: &Arc<ShellRuntime>) {
    let next_expanded = !runtime.tray_is_expanded();
    runtime.set_tray_expanded_from_ui(next_expanded, 0);
}

fn trigger_open_launcher(runtime: &Arc<ShellRuntime>) {
    let topology = runtime.current_monitor_topology();
    let monitor = get_cursor_pos_px()
        .and_then(|(cx, cy)| topology.monitor_at_point(cx, cy))
        .map(|m| m.metrics);
    runtime.toggle_apps_launcher(monitor);
}

fn trigger_open_notifications(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    let rt = Arc::clone(runtime);
    let pop = Arc::clone(popovers);
    let spot = Arc::clone(spotlight);
    runtime.windows.menubar_handle.update_if(move |_, _| {
        toggle_notification_center_from_hotkey(&rt, &pop, &spot);
        false
    });
}

fn trigger_open_spotlight(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    let rt = Arc::clone(runtime);
    let pop = Arc::clone(popovers);
    let spot = Arc::clone(spotlight);
    runtime.windows.spotlight_handle.update(move |state, _| {
        let _ = SpotlightController::trigger_with_state(&spot, None, state, &rt, &pop);
    });
}

fn trigger_open_files(runtime: &Arc<ShellRuntime>) {
    if runtime.files_preferences().enabled
        && let Some(cb) = OnceLock::get(&runtime.hooks.open_files_cb)
    {
        cb(None);
    } else {
        crate::os_services::thread_pool::submit_mta(|| {
            if let Err(err) = shell_win32::open_file_explorer() {
                eprintln!("[shell-app] Shortcut OpenFiles fallback open_file_explorer failed: {err}");
            }
        });
    }
}

/// Opens the 4-sector radial quick menu at the current cursor position and spawns a short-lived
/// 120 Hz tracking thread that highlights hovered sectors and commits on key/wheel release.
pub(crate) fn begin_radial_hold_session(
    chord: ParsedShortcut,
    runtime: &Arc<ShellRuntime>,
    radial_active: &Arc<AtomicBool>,
    middle_released: &Arc<AtomicBool>,
) {
    if radial_active.swap(true, Ordering::AcqRel) {
        return;
    }
    middle_released.store(false, Ordering::Release);

    if (chord.modifiers & SHORTCUT_MOD_ALT) != 0 {
        inject_alt_menu_mask_keyup();
    }

    let cursor_px = get_cursor_pos_px().unwrap_or((960, 540));
    if let Some(ctrl_arc) = resolve_radial_controller(runtime)
        && let Ok(mut ctrl) = ctrl_arc.lock()
    {
        ctrl.open_at_cursor(cursor_px, runtime);
    } else {
        radial_active.store(false, Ordering::Release);
        return;
    }

    let rt = Arc::clone(runtime);
    let active_flag = Arc::clone(radial_active);
    let released_flag = Arc::clone(middle_released);
    let spawn_res = std::thread::Builder::new()
        .name("shell-radial-track".into())
        .spawn(move || {
            let started = Instant::now();
            let mut commit = true;
            loop {
                std::thread::sleep(Duration::from_millis(8));
                if is_vk_down(VK_ESCAPE.0 as i32) || is_vk_down(VK_RBUTTON.0 as i32) {
                    commit = false;
                    break;
                }
                if let Some(pos) = get_cursor_pos_px()
                    && let Some(ctrl_arc) = resolve_radial_controller(&rt)
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.update_cursor_px(pos);
                }
                let trigger_held = match chord.trigger {
                    ShortcutTrigger::MiddleMouseHold => {
                        !released_flag.load(Ordering::Acquire) && is_vk_down(VK_MBUTTON.0 as i32)
                    }
                    ShortcutTrigger::Key(vk) => is_vk_down(vk as i32),
                };
                let mods_held = (current_live_modifiers() & chord.modifiers) == chord.modifiers;
                if !trigger_held || !mods_held {
                    break;
                }
                // Safety ceiling so a lost key-up event can never wedge the overlay permanently.
                if started.elapsed() > Duration::from_secs(30) {
                    commit = false;
                    break;
                }
            }
            if let Some(ctrl_arc) = resolve_radial_controller(&rt)
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.finish(commit, &rt);
            }
            active_flag.store(false, Ordering::Release);
        });
    if spawn_res.is_err() {
        if let Some(ctrl_arc) = resolve_radial_controller(runtime)
            && let Ok(mut ctrl) = ctrl_arc.lock()
        {
            ctrl.finish(false, runtime);
        }
        radial_active.store(false, Ordering::Release);
    }
}
