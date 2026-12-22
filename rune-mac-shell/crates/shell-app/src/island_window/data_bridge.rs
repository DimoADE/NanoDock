//! Zero-redundancy event-driven data bridge connecting existing `OsServicesHub`, `finder::status`,
//! `VolumeHud`, and `DesktopWidgetsController` (`WidgetRuntimeHandle`) to NanoIsland.

use std::collections::HashMap;

use shell_ui::UiLocale;
use shell_ui::island::{
    IslandHudKind, IslandMediaActivity, IslandPluginCard, IslandSystemHudActivity,
};
use shell_widget_ir::{CallbackToken, KeyedWidgetNode, WidgetNode, WidgetSize, WidgetTree};
#[cfg(test)]
use shell_win32::NanoIslandPreferences;

use crate::os_services::MediaPlaybackSnapshot;
use crate::state::ShellRuntime;
use crate::widgets::island_bridge::island_widget_instance_id;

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

#[inline]
fn loc3(locale: UiLocale, en: &'static str, tw: &'static str, cn: &'static str) -> String {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => tw,
        UiLocale::ZhCn => cn,
    }
    .to_owned()
}

/// Returns `(localized_title, fallback_summary, accent_rgb)` for a NanoIsland widget plugin ID.
pub(crate) fn plugin_metadata(widget_id: &str, locale: UiLocale) -> (String, String, [u8; 3]) {
    match widget_id.trim().to_ascii_lowercase().as_str() {
        "desk_hub" => (
            loc3(locale, "Media Hub", "媒體中樞", "媒体中枢"),
            loc3(locale, "Media playback & audio", "媒體播放與音訊控制", "媒体播放与音频控制"),
            [255, 55, 95],
        ),
        "focus_pomodoro" => (
            loc3(locale, "Pomodoro", "番茄鐘", "番茄钟"),
            loc3(locale, "25:00 Focus", "25:00 專注計時", "25:00 专注计时"),
            [255, 69, 58],
        ),
        "weather_air" => (
            loc3(locale, "Weather", "天氣", "天气"),
            loc3(locale, "Live forecast", "即時天氣與空氣", "实时天气与空气"),
            [90, 200, 250],
        ),
        "system_pulse" => (
            loc3(locale, "System Pulse", "系統脈動", "系统脉搏"),
            loc3(locale, "CPU & Memory", "CPU 與記憶體負載", "CPU 与内存负载"),
            [48, 209, 88],
        ),
        "__media__" | "media" => (
            loc3(locale, "Media", "媒體播放", "媒体播放"),
            loc3(locale, "Now playing & lyrics", "正在播放與歌詞", "正在播放与歌词"),
            [255, 55, 95],
        ),
        "__network__" | "network" => (
            loc3(locale, "Network", "網路速率", "网络速率"),
            loc3(locale, "Live throughput", "即時上傳與下載", "实时上传与下载"),
            [10, 132, 255],
        ),
        "__shelf_clip__" => (
            loc3(locale, "Shelf & Clipboard", "置物與剪貼簿", "置物与剪贴板"),
            loc3(locale, "Drop files & clips", "檔案暫存與剪貼簿", "文件暂存与剪贴板"),
            [255, 159, 10],
        ),
        "__mail__" => (
            loc3(locale, "Mail & OTP", "郵箱與驗證碼", "邮箱与验证码"),
            loc3(locale, "Inbox & verification codes", "收件匣與驗證碼", "收件箱与验证码"),
            [88, 86, 214],
        ),
        "__daily__" => (
            loc3(locale, "Daily & Health", "日程與健康", "日程与健康"),
            loc3(locale, "Calendar, todos & rhythm", "日程、待辦與健康", "日程、待办与健康"),
            [48, 209, 88],
        ),
        "__ai__" => (
            loc3(locale, "AI Hub", "AI 中心", "AI 中心"),
            loc3(locale, "Quotas & coding agents", "配額與智慧體狀態", "配额与智能体状态"),
            [175, 82, 222],
        ),
        "__performance__" => (
            loc3(locale, "Performance", "系統效能", "系统性能"),
            loc3(locale, "CPU, GPU & dev ports", "處理器、顯示卡與連接埠", "处理器、显卡与端口"),
            [10, 132, 255],
        ),
        "__devices__" => (
            loc3(locale, "Devices & IM", "外設與訊息", "外设与消息"),
            loc3(locale, "Peripherals, IM & privacy", "無線電量、訊息與隱私", "无线电量、消息与隐私"),
            [52, 199, 89],
        ),
        other => (
            other.trim_matches('_').replace('_', " "),
            loc3(locale, "Custom plugin", "自訂小元件", "自定义小组件"),
            [191, 90, 242],
        ),
    }
}

