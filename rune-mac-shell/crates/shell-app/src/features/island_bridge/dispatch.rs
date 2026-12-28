//! Strongly-typed NanoIsland lifecycle, `FeatureRegistry` mounting, and runtime dispatch
//! helpers (zero `dyn Any`, zero `OnceLock` hook slots on `ShellRuntime`).

use std::sync::{Arc, Mutex, PoisonError, Weak};

use feat_island::{
    ISLAND_FEATURE_ID, IslandEcologySnapshot, IslandFeature, IslandHostBridge, IslandHostHandle,
    IslandLaunchOptions, IslandMediaSnapshot, IslandPluginRegistry, IslandSnapshotCache,
    NanoIslandController, build_island_app as crate_build_island_app,
    build_island_window_spec as crate_build_island_window_spec, register_gallery_island_ui,
    wire_callbacks_and_hooks as crate_wire_callbacks_and_hooks,
};
pub use feat_island::{
    IslandHudKind, IslandMediaActivity, IslandSystemHudActivity, NanoIslandState,
    format_volume_hud_payload,
};
use nano_config::NanoIslandPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::{FeatureRegistry, SettingsContributor, ShellFeature};
use rune::{AnyWindowSpec, App, AppHandle};
use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    LiveActivityEntry, MailAccountConfig, MailAccountSummary,
};
use shell_island_sense::RawWirelessDevice;

use crate::os_services::MediaPlaybackSnapshot;
use crate::state::ShellRuntime;

use super::bridge::{ShellRuntimeIslandBridge, core_audio_backend};

static ACTIVE_ISLAND_HANDLE: Mutex<Option<Weak<IslandHostHandle>>> = Mutex::new(None);
static ACTIVE_ISLAND_FEATURE: Mutex<Option<Arc<IslandFeature>>> = Mutex::new(None);

/// Strongly-typed controller wrapper stored in `ShellHostBundle`.
pub type IslandControllerHandle = Arc<Mutex<NanoIslandController>>;

#[must_use]
pub fn new_island_controller(is_headless: bool) -> IslandControllerHandle {
    let controller = if is_headless {
        NanoIslandController::new(true)
    } else {
        NanoIslandController::new_with_backends(
            false,
            core_audio_backend(),
            Arc::new(IslandPluginRegistry::new()),
            Arc::new(IslandSnapshotCache::new()),
        )
    };
    Arc::new(Mutex::new(controller))
}

/// Resolves the live strongly-typed [`IslandHostHandle`], if initialized.
#[must_use]
pub fn active_island_handle() -> Option<Arc<IslandHostHandle>> {
    ACTIVE_ISLAND_HANDLE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .and_then(Weak::upgrade)
}

fn register_island_feature(registry: &FeatureRegistry, feature: &Arc<IslandFeature>) {
    let _ = registry.register_feature(Arc::clone(feature) as Arc<dyn ShellFeature>);
    let _ = registry.register_settings_contributor(
        ISLAND_FEATURE_ID,
        Arc::clone(feature) as Arc<dyn SettingsContributor>,
    );
}

/// Builds the NanoIsland Rune [`App`] and eagerly registers the Gallery Island UI hooks so
/// headless `--snap` and live Gallery sessions always render the full 14-card workbench.
pub fn build_island_app(
    is_headless: bool,
    launch_opts: &IslandLaunchOptions,
    initial_locale: UiLocale,
    initial_prefs: &NanoIslandPreferences,
) -> (App<NanoIslandState>, AppHandle<NanoIslandState>, (f32, f32)) {
    register_gallery_island_ui();
    crate_build_island_app(is_headless, launch_opts, initial_locale, initial_prefs)
}

/// Builds the `"nano_island"` Rune [`AnyWindowSpec`].
pub fn build_island_window_spec(
    island_app: App<NanoIslandState>,
    is_headless: bool,
    launch_opts: &IslandLaunchOptions,
    island_size_dip: (f32, f32),
    runtime: &Arc<ShellRuntime>,
    controller: &IslandControllerHandle,
) -> AnyWindowSpec {
    let bridge: Arc<dyn IslandHostBridge> = Arc::new(ShellRuntimeIslandBridge::new(runtime));
    crate_build_island_window_spec(
        island_app,
        is_headless,
        launch_opts,
        island_size_dip,
        &bridge,
        controller,
    )
}

