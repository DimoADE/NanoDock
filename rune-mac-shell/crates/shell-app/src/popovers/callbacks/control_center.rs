//! Control Center audio/media, brightness, and system toggle callback wiring.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use shell_ui::{ControlCenterState, PopoverCallbacks, PopoverContent, UiLocale};
use shell_win32::set_desktop_icons_visible;

use crate::spotlight::SpotlightController;
use crate::state::{ShellRuntime, ShotTriggerAction};

use super::super::control_center::{apply_locale_everywhere, build_control_center_state};
use super::super::controller::PopoverController;
use super::super::notification_center::build_notification_center_state;

fn should_use_nanoshot_from_control_center(runtime: &ShellRuntime) -> bool {
    let store = runtime
        .stores.settings_store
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

pub(super) fn wire_audio_media_callbacks(
    callbacks: &mut PopoverCallbacks,
    runtime: &Arc<ShellRuntime>,
) {
    // Control Center volume slider (routes non-blocking through persistent `AUDIO_ACTOR` + 300ms override)
    let rt_vol = Arc::clone(runtime);
    callbacks.on_volume_change = Some(Arc::new(move |vol: u8| {
        let scalar = (vol.min(100) as f32) / 100.0;
        rt_vol.apply_user_volume_input(scalar, true);
    }));

    // Control Center Display brightness slider (routes non-blocking via `\\.\LCD` IOCTL actor)
    let rt_bright = Arc::clone(runtime);
    callbacks.on_brightness_change = Some(Arc::new(move |pct: u8| {
        rt_bright.apply_user_brightness_input(pct);
    }));

    // Control Center mute toggle (non-blocking `AUDIO_ACTOR` + 300ms override)
    let rt_mute = Arc::clone(runtime);
    callbacks.on_toggle_mute = Some(Arc::new(move || {
        let _ = rt_mute.apply_user_mute_toggle();
    }));

    // Control Center Sound output device floating sheet refresh + `IPolicyConfig` select
    let rt_out_tog = Arc::clone(runtime);
    callbacks.on_toggle_sound_outputs = Some(Arc::new(move || {
        if !rt_out_tog.is_headless
            && let Some(hub) = rt_out_tog.os_services_hub()
        {
            hub.refresh_audio_outputs_async();
        }
    }));

    let rt_out_sel = Arc::clone(runtime);
    callbacks.on_select_audio_output = Some(Arc::new(move |device_id: &str| {
        rt_out_sel.select_audio_output_device(device_id.to_string());
    }));

    // Control Center WinRT GSMTC media buttons (event-driven via `OsServicesHub`, 0 polling)
    let rt_prev = Arc::clone(runtime);
    callbacks.on_media_prev = Some(Arc::new(move || rt_prev.media_skip_previous()));

    let rt_pp = Arc::clone(runtime);
    callbacks.on_media_play_pause = Some(Arc::new(move || rt_pp.media_toggle_play_pause()));

    let rt_next = Arc::clone(runtime);
    callbacks.on_media_next = Some(Arc::new(move || rt_next.media_skip_next()));
}

fn wire_theme_and_settings_callbacks(
    callbacks: &mut PopoverCallbacks,
    runtime: &Arc<ShellRuntime>,
) {
    if runtime.is_headless {
        return;
    }
    let theme_runtime = Arc::clone(runtime);
    callbacks.on_toggle_theme = Some(Arc::new(move || {
        let rt = Arc::clone(&theme_runtime);
        crate::os_services::thread_pool::submit_mta(move || {
            if let Err(err) = shell_win32::controls::toggle_system_theme() {
                eprintln!("[shell-app] theme switch failed: {err}");
            }
            rt.refresh_personalize_from_os();
            rt.refresh_settings_window();
        });
    }));
    callbacks.on_open_system_settings = Some(Arc::new(|| {
        crate::os_services::thread_pool::submit_mta(|| {
            if let Err(err) = shell_win32::open_system_settings() {
                eprintln!("[shell-app] Windows settings failed: {err}");
            }
        });
    }));
}

fn wire_nanoshot_callbacks(callbacks: &mut PopoverCallbacks, runtime: &Arc<ShellRuntime>) {
    // Control Center NanoShot single-entry capture & RustPin pin/history callbacks.
    let rt_shot_region = Arc::clone(runtime);
    callbacks.on_shot_region = Some(Arc::new(move || {
        if should_use_nanoshot_from_control_center(&rt_shot_region) {
            rt_shot_region.trigger_shot_action(ShotTriggerAction::Capture);
        } else if !rt_shot_region.is_headless {
            run_legacy_fullscreen_capture();
        }
    }));

    let rt_shot_full = Arc::clone(runtime);
    callbacks.on_fullscreen_capture = Some(Arc::new(move || {
        if should_use_nanoshot_from_control_center(&rt_shot_full) {
            rt_shot_full.trigger_shot_action(ShotTriggerAction::Capture);
        } else if !rt_shot_full.is_headless {
            run_legacy_fullscreen_capture();
        }
    }));

    let rt_shot_pin_clip = Arc::clone(runtime);
    callbacks.on_shot_pin_clipboard = Some(Arc::new(move || {
        rt_shot_pin_clip.trigger_shot_action(ShotTriggerAction::PinClipboard);
    }));

    let rt_shot_toggle_pins = Arc::clone(runtime);
    callbacks.on_shot_toggle_pins = Some(Arc::new(move || {
        rt_shot_toggle_pins.trigger_shot_action(ShotTriggerAction::TogglePinsVisibility);
    }));

    let rt_shot_history = Arc::clone(runtime);
    callbacks.on_shot_open_history = Some(Arc::new(move || {
        rt_shot_history.trigger_shot_action(ShotTriggerAction::OpenHistory);
    }));

    let rt_shot_settings = Arc::clone(runtime);
    callbacks.on_shot_open_settings = Some(Arc::new(move || {
        rt_shot_settings.open_settings_page(21);
    }));
}

fn wire_stage_manager_callbacks(callbacks: &mut PopoverCallbacks, runtime: &Arc<ShellRuntime>) {
    // Control Center Stage Manager Bento tile & option sheet toggles (`0 ms` optimistic update).
    let make_sm_toggle =
        |mutate: fn(&mut shell_ui::StageManagerConfig)| -> Arc<dyn Fn() + Send + Sync> {
            let rt_sm = Arc::clone(runtime);
            Arc::new(move || {
                if let Some(sm) = rt_sm.stage_manager_handle() {
                    let mut cfg = sm.current_config();
                    mutate(&mut cfg);
                    sm.update_config(cfg);
                }
                let next_cc = build_control_center_state(&rt_sm);
                push_control_center_if_changed(&rt_sm, next_cc);
            })
        };
    callbacks.on_toggle_stage_manager = Some(make_sm_toggle(|c| c.enabled = !c.enabled));
    callbacks.on_toggle_stage_sidebar = Some(make_sm_toggle(|c| {
        c.show_recent_apps_sidebar = !c.show_recent_apps_sidebar;
    }));
    callbacks.on_toggle_stage_wallpaper_reveal = Some(make_sm_toggle(|c| {
        c.click_wallpaper_to_reveal_desktop = !c.click_wallpaper_to_reveal_desktop;
    }));
    callbacks.on_toggle_stage_group_same_app = Some(make_sm_toggle(|c| {
        c.group_same_app_windows_together = !c.group_same_app_windows_together;
    }));
    callbacks.on_toggle_stage_force_left_all = Some(make_sm_toggle(|c| {
        c.force_left_on_all_monitors = !c.force_left_on_all_monitors;
    }));

    let rt_sm_anim = Arc::clone(runtime);
    callbacks.on_set_stage_anim_mode = Some(Arc::new(move |mode| {
        if let Some(sm) = rt_sm_anim.stage_manager_handle() {
            let mut cfg = sm.current_config();
            cfg.anim_mode = mode;
            sm.update_config(cfg);
        }
        let next_cc = build_control_center_state(&rt_sm_anim);
        push_control_center_if_changed(&rt_sm_anim, next_cc);
    }));

    let rt_sm_spring = Arc::clone(runtime);
    callbacks.on_set_stage_spring_preset = Some(Arc::new(move |preset| {
        if let Some(sm) = rt_sm_spring.stage_manager_handle() {
            let mut cfg = sm.current_config();
            cfg.spring_preset = preset;
            sm.update_config(cfg);
        }
        let next_cc = build_control_center_state(&rt_sm_spring);
        push_control_center_if_changed(&rt_sm_spring, next_cc);
    }));
}

pub(super) fn wire_system_toggle_callbacks(
    callbacks: &mut PopoverCallbacks,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    wire_theme_and_settings_callbacks(callbacks, runtime);
    wire_nanoshot_callbacks(callbacks, runtime);

    // Control Center Dock Auto-Hide toggle (persisted to settings.json)
    let rt_auto = Arc::clone(runtime);
    callbacks.on_toggle_autohide = Some(Arc::new(move || {
        let _ = rt_auto.toggle_dock_auto_hide();
        let next_cc = build_control_center_state(&rt_auto);
        push_control_center_if_changed(&rt_auto, next_cc);
    }));

    // Control Center Desktop Icons toggle (`0ms` optimistic UI + MTA reconciliation)
    let rt_desk = Arc::clone(runtime);
    callbacks.on_toggle_desktop_icons = Some(Arc::new(move || {
        let current = rt_desk.desktop_icons_visible.load(Ordering::Acquire);
        let target = !current;
        rt_desk.desktop_icons_visible.store(target, Ordering::Release);
        let optimistic_cc = build_control_center_state(&rt_desk);
        push_control_center_if_changed(&rt_desk, optimistic_cc);
        let rt = Arc::clone(&rt_desk);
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
    }));

    // One-click `中文 | EN` segmented switch in Control Center
    let rt_lang = Arc::clone(runtime);
    let pop_lang = Arc::clone(popovers);
    let sp_lang = Arc::clone(spotlight);
    callbacks.on_set_locale = Some(Arc::new(move |next_locale: UiLocale| {
        if rt_lang.locale() != next_locale {
            apply_locale_everywhere(next_locale, &rt_lang, &pop_lang, &sp_lang);
        }
    }));

    // Control Center Reduce Motion Bento toggle
    let rt_rm = Arc::clone(runtime);
    callbacks.on_toggle_reduce_motion = Some(Arc::new(move || {
        let _ = rt_rm.toggle_reduce_motion_override();
        let next_cc = build_control_center_state(&rt_rm);
        push_control_center_if_changed(&rt_rm, next_cc);
    }));

    // Control Center / Notification Center Do Not Disturb toggle
    let rt_dnd = Arc::clone(runtime);
    callbacks.on_toggle_do_not_disturb = Some(Arc::new(move || {
        let _ = rt_dnd.toggle_do_not_disturb();
        let next_cc = build_control_center_state(&rt_dnd);
        let next_nc = build_notification_center_state(&rt_dnd);
        rt_dnd.windows.popover_handle.update_if(move |state, _| match &state.content {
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
    }));

    // Control Center Night Light (CloudStore) & Energy Saver (`powrprof.dll` overlay) toggles
    let rt_nl = Arc::clone(runtime);
    callbacks.on_toggle_night_light = Some(Arc::new(move || {
        rt_nl.toggle_night_light();
    }));

    let rt_es = Arc::clone(runtime);
    callbacks.on_toggle_energy_saver = Some(Arc::new(move || {
        rt_es.toggle_energy_saver();
    }));

    wire_stage_manager_callbacks(callbacks, runtime);
}
