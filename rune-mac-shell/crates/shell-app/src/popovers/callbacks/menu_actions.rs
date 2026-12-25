//! MenuBar, Window, Workspace, Recycle Bin, Downloads Stack, and Dock config action dispatch.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use crate::os_services::thread_pool::submit_mta;

use shell_ui::{
    DownloadsStackAction, ShellAction, UiLocale, parse_downloads_stack_action,
    parse_window_fan_action,
};
use shell_win32::{
    DesktopWindowPlacement, DockModifiers, MinAnimateSuppressor, MonitorMetrics,
    Win32WindowActionOps, capture_window_bgra, close_all_windows_for_app_hwnd, close_window,
    empty_recycle_bin, execute_dock_click, force_quit_app_by_hwnd, force_quit_window_process,
    lock_workstation, log_warn, minimize_all_windows_for_app_hwnd, minimize_window,
    open_computer_management, open_device_manager, open_disk_management, open_event_viewer,
    open_file_explorer, open_installed_apps, open_network_adapters_cpl, open_network_connections,
    open_path_safely, open_power_options, open_recycle_bin, open_run_dialog,
    open_system_about_settings, open_system_information, open_system_settings, open_task_manager,
    open_terminal, open_windows_search, resolve_downloads_folder, restart_system,
    set_desktop_icons_visible, shutdown_system, sign_out_user, sleep_system, toggle_show_desktop,
    toggle_window_topmost,
};

use crate::spotlight::SpotlightController;
use crate::state::ShellRuntime;

use super::super::control_center::apply_locale_everywhere;
use super::super::controller::PopoverController;
use super::super::window_fan::handle_window_fan_select_action;
use super::dock_actions::dispatch_dock_context_action;
use super::window_placement::animate_window_placement;

fn dispatch_shell_power_or_window_action(
    shell_action: &ShellAction,
    runtime: &Arc<ShellRuntime>,
) -> bool {
    match shell_action {
        ShellAction::OpenSystemInfo => {
            submit_mta(|| {
                if let Err(err) = open_system_information() {
                    eprintln!("[shell-app] open_system_information failed: {err}");
                }
            });
        }
        ShellAction::LockScreen { .. } => {
            crate::os_services::thread_pool::submit_mta(|| {
                if let Err(err) = lock_workstation() {
                    eprintln!("[shell-app] lock_workstation failed: {err}");
                }
            });
        }
        ShellAction::Sleep { .. } => {
            crate::os_services::thread_pool::submit_mta(|| {
                if let Err(err) = sleep_system() {
                    eprintln!("[shell-app] sleep_system failed: {err}");
                }
            });
        }
        ShellAction::Restart { .. } => {
            submit_mta(|| {
                if let Err(err) = restart_system() {
                    eprintln!("[shell-app] restart_system failed: {err}");
                }
            });
        }
        ShellAction::ShutDown { .. } => {
            submit_mta(|| {
                if let Err(err) = shutdown_system() {
                    eprintln!("[shell-app] shutdown_system failed: {err}");
                }
            });
        }
        ShellAction::SignOut { .. } => {
            submit_mta(|| {
                if let Err(err) = sign_out_user() {
                    eprintln!("[shell-app] sign_out_user failed: {err}");
                }
            });
        }
        ShellAction::CloseAllWindows { app_id: None } => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                crate::os_services::thread_pool::submit_mta(move || {
                    if let Err(err) = close_all_windows_for_app_hwnd(hwnd) {
                        eprintln!("[shell-app] close_all_windows_for_app_hwnd failed: {err}");
                    }
                });
            }
        }
        ShellAction::MinimizeAllWindows { app_id: None } => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                let animations_disabled = runtime.are_window_animations_disabled();
                crate::os_services::thread_pool::submit_mta(move || {
                    let _suppress = animations_disabled.then(MinAnimateSuppressor::suppress);
                    if let Err(err) = minimize_all_windows_for_app_hwnd(hwnd) {
                        eprintln!("[shell-app] minimize_all_windows_for_app_hwnd failed: {err}");
                    }
                });
            }
        }
        ShellAction::ForceQuitApp { app_id: None } => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                crate::os_services::thread_pool::submit_mta(move || {
                    if let Err(err) = force_quit_app_by_hwnd(hwnd) {
                        eprintln!("[shell-app] force_quit_app_by_hwnd failed: {err}");
                    }
                });
            }
        }
        _ => return false,
    }
    true
}

