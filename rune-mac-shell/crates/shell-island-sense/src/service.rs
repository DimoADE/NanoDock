//! Unified [`SenseService`] implementing [`IslandServiceProvider`] across IM micro-alerts,
//! hardware privacy indicators, wireless peripherals, input HUD, and online lyrics.
//!
//! Every sub-sensor can be toggled independently via [`SenseServiceConfig`]; disabled sensors
//! perform **zero** OS polling.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use shell_island_core::{
    IslandAction, IslandAlertBanner, IslandAlertKind, IslandModuleId, IslandServiceProvider,
    IslandServiceStatus, SenseAction, SenseDevicesSnapshot,
};

use crate::im_monitor::{ImMonitor, ImMonitorConfig, focus_im_app, focus_im_window};
use crate::im_win32::{enumerate_im_and_screen_share, is_window_alive};
use crate::input_hud::{InputHudMonitor, poll_caps_lock_state, poll_foreground_ime_static};
use crate::online_lyrics::{LyricDisplayWindow, OnlineLyricsEngine, ParsedLyrics, TrackQuery};
use crate::privacy::{
    PrivacyMonitor, probe_live_privacy_state_with_screen_share, toggle_default_microphone_mute,
};
use crate::wireless::{
    DEFAULT_LOW_BATTERY_THRESHOLD, DeviceCompatRule, RawWirelessDevice, WirelessMonitor,
    WirelessMonitorConfig, discover_win32_bluetooth_devices,
};

const DEFAULT_POLL_INTERVAL_MS: u64 = 1_000;
const INPUT_HUD_POLL_INTERVAL_MS: u64 = 50;
const WIRELESS_POLL_EVERY_MS: u64 = 30_000;
const ENUM_WINDOWS_IDLE_FALLBACK_MS: u64 = 5_000;
const MAX_PENDING_ALERTS: usize = 32;

const fn default_true() -> bool {
    true
}

/// Per-module enable switches and tuning knobs for [`SenseService`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenseServiceConfig {
    pub enable_im_monitor: bool,
    pub im_show_preview: bool,
    #[serde(default = "default_true")]
    pub im_enable_wechat: bool,
    #[serde(default = "default_true")]
    pub im_enable_qq: bool,
    #[serde(default = "default_true")]
    pub im_enable_wecom: bool,
    #[serde(default = "default_true")]
    pub im_enable_feishu: bool,
    #[serde(default = "default_true")]
    pub im_enable_dingtalk: bool,
    pub enable_privacy_monitor: bool,
    pub enable_wireless_monitor: bool,
    pub wireless_low_battery_threshold: u8,
    pub enable_input_hud: bool,
    pub enable_online_lyrics: bool,
    pub poll_interval_ms: u64,
    pub lyrics_cache_dir: Option<PathBuf>,
}

impl Default for SenseServiceConfig {
    fn default() -> Self {
        Self {
            enable_im_monitor: true,
            im_show_preview: false,
            im_enable_wechat: true,
            im_enable_qq: true,
            im_enable_wecom: true,
            im_enable_feishu: true,
            im_enable_dingtalk: true,
            enable_privacy_monitor: true,
            enable_wireless_monitor: true,
            wireless_low_battery_threshold: DEFAULT_LOW_BATTERY_THRESHOLD,
            enable_input_hud: true,
            enable_online_lyrics: true,
            poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
            lyrics_cache_dir: None,
        }
    }
}

impl SenseServiceConfig {
    pub const fn any_polling_enabled(&self) -> bool {
        self.enable_im_monitor
            || self.enable_privacy_monitor
            || self.enable_wireless_monitor
            || self.enable_input_hud
    }

    pub const fn enabled_module_count(&self) -> usize {
        (self.enable_im_monitor as usize)
            + (self.enable_privacy_monitor as usize)
            + (self.enable_wireless_monitor as usize)
            + (self.enable_input_hud as usize)
            + (self.enable_online_lyrics as usize)
    }
}

