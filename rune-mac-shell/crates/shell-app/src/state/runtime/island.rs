//! NanoIsland runtime bridge: preferences snapshot, strongly-typed `feat-island` dispatch,
//! appearance/ecology sync, and zero-overhead guards when disabled.

use std::sync::atomic::Ordering;

use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    LiveActivityEntry, MailAccountConfig, MailAccountSummary,
};
use shell_win32::NanoIslandPreferences;

use crate::features::island_bridge::{self, IslandHudKind, IslandMediaActivity};

use super::types::ShellRuntime;

impl ShellRuntime {
    /// Returns a cloned snapshot of persisted `NanoIslandPreferences`.
    pub fn island_preferences(&self) -> NanoIslandPreferences {
        self.stores
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .island
            .clone()
    }

    /// Returns `true` when NanoIsland is enabled, configured for system HUDs, and currently
    /// visible (not ecology-suppressed or hidden) so it can actively host transient HUDs.
    #[inline]
    pub fn is_island_hud_active(&self) -> bool {
        let prefs = self.island_preferences();
        if !(prefs.enabled && prefs.show_system_hud) {
            return false;
        }
        island_bridge::is_visible_for_hud()
    }

    /// Records the primary NanoIsland overlay HWND in `own_hwnds` for screenshot/tracker exclusion.
    #[inline]
    pub fn set_island_hwnd(&self, hwnd: isize) {
        let prev = self.windows.island_hwnd.swap(hwnd, Ordering::AcqRel);
        if prev != 0 && prev != hwnd {
            self.unregister_own_hwnd(prev);
        }
        if hwnd != 0 {
            self.register_own_hwnd(hwnd);
        }
    }

    /// Returns the primary NanoIsland overlay HWND (`0` when windowless / not attached).
    #[inline]
    pub fn island_hwnd(&self) -> isize {
        self.windows.island_hwnd.load(Ordering::Acquire)
    }

    /// Returns every live NanoIsland HWND (main island + any detached floating modules).
    pub fn all_island_hwnds(&self) -> Vec<isize> {
        if let Some(hwnds) = island_bridge::all_island_hwnds() {
            return hwnds;
        }
        let main = self.windows.island_hwnd.load(Ordering::Acquire);
        if main != 0 { vec![main] } else { Vec::new() }
    }

    /// Returns the exclusive top-edge horizontal span `[left_px, right_px)` reserved for
    /// NanoIsland on `monitor_hmon` (when docked along the top edge and visible), preventing the
    /// auto-hide MenuBar/tray from waking simultaneously inside NanoIsland's independent wake zone.
    #[inline]
    pub fn island_top_edge_exclusion_x_px(&self, monitor_hmon: isize) -> Option<(i32, i32)> {
        if self.island_hwnd() == 0 {
            return None;
        }
        island_bridge::top_edge_exclusion_x_px(monitor_hmon)
    }

    /// Returns the current live top-edge NanoIsland MenuBar avoidance span `[left_dip, right_dip]`
    /// for `monitor_hmon`, or `None` when NanoIsland is disabled, hidden, or on another display.
    pub fn island_menubar_avoidance_for_monitor(&self, monitor_hmon: isize) -> Option<[f32; 2]> {
        let current = *self
            .island_menubar_avoidance
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let (target_hmon, span) = current?;
        let primary = self.primary_monitor_id();
        if target_hmon == monitor_hmon
            || (target_hmon == 0 && (monitor_hmon == 0 || monitor_hmon == primary))
            || (monitor_hmon == 0 && target_hmon == primary)
        {
            Some(span)
        } else {
            None
        }
    }

    /// Updates the live top-edge NanoIsland MenuBar avoidance span and pushes it to the matching
    /// monitor's `MenuBarState` (clearing all other monitors), skipping redundant broadcasts when
    /// the span moved by `<= 0.75 DIP`.
    pub fn sync_island_menubar_avoidance(&self, next: Option<(isize, [f32; 2])>) {
        let changed = {
            let mut guard = self
                .island_menubar_avoidance
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let same = match (*guard, next) {
                (None, None) => true,
                (Some((pm, ps)), Some((nm, ns))) => {
                    pm == nm && (ps[0] - ns[0]).abs() <= 0.75 && (ps[1] - ns[1]).abs() <= 0.75
                }
                _ => false,
            };
            if same {
                false
            } else {
                *guard = next;
                true
            }
        };
        if !changed {
            return;
        }
        let primary_id = self.primary_monitor_id();
        let primary_span = next.and_then(|(hmon, span)| {
            (hmon == 0 || primary_id == 0 || hmon == primary_id).then_some(span)
        });
        self.windows.menubar_handle.update_if(move |state, _| {
            if state.island_avoidance_span_dip != primary_span {
                state.island_avoidance_span_dip = primary_span;
                true
            } else {
                false
            }
        });
        self.wake_menubar_surface();
        for (sec_hmon, handle, wake, _) in self.snapshot_secondary_menubar_handles() {
            let sec_span = next.and_then(|(hmon, span)| (hmon == sec_hmon).then_some(span));
            handle.update_if(move |state, _| {
                if state.island_avoidance_span_dip != sec_span {
                    state.island_avoidance_span_dip = sec_span;
                    true
                } else {
                    false
                }
            });
            wake();
        }
    }