fn dispatch_shell_action(shell_action: ShellAction, runtime: &Arc<ShellRuntime>) -> bool {
    if dispatch_shell_power_or_window_action(&shell_action, runtime) {
        return true;
    }
    match shell_action {
        ShellAction::ToggleDoNotDisturb => {
            let _ = runtime.toggle_do_not_disturb();
            true
        }
        ShellAction::ToggleReduceMotion => {
            let _ = runtime.toggle_reduce_motion_override();
            true
        }
        ShellAction::HideOtherApps {
            target_app_id: Some(ref app_id),
        } => {
            if let Some((_, mut input)) =
                runtime.build_dock_click_input(app_id, DockModifiers::default())
            {
                input.modifiers = DockModifiers {
                    alt: true,
                    ctrl: true,
                    win: false,
                    shift: false,
                };
                let rt_hide = Arc::clone(runtime);
                submit_mta(move || {
                    let mut ops = Win32WindowActionOps;
                    if let Err(err) = execute_dock_click(&mut ops, &input) {
                        log_warn(format!(
                            "[shell-app] hide_others via execute_dock_click failed: {err}"
                        ));
                        eprintln!("[shell-app] hide_others via execute_dock_click failed: {err}");
                    }
                    rt_hide.request_tracker_refresh(false);
                });
            }
            true
        }
        _ => false,
    }
}

fn dispatch_apple_system_tool_action(action_id: &str, runtime: &Arc<ShellRuntime>) -> bool {
    match action_id {
        "apple:settings" | "ws:settings" => {
            submit_mta(|| {
                if let Err(err) = open_system_settings() {
                    eprintln!("[shell-app] open_system_settings failed: {err}");
                }
            });
        }
        "apple:installed_apps" => {
            submit_mta(|| {
                if let Err(err) = open_installed_apps() {
                    eprintln!("[shell-app] open_installed_apps failed: {err}");
                }
            });
        }
        "apple:power_options" => {
            submit_mta(|| {
                if let Err(err) = open_power_options() {
                    eprintln!("[shell-app] open_power_options failed: {err}");
                }
            });
        }
        "apple:system_about" => {
            submit_mta(|| {
                if let Err(err) = open_system_about_settings() {
                    eprintln!("[shell-app] open_system_about_settings failed: {err}");
                }
            });
        }
        "apple:network_connections" => {
            submit_mta(|| {
                if let Err(err) = open_network_connections() {
                    eprintln!("[shell-app] open_network_connections failed: {err}");
                }
            });
        }
        "apple:network_adapters" => {
            submit_mta(|| {
                if let Err(err) = open_network_adapters_cpl() {
                    eprintln!("[shell-app] open_network_adapters_cpl failed: {err}");
                }
            });
        }
        "apple:device_manager" => {
            submit_mta(|| {
                if let Err(err) = open_device_manager() {
                    eprintln!("[shell-app] open_device_manager failed: {err}");
                }
            });
        }
        "apple:disk_management" => {
            submit_mta(|| {
                if let Err(err) = open_disk_management() {
                    eprintln!("[shell-app] open_disk_management failed: {err}");
                }
            });
        }
        "apple:event_viewer" => {
            submit_mta(|| {
                if let Err(err) = open_event_viewer() {
                    eprintln!("[shell-app] open_event_viewer failed: {err}");
                }
            });
        }
        "apple:computer_management" => {
            submit_mta(|| {
                if let Err(err) = open_computer_management() {
                    eprintln!("[shell-app] open_computer_management failed: {err}");
                }
            });
        }
        "apple:taskmgr" | "ws:taskmgr" => {
            let use_monitor = runtime
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .nano_monitor
                .enabled;
            if use_monitor {
                runtime.open_monitor_window(None);
            } else {
                submit_mta(|| {
                    if let Err(err) = open_task_manager() {
                        eprintln!("[shell-app] open_task_manager failed: {err}");
                    }
                });
            }
        }
        "apple:explorer" => {
            if runtime.should_route_dock_finder_to_files() {
                runtime.open_files(None);
            } else {
                submit_mta(|| {
                    if let Err(err) = open_file_explorer() {
                        eprintln!("[shell-app] open_file_explorer failed: {err}");
                    }
                });
            }
        }
        "apple:terminal" => {
            submit_mta(|| {
                if let Err(err) = open_terminal(false) {
                    eprintln!("[shell-app] open_terminal failed: {err}");
                }
            });
        }
        "apple:terminal_admin" => {
            submit_mta(|| {
                if let Err(err) = open_terminal(true) {
                    eprintln!("[shell-app] open_terminal(admin) failed: {err}");
                }
            });
        }
        "apple:win_search" => {
            submit_mta(|| {
                if let Err(err) = open_windows_search() {
                    eprintln!("[shell-app] open_windows_search failed: {err}");
                }
            });
        }
        "apple:run" => {
            submit_mta(|| {
                if let Err(err) = open_run_dialog() {
                    eprintln!("[shell-app] open_run_dialog failed: {err}");
                }
            });
        }
        "apple:desktop" => {
            submit_mta(|| {
                if let Err(err) = toggle_show_desktop() {
                    eprintln!("[shell-app] toggle_show_desktop failed: {err}");
                }
            });
        }
        _ => return false,
    }
    true
}