struct SenseState {
    config: SenseServiceConfig,
    active_subtab: u8,
    messages_subtab: u8,
    im: ImMonitor,
    privacy: PrivacyMonitor,
    wireless: WirelessMonitor,
    input_hud: InputHudMonitor,
    pending_alerts: Vec<IslandAlertBanner>,
    last_regular_poll: Option<Instant>,
    last_wireless_poll: Option<Instant>,
    force_wireless_refresh: bool,
    last_enum_windows_rev: u64,
    last_enum_windows_at: Option<Instant>,
}

impl SenseState {
    fn new(config: SenseServiceConfig) -> Self {
        let im = ImMonitor::new(ImMonitorConfig {
            enabled: config.enable_im_monitor,
            show_preview: config.im_show_preview,
            auto_clear_on_focus: true,
            enable_wechat: config.im_enable_wechat,
            enable_qq: config.im_enable_qq,
            enable_wecom: config.im_enable_wecom,
            enable_feishu: config.im_enable_feishu,
            enable_dingtalk: config.im_enable_dingtalk,
        });
        let privacy = PrivacyMonitor::new(config.enable_privacy_monitor);
        let wireless = WirelessMonitor::new(WirelessMonitorConfig {
            enabled: config.enable_wireless_monitor,
            low_battery_threshold: config.wireless_low_battery_threshold,
        });
        let input_hud = InputHudMonitor::new(config.enable_input_hud);
        Self {
            config,
            active_subtab: 0,
            messages_subtab: 0,
            im,
            privacy,
            wireless,
            input_hud,
            pending_alerts: Vec::new(),
            last_regular_poll: None,
            last_wireless_poll: None,
            force_wireless_refresh: true,
            last_enum_windows_rev: 0,
            last_enum_windows_at: None,
        }
    }

    fn apply_config(&mut self, config: SenseServiceConfig) {
        self.im.set_config(ImMonitorConfig {
            enabled: config.enable_im_monitor,
            show_preview: config.im_show_preview,
            auto_clear_on_focus: true,
            enable_wechat: config.im_enable_wechat,
            enable_qq: config.im_enable_qq,
            enable_wecom: config.im_enable_wecom,
            enable_feishu: config.im_enable_feishu,
            enable_dingtalk: config.im_enable_dingtalk,
        });
        self.privacy.set_enabled(config.enable_privacy_monitor);
        self.wireless.set_config(WirelessMonitorConfig {
            enabled: config.enable_wireless_monitor,
            low_battery_threshold: config.wireless_low_battery_threshold,
        });
        self.input_hud.set_enabled(config.enable_input_hud);
        if config.enable_wireless_monitor && !self.config.enable_wireless_monitor {
            self.force_wireless_refresh = true;
        }
        self.config = config;
    }

    fn push_alerts(&mut self, alerts: Vec<IslandAlertBanner>) {
        if alerts.is_empty() {
            return;
        }
        for alert in alerts {
            // Supersede any stale unconsumed CapsLock / IME HUD alert of the same category so
            // rapid consecutive toggles immediately show the latest state.
            if alert.kind == IslandAlertKind::InputHud {
                if alert.id.starts_with("input:caps:") {
                    self.pending_alerts.retain(|existing| {
                        !(existing.kind == IslandAlertKind::InputHud
                            && existing.id.starts_with("input:caps:"))
                    });
                } else if alert.id.starts_with("input:ime:") {
                    self.pending_alerts.retain(|existing| {
                        !(existing.kind == IslandAlertKind::InputHud
                            && existing.id.starts_with("input:ime:"))
                    });
                }
            }
            self.pending_alerts.push(alert);
        }
        if self.pending_alerts.len() > MAX_PENDING_ALERTS {
            let drop_count = self.pending_alerts.len() - MAX_PENDING_ALERTS;
            self.pending_alerts.drain(..drop_count);
        }
    }

