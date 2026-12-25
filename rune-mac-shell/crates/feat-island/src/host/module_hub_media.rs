//! Live media timeline extrapolation, dominant album-cover accent extraction, local `.lrc` +
//! online lyrics window synchronization, and media UI action handling for [`IslandModuleHub`].

use std::io::Read;
use std::path::Path;
use std::sync::PoisonError;
use std::time::{SystemTime, UNIX_EPOCH};

use shell_island_sense::{LyricDisplayWindow, ParsedLyrics, parse_lrc};

use crate::ui::IslandMediaActivity;

use super::bridge_api::IslandMediaSnapshot;
use super::media_bridge::{
    build_island_media_activity_with_thumbnail, compute_extrapolated_position_ms,
    decode_media_thumbnail_pixels, extract_dominant_accent_rgb, media_source_matches_mode,
};
use super::module_hub::IslandModuleHub;

#[derive(Clone, Debug, PartialEq, Eq)]
struct MediaPushSignature {
    playing: bool,
    title: String,
    artist: String,
    album: String,
    elapsed_secs: u32,
    duration_secs: u32,
    lyric_line: String,
    lyric_prev_line: String,
    lyric_next_line: String,
    lyric_prev_lines: Vec<String>,
    lyric_next_lines: Vec<String>,
    lyric_loading: bool,
    lyric_error: Option<String>,
    volume_pct: u8,
    muted: bool,
    thumbnail_sig: Option<(u32, u32, usize, u64)>,
}

impl MediaPushSignature {
    fn from_activity(
        act: &IslandMediaActivity,
        thumbnail_sig: Option<(u32, u32, usize, u64)>,
    ) -> Self {
        Self {
            playing: act.playing,
            title: act.title.clone(),
            artist: act.artist.clone(),
            album: act.album.clone(),
            elapsed_secs: act.elapsed_secs,
            duration_secs: act.duration_secs,
            lyric_line: act.lyric_line.clone(),
            lyric_prev_line: act.lyric_prev_line.clone(),
            lyric_next_line: act.lyric_next_line.clone(),
            lyric_prev_lines: act.lyric_prev_lines.clone(),
            lyric_next_lines: act.lyric_next_lines.clone(),
            lyric_loading: act.lyric_loading,
            lyric_error: act.lyric_error.clone(),
            volume_pct: (act.volume_01.clamp(0.0, 1.0) * 100.0).round() as u8,
            muted: act.muted,
            thumbnail_sig,
        }
    }
}