fn dispatch_apple_power_and_workspace_action(
    action_id: &str,
    trigger_monitor_id: Option<isize>,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) -> bool {
    match action_id {
        "apple:search" | "ws:spotlight" => {
            let _ = runtime.advance_focus_intent_gen();
            let _ = SpotlightController::open_on_monitor(
                spotlight,
                trigger_monitor_id,
                runtime,
                popovers,
            );
        }
        "apple:lock" => {
            crate::os_services::thread_pool::submit_mta(|| {
                if let Err(err) = lock_workstation() {
                    eprintln!("[shell-app] lock_workstation failed: {err}");
                }
            });
        }
        "apple:sleep" => {
            crate::os_services::thread_pool::submit_mta(|| {
                if let Err(err) = sleep_system() {
                    eprintln!("[shell-app] sleep_system failed: {err}");
                }
            });
        }
        "apple:restart" | "apple:restart_direct" => {
            submit_mta(|| {
                if let Err(err) = restart_system() {
                    eprintln!("[shell-app] restart_system failed: {err}");
                }
            });
        }
        "apple:shutdown" | "apple:shutdown_direct" => {
            submit_mta(|| {
                if let Err(err) = shutdown_system() {
                    eprintln!("[shell-app] shutdown_system failed: {err}");
                }
            });
        }
        "apple:sign_out" | "apple:sign_out_direct" => {
            submit_mta(|| {
                if let Err(err) = sign_out_user() {
                    eprintln!("[shell-app] sign_out_user failed: {err}");
                }
            });
        }
        "apple:autohide" | "ws:autohide" => {
            let _ = runtime.toggle_dock_auto_hide();
        }
        "apple:toggle_lang" | "ws:toggle_lang" => {
            let next = runtime.locale().toggle();
            apply_locale_everywhere(next, runtime, popovers, spotlight);
        }
        "apple:quit" => {
            runtime.request_user_quit();
        }
        "ws:desktop_icons" => {
            let target = !runtime.desktop_icons_visible.load(Ordering::Acquire);
            let rt = Arc::clone(runtime);
            crate::os_services::thread_pool::submit_mta(move || match set_desktop_icons_visible(target) {
                Ok(vis) => rt.persist_desktop_icons_visible_toggle(vis),
                Err(err) => eprintln!("[shell-app] set_desktop_icons_visible failed: {err}"),
            });
        }
        _ => {
            if let Some(raw_lang) = action_id
                .strip_prefix("apple:lang:")
                .or_else(|| action_id.strip_prefix("ws:lang:"))
                && let Some(target_locale) = UiLocale::from_code(raw_lang)
            {
                apply_locale_everywhere(target_locale, runtime, popovers, spotlight);
                return true;
            }
            return false;
        }
    }
    true
}