    fn build_snapshot(&self) -> SenseDevicesSnapshot {
        SenseDevicesSnapshot {
            active_subtab: self.active_subtab,
            messages_subtab: self.messages_subtab,
            wireless_devices: if self.config.enable_wireless_monitor {
                self.wireless.devices().to_vec()
            } else {
                Vec::new()
            },
            im_unreads: if self.config.enable_im_monitor {
                self.im.unread_entries()
            } else {
                Vec::new()
            },
            privacy: if self.config.enable_privacy_monitor {
                self.privacy.state().clone()
            } else {
                Default::default()
            },
            caps_lock_on: self.config.enable_input_hud && self.input_hud.caps_lock_on(),
            ime_label: if self.config.enable_input_hud {
                self.input_hud.ime_label().to_owned()
            } else {
                String::new()
            },
        }
    }

    fn take_poll_plan(
        &mut self,
        force_wireless: bool,
        window_rev: u64,
        force_regular: bool,
    ) -> SensorPollPlan {
        let any_enabled = self.config.any_polling_enabled();
        let regular_interval_ms = self.config.poll_interval_ms.clamp(150, 10_000);
        let wireless_forced =
            self.config.enable_wireless_monitor && (force_wireless || self.force_wireless_refresh);
        let window_rev_changed = (self.config.enable_im_monitor
            || self.config.enable_privacy_monitor)
            && window_rev != self.last_enum_windows_rev;
        let regular_due = force_regular
            || wireless_forced
            || window_rev_changed
            || self
                .last_regular_poll
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(regular_interval_ms));
        if regular_due {
            self.last_regular_poll = Some(Instant::now());
        }

        let poll_wireless = if regular_due && self.config.enable_wireless_monitor {
            let due = force_wireless
                || self.force_wireless_refresh
                || self.last_wireless_poll.is_none_or(|t| {
                    t.elapsed() >= Duration::from_millis(WIRELESS_POLL_EVERY_MS)
                });
            if due {
                self.force_wireless_refresh = false;
                self.last_wireless_poll = Some(Instant::now());
            }
            due
        } else {
            false
        };
        let flash_pinned_hwnds = if regular_due && self.config.enable_im_monitor {
            self.im.flash_pinned_hwnds()
        } else {
            Vec::new()
        };
        let need_window_enum = regular_due
            && (self.config.enable_im_monitor || self.config.enable_privacy_monitor)
            && (self.last_enum_windows_at.is_none()
                || window_rev != self.last_enum_windows_rev
                || !flash_pinned_hwnds.is_empty()
                || self.last_enum_windows_at.is_some_and(|t| {
                    t.elapsed() >= Duration::from_millis(ENUM_WINDOWS_IDLE_FALLBACK_MS)
                }));
        if need_window_enum {
            self.last_enum_windows_rev = window_rev;
            self.last_enum_windows_at = Some(Instant::now());
        }
        let interval_ms = if self.config.enable_input_hud {
            INPUT_HUD_POLL_INTERVAL_MS.min(regular_interval_ms)
        } else {
            regular_interval_ms
        };
        SensorPollPlan {
            any_enabled,
            poll_im: self.config.enable_im_monitor && need_window_enum,
            poll_privacy: regular_due && self.config.enable_privacy_monitor,
            poll_screen_share: self.config.enable_privacy_monitor && need_window_enum,
            poll_input_hud: self.config.enable_input_hud,
            poll_wireless,
            flash_pinned_hwnds,
            interval_ms,
        }
    }
}

struct SensorPollPlan {
    any_enabled: bool,
    poll_im: bool,
    poll_privacy: bool,
    poll_screen_share: bool,
    poll_input_hud: bool,
    poll_wireless: bool,
    flash_pinned_hwnds: Vec<isize>,
    interval_ms: u64,
}

type OnChangeCallback = Arc<dyn Fn() + Send + Sync>;

/// Decoupled NanoIsland Sense service aggregating IM, Privacy, Wireless, Input HUD, and Lyrics.
pub struct SenseService {
    state: Arc<Mutex<SenseState>>,
    wake: Arc<(Mutex<u64>, Condvar)>,
    window_topology_rev: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
    on_change: Arc<RwLock<Option<OnChangeCallback>>>,
    lyrics: OnlineLyricsEngine,
}

