//! Lightweight background 1 Hz clock, deferred tooltip release, and on-demand Control
//! Center telemetry poller.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use shell_ui::UiLocale;
use shell_win32::{ComGuard, get_system_status_for_locale};

use crate::os_services::memory_trim::{
    IdleWorkingSetTrimPolicy, collect_mimalloc_heap, trim_idle_working_set,
};

use crate::popovers::PopoverController;
use crate::state::{ShellRuntime, ui_to_system_locale};
use crate::watchdog::{UiStage, enter_ui_stage};

use super::super::bootstrap::{apply_system_status_live, push_control_center_update_if_open};

pub(crate) fn spawn_status_and_media_poller(
    stop_flag: Arc<AtomicBool>,
    runtime: Arc<ShellRuntime>,
    popovers: Arc<Mutex<PopoverController>>,
    toast: Option<Arc<Mutex<crate::popovers::ToastBannerController>>>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("shell-app-status-ticker".into())
        .spawn(move || {
            let _com = ComGuard::init_mta();
            // Enforce `hide_desktop` (or sync OS visibility) immediately off Frame 0.
            runtime.enforce_desktop_icons_preference();

            let mut last_clock_sig: Option<(UiLocale, String)> = None;
            let mut tick_count: u64 = 0;
            let mut desktop_stamps = Vec::new();
            let mut devices = super::device_alerts::ConnectionAlerts::default();
            let mut working_set_trimmer = IdleWorkingSetTrimPolicy::new();
            #[cfg(feature = "feat-widgets")]
            let mut widgets_active = false;
            let mut last_oled_minute_bucket: Option<u64> = None;
            while !stop_flag.load(Ordering::Acquire) {
                if tick_count == 1 {
                    runtime.refresh_brightness_only();
                } else if tick_count == 2 {
                    runtime.warm_about_pc_cache();
                }
                if tick_count <= 10
                    || (tick_count.is_multiple_of(5) && runtime.should_hide_desktop_icons())
                {
                    runtime.enforce_desktop_icons_preference();
                }
                if tick_count.is_multiple_of(5) {
                    sync_desktop_apps(&runtime, &mut desktop_stamps);
                    let _ = runtime.refresh_installed_apps_if_changed(false);
                }
                devices.update(&runtime, &popovers, toast.as_ref());
                let locale = runtime.locale();
                let cc_open = runtime.is_control_center_open();
                let _media_woken = runtime.take_media_refresh_requested();

                poll_deferred_tooltip_release(&runtime, &popovers);
                let _ = runtime.drain_app_commands(64);
                runtime.refresh_dock_progress(false);
                sync_status_clock_tick(&runtime, locale, &mut last_clock_sig);

                // On-demand lightweight CPU / Memory telemetry strictly while Control Center is
                // open (brightness is probed asynchronously per triggering `HMONITOR` on open so
                // external DDC/CI I2C buses are never hammered at 1 Hz).
                if cc_open {
                    poll_control_center_telemetry(&runtime, &popovers, locale);
                }
                if runtime.is_battery_popover_open() {
                    crate::popovers::kickoff_battery_popover_refresh(&runtime, &popovers);
                }

                let widget_summary = runtime.widget_summary_snapshot();
                let desktop_visible = widget_summary.show_desktop_widgets
                    && widget_summary.has_visible_desktop_widgets;
                let island_prefs = runtime.island_preferences();
                let island_has_plugins = island_prefs.enabled
                    && (!island_prefs.mounted_plugins.is_empty()
                        || !island_prefs.detached_plugins.is_empty());
                let minute_bucket = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() / 60)
                    .unwrap_or(0);
                if last_oled_minute_bucket != Some(minute_bucket) {
                    let had_prev = last_oled_minute_bucket.is_some();
                    last_oled_minute_bucket = Some(minute_bucket);
                    if had_prev && island_prefs.enabled && island_prefs.oled_pixel_shift {
                        runtime.notify_island_oled_shift_tick();
                    }
                }
                let active = desktop_visible
                    || (runtime.is_notification_center_open()
                        && !widget_summary.accessory_items.is_empty())
                    || island_has_plugins;
                // Give the controller a final tick to unmount workers when cards disappear.
                #[cfg(feature = "feat-widgets")]
                {
                    if (active || widgets_active)
                        && let Some(host) = crate::features::widgets_bridge::active_widgets_handle()
                    {
                        host.push_telemetry_from_background();
                    }
                    widgets_active = active;
                }
                #[cfg(not(feature = "feat-widgets"))]
                let _ = active;
                #[cfg(feature = "feat-widgets")]
                if desktop_visible {
                    for (_key, wake, _) in runtime.desktop_widgets_surfaces_snapshot() {
                        let dw_hwnd = wake.hwnd();
                        if dw_hwnd != 0
                            && wake.is_expected_visible()
                            && shell_compositor::is_desktop_widgets_zorder_misplaced(dw_hwnd)
                        {
                            let _ = shell_compositor::post_desktop_widgets_zorder_sync(dw_hwnd);
                        }
                    }
                }

                // Action Center toasts & Dock unread badges are event-driven via `WpnEvent`
                // (0 Hz idle polling; no periodic `wpndatabase.db` polling loop).

                // Trim excess Apps Launcher tile icons, evict closed Spotlight icons, and release
                // lingering Apps Launcher GPU surfaces once closed & idle for >= 60s.
                if runtime.poll_due_apps_launcher_icon_trim().is_some() {
                    collect_mimalloc_heap(false);
                }

                // Periodically release Stage Manager's standalone offscreen `wgpu::Device` once
                // idle for >= 30s (cold background timer only; never on hot close/hide paths).
                #[cfg(feature = "feat-stage-manager")]
                if tick_count > 0
                    && tick_count.is_multiple_of(30)
                    && feat_stage_manager::release_idle_preview_device()
                {
                    collect_mimalloc_heap(false);
                }

                // Guarded low-frequency working-set trim (once ~15s after startup settles, and at
                // most once after all overlays stay continuously closed for >= 60s with a >= 120s
                // cooldown; never while overlays, drag, or fullscreen transitions are active).
                let any_overlay_open = has_any_overlay_open(&runtime);
                let interaction_active = runtime.is_dock_drag_active()
                    || runtime.fullscreen_active.load(Ordering::Acquire);
                if working_set_trimmer.should_trim_on_tick(
                    tick_count,
                    any_overlay_open,
                    interaction_active,
                ) {
                    #[cfg(feature = "feat-stage-manager")]
                    let _ = feat_stage_manager::release_idle_preview_device();
                    let _ = runtime.evict_idle_spotlight_icons_if_closed();
                    let _ = trim_idle_working_set();
                }

                tick_count = tick_count.wrapping_add(1);
                runtime.wait_status_tick(Duration::from_millis(1000));
            }
        })
        .expect("spawn shell-app-status-ticker")
}