/// Wires live NanoIsland callbacks, stores the strongly-typed [`IslandHostHandle`], and
/// mounts [`IslandFeature`] onto `runtime.feature_registry` (zero `dyn Any` / `OnceLock`).
pub fn wire_island_callbacks_and_hooks(
    is_headless: bool,
    runtime: &Arc<ShellRuntime>,
    island_handle: &AppHandle<NanoIslandState>,
    controller: &IslandControllerHandle,
) -> Arc<IslandHostHandle> {
    register_gallery_island_ui();
    let bridge: Arc<dyn IslandHostBridge> = Arc::new(ShellRuntimeIslandBridge::new(runtime));
    let host_handle = crate_wire_callbacks_and_hooks(is_headless, &bridge, island_handle, controller);
    if let Ok(mut slot) = ACTIVE_ISLAND_HANDLE.lock() {
        *slot = Some(Arc::downgrade(&host_handle));
    }
    let feature = Arc::new(IslandFeature::with_registry(
        host_handle.plugin_registry(),
        host_handle.snapshot_cache(),
    ));
    feature.bind_host_handle(Arc::clone(&host_handle));
    register_island_feature(&runtime.feature_registry, &feature);
    if let Ok(mut slot) = ACTIVE_ISLAND_FEATURE.lock() {
        *slot = Some(feature);
    }
    host_handle
}

/// Maps `os_services::MediaPlaybackSnapshot` into [`IslandMediaSnapshot`].
#[must_use]
pub fn map_media_snapshot(media: MediaPlaybackSnapshot) -> IslandMediaSnapshot {
    IslandMediaSnapshot {
        active: media.active,
        is_playing: media.is_playing,
        title: media.title,
        artist: media.artist,
        album: media.album,
        app_id: media.app_id,
        can_prev: media.can_prev,
        can_next: media.can_next,
        can_toggle: media.can_toggle,
        thumbnail_rgba: media.thumbnail_rgba,
        position_ms: media.position_ms,
        duration_ms: media.duration_ms,
        timeline_updated_unix_ms: media.timeline_updated_unix_ms,
    }
}

pub fn is_visible_for_hud() -> bool {
    active_island_handle().is_some_and(|h| h.is_visible_for_hud())
}

pub fn all_island_hwnds() -> Option<Vec<isize>> {
    active_island_handle().map(|h| h.all_island_hwnds())
}

pub fn top_edge_exclusion_x_px(monitor_hmon: isize) -> Option<(i32, i32)> {
    active_island_handle().and_then(|h| h.top_edge_exclusion_x_px(monitor_hmon))
}

pub fn toggle() {
    if let Some(h) = active_island_handle() {
        h.toggle();
    }
}

pub fn sync_preferences(prefs: &NanoIslandPreferences) {
    if let Some(h) = active_island_handle() {
        h.sync_preferences(prefs);
    }
}

pub fn preview_scale(scale_percent: Option<u32>) {
    if let Some(h) = active_island_handle() {
        h.preview_scale(scale_percent);
    }
}

pub fn sync_appearance() {
    if let Some(h) = active_island_handle() {
        h.sync_appearance();
    }
}

pub fn recall_all_detached() -> bool {
    if let Some(h) = active_island_handle() {
        h.recall_all_detached();
        true
    } else {
        false
    }
}

pub fn push_media(media: IslandMediaActivity) {
    if let Some(h) = active_island_handle() {
        h.push_media(media);
    }
}

pub fn push_media_snapshot(media: MediaPlaybackSnapshot) {
    if let Some(h) = active_island_handle() {
        h.push_media_snapshot(map_media_snapshot(media));
    }
}

pub fn push_media_volume(volume_01: f32, muted: bool) {
    if let Some(h) = active_island_handle() {
        h.push_media_volume(volume_01, muted);
    }
}

pub fn clear_media() {
    if let Some(h) = active_island_handle() {
        h.clear_media();
    }
}

pub fn push_lyric(lyric: Option<String>) {
    if let Some(h) = active_island_handle() {
        h.push_lyric(lyric);
    }
}

pub fn push_network(down_kbps: f32, up_kbps: f32) {
    if let Some(h) = active_island_handle() {
        h.push_network(down_kbps, up_kbps);
    }
}

pub fn push_hud(
    kind: IslandHudKind,
    title: String,
    detail: String,
    level_01: Option<f32>,
) -> bool {
    let Some(h) = active_island_handle() else {
        return false;
    };
    h.push_hud(IslandSystemHudActivity {
        kind,
        title,
        detail,
        level_01,
        expires_in_secs: 2.6,
    })
}

pub fn on_display_topology_changed() {
    if let Some(h) = active_island_handle() {
        h.on_display_topology_changed();
    }
}

pub fn on_cursor_monitor_changed() {
    if let Some(h) = active_island_handle() {
        h.on_cursor_monitor_changed();
    }
}

pub fn on_oled_shift_tick() {
    if let Some(h) = active_island_handle() {
        h.on_oled_shift_tick();
    }
}

pub fn on_cursor_poller_tick(
    cursor_px: Option<(i32, i32)>,
    mouse_pressed_edge: bool,
    now_ms: u64,
) {
    if let Some(h) = active_island_handle() {
        h.on_cursor_poller_tick(cursor_px, mouse_pressed_edge, now_ms);
    }
}

pub fn on_external_foreground_changed() {
    if let Some(h) = active_island_handle() {
        h.on_external_foreground_changed();
    }
}