impl Default for SenseService {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl SenseService {
    pub fn new(config: SenseServiceConfig) -> Self {
        let lyrics = OnlineLyricsEngine::new(64, config.lyrics_cache_dir.clone());
        Self {
            state: Arc::new(Mutex::new(SenseState::new(config))),
            wake: Arc::new((Mutex::new(0), Condvar::new())),
            window_topology_rev: Arc::new(AtomicU64::new(1)),
            running: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
            on_change: Arc::new(RwLock::new(None)),
            lyrics,
        }
    }

    /// Signals from `WindowTracker` WinEvents that top-level window topology or titles changed,
    /// triggering an immediate `EnumWindows` pass instead of busy-polling while idle.
    pub fn notify_window_topology_changed(&self) {
        self.window_topology_rev.fetch_add(1, Ordering::AcqRel);
        self.notify_worker();
    }

    pub fn with_defaults() -> Self {
        Self::new(SenseServiceConfig::default())
    }

    /// Registers a change callback invoked (outside internal locks) whenever IM unreads,
    /// wireless devices, privacy/input HUD state, online lyrics cache, or alert queues change.
    pub fn set_on_change<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let shared: OnChangeCallback = Arc::new(cb);
        {
            let mut slot = self.on_change.write().unwrap_or_else(|e| e.into_inner());
            *slot = Some(Arc::clone(&shared));
        }
        self.lyrics.set_on_change(move || shared());
    }

    pub fn config(&self) -> SenseServiceConfig {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .clone()
    }

