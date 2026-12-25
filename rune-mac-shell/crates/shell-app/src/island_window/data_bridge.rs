//! Zero-redundancy event-driven data bridge connecting existing `OsServicesHub`, `finder::status`,
//! `VolumeHud`, and `DesktopWidgetsController` (`WidgetRuntimeHandle`) to NanoIsland.

use std::collections::HashMap;
use std::time::{Duration, Instant};
#[cfg(test)]
use std::time::{SystemTime, UNIX_EPOCH};

use shell_island_core::{ImAppKind, ImUnreadEntry};
use shell_island_sense::LyricDisplayWindow;
use shell_ui::island::{
    IslandHudKind, IslandMediaActivity, IslandPluginCard, IslandSystemHudActivity,
};
use shell_ui::{RgbaImage, UiLocale};
use shell_widget_ir::{CallbackToken, KeyedWidgetNode, WidgetNode, WidgetSize, WidgetTree};
#[cfg(test)]
use shell_win32::NanoIslandPreferences;

use crate::os_services::MediaPlaybackSnapshot;
use crate::state::ShellRuntime;
use crate::features::widgets_bridge::island_widget_instance_id;

/// Returns `true` when NanoIsland owns transient system HUD notifications, suppressing duplicate
/// standalone floating `VolumeHud` popups.
#[cfg(test)]
#[inline]
pub(crate) const fn should_suppress_legacy_volume_hud(prefs: &NanoIslandPreferences) -> bool {
    prefs.enabled && prefs.show_system_hud
}

const BROWSER_APP_TOKENS: &[&str] = &[
    "chrome",
    "msedge",
    "microsoftedge",
    "firefox",
    "brave",
    "arc.exe",
    "thebrowser",
    "opera",
    "vivaldi",
    "chromium",
    "360chrome",
    "qqbrowser",
    "sogouexplorer",
    "ucbrowser",
    "tabbit",
];

/// Returns `true` when GSMTC `app_id` matches `prefs.media_source_mode`:
/// - `0`: All sources
/// - `1`: Dedicated music players only (excludes browsers)
/// - `2`: NetEase Cloud Music
/// - `3`: QQ Music
/// - `4`: Kugou Music
/// - `5`: Soda / Qishui Music
/// - `6`: Spotify / Apple Music
pub(crate) fn media_source_matches_mode(app_id: &str, mode: u32) -> bool {
    let low = app_id.trim().to_ascii_lowercase();
    match mode {
        0 => true,
        1 => {
            if low.is_empty() {
                return true;
            }
            !BROWSER_APP_TOKENS.iter().any(|tok| low.contains(tok))
                && !has_ascii_token(&low, "edge")
                && !has_ascii_token(&low, "arc")
        }
        2 => low.contains("cloudmusic") || low.contains("netease") || low.contains("163"),
        3 => low.contains("qqmusic"),
        4 => low.contains("kugou"),
        5 => low.contains("soda") || low.contains("qishui") || low.contains("luna"),
        6 => {
            low.contains("spotify")
                || low.contains("applemusic")
                || low.contains("apple.music")
                || low.contains("itunes")
                || low.contains("cider")
        }
        _ => true,
    }
}