pub fn sync_ecology(
    fullscreen_monitors: &[isize],
    maximized_monitors: &[isize],
    covering_apps: &[shell_win32::MonitorCoveringApp],
    discovered_game_exes: &[String],
    foreground_monitor: Option<isize>,
) {
    if let Some(h) = active_island_handle() {
        h.sync_ecology(IslandEcologySnapshot {
            fullscreen_monitors: fullscreen_monitors.to_vec(),
            maximized_monitors: maximized_monitors.to_vec(),
            covering_apps: covering_apps.to_vec(),
            discovered_game_exes: discovered_game_exes.to_vec(),
            foreground_monitor,
        });
    }
}

pub fn sync_widget_trees() {
    if let Some(h) = active_island_handle() {
        h.sync_widget_trees();
    }
}

pub fn push_live_activity(entry: LiveActivityEntry) {
    if let Some(h) = active_island_handle() {
        h.push_live_activity(entry);
    }
}

pub fn finish_live_activity(task_id: &str) {
    if let Some(h) = active_island_handle() {
        h.finish_live_activity(task_id);
    }
}

pub fn ingest_im_notification(app_id: &str, title: &str, body: &str) {
    if let Some(h) = active_island_handle() {
        h.ingest_im_notification(app_id, title, body);
    }
}

pub fn ingest_im_notification_ex(
    app_id: &str,
    app_name: &str,
    title: &str,
    body: &str,
    emit_alert: bool,
) {
    if let Some(h) = active_island_handle() {
        h.ingest_im_notification_ex(app_id, app_name, title, body, emit_alert);
    }
}

pub fn ingest_im_window_flash(hwnd: isize, app_id_or_exe: &str, title: &str) {
    if let Some(h) = active_island_handle() {
        h.ingest_im_window_flash(hwnd, app_id_or_exe, title);
    }
}

pub fn notify_im_window_topology_changed() {
    if let Some(h) = active_island_handle() {
        h.notify_im_window_topology_changed();
    }
}

pub fn sync_wireless_devices(devices: Vec<RawWirelessDevice>) {
    if let Some(h) = active_island_handle() {
        h.sync_wireless_devices(devices);
    }
}

pub fn mail_account_summaries() -> Vec<MailAccountSummary> {
    active_island_handle()
        .map(|h| h.mail_account_summaries())
        .unwrap_or_default()
}

pub fn upsert_mail_account(config: MailAccountConfig, password: String) -> Result<(), String> {
    active_island_handle()
        .ok_or_else(|| "NanoIsland hub unavailable".to_owned())?
        .upsert_mail_account(config, password)
}

pub fn delete_mail_account(account_id: &str) {
    if let Some(h) = active_island_handle() {
        h.delete_mail_account(account_id);
    }
}

pub fn sync_mail_now() {
    if let Some(h) = active_island_handle() {
        h.sync_mail_now();
    }
}

pub fn calendar_account_summaries() -> Vec<CalendarAccountSummary> {
    active_island_handle()
        .map(|h| h.calendar_account_summaries())
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_calendar_account(
    account_id: String,
    label: String,
    provider: CalendarProviderKind,
    endpoint_url: String,
    username: String,
    password: String,
) -> Result<(), String> {
    active_island_handle()
        .ok_or_else(|| "NanoIsland hub unavailable".to_owned())?
        .upsert_calendar_account(account_id, label, provider, endpoint_url, username, password)
}

pub fn delete_calendar_account(account_id: &str) {
    if let Some(h) = active_island_handle() {
        h.delete_calendar_account(account_id);
    }
}

pub fn sync_calendar_now() {
    if let Some(h) = active_island_handle() {
        h.sync_calendar_now();
    }
}

pub fn ai_account_summaries() -> Vec<AiAccountSummary> {
    active_island_handle()
        .map(|h| h.ai_account_summaries())
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_ai_account(
    account_id: String,
    label: String,
    provider: AiProviderKind,
    endpoint_url: String,
    api_key: String,
    pin_on_resident_bar: bool,
) -> Result<(), String> {
    active_island_handle()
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

pub fn delete_ai_account(account_id: &str) {
    if let Some(h) = active_island_handle() {
        h.delete_ai_account(account_id);
    }
}

pub fn sync_ai_now() {
    if let Some(h) = active_island_handle() {
        h.sync_ai_now();
    }
}

pub fn rebind_audio_default_endpoint() {
    if let Some(h) = active_island_handle() {
        h.rebind_audio_default_endpoint();
    }
}

pub fn shutdown() {
    if let Some(h) = active_island_handle() {
        h.shutdown();
    }
    if let Ok(mut slot) = ACTIVE_ISLAND_HANDLE.lock() {
        *slot = None;
    }
    if let Ok(mut slot) = ACTIVE_ISLAND_FEATURE.lock() {
        *slot = None;
    }
}