    pub fn update_config(&self, config: SenseServiceConfig) {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.apply_config(config);
        }
        self.notify_worker();
    }

    /// Executes one polling pass across enabled sensors only (zero OS calls for disabled items,
    /// and never holds the internal state mutex during Win32/Registry/Bluetooth calls).
    pub fn poll_once(&self) {
        let rev = self.window_topology_rev.fetch_add(1, Ordering::AcqRel) + 1;
        let (_, _, changed) = poll_enabled_sensors_unlocked(&self.state, true, rev, true);
        if changed {
            fire_on_change(&self.on_change);
        }
    }

    /// Returns a read-only [`SenseDevicesSnapshot`] ready for `ModuleHub` / `NanoIslandState`.
    pub fn snapshot(&self) -> SenseDevicesSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .build_snapshot()
    }

    /// Drains all queued alert banners sorted by [`IslandAlertKind::priority`] descending.
    pub fn take_alerts(&self) -> Vec<IslandAlertBanner> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = std::mem::take(&mut st.pending_alerts);
        out.sort_by_key(|a| std::cmp::Reverse(a.kind.priority()));
        out
    }

    /// Feeds an external WPN notification summary into the IM unread monitor.
    pub fn ingest_im_notification(&self, app_id: &str, title: &str, body: &str) {
        self.ingest_im_notification_ex(app_id, "", title, body, true);
    }

    /// Feeds an external WPN notification summary with explicit `app_name` and optional silent
    /// startup seeding (`emit_alert == false`). Fires `on_change` when unread state changes.
    pub fn ingest_im_notification_ex(
        &self,
        app_id: &str,
        app_name: &str,
        title: &str,
        body: &str,
        emit_alert: bool,
    ) {
        let changed = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.config.enable_im_monitor {
                return;
            }
            let before = st.im.unread_entries();
            let alert = st
                .im
                .ingest_notification_ex(app_id, app_name, title, body, emit_alert);
            let has_alert = alert.is_some();
            if let Some(alert) = alert {
                st.push_alerts(vec![alert]);
            }
            has_alert || st.im.unread_entries() != before
        };
        if changed {
            fire_on_change(&self.on_change);
        }
    }

    /// Feeds a taskbar/window flash (`HSHELL_FLASH`) event into the IM unread monitor.
    /// Returns `true` and fires `on_change` if an IM unread entry/alert was updated.
    pub fn ingest_im_window_flash(&self, hwnd: isize, app_id_or_exe: &str, title: &str) -> bool {
        let changed = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.config.enable_im_monitor {
                return false;
            }
            let before = st.im.unread_entries();
            let alert = st.im.ingest_window_flash(hwnd, app_id_or_exe, title);
            let has_alert = alert.is_some();
            if let Some(alert) = alert {
                st.push_alerts(vec![alert]);
            }
            has_alert || st.im.unread_entries() != before
        };
        if changed {
            fire_on_change(&self.on_change);
        }
        changed
    }

    /// Registers a custom peripheral compatibility rule for Bluetooth / 2.4GHz classification.
    pub fn register_wireless_compat_rule(&self, rule: DeviceCompatRule) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.wireless.add_compat_rule(rule);
    }

    /// Feeds an external wireless peripheral observation (e.g. 2.4GHz USB receiver dongle).
    pub fn ingest_wireless_device(&self, device: RawWirelessDevice) {
        let changed = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.config.enable_wireless_monitor {
                return;
            }
            let before = st.wireless.devices().to_vec();
            let alerts = st.wireless.ingest_external_device(device);
            let has_alerts = !alerts.is_empty();
            st.push_alerts(alerts);
            has_alerts || st.wireless.devices() != before.as_slice()
        };
        if changed {
            fire_on_change(&self.on_change);
        }
    }

    /// Bulk-syncs externally discovered Bluetooth peripherals (e.g. WinRT devices from
    /// `OsServicesHub`), pruning stale devices while retaining explicit 2.4GHz dongles.
    /// Fires `on_change` when the reconciled device list or alerts change.
    pub fn sync_external_wireless_devices(&self, devices: Vec<RawWirelessDevice>) {
        let changed = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.config.enable_wireless_monitor {
                return;
            }
            let before = st.wireless.devices().to_vec();
            let alerts = st.wireless.sync_external_bluetooth_devices(devices);
            let has_alerts = !alerts.is_empty();
            st.push_alerts(alerts);
            has_alerts || st.wireless.devices() != before.as_slice()
        };
        if changed {
            fire_on_change(&self.on_change);
        }
    }

    /// Non-blocking online lyrics request (returns `None` immediately when disabled or cache miss).
    pub fn request_online_lyrics(&self, query: TrackQuery) -> Option<ParsedLyrics> {
        let enabled = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .enable_online_lyrics;
        if !enabled {
            return None;
        }
        self.lyrics.request_lyrics_async(query)
    }

    /// Synchronously checks cached lyrics (memory LRU + disk) without network I/O.
    pub fn lookup_cached_lyrics(&self, query: &TrackQuery) -> Option<ParsedLyrics> {
        self.lyrics.lookup_cached(query)
    }

    /// Queries the multi-line synchronized lyric window (`prev_line` / `current_line` /
    /// `next_line`) at `elapsed_ms + offset_ms`.
    ///
    /// - Hits memory/disk cache first.
    /// - When uncached and both `allow_online` and `config.enable_online_lyrics` are `true`,
    ///   triggers an asynchronous online lookup and returns `loading: true`.
    /// - When confirmed absent, returns `has_lyrics: false` and never uses the song title as lyrics.
    pub fn query_lyric_window(
        &self,
        artist: &str,
        title: &str,
        duration_secs: u32,
        elapsed_ms: i64,
        offset_ms: i32,
        allow_online: bool,
    ) -> LyricDisplayWindow {
        let online_allowed = allow_online
            && self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .config
                .enable_online_lyrics;
        self.lyrics.query_lyric_window(
            artist,
            title,
            duration_secs,
            elapsed_ms,
            offset_ms,
            online_allowed,
        )
    }

    /// Clears the negative lyrics cache for `(artist, title, duration_secs)` and immediately
    /// triggers a fresh asynchronous online lookup when online lyrics are enabled.
    pub fn retry_online_lyrics(&self, artist: &str, title: &str, duration_secs: u32) {
        let online_enabled = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .enable_online_lyrics;
        self.lyrics
            .retry_online_lyrics(artist, title, duration_secs, online_enabled);
    }

    pub fn lyrics_engine(&self) -> &OnlineLyricsEngine {
        &self.lyrics
    }

    fn notify_worker(&self) {
        let (lock, cv) = &*self.wake;
        let mut generation = lock.lock().unwrap_or_else(|e| e.into_inner());
        *generation = generation.wrapping_add(1);
        cv.notify_all();
    }
}

impl Drop for SenseService {
    fn drop(&mut self) {
        self.stop();
    }
}

