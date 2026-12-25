//! Media source filtering, dominant album-cover accent extraction, thumbnail RGBA decoding,
//! playback timeline extrapolation, and localized Volume HUD formatting for NanoIsland.

#[cfg(test)]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(test)]
use nano_config::NanoIslandPreferences;
use nano_i18n::UiLocale;
use shell_island_sense::LyricDisplayWindow;

use crate::ui::{IslandHudKind, IslandMediaActivity, IslandSystemHudActivity};

use super::bridge_api::IslandMediaSnapshot;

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

pub(super) fn has_ascii_token(haystack_lower: &str, token: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

/// Returns `true` when NanoIsland owns transient system HUD notifications, suppressing duplicate
/// standalone floating `VolumeHud` popups.
#[cfg(test)]
#[inline]
pub(crate) const fn should_suppress_legacy_volume_hud(prefs: &NanoIslandPreferences) -> bool {
    prefs.enabled && prefs.show_system_hud
}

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
    snap: &IslandMediaSnapshot,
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
pub(crate) fn decode_media_thumbnail_pixels(rgba: &(u32, u32, Vec<u8>)) -> Option<rune::Pixels> {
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

/// Converts an [`IslandMediaSnapshot`], optional multi-line synchronized [`LyricDisplayWindow`],
/// and real master volume/mute state into an [`IslandMediaActivity`], reusing `predecoded_thumbnail`
/// when provided to avoid recreating GPU textures every tick.
pub(crate) fn build_island_media_activity_with_thumbnail(
    snap: &IslandMediaSnapshot,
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

#[cfg(test)]
pub(crate) fn media_snapshot_to_island_activity(
    snap: &IslandMediaSnapshot,
    lyric_line: &str,
) -> Option<IslandMediaActivity> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0);
    build_island_media_activity_with_thumbnail(snap, None, None, lyric_line, 0.7, false, now_ms)
}

/// Builds a localized Volume HUD payload for NanoIsland.
#[must_use]
pub fn format_volume_hud_payload(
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