fn dispatch_window_action(action_id: &str, runtime: &Arc<ShellRuntime>) -> bool {
    match action_id {
        "win:tile_left" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                animate_window_placement(hwnd, DesktopWindowPlacement::LeftHalf, runtime);
            }
        }
        "win:tile_right" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                animate_window_placement(hwnd, DesktopWindowPlacement::RightHalf, runtime);
            }
        }
        "win:center_75" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                animate_window_placement(hwnd, DesktopWindowPlacement::Center75Percent, runtime);
            }
        }
        "win:maximize" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                animate_window_placement(hwnd, DesktopWindowPlacement::Fill, runtime);
            }
        }
        "win:minimize" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                let _ = runtime.advance_focus_intent_gen();
                if crate::features::stage_manager_bridge::arbitrate_minimize(
                    runtime,
                    hwnd,
                    nano_shell_api::MinimizeSource::Programmatic,
                ) != nano_shell_api::MinimizeDecision::PassThrough
                {
                    return true;
                }
                if let Some(sm) = runtime
                    .stage_manager_handle()
                    .filter(|sm| sm.is_enabled_and_should_handle_minimize(hwnd))
                    && sm.request_minimize_window(hwnd)
                {
                    return true;
                }
                let animations_disabled = runtime.are_window_animations_disabled();
                if !animations_disabled && let Some(client) = runtime.genie_client() {
                    let icon_rect = runtime.dock_slot_screen_rect_px(None, hwnd);
                    let dock_hwnd = runtime.dock_hwnd();
                    let duration_ms = runtime.current_motion_config().measured.minimize_genie_ms;
                    crate::os_services::thread_pool::submit_mta(move || {
                        if client.are_animations_disabled() {
                            let _suppress = MinAnimateSuppressor::suppress();
                            if let Err(err) = minimize_window(hwnd) {
                                eprintln!("[shell-app] minimize_window failed: {err}");
                            }
                            return;
                        }
                        let snap = capture_window_bgra(hwnd);
                        client.minimize_explicit(
                            hwnd,
                            vec![hwnd],
                            snap,
                            icon_rect,
                            dock_hwnd,
                            duration_ms,
                            false,
                        );
                    });
                } else {
                    crate::os_services::thread_pool::submit_mta(move || {
                        let _suppress = animations_disabled.then(MinAnimateSuppressor::suppress);
                        if let Err(err) = minimize_window(hwnd) {
                            eprintln!("[shell-app] minimize_window failed: {err}");
                        }
                    });
                }
            }
        }
        "win:topmost" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                crate::os_services::thread_pool::submit_mta(move || {
                    if let Err(err) = toggle_window_topmost(hwnd) {
                        eprintln!("[shell-app] toggle_window_topmost failed: {err}");
                    }
                });
            }
        }
        "win:close" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                crate::os_services::thread_pool::submit_mta(move || {
                    if let Err(err) = close_window(hwnd) {
                        eprintln!("[shell-app] close_window failed: {err}");
                    }
                });
            }
        }
        "win:force_quit" => {
            if let Some(hwnd) = runtime.active_foreground_target_hwnd() {
                crate::os_services::thread_pool::submit_mta(move || {
                    if let Err(err) = force_quit_window_process(hwnd) {
                        eprintln!("[shell-app] force_quit_window_process failed: {err}");
                    }
                });
            }
        }
        _ => return false,
    }
    true
}

fn dispatch_dock_config_and_special_action(
    action_id: &str,
    trigger_monitor: Option<MonitorMetrics>,
    runtime: &Arc<ShellRuntime>,
) -> bool {
    match action_id {
        "trash:open" => {
            submit_mta(|| {
                if let Err(err) = open_recycle_bin() {
                    eprintln!("[shell-app] open_recycle_bin failed: {err}");
                }
            });
        }
        "trash:empty" => {
            let rt = Arc::clone(runtime);
            submit_mta(move || {
                if let Err(err) = empty_recycle_bin() {
                    eprintln!("[shell-app] empty_recycle_bin failed: {err}");
                }
                rt.refresh_recycle_bin_with_followup();
            });
        }
        "downloads:open" => {
            let folder_override = runtime.downloads_folder_override();
            if runtime.should_route_dock_finder_to_files() {
                let dir = resolve_downloads_folder(folder_override.as_deref());
                runtime.open_files(dir);
            } else {
                submit_mta(move || {
                    if let Some(dir) = resolve_downloads_folder(folder_override.as_deref())
                        && let Err(err) = open_path_safely(&dir)
                    {
                        eprintln!("[shell-app] open Downloads folder failed: {err}");
                    }
                });
            }
        }
        action if action.starts_with("stack:") => runtime.edit_stack_action(&action["stack:".len()..]),
        "downloads:remove" => runtime.set_downloads_stack_enabled(false),
        "apps:open" => {
            let _ = runtime.advance_focus_intent_gen();
            runtime.toggle_apps_launcher(trigger_monitor);
        }
        "apps:add" => {
            runtime.open_add_apps_dialog();
        }
        "apps:remove" => runtime.set_show_apps_launcher(false),
        "dock_cfg:autohide" => {
            let _ = runtime.toggle_dock_auto_hide();
        }
        "dock_cfg:show_recents" => {
            runtime.set_show_recents(!runtime.show_recents_enabled());
        }
        "dock_cfg:downloads_stack" => {
            runtime.set_downloads_stack_enabled(!runtime.downloads_stack_enabled());
        }
        "dock_cfg:show_apps_launcher" => {
            runtime.set_show_apps_launcher(!runtime.show_apps_launcher_enabled());
        }
        "dock_cfg:separate_spaces" | "dock_cfg:secondary_docks" => {
            runtime.set_separate_spaces_enabled(!runtime.separate_spaces_enabled());
        }
        "dock_cfg:icon_tiles" => {
            runtime.set_icon_tiles_enabled(!runtime.icon_tiles_enabled());
        }
        _ => return false,
    }
    true
}

