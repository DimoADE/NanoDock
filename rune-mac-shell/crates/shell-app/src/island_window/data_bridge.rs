//! Zero-redundancy event-driven data bridge connecting existing `OsServicesHub`, `finder::status`,
//! `VolumeHud`, and `DesktopWidgetsController` (`WidgetRuntimeHandle`) to NanoIsland.

use shell_ui::UiLocale;
use shell_ui::island::{
    IslandHudKind, IslandMediaActivity, IslandPluginCard, IslandSystemHudActivity,
};
use shell_widget_ir::{CallbackToken, WidgetSize};
#[cfg(test)]
use shell_win32::NanoIslandPreferences;

use crate::os_services::MediaPlaybackSnapshot;
use crate::state::ShellRuntime;

/// Returns `true` when NanoIsland owns transient system HUD notifications, suppressing duplicate
/// standalone floating `VolumeHud` popups.
#[cfg(test)]
#[inline]
pub(crate) const fn should_suppress_legacy_volume_hud(prefs: &NanoIslandPreferences) -> bool {
    prefs.enabled && prefs.show_system_hud
}

/// Converts a live `OsServicesHub` [`MediaPlaybackSnapshot`] and optional synced `.lrc` line into
/// an [`IslandMediaActivity`]. Returns `None` when no media session is active.
pub(crate) fn media_snapshot_to_island_activity(
    snap: &MediaPlaybackSnapshot,
    lyric_line: &str,
) -> Option<IslandMediaActivity> {
    if !snap.active && snap.title.trim().is_empty() && snap.artist.trim().is_empty() {
        return None;
    }
    let thumbnail = snap
        .thumbnail_rgba
        .as_ref()
        .and_then(|(w, h, rgba)| {
            if *w > 0 && *h > 0 && rgba.len() == (*w as usize) * (*h as usize) * 4 {
                Some(rune::Pixels::from_rgba(*w, *h, rgba.clone()))
            } else {
                None
            }
        });
    let audio_levels = if snap.is_playing {
        [0.64, 0.92, 0.74, 0.48]
    } else {
        [0.24, 0.24, 0.24, 0.24]
    };
    Some(IslandMediaActivity {
        playing: snap.is_playing,
        title: snap.title.clone(),
        artist: snap.artist.clone(),
        album: snap.album.clone(),
        lyric_line: lyric_line.trim().to_owned(),
        progress_01: 0.0,
        elapsed_secs: 0,
        duration_secs: 0,
        thumbnail,
        audio_levels,
    })
}

/// Builds a localized Volume HUD payload for NanoIsland.
pub(crate) fn format_volume_hud_payload(
    level: u8,
    muted: bool,
    locale: UiLocale,
) -> IslandSystemHudActivity {
    let pct = level.min(100);
    let title = match (muted, locale) {
        (true, UiLocale::EnUs) => "Muted".to_owned(),
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => "已靜音".to_owned(),
        (true, UiLocale::ZhCn) => "已静音".to_owned(),
        (false, UiLocale::EnUs) => "Volume".to_owned(),
        (false, _) => "音量".to_owned(),
    };
    let detail = if muted {
        match locale {
            UiLocale::EnUs => "Audio output muted".to_owned(),
            UiLocale::ZhTw | UiLocale::ZhHk => "系統音訊已靜音".to_owned(),
            UiLocale::ZhCn => "系统音频已静音".to_owned(),
        }
    } else {
        format!("{pct}%")
    };
    IslandSystemHudActivity {
        kind: IslandHudKind::Volume,
        title,
        detail,
        level_01: Some(if muted { 0.0 } else { f32::from(pct) / 100.0 }),
        expires_in_secs: 2.4,
    }
}