impl IslandServiceProvider for SenseService {
    fn module_id(&self) -> IslandModuleId {
        IslandModuleId::Devices
    }

    fn start(&self) {
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let state = Arc::clone(&self.state);
        let wake = Arc::clone(&self.wake);
        let window_topology_rev = Arc::clone(&self.window_topology_rev);
        let running = Arc::clone(&self.running);
        let on_change = Arc::clone(&self.on_change);

        let spawned = std::thread::Builder::new()
            .name("island-sense".to_owned())
            .spawn(move || {
                sense_worker_loop(&state, &wake, &window_topology_rev, &running, &on_change);
            });

        if let Ok(handle) = spawned {
            let mut slot = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(handle);
        } else {
            self.running.store(false, Ordering::Release);
        }
    }

    fn stop(&self) {
        self.running.store(false, Ordering::Release);
        self.notify_worker();
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(join_handle) = handle {
            let _ = join_handle.join();
        }
    }

    fn status(&self) -> IslandServiceStatus {
        let running = self.running.load(Ordering::Acquire);
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let enabled = st.config.enabled_module_count();
        let devices = st.wireless.devices().len();
        let unreads = st.im.unread_entries().len();
        IslandServiceStatus {
            running,
            healthy: true,
            message: format!("sense modules={enabled}/5 devices={devices} im_unreads={unreads}"),
        }
    }

    fn handle_action(&self, action: &IslandAction) -> bool {
        match action {
            IslandAction::Sense(sense_action) => self.handle_sense_action(sense_action),
            IslandAction::TriggerAlertAction { payload, .. } => {
                if payload == "mute_mic" {
                    self.perform_mute_mic();
                    return true;
                }
                if let Some(raw_hwnd) = payload.strip_prefix("focus_im:")
                    && let Ok(hwnd) = raw_hwnd.parse::<isize>()
                {
                    let _ = focus_im_window(hwnd);
                    return true;
                }
                false
            }
            _ => false,
        }
    }
}

impl SenseService {
    fn handle_sense_action(&self, action: &SenseAction) -> bool {
        match action {
            SenseAction::SetDevicesSubTab(tab) => {
                let changed = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    let next = (*tab).min(1);
                    let prev = st.active_subtab;
                    st.active_subtab = next;
                    prev != next
                };
                if changed {
                    fire_on_change(&self.on_change);
                }
                true
            }
            SenseAction::SetMessagesSubTab(tab) => {
                let changed = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    let next = (*tab).min(1);
                    let prev = st.messages_subtab;
                    st.messages_subtab = next;
                    prev != next
                };
                if changed {
                    fire_on_change(&self.on_change);
                }
                true
            }
            SenseAction::FocusImWindow(hwnd) => {
                let _ = focus_im_window(*hwnd);
                true
            }
            SenseAction::FocusImApp { app, hwnd } => {
                let _ = focus_im_app(*app, *hwnd);
                true
            }
            SenseAction::ClearImUnread(id) => {
                let changed = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.im.clear_unread(id)
                };
                if changed {
                    fire_on_change(&self.on_change);
                }
                true
            }
            SenseAction::ClearAllImUnreads => {
                let changed = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.im.clear_all_unreads()
                };
                if changed {
                    fire_on_change(&self.on_change);
                }
                true
            }
            SenseAction::ToggleWirelessPin(device_id) => {
                let changed = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.wireless.toggle_pin(device_id)
                };
                if changed {
                    fire_on_change(&self.on_change);
                }
                true
            }
            SenseAction::RefreshWireless => {
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.config.enable_wireless_monitor {
                        st.force_wireless_refresh = true;
                    }
                }
                self.notify_worker();
                true
            }
            SenseAction::MuteMic => {
                self.perform_mute_mic();
                true
            }
            SenseAction::SetPerfSubTab(_)
            | SenseAction::OpenNanoMonitor
            | SenseAction::ReleaseDevPort { .. }
            | SenseAction::RefreshNetworkProxy
            | SenseAction::ToggleCaptureExclude
            | SenseAction::CancelLiveActivity(_) => false,
        }
    }

    fn perform_mute_mic(&self) {
        if let Ok(muted) = toggle_default_microphone_mute() {
            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let (title, body) = if muted {
                    ("麦克风已静音", "系统默认麦克风已静音")
                } else {
                    ("麦克风已恢复", "系统默认麦克风已取消静音")
                };
                st.push_alerts(vec![IslandAlertBanner {
                    id: format!("privacy:mic_mute:{}", u8::from(muted)),
                    kind: IslandAlertKind::InputHud,
                    title: title.to_owned(),
                    body: body.to_owned(),
                    action_label: None,
                    action_payload: None,
                    ttl_secs: 3,
                }]);
            }
            fire_on_change(&self.on_change);
        }
    }
}