pub(super) fn dispatch_menu_action(
    action_id: &str,
    trigger_monitor: Option<MonitorMetrics>,
    trigger_monitor_id: Option<isize>,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    if action_id == "cc:monitor" {
        let use_monitor = {
            let store = runtime
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mon = &store.settings().preferences.nano_monitor;
            mon.enabled && mon.menubar_click_opens_monitor
        };
        if use_monitor {
            runtime.open_monitor_window(None);
            return;
        }
    }
    if let Some(target)=match action_id {
        "cc:panel"=>Some("control.exe"),
        "cc:security"=>Some("windowsdefender:"),
        "cc:display"=>Some("ms-settings:display"),
        "cc:monitor"=>Some("taskmgr.exe"),
        "cc:media"=>Some("ms-settings:apps-volume"),
        _=>None,
    } {
        let _=shell_win32::open_settings_uri(target);
        return;
    }
    if action_id == "shell:dock_items" {
        runtime.open_settings_page(8);
        return;
    }
    if action_id == "shell:dock_preferences" {
        runtime.open_settings_page(1);
        return;
    }
    if action_id == "shell:preferences" {
        runtime.open_settings_window();
        return;
    }
    if let Some(command) = action_id.strip_prefix("foreground-menu:") {
        runtime.invoke_application_menu(command);
        return;
    }
    #[cfg(feature = "feat-widgets")]
    if (action_id.starts_with("widgets:") || action_id.starts_with("wcard:"))
        && let Some(host) = crate::features::widgets_bridge::active_widgets_handle()
    {
        let eff_mon_id = trigger_monitor_id.or_else(|| {
            trigger_monitor.and_then(|m| {
                let cx = m.origin_phys.0 + m.size_phys.0 / 2;
                let cy = m.origin_phys.1 + m.size_phys.1 / 2;
                runtime
                    .current_monitor_topology()
                    .monitor_at_point(cx, cy)
                    .map(|d| d.hmonitor)
            })
        });
        let handled = if action_id.starts_with("widgets:") {
            host.handle_widgets_menu_action_on_monitor(action_id, eff_mon_id)
        } else {
            host.handle_card_menu_action_on_monitor(action_id, eff_mon_id)
        };
        if handled {
            return;
        }
    }

    if let Some(shell_action) =
        ShellAction::from_menu_action_id(action_id, runtime.is_option_alt_held())
        && dispatch_shell_action(shell_action, runtime)
    {
        return;
    }

    if dispatch_apple_system_tool_action(action_id, runtime)
        || dispatch_apple_power_and_workspace_action(
            action_id,
            trigger_monitor_id,
            runtime,
            popovers,
            spotlight,
        )
        || dispatch_window_action(action_id, runtime)
        || dispatch_dock_config_and_special_action(action_id, trigger_monitor, runtime)
    {
        return;
    }

    if let Some(fan_action) = parse_window_fan_action(action_id) {
        let _ = runtime.advance_focus_intent_gen();
        handle_window_fan_select_action(fan_action.hwnd, fan_action.is_minimized, runtime);
        return;
    }
    if let Some(sr_action) = shell_ui::parse_safely_remove_action(action_id) {
        crate::popovers::handle_safely_remove_action(sr_action, runtime, popovers);
        return;
    }
    if let Some(stack_action) = parse_downloads_stack_action(action_id) {
        match stack_action {
            DownloadsStackAction::OpenFolder(path)
                if runtime.should_route_dock_finder_to_files() =>
            {
                let trimmed = path.trim();
                let target = (!trimmed.is_empty()).then(|| std::path::PathBuf::from(trimmed));
                runtime.open_files(target);
            }
            DownloadsStackAction::OpenItem(path) | DownloadsStackAction::OpenFolder(path) => {
                if !path.trim().is_empty() {
                    submit_mta(move || {
                        if let Err(err) = open_path_safely(Path::new(&path)) {
                            eprintln!("[shell-app] open_path_safely failed: {err}");
                        }
                    });
                }
            }
        }
        return;
    }
    if let Some(sz_str) = action_id.strip_prefix("dock_cfg:size:") {
        if let Ok(sz) = sz_str.parse::<u32>() {
            runtime.set_dock_icon_size_dip(sz);
        }
        return;
    }
    if let Some(mag_str) = action_id.strip_prefix("dock_cfg:magnify:") {
        if let Ok(pct) = mag_str.parse::<u32>() {
            runtime.set_dock_magnify_percent(pct);
        }
        return;
    }
    dispatch_dock_context_action(action_id, runtime);
}
