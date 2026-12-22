//! Unified [`SenseService`] implementing [`IslandServiceProvider`] across IM micro-alerts,
//! hardware privacy indicators, wireless peripherals, input HUD, and online lyrics.
//!
//! Every sub-sensor can be toggled independently via [`SenseServiceConfig`]; disabled sensors
//! perform **zero** OS polling.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use shell_island_core::{
    IslandAction, IslandAlertBanner, IslandAlertKind, IslandModuleId, IslandServiceProvider,
    IslandServiceStatus, SenseAction, SenseDevicesSnapshot,
};

use crate::im_monitor::{ImMonitor, ImMonitorConfig, focus_window};
use crate::im_win32::enumerate_live_im_windows;
use crate::input_hud::{InputHudMonitor, poll_caps_lock_state, poll_foreground_ime_label};
use crate::online_lyrics::{OnlineLyricsEngine, ParsedLyrics, TrackQuery};
use crate::privacy::{PrivacyMonitor, probe_live_privacy_state, toggle_default_microphone_mute};
use crate::wireless::{
    DEFAULT_LOW_BATTERY_THRESHOLD, DeviceCompatRule, RawWirelessDevice, WirelessMonitor,
    WirelessMonitorConfig, discover_win32_bluetooth_devices,
};

const DEFAULT_POLL_INTERVAL_MS: u64 = 1_000;
const WIRELESS_POLL_EVERY_MS: u64 = 10_000;
const MAX_PENDING_ALERTS: usize = 32;

/// Per-module enable switches and tuning knobs for [`SenseService`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenseServiceConfig {
    pub enable_im_monitor: bool,
    pub im_show_preview: bool,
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
    im: ImMonitor,
    privacy: PrivacyMonitor,
    wireless: WirelessMonitor,
    input_hud: InputHudMonitor,
    pending_alerts: Vec<IslandAlertBanner>,
    last_wireless_poll: Option<Instant>,
    force_wireless_refresh: bool,
}

