//! Top-level `build_popover_callbacks` assembly routing unified [`PopoverAction`]s across domains.

use std::sync::{Arc, Mutex};

use shell_ui::{PopoverAction, PopoverCallbacks};

use crate::spotlight::SpotlightController;
use crate::state::ShellRuntime;

use super::super::controller::PopoverController;
use super::super::window_fan::{handle_window_fan_close_action, handle_window_fan_select_action};
use super::control_center::{
    handle_audio_media_action, handle_nanoshot_and_stage_action, handle_system_toggle_action,
};
use super::menu_actions::dispatch_menu_action;
use super::network_bluetooth::handle_network_bluetooth_action;
use super::notifications::handle_notification_action;

fn handle_menu_action(
    action_id: &str,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    if action_id == "apple:about" {
        if let Ok(mut ctrl) = popovers.lock() {
            ctrl.switch_to_about_pc(runtime, popovers);
        }
        return;
    }
    if action_id.starts_with("ime:") {
        let _ = crate::popovers::dispatch_ime_action(action_id, runtime, popovers);
        return;
    }

    // Capture monitor context before closing so monitor-aware actions (e.g. "apps:open",
    // "ws:spotlight") open on the triggering display.
    let (trigger_monitor, trigger_monitor_id) = popovers
        .lock()
        .ok()
        .map(|ctrl| (ctrl.active_monitor_metrics(), ctrl.active_monitor_id()))
        .unwrap_or((None, None));

    // Dismiss popover cleanly before executing the selected menu action.
    if let Ok(mut ctrl) = popovers.lock() {
        ctrl.close(runtime);
    }

    dispatch_menu_action(
        action_id,
        trigger_monitor,
        trigger_monitor_id,
        runtime,
        popovers,
        spotlight,
    );
}

fn handle_control_layout(
    tiles: Option<Vec<shell_ui::popover::ControlTile>>,
    editing: bool,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    use shell_ui::popover::ControlTile;
    use shell_win32::dock_store::ControlTile as Stored;
    if let Some(tiles) = tiles {
        let updated: Vec<_> = tiles
            .into_iter()
            .map(|tile| match tile {
                ControlTile::Connectivity => Stored::Connectivity,
                ControlTile::Toggles => Stored::Toggles,
                ControlTile::NightLight => Stored::NightLight,
                ControlTile::Display => Stored::Display,
                ControlTile::Sound => Stored::Sound,
                ControlTile::Media => Stored::Media,
            })
            .collect();
        if let Err(error) = runtime.commit_settings_persisted(|cfg| {
            cfg.control_tiles = updated;
        }) {
            eprintln!("[shell-app] control layout save failed: {error}");
        }
    }
    if let Ok(mut ctrl) = popovers.lock() {
        ctrl.refresh_control_layout(None, Some(editing), runtime, popovers);
    }
}