    /// Toggles NanoIsland visibility/expansion from the global `ToggleIsland` shortcut.
    pub fn toggle_nano_island(&self) {
        island_bridge::toggle();
    }

    /// Hot-syncs the latest persisted `Preferences.island` into `feat-island`.
    pub fn sync_island_preferences(&self) {
        let prefs = self.island_preferences();
        island_bridge::sync_preferences(&prefs);
    }

    /// Live-previews NanoIsland scale (`80..=140`) without writing to disk (`None` restores saved).
    pub fn preview_island_scale(&self, scale_percent: Option<u32>) {
        island_bridge::preview_scale(scale_percent);
    }

    /// Synchronizes global dark/light theme, Reduce Transparency, Reduce Motion, and locale.
    pub fn sync_island_appearance(&self) {
        island_bridge::sync_appearance();
    }

    /// Recalls all detached floating NanoIsland windows back into the main island and persists.
    pub fn recall_all_detached_islands(&self) {
        if !island_bridge::recall_all_detached() {
            let _ = self.commit_settings(|cfg| {
                let island = &mut cfg.preferences.island;
                for slot in island.detached_plugins.drain(..) {
                    if !slot.widget_id.is_empty()
                        && !shell_win32::is_builtin_island_page_id(&slot.widget_id)
                        && !island
                            .mounted_plugins
                            .iter()
                            .any(|id| id.eq_ignore_ascii_case(&slot.widget_id))
                    {
                        island.mounted_plugins.push(slot.widget_id);
                    }
                }
            });
            self.refresh_settings_window();
        }
    }

    /// Pushes a live media playback update into NanoIsland (no-op when disabled).
    pub fn push_island_media(&self, media: IslandMediaActivity) {
        island_bridge::push_media(media);
    }

    /// Pushes a raw GSMTC playback snapshot through NanoIsland's source filter, dominant color
    /// extractor, and local/online lyrics pipeline.
    pub fn push_island_media_snapshot(&self, media: crate::os_services::MediaPlaybackSnapshot) {
        island_bridge::push_media_snapshot(media);
    }

    /// Synchronizes live master audio volume/mute into NanoIsland's inline media bar.
    pub fn push_island_media_volume(&self, volume_01: f32, muted: bool) {
        island_bridge::push_media_volume(volume_01, muted);
    }

    /// Toggles compact single-line island lyrics (`resident_lyric_takeover`) and persists it.
    pub fn island_toggle_resident_lyric_takeover(&self) -> bool {
        let next = self
            .commit_settings(|cfg| {
                cfg.preferences.island.resident_lyric_takeover =
                    !cfg.preferences.island.resident_lyric_takeover;
                cfg.preferences.island.normalize();
            })
            .map(|c| c.saved.preferences.island.resident_lyric_takeover)
            .unwrap_or(false);
        self.sync_island_preferences();
        self.refresh_settings_window();
        next
    }

    /// Adjusts `media_lyric_offset_ms` by `delta_ms` (`0` resets to `0`), persists, and syncs.
    pub fn island_adjust_lyric_offset_ms(&self, delta_ms: i32) -> i32 {
        let next = self
            .commit_settings(|cfg| {
                if delta_ms == 0 {
                    cfg.preferences.island.media_lyric_offset_ms = 0;
                } else {
                    cfg.preferences.island.media_lyric_offset_ms = cfg
                        .preferences
                        .island
                        .media_lyric_offset_ms
                        .saturating_add(delta_ms)
                        .clamp(-5000, 5000);
                }
                cfg.preferences.island.normalize();
            })
            .map(|c| c.saved.preferences.island.media_lyric_offset_ms)
            .unwrap_or(0);
        self.sync_island_preferences();
        self.refresh_settings_window();
        next
    }