fn poll_deferred_tooltip_release(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if runtime.take_due_tooltip_release()
        && runtime
            .tooltip_release_ui_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        let rt_tip = Arc::clone(runtime);
        let pop_tip = Arc::clone(popovers);
        runtime.windows.popover_handle.update_if(move |_, _| {
            let _stage = enter_ui_stage(UiStage::WindowLifecycle);
            rt_tip
                .tooltip_release_ui_pending
                .store(false, Ordering::Release);
            if let Ok(mut p) = pop_tip.try_lock() {
                p.poll_deferred_release(&rt_tip);
            }
            false
        });
    }
}

fn sync_status_clock_tick(
    runtime: &Arc<ShellRuntime>,
    locale: UiLocale,
    last_clock_sig: &mut Option<(UiLocale, String)>,
) {
    // Lightweight local clock tick (`GetLocalTime`, < 0.05 ms; zero hardware audio,
    // battery, Wi-Fi, Bluetooth, or GSMTC polling — all driven by `OsServicesHub`).
    let formatted_datetime = shell_win32::format_preferences_clock_text(
        &runtime.settings_arc().preferences,
        ui_to_system_locale(locale),
    );
    let clock_dirty = last_clock_sig
        .as_ref()
        .is_none_or(|(prev_loc, prev_dt)| *prev_loc != locale || *prev_dt != formatted_datetime);
    if !clock_dirty {
        return;
    }
    {
        let mut guard = runtime
            .telemetry.last_system_status
            .write()
            .unwrap_or_else(|e| e.into_inner());
        guard.formatted_datetime.clone_from(&formatted_datetime);
    }
    if runtime
        .status_ui_pending
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        *last_clock_sig = Some((locale, formatted_datetime));
        let active_locale = runtime.locale();
        let latest = Arc::new(
            runtime
                .telemetry.last_system_status
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        );
        let rt_primary = Arc::clone(runtime);
        let latest_primary = Arc::clone(&latest);
        runtime.windows.menubar_handle.update_if(move |state, tx| {
            let _stage = enter_ui_stage(UiStage::StatusApply);
            rt_primary.status_ui_pending.store(false, Ordering::Release);
            apply_system_status_live(state, &latest_primary, active_locale, tx)
        });
        for (_, handle, wake, _) in runtime.snapshot_secondary_menubar_handles() {
            let latest_sec = Arc::clone(&latest);
            handle.update_if(move |state, tx| {
                let _stage = enter_ui_stage(UiStage::StatusApply);
                apply_system_status_live(state, &latest_sec, active_locale, tx)
            });
            wake();
        }
        runtime.wake_all_menubar_surfaces();
    }
}

