//! Zero-overhead stubs used when `shell-app` is compiled with `--no-default-features`
//! (without `feat-island`).

use nano_config::NanoIslandPreferences;
use nano_i18n::UiLocale;
use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    LiveActivityEntry, MailAccountConfig, MailAccountSummary,
};
use shell_island_sense::RawWirelessDevice;

use crate::os_services::MediaPlaybackSnapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandHudKind {
    Volume,
    DriveInserted,
    BluetoothBattery,
}

#[derive(Clone, Debug, Default)]
pub struct IslandMediaActivity;

#[derive(Clone, Debug)]
pub struct IslandSystemHudActivity {
    pub kind: IslandHudKind,
    pub title: String,
    pub detail: String,
    pub level_01: Option<f32>,
}

#[must_use]
pub fn format_volume_hud_payload(
    _level: u8,
    _muted: bool,
    _locale: UiLocale,
) -> IslandSystemHudActivity {
    IslandSystemHudActivity {
        kind: IslandHudKind::Volume,
        title: String::new(),
        detail: String::new(),
        level_01: None,
    }
}

pub fn is_visible_for_hud() -> bool {
    false
}

pub fn all_island_hwnds() -> Option<Vec<isize>> {
    None
}

pub fn top_edge_exclusion_x_px(_monitor_hmon: isize) -> Option<(i32, i32)> {
    None
}

pub fn toggle() {}
pub fn sync_preferences(_prefs: &NanoIslandPreferences) {}
pub fn preview_scale(_scale_percent: Option<u32>) {}
pub fn sync_appearance() {}

pub fn recall_all_detached() -> bool {
    false
}

pub fn push_media(_media: IslandMediaActivity) {}
pub fn push_media_snapshot(_media: MediaPlaybackSnapshot) {}
pub fn push_media_volume(_volume_01: f32, _muted: bool) {}
pub fn clear_media() {}
pub fn push_lyric(_lyric: Option<String>) {}
pub fn push_network(_down_kbps: f32, _up_kbps: f32) {}

pub fn push_hud(
    _kind: IslandHudKind,
    _title: String,
    _detail: String,
    _level_01: Option<f32>,
) -> bool {
    false
}

pub fn on_display_topology_changed() {}
pub fn on_cursor_monitor_changed() {}
pub fn on_oled_shift_tick() {}
pub fn on_cursor_poller_tick(
    _cursor_px: Option<(i32, i32)>,
    _mouse_pressed_edge: bool,
    _now_ms: u64,
) {
}
pub fn on_external_foreground_changed() {}
pub fn sync_ecology(
    _fullscreen_monitors: &[isize],
    _maximized_monitors: &[isize],
    _covering_apps: &[shell_win32::MonitorCoveringApp],
    _discovered_game_exes: &[String],
    _foreground_monitor: Option<isize>,
) {
}
pub fn sync_widget_trees() {}
pub fn push_live_activity(_entry: LiveActivityEntry) {}
pub fn finish_live_activity(_task_id: &str) {}
pub fn ingest_im_notification(_app_id: &str, _title: &str, _body: &str) {}
pub fn ingest_im_notification_ex(
    _app_id: &str,
    _app_name: &str,
    _title: &str,
    _body: &str,
    _emit_alert: bool,
) {
}
pub fn ingest_im_window_flash(_hwnd: isize, _app_id_or_exe: &str, _title: &str) {}
pub fn notify_im_window_topology_changed() {}
pub fn sync_wireless_devices(_devices: Vec<RawWirelessDevice>) {}
pub fn mail_account_summaries() -> Vec<MailAccountSummary> {
    Vec::new()
}
pub fn upsert_mail_account(_config: MailAccountConfig, _password: String) -> Result<(), String> {
    Err("NanoIsland feature disabled".to_owned())
}
pub fn delete_mail_account(_account_id: &str) {}
pub fn sync_mail_now() {}
pub fn calendar_account_summaries() -> Vec<CalendarAccountSummary> {
    Vec::new()
}
#[allow(clippy::too_many_arguments)]
pub fn upsert_calendar_account(
    _account_id: String,
    _label: String,
    _provider: CalendarProviderKind,
    _endpoint_url: String,
    _username: String,
    _password: String,
) -> Result<(), String> {
    Err("NanoIsland feature disabled".to_owned())
}
pub fn delete_calendar_account(_account_id: &str) {}
pub fn sync_calendar_now() {}
pub fn ai_account_summaries() -> Vec<AiAccountSummary> {
    Vec::new()
}
#[allow(clippy::too_many_arguments)]
pub fn upsert_ai_account(
    _account_id: String,
    _label: String,
    _provider: AiProviderKind,
    _endpoint_url: String,
    _api_key: String,
    _pin_on_resident_bar: bool,
) -> Result<(), String> {
    Err("NanoIsland feature disabled".to_owned())
}
pub fn delete_ai_account(_account_id: &str) {}
pub fn sync_ai_now() {}
pub fn rebind_audio_default_endpoint() {}
pub fn shutdown() {}
