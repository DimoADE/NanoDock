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
    build_island_media_activity_with_thumbnail, compute_extrapolated_position_ms,
    decode_media_thumbnail_pixels, extract_dominant_accent_rgb, media_source_matches_mode,
};
use super::module_hub::IslandModuleHub;

const NETWORK_RTT_PROBE_INTERVAL: Duration = Duration::from_secs(20);
const NETWORK_RTT_FORCE_COOLDOWN: Duration = Duration::from_secs(2);
const NETWORK_RTT_CONNECT_TIMEOUT: Duration = Duration::from_millis(1_200);
const NETWORK_GEO_PROBE_INTERVAL: Duration = Duration::from_secs(300);
const NETWORK_GEO_RETRY_INTERVAL: Duration = Duration::from_secs(60);
const NETWORK_GEO_FORCE_COOLDOWN: Duration = Duration::from_secs(5);
const NETWORK_GEO_HTTP_TIMEOUT: Duration = Duration::from_millis(2_400);
const NETWORK_GEO_MAX_BODY_BYTES: usize = 32 * 1024;
const NETWORK_GEO_ENDPOINTS: &[&str] = &[
    "https://ipwho.is/",
    "https://api.ip.sb/geoip",
    "http://ip-api.com/json/?lang=zh-CN",
];

/// Cached asynchronous network telemetry (TCP connect RTT + public exit IP & geo location).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NetworkProbeSnapshot {
    pub(crate) latency_ms: Option<u32>,
    pub(crate) public_ip: String,
    pub(crate) ip_location: String,
}

#[derive(Default)]
struct NetworkRttState {
    latency_ms: Option<u32>,
    last_probe_at: Option<Instant>,
    public_ip: String,
    ip_location: String,
    last_geo_probe_at: Option<Instant>,
}

/// Non-blocking single-flight TCP connect RTT + public IP/location sampler for the Network &
/// Proxy island.
pub(crate) struct NetworkRttProbe {
    in_flight: Arc<AtomicBool>,
    geo_in_flight: Arc<AtomicBool>,
    state: Arc<Mutex<NetworkRttState>>,
}

impl Default for NetworkRttProbe {
    fn default() -> Self {
        Self {
            in_flight: Arc::new(AtomicBool::new(false)),
            geo_in_flight: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(NetworkRttState::default())),
        }
    }
}

impl NetworkRttProbe {
    pub(crate) fn cached_snapshot(&self) -> NetworkProbeSnapshot {
        let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        NetworkProbeSnapshot {
            latency_ms: st.latency_ms,
            public_ip: st.public_ip.clone(),
            ip_location: st.ip_location.clone(),
        }
    }