impl SenseState {
    fn new(config: SenseServiceConfig) -> Self {
        let im = ImMonitor::new(ImMonitorConfig {
            enabled: config.enable_im_monitor,
            show_preview: config.im_show_preview,
            auto_clear_on_focus: true,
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
            im,
            privacy,
            wireless,
            input_hud,
            pending_alerts: Vec::new(),
            last_wireless_poll: None,
            force_wireless_refresh: true,
        }
    }

    fn apply_config(&mut self, config: SenseServiceConfig) {
        self.im.set_config(ImMonitorConfig {
            enabled: config.enable_im_monitor,
            show_preview: config.im_show_preview,
            auto_clear_on_focus: true,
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

    fn push_alerts(&mut self, mut alerts: Vec<IslandAlertBanner>) {
        if alerts.is_empty() {
            return;
        }
        self.pending_alerts.append(&mut alerts);
        if self.pending_alerts.len() > MAX_PENDING_ALERTS {
            let drop_count = self.pending_alerts.len() - MAX_PENDING_ALERTS;
            self.pending_alerts.drain(..drop_count);
        }
    }

    fn build_snapshot(&self) -> SenseDevicesSnapshot {
        SenseDevicesSnapshot {
            active_subtab: self.active_subtab,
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

    fn take_poll_plan(&mut self, force_wireless: bool) -> SensorPollPlan {
        let any_enabled = self.config.any_polling_enabled();
        let poll_wireless = if self.config.enable_wireless_monitor {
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
        SensorPollPlan {
            any_enabled,
            poll_im: self.config.enable_im_monitor,
            poll_privacy: self.config.enable_privacy_monitor,
            poll_input_hud: self.config.enable_input_hud,
            poll_wireless,
            interval_ms: self.config.poll_interval_ms.clamp(150, 10_000),
        }
    }
}

struct SensorPollPlan {
    any_enabled: bool,
    poll_im: bool,
    poll_privacy: bool,
    poll_input_hud: bool,
    poll_wireless: bool,
    interval_ms: u64,
}

/// Decoupled NanoIsland Sense service aggregating IM, Privacy, Wireless, Input HUD, and Lyrics.
pub struct SenseService {
    state: Arc<Mutex<SenseState>>,
    wake: Arc<(Mutex<u64>, Condvar)>,
    running: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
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
            running: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
            lyrics,
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(SenseServiceConfig::default())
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
        let _ = poll_enabled_sensors_unlocked(&self.state, true);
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
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.config.enable_im_monitor {
            return;
        }
        if let Some(alert) = st.im.ingest_notification(app_id, title, body) {
            st.push_alerts(vec![alert]);
        }
    }

    /// Registers a custom peripheral compatibility rule for Bluetooth / 2.4GHz classification.
    pub fn register_wireless_compat_rule(&self, rule: DeviceCompatRule) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.wireless.add_compat_rule(rule);
    }

    /// Feeds an external wireless peripheral observation (e.g. 2.4GHz USB receiver dongle).
    pub fn ingest_wireless_device(&self, device: RawWirelessDevice) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.config.enable_wireless_monitor {
            return;
        }
        let alerts = st.wireless.ingest_external_device(device);
        st.push_alerts(alerts);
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
        let running = Arc::clone(&self.running);

        let spawned = std::thread::Builder::new()
            .name("island-sense".to_owned())
            .spawn(move || {
                sense_worker_loop(&state, &wake, &running);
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
                    let _ = focus_window(hwnd);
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
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.active_subtab = (*tab).min(2);
                true
            }
            SenseAction::FocusImWindow(hwnd) => {
                let _ = focus_window(*hwnd);
                true
            }
            SenseAction::ClearImUnread(id) => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.im.clear_unread(id);
                true
            }
            SenseAction::ToggleWirelessPin(device_id) => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let _ = st.wireless.toggle_pin(device_id);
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
            | SenseAction::CancelLiveActivity(_) => false,
        }
    }

    fn perform_mute_mic(&self) {
        if let Ok(muted) = toggle_default_microphone_mute() {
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
    }
}

fn poll_enabled_sensors_unlocked(
    state: &Arc<Mutex<SenseState>>,
    force_wireless: bool,
) -> (bool, u64) {
    // Step 1 (short lock): snapshot sensor enable flags & wireless schedule, then release lock.
    let plan = {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.take_poll_plan(force_wireless)
    };
    if !plan.any_enabled {
        return (false, plan.interval_ms);
    }

    // Step 2 (UNLOCKED): perform all Win32/Registry/Bluetooth OS probes without holding `state`.
    let im_samples = plan.poll_im.then(enumerate_live_im_windows);
    let privacy_sample = plan.poll_privacy.then(probe_live_privacy_state);
    let input_sample = plan
        .poll_input_hud
        .then(|| (poll_caps_lock_state(), poll_foreground_ime_label().1));
    let wireless_sample = plan.poll_wireless.then(discover_win32_bluetooth_devices);

    // Step 3 (short lock): reconcile collected samples into state and enqueue resulting alerts.
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(samples) = im_samples
        && st.config.enable_im_monitor
    {
        let alerts = st.im.reconcile_windows(&samples);
        st.push_alerts(alerts);
    }
    if let Some(next_privacy) = privacy_sample
        && st.config.enable_privacy_monitor
    {
        let alerts = st.privacy.reconcile(next_privacy);
        st.push_alerts(alerts);
    }
    if let Some((caps_on, ime_label)) = input_sample
        && st.config.enable_input_hud
    {
        let alerts = st.input_hud.reconcile(caps_on, ime_label);
        st.push_alerts(alerts);
    }
    if let Some(raw_bt) = wireless_sample
        && st.config.enable_wireless_monitor
    {
        let alerts = st.wireless.reconcile_discovered_bluetooth(raw_bt);
        st.push_alerts(alerts);
    }
    (
        st.config.any_polling_enabled(),
        st.config.poll_interval_ms.clamp(150, 10_000),
    )
}

fn sense_worker_loop(
    state: &Arc<Mutex<SenseState>>,
    wake: &Arc<(Mutex<u64>, Condvar)>,
    running: &Arc<AtomicBool>,
) {
    while running.load(Ordering::Acquire) {
        let (lock, cv) = &**wake;
        let gen_before = *lock.lock().unwrap_or_else(|e| e.into_inner());

        let (any_enabled, interval_ms) = poll_enabled_sensors_unlocked(state, false);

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