/// Returns `(localized_title, fallback_summary, accent_rgb)` for a NanoIsland widget plugin ID.
pub(crate) fn plugin_metadata(widget_id: &str, locale: UiLocale) -> (String, String, [u8; 3]) {
    let is_en = matches!(locale, UiLocale::EnUs);
    let is_tw = matches!(locale, UiLocale::ZhTw | UiLocale::ZhHk);
    match widget_id.trim().to_ascii_lowercase().as_str() {
        "desk_hub" => (
            if is_en {
                "Media Hub"
            } else if is_tw {
                "媒體中樞"
            } else {
                "媒体中枢"
            }
            .to_owned(),
            if is_en {
                "Media playback & audio"
            } else if is_tw {
                "媒體播放與音訊控制"
            } else {
                "媒体播放与音频控制"
            }
            .to_owned(),
            [255, 55, 95],
        ),
        "focus_pomodoro" => (
            if is_en {
                "Pomodoro"
            } else if is_tw {
                "番茄鐘"
            } else {
                "番茄钟"
            }
            .to_owned(),
            if is_en { "25:00 Focus" } else { "25:00 专注计时" }.to_owned(),
            [255, 69, 58],
        ),
        "weather_air" => (
            if is_en {
                "Weather"
            } else if is_tw {
                "天氣"
            } else {
                "天气"
            }
            .to_owned(),
            if is_en { "Live forecast" } else { "实时天气与空气" }.to_owned(),
            [90, 200, 250],
        ),
        "system_pulse" => (
            if is_en {
                "System Pulse"
            } else if is_tw {
                "系統脈動"
            } else {
                "系统脉搏"
            }
            .to_owned(),
            if is_en { "CPU & Memory" } else { "CPU 与内存负载" }.to_owned(),
            [48, 209, 88],
        ),
        other => (
            other.replace('_', " "),
            if is_en { "Custom plugin" } else { "自定义小组件" }.to_owned(),
            [191, 90, 242],
        ),
    }
}

/// Builds mounted [`IslandPluginCard`] snapshots by querying the existing
/// [`crate::widgets::DesktopWidgetsController`] (`WidgetRuntimeHandle`), reusing live or preview
/// `WidgetTree` outputs without creating a second worker thread.
pub(crate) fn build_plugin_cards_for_island(
    mounted_ids: &[String],
    runtime: &ShellRuntime,
    locale: UiLocale,
) -> Vec<IslandPluginCard> {
    let widgets_ctrl = crate::widgets::resolve_widgets_controller(runtime);
    let mut cards = Vec::with_capacity(mounted_ids.len());
    for raw_id in mounted_ids {
        let widget_id = raw_id.trim();
        if widget_id.is_empty() {
            continue;
        }
        let (title, summary, accent_rgb) = plugin_metadata(widget_id, locale);
        let (tree_compact, tree_expanded, tree_vertical, tree_detached) =
            if let Some(ref ctrl_arc) = widgets_ctrl
                && let Ok(ctrl) = ctrl_arc.try_lock()
            {
                (
                    ctrl.resolve_island_plugin_tree(widget_id, WidgetSize::IslandCompact, locale),
                    ctrl.resolve_island_plugin_tree(widget_id, WidgetSize::IslandExpanded, locale),
                    ctrl.resolve_island_plugin_tree(widget_id, WidgetSize::IslandVertical, locale),
                    ctrl.resolve_island_plugin_tree(widget_id, WidgetSize::IslandDetached, locale),
                )
            } else {
                (None, None, None, None)
            };
        cards.push(IslandPluginCard {
            widget_id: widget_id.to_owned(),
            title,
            summary,
            accent_rgb,
            tree_compact,
            tree_expanded,
            tree_vertical,
            tree_detached,
        });
    }
    cards
}

/// Routes a NanoIsland widget interactive [`CallbackToken`] directly back to the shared
/// `WidgetRuntimeHandle` owned by [`crate::widgets::DesktopWidgetsController`].
pub(crate) fn dispatch_island_widget_action(token: CallbackToken, runtime: &ShellRuntime) {
    if let Some(ctrl_arc) = crate::widgets::resolve_widgets_controller(runtime)
        && let Ok(ctrl) = ctrl_arc.lock()
    {
        ctrl.invoke_callback(token);
    }
}