fn dispatch_popover_action(
    action: PopoverAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    match action {
        act @ (PopoverAction::SetVolume(_)
        | PopoverAction::SetBrightness(_)
        | PopoverAction::ToggleMute
        | PopoverAction::ToggleSoundOutputs
        | PopoverAction::SelectAudioOutput(_)
        | PopoverAction::MediaPrev
        | PopoverAction::MediaPlayPause
        | PopoverAction::MediaNext) => {
            let _ = handle_audio_media_action(act, runtime);
        }
        act @ (PopoverAction::ShotRegion
        | PopoverAction::FullscreenCapture
        | PopoverAction::ShotPinClipboard
        | PopoverAction::ShotTogglePins
        | PopoverAction::ShotOpenHistory
        | PopoverAction::ShotOpenSettings
        | PopoverAction::ToggleStageManager
        | PopoverAction::ToggleStageSidebar
        | PopoverAction::ToggleStageWallpaperReveal
        | PopoverAction::ToggleStageGroupSameApp
        | PopoverAction::ToggleStageForceLeftAll
        | PopoverAction::SetStageAnimMode(_)
        | PopoverAction::SetStageSpringPreset(_)) => {
            let _ = handle_nanoshot_and_stage_action(act, runtime);
        }
        act @ (PopoverAction::ToggleTheme
        | PopoverAction::OpenSystemSettings
        | PopoverAction::ToggleAutoHide
        | PopoverAction::ToggleDesktopIcons
        | PopoverAction::SetLocale(_)
        | PopoverAction::ToggleReduceMotion
        | PopoverAction::ToggleDoNotDisturb
        | PopoverAction::ToggleNightLight
        | PopoverAction::ToggleEnergySaver) => {
            let _ = handle_system_toggle_action(act, runtime, popovers, spotlight);
        }
        act @ (PopoverAction::ToggleWired { .. }
        | PopoverAction::CopyIp(_)
        | PopoverAction::ToggleWifi
        | PopoverAction::WifiConnectSaved { .. }
        | PopoverAction::WifiConnectPassword { .. }
        | PopoverAction::WifiDisconnect
        | PopoverAction::WifiPasswordFocusChanged(_)
        | PopoverAction::ToggleBluetooth
        | PopoverAction::BluetoothToggleDevice { .. }
        | PopoverAction::BluetoothPairDevice(_)
        | PopoverAction::ControlCenterSheetChanged(_)
        | PopoverAction::OpenEthernetSettings
        | PopoverAction::OpenWifiSettings
        | PopoverAction::OpenBluetoothSettings
        | PopoverAction::OpenSoundSettings) => {
            let _ = handle_network_bluetooth_action(act, runtime, popovers);
        }
        act @ (PopoverAction::ActivateNotification(_)
        | PopoverAction::DismissNotification(_)
        | PopoverAction::DismissNotificationGroup(_)
        | PopoverAction::ToggleNotificationGroup(_)
        | PopoverAction::ClearAllNotifications
        | PopoverAction::EditWidgets) => {
            let _ = handle_notification_action(act, runtime, popovers);
        }
        PopoverAction::MenuAction(id) => handle_menu_action(&id, runtime, popovers, spotlight),
        PopoverAction::Dismiss => {
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.close(runtime);
            }
        }
        PopoverAction::OpenSettings { page } => {
            let page_idx = page
                .as_deref()
                .and_then(|p| p.parse::<usize>().ok())
                .unwrap_or(0);
            runtime.open_settings_page(page_idx);
        }
        PopoverAction::UpdateControlLayout { tiles, editing } => {
            handle_control_layout(tiles, editing, runtime, popovers);
        }
        PopoverAction::WindowFanSelect { hwnd } => {
            handle_window_fan_select_action(hwnd, false, runtime);
        }
        PopoverAction::WindowFanClose { hwnd } => {
            handle_window_fan_close_action(hwnd, runtime);
        }
        PopoverAction::DownloadsStackOpenItem { path } => {
            let id = format!("{}{path}", shell_ui::DOWNLOADS_STACK_OPEN_ITEM_PREFIX);
            handle_menu_action(&id, runtime, popovers, spotlight);
        }
        PopoverAction::DownloadsStackOpenFolder { path } => {
            let id = format!("{}{path}", shell_ui::DOWNLOADS_STACK_OPEN_FOLDER_PREFIX);
            handle_menu_action(&id, runtime, popovers, spotlight);
        }
        PopoverAction::TrayOverflowClick {
            tray_id,
            event,
            slot_rect_dip,
        } => {
            crate::popovers::handle_tray_overflow_click(
                &tray_id,
                event,
                slot_rect_dip,
                runtime,
                popovers,
            );
        }
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetGalleryAdd { widget_id, size } => {
            handle_widget_gallery_add(widget_id, size, runtime, popovers);
        }
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetGallerySelectCategory(cat) => {
            handle_widget_gallery_select_category(cat, runtime);
        }
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetGallerySelectSize { widget_id, size } => {
            handle_widget_gallery_select_size(widget_id, size, runtime);
        }
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetGalleryRequestPreviews(reqs) => {
            handle_widget_gallery_request_previews(reqs, runtime);
        }
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetDragEvent(ev) => handle_widget_drag_event(*ev),
        #[cfg(feature = "feat-widgets")]
        PopoverAction::StackEditorAction(act) => {
            handle_stack_editor_action(act, runtime, popovers);
        }
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetDevAction(act) => handle_widget_dev_action(act, runtime),
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetNodeAction(token) => handle_widget_node_action(token),
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetSettingsAction(act) => handle_widget_settings_action(act),
        #[cfg(feature = "feat-widgets")]
        PopoverAction::WidgetSettingsFocusChanged(wants_focus) => {
            handle_widget_settings_focus_changed(wants_focus, popovers);
        }
        #[cfg(not(feature = "feat-widgets"))]
        PopoverAction::WidgetGalleryAdd { .. }
        | PopoverAction::WidgetGallerySelectCategory(_)
        | PopoverAction::WidgetGallerySelectSize { .. }
        | PopoverAction::WidgetGalleryRequestPreviews(_)
        | PopoverAction::WidgetDragEvent(_)
        | PopoverAction::StackEditorAction(_)
        | PopoverAction::WidgetDevAction(_)
        | PopoverAction::WidgetNodeAction(_)
        | PopoverAction::WidgetSettingsAction(_)
        | PopoverAction::WidgetSettingsFocusChanged(_) => {}
    }
}

