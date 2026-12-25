//! Notification Center activation, dismissal, group expand/collapse, and Edit Widgets dispatch.

use std::sync::{Arc, Mutex};

use shell_ui::PopoverAction;

use crate::state::ShellRuntime;

use super::super::controller::PopoverController;

pub(super) fn handle_notification_action(
    action: PopoverAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) -> Result<(), PopoverAction> {
    match action {
        PopoverAction::ActivateNotification(id) => {
            let _ = runtime.advance_focus_intent_gen();
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.close(runtime);
            }
            runtime.activate_notification(id);
        }
        PopoverAction::DismissNotification(id) => {
            runtime.dismiss_notification(id);
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.refresh_open_notification_center_in_place(runtime, popovers);
            }
        }
        PopoverAction::DismissNotificationGroup(group_key) => {
            runtime.dismiss_notification_group(&group_key);
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.refresh_open_notification_center_in_place(runtime, popovers);
            }
        }
        PopoverAction::ToggleNotificationGroup(group_key) => {
            runtime.toggle_notification_group_expanded(&group_key);
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.refresh_open_notification_center_in_place(runtime, popovers);
            }
        }
        PopoverAction::ClearAllNotifications => {
            runtime.clear_all_notifications();
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.refresh_open_notification_center_in_place(runtime, popovers);
            }
        }
        PopoverAction::EditWidgets => {
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.close(runtime);
            }
            #[cfg(feature = "feat-widgets")]
            if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
                host.open_gallery(true);
            }
        }
        other => return Err(other),
    }
    Ok(())
}
