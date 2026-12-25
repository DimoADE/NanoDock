//! Multi-window Dock hover fan (`WindowFan`) content builder, thumbnail capture worker,
//! monitor-aware opener, and selection action handler.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use shell_ui::{
    PopoverContent, RgbaImage, UiLocale, WINDOW_FAN_MAX_CARDS, WindowFanCard,
    is_virtual_apps_launcher_id,
};
use shell_win32::{
    MinAnimateSuppressor, allow_set_foreground_window_any, capture_window_rgba_thumbnail,
    close_window, downscale_bgra_to_rgba_thumbnail, focus_specific_hwnd, is_hwnd_app_hidden,
    restore_or_reopen_hwnd,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SC_MAXIMIZE, SW_SHOWMAXIMIZED,
    ShowWindowAsync, WM_SYSCOMMAND,
};

use crate::state::{MINIMIZED_BG_APP_PREFIX, ShellRuntime};

use super::controller::{ActivePopoverSource, PopoverController, PopoverMonitorContext};

/// Builds the frame-0 [`PopoverContent::WindowFan`] payload for `app_id` (returning `None` if the
/// app has no open windows). Populates cached fallback app icons
/// immediately with zero disk/Win32 I/O and returns `(hwnd, is_minimized)` capture targets for the
/// asynchronous background thumbnail worker (capped at [`WINDOW_FAN_MAX_CARDS`]).
pub fn build_window_fan_content(
    app_id: &str,
    locale: UiLocale,
    runtime: &ShellRuntime,
) -> Option<(PopoverContent, Vec<(isize, bool)>)> {
    if is_virtual_apps_launcher_id(app_id) {
        return None;
    }
    let entry = runtime.find_dock_entry_by_app_id(app_id)?;
    let preview_size = runtime.stores.settings_store.lock()
        .unwrap_or_else(|e| e.into_inner()).settings().dock_preview_size;
    if let Some(bg_app_id) = entry.app_id.strip_prefix(MINIMIZED_BG_APP_PREFIX) {
        let target_entry = runtime
            .find_dock_entry_by_app_id(bg_app_id)
            .unwrap_or_else(|| entry.clone());
        let bg = runtime.closed_window_preview_for_entry(&target_entry, false)?;
        let fallback_icon: Option<RgbaImage> =
            runtime.icon_store.dock_fallback_rgba(&target_entry.app_id);
        let mut card = WindowFanCard::new(bg.hwnd, bg.title, false, true)
            .with_app_icon(fallback_icon);
        card.thumbnail = bg
            .pixels
            .to_rgba()
            .and_then(|(w, h, rgba)| RgbaImage::new(w, h, rgba));
        card.preview_size = preview_size;
        runtime.set_window_fan_bg_target(Some((bg.hwnd, target_entry.app_id.clone())));
        return Some((
            PopoverContent::WindowFan {
                app_id: target_entry.app_id,
                app_name: target_entry.title,
                windows: vec![card],
                locale,
            },
            Vec::new(),
        ));
    }
    if entry.windows.is_empty() {
        let bg = runtime.closed_window_preview_for_entry(&entry, false)?;
        let fallback_icon: Option<RgbaImage> = runtime.icon_store.dock_fallback_rgba(&entry.app_id);
        let mut card = WindowFanCard::new(bg.hwnd, bg.title, false, true)
            .with_app_icon(fallback_icon);
        card.thumbnail = bg
            .pixels
            .to_rgba()
            .and_then(|(w, h, rgba)| RgbaImage::new(w, h, rgba));
        card.preview_size = preview_size;
        runtime.set_window_fan_bg_target(Some((bg.hwnd, entry.app_id.clone())));
        return Some((
            PopoverContent::WindowFan {
                app_id: entry.app_id,
                app_name: entry.title,
                windows: vec![card],
                locale,
            },
            Vec::new(),
        ));
    }
    runtime.set_window_fan_bg_target(None);
    let fallback_icon: Option<RgbaImage> = runtime.icon_store.dock_fallback_rgba(&entry.app_id);
    let mut cards = Vec::with_capacity(entry.windows.len().min(WINDOW_FAN_MAX_CARDS));
    let mut targets = Vec::with_capacity(entry.windows.len().min(WINDOW_FAN_MAX_CARDS));
    // Keep older windows on the left and the active window on the right.
    let mut ordered: Vec<_> = entry.windows.iter().take(WINDOW_FAN_MAX_CARDS).collect();
    ordered.reverse();
    ordered.sort_by_key(|w| w.is_active);
    for w in ordered {
        let title = if w.title.trim().is_empty() {
            entry.title.clone()
        } else {
            w.title.clone()
        };
        let mut card = WindowFanCard::new(w.hwnd, title, w.is_active, w.is_minimized)
            .with_app_icon(fallback_icon.clone());
        if w.is_minimized {
            card.thumbnail = runtime.foreground_preview(w.hwnd)
                .and_then(|image| image.to_rgba())
                .and_then(|(width, height, rgba)| RgbaImage::new(width, height, rgba));
        }
        if card.thumbnail.is_none() {
            targets.push((w.hwnd, w.is_minimized));
        }
        card.preview_size = preview_size;
        cards.push(card);
    }
    Some((
        PopoverContent::WindowFan {
            app_id: entry.app_id,
            app_name: entry.title,
            windows: cards,
            locale,
        },
        targets,
    ))
}

