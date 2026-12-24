//! NanoIsland runtime bridge: preferences snapshot, lazy hook dispatch, appearance/ecology sync,
//! and zero-overhead guards when disabled.

use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    LiveActivityEntry, MailAccountConfig, MailAccountSummary,
};
use shell_ui::island::{
    IslandHudKind, IslandMediaActivity, IslandSystemHudActivity, NanoIslandState,
};
use shell_win32::NanoIslandPreferences;

use super::types::ShellRuntime;

static ISLAND_PLUGIN_MOUNTS_SYNC_FN: OnceLock<fn(&ShellRuntime)> = OnceLock::new();

/// Runtime hooks implemented by `crate::island_window` so `ShellRuntime` can coordinate
/// NanoIsland without introducing a module cycle into standalone integration test harnesses.
pub trait IslandRuntimeHooks: Send + Sync {
    fn toggle(&self);
    fn sync_preferences(&self, prefs: &NanoIslandPreferences);
    fn preview_scale(&self, scale_percent: Option<u32>);
    fn sync_appearance(&self);
    fn recall_all_detached(&self);
    fn push_media(&self, media: IslandMediaActivity);
    fn push_media_snapshot(&self, _media: crate::os_services::MediaPlaybackSnapshot) {}
    fn push_media_volume(&self, _volume_01: f32, _muted: bool) {}
    fn clear_media(&self) {}
    fn push_lyric(&self, lyric: Option<String>);
    fn push_network(&self, down_kbps: f32, up_kbps: f32);
    fn push_hud(&self, hud: IslandSystemHudActivity) -> bool;
    fn is_visible_for_hud(&self) -> bool {
        true
    }
    fn on_display_topology_changed(&self);
    fn on_cursor_monitor_changed(&self) {}
    fn on_oled_shift_tick(&self) {}
    /// Called from the unified `autohide_poller` loop with live screen cursor coordinates,
    /// whether a mouse button transitioned from up to down on this tick, and monotonic timestamp.
    /// Must remain lock-free / zero-overhead when NanoIsland is disabled or idle.
    fn on_cursor_poller_tick(
        &self,
        _cursor_px: Option<(i32, i32)>,
        _mouse_pressed_edge: bool,
        _now_ms: u64,
    ) {
    }
    /// Called when an external (non-NanoDock) foreground window takes focus so an unpinned
    /// expanded NanoIsland collapses immediately (Daozai `EVENT_SYSTEM_FOREGROUND` parity).
    fn on_external_foreground_changed(&self) {}
    fn sync_ecology(&self, fullscreen_monitors: &[isize], maximized_monitors: &[isize]);
    fn sync_widget_trees(&self);
    fn all_island_hwnds(&self) -> Vec<isize>;
    /// Returns the exclusive horizontal screen-pixel span `[left, right)` along the top screen
    /// edge owned by NanoIsland on `monitor_hmon` so auto-hide MenuBar/tray peek does not wake
    /// inside NanoIsland's dedicated top wake zone.
    fn top_edge_exclusion_x_px(&self, _monitor_hmon: isize) -> Option<(i32, i32)> {
        None
    }
    fn push_live_activity(&self, _entry: LiveActivityEntry) {}
    fn finish_live_activity(&self, _task_id: &str) {}
    fn ingest_im_notification(&self, _app_id: &str, _title: &str, _body: &str) {}
    fn ingest_im_notification_ex(
        &self,
        app_id: &str,
        _app_name: &str,
        title: &str,
        body: &str,
        _emit_alert: bool,
    ) {
        self.ingest_im_notification(app_id, title, body);
    }
    fn ingest_im_window_flash(&self, _hwnd: isize, _app_id_or_exe: &str, _title: &str) {}
    fn sync_wireless_devices(&self, _devices: Vec<shell_island_sense::RawWirelessDevice>) {}
    fn mail_account_summaries(&self) -> Vec<MailAccountSummary> {
        Vec::new()
    }
    fn upsert_mail_account(
        &self,
        _config: MailAccountConfig,
        _password: String,
    ) -> Result<(), String> {
        Err("NanoIsland hub unavailable".to_owned())
    }
    fn delete_mail_account(&self, _account_id: &str) {}
    fn sync_mail_now(&self) {}
    fn calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
        Vec::new()
    }
    #[allow(clippy::too_many_arguments)]
    fn upsert_calendar_account(
        &self,
        _account_id: String,
        _label: String,
        _provider: CalendarProviderKind,
        _endpoint_url: String,
        _username: String,
        _password: String,
    ) -> Result<(), String> {
        Err("NanoIsland hub unavailable".to_owned())
    }
    fn delete_calendar_account(&self, _account_id: &str) {}
    fn sync_calendar_now(&self) {}
    fn ai_account_summaries(&self) -> Vec<AiAccountSummary> {
        Vec::new()
    }
    #[allow(clippy::too_many_arguments)]
    fn upsert_ai_account(
        &self,
        _account_id: String,
        _label: String,
        _provider: AiProviderKind,
        _endpoint_url: String,
        _api_key: String,
        _pin_on_resident_bar: bool,
    ) -> Result<(), String> {
        Err("NanoIsland hub unavailable".to_owned())
    }
    fn delete_ai_account(&self, _account_id: &str) {}
    fn sync_ai_now(&self) {}
    fn shutdown(&self);
}

