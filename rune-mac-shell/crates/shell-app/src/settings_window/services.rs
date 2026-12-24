//! Reconcile background services after settings have been committed.
use crate::state::ShellRuntime;
use shell_win32::ShellSettings;

impl ShellRuntime {
    pub fn notifications_enabled(&self) -> bool {
        self.stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .notifications
    }

    pub fn apply_service_settings(&self, previous: &ShellSettings, cfg: &ShellSettings) {
        let before = &previous.preferences;
        let after = &cfg.preferences;
        if !before.auto_widgets
            && after.auto_widgets
            && let Some(populate) = std::sync::OnceLock::get(&self.hooks.populate_empty_desktop)
        {
            populate();
        }
        let island_media_after = after.island.enabled && after.island.show_media_lyrics;
        if before.media != after.media {
            if let Some(hub) = self.os_services_hub() {
                hub.set_media_collection(after.media || island_media_after);
            }
            if !after.media {
                if !island_media_after {
                    *self
                        .telemetry.last_media_playback
                        .write()
                        .unwrap_or_else(|e| e.into_inner()) = Default::default();
                }
                *self
                    .telemetry.last_media_status
                    .write()
                    .unwrap_or_else(|e| e.into_inner()) = Default::default();
            }
        }
        if before.hardware != after.hardware && !after.hardware {
            let mut status = self
                .telemetry.last_system_status
                .write()
                .unwrap_or_else(|e| e.into_inner());
            status.cpu_usage_percent = None;
            status.memory_load_percent = 0;
            status.memory_used_mb = 0;
            status.memory_total_mb = 0;
        }
        if before.hardware != after.hardware || before.media != after.media {
            self.notify_status_worker();
        }
        if before.notifications != after.notifications
            && let Some(sync) = std::sync::OnceLock::get(&self.hooks.notification_service_sync)
        {
            sync();
        }
        let filters_changed = before.notifications != after.notifications
            || before.notification_block != after.notification_block
            || before.drive_alert != after.drive_alert
            || before.bluetooth_alert != after.bluetooth_alert;
        if filters_changed {
            let items = self
                .telemetry.last_notifications
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .items
                .clone();
            self.sync_dock_badges_from_notifications(&items);
            let hidden: Vec<_> = items
                .iter()
                .filter(|item| !after.allows_notification(&item.app_id, &item.app_name))
                .map(|item| item.id)
                .collect();
            let enabled = after.notifications;
            self.update_toast_banner(move |state| {
                if enabled {
                    for id in hidden {
                        let _ = state.dismiss_by_id(id);
                    }
                } else {
                    let _ = state.dismiss_all();
                }
            });
            if enabled
                && !self.is_headless
                && let Some(hub) = self.os_services_hub()
            {
                hub.refresh_notifications_async();
            }
        }
        if (filters_changed
            || before.hardware != after.hardware
            || before.media != after.media
            || before.theme != after.theme
            || before.blur != after.blur
            || before.frosted != after.frosted
            || before.controls != after.controls
            || before.cards != after.cards
            || previous.control_tiles != cfg.control_tiles
            || previous.glass_style != cfg.glass_style
            || previous.notification_frosted_cards != cfg.notification_frosted_cards
            || previous.hidden_notification_widgets != cfg.hidden_notification_widgets)
            && let Some(refresh) = std::sync::OnceLock::get(&self.hooks.refresh_service_panels)
        {
            refresh();
        }
    }
}