/// Spawns a single bounded background worker that captures downscaled (`<= 384x260 px`) thumbnails
/// for up to [`WINDOW_FAN_MAX_CARDS`] windows (preferring the cached Genie preview snapshot for
/// minimized windows) and hydrates `PopoverState` in place only while `req_id` remains current.
pub fn spawn_window_fan_thumbnail_worker(
    req_id: u64,
    targets: Vec<(isize, bool)>,
    runtime: Arc<ShellRuntime>,
) {
    if targets.is_empty() {
        return;
    }
    crate::os_services::thread_pool::submit_mta(move || {
        let genie_client = runtime.genie_client();
        for (hwnd, is_minimized) in targets.into_iter().take(WINDOW_FAN_MAX_CARDS) {
            if runtime.current_fan_request_id() != req_id {
                return;
            }
            let thumb_raw: Option<(u32, u32, Vec<u8>)> = if is_minimized {
                runtime.foreground_preview(hwnd).and_then(|image| image.to_rgba())
                    .or_else(|| ShellRuntime::load_minimized_preview(hwnd, genie_client.as_ref()))
            } else if shell_win32::is_own_app_window(hwnd) {
                crate::os_services::live_window_capture::capture_single_bgra_frame(
                    hwnd,
                    Duration::from_millis(160),
                )
                .and_then(|snap| downscale_bgra_to_rgba_thumbnail(&snap, 384, 260))
                .or_else(|| capture_window_rgba_thumbnail(hwnd, 384, 260))
            } else {
                capture_window_rgba_thumbnail(hwnd, 384, 260).or_else(|| {
                    crate::os_services::live_window_capture::capture_single_bgra_frame(
                        hwnd,
                        Duration::from_millis(120),
                    )
                    .and_then(|snap| downscale_bgra_to_rgba_thumbnail(&snap, 384, 260))
                })
            };
            if runtime.current_fan_request_id() != req_id {
                return;
            }
            if let Some((w, h, rgba)) = thumb_raw
                && let Some(img) = RgbaImage::new(w, h, rgba)
            {
                runtime.remember_window_preview(hwnd, w, h, img.rgba.clone());
                let rt_check = Arc::clone(&runtime);
                runtime.windows.popover_handle.update_if(move |state, _| {
                    if rt_check.current_fan_request_id() != req_id {
                        return false;
                    }
                    state.update_window_fan_thumbnail(hwnd, img)
                });
            }
        }
    });
}


