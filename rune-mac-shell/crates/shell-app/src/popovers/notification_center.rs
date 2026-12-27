//! Notification Center popover state builder and async refresh kickoff.

use std::sync::{Arc, Mutex};

use shell_ui::{NotificationCenterState, NotificationItemView, RgbaImage};

use crate::state::ShellRuntime;

use super::controller::PopoverController;

/// Builds the live [`NotificationCenterState`] from shared runtime snapshots, populating
/// per-app grouping metadata, optional attribution (`通过 Microsoft Edge`), cached `48×48` / Dock /
/// Launcher app icons, and currently collapsed group keys.
pub fn build_notification_center_state(runtime: &ShellRuntime) -> NotificationCenterState {
    let locale = runtime.locale();
    let mut ws = runtime.widget_summary_snapshot();
    let (glass_tinted, frosted_cards,prefs) = {
        let store = runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cfg = store.settings();
        ws.accessory_items
            .retain(|item| !cfg.hidden_notification_widgets.contains(&item.widget_id));
        (
            cfg.glass_style == shell_win32::dock_store::GlassStyle::Tinted,
            cfg.notification_frosted_cards || cfg.preferences.frosted,
            cfg.preferences.clone(),
        )
    };
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let snap = runtime
        .telemetry.last_notifications
        .read()
        .unwrap_or_else(|e| e.into_inner());
    let fallback_ctx = runtime.notification_icon_fallback_context();
    let items = snap
        .items
        .iter()
        .filter(|n|prefs.allows_notification(&n.app_id,&n.app_name))
        .map(|n| {
            let group_key = if !n.group_key.trim().is_empty() {
                n.group_key.clone()
            } else {
                n.app_name.trim().to_ascii_lowercase()
            };
            let (icon_key, icon) = if let Some((w, h, ref px)) = n.icon_rgba
                && let Some(img) = RgbaImage::new(w, h, px.clone())
            {
                let key = if !n.icon_key.is_empty() {
                    n.icon_key.clone()
                } else {
                    format!("app:{group_key}")
                };
                (key, Some(img))
            } else if let Some(fallback) = fallback_ctx.resolve_fallback_icon(n) {
                (format!("app:{group_key}"), Some(fallback))
            } else {
                let semantic_key = if !n.app_id.trim().is_empty() {
                    n.app_id.clone()
                } else if !n.icon_key.trim().is_empty() {
                    n.icon_key.clone()
                } else {
                    format!("app:{group_key}")
                };
                (semantic_key, None)
            };
            NotificationItemView {
                id: n.id,
                group_key,
                app_name: n.app_name.clone(),
                attribution: n.attribution.clone(),
                title: n.title.clone(),
                body: n.body.clone(),
                relative_time: locale
                    .format_relative_notification_time(n.timestamp_unix_secs, now_unix),
                icon_key,
                icon,
            }
        })
        .collect();
    NotificationCenterState {
        glass_tinted,
        frosted_cards,
        widget_card_style: ws.nc_card_style,
        items,
        collapsed_groups: runtime.nc_collapsed_groups_snapshot(),
        do_not_disturb: runtime.is_do_not_disturb(),
        accessory_widgets: ws.accessory_items,
        aod_mode: ws.aod_mode,
        locale,
    }
}

/// Triggers a non-blocking single-flight Notification Center refresh on MTA and warms any missing
/// Start Menu / Desktop app icons off the UI thread whenever the Clock popover opens or switches
/// into view.
pub(super) fn kickoff_notification_center_async_refresh(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if runtime.is_headless {
        return;
    }
    // Immediately refresh Notification Center widget telemetry (especially `clock_calendar`) off
    // the UI thread instead of waiting for the next 1-second background status poller tick.
    crate::os_services::thread_pool::submit_mta(
        crate::features::widgets_bridge::push_widgets_telemetry_from_background,
    );
    if !runtime.notifications_enabled() {
        return;
    }
    if let Some(hub) = runtime.os_services_hub() {
        hub.refresh_notifications_async();
    }
    let rt_warm = Arc::clone(runtime);
    let pop_warm = Arc::clone(popovers);
    runtime.warm_missing_notification_icons_async(move || {
        if rt_warm.is_notification_center_open() {
            let rt_ui = Arc::clone(&rt_warm);
            let pop_ui = Arc::clone(&pop_warm);
            rt_warm.windows.popover_handle.update(move |state, _| {
                if let Ok(mut ctrl) = pop_ui.try_lock() {
                    ctrl.refresh_open_notification_center_in_place_with_state(
                        Some(state),
                        &rt_ui,
                        &pop_ui,
                    );
                } else {
                    let next_nc = build_notification_center_state(&rt_ui);
                    state.update_notification_center(next_nc);
                }
            });
        }
    });
}
