//! Live media timeline extrapolation, dominant album-cover accent extraction, local `.lrc` +
//! online lyrics window synchronization, media UI action handling, and non-blocking TCP RTT
//! proxy latency probing for [`IslandModuleHub`].

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use shell_island_sense::{LyricDisplayWindow, ParsedLyrics, parse_lrc};
use shell_ui::island::IslandMediaActivity;

use crate::os_services::MediaPlaybackSnapshot;

use super::data_bridge::{
    build_island_media_activity, compute_extrapolated_position_ms, extract_dominant_accent_rgb,
    media_source_matches_mode,
};
use super::module_hub::IslandModuleHub;

const NETWORK_RTT_PROBE_INTERVAL: Duration = Duration::from_secs(20);
const NETWORK_RTT_FORCE_COOLDOWN: Duration = Duration::from_secs(2);
const NETWORK_RTT_CONNECT_TIMEOUT: Duration = Duration::from_millis(1_200);

#[derive(Default)]
struct NetworkRttState {
    latency_ms: Option<u32>,
    last_probe_at: Option<Instant>,
}

/// Non-blocking single-flight TCP connect RTT sampler for the Network & Proxy island.
pub(crate) struct NetworkRttProbe {
    in_flight: Arc<AtomicBool>,
    state: Arc<Mutex<NetworkRttState>>,
}

impl Default for NetworkRttProbe {
    fn default() -> Self {
        Self {
            in_flight: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(NetworkRttState::default())),
        }
    }
}

impl NetworkRttProbe {
    pub(crate) fn cached_latency_ms(&self) -> Option<u32> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .latency_ms
    }

    pub(crate) fn clear(&self) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.latency_ms = None;
        st.last_probe_at = None;
    }

    pub(crate) fn maybe_trigger_async(
        &self,
        is_online: bool,
        tun_active: bool,
        force: bool,
        on_done: impl FnOnce() + Send + 'static,
    ) {
        if !is_online {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.latency_ms = None;
            st.last_probe_at = Some(Instant::now());
            return;
        }
        let min_interval = if force {
            NETWORK_RTT_FORCE_COOLDOWN
        } else {
            NETWORK_RTT_PROBE_INTERVAL
        };
        {
            let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if st
                .last_probe_at
                .is_some_and(|prev| prev.elapsed() < min_interval)
            {
                return;
            }
        }
        if self.in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        let in_flight = Arc::clone(&self.in_flight);
        let state = Arc::clone(&self.state);
        let spawned = thread::Builder::new()
            .name("nanoisland-net-rtt".to_owned())
            .spawn(move || {
                let measured = probe_tcp_rtt_ms(tun_active);
                {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.latency_ms = measured;
                    st.last_probe_at = Some(Instant::now());
                }
                in_flight.store(false, Ordering::Release);
                on_done();
            });
        if spawned.is_err() {
            self.in_flight.store(false, Ordering::Release);
        }
    }
}