/// Opens the non-activating hover-dwell [`PopoverContent::WindowFan`] flyout above a running
/// Dock icon on `monitor_ctx`. Returns `true` if the flyout was shown, or `false` if suppressed
/// (non-fan popover already open, no windows, or virtual `rune:apps` icon).
#[allow(dead_code)]
pub fn open_window_fan_on_monitor(
    app_id: &str,
    anchor_x_dip: f32,
    monitor_ctx: PopoverMonitorContext,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) -> bool {
    if !runtime.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner()).settings().preferences.preview { return false; }
    let locale = runtime.locale();
    let Some((content, targets)) = build_window_fan_content(app_id, locale, runtime) else {
        return false;
    };
    let anchor = monitor_ctx.dock_anchor(anchor_x_dip);
    let Ok(mut ctrl) = popovers.lock() else {
        return false;
    };
    if ctrl.is_non_fan_popover_open() {
        return false;
    }
    let req_id = runtime.next_fan_request_id();
    let animate = ctrl.active_source.is_none();
    ctrl.show_content_on_monitor(
        ActivePopoverSource::DockWindowFan(app_id.to_string()),
        anchor,
        Some(monitor_ctx),
        content,
        animate,
        true,
        runtime,
        popovers,
    );
    drop(ctrl);
    spawn_window_fan_thumbnail_worker(req_id, targets, Arc::clone(runtime));
    true
}

/// Safely wakes a close-to-tray / background-resident application via `app_activator` (preferring
/// tray activation before `ShowWindowAsync` so Qt/WeChat apps never freeze on a stale frame).
pub fn wake_background_resident_app_by_id(app_id: &str, runtime: &Arc<ShellRuntime>) {
    let Some(entry) = runtime.find_dock_entry_by_app_id(app_id) else {
        return;
    };
    let _ = runtime.advance_focus_intent_gen();
    let target = crate::os_services::AppTargetSpec {
        app_id: entry.app_id.clone(),
        title: entry.title.clone(),
        exe_path: entry.exe_path.clone(),
        launch_path: entry.launch_path.clone(),
        ..Default::default()
    };
    crate::os_services::activate_or_launch_from_runtime(
        "WindowFan-Background",
        Arc::clone(runtime),
        target,
        false,
        None,
    );
}

/// Executes selection of a [`WindowFanCard`] (`hwnd`, `is_minimized`): wakes background-resident
/// close-to-tray apps via `app_activator`, restores minimized windows via the Genie actor (falling
/// back to `restore_or_reopen_hwnd`), or raises visible windows via `focus_specific_hwnd`.
pub fn handle_window_fan_select_action(hwnd: isize, is_minimized: bool, runtime: &Arc<ShellRuntime>) {
    if let Some(bg_app_id) = runtime.take_window_fan_bg_app_id(hwnd) {
        wake_background_resident_app_by_id(&bg_app_id, runtime);
        return;
    }
    if hwnd == 0 || !unsafe { IsWindow(Some(HWND(hwnd as *mut _))) }.as_bool() {
        return;
    }
    let raw_hwnd = HWND(hwnd as *mut _);
    #[cfg(feature = "feat-stage-manager")]
    if let Some(sm) = runtime.stage_manager_handle().filter(|sm| {
        sm.is_enabled()
            && (sm.is_enabled_and_manages(hwnd)
                || sm.is_enabled_and_hides_from_dock_minimized(hwnd))
    }) {
        let (monitor, app_key) = sm.tracked_hwnd_location(hwnd).unwrap_or_else(|| {
            (
                crate::features::stage_manager_bridge::query_monitor_device_name(raw_hwnd),
                crate::features::stage_manager_bridge::resolve_window_app_key(raw_hwnd),
            )
        });
        if !monitor.is_empty() && !app_key.is_empty() {
            sm.on_dock_app_click(&monitor, &app_key, false);
            return;
        }
    }
    if !unsafe { IsWindowVisible(raw_hwnd) }.as_bool() && !is_hwnd_app_hidden(hwnd) {
        // Window was hidden by the app itself (close-to-tray `SW_HIDE`): wake via `app_activator`
        // if we can resolve its Dock entry, preventing Qt/WeChat `ShowWindowAsync` freezes.
        let matched_app = runtime
            .dock_entries
            .read()
            .ok()
            .and_then(|entries| {
                entries
                    .iter()
                    .find(|e| !e.app_id.starts_with("rune:") && e.hwnds.contains(&hwnd))
                    .map(|e| e.app_id.clone())
            });
        if let Some(app_id) = matched_app {
            wake_background_resident_app_by_id(&app_id, runtime);
            return;
        }
    }
    let actually_minimized = is_minimized || unsafe { IsIconic(raw_hwnd) }.as_bool();
    let relaunch_path = runtime.relaunch_path_for_app(None, hwnd);
    let animations_disabled = runtime.are_window_animations_disabled();
    if actually_minimized && !animations_disabled && let Some(client) = runtime.genie_client() {
        let icon_rect = runtime.dock_slot_screen_rect_px(None, hwnd);
        let dock_hwnd = runtime.dock_hwnd();
        let duration_ms = runtime
            .current_motion_config()
            .measured
            .unminimize_genie_ms;
        client.restore(
            hwnd,
            relaunch_path,
            icon_rect,
            dock_hwnd,
            duration_ms,
            false,
        );
        return;
    }
    thread::spawn(move || {
        if actually_minimized {
            let _suppress = animations_disabled.then(MinAnimateSuppressor::suppress);
            if let Err(err) = restore_or_reopen_hwnd(hwnd, relaunch_path.as_deref()) {
                eprintln!("[shell-app] WindowFan restore_or_reopen_hwnd failed: {err}");
            }
        } else if let Err(err) = focus_specific_hwnd(hwnd) {
            eprintln!("[shell-app] WindowFan focus_specific_hwnd failed: {err}");
        }
    });
}