fn poll_control_center_telemetry(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    locale: UiLocale,
) {
    if !runtime.settings_arc().preferences.hardware {
        return;
    }
    let telemetry = get_system_status_for_locale(ui_to_system_locale(locale));
    {
        let mut guard = runtime
            .telemetry.last_system_status
            .write()
            .unwrap_or_else(|e| e.into_inner());
        guard.memory_load_percent = telemetry.memory_load_percent;
        guard.memory_used_mb = telemetry.memory_used_mb;
        guard.memory_total_mb = telemetry.memory_total_mb;
        guard.cpu_usage_percent = telemetry.cpu_usage_percent;
    }
    push_control_center_update_if_open(runtime, popovers);
}

fn sync_desktop_apps(runtime: &ShellRuntime, previous: &mut Vec<Option<std::time::SystemTime>>) {
    let uses_desktop = runtime.settings_arc().preferences.dock_source == 1;
    if !uses_desktop {
        previous.clear();
        return;
    }
    let current: Vec<_> = shell_win32::SpotlightIndexer::default_scan_roots()
        .into_iter()
        .filter(|root| root.is_desktop)
        .map(|root| root.path.metadata().and_then(|m| m.modified()).ok())
        .collect();
    if *previous != current {
        use shell_ui::settings_window::{Change, Label};
        if previous.is_empty()
            || runtime
                .change_preference(Change::Command(Label::ImportDesktop))
                .is_ok()
        {
            *previous = current;
        }
    }
}

fn has_any_overlay_open(runtime: &ShellRuntime) -> bool {
    runtime.is_popover_open()
        || runtime.is_control_center_open()
        || runtime.is_network_menu_open()
        || runtime.is_notification_center_open()
        || runtime.is_battery_popover_open()
        || runtime.is_window_fan_open()
        || runtime.menubar_popover_open.load(Ordering::Acquire)
        || runtime.is_apps_launcher_open()
        || runtime.spotlight_hwnd() != 0
        || !runtime.windows.settings_windows.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
        || crate::features::sysmon_bridge::has_open_monitor_windows()
        || std::sync::OnceLock::get(&runtime.windows.widget_gallery).is_some_and(|w| w.is_visible())
        || std::sync::OnceLock::get(&runtime.windows.widget_settings).is_some_and(|w| w.is_visible())
        || std::sync::OnceLock::get(&runtime.windows.add_apps_dialog).is_some_and(|w| w.is_visible())
        || std::sync::OnceLock::get(&runtime.windows.onboarding_window).is_some_and(|w| w.is_visible())
        || std::sync::OnceLock::get(&runtime.windows.update_prompt_window).is_some_and(|w| w.is_visible())
}
