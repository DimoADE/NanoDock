//! Deterministic post-loop thread join, slot cleanup, and host teardown.

use std::sync::Mutex;
use std::sync::atomic::Ordering;

use shell_win32::{
    set_screenshot_overlay_active_hint, set_screenshot_overlay_wake_callback,
    set_tray_hover_winevent_watch,
};

use crate::app::dock_compositor::{
    DOCK_BLANK_RCLICK_SLOT, DOCK_COMPOSITOR_SLOT, DOCK_ICON_DRAIN_SLOT,
    MULTI_MONITOR_RECONCILE_SLOT, PENDING_DOCK_DPI_SYNC, PENDING_DOCK_REPOSITION,
};
use crate::app::menubar_compositor::MENUBAR_COMPOSITOR_SLOT;

use super::host_bundle::ShellHostBundle;

/// Detaches secondary desktop widget hosts before feature-registry teardown releases the
/// underlying widgets controller and bridge.
fn detach_secondary_widgets_before_feature_shutdown(hosts: &ShellHostBundle) {
    #[cfg(feature = "feat-widgets")]
    {
        if let Some(widgets_host) = crate::features::widgets_bridge::active_widgets_handle() {
            if let Ok(mut host) = hosts.secondary_desktop_widgets_host.lock() {
                host.detach_all(
                    widgets_host.bridge().as_ref(),
                    Some(widgets_host.controller()),
                );
            }
            if let Ok(mut ctrl) = widgets_host.controller().lock() {
                ctrl.shutdown();
            }
        }
    }
    #[cfg(not(feature = "feat-widgets"))]
    let _ = hosts;
}

/// Unconditionally clears every process-global feature bridge, overlay controller, and hook slot
/// so headless sessions or early exits prior to Frame 0 never leak stale static references.
fn clear_all_static_bridge_and_hook_slots() {
    crate::features::sysmon_bridge::shutdown_monitor_service();
    crate::features::search_bridge::shutdown_search_slots();
    crate::features::files_bridge::shutdown_files();
    crate::features::archive_bridge::shutdown_archive_services();
    crate::features::appmgr_bridge::shutdown_appmgr_services();
    crate::features::stage_manager_bridge::shutdown_stage_manager();
    crate::features::island_bridge::shutdown();
    crate::features::widgets_bridge::shutdown_widgets();
    crate::radial_menu::clear_radial_controller();
    crate::app::core_hooks::clear_all();
    crate::shortcuts::clear_shortcut_hooks();
    crate::settings_window::clear_settings_window_hook();
}

/// Stops and joins the post-Frame-0 bootstrapper, clears all global Win32 compositor/hook
/// slots, detaches multi-monitor hosts, and drops shared hosts in dependency order before
/// the caller drops `ExplorerGuard`.
///
/// Returns any live [`shell_win32::InstanceReplaceListener`] so the caller can keep
/// `Local\RuneMacShellReplaceEvent` alive until *after* `ExplorerGuard::drop` and
/// `emergency_restore_all()` finish, preventing a replacing instance from racing teardown.
pub(super) fn stop_bootstrap_and_teardown_hosts(
    hosts: ShellHostBundle,
) -> Option<shell_win32::InstanceReplaceListener> {
    // Stop and join the post-Frame-0 bootstrapper BEFORE tearing down LiveServices & ExplorerGuard.
    hosts.bootstrap_stop.store(true, Ordering::Release);
    hosts.frame0_gate.notify_ready();
    if let Ok(mut slot) = hosts.bootstrap_thread.lock()
        && let Some(handle) = slot.take()
    {
        let _ = handle.join();
    }

    let replace_listener = hosts
        .live_services
        .lock()
        .ok()
        .and_then(|mut svc| svc._replace_listener.take());

    // Tear down live threads, hooks, and Win32 compositor bindings BEFORE releasing ExplorerGuard & AppBar.
    set_tray_hover_winevent_watch(0, 0, None);
    set_screenshot_overlay_wake_callback(None);
    set_screenshot_overlay_active_hint(false);
    crate::app::event_loop::set_internal_shot_active(false);
    shell_compositor::set_shell_overlay_screenshot_yielded(false);
    let shot_ctrl = hosts
        .shot_controller
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(ctrl) = shot_ctrl {
        ctrl.shutdown();
    }
    crate::features::capture_bridge::shutdown_capture();
    if let Some(slot) = MENUBAR_COMPOSITOR_SLOT.get() {
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    *DOCK_COMPOSITOR_SLOT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    *PENDING_DOCK_REPOSITION
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    *PENDING_DOCK_DPI_SYNC
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    *DOCK_BLANK_RCLICK_SLOT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    *MULTI_MONITOR_RECONCILE_SLOT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    *DOCK_ICON_DRAIN_SLOT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;

    let teardown_rt = hosts
        .live_services
        .lock()
        .ok()
        .and_then(|svc| svc.runtime.clone());
    detach_secondary_widgets_before_feature_shutdown(&hosts);
    if let Some(ref rt) = teardown_rt {
        rt.shutdown_feature_registry();
        rt.flush_settings_store();
        rt.shutdown_nano_island();
        rt.shutdown_monitor_service();
        crate::features::search_bridge::shutdown_search(rt);
        rt.stop_and_join_workarea_setup();
        if let Ok(mut docks) = hosts.secondary_docks.lock() {
            docks.clear(rt);
        }
        if let Ok(mut host) = hosts.secondary_menubar_host.lock() {
            host.detach_all(rt);
        }
        if let Ok(mut host) = hosts.home_indicator_host.lock() {
            host.detach_all(rt);
        }
    }
    clear_all_static_bridge_and_hook_slots();
    drop(teardown_rt);
    drop(hosts);
    replace_listener
}