/// Restores (if minimized) and opens `hwnd` maximized in the foreground when the user clicks the
/// top-right Maximize button on a Dock Window Fan thumbnail card.
pub fn handle_window_fan_maximize_action(
    hwnd: isize,
    is_minimized: bool,
    runtime: &Arc<ShellRuntime>,
) {
    if let Some(bg_app_id) = runtime.take_window_fan_bg_app_id(hwnd) {
        wake_background_resident_app_by_id(&bg_app_id, runtime);
        return;
    }
    if hwnd == 0 || !unsafe { IsWindow(Some(HWND(hwnd as *mut _))) }.as_bool() {
        return;
    }
    let raw_hwnd = HWND(hwnd as *mut _);
    if !unsafe { IsWindowVisible(raw_hwnd) }.as_bool() && !is_hwnd_app_hidden(hwnd) {
        let matched_app = runtime
            .dock_entries
            .read()
            .ok()
            .and_then(|entries| {
                entries
                    .iter()
                    .find(|e| !e.app_id.starts_with("rune:") && e.hwnds.contains(&hwnd))
                    .map(|e| e.app_id.clone())
            });
        if let Some(app_id) = matched_app {
            wake_background_resident_app_by_id(&app_id, runtime);
            return;
        }
    }
    let _ = runtime.advance_focus_intent_gen();
    let actually_minimized = is_minimized || unsafe { IsIconic(raw_hwnd) }.as_bool();
    let already_zoomed = !actually_minimized && unsafe { IsZoomed(raw_hwnd) }.as_bool();
    let animations_disabled = runtime.are_window_animations_disabled();
    let rt = Arc::clone(runtime);
    thread::spawn(move || {
        allow_set_foreground_window_any();
        let target = HWND(hwnd as *mut _);
        if !already_zoomed {
            let _suppress = (actually_minimized && animations_disabled)
                .then(MinAnimateSuppressor::suppress);
            let shown = unsafe { ShowWindowAsync(target, SW_SHOWMAXIMIZED) }.as_bool();
            if !shown {
                let _ = unsafe {
                    PostMessageW(
                        Some(target),
                        WM_SYSCOMMAND,
                        WPARAM(SC_MAXIMIZE as usize),
                        LPARAM(0),
                    )
                };
            }
        }
        if let Err(err) = focus_specific_hwnd(hwnd) {
            eprintln!("[shell-app] WindowFan maximize focus_specific_hwnd failed: {err}");
        }
        rt.mark_window_event_dirty();
    });
}

/// Politely closes `hwnd` when the user clicks the top-right Close button on a Dock Window Fan
/// thumbnail card.
pub fn handle_window_fan_close_action(hwnd: isize, runtime: &Arc<ShellRuntime>) {
    shell_win32::window_preview::show_window_preview(runtime.popover_hwnd(), None);
    let _ = runtime.take_window_fan_bg_app_id(hwnd);
    if hwnd == 0 || !unsafe { IsWindow(Some(HWND(hwnd as *mut _))) }.as_bool() {
        return;
    }
    let rt = Arc::clone(runtime);
    thread::spawn(move || {
        if let Err(err) = close_window(hwnd) {
            eprintln!("[shell-app] WindowFan close_window failed: {err}");
        }
        rt.mark_window_event_dirty();
    });
}