fn fire_on_change(slot: &Arc<RwLock<Option<OnChangeCallback>>>) {
    let cb = slot.read().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(cb) = cb {
        cb();
    }
}

fn poll_enabled_sensors_unlocked(
    state: &Arc<Mutex<SenseState>>,
    force_wireless: bool,
    window_rev: u64,
    force_regular: bool,
) -> (bool, u64, bool) {
    // Step 1 (short lock): snapshot sensor enable flags & wireless schedule, then release lock.
    let plan = {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.take_poll_plan(force_wireless, window_rev, force_regular)
    };
    if !plan.any_enabled {
        return (false, plan.interval_ms, false);
    }

    // Step 2 (UNLOCKED): perform all Win32/Registry/Bluetooth OS probes without holding `state`.
    // Share a single `EnumWindows` pass across IM window tracking and Privacy screen-share
    // detection only when WinEvent topology changed (skipping idle `EnumWindows`), and read
    // webcam/mic ConsentStore via event-driven `RegNotifyChangeKeyValue`.
    let (im_samples, screen_share) = if plan.poll_im || plan.poll_screen_share {
        let (im, share) = enumerate_im_and_screen_share(plan.poll_im, plan.poll_screen_share);
        (plan.poll_im.then_some(im), share)
    } else {
        (None, None)
    };
    let dead_flash_hwnds: Vec<isize> = if plan.poll_im {
        plan.flash_pinned_hwnds
            .into_iter()
            .filter(|&hwnd| !is_window_alive(hwnd))
            .collect()
    } else {
        Vec::new()
    };
    let privacy_sample = plan
        .poll_privacy
        .then(|| probe_live_privacy_state_with_screen_share(screen_share));
    let input_sample = plan
        .poll_input_hud
        .then(|| (poll_caps_lock_state(), poll_foreground_ime_static().1));
    let wireless_sample = plan.poll_wireless.then(discover_win32_bluetooth_devices);

    // Step 3 (short lock): reconcile collected samples into state and detect changes per sensor
    // without cloning the entire `SenseDevicesSnapshot` twice every second.
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    let mut changed = false;

    if let Some(samples) = im_samples
        && st.config.enable_im_monitor
    {
        let before_im = st.im.unread_entries();
        let alerts = st.im.reconcile_windows(&samples);
        changed |= !alerts.is_empty();
        st.push_alerts(alerts);
        st.im.prune_dead_flash_hwnds(&dead_flash_hwnds);
        if !changed {
            changed = st.im.unread_entries() != before_im;
        }
    }
    if let Some(next_privacy) = privacy_sample
        && st.config.enable_privacy_monitor
    {
        let privacy_diff = *st.privacy.state() != next_privacy;
        let alerts = st.privacy.reconcile(next_privacy);
        changed |= privacy_diff || !alerts.is_empty();
        st.push_alerts(alerts);
    }
    if let Some((caps_on, ime_label)) = input_sample
        && st.config.enable_input_hud
    {
        let value_changed =
            st.input_hud.caps_lock_on() != caps_on || st.input_hud.ime_label() != ime_label;
        if !st.input_hud.is_initialized() || value_changed {
            let alerts = st.input_hud.reconcile(caps_on, ime_label);
            changed |= value_changed || !alerts.is_empty();
            st.push_alerts(alerts);
        }
    }
    if let Some(raw_bt) = wireless_sample
        && st.config.enable_wireless_monitor
    {
        let before_bt = st.wireless.devices().to_vec();
        let alerts = st.wireless.reconcile_discovered_bluetooth(raw_bt);
        changed |= !alerts.is_empty();
        st.push_alerts(alerts);
        if !changed {
            changed = st.wireless.devices() != before_bt.as_slice();
        }
    }
    let regular_ms = st.config.poll_interval_ms.clamp(150, 10_000);
    let next_wait_ms = if st.config.enable_input_hud {
        INPUT_HUD_POLL_INTERVAL_MS.min(regular_ms)
    } else {
        regular_ms
    };
    (st.config.any_polling_enabled(), next_wait_ms, changed)
}