/// Builds the unified [`PopoverCallbacks`] wired to all MenuBar menus, Dock context menus,
/// Recycle Bin actions, Control Center controls, Notification Center, and Widgets popovers.
pub fn build_popover_callbacks(
    runtime: Arc<ShellRuntime>,
    popovers: Arc<Mutex<PopoverController>>,
    spotlight: Arc<Mutex<SpotlightController>>,
) -> PopoverCallbacks {
    PopoverCallbacks::from_action(move |action| {
        dispatch_popover_action(action, &runtime, &popovers, &spotlight);
    })
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_gallery_add(
    widget_id: String,
    size: shell_widget_ir::WidgetSize,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        host.lock()
            .mount_new_widget(&widget_id, size, host.bridge().as_ref());
    }
    if !size.is_accessory()
        && let Ok(mut p) = popovers.try_lock()
    {
        p.close(runtime);
    }
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_drag_event(ev: shell_ui::PopoverWidgetDragEvent) {
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        crate::features::widgets_bridge::handle_popover_widget_drag_event(
            ev,
            host.controller(),
            host.bridge().as_ref(),
        );
    }
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_node_action(token: shell_widget_ir::CallbackToken) {
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        host.invoke_callback(token);
    }
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_settings_action(act: shell_ui::WidgetSettingsAction) {
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        host.lock()
            .apply_widget_settings_action(host.controller(), act, host.bridge());
    }
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_settings_focus_changed(
    wants_focus: bool,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if let Ok(ctrl) = popovers.lock() {
        ctrl.set_keyboard_focusable(wants_focus);
    }
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_gallery_select_category(
    cat: Option<shell_widget_ir::WidgetCategory>,
    runtime: &Arc<ShellRuntime>,
) {
    let loc = runtime.locale();
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        let ctrl = host.lock();
        let first = ctrl
            .collect_templates(loc)
            .into_iter()
            .find(|t| cat.is_none_or(|c| t.category == c));
        let preview = first
            .as_ref()
            .and_then(|t| ctrl.evaluate_preview_tree(&t.widget_id, t.default_size, loc));
        drop(ctrl);
        runtime.windows.popover_handle.update(move |st, _| {
            if let shell_ui::PopoverContent::WidgetGallery(gal) = &mut st.content {
                gal.preview_tree = preview;
            }
        });
    }
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_gallery_select_size(
    widget_id: String,
    size: shell_widget_ir::WidgetSize,
    runtime: &Arc<ShellRuntime>,
) {
    let preview =
        crate::features::widgets_bridge::DesktopWidgetsController::evaluate_preview_tree_standalone(
            &widget_id,
            size,
            runtime.locale(),
        );
    let key = (widget_id, size);
    runtime.windows.popover_handle.update(move |st, _| {
        if let shell_ui::PopoverContent::WidgetGallery(gal) = &mut st.content {
            if let Some(ref tree) = preview {
                gal.preview_cache.insert(key, tree.clone());
            }
            gal.preview_tree = preview;
        }
    });
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_gallery_request_previews(
    reqs: Vec<(String, shell_widget_ir::WidgetSize)>,
    runtime: &Arc<ShellRuntime>,
) {
    if reqs.is_empty() {
        return;
    }
    let rt_bg = Arc::clone(runtime);
    let loc = rt_bg.locale();
    let _ = std::thread::Builder::new()
        .name("widget-gallery-previews".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let mut built = Vec::with_capacity(reqs.len().min(12));
            for (wid, sz) in reqs.into_iter().take(12) {
                if let Some(tree) = crate::features::widgets_bridge::DesktopWidgetsController::evaluate_preview_tree_standalone(
                    &wid, sz, loc,
                ) {
                    built.push(((wid, sz), tree));
                }
            }
            if built.is_empty() {
                return;
            }
            rt_bg.windows.popover_handle.update(move |st, tx| {
                if let shell_ui::PopoverContent::WidgetGallery(gal) = &mut st.content {
                    for (k, tree) in built {
                        gal.preview_cache.insert(k, tree);
                    }
                    tx.wake_after(std::time::Duration::ZERO);
                }
            });
        });
}

#[cfg(feature = "feat-widgets")]
fn handle_stack_editor_action(
    action: shell_ui::StackEditorAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    let is_detach_or_remove = matches!(
        action,
        shell_ui::StackEditorAction::DetachEntry { .. }
            | shell_ui::StackEditorAction::RemoveEntry { .. }
    );
    let card_id = match &action {
        shell_ui::StackEditorAction::ToggleSmartRotate(id, _)
        | shell_ui::StackEditorAction::SelectActive { card_id: id, .. }
        | shell_ui::StackEditorAction::ToggleEntryEnabled { card_id: id, .. }
        | shell_ui::StackEditorAction::RemoveEntry { card_id: id, .. }
        | shell_ui::StackEditorAction::DetachEntry { card_id: id, .. }
        | shell_ui::StackEditorAction::MoveEntry { card_id: id, .. }
        | shell_ui::StackEditorAction::AddWidget { card_id: id, .. } => *id,
    };
    let next_ed = if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        let mut ctrl = host.lock();
        ctrl.apply_stack_editor_action(action, host.bridge().as_ref());
        ctrl.build_stack_editor_state(card_id, runtime.locale())
    } else {
        None
    };
    if is_detach_or_remove && next_ed.as_ref().is_none_or(|ed| ed.entries.len() <= 1) {
        if let Ok(mut p) = popovers.lock() {
            p.close(runtime);
        }
        return;
    }
    if let Some(ed) = next_ed {
        runtime.windows.popover_handle.update(move |st, _| {
            if let shell_ui::PopoverContent::StackEditor(cur) = &mut st.content {
                cur.active_index = ed.active_index;
                cur.smart_rotate = ed.smart_rotate;
                cur.entries = ed.entries;
                st.retarget_stack_editor_scroll(ed.active_index as f32);
            }
        });
    }
}

#[cfg(feature = "feat-widgets")]
fn handle_widget_dev_action(
    action: shell_widget_ir::WidgetDevAction,
    runtime: &Arc<ShellRuntime>,
) {
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        let mut ctrl = host.lock();
        let target_id = match &action {
            shell_widget_ir::WidgetDevAction::ReloadScript(id)
            | shell_widget_ir::WidgetDevAction::SingleStepTick(id)
            | shell_widget_ir::WidgetDevAction::SetOverride { instance_id: id, .. }
            | shell_widget_ir::WidgetDevAction::InjectStress { instance_id: id, .. }
            | shell_widget_ir::WidgetDevAction::FlashAuditRect { instance_id: id, .. } => {
                Some(*id)
            }
            shell_widget_ir::WidgetDevAction::ClearKv(_)
            | shell_widget_ir::WidgetDevAction::ToggleWireframe => None,
        };
        ctrl.apply_dev_action(action, host.bridge().as_ref());
        let wireframe_on = ctrl.is_wireframe_on();
        let snap = target_id.and_then(|id| ctrl.dev_snapshot_for(id));
        drop(ctrl);
        runtime.windows.popover_handle.update(move |st, _| {
            if let shell_ui::PopoverContent::WidgetInspector(insp) = &mut st.content {
                insp.wireframe_on = wireframe_on;
                if let Some(s) = snap {
                    insp.snapshot = s;
                }
            }
        });
    }
}