    pub(crate) fn clear(&self) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.latency_ms = None;
        st.last_probe_at = None;
        st.public_ip.clear();
        st.ip_location.clear();
        st.last_geo_probe_at = None;
    }

    pub(crate) fn maybe_trigger_async(
        &self,
        is_online: bool,
        tun_active: bool,
        force: bool,
        on_done: impl Fn() + Send + Sync + 'static,
    ) {
        let on_done: Arc<dyn Fn() + Send + Sync> = Arc::new(on_done);
        if !is_online {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let changed =
                st.latency_ms.is_some() || !st.public_ip.is_empty() || !st.ip_location.is_empty();
            st.latency_ms = None;
            st.public_ip.clear();
            st.ip_location.clear();
            let now = Instant::now();
            st.last_probe_at = Some(now);
            st.last_geo_probe_at = Some(now);
            drop(st);
            if changed {
                on_done();
            }
            return;
        }
        self.spawn_rtt_probe_if_due(tun_active, force, Arc::clone(&on_done));
        self.spawn_geo_probe_if_due(tun_active, force, on_done);
    }

    fn spawn_rtt_probe_if_due(
        &self,
        tun_active: bool,
        force: bool,
        on_done: Arc<dyn Fn() + Send + Sync>,
    ) {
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

    fn spawn_geo_probe_if_due(
        &self,
        tun_active: bool,
        force: bool,
        on_done: Arc<dyn Fn() + Send + Sync>,
    ) {
        let due = {
            let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let min_interval = if force {
                NETWORK_GEO_FORCE_COOLDOWN
            } else if st.public_ip.is_empty() {
                NETWORK_GEO_RETRY_INTERVAL
            } else {
                NETWORK_GEO_PROBE_INTERVAL
            };
            st.last_geo_probe_at
                .is_none_or(|prev| prev.elapsed() >= min_interval)
        };
        if !due || self.geo_in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        let geo_in_flight = Arc::clone(&self.geo_in_flight);
        let state = Arc::clone(&self.state);
        let spawned = thread::Builder::new()
            .name("nanoisland-net-geo".to_owned())
            .spawn(move || {
                let probed = probe_public_ip_and_location(tun_active);
                let updated = {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.last_geo_probe_at = Some(Instant::now());
                    if let Some((ip, loc)) = probed {
                        let changed = st.public_ip != ip || st.ip_location != loc;
                        st.public_ip = ip;
                        st.ip_location = loc;
                        changed
                    } else {
                        false
                    }
                };
                geo_in_flight.store(false, Ordering::Release);
                if updated {
                    on_done();
                }
            });
        if spawned.is_err() {
            self.geo_in_flight.store(false, Ordering::Release);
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

/// Extracts an HTTP CONNECT proxy URL (`http://host:port`) from a Windows `ProxyServer` string
/// (returns `None` for SOCKS-only entries since `ureq` builds without `socks-proxy`).
pub(crate) fn parse_http_proxy_url(raw: &str) -> Option<String> {
    let mut fallback_http = None;
    for part in raw.split(';') {
        let entry = part.trim();
        if entry.is_empty() {
            continue;
        }
        match entry.split_once('=') {
            Some((scheme, addr)) if scheme.eq_ignore_ascii_case("https") => {
                if let Some(url) = normalize_http_proxy_addr(addr) {
                    return Some(url);
                }
            }
            Some((scheme, addr)) if scheme.eq_ignore_ascii_case("http") => {
                if fallback_http.is_none() {
                    fallback_http = normalize_http_proxy_addr(addr);
                }
            }
            Some(_) => continue,
            None => {
                if let Some(url) = normalize_http_proxy_addr(entry) {
                    return Some(url);
                }
            }
        }
    }
    fallback_http
}

fn normalize_http_proxy_addr(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("socks") {
        return None;
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(trimmed.to_owned())
    } else {
        Some(format!("http://{trimmed}"))
    }
}

/// Parses public IP and human-readable location (`country · city`) from keyless GeoIP JSON
/// responses (`ipwho.is`, `api.ip.sb/geoip`, `ip-api.com`).
pub(crate) fn parse_geo_ip_json(raw: &str) -> Option<(String, String)> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    if value.get("success").and_then(serde_json::Value::as_bool) == Some(false) {
        return None;
    }
    if value
        .get("status")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| !s.eq_ignore_ascii_case("success"))
    {
        return None;
    }
    let ip_str = value
        .get("ip")
        .or_else(|| value.get("query"))
        .and_then(serde_json::Value::as_str)?
        .trim();
    if ip_str.parse::<IpAddr>().is_err() {
        return None;
    }
    let country = value
        .get("country")
        .or_else(|| value.get("country_name"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let city = value
        .get("city")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let region = value
        .get("regionName")
        .or_else(|| value.get("region"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let sub = city.or(region);
    let location = match (country, sub) {
        (Some(c), Some(s)) if !c.eq_ignore_ascii_case(s) => format!("{c} · {s}"),
        (Some(c), _) => c.to_owned(),
        (None, Some(s)) => s.to_owned(),
        (None, None) => String::new(),
    };
    Some((ip_str.to_owned(), location))
}

fn build_geo_probe_agent(tun_active: bool) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let proxy = if tun_active {
        None
    } else {
        read_windows_system_proxy_server()
            .and_then(|raw| parse_http_proxy_url(&raw))
            .and_then(|url| ureq::Proxy::new(&url).ok())
            .or_else(ureq::Proxy::try_from_env)
    };
    let mut builder = ureq::config::Config::builder()
        .tls_config(tls)
        .timeout_global(Some(NETWORK_GEO_HTTP_TIMEOUT))
        .max_redirects(2);
    if let Some(p) = proxy {
        builder = builder.proxy(Some(p));
    }
    builder.build().into()
}

fn probe_public_ip_and_location(tun_active: bool) -> Option<(String, String)> {
    let agent = build_geo_probe_agent(tun_active);
    for &url in NETWORK_GEO_ENDPOINTS {
        let Ok(resp) = agent
            .get(url)
            .header("User-Agent", concat!("NanoDock/", env!("CARGO_PKG_VERSION")))
            .header("Accept", "application/json")
            .call()
        else {
            continue;
        };
        let mut buf = Vec::new();
        if resp
            .into_body()
            .into_reader()
            .take(NETWORK_GEO_MAX_BODY_BYTES as u64)
            .read_to_end(&mut buf)
            .is_err()
        {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&buf) else {
            continue;
        };
        if let Some(parsed) = parse_geo_ip_json(text) {
            return Some(parsed);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Live Media + Lyrics Tracker owned by IslandModuleHub
// ---------------------------------------------------------------------------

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
    fn from_activity(act: &IslandMediaActivity, thumbnail_sig: Option<(u32, u32, usize, u64)>) -> Self {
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
    pub(super) snapshot: Option<MediaPlaybackSnapshot>,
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
    let store = rt.stores.settings_store.lock().ok()?;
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
        let next_thumb_sig = snap.thumbnail_rgba.as_ref().map(thumbnail_fingerprint);
        let need_decode_thumb = {
            let m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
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
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.last_pushed_sig = Some(MediaPushSignature::from_activity(a, m.cached_thumbnail_sig));
        }
        act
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

        let (snap, cached_pixels, volume_01, muted, offset_ms, allow_online, local_win) = {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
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

    /// Re-evaluates the active media activity (progress + lyrics) and pushes it to `ShellRuntime`
    /// only when something visible actually changed (skipping idle/paused redundant pushes).
    pub(crate) fn push_live_media_to_runtime(&self) {
        if !self.lock_state().flags.media {
            return;
        }
        let has_snapshot = {
            let m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            match m.snapshot.as_ref() {
                None => false,
                // When paused and already pushed at least once, timeline does not advance;
                // user actions (seek/volume/mute/lyrics retry) invalidate `last_pushed_sig`.
                Some(snap) if !snap.is_playing && m.last_pushed_sig.is_some() => false,
                Some(_) => true,
            }
        };
        if !has_snapshot {
            return;
        }
        let Some(rt) = self.upgrade_runtime() else {
            return;
        };
        if let Some(act) = self.build_live_media_activity() {
            let should_push = {
                let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
                let sig = MediaPushSignature::from_activity(&act, m.cached_thumbnail_sig);
                if m.last_pushed_sig.as_ref() == Some(&sig) {
                    false
                } else {
                    m.last_pushed_sig = Some(sig);
                    true
                }
            };
            if should_push {
                rt.push_island_media(act);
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
        self.invalidate_last_media_push();
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_set_volume_percent(&self, percent: u8) -> bool {
        let clamped = percent.min(100);
        {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.volume_01 = f32::from(clamped) / 100.0;
            m.muted = false;
            m.last_pushed_sig = None;
        }
        // Prefer per-app CoreAudio session volume for the active media player; fall back to
        // master volume only when no matching session is present.
        if !self.audio_bridge.set_current_media_volume_percent(clamped)
            && let Some(rt) = self.upgrade_runtime()
        {
            rt.island_set_media_volume_percent(clamped);
        }
        self.push_live_media_to_runtime();
        true
    }

    pub(super) fn handle_media_toggle_mute(&self) -> bool {
        if let Some(next_muted) = self.audio_bridge.toggle_current_media_mute() {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.muted = next_muted;
            m.last_pushed_sig = None;
            drop(m);
            self.push_live_media_to_runtime();
            return true;
        }
        let next_muted = {
            let mut m = self.media_state.lock().unwrap_or_else(PoisonError::into_inner);
            m.muted = !m.muted;
            m.last_pushed_sig = None;
            m.muted
        };
        if let Some(rt) = self.upgrade_runtime() {
            rt.island_set_media_muted(next_muted);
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
            m.last_pushed_sig = None;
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
            self.invalidate_last_media_push();
            self.push_live_media_to_runtime();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_geo_ip_json_supports_all_fallback_providers_and_rejects_errors() {
        let ipwho = r#"{"ip":"203.0.113.10","success":true,"country":"Japan","city":"Tokyo"}"#;
        assert_eq!(
            parse_geo_ip_json(ipwho),
            Some(("203.0.113.10".to_owned(), "Japan · Tokyo".to_owned()))
        );

        let ipsb = r#"{"ip":"198.51.100.8","country":"Hong Kong","city":"Hong Kong"}"#;
        assert_eq!(
            parse_geo_ip_json(ipsb),
            Some(("198.51.100.8".to_owned(), "Hong Kong".to_owned()))
        );

        let ipapi = r#"{"status":"success","country":"日本","regionName":"东京都","city":"东京","query":"192.0.2.5"}"#;
        assert_eq!(
            parse_geo_ip_json(ipapi),
            Some(("192.0.2.5".to_owned(), "日本 · 东京".to_owned()))
        );

        assert!(parse_geo_ip_json(r#"{"success":false,"ip":"1.1.1.1"}"#).is_none());
        assert!(parse_geo_ip_json(r#"{"status":"fail","query":"1.1.1.1"}"#).is_none());
        assert!(parse_geo_ip_json(r#"{"ip":"not-an-ip","country":"JP"}"#).is_none());
        assert!(parse_geo_ip_json("<html>502 Bad Gateway</html>").is_none());
    }

    #[test]
    fn parse_http_proxy_url_extracts_windows_registry_proxy_formats() {
        assert_eq!(
            parse_http_proxy_url("127.0.0.1:7890"),
            Some("http://127.0.0.1:7890".to_owned())
        );
        assert_eq!(
            parse_http_proxy_url("http=127.0.0.1:7890;https=127.0.0.1:7891;ftp=127.0.0.1:7892"),
            Some("http://127.0.0.1:7891".to_owned())
        );
        assert_eq!(
            parse_http_proxy_url("http://127.0.0.1:10809"),
            Some("http://127.0.0.1:10809".to_owned())
        );
        assert_eq!(parse_http_proxy_url("socks=127.0.0.1:1080"), None);
    }

    #[test]
    fn network_probe_offline_clears_cached_snapshot() {
        let probe = NetworkRttProbe::default();
        {
            let mut st = probe.state.lock().unwrap();
            st.latency_ms = Some(42);
            st.public_ip = "203.0.113.5".into();
            st.ip_location = "日本 · 东京".into();
        }
        let called = Arc::new(AtomicBool::new(false));
        let called_cb = Arc::clone(&called);
        probe.maybe_trigger_async(false, false, false, move || {
            called_cb.store(true, Ordering::SeqCst);
        });
        assert!(called.load(Ordering::SeqCst));
        assert_eq!(probe.cached_snapshot(), NetworkProbeSnapshot::default());
    }
}