impl ShellRuntime {
    /// Returns a cloned snapshot of persisted `NanoIslandPreferences`.
    pub fn island_preferences(&self) -> NanoIslandPreferences {
        self.stores.settings_store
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
        OnceLock::get(&self.island_hooks).is_some_and(|hooks| hooks.is_visible_for_hud())
    }

    /// Registers the NanoIsland Rune `AppHandle`.
    pub fn register_island_handle(&self, handle: rune::AppHandle<NanoIslandState>) {
        let _ = self.windows.island_handle.set(handle);
    }

    /// Registers the concrete `Arc<Mutex<NanoIslandController>>` as type-erased `Any`.
    pub fn register_island_controller(&self, ctrl: Arc<dyn std::any::Any + Send + Sync>) {
        let _ = self.hooks.island_controller.set(ctrl);
    }

    /// Registers the runtime hooks bridging `ShellRuntime` to `NanoIslandController`.
    pub fn register_island_hooks(&self, hooks: Arc<dyn IslandRuntimeHooks>) {
        let _ = self.island_hooks.set(hooks);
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
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            return hooks.all_island_hwnds();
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
        OnceLock::get(&self.island_hooks)
            .and_then(|hooks| hooks.top_edge_exclusion_x_px(monitor_hmon))
    }

    /// Toggles NanoIsland visibility/expansion from the global `ToggleIsland` shortcut.
    pub fn toggle_nano_island(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.toggle();
        }
    }

    /// Hot-syncs the latest persisted `Preferences.island` into `NanoIslandController`.
    pub fn sync_island_preferences(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            let prefs = self.island_preferences();
            hooks.sync_preferences(&prefs);
        }
    }

    /// Live-previews NanoIsland scale (`80..=140`) without writing to disk (`None` restores saved).
    pub fn preview_island_scale(&self, scale_percent: Option<u32>) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.preview_scale(scale_percent);
        }
    }

    /// Synchronizes global dark/light theme, Reduce Transparency, Reduce Motion, and locale.
    pub fn sync_island_appearance(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.sync_appearance();
        }
    }

    /// Recalls all detached floating NanoIsland windows back into the main island and persists.
    pub fn recall_all_detached_islands(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.recall_all_detached();
        } else {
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
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.push_media(media);
        }
    }

    /// Pushes a raw GSMTC playback snapshot through NanoIsland's source filter, dominant color
    /// extractor, and local/online lyrics pipeline.
    pub fn push_island_media_snapshot(&self, media: crate::os_services::MediaPlaybackSnapshot) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.push_media_snapshot(media);
        }
    }

    /// Synchronizes live master audio volume/mute into NanoIsland's inline media bar.
    pub fn push_island_media_volume(&self, volume_01: f32, muted: bool) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.push_media_volume(volume_01, muted);
        }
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
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.clear_media();
        }
    }

    /// Pushes a synchronized `.lrc` lyric line into NanoIsland (no-op when disabled).
    pub fn push_island_lyric(&self, lyric: Option<String>) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.push_lyric(lyric);
        }
    }

    /// Pushes live network throughput `(down_kbps, up_kbps)` into NanoIsland (no-op when disabled).
    pub fn push_island_network(&self, down_kbps: f32, up_kbps: f32) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.push_network(down_kbps, up_kbps);
        }
    }

    /// Routes a transient system HUD notification into NanoIsland; returns `true` if handled.
    pub fn push_island_hud(
        &self,
        kind: IslandHudKind,
        title: String,
        detail: String,
        level_01: Option<f32>,
    ) -> bool {
        let Some(hooks) = OnceLock::get(&self.island_hooks) else {
            return false;
        };
        hooks.push_hud(IslandSystemHudActivity {
            kind,
            title,
            detail,
            level_01,
            expires_in_secs: 2.6,
        })
    }

    /// Notifies NanoIsland that monitor topology or DPI layout changed.
    pub fn notify_island_display_changed(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.on_display_topology_changed();
        }
    }

    /// Notifies NanoIsland that the cursor moved onto a different monitor (Follow-Cursor policy).
    pub fn notify_island_cursor_monitor_changed(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.on_cursor_monitor_changed();
        }
    }

    /// Triggers a 1-minute OLED burn-in mitigation pixel-shift step inside NanoIsland.
    pub fn notify_island_oled_shift_tick(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.on_oled_shift_tick();
        }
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
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.on_cursor_poller_tick(cursor_px, mouse_pressed_edge, now_ms);
        }
    }

    /// Notifies NanoIsland that an external (non-NanoDock) foreground window took focus.
    /// Fast-paths with a single atomic load when NanoIsland has no live HWND.
    #[inline]
    pub fn notify_island_external_foreground_changed(&self) {
        if self.island_hwnd() == 0 {
            return;
        }
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.on_external_foreground_changed();
        }
    }

    /// Propagates live fullscreen & maximized monitor lists to NanoIsland avoidance policy.
    pub fn sync_island_ecology(&self, fullscreen_monitors: &[isize], maximized_monitors: &[isize]) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.sync_ecology(fullscreen_monitors, maximized_monitors);
        }
    }

    /// Registers a stateless widget-controller bridge that synchronizes mounted/detached
    /// NanoIsland `.rn` plugins whenever preferences change (avoids module cycles in tests).
    pub fn register_island_plugin_mounts_sync_fn(f: fn(&ShellRuntime)) {
        let _ = ISLAND_PLUGIN_MOUNTS_SYNC_FN.set(f);
    }

    /// Reconciles live mounted/detached NanoIsland `.rn` plugin instances inside the widget
    /// worker against the latest persisted `Preferences.island`.
    pub fn sync_island_plugin_mounts(&self) {
        if let Some(f) = OnceLock::get(&ISLAND_PLUGIN_MOUNTS_SYNC_FN) {
            f(self);
        }
    }

    /// Refreshes mounted & detached NanoIsland plugin widget trees after worker updates.
    pub fn sync_island_widget_trees(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.sync_widget_trees();
        }
    }

    /// Pushes or updates a real-time ecosystem Live Activity ring inside NanoIsland.
    #[allow(dead_code)]
    pub fn push_island_live_activity(&self, entry: LiveActivityEntry) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.push_live_activity(entry);
        }
    }

    /// Marks an ecosystem Live Activity task finished and removes its ring from NanoIsland.
    #[allow(dead_code)]
    pub fn finish_island_live_activity(&self, task_id: &str) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.finish_live_activity(task_id);
        }
    }

    /// Feeds a WPN IM notification into NanoIsland's Sense IM micro-alert monitor.
    #[allow(dead_code)]
    pub fn ingest_island_im_notification(&self, app_id: &str, title: &str, body: &str) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.ingest_im_notification(app_id, title, body);
        }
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
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.ingest_im_notification_ex(app_id, app_name, title, body, emit_alert);
        }
    }

    /// Feeds a Win32 `HSHELL_FLASH` window flash event into NanoIsland's IM monitor.
    pub fn ingest_island_im_window_flash(&self, hwnd: isize, app_id_or_exe: &str, title: &str) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.ingest_im_window_flash(hwnd, app_id_or_exe, title);
        }
    }

    /// Synchronizes WinRT Bluetooth peripherals discovered by `OsServicesHub` into NanoIsland.
    pub fn sync_island_wireless_devices(
        &self,
        devices: Vec<shell_island_sense::RawWirelessDevice>,
    ) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.sync_wireless_devices(devices);
        }
    }

    /// Returns non-secret summaries of configured IMAP mail accounts in NanoIsland.
    pub fn island_mail_account_summaries(&self) -> Vec<MailAccountSummary> {
        OnceLock::get(&self.island_hooks)
            .map(|hooks| hooks.mail_account_summaries())
            .unwrap_or_default()
    }

    /// Creates or updates a NanoIsland IMAP mail account and triggers sync.
    pub fn island_upsert_mail_account(
        &self,
        config: MailAccountConfig,
        password: String,
    ) -> Result<(), String> {
        OnceLock::get(&self.island_hooks)
            .ok_or_else(|| "NanoIsland hub unavailable".to_owned())?
            .upsert_mail_account(config, password)
    }

    /// Deletes a NanoIsland IMAP mail account and its stored credential.
    pub fn island_delete_mail_account(&self, account_id: &str) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.delete_mail_account(account_id);
        }
    }

    /// Triggers an immediate IMAP sync across configured mail accounts.
    pub fn island_sync_mail_now(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.sync_mail_now();
        }
    }

    /// Returns non-secret summaries of configured remote calendar accounts in NanoIsland.
    pub fn island_calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
        OnceLock::get(&self.island_hooks)
            .map(|hooks| hooks.calendar_account_summaries())
            .unwrap_or_default()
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
        OnceLock::get(&self.island_hooks)
            .ok_or_else(|| "NanoIsland hub unavailable".to_owned())?
            .upsert_calendar_account(account_id, label, provider, endpoint_url, username, password)
    }

    /// Deletes a NanoIsland remote calendar account and its stored credential.
    pub fn island_delete_calendar_account(&self, account_id: &str) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.delete_calendar_account(account_id);
        }
    }

    /// Triggers an immediate sync across configured calendar sources.
    pub fn island_sync_calendar_now(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.sync_calendar_now();
        }
    }

    /// Returns non-secret summaries of configured AI quota accounts in NanoIsland.
    pub fn island_ai_account_summaries(&self) -> Vec<AiAccountSummary> {
        OnceLock::get(&self.island_hooks)
            .map(|hooks| hooks.ai_account_summaries())
            .unwrap_or_default()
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
        OnceLock::get(&self.island_hooks)
            .ok_or_else(|| "NanoIsland hub unavailable".to_owned())?
            .upsert_ai_account(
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
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.delete_ai_account(account_id);
        }
    }

    /// Triggers an immediate quota refresh across configured AI accounts.
    pub fn island_sync_ai_now(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.sync_ai_now();
        }
    }

    /// Cleanly tears down main and detached NanoIsland windows during shell exit.
    pub fn shutdown_nano_island(&self) {
        if let Some(hooks) = OnceLock::get(&self.island_hooks) {
            hooks.shutdown();
        }
    }
}