/// Formats a concise user-facing player source label from a GSMTC `SourceAppUserModelId`.
pub(crate) fn format_media_source_label(app_id: &str) -> String {
    let trimmed = app_id.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let low = trimmed.to_ascii_lowercase();
    if low.contains("cloudmusic") || low.contains("netease") {
        return "网易云音乐".to_owned();
    }
    if low.contains("qqmusic") {
        return "QQ 音乐".to_owned();
    }
    if low.contains("kugou") {
        return "酷狗音乐".to_owned();
    }
    if low.contains("kuwo") {
        return "酷我音乐".to_owned();
    }
    if low.contains("soda") || low.contains("qishui") || low.contains("luna") {
        return "汽水音乐".to_owned();
    }
    if low.contains("spotify") {
        return "Spotify".to_owned();
    }
    if low.contains("applemusic") || low.contains("apple.music") || low.contains("itunes") {
        return "Apple Music".to_owned();
    }
    if low.contains("msedge") || low.contains("microsoftedge") {
        return "Edge".to_owned();
    }
    if low.contains("chrome") {
        return "Chrome".to_owned();
    }
    if low.contains("firefox") {
        return "Firefox".to_owned();
    }
    if low.contains("brave") {
        return "Brave".to_owned();
    }
    if low.contains("foobar") {
        return "foobar2000".to_owned();
    }
    if low.contains("potplayer") {
        return "PotPlayer".to_owned();
    }
    let leaf = trimmed.rsplit(['\\', '/', '!']).next().unwrap_or(trimmed);
    let stem = leaf
        .strip_suffix(".exe")
        .or_else(|| leaf.strip_suffix(".EXE"))
        .unwrap_or(leaf);
    stem.chars().take(24).collect()
}

/// Computes live playback position in milliseconds by extrapolating `snap.position_ms` using
/// `now_unix_ms - snap.timeline_updated_unix_ms` when actively playing, clamped to `duration_ms`.
pub(crate) fn compute_extrapolated_position_ms(
    snap: &MediaPlaybackSnapshot,
    now_unix_ms: i64,
) -> u64 {
    let raw = if snap.is_playing && snap.timeline_updated_unix_ms > 0 {
        let delta = now_unix_ms
            .saturating_sub(snap.timeline_updated_unix_ms)
            .max(0) as u64;
        snap.position_ms.saturating_add(delta)
    } else {
        snap.position_ms
    };
    if snap.duration_ms > 0 {
        raw.min(snap.duration_ms)
    } else {
        raw
    }
}

/// Extracts a vibrant dominant accent RGB color from a decoded premultiplied RGBA8 album cover.
pub(crate) fn extract_dominant_accent_rgb(rgba: &(u32, u32, Vec<u8>)) -> Option<[u8; 3]> {
    let (w, h, pixels) = rgba;
    let total_px = (*w as usize).checked_mul(*h as usize)?;
    if total_px == 0 || pixels.len() < total_px.saturating_mul(4) {
        return None;
    }
    let stride = (total_px / 512).max(1);
    let mut sum_r = 0.0_f64;
    let mut sum_g = 0.0_f64;
    let mut sum_b = 0.0_f64;
    let mut weight_total = 0.0_f64;
    let mut fallback_r = 0.0_f64;
    let mut fallback_g = 0.0_f64;
    let mut fallback_b = 0.0_f64;
    let mut fallback_count = 0.0_f64;

    for idx in (0..total_px).step_by(stride) {
        let off = idx * 4;
        let a = pixels[off + 3];
        if a < 64 {
            continue;
        }
        let af = f64::from(a) / 255.0;
        let r = (f64::from(pixels[off]) / af).clamp(0.0, 255.0);
        let g = (f64::from(pixels[off + 1]) / af).clamp(0.0, 255.0);
        let b = (f64::from(pixels[off + 2]) / af).clamp(0.0, 255.0);
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if luma > 18.0 && luma < 245.0 {
            fallback_r += r;
            fallback_g += g;
            fallback_b += b;
            fallback_count += 1.0;
        }
        if max_c < 28.0 || min_c > 238.0 {
            continue;
        }
        let sat = (max_c - min_c) / max_c.max(1.0);
        if sat < 0.14 {
            continue;
        }
        let luma_norm = luma / 255.0;
        let mid_bonus = 1.0 - (luma_norm - 0.52).abs().min(0.5);
        let w = (sat * sat * 2.5 + 0.1) * mid_bonus;
        sum_r += r * w;
        sum_g += g * w;
        sum_b += b * w;
        weight_total += w;
    }

    let (mut r, mut g, mut b) = if weight_total > 0.01 {
        (
            sum_r / weight_total,
            sum_g / weight_total,
            sum_b / weight_total,
        )
    } else if fallback_count > 0.0 {
        (
            fallback_r / fallback_count,
            fallback_g / fallback_count,
            fallback_b / fallback_count,
        )
    } else {
        return None;
    };

    // Lift very dark covers slightly so accent bars & waveforms stay legible on dark glass.
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luma < 72.0 && luma > 1.0 {
        let boost = (72.0 / luma).min(2.2);
        r = (r * boost).min(255.0);
        g = (g * boost).min(255.0);
        b = (b * boost).min(255.0);
    }
    Some([r.round() as u8, g.round() as u8, b.round() as u8])
}