fn sense_worker_loop(
    state: &Arc<Mutex<SenseState>>,
    wake: &Arc<(Mutex<u64>, Condvar)>,
    window_topology_rev: &Arc<AtomicU64>,
    running: &Arc<AtomicBool>,
    on_change: &Arc<RwLock<Option<OnChangeCallback>>>,
) {
    while running.load(Ordering::Acquire) {
        let (lock, cv) = &**wake;
        let gen_before = *lock.lock().unwrap_or_else(|e| e.into_inner());
        let rev_now = window_topology_rev.load(Ordering::Acquire);

        let (any_enabled, interval_ms, changed) =
            poll_enabled_sensors_unlocked(state, false, rev_now, false);
        if changed {
            fire_on_change(on_change);
        }

        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !running.load(Ordering::Acquire) {
            break;
        }
        // If `notify_worker()` ran while we were polling unlocked (e.g. RefreshWireless or config update),
        // loop immediately instead of waiting for the next timer interval.
        if *guard != gen_before {
            continue;
        }
        if any_enabled {
            let _ = cv.wait_timeout(guard, Duration::from_millis(interval_ms));
        } else {
            // Zero polling when all polling sensors are disabled: park until config changes or stop().
            drop(cv.wait(guard));
        }
    }
}

#[cfg(test)]
mod fast_input_hud_tests {
    use super::*;

    #[test]
    fn fast_input_hud_cadence_throttles_regular_sensors_and_coalesces_caps_alerts() {
        let mut st = SenseState::new(SenseServiceConfig {
            enable_im_monitor: true,
            enable_privacy_monitor: true,
            enable_wireless_monitor: false,
            enable_input_hud: true,
            enable_online_lyrics: false,
            poll_interval_ms: 1_000,
            ..SenseServiceConfig::default()
        });

        // First plan runs both regular sensors and input HUD, and schedules 50ms fast cadence.
        let p1 = st.take_poll_plan(false, 1, false);
        assert!(p1.poll_input_hud);
        assert!(p1.poll_privacy);
        assert!(p1.poll_im);
        assert_eq!(p1.interval_ms, INPUT_HUD_POLL_INTERVAL_MS);

        // Immediate follow-up tick only polls input HUD; heavier sensors stay on 1s cadence.
        let p2 = st.take_poll_plan(false, 1, false);
        assert!(p2.poll_input_hud);
        assert!(!p2.poll_privacy);
        assert!(!p2.poll_im);
        assert_eq!(p2.interval_ms, INPUT_HUD_POLL_INTERVAL_MS);

        // Rapid consecutive CapsLock alerts supersede older unconsumed CapsLock alerts.
        st.push_alerts(vec![IslandAlertBanner {
            id: "input:caps:1".into(),
            kind: IslandAlertKind::InputHud,
            title: "大写锁定已开启".into(),
            body: "CapsLock ON".into(),
            action_label: None,
            action_payload: None,
            ttl_secs: 2,
        }]);
        st.push_alerts(vec![IslandAlertBanner {
            id: "input:caps:2".into(),
            kind: IslandAlertKind::InputHud,
            title: "大写锁定已关闭".into(),
            body: "CapsLock OFF".into(),
            action_label: None,
            action_payload: None,
            ttl_secs: 2,
        }]);
        assert_eq!(st.pending_alerts.len(), 1);
        assert_eq!(st.pending_alerts[0].id, "input:caps:2");
    }
}