/// Reads the active Windows system proxy server from `HKCU\...\Internet Settings` if `ProxyEnable != 0`.
pub(crate) fn read_windows_system_proxy_server() -> Option<String> {
    let key = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    let enabled = key.get_u32("ProxyEnable").ok().unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let raw = key.get_string("ProxyServer").ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn parse_proxy_socket_addr(raw: &str) -> Option<SocketAddr> {
    for part in raw.split(';') {
        let entry = part.trim();
        if entry.is_empty() {
            continue;
        }
        let host_port = match entry.split_once('=') {
            Some((scheme, addr))
                if scheme.eq_ignore_ascii_case("https")
                    || scheme.eq_ignore_ascii_case("http")
                    || scheme.eq_ignore_ascii_case("socks") =>
            {
                addr.trim()
            }
            Some(_) => continue,
            None => entry,
        };
        let stripped = host_port
            .strip_prefix("http://")
            .or_else(|| host_port.strip_prefix("https://"))
            .unwrap_or(host_port);
        if let Ok(addr) = stripped.parse::<SocketAddr>() {
            return Some(addr);
        }
        if let Ok(mut resolved) = stripped.to_socket_addrs()
            && let Some(addr) = resolved.next()
        {
            return Some(addr);
        }
    }
    None
}

fn probe_tcp_rtt_ms(tun_active: bool) -> Option<u32> {
    let cf = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 443);
    let ali = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(223, 5, 5, 5)), 443);
    let mut targets = Vec::with_capacity(3);
    if tun_active {
        targets.push(cf);
        targets.push(ali);
    } else {
        if let Some(proxy_raw) = read_windows_system_proxy_server()
            && let Some(proxy_addr) = parse_proxy_socket_addr(&proxy_raw)
        {
            targets.push(proxy_addr);
        }
        targets.push(ali);
        targets.push(cf);
    }
    for addr in targets {
        let started = Instant::now();
        if let Ok(stream) = TcpStream::connect_timeout(&addr, NETWORK_RTT_CONNECT_TIMEOUT) {
            drop(stream);
            let ms = started.elapsed().as_millis().clamp(1, 9_999) as u32;
            return Some(ms);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Live Media + Lyrics Tracker owned by IslandModuleHub
// ---------------------------------------------------------------------------

#[derive(Default)]
pub(super) struct HubMediaState {
    pub(super) snapshot: Option<MediaPlaybackSnapshot>,
    pub(super) album_accent_rgb: Option<[u8; 3]>,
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
        self.local_lrc_track = (String::new(), String::new());
        self.local_lrc_parsed = None;
    }

    fn resolve_local_lrc(&mut self, lyrics_dir: Option<&Path>, artist: &str, title: &str) -> Option<&ParsedLyrics> {
        let key = (artist.to_owned(), title.to_owned());
        if self.local_lrc_track != key {
            self.local_lrc_track = key;
            self.local_lrc_parsed = lyrics_dir.and_then(|dir| load_local_lrc_parsed(dir, artist, title));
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

fn resolve_lyrics_dir(rt: Option<&crate::state::ShellRuntime>) -> Option<PathBuf> {
    let rt = rt?;
    let store = rt.settings_store.lock().ok()?;
    Some(store.path().parent()?.join("lyrics"))
}

impl IslandModuleHub {
    /// Updates the live GSMTC snapshot, filters against `prefs.media_source_mode`, extracts
    /// dominant album cover color, resolves local/online lyrics, and returns the ready-to-push
    /// [`IslandMediaActivity`] (or `None` when inactive/filtered out).
    pub(crate) fn update_media_snapshot(
        &self,
        snap: MediaPlaybackSnapshot,
        volume_01: f32,
        muted: bool,
    ) -> Option<IslandMediaActivity> {
        let accent = snap
            .thumbnail_rgba
            .as_ref()
            .and_then(extract_dominant_accent_rgb);

        let accepted = {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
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
                false
            } else {
                m.snapshot = Some(snap);
                m.album_accent_rgb = accent;
                true
            }
        };

        self.push_snapshot_to_ui();
        if !accepted {
            return None;
        }
        self.build_live_media_activity()
    }

    /// Updates cached master volume/mute state and returns a refreshed [`IslandMediaActivity`]
    /// if a media session is currently active.
    pub(crate) fn update_media_volume(&self, volume_01: f32, muted: bool) -> Option<IslandMediaActivity> {
        let has_media = {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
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
    /// `.lrc` / `SenseService::query_lyric_window` multi-line lyrics (never faking song titles).
    pub(crate) fn build_live_media_activity(&self) -> Option<IslandMediaActivity> {
        let rt = self.upgrade_runtime();
        let lyrics_dir = resolve_lyrics_dir(rt.as_deref());
        let now_ms = current_unix_ms();

        let (snap, volume_01, muted, offset_ms, allow_online, local_win) = {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            let snap = m.snapshot.clone()?;
            let pos_ms = compute_extrapolated_position_ms(&snap, now_ms) as i64;
            let offset_ms = m.lyric_offset_ms;
            let local_win = m
                .resolve_local_lrc(lyrics_dir.as_deref(), &snap.artist, &snap.title)
                .map(|parsed| parsed.display_window_at(pos_ms, offset_ms));
            (
                snap,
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

        build_island_media_activity(&snap, Some(&lyric_window), "", volume_01, muted, now_ms)
    }

    /// Re-evaluates the active media activity (progress + lyrics) and pushes it to `ShellRuntime`
    /// if a track is currently loaded.
    pub(crate) fn push_live_media_to_runtime(&self) {
        if !self.lock_state().flags.media {
            return;
        }
        let Some(rt) = self.upgrade_runtime() else {
            return;
        };
        if let Some(act) = self.build_live_media_activity() {
            rt.push_island_media(act);
        }
    }

    pub(super) fn current_album_accent_rgb(&self) -> Option<[u8; 3]> {
        self.media_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .album_accent_rgb
    }

    pub(super) fn handle_media_seek_bps(&self, bps: u16) -> bool {
        let target_ms = {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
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
        if let Some(rt) = self.upgrade_runtime() {
            rt.media_seek_position_ms(target_ms);
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_set_volume_percent(&self, percent: u8) -> bool {
        let clamped = percent.min(100);
        {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.volume_01 = f32::from(clamped) / 100.0;
            m.muted = false;
        }
        if let Some(rt) = self.upgrade_runtime() {
            rt.island_set_media_volume_percent(clamped);
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_toggle_mute(&self) -> bool {
        let next_muted = {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.muted = !m.muted;
            m.muted
        };
        if let Some(rt) = self.upgrade_runtime() {
            rt.island_set_media_muted(next_muted);
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_toggle_island_lyrics(&self) -> bool {
        if let Some(rt) = self.upgrade_runtime() {
            let _ = rt.island_toggle_resident_lyric_takeover();
        }
        true
    }

    pub(super) fn handle_media_adjust_lyric_offset_ms(&self, delta_ms: i32) -> bool {
        let updated = if let Some(rt) = self.upgrade_runtime() {
            rt.island_adjust_lyric_offset_ms(delta_ms)
        } else {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.lyric_offset_ms = (m.lyric_offset_ms + delta_ms).clamp(-5000, 5000);
            m.lyric_offset_ms
        };
        {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.lyric_offset_ms = updated;
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_retry_lyrics(&self) -> bool {
        let target = {
            let m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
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
            self.push_live_media_to_runtime();
        }
        true
    }
}