fn premultiplied_to_straight_rgba(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for px in out.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let a_u16 = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        }
    }
    out
}

/// Converts a premultiplied RGBA8 album cover `(width, height, rgba)` into a reusable
/// [`rune::Pixels`] handle once per track change (avoiding per-tick GPU texture re-upload).
pub(crate) fn decode_media_thumbnail_pixels(
    rgba: &(u32, u32, Vec<u8>),
) -> Option<rune::Pixels> {
    let (w, h, pixels) = rgba;
    if *w > 0 && *h > 0 && pixels.len() == (*w as usize) * (*h as usize) * 4 {
        Some(rune::Pixels::from_rgba(
            *w,
            *h,
            premultiplied_to_straight_rgba(pixels),
        ))
    } else {
        None
    }
}

/// Converts a live `OsServicesHub` [`MediaPlaybackSnapshot`], optional multi-line synchronized
/// [`LyricDisplayWindow`], and real master volume/mute state into an [`IslandMediaActivity`],
/// reusing `predecoded_thumbnail` when provided to avoid recreating GPU textures every tick.
pub(crate) fn build_island_media_activity_with_thumbnail(
    snap: &MediaPlaybackSnapshot,
    predecoded_thumbnail: Option<Option<rune::Pixels>>,
    lyric_window: Option<&LyricDisplayWindow>,
    fallback_lyric: &str,
    volume_01: f32,
    muted: bool,
    now_unix_ms: i64,
) -> Option<IslandMediaActivity> {
    if !snap.active && snap.title.trim().is_empty() && snap.artist.trim().is_empty() {
        return None;
    }
    let thumbnail = match predecoded_thumbnail {
        Some(cached) => cached,
        None => snap
            .thumbnail_rgba
            .as_ref()
            .and_then(decode_media_thumbnail_pixels),
    };
    let pos_ms = compute_extrapolated_position_ms(snap, now_unix_ms);
    let duration_secs = (snap.duration_ms / 1000).min(u32::MAX as u64) as u32;
    let elapsed_secs = (pos_ms / 1000).min(u32::MAX as u64) as u32;
    let progress_01 = if snap.duration_ms > 0 {
        (pos_ms as f64 / snap.duration_ms as f64).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let audio_levels = if snap.is_playing {
        [0.64, 0.92, 0.74, 0.48]
    } else {
        [0.24, 0.24, 0.24, 0.24]
    };
    let (
        lyric_prev_line,
        lyric_line,
        lyric_next_line,
        lyric_prev_lines,
        lyric_next_lines,
        lyric_loading,
        lyric_error,
        lyric_has_synced,
    ) = if let Some(win) = lyric_window {
        (
            win.prev_line.clone(),
            win.current_line.clone(),
            win.next_line.clone(),
            win.prev_lines.clone(),
            win.next_lines.clone(),
            win.loading,
            win.error.clone(),
            win.has_lyrics,
        )
    } else {
        let trimmed = fallback_lyric.trim();
        (
            String::new(),
            trimmed.to_owned(),
            String::new(),
            Vec::new(),
            Vec::new(),
            false,
            None,
            !trimmed.is_empty(),
        )
    };
    let safe_vol = if volume_01.is_finite() {
        volume_01.clamp(0.0, 1.0)
    } else {
        0.7
    };
    Some(IslandMediaActivity {
        playing: snap.is_playing,
        title: snap.title.clone(),
        artist: snap.artist.clone(),
        album: snap.album.clone(),
        lyric_line,
        lyric_prev_line,
        lyric_next_line,
        lyric_prev_lines,
        lyric_next_lines,
        lyric_loading,
        lyric_error,
        lyric_has_synced,
        progress_01,
        elapsed_secs,
        duration_secs,
        thumbnail,
        audio_levels,
        volume_01: safe_vol,
        muted,
        source_label: format_media_source_label(&snap.app_id),
    })
}

/// Converts a live `OsServicesHub` [`MediaPlaybackSnapshot`], optional multi-line synchronized
/// [`LyricDisplayWindow`], and real master volume/mute state into an [`IslandMediaActivity`].
#[cfg(test)]
pub(crate) fn build_island_media_activity(
    snap: &MediaPlaybackSnapshot,
    lyric_window: Option<&LyricDisplayWindow>,
    fallback_lyric: &str,
    volume_01: f32,
    muted: bool,
    now_unix_ms: i64,
) -> Option<IslandMediaActivity> {
    build_island_media_activity_with_thumbnail(
        snap,
        None,
        lyric_window,
        fallback_lyric,
        volume_01,
        muted,
        now_unix_ms,
    )
}

/// Converts a live `OsServicesHub` [`MediaPlaybackSnapshot`] and optional synced `.lrc` line into
/// an [`IslandMediaActivity`]. Returns `None` when no media session is active.
#[cfg(test)]
pub(crate) fn media_snapshot_to_island_activity(
    snap: &MediaPlaybackSnapshot,
    lyric_line: &str,
) -> Option<IslandMediaActivity> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0);
    build_island_media_activity(snap, None, lyric_line, 0.7, false, now_ms)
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

