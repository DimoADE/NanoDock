//! Control Center audio/media, brightness, NanoShot, Stage Manager, and system toggle dispatch.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use shell_ui::{ControlCenterState, PopoverAction, PopoverContent};
use shell_win32::set_desktop_icons_visible;

use crate::spotlight::SpotlightController;
use crate::state::{ShellRuntime, ShotTriggerAction};

use super::super::control_center::{apply_locale_everywhere, build_control_center_state};
use super::super::controller::PopoverController;
use super::super::notification_center::build_notification_center_state;

fn should_use_nanoshot_from_control_center(runtime: &ShellRuntime) -> bool {
    let store = runtime
        .stores
        .settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let shot = &store.settings().preferences.shot;
    shot.enabled && shot.control_center_uses_nanoshot
}

fn run_legacy_fullscreen_capture() {
    crate::os_services::thread_pool::submit_mta(|| {
        // Wait for the popover's close fade before asking Windows to capture the desktop.
        std::thread::sleep(std::time::Duration::from_millis(200));
        if let Err(err) = shell_win32::controls::capture_full_screen() {
            eprintln!("[shell-app] screenshot failed: {err}");
        }
    });
}

fn push_control_center_if_changed(runtime: &ShellRuntime, next_cc: ControlCenterState) {
    runtime.windows.popover_handle.update_if(move |state, _| match &state.content {
        PopoverContent::ControlCenter(cur) if *cur != next_cc => {
            state.update_control_center(next_cc);
            true
        }
        _ => false,
    });
}

fn mutate_stage_manager(
    runtime: &Arc<ShellRuntime>,
    mutate: impl FnOnce(&mut shell_ui::StageManagerConfig),
) {
    if let Some(sm) = runtime.stage_manager_handle() {
        let mut cfg = sm.current_config();
        mutate(&mut cfg);
        sm.update_config(cfg);
    }
    let next_cc = build_control_center_state(runtime);
    push_control_center_if_changed(runtime, next_cc);
    runtime.refresh_settings_window();
}

fn toggle_desktop_icons(runtime: &Arc<ShellRuntime>) {
    let current = runtime.desktop_icons_visible.load(Ordering::Acquire);
    let target = !current;
    runtime.desktop_icons_visible.store(target, Ordering::Release);
    let optimistic_cc = build_control_center_state(runtime);
    push_control_center_if_changed(runtime, optimistic_cc);
    let rt = Arc::clone(runtime);
    crate::os_services::thread_pool::submit_mta(move || match set_desktop_icons_visible(target) {
        Ok(now_visible) => {
            rt.persist_desktop_icons_visible_toggle(now_visible);
            let next_cc = build_control_center_state(&rt);
            push_control_center_if_changed(&rt, next_cc);
        }
        Err(err) => {
            eprintln!("[shell-app] set_desktop_icons_visible failed: {err}");
            rt.desktop_icons_visible.store(current, Ordering::Release);
            let revert_cc = build_control_center_state(&rt);
            push_control_center_if_changed(&rt, revert_cc);
        }
    });
}

fn toggle_do_not_disturb(runtime: &Arc<ShellRuntime>) {
    let _ = runtime.toggle_do_not_disturb();
    let next_cc = build_control_center_state(runtime);
    let next_nc = build_notification_center_state(runtime);
    runtime.windows.popover_handle.update_if(move |state, _| match &state.content {
        PopoverContent::ControlCenter(cur) if *cur != next_cc => {
            state.update_control_center(next_cc);
            true
        }
        PopoverContent::NotificationCenter(cur)
            if cur.do_not_disturb != next_nc.do_not_disturb
                || cur.items != next_nc.items
                || cur.locale != next_nc.locale
                || (!next_nc.collapsed_groups.is_empty()
                    && cur.collapsed_groups != next_nc.collapsed_groups) =>
        {
            state.update_notification_center(next_nc);
            true
        }
        _ => false,
    });
}

pub(super) fn handle_audio_media_action(
    action: PopoverAction,
    runtime: &Arc<ShellRuntime>,
) -> Result<(), PopoverAction> {
    match action {
        PopoverAction::SetVolume(vol) => {
            let scalar = (vol.min(100) as f32) / 100.0;
            runtime.apply_user_volume_input(scalar, true);
        }
        PopoverAction::SetBrightness(pct) => runtime.apply_user_brightness_input(pct),
        PopoverAction::ToggleMute => {
            let _ = runtime.apply_user_mute_toggle();
        }
        PopoverAction::ToggleSoundOutputs => {
            if !runtime.is_headless
                && let Some(hub) = runtime.os_services_hub()
            {
                hub.refresh_audio_outputs_async();
            }
        }
        PopoverAction::SelectAudioOutput(device_id) => {
            runtime.select_audio_output_device(device_id);
        }
        PopoverAction::MediaPrev => runtime.media_skip_previous(),
        PopoverAction::MediaPlayPause => runtime.media_toggle_play_pause(),
        PopoverAction::MediaNext => runtime.media_skip_next(),
        other => return Err(other),
    }
    Ok(())
}

