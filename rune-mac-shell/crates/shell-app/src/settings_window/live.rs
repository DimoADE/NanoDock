//! Apply a committed settings snapshot after releasing the store lock.
use crate::state::ShellRuntime;
use shell_ui::UiLocale;
use shell_win32::{NanoFilesPreferences, ShellSettings};

impl ShellRuntime {
    pub fn notify_files_preferences_changed(&self, prefs: &NanoFilesPreferences) {
        if let Some(cb) = std::sync::OnceLock::get(&self.files_prefs_sync_cb) {
            cb(prefs);
        }
    }

    pub(crate) fn apply_settings_changes(&self, previous: &ShellSettings, cfg: &ShellSettings) {
        if previous == cfg {
            return;
        }
        let before = &previous.preferences;
        let after = &cfg.preferences;
        if before.hide_taskbar != after.hide_taskbar {
            self.sync_taskbar_visibility(after.hide_taskbar);
        }
        if !self.is_headless && before.hide_desktop != after.hide_desktop {
            if !after.hide_desktop {
                self.set_cli_hide_desktop_icons(false);
            }
            let want_visible = !after.hide_desktop;
            if shell_win32::are_desktop_icons_visible() != want_visible {
                if let Ok(vis) = shell_win32::set_desktop_icons_visible(want_visible) {
                    self.desktop_icons_visible
                        .store(vis, std::sync::atomic::Ordering::Release);
                }
            } else {
                self.desktop_icons_visible
                    .store(want_visible, std::sync::atomic::Ordering::Release);
            }
        }
        // Note: `preferences.renderer` (wgpu adapter power preference) and `preferences.refresh_rate`
        // (`rune::App::ambient_fps`, configured at App construction) take effect on next restart.
        if before.tray_visibility != after.tray_visibility
            || before.tray_delay != after.tray_delay
            || before.hide_delay != after.hide_delay
        {
            self.mark_window_event_dirty();
            self.notify_autohide_poller();
        }
        if before.theme != after.theme {
            self.apply_personalize_snapshot(self.personalize_snapshot());
            self.sync_search_appearance();
            if let Some(cb) = std::sync::OnceLock::get(&self.radial_backdrop_sync_cb) {
                cb(self.effective_reduce_transparency());
            }
        }
        if before.tiled_sidebar != after.tiled_sidebar {
            self.sync_files_appearance();
            self.sync_monitor_appearance();
            self.sync_archive_appearance();
            self.sync_appmgr_appearance();
            self.sync_widget_gallery_appearance();
        }
        if previous.language != cfg.language
            && let Some(locale) = UiLocale::from_code(&cfg.language)
            && locale != self.locale()
        {
            self.set_locale(locale);
        }
        self.apply_dock_changes(Some(previous), cfg);
        self.apply_service_settings(previous, cfg);
        if previous.launcher_mode != cfg.launcher_mode
            || previous.launcher_rows != cfg.launcher_rows
            || previous.launcher_columns != cfg.launcher_columns
            || previous.excluded_processes != cfg.excluded_processes
            || before.source != after.source
            || before.folders != after.folders
            || before.hide_labels != after.hide_labels
            || before.search_position != after.search_position
            || before.shortcut != after.shortcut
            || before.paging != after.paging
            || before.scale != after.scale
        {
            self.refresh_apps_launcher();
        }
        if previous.global_menu != cfg.global_menu
            || previous.show_network_speed != cfg.show_network_speed
            || previous.show_cpu != cfg.show_cpu
            || previous.show_memory != cfg.show_memory
            || previous.show_temperature != cfg.show_temperature
            || previous.show_ime != cfg.show_ime
            || previous.show_lyrics != cfg.show_lyrics
            || before.monitor_icon != after.monitor_icon
            || before.hardware != after.hardware
            || before.media != after.media
        {
            self.refresh_finder_services();
        }
        if before.date_style != after.date_style
            || before.twelve_hour != after.twelve_hour
            || before.zone != after.zone
        {
            self.notify_status_worker();
        }
        if (before.shortcuts != after.shortcuts
            || before.intercept_win_start_menu != after.intercept_win_start_menu
            || before.files.enabled != after.files.enabled
            || before.files.intercept_win_e != after.files.intercept_win_e)
            && let Some(cb) = std::sync::OnceLock::get(&self.shortcut_reload_cb)
        {
            cb();
        }
        if before.files != after.files {
            if !self.is_headless && let Err(err) = shell_win32::folder_handler::update(&after.files) {
                shell_win32::log_warn(format!("NanoFiles folder registration failed: {err}"));
            }
            self.notify_files_preferences_changed(&after.files);
        }
        if before.shot != after.shot {
            self.notify_shot_prefs_changed(after.shot.clone());
        }
        if before.nano_monitor != after.nano_monitor {
            self.sync_monitor_preferences();
        }
        if before.search != after.search {
            self.notify_search_preferences_changed(&after.search);
        }
        if before.app_manager != after.app_manager {
            self.sync_appmgr_prefs(&after.app_manager);
        }
        if before.island != after.island {
            if before.island.enabled != after.island.enabled
                || before.island.mounted_plugins != after.island.mounted_plugins
                || before.island.detached_plugins != after.island.detached_plugins
            {
                self.sync_island_plugin_mounts();
            }
            self.sync_island_preferences();
            if let Some(gallery) = std::sync::OnceLock::get(&self.widget_gallery) {
                let next_island =
                    super::settings_pages::island_pages::project_island_prefs_to_gallery(&after.island);
                gallery.update(move |g, _| {
                    g.island_studio.settings = next_island;
                });
            }
            if before.island.enabled != after.island.enabled
                || before.island.show_media_lyrics != after.island.show_media_lyrics
                || before.island.show_network_speed != after.island.show_network_speed
                || before.island.enable_performance != after.island.enable_performance
            {
                let island_media_after = after.island.enabled && after.island.show_media_lyrics;
                if let Some(hub) = self.os_services_hub() {
                    hub.set_media_collection(after.media || island_media_after);
                }
                if !island_media_after {
                    self.clear_island_media();
                }
                self.refresh_finder_services();
            }
        }
        self.refresh_settings_window();
    }
}