/// Returns `(localized_title, fallback_summary, accent_rgb)` for a NanoIsland module or plugin ID.
pub(crate) fn plugin_metadata(widget_id: &str, locale: UiLocale) -> (String, String, [u8; 3]) {
    match widget_id.trim().to_ascii_lowercase().as_str() {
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
            loc3(locale, "Media", "媒體", "媒体"),
            loc3(locale, "Now playing & synced lyrics", "正在播放與同步歌詞", "正在播放与同步歌词"),
            [255, 55, 95],
        ),
        "__calendar__" => (
            loc3(locale, "Calendar", "日程", "日程"),
            loc3(locale, "Month calendar & meetings", "月曆、農曆與會議", "月历、农历与会议"),
            [255, 69, 58],
        ),
        "__todos__" => (
            loc3(locale, "Todos", "待辦", "待办"),
            loc3(locale, "Quick tasks & reminders", "快捷待辦與提醒", "快捷待办与提醒"),
            [48, 209, 88],
        ),
        "__health__" => (
            loc3(locale, "Health", "健康提醒", "健康提醒"),
            loc3(locale, "Water, sedentary & eye care", "喝水、久坐與護眼", "喝水、久坐与护眼"),
            [50, 173, 230],
        ),
        "__shelf__" => (
            loc3(locale, "Shelf", "置物架", "置物架"),
            loc3(locale, "Drop files, pack & OCR", "拖放暫存、打包與識別", "拖放暂存、打包与识别"),
            [255, 159, 10],
        ),
        "__clipboard__" => (
            loc3(locale, "Clipboard", "剪貼簿", "剪贴板"),
            loc3(locale, "Rich text, image & file history", "文字、圖片與檔案歷史", "文本、图片与文件历史"),
            [255, 179, 64],
        ),
        "__mail__" => (
            loc3(locale, "Mail & OTP", "郵箱與驗證碼", "邮箱与验证码"),
            loc3(locale, "Inbox & verification codes", "收件匣與驗證碼", "收件箱与验证码"),
            [88, 86, 214],
        ),
        "__ai_quota__" => (
            loc3(locale, "AI Quota", "AI 額度", "AI 额度"),
            loc3(locale, "Multi-provider usage & limits", "多服務額度與重置倒計時", "多服务额度与重置倒计时"),
            [175, 82, 222],
        ),
        "__ai_agents__" => (
            loc3(locale, "Agent Board", "Agent 看板", "Agent 看板"),
            loc3(locale, "Local coding agents status", "本機編碼智能體狀態", "本地编码智能体状态"),
            [99, 102, 241],
        ),
        "__performance__" => (
            loc3(locale, "Performance", "系統效能", "系统性能"),
            loc3(locale, "CPU, GPU & dev ports", "處理器、顯示卡與連接埠", "处理器、显卡与端口"),
            [10, 132, 255],
        ),
        "__devices__" => (
            loc3(locale, "Wireless Devices", "無線裝置", "无线设备"),
            loc3(locale, "Bluetooth & 2.4G battery", "藍牙與無線外設電量", "蓝牙与无线外设电量"),
            [10, 132, 255],
        ),
        "__network__" | "network" => (
            loc3(locale, "Network & Proxy", "網路與代理", "网络与代理"),
            loc3(locale, "Live speed, TUN & latency", "即時網速、代理與延遲", "实时网速、代理与延迟"),
            [10, 132, 255],
        ),
        "__messages__" => (
            loc3(locale, "IM Messages", "IM 訊息", "IM 消息"),
            loc3(locale, "WeChat, QQ, Feishu & DingTalk", "微信、QQ、飛書與釘釘未讀", "微信、QQ、飞书与钉钉未读"),
            [52, 199, 89],
        ),
        "__privacy__" => (
            loc3(locale, "Privacy Guard", "隱私守護", "隐私守护"),
            loc3(locale, "Camera, mic & screen share", "相機、麥克風與螢幕共用", "摄像头、麦克风与屏幕共享"),
            [255, 149, 0],
        ),
        // Legacy combined keys retained for graceful detached-card migration.
        "__shelf_clip__" => (
            loc3(locale, "Shelf & Clipboard", "置物與剪貼簿", "置物与剪贴板"),
            loc3(locale, "Drop files & clips", "檔案暫存與剪貼簿", "文件暂存与剪贴板"),
            [255, 159, 10],
        ),
        "__daily__" => (
            loc3(locale, "Daily & Health", "日程與健康", "日程与健康"),
            loc3(locale, "Calendar, todos & rhythm", "日程、待辦與健康", "日程、待办与健康"),
            [48, 209, 88],
        ),
        "__ai__" => (
            loc3(locale, "AI Quota & Tokens", "AI 額度與 Token", "AI 额度与 Token"),
            loc3(locale, "Quotas, tokens & agents", "額度、Token 與 Agent", "额度、Token 与 Agent"),
            [175, 82, 222],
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
    _runtime: &ShellRuntime,
    locale: UiLocale,
) -> Option<(Vec<IslandPluginCard>, HashMap<String, u64>)> {
    #[cfg(feature = "feat-widgets")]
    let widgets_ctrl = crate::features::widgets_bridge::resolve_widgets_controller();
    #[cfg(feature = "feat-widgets")]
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
        #[cfg(feature = "feat-widgets")]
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
        #[cfg(not(feature = "feat-widgets"))]
        let (tree_compact, tree_expanded, tree_vertical, tree_detached) = (None, None, None, None);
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
#[cfg(not(feature = "feat-widgets"))]
pub(crate) fn extract_cached_weather_text(_runtime: &ShellRuntime) -> Result<Option<String>, ()> {
    Ok(None)
}

#[cfg(feature = "feat-widgets")]
pub(crate) fn extract_cached_weather_text(_runtime: &ShellRuntime) -> Result<Option<String>, ()> {
    let Some(ctrl_arc) = crate::features::widgets_bridge::resolve_widgets_controller() else {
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
        if let Some(tree) = ctrl.cached_island_plugin_tree(instance_id)
            && let Some(summary) = summarize_weather_tree(tree)
        {
            return Ok(Some(summary));
        }
    }
    for card in ctrl.cards() {
        for entry in &card.entries {
            if entry.widget_id.eq_ignore_ascii_case("weather_air")
                && let Some(tree) = &entry.tree
                && let Some(summary) = summarize_weather_tree(tree)
            {
                return Ok(Some(summary));
            }
        }
    }
    for acc in ctrl.accessory_items() {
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
pub(crate) fn dispatch_island_widget_action(token: CallbackToken, _runtime: &ShellRuntime) {
    #[cfg(feature = "feat-widgets")]
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        host.invoke_callback(token);
    }
    #[cfg(not(feature = "feat-widgets"))]
    let _ = token;
}

const IM_ICON_RETRY_COOLDOWN: Duration = Duration::from_secs(15);

fn has_ascii_token(haystack_lower: &str, token: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

/// Returns `true` when an app ID, title, AUMID, or executable path matches `app` without
/// cross-matching sibling apps (e.g., `WeCom` vs `WeChat` or `QQMusic` vs `QQ`).
pub(crate) fn matches_im_app_text(app: ImAppKind, raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    match app {
        ImAppKind::WeChat => {
            !lower.contains("wxwork")
                && !lower.contains("wecom")
                && !lower.contains("企业微信")
                && (lower.contains("wechat")
                    || lower.contains("weixin")
                    || lower.contains("微信"))
        }
        ImAppKind::Qq => {
            !lower.contains("music")
                && !lower.contains("音乐")
                && !lower.contains("browser")
                && !lower.contains("浏览器")
                && !lower.contains("game")
                && !lower.contains("游戏")
                && (lower.contains("tencent.qq")
                    || lower.contains("qqnt")
                    || has_ascii_token(&lower, "qq")
                    || has_ascii_token(&lower, "tim"))
        }
        ImAppKind::Feishu => {
            lower.contains("feishu") || lower.contains("lark") || lower.contains("飞书")
        }
        ImAppKind::DingTalk => lower.contains("dingtalk") || lower.contains("钉钉"),
        ImAppKind::WeCom => {
            lower.contains("wxwork") || lower.contains("wecom") || lower.contains("企业微信")
        }
    }
}

/// Non-blocking Win32 + cached Dock/Launcher icon resolver for active IM applications shown in
/// NanoIsland (`target_hwnd` Win32 extraction -> Dock `icon_store` -> Spotlight launcher cache).
pub(crate) fn extract_im_app_icon_rgba(
    app: ImAppKind,
    target_hwnd: isize,
    runtime: &ShellRuntime,
) -> Option<RgbaImage> {
    if target_hwnd != 0
        && let Ok(icon) = shell_win32::extract_icon_from_hwnd(target_hwnd)
        && let Some(img) = RgbaImage::new(icon.width, icon.height, icon.to_straight_rgba())
    {
        return Some(img);
    }

    if let Ok(entries) = runtime.dock_entries.try_read() {
        for entry in entries.iter() {
            let exe_str = entry
                .exe_path
                .as_deref()
                .map(|p| p.to_string_lossy())
                .unwrap_or_default();
            let launch_str = entry
                .launch_path
                .as_deref()
                .map(|p| p.to_string_lossy())
                .unwrap_or_default();
            if (matches_im_app_text(app, &entry.app_id)
                || matches_im_app_text(app, &entry.title)
                || matches_im_app_text(app, &exe_str)
                || matches_im_app_text(app, &launch_str))
                && let Some(img) = runtime.icon_store.dock_fallback_rgba(&entry.app_id)
            {
                return Some(img);
            }
        }
    }

    if let Some(ref idx) = runtime.spotlight_indexer {
        let catalog = idx.list_launcher_apps_snapshot();
        for entry in &catalog {
            let aumid = entry.aumid.as_deref().unwrap_or("");
            let launch_str = entry
                .launch_path
                .as_deref()
                .map(|p| p.to_string_lossy())
                .unwrap_or_default();
            if (matches_im_app_text(app, &entry.id)
                || matches_im_app_text(app, &entry.title)
                || matches_im_app_text(app, aumid)
                || matches_im_app_text(app, &launch_str))
                && let Some((w, h, px)) = runtime.icon_store.get_cached_launcher_icon(&entry.id)
                && let Some(img) = RgbaImage::new(w, h, px)
            {
                return Some(img);
            }
        }
    }

    None
}

/// Per-[`ImAppKind`] extraction cache with negative retry cooldown so real Win32 IM app icons are
/// extracted at most once per app (retrying immediately if a non-zero `target_hwnd` newly appears).
#[derive(Default)]
pub(crate) struct ImAppIconCache {
    resolved: HashMap<ImAppKind, RgbaImage>,
    last_miss: HashMap<ImAppKind, (isize, Instant)>,
}

impl ImAppIconCache {
    pub(crate) fn clear(&mut self) {
        self.resolved.clear();
        self.last_miss.clear();
    }

    pub(crate) fn collect_new_icons_for_unreads(
        &mut self,
        unreads: &[ImUnreadEntry],
        runtime: &ShellRuntime,
    ) -> Vec<(ImAppKind, RgbaImage)> {
        if unreads.is_empty() {
            return Vec::new();
        }
        let mut newly_loaded = Vec::new();
        for entry in unreads {
            if self.resolved.contains_key(&entry.app) {
                continue;
            }
            if let Some(&(prev_hwnd, last_at)) = self.last_miss.get(&entry.app) {
                let got_new_hwnd = entry.target_hwnd != 0 && entry.target_hwnd != prev_hwnd;
                if !got_new_hwnd && last_at.elapsed() < IM_ICON_RETRY_COOLDOWN {
                    continue;
                }
            }
            if let Some(img) = extract_im_app_icon_rgba(entry.app, entry.target_hwnd, runtime) {
                self.last_miss.remove(&entry.app);
                self.resolved.insert(entry.app, img.clone());
                newly_loaded.push((entry.app, img));
            } else {
                self.last_miss
                    .insert(entry.app, (entry.target_hwnd, Instant::now()));
            }
        }
        newly_loaded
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

    #[test]
    fn matches_im_app_text_separates_wechat_wecom_and_excludes_qq_siblings() {
        assert!(matches_im_app_text(ImAppKind::WeChat, r"C:\Apps\WeChat\WeChat.exe"));
        assert!(matches_im_app_text(ImAppKind::WeChat, "微信"));
        assert!(!matches_im_app_text(ImAppKind::WeChat, "企业微信"));
        assert!(!matches_im_app_text(ImAppKind::WeChat, "WXWork.exe"));

        assert!(matches_im_app_text(ImAppKind::WeCom, "企业微信"));
        assert!(matches_im_app_text(ImAppKind::WeCom, "WXWork.exe"));

        assert!(matches_im_app_text(ImAppKind::Qq, r"C:\Tencent\QQ\QQ.exe"));
        assert!(matches_im_app_text(ImAppKind::Qq, "TIM.exe"));
        assert!(!matches_im_app_text(ImAppKind::Qq, "QQ音乐"));
        assert!(!matches_im_app_text(ImAppKind::Qq, "QQBrowser.exe"));
        assert!(!matches_im_app_text(ImAppKind::Qq, "DateTime"));

        assert!(matches_im_app_text(ImAppKind::Feishu, "Lark.exe"));
        assert!(matches_im_app_text(ImAppKind::Feishu, "飞书"));
        assert!(matches_im_app_text(ImAppKind::DingTalk, "DingTalk.exe"));
        assert!(matches_im_app_text(ImAppKind::DingTalk, "钉钉"));
    }
}