pub(super) fn handle_nanoshot_and_stage_action(
    action: PopoverAction,
    runtime: &Arc<ShellRuntime>,
) -> Result<(), PopoverAction> {
    match action {
        PopoverAction::ShotRegion | PopoverAction::FullscreenCapture => {
            if should_use_nanoshot_from_control_center(runtime) {
                runtime.trigger_shot_action(ShotTriggerAction::Capture);
            } else if !runtime.is_headless {
                run_legacy_fullscreen_capture();
            }
        }
        PopoverAction::ShotPinClipboard => {
            runtime.trigger_shot_action(ShotTriggerAction::PinClipboard);
        }
        PopoverAction::ShotTogglePins => {
            runtime.trigger_shot_action(ShotTriggerAction::TogglePinsVisibility);
        }
        PopoverAction::ShotOpenHistory => {
            runtime.trigger_shot_action(ShotTriggerAction::OpenHistory);
        }
        PopoverAction::ShotOpenSettings => runtime.open_settings_page(21),
        PopoverAction::ToggleStageManager => mutate_stage_manager(runtime, |c| c.enabled = !c.enabled),
        PopoverAction::ToggleStageSidebar => {
            mutate_stage_manager(runtime, |c| c.show_recent_apps_sidebar = !c.show_recent_apps_sidebar);
        }
        PopoverAction::ToggleStageWallpaperReveal => {
            mutate_stage_manager(runtime, |c| {
                c.click_wallpaper_to_reveal_desktop = !c.click_wallpaper_to_reveal_desktop;
            });
        }
        PopoverAction::ToggleStageGroupSameApp => {
            mutate_stage_manager(runtime, |c| {
                c.group_same_app_windows_together = !c.group_same_app_windows_together;
            });
        }
        PopoverAction::ToggleStageForceLeftAll => {
            mutate_stage_manager(runtime, |c| {
                c.force_left_on_all_monitors = !c.force_left_on_all_monitors;
            });
        }
        PopoverAction::SetStageAnimMode(mode) => {
            mutate_stage_manager(runtime, |c| c.anim_mode = mode);
        }
        PopoverAction::SetStageSpringPreset(preset) => {
            mutate_stage_manager(runtime, |c| c.spring_preset = preset);
        }
        other => return Err(other),
    }
    Ok(())
}

pub(super) fn handle_system_toggle_action(
    action: PopoverAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) -> Result<(), PopoverAction> {
    match action {
        PopoverAction::ToggleTheme => {
            if !runtime.is_headless {
                let rt = Arc::clone(runtime);
                crate::os_services::thread_pool::submit_mta(move || {
                    if let Err(err) = shell_win32::controls::toggle_system_theme() {
                        eprintln!("[shell-app] theme switch failed: {err}");
                    }
                    rt.refresh_personalize_from_os();
                    rt.refresh_settings_window();
                });
            }
        }
        PopoverAction::OpenSystemSettings => {
            if !runtime.is_headless {
                crate::os_services::thread_pool::submit_mta(|| {
                    if let Err(err) = shell_win32::open_system_settings() {
                        eprintln!("[shell-app] Windows settings failed: {err}");
                    }
                });
            }
        }
        PopoverAction::ToggleAutoHide => {
            let _ = runtime.toggle_dock_auto_hide();
            let next_cc = build_control_center_state(runtime);
            push_control_center_if_changed(runtime, next_cc);
        }
        PopoverAction::ToggleDesktopIcons => toggle_desktop_icons(runtime),
        PopoverAction::SetLocale(next_locale) => {
            if runtime.locale() != next_locale {
                apply_locale_everywhere(next_locale, runtime, popovers, spotlight);
            }
        }
        PopoverAction::ToggleReduceMotion => {
            let _ = runtime.toggle_reduce_motion_override();
            let next_cc = build_control_center_state(runtime);
            push_control_center_if_changed(runtime, next_cc);
        }
        PopoverAction::ToggleDoNotDisturb => toggle_do_not_disturb(runtime),
        PopoverAction::ToggleNightLight => runtime.toggle_night_light(),
        PopoverAction::ToggleEnergySaver => runtime.toggle_energy_saver(),
        other => return Err(other),
    }
    Ok(())
}