    /// Clears stale media playback state inside NanoIsland when the player stops or closes.
    pub fn clear_island_media(&self) {
        island_bridge::clear_media();
    }

    /// Pushes a synchronized `.lrc` lyric line into NanoIsland (no-op when disabled).
    pub fn push_island_lyric(&self, lyric: Option<String>) {
        island_bridge::push_lyric(lyric);
    }

    /// Pushes live network throughput `(down_kbps, up_kbps)` into NanoIsland (no-op when disabled).
    pub fn push_island_network(&self, down_kbps: f32, up_kbps: f32) {
        island_bridge::push_network(down_kbps, up_kbps);
    }

    /// Routes a transient system HUD notification into NanoIsland; returns `true` if handled.
    pub fn push_island_hud(
        &self,
        kind: IslandHudKind,
        title: String,
        detail: String,
        level_01: Option<f32>,
    ) -> bool {
        island_bridge::push_hud(kind, title, detail, level_01)
    }

    /// Notifies NanoIsland that monitor topology or DPI layout changed.
    pub fn notify_island_display_changed(&self) {
        island_bridge::on_display_topology_changed();
    }

    /// Notifies NanoIsland that the cursor moved onto a different monitor (Follow-Cursor policy).
    pub fn notify_island_cursor_monitor_changed(&self) {
        island_bridge::on_cursor_monitor_changed();
    }

    /// Triggers a 1-minute OLED burn-in mitigation pixel-shift step inside NanoIsland.
    pub fn notify_island_oled_shift_tick(&self) {
        island_bridge::on_oled_shift_tick();
    }

    /// Forwards live screen cursor coordinates and mouse-press edges from `autohide_poller`
    /// into NanoIsland. Fast-paths with a single atomic load when NanoIsland has no live HWND.
    #[inline]
    pub fn tick_island_interaction(
        &self,
        cursor_px: Option<(i32, i32)>,
        mouse_pressed_edge: bool,
        now_ms: u64,
    ) {
        if self.island_hwnd() == 0 {
            return;
        }
        island_bridge::on_cursor_poller_tick(cursor_px, mouse_pressed_edge, now_ms);
    }

    /// Notifies NanoIsland that an external (non-NanoDock) foreground window took focus.
    /// Fast-paths with a single atomic load when NanoIsland has no live HWND.
    #[inline]
    pub fn notify_island_external_foreground_changed(&self) {
        if self.island_hwnd() == 0 {
            return;
        }
        island_bridge::on_external_foreground_changed();
    }

    /// Returns cached auto-detected installed PC games (empty in headless `--snap`/test mode).
    pub fn detected_island_games(&self) -> Vec<shell_win32::DetectedGameApp> {
        if self.is_headless {
            return Vec::new();
        }
        static CACHE: std::sync::OnceLock<Vec<shell_win32::DetectedGameApp>> =
            std::sync::OnceLock::new();
        CACHE.get_or_init(shell_win32::discover_installed_games).clone()
    }

    /// Returns cached auto-detected installed game executable basenames for runtime shield matching.
    pub fn discovered_island_game_exes(&self) -> Vec<String> {
        self.detected_island_games()
            .into_iter()
            .map(|g| g.exe_name)
            .collect()
    }

    /// Propagates live fullscreen, maximized, and covering-app ecology to NanoIsland policy.
    pub fn sync_island_ecology(
        &self,
        fullscreen_monitors: &[isize],
        maximized_monitors: &[isize],
        covering_apps: &[shell_win32::MonitorCoveringApp],
        foreground_monitor: Option<isize>,
    ) {
        let discovered_game_exes = self.discovered_island_game_exes();
        island_bridge::sync_ecology(
            fullscreen_monitors,
            maximized_monitors,
            covering_apps,
            &discovered_game_exes,
            foreground_monitor,
        );
    }

    /// Reconciles live mounted/detached NanoIsland `.rn` plugin instances inside the widget
    /// worker against the latest persisted `Preferences.island`.
    pub fn sync_island_plugin_mounts(&self) {
        crate::features::widgets_bridge::sync_island_plugin_mounts_now();
    }

    /// Refreshes mounted & detached NanoIsland plugin widget trees after worker updates.
    pub fn sync_island_widget_trees(&self) {
        island_bridge::sync_widget_trees();
    }

    /// Pushes or updates a real-time ecosystem Live Activity ring inside NanoIsland.
    pub fn push_island_live_activity(&self, entry: LiveActivityEntry) {
        island_bridge::push_live_activity(entry);
    }