fn thumbnail_fingerprint(rgba: &(u32, u32, Vec<u8>)) -> (u32, u32, usize, u64) {
    let (w, h, bytes) = rgba;
    let len = bytes.len();
    let stride = (len / 64).max(1);
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes.iter().step_by(stride) {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    (*w, *h, len, hash)
}

#[derive(Default)]
pub(super) struct HubMediaState {
    pub(super) snapshot: Option<IslandMediaSnapshot>,
    pub(super) album_accent_rgb: Option<[u8; 3]>,
    cached_thumbnail_sig: Option<(u32, u32, usize, u64)>,
    cached_thumbnail_pixels: Option<rune::Pixels>,
    last_pushed_sig: Option<MediaPushSignature>,
    pub(super) volume_01: f32,
    pub(super) muted: bool,
    pub(super) source_mode: u32,
    pub(super) online_lyrics_enabled: bool,
    pub(super) lyric_offset_ms: i32,
    local_lrc_track: (String, String),
    local_lrc_parsed: Option<ParsedLyrics>,
}

impl HubMediaState {
    pub(super) fn new() -> Self {
        Self {
            volume_01: 0.7,
            online_lyrics_enabled: true,
            ..Self::default()
        }
    }

    pub(super) fn clear_playback(&mut self) {
        self.snapshot = None;
        self.album_accent_rgb = None;
        self.cached_thumbnail_sig = None;
        self.cached_thumbnail_pixels = None;
        self.last_pushed_sig = None;
        self.local_lrc_track = (String::new(), String::new());
        self.local_lrc_parsed = None;
    }

    fn resolve_local_lrc(
        &mut self,
        lyrics_dir: Option<&Path>,
        artist: &str,
        title: &str,
    ) -> Option<&ParsedLyrics> {
        let key = (artist.to_owned(), title.to_owned());
        if self.local_lrc_track != key {
            self.local_lrc_track = key;
            self.local_lrc_parsed =
                lyrics_dir.and_then(|dir| load_local_lrc_parsed(dir, artist, title));
        }
        self.local_lrc_parsed.as_ref()
    }
}

fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn load_local_lrc_parsed(dir: &Path, artist: &str, title: &str) -> Option<ParsedLyrics> {
    if title.trim().is_empty() {
        return None;
    }
    let candidates = if artist.trim().is_empty() {
        vec![title.trim().to_owned()]
    } else {
        vec![
            format!("{} - {}", artist.trim(), title.trim()),
            title.trim().to_owned(),
        ]
    };
    for stem in candidates {
        if stem.len() > 240
            || stem.contains(['/', '\\', ':', '\0', '<', '>', '"', '|', '?', '*'])
        {
            continue;
        }
        let path = dir.join(format!("{stem}.lrc"));
        if !path.is_file() {
            continue;
        }
        let Ok(file) = std::fs::File::open(path) else {
            continue;
        };
        let mut raw = String::new();
        if file.take(256 * 1024).read_to_string(&mut raw).is_ok() {
            let parsed = parse_lrc(&raw);
            if !parsed.is_empty() {
                return Some(parsed);
            }
        }
    }
    None
}

impl IslandModuleHub {
    /// Updates the live GSMTC snapshot, filters against `prefs.media_source_mode`, extracts
    /// dominant album cover color, resolves local/online lyrics, and returns the ready-to-push
    /// [`IslandMediaActivity`] (or `None` when inactive/filtered out).
    pub(crate) fn update_media_snapshot(
        &self,
        snap: IslandMediaSnapshot,
        volume_01: f32,
        muted: bool,
    ) -> Option<IslandMediaActivity> {
        let next_thumb_sig = snap.thumbnail_rgba.as_ref().map(thumbnail_fingerprint);
        let need_decode_thumb = {
            let m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.cached_thumbnail_sig != next_thumb_sig
        };
        let decoded_thumb = if need_decode_thumb {
            let accent = snap
                .thumbnail_rgba
                .as_ref()
                .and_then(extract_dominant_accent_rgb);
            let pixels = snap
                .thumbnail_rgba
                .as_ref()
                .and_then(decode_media_thumbnail_pixels);
            Some((accent, pixels))
        } else {
            None
        };

        let (accepted, app_id, playing) = {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.volume_01 = if volume_01.is_finite() {
                volume_01.clamp(0.0, 1.0)
            } else {
                m.volume_01
            };
            m.muted = muted;
            if (!snap.active && snap.title.trim().is_empty() && snap.artist.trim().is_empty())
                || !media_source_matches_mode(&snap.app_id, m.source_mode)
            {
                m.clear_playback();
                (false, String::new(), false)
            } else {
                let app_id = snap.app_id.clone();
                let playing = snap.is_playing;
                if let Some((accent, pixels)) = decoded_thumb {
                    m.album_accent_rgb = accent;
                    m.cached_thumbnail_sig = next_thumb_sig;
                    m.cached_thumbnail_pixels = pixels;
                }
                m.snapshot = Some(snap);
                m.last_pushed_sig = None;
                (true, app_id, playing)
            }
        };

        self.audio_bridge.sync_media_source(&app_id, playing);
        self.push_snapshot_to_ui();
        if !accepted {
            return None;
        }
        let act = self.build_live_media_activity();
        if let Some(ref a) = act {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.last_pushed_sig =
                Some(MediaPushSignature::from_activity(a, m.cached_thumbnail_sig));
        }
        act
    }

    /// Updates cached master volume/mute state and returns a refreshed [`IslandMediaActivity`]
    /// if a media session is currently active.
    pub(crate) fn update_media_volume(
        &self,
        volume_01: f32,
        muted: bool,
    ) -> Option<IslandMediaActivity> {
        let has_media = {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if volume_01.is_finite() {
                m.volume_01 = volume_01.clamp(0.0, 1.0);
            }
            m.muted = muted;
            m.snapshot.is_some()
        };
        if has_media {
            self.build_live_media_activity()
        } else {
            None
        }
    }

    /// Computes a fresh [`IslandMediaActivity`] using live timeline extrapolation plus local
    /// `.lrc` / `SenseService::query_lyric_window` multi-line lyrics.
    pub(crate) fn build_live_media_activity(&self) -> Option<IslandMediaActivity> {
        let lyrics_dir = self.host_bridge().and_then(|h| h.lyrics_dir());
        let now_ms = current_unix_ms();

        let (snap, cached_pixels, volume_01, muted, offset_ms, allow_online, local_win) = {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let snap = m.snapshot.clone()?;
            let pos_ms = compute_extrapolated_position_ms(&snap, now_ms) as i64;
            let offset_ms = m.lyric_offset_ms;
            let cached_pixels = m.cached_thumbnail_pixels.clone();
            let local_win = m
                .resolve_local_lrc(lyrics_dir.as_deref(), &snap.artist, &snap.title)
                .map(|parsed| parsed.display_window_at(pos_ms, offset_ms));
            (
                snap,
                cached_pixels,
                m.volume_01,
                m.muted,
                offset_ms,
                m.online_lyrics_enabled,
                local_win,
            )
        };

        let pos_ms = compute_extrapolated_position_ms(&snap, now_ms) as i64;
        let duration_secs = (snap.duration_ms / 1000).min(u32::MAX as u64) as u32;
        let lyric_window: LyricDisplayWindow = if let Some(win) = local_win {
            win
        } else if !snap.title.trim().is_empty() {
            self.sense.query_lyric_window(
                &snap.artist,
                &snap.title,
                duration_secs,
                pos_ms,
                offset_ms,
                allow_online,
            )
        } else {
            LyricDisplayWindow::default()
        };

        let (eff_vol, eff_muted) = self
            .audio_bridge
            .current_media_session_volume()
            .unwrap_or((volume_01, muted));
        build_island_media_activity_with_thumbnail(
            &snap,
            Some(cached_pixels),
            Some(&lyric_window),
            "",
            eff_vol,
            eff_muted,
            now_ms,
        )
    }

    /// Re-evaluates the active media activity (progress + lyrics) and forwards it to the wired
    /// controller callback only when something visible actually changed.
    pub(crate) fn push_live_media_to_runtime(&self) {
        if !self.lock_state().flags.media {
            return;
        }
        let has_snapshot = {
            let m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            match m.snapshot.as_ref() {
                None => false,
                Some(snap) if !snap.is_playing && m.last_pushed_sig.is_some() => false,
                Some(_) => true,
            }
        };
        if !has_snapshot {
            return;
        }
        let push_cb = self
            .on_media_activity
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(cb) = push_cb else {
            return;
        };
        if let Some(act) = self.build_live_media_activity() {
            let should_push = {
                let mut m = self
                    .media_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let sig = MediaPushSignature::from_activity(&act, m.cached_thumbnail_sig);
                if m.last_pushed_sig.as_ref() == Some(&sig) {
                    false
                } else {
                    m.last_pushed_sig = Some(sig);
                    true
                }
            };
            if should_push {
                cb(act);
            }
        }
    }

    pub(super) fn invalidate_last_media_push(&self) {
        self.media_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_pushed_sig = None;
    }

    pub(super) fn current_album_accent_rgb(&self) -> Option<[u8; 3]> {
        self.media_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .album_accent_rgb
    }

    pub(super) fn handle_media_seek_bps(&self, bps: u16) -> bool {
        let target_ms = {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(ref mut snap) = m.snapshot else {
                return false;
            };
            if snap.duration_ms == 0 {
                return false;
            }
            let clamped_bps = u128::from(bps.min(10_000));
            let pos = ((u128::from(snap.duration_ms) * clamped_bps) / 10_000) as u64;
            snap.position_ms = pos;
            snap.timeline_updated_unix_ms = current_unix_ms();
            pos
        };
        if let Some(host) = self.host_bridge() {
            host.media_seek_position_ms(target_ms);
        }
        self.invalidate_last_media_push();
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_set_volume_percent(&self, percent: u8) -> bool {
        let clamped = percent.min(100);
        {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.volume_01 = f32::from(clamped) / 100.0;
            m.muted = false;
            m.last_pushed_sig = None;
        }
        if !self.audio_bridge.set_current_media_volume_percent(clamped)
            && let Some(host) = self.host_bridge()
        {
            host.set_media_volume_percent(clamped);
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_toggle_mute(&self) -> bool {
        if let Some(next_muted) = self.audio_bridge.toggle_current_media_mute() {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.muted = next_muted;
            m.last_pushed_sig = None;
            drop(m);
            self.push_live_media_to_runtime();
            return true;
        }
        let next_muted = {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.muted = !m.muted;
            m.last_pushed_sig = None;
            m.muted
        };
        if let Some(host) = self.host_bridge() {
            host.set_media_muted(next_muted);
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_set_app_volume(&self, group_id: u64, percent: u8) -> bool {
        let ok = self
            .audio_bridge
            .set_app_volume_percent(group_id, percent.min(100));
        if ok {
            self.invalidate_last_media_push();
            self.push_live_media_to_runtime();
        }
        ok
    }

    pub(super) fn handle_media_toggle_app_mute(&self, group_id: u64) -> bool {
        let ok = self.audio_bridge.toggle_app_mute(group_id).is_some();
        if ok {
            self.invalidate_last_media_push();
            self.push_live_media_to_runtime();
        }
        ok
    }

    pub(super) fn handle_media_toggle_island_lyrics(&self) -> bool {
        if let Some(host) = self.host_bridge() {
            let _ = host.toggle_resident_lyric_takeover();
        }
        true
    }

    pub(super) fn handle_media_adjust_lyric_offset_ms(&self, delta_ms: i32) -> bool {
        let updated = if let Some(host) = self.host_bridge() {
            host.adjust_lyric_offset_ms(delta_ms)
        } else {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.lyric_offset_ms = (m.lyric_offset_ms + delta_ms).clamp(-5000, 5000);
            m.lyric_offset_ms
        };
        {
            let mut m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.lyric_offset_ms = updated;
            m.last_pushed_sig = None;
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_retry_lyrics(&self) -> bool {
        let target = {
            let m = self
                .media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            m.snapshot.as_ref().map(|s| {
                (
                    s.artist.clone(),
                    s.title.clone(),
                    (s.duration_ms / 1000).min(u32::MAX as u64) as u32,
                )
            })
        };
        if let Some((artist, title, duration_secs)) = target
            && !title.trim().is_empty()
        {
            self.sense
                .retry_online_lyrics(&artist, &title, duration_secs);
            self.invalidate_last_media_push();
            self.push_live_media_to_runtime();
        }
        true
    }
}