/// Attempts to build mounted [`IslandPluginCard`] snapshots and a lookup map of expanded widget
/// instance IDs (keyed by lowercased widget ID) without blocking.
///
/// Returns `None` when [`crate::widgets::DesktopWidgetsController`] exists but its mutex is
/// currently contended, signaling callers to keep their live `mounted_cards` instead of
/// overwriting them with empty `None` trees.
pub(crate) fn try_build_plugin_cards_and_ids(
    mounted_ids: &[String],
    runtime: &ShellRuntime,
    locale: UiLocale,
) -> Option<(Vec<IslandPluginCard>, HashMap<String, u64>)> {
    let widgets_ctrl = crate::widgets::resolve_widgets_controller(runtime);
    let ctrl_guard = match widgets_ctrl.as_ref() {
        Some(ctrl_arc) => match ctrl_arc.try_lock() {
            Ok(guard) => Some(guard),
            Err(_) => return None,
        },
        None => None,
    };

    let mut cards = Vec::with_capacity(mounted_ids.len());
    let mut ids = HashMap::with_capacity(mounted_ids.len());
    for raw_id in mounted_ids {
        let widget_id = raw_id.trim();
        if widget_id.is_empty() {
            continue;
        }
        ids.insert(
            widget_id.to_ascii_lowercase(),
            island_widget_instance_id(widget_id, WidgetSize::IslandExpanded),
        );
        let (title, summary, accent_rgb) = plugin_metadata(widget_id, locale);
        let (tree_compact, tree_expanded, tree_vertical, tree_detached) =
            if let Some(ref ctrl) = ctrl_guard {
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
    Some((cards, ids))
}

/// Builds mounted [`IslandPluginCard`] snapshots by querying the existing
/// [`crate::widgets::DesktopWidgetsController`] (`WidgetRuntimeHandle`), reusing live or preview
/// `WidgetTree` outputs without creating a second worker thread.
#[allow(dead_code)]
pub(crate) fn build_plugin_cards_for_island(
    mounted_ids: &[String],
    runtime: &ShellRuntime,
    locale: UiLocale,
) -> Vec<IslandPluginCard> {
    if let Some((cards, _)) = try_build_plugin_cards_and_ids(mounted_ids, runtime, locale) {
        return cards;
    }
    let mut cards = Vec::with_capacity(mounted_ids.len());
    for raw_id in mounted_ids {
        let widget_id = raw_id.trim();
        if widget_id.is_empty() {
            continue;
        }
        let (title, summary, accent_rgb) = plugin_metadata(widget_id, locale);
        cards.push(IslandPluginCard {
            widget_id: widget_id.to_owned(),
            title,
            summary,
            accent_rgb,
            tree_compact: None,
            tree_expanded: None,
            tree_vertical: None,
            tree_detached: None,
        });
    }
    cards
}

/// Extracts a concise live weather summary (e.g. `"22° 晴"`) from any already-evaluated
/// `"weather_air"` [`WidgetTree`] cached in [`crate::widgets::DesktopWidgetsController`],
/// performing zero extra network requests. Returns `Err(())` if the controller lock is contended.
pub(crate) fn extract_cached_weather_text(runtime: &ShellRuntime) -> Result<Option<String>, ()> {
    let Some(ctrl_arc) = crate::widgets::resolve_widgets_controller(runtime) else {
        return Ok(None);
    };
    let Ok(ctrl) = ctrl_arc.try_lock() else {
        return Err(());
    };

    for size in [
        WidgetSize::IslandCompact,
        WidgetSize::IslandExpanded,
        WidgetSize::IslandDetached,
        WidgetSize::IslandVertical,
    ] {
        let instance_id = island_widget_instance_id("weather_air", size);
        if let Some(tree) = ctrl.island_plugins.trees.get(&instance_id)
            && let Some(summary) = summarize_weather_tree(tree)
        {
            return Ok(Some(summary));
        }
    }
    for card in &ctrl.cards {
        for entry in &card.entries {
            if entry.widget_id.eq_ignore_ascii_case("weather_air")
                && let Some(tree) = &entry.tree
                && let Some(summary) = summarize_weather_tree(tree)
            {
                return Ok(Some(summary));
            }
        }
    }
    for acc in &ctrl.accessory_items {
        if acc.widget_id.eq_ignore_ascii_case("weather_air")
            && let Some(tree) = &acc.tree
            && let Some(summary) = summarize_weather_tree(tree)
        {
            return Ok(Some(summary));
        }
    }
    Ok(None)
}

fn summarize_weather_tree(tree: &WidgetTree) -> Option<String> {
    if tree.skeleton_loading {
        return None;
    }
    let mut temp: Option<String> = None;
    let mut cond: Option<String> = None;
    let mut inline_txt: Option<String> = None;
    collect_weather_fields(&tree.root, &mut temp, &mut cond, &mut inline_txt);

    if let Some(raw_temp) = temp {
        let t = raw_temp.trim();
        if !t.is_empty() {
            if let Some(raw_cond) = cond {
                let c = raw_cond.trim();
                if !c.is_empty() {
                    let short_t = t
                        .strip_suffix("°C")
                        .or_else(|| t.strip_suffix("°F"))
                        .map(|n| format!("{n}°"))
                        .unwrap_or_else(|| t.to_owned());
                    return Some(format!("{short_t} {c}"));
                }
            }
            return Some(t.to_owned());
        }
    }
    inline_txt.and_then(|raw| {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn collect_weather_fields(
    keyed: &KeyedWidgetNode,
    temp: &mut Option<String>,
    cond: &mut Option<String>,
    inline_txt: &mut Option<String>,
) {
    match &keyed.node {
        WidgetNode::Text { value, .. } => match keyed.key.as_str() {
            "tp" | "temp" if temp.is_none() => *temp = Some(value.clone()),
            "cd" | "cond" if cond.is_none() => *cond = Some(value.clone()),
            "txt" if inline_txt.is_none() => *inline_txt = Some(value.clone()),
            _ => {}
        },
        WidgetNode::ProgressRing {
            center_label: Some(lbl),
            ..
        } if temp.is_none() && lbl.contains('°') => {
            *temp = Some(lbl.clone());
        }
        WidgetNode::Column { children, .. }
        | WidgetNode::Row { children, .. }
        | WidgetNode::ZStack { children } => {
            for child in children {
                collect_weather_fields(child, temp, cond, inline_txt);
            }
        }
        WidgetNode::CardSection { child, .. } => {
            collect_weather_fields(child, temp, cond, inline_txt);
        }
        _ => {}
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use shell_widget_ir::{CrossAlign, FontRole, SemanticRole, WidgetBackground};

    #[test]
    fn plugin_metadata_localizes_traditional_chinese_distinctly_from_simplified() {
        for id in [
            "__shelf_clip__",
            "__mail__",
            "__daily__",
            "__ai__",
            "__performance__",
            "__devices__",
            "focus_pomodoro",
            "weather_air",
            "system_pulse",
            "__media__",
            "__network__",
        ] {
            let (t_cn, s_cn, _) = plugin_metadata(id, UiLocale::ZhCn);
            let (t_tw, s_tw, _) = plugin_metadata(id, UiLocale::ZhTw);
            let (t_hk, s_hk, _) = plugin_metadata(id, UiLocale::ZhHk);
            let (t_en, s_en, _) = plugin_metadata(id, UiLocale::EnUs);
            assert_eq!(t_tw, t_hk);
            assert_eq!(s_tw, s_hk);
            assert_ne!(t_en, t_cn);
            assert_ne!(s_en, s_cn);
            assert!(
                t_tw != t_cn || s_tw != s_cn,
                "ZhTw should localize title or summary for {id}: ({t_tw}, {s_tw})"
            );
        }
    }

    #[test]
    fn summarize_weather_tree_extracts_compact_temp_and_condition_and_skips_loading() {
        let mk_text = |key: &str, value: &str| {
            KeyedWidgetNode::new(
                key,
                WidgetNode::Text {
                    value: value.to_owned(),
                    font: FontRole::Caption,
                    size_dip: 12.0,
                    bold: true,
                    tabular_nums: true,
                    max_lines: 1,
                    role: SemanticRole::OnColor,
                },
            )
        };
        let tree = WidgetTree {
            manifest_id: "weather_air".into(),
            size: WidgetSize::IslandCompact,
            background: WidgetBackground::default(),
            root: KeyedWidgetNode::new(
                "ic",
                WidgetNode::Row {
                    gap_dip: 6.0,
                    padding_dip: 6.0,
                    align: CrossAlign::Center,
                    children: vec![
                        mk_text("city", "上海"),
                        mk_text("tp", "22°C"),
                        mk_text("cd", "晴"),
                    ],
                },
            ),
            next_refresh_secs: 600,
            smart_relevance_score: 0.9,
            skeleton_loading: false,
        };
        assert_eq!(summarize_weather_tree(&tree).as_deref(), Some("22° 晴"));

        let mut loading_tree = tree;
        loading_tree.skeleton_loading = true;
        assert_eq!(summarize_weather_tree(&loading_tree), None);
    }
}