    /// Marks an ecosystem Live Activity task finished and removes its ring from NanoIsland.
    pub fn finish_island_live_activity(&self, task_id: &str) {
        island_bridge::finish_live_activity(task_id);
    }

    /// Feeds a WPN IM notification into NanoIsland's Sense IM micro-alert monitor.
    pub fn ingest_island_im_notification(&self, app_id: &str, title: &str, body: &str) {
        island_bridge::ingest_im_notification(app_id, title, body);
    }

    /// Feeds a WPN IM notification with display `app_name` and optional banner suppression.
    pub fn ingest_island_im_notification_ex(
        &self,
        app_id: &str,
        app_name: &str,
        title: &str,
        body: &str,
        emit_alert: bool,
    ) {
        island_bridge::ingest_im_notification_ex(app_id, app_name, title, body, emit_alert);
    }

    /// Feeds a Win32 `HSHELL_FLASH` window flash event into NanoIsland's IM monitor.
    pub fn ingest_island_im_window_flash(&self, hwnd: isize, app_id_or_exe: &str, title: &str) {
        island_bridge::ingest_im_window_flash(hwnd, app_id_or_exe, title);
    }

    /// Synchronizes WinRT Bluetooth peripherals discovered by `OsServicesHub` into NanoIsland.
    pub fn sync_island_wireless_devices(
        &self,
        devices: Vec<shell_island_sense::RawWirelessDevice>,
    ) {
        island_bridge::sync_wireless_devices(devices);
    }

    /// Returns non-secret summaries of configured IMAP mail accounts in NanoIsland.
    pub fn island_mail_account_summaries(&self) -> Vec<MailAccountSummary> {
        island_bridge::mail_account_summaries()
    }

    /// Creates or updates a NanoIsland IMAP mail account and triggers sync.
    pub fn island_upsert_mail_account(
        &self,
        config: MailAccountConfig,
        password: String,
    ) -> Result<(), String> {
        island_bridge::upsert_mail_account(config, password)
    }

    /// Deletes a NanoIsland IMAP mail account and its stored credential.
    pub fn island_delete_mail_account(&self, account_id: &str) {
        island_bridge::delete_mail_account(account_id);
    }

    /// Triggers an immediate IMAP sync across configured mail accounts.
    pub fn island_sync_mail_now(&self) {
        island_bridge::sync_mail_now();
    }

    /// Returns non-secret summaries of configured remote calendar accounts in NanoIsland.
    pub fn island_calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
        island_bridge::calendar_account_summaries()
    }

    /// Creates or updates a NanoIsland remote calendar account and triggers sync.
    #[allow(clippy::too_many_arguments)]
    pub fn island_upsert_calendar_account(
        &self,
        account_id: String,
        label: String,
        provider: CalendarProviderKind,
        endpoint_url: String,
        username: String,
        password: String,
    ) -> Result<(), String> {
        island_bridge::upsert_calendar_account(
            account_id,
            label,
            provider,
            endpoint_url,
            username,
            password,
        )
    }

    /// Deletes a NanoIsland remote calendar account and its stored credential.
    pub fn island_delete_calendar_account(&self, account_id: &str) {
        island_bridge::delete_calendar_account(account_id);
    }

    /// Triggers an immediate sync across configured calendar sources.
    pub fn island_sync_calendar_now(&self) {
        island_bridge::sync_calendar_now();
    }

    /// Returns non-secret summaries of configured AI quota accounts in NanoIsland.
    pub fn island_ai_account_summaries(&self) -> Vec<AiAccountSummary> {
        island_bridge::ai_account_summaries()
    }

    /// Creates or updates a NanoIsland AI quota account and triggers refresh.
    #[allow(clippy::too_many_arguments)]
    pub fn island_upsert_ai_account(
        &self,
        account_id: String,
        label: String,
        provider: AiProviderKind,
        endpoint_url: String,
        api_key: String,
        pin_on_resident_bar: bool,
    ) -> Result<(), String> {
        island_bridge::upsert_ai_account(
            account_id,
            label,
            provider,
            endpoint_url,
            api_key,
            pin_on_resident_bar,
        )
    }

    /// Deletes a NanoIsland AI quota account and its stored credential.
    pub fn island_delete_ai_account(&self, account_id: &str) {
        island_bridge::delete_ai_account(account_id);
    }

    /// Triggers an immediate quota refresh across configured AI accounts.
    pub fn island_sync_ai_now(&self) {
        island_bridge::sync_ai_now();
    }

    /// Cleanly tears down main and detached NanoIsland windows during shell exit.
    pub fn shutdown_nano_island(&self) {
        island_bridge::shutdown();
    }
}
