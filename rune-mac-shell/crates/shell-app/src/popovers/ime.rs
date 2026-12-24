//! MenuBar Input Method (IME) popover state builder, live refresh, and action dispatch.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use shell_ui::{
    IME_ACTION_CYCLE_NEXT, IME_ACTION_OPEN_SETTINGS, IME_ACTION_SELECT_PREFIX,
    IME_ACTION_TOGGLE_FULLSHAPE, IME_ACTION_TOGGLE_NATIVE, IME_ACTION_TOGGLE_PUNCTUATION,
    ImePopoverState, ImeProfileViewItem, PopoverContent, PopoverState, UiLocale,
};

use crate::os_services::finder::ime::{
    ImeAction, ImeLiveSnapshot, execute_ime_action, query_live_ime_snapshot,
};
use crate::state::ShellRuntime;
use crate::watchdog::{UiStage, enter_ui_stage};

use super::controller::PopoverController;

/// Converts a live Windows TSF/IMM32 [`ImeLiveSnapshot`] into a pure [`ImePopoverState`].
pub fn ime_snapshot_to_popover_state(
    snap: &ImeLiveSnapshot,
    locale: UiLocale,
    glass_tinted: bool,
) -> ImePopoverState {
    snap.to_popover_state(locale, glass_tinted)
}

/// Builds an instant Frame-0 [`ImePopoverState`] from the runtime's cached IME snapshot
/// without ever blocking the UI thread.
pub fn build_ime_popover_state(runtime: &ShellRuntime) -> ImePopoverState {
    let locale = runtime.locale();
    let glass_tinted = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .glass_style
        == shell_win32::dock_store::GlassStyle::Tinted;
    let snap = runtime.cached_ime_snapshot();
    ime_snapshot_to_popover_state(&snap, locale, glass_tinted)
}

fn push_ime_popover_refresh(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if !runtime.is_ime_popover_open() {
        return;
    }
    let rt_ui = Arc::clone(runtime);
    let pop_ui = Arc::clone(popovers);
    runtime.windows.popover_handle.update(move |state, _| {
        let _stage = enter_ui_stage(UiStage::StatusApply);
        if let Ok(mut ctrl) = pop_ui.try_lock() {
            ctrl.refresh_open_ime_in_place_with_state(Some(state), &rt_ui, &pop_ui);
        } else {
            let next = build_ime_popover_state(&rt_ui);
            state.update_ime_popover(next);
        }
    });
}

/// Triggers an asynchronous read of Windows TSF/IMM32 input methods on a background thread
/// and refreshes both the MenuBar IME capsule and the open IME popover in-place.
pub fn kickoff_ime_popover_refresh(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if runtime.is_headless {
        return;
    }
    let rt = Arc::clone(runtime);
    let pop = Arc::clone(popovers);
    let fg_fallback = rt.active_foreground_target_hwnd().unwrap_or(0);
    thread::spawn(move || {
        let snap = query_live_ime_snapshot(fg_fallback);
        rt.publish_ime_snapshot(snap);
        push_ime_popover_refresh(&rt, &pop);
    });
}

/// Parses and executes an `"ime:*"` popover or quick-toggle action off the UI thread.
///
/// Returns `true` when `action_id` was recognized and handled.
pub fn dispatch_ime_action(
    action_id: &str,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) -> bool {
    if action_id == IME_ACTION_OPEN_SETTINGS {
        thread::spawn(|| {
            if let Err(err) = shell_win32::open_settings_uri("ms-settings:regionlanguage") {
                eprintln!("[shell-app] open language settings failed: {err}");
            }
        });
        return true;
    }
    let action = if action_id == IME_ACTION_TOGGLE_NATIVE {
        ImeAction::ToggleNativeMode
    } else if action_id == IME_ACTION_TOGGLE_FULLSHAPE {
        ImeAction::ToggleFullShape
    } else if action_id == IME_ACTION_TOGGLE_PUNCTUATION {
        ImeAction::TogglePunctuation
    } else if action_id == IME_ACTION_CYCLE_NEXT {
        ImeAction::CycleNext
    } else if let Some(profile_id) = action_id.strip_prefix(IME_ACTION_SELECT_PREFIX) {
        if profile_id.is_empty() {
            return true;
        }
        ImeAction::SelectProfile(profile_id.to_string())
    } else {
        return false;
    };

    if runtime.is_headless {
        return true;
    }
    let rt = Arc::clone(runtime);
    let pop = Arc::clone(popovers);
    let fg_fallback = rt.active_foreground_target_hwnd().unwrap_or(0);
    thread::spawn(move || {
        let snap = execute_ime_action(action, fg_fallback);
        rt.publish_ime_snapshot(snap);
        push_ime_popover_refresh(&rt, &pop);

        // Windows TSF `ActivateProfile` & `WM_INPUTLANGCHANGEREQUEST` propagate asynchronously
        // to the foreground app's thread; perform one short follow-up poll so the MenuBar pill
        // and open IME sheet always converge onto the settled OS state.
        thread::sleep(Duration::from_millis(80));
        let settled = query_live_ime_snapshot(fg_fallback);
        rt.publish_ime_snapshot(settled);
        push_ime_popover_refresh(&rt, &pop);
    });
    true
}

fn apply_ime_scene(state: &mut PopoverState, dark: bool, reduce_transparency: bool, locale: UiLocale) {
    state.dark = dark;
    state.set_reduce_transparency(reduce_transparency);
    state.set_locale(locale);
    state.set_shadow_margin_dip(0.0);
    state.open(PopoverContent::Ime(ImePopoverState {
        locale,
        glass_tinted: false,
        capsule_label: "中".to_string(),
        active_profile_name: "微软拼音".to_string(),
        active_language_label: "中文(简体，中国)".to_string(),
        is_cjk_ime: true,
        native_mode: true,
        full_shape: false,
        native_punctuation: true,
        profiles: vec![
            ImeProfileViewItem {
                id: "tsf:0804:ms-pinyin".to_string(),
                name: "微软拼音".to_string(),
                language_label: "中文(简体，中国)".to_string(),
                short_code: "中".to_string(),
                is_active: true,
                is_ime: true,
            },
            ImeProfileViewItem {
                id: "tsf:0804:wepulse".to_string(),
                name: "WePulse Streaming Text Input".to_string(),
                language_label: "中文(简体，中国)".to_string(),
                short_code: "中".to_string(),
                is_active: false,
                is_ime: true,
            },
            ImeProfileViewItem {
                id: "kbd:0409:00000409".to_string(),
                name: "English (United States)".to_string(),
                language_label: "English (United States)".to_string(),
                short_code: "EN".to_string(),
                is_active: false,
                is_ime: false,
            },
        ],
    }));
    state.snap_open_settled();
}

pub(crate) fn popover_scene_ime_dark(state: &mut PopoverState) {
    apply_ime_scene(state, true, false, UiLocale::ZhCn);
}

pub(crate) fn popover_scene_ime_light(state: &mut PopoverState) {
    apply_ime_scene(state, false, false, UiLocale::EnUs);
}

pub(crate) fn popover_scene_ime_rt(state: &mut PopoverState) {
    apply_ime_scene(state, true, true, UiLocale::ZhCn);
}
