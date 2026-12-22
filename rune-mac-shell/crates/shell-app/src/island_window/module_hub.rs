//! Modular service orchestrator (`IslandModuleHub`) for NanoIsland v2.
//!
//! Strictly honors `NanoIslandPreferences`:
//! - When `prefs.enabled == false` or a module toggle is off, the corresponding service is
//!   stopped (zero background worker threads, zero OS/network polling).
//! - Wires [`NanoDockShelfBridge`], auto-feeds `MailService::take_extracted_invites()` into
//!   `DailyService::ingest_mail_ics_invite(...)`, bridges `shell-sysmon` for performance & safe
//!   dev-port release, aggregates [`LiveActivityBus`] + local clock/lunar + highest-priority
//!   [`IslandAlertBanner`] into [`IslandHubSnapshot`], and routes [`IslandAction`] commands.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rune::AppHandle;
use shell_compositor::island_surface::drop_event_paths_as_strings;
use shell_compositor::{DockSurfaceEvent, DockSurfaceEventHook};
use shell_island_ai::AiHubService;
use shell_island_core::{
    IslandAction, IslandAlertBanner, IslandAlertKind, IslandHubSnapshot, IslandServiceProvider,
    LiveActivityEntry, SenseAction, SysPerfSnapshot,
};
use shell_island_daily::DailyService;
use shell_island_mail::{MailService, OtpAutoHidePolicy};
use shell_island_sense::{SenseService, SenseServiceConfig};
use shell_island_shelf::ShelfService;
use shell_sysmon::{SysmonSampler, terminate_process_safe};
use shell_ui::island::NanoIslandState;
use shell_win32::{NanoIslandPreferences, copy_text_to_clipboard, open_path_safely};

use crate::state::ShellRuntime;

pub(crate) use super::ecosystem_bridge::NanoDockShelfBridge;
use super::ecosystem_bridge::{
    calendar_event_to_ics, current_unix_secs, is_protected_dev_port_pid, local_clock_and_lunar,
    sample_sys_perf_snapshot,
};
use super::live_activity::LiveActivityBus;

const COORDINATOR_TICK_INTERVAL: Duration = Duration::from_secs(2);
const COORDINATOR_SLEEP_SLICE: Duration = Duration::from_millis(80);
const PERF_MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(1_500);
const MAX_DISMISSED_ALERT_IDS: usize = 32;

#[derive(Clone, Copy, Default)]
struct ActiveFlags {
    enabled: bool,
    shelf: bool,
    mail: bool,
    daily: bool,
    ai: bool,
    perf: bool,
    devices: bool,
}

#[derive(Default)]
struct HubMutableState {
    flags: ActiveFlags,
    perf_subtab: u8,
    perf_sampler: Option<SysmonSampler>,
    cached_perf: SysPerfSnapshot,
    last_perf_sample: Option<Instant>,
    active_alert: Option<IslandAlertBanner>,
    dismissed_alert_ids: Vec<String>,
    last_pushed_snapshot: Option<IslandHubSnapshot>,
}

/// Central NanoIsland v2 modular hub managing lazy lifecycle, ecosystem bridges, and snapshots.
pub(crate) struct IslandModuleHub {
    is_headless: bool,
    shelf: Arc<ShelfService>,
    mail: Arc<MailService>,
    daily: Arc<DailyService>,
    ai: Arc<AiHubService>,
    sense: Arc<SenseService>,
    live_activities: Arc<LiveActivityBus>,
    runtime: Arc<RwLock<Option<Weak<ShellRuntime>>>>,
    island_handle: Arc<RwLock<Option<AppHandle<NanoIslandState>>>>,
    state: Arc<Mutex<HubMutableState>>,
    ticker_running: Arc<AtomicBool>,
    ticker_worker: Mutex<Option<JoinHandle<()>>>,
}

impl IslandModuleHub {
    /// Creates a dormant [`IslandModuleHub`] with zero background threads started.
    pub(crate) fn new(is_headless: bool) -> Self {
        let runtime = Arc::new(RwLock::new(None));
        let island_handle = Arc::new(RwLock::new(None));
        let live_activities = Arc::new(LiveActivityBus::new());

        let shelf = Arc::new(if is_headless {
            ShelfService::new(None)
        } else {
            ShelfService::new_default()
        });
        let bridge = Arc::new(NanoDockShelfBridge::new(
            Arc::clone(&runtime),
            Arc::clone(&live_activities),
        ));
        shelf.set_bridge(bridge);

        let daily = Arc::new(if is_headless {
            DailyService::new_in_memory()
        } else {
            DailyService::new_with_storage(default_daily_storage_path())
        });

        Self {
            is_headless,
            shelf,
            mail: Arc::new(MailService::new()),
            daily,
            ai: Arc::new(AiHubService::new()),
            sense: Arc::new(SenseService::with_defaults()),
            live_activities,
            runtime,
            island_handle,
            state: Arc::new(Mutex::new(HubMutableState::default())),
            ticker_running: Arc::new(AtomicBool::new(false)),
            ticker_worker: Mutex::new(None),
        }
    }

    /// Binds weak `ShellRuntime` and `AppHandle<NanoIslandState>` for ecosystem actions & pushes.
    pub(crate) fn bind_runtime_and_handle(
        self: &Arc<Self>,
        runtime: Weak<ShellRuntime>,
        handle: AppHandle<NanoIslandState>,
    ) {
        *self.runtime.write().unwrap_or_else(PoisonError::into_inner) = Some(runtime);
        *self
            .island_handle
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(handle);

        let weak_hub = Arc::downgrade(self);
        self.live_activities.set_on_change(move || {
            if let Some(hub) = weak_hub.upgrade() {
                hub.push_snapshot_to_ui();
            }
        });
    }

    /// Returns the shared [`LiveActivityBus`] for NanoArchive/NanoFiles/Update/Cleaner progress.
    #[allow(dead_code)]
    pub(crate) fn live_activity_bus(&self) -> Arc<LiveActivityBus> {
        Arc::clone(&self.live_activities)
    }

    /// Lazily starts enabled module services and stops disabled ones (zero threads when off).
    pub(crate) fn sync_preferences(self: &Arc<Self>, prefs: &NanoIslandPreferences) {
        self.apply_fine_grained_prefs(prefs);

        let want = ActiveFlags {
            enabled: prefs.enabled,
            shelf: prefs.enabled && prefs.enable_shelf_clip,
            mail: prefs.enabled && prefs.enable_mail,
            daily: prefs.enabled && prefs.enable_daily,
            ai: prefs.enabled && prefs.enable_ai,
            perf: prefs.enabled && prefs.enable_performance,
            devices: prefs.enabled && prefs.enable_devices,
        };

        reconcile_service(self.shelf.as_ref(), want.shelf);
        reconcile_service(self.mail.as_ref(), want.mail);
        reconcile_service(self.daily.as_ref(), want.daily);
        reconcile_service(self.ai.as_ref(), want.ai);
        reconcile_service(self.sense.as_ref(), want.devices);

        {
            let mut st = self.lock_state();
            if !want.perf {
                st.perf_sampler = None;
                st.cached_perf = SysPerfSnapshot::default();
                st.last_perf_sample = None;
            }
            if !want.enabled {
                st.active_alert = None;
                st.last_pushed_snapshot = None;
            }
            st.flags = want;
        }

        if prefs.enabled && !self.is_headless {
            self.start_coordinator_ticker();
        } else {
            self.stop_coordinator_ticker();
        }
    }

    /// Adds dropped file/folder paths (from Win32 `WM_DROPFILES`) into the File Drop Shelf and
    /// immediately pushes the refreshed snapshot to the UI.
    pub(crate) fn add_dropped_files(&self, paths: Vec<String>) -> usize {
        if paths.is_empty() {
            return 0;
        }
        let added = self.shelf.add_files(paths);
        self.push_snapshot_to_ui();
        added
    }

    /// Builds the `DockSurfaceEventHook` for `IslandSurfaceController`, routing `PointerLeave` to
    /// `NanoIslandState::on_pointer_leave` and `DropFiles` to the File Drop Shelf + UI refresh.
    pub(crate) fn build_surface_event_hook(
        self: &Arc<Self>,
        handle: Option<AppHandle<NanoIslandState>>,
    ) -> DockSurfaceEventHook {
        let hub = Arc::clone(self);
        Arc::new(move |ev| match ev {
            DockSurfaceEvent::PointerLeave => {
                if let Some(ref h) = handle {
                    h.update(|st, _| st.on_pointer_leave());
                }
            }
            DockSurfaceEvent::DropFiles(drop_ev) => {
                let paths = drop_event_paths_as_strings(&drop_ev);
                if !paths.is_empty() {
                    let _ = hub.add_dropped_files(paths);
                    let snap = hub.snapshot();
                    if let Some(ref h) = handle {
                        h.update(move |st, _| st.set_hub_snapshot(snap));
                    }
                }
            }
            _ => {}
        })
    }

    /// Upserts an external Live Activity ring (e.g. NanoArchive, NanoFiles, AppUpdater, Cleaner).
    pub(crate) fn push_live_activity(&self, entry: LiveActivityEntry) {
        self.live_activities.upsert_activity(entry);
    }

    /// Finishes and removes an external Live Activity ring by `task_id`.
    pub(crate) fn finish_live_activity(&self, task_id: &str) {
        let _ = self.live_activities.finish_activity(task_id);
    }

    /// Feeds an external WPN IM notification into `SenseService` when devices/IM is active.
    pub(crate) fn ingest_im_notification(&self, app_id: &str, title: &str, body: &str) {
        let devices_active = self.lock_state().flags.devices;
        if !devices_active {
            return;
        }
        self.sense.ingest_im_notification(app_id, title, body);
        self.push_snapshot_to_ui();
    }

    /// Dispatches a unified [`IslandAction`] from the pure Rune UI to the owning service/bridge.
    pub(crate) fn dispatch_action(&self, action: IslandAction) -> bool {
        match &action {
            IslandAction::ToggleKeepExpanded => true,
            IslandAction::Shelf(_) => self.shelf.handle_action(&action),
            IslandAction::Mail(_) => {
                let ok = self.mail.handle_action(&action);
                self.drain_mail_side_effects();
                ok
            }
            IslandAction::Daily(_) => self.daily.handle_action(&action),
            IslandAction::Ai(_) => self.ai.handle_action(&action),
            IslandAction::Sense(sense_act) => self.handle_sense_or_perf_action(sense_act, &action),
            IslandAction::DismissAlert(id) => {
                self.dismiss_alert(id);
                true
            }
            IslandAction::TriggerAlertAction { alert_id, payload } => {
                let ok = self.dispatch_alert_payload(payload, &action);
                self.dismiss_alert(alert_id);
                ok
            }
        }
    }

    /// Aggregates all enabled services, `LiveActivityBus`, highest-priority alert, and local
    /// clock/lunar summary into a read-only [`IslandHubSnapshot`].
    pub(crate) fn snapshot(&self) -> IslandHubSnapshot {
        self.drain_mail_side_effects();
        self.collect_service_alerts();

        let (flags, perf, active_alert) = {
            let st = self.lock_state();
            let perf = if st.flags.perf { st.cached_perf.clone() } else { SysPerfSnapshot::default() };
            (st.flags, perf, st.active_alert.clone())
        };
        let daily_snap = if flags.daily { self.daily.snapshot() } else { Default::default() };
        let focus_remaining_text = if flags.daily && daily_snap.health.focus_dnd_active {
            "专注中".to_owned()
        } else {
            String::new()
        };
        let (clock_text, lunar_short) = local_clock_and_lunar();

        IslandHubSnapshot {
            shelf: if flags.shelf { self.shelf.snapshot() } else { Default::default() },
            mail: if flags.mail { self.mail.snapshot() } else { Default::default() },
            daily: daily_snap,
            ai: if flags.ai { self.ai.snapshot() } else { Default::default() },
            perf,
            devices: if flags.devices { self.sense.snapshot() } else { Default::default() },
            live_activities: self.live_activities.snapshot(),
            active_alert,
            clock_text,
            lunar_short,
            weather_text: String::new(),
            focus_remaining_text,
            album_accent_rgb: None,
        }
    }

    /// Pushes the latest [`IslandHubSnapshot`] into Rune's `NanoIslandState` only if changed
    /// (preserving strict 0-FPS idle when nothing updated).
    pub(crate) fn push_snapshot_to_ui(&self) {
        let handle = self
            .island_handle
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(handle) = handle else {
            return;
        };
        let snap = self.snapshot();
        {
            let mut st = self.lock_state();
            if st.last_pushed_snapshot.as_ref() == Some(&snap) {
                return;
            }
            st.last_pushed_snapshot = Some(snap.clone());
        }
        handle.update(move |ui_state, _| {
            ui_state.set_hub_snapshot(snap);
        });
    }

    /// Stops all background threads, persists service state, and clears transient activities.
    pub(crate) fn shutdown(&self) {
        self.stop_coordinator_ticker();
        self.shelf.stop();
        self.mail.stop();
        self.daily.stop();
        self.ai.stop();
        self.sense.stop();
        self.live_activities.clear();
        let mut st = self.lock_state();
        st.flags = ActiveFlags::default();
        st.perf_sampler = None;
        st.cached_perf = SysPerfSnapshot::default();
        st.active_alert = None;
        st.last_pushed_snapshot = None;
    }

    /// Feeds `MailService::take_extracted_invites()` into `DailyService::ingest_mail_ics_invite`
    /// and executes pending OTP copy / HTTPS link open requests.
    pub(crate) fn drain_mail_side_effects(&self) {
        let invites = self.mail.take_extracted_invites();
        for ev in invites {
            if ev.ignored {
                continue;
            }
            let raw_ics = calendar_event_to_ics(&ev);
            let _ = self.daily.ingest_mail_ics_invite(&raw_ics, &ev.source_label);
        }
        if let Some(code) = self.mail.take_pending_copy_otp() {
            let _ = copy_text_to_clipboard(&code);
        }
        if let Some(url) = self.mail.take_pending_open_url()
            && url
                .get(..8)
                .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
        {
            let _ = open_path_safely(Path::new(&url));
        }
    }

    fn apply_fine_grained_prefs(&self, prefs: &NanoIslandPreferences) {
        self.mail
            .set_otp_auto_hide_policy(OtpAutoHidePolicy::from_secs(prefs.mail_otp_auto_hide_secs));
        self.mail.set_otp_only_notify(prefs.mail_otp_only_notify);
        self.mail.set_sync_actions_to_server(prefs.mail_sync_to_server);
        self.daily
            .set_remind_before_mins(prefs.daily_remind_before_mins);

        let dev_on = prefs.enabled && prefs.enable_devices;
        self.sense.update_config(SenseServiceConfig {
            enable_im_monitor: dev_on,
            im_show_preview: prefs.im_show_preview,
            enable_privacy_monitor: dev_on,
            enable_wireless_monitor: dev_on,
            wireless_low_battery_threshold: prefs.wireless_low_battery_threshold.clamp(5, 50) as u8,
            enable_input_hud: dev_on,
            enable_online_lyrics: prefs.enabled && prefs.show_media_lyrics,
            ..SenseServiceConfig::default()
        });
    }

    fn handle_sense_or_perf_action(&self, sense_act: &SenseAction, full: &IslandAction) -> bool {
        match sense_act {
            SenseAction::SetPerfSubTab(tab) => {
                {
                    let mut st = self.lock_state();
                    st.perf_subtab = (*tab).min(2);
                    st.cached_perf.active_subtab = st.perf_subtab;
                }
                self.sample_perf_if_due(true);
                true
            }
            SenseAction::OpenNanoMonitor => {
                if let Some(rt) = self.upgrade_runtime() {
                    rt.open_monitor_window(None);
                }
                true
            }
            SenseAction::ReleaseDevPort { pid, port } => {
                self.release_dev_port(*pid, *port);
                true
            }
            SenseAction::CancelLiveActivity(task_id) => {
                self.live_activities.cancel_activity(task_id)
            }
            _ => self.sense.handle_action(full),
        }
    }

    fn release_dev_port(&self, pid: u32, port: u16) {
        if is_protected_dev_port_pid(pid) {
            self.set_info_alert(
                format!("perf:protected:{pid}:{port}"),
                "已拦截端口释放",
                format!("PID {pid}（端口 {port}）属于受保护的系统或核心进程，禁止终止"),
            );
            return;
        }
        match terminate_process_safe(pid, None) {
            Ok(()) => {
                self.set_info_alert(
                    format!("perf:released:{pid}:{port}"),
                    "开发端口已释放",
                    format!("已安全结束占用端口 {port} 的进程 (PID {pid})"),
                );
                self.sample_perf_if_due(true);
            }
            Err(err) => {
                self.set_info_alert(
                    format!("perf:release-err:{pid}:{port}"),
                    "释放端口失败",
                    format!("无法结束 PID {pid}（端口 {port}）：{err}"),
                );
            }
        }
    }

    fn set_info_alert(&self, id: String, title: &str, body: String) {
        let mut st = self.lock_state();
        st.active_alert = Some(IslandAlertBanner {
            id,
            kind: IslandAlertKind::Info,
            title: title.to_owned(),
            body,
            action_label: None,
            action_payload: None,
            ttl_secs: 4,
        });
    }

    fn dispatch_alert_payload(&self, payload: &str, full: &IslandAction) -> bool {
        if let Some(code) = payload.strip_prefix("copy_otp:") {
            let _ = copy_text_to_clipboard(code.trim());
            return true;
        }
        self.daily.handle_action(full)
            || self.ai.handle_action(full)
            || self.sense.handle_action(full)
    }

    fn dismiss_alert(&self, alert_id: &str) {
        let mut st = self.lock_state();
        if st.active_alert.as_ref().is_some_and(|a| a.id == alert_id) {
            st.active_alert = None;
        }
        if !alert_id.is_empty() && !st.dismissed_alert_ids.iter().any(|id| id == alert_id) {
            if st.dismissed_alert_ids.len() >= MAX_DISMISSED_ALERT_IDS {
                st.dismissed_alert_ids.remove(0);
            }
            st.dismissed_alert_ids.push(alert_id.to_owned());
        }
    }

    fn collect_service_alerts(&self) {
        let mut incoming = Vec::new();
        incoming.extend(self.mail.take_alerts());
        incoming.extend(self.daily.take_alerts());
        incoming.extend(self.ai.take_alerts());
        incoming.extend(self.sense.take_alerts());
        if incoming.is_empty() {
            return;
        }
        let mut st = self.lock_state();
        for banner in incoming {
            if st.dismissed_alert_ids.iter().any(|id| id == &banner.id) {
                continue;
            }
            let replace = st
                .active_alert
                .as_ref()
                .is_none_or(|cur| banner.kind.priority() >= cur.kind.priority());
            if replace {
                st.active_alert = Some(banner);
            }
        }
    }

    fn sample_perf_if_due(&self, force: bool) {
        let rt = self.upgrade_runtime();
        let mut st = self.lock_state();
        if !st.flags.perf {
            return;
        }
        if !force
            && st
                .last_perf_sample
                .is_some_and(|prev| prev.elapsed() < PERF_MIN_SAMPLE_INTERVAL)
        {
            return;
        }
        let subtab = st.perf_subtab;
        let include_details = force || subtab == 1;
        let sampler = st.perf_sampler.get_or_insert_with(SysmonSampler::new);
        let perf = sample_sys_perf_snapshot(sampler, subtab, include_details, rt.as_deref());
        st.cached_perf = perf;
        st.last_perf_sample = Some(Instant::now());
    }

    fn start_coordinator_ticker(self: &Arc<Self>) {
        if self.ticker_running.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak_hub = Arc::downgrade(self);
        let running = Arc::clone(&self.ticker_running);
        let spawned = thread::Builder::new()
            .name("nanoisland-module-hub".to_owned())
            .spawn(move || {
                while running.load(Ordering::Acquire) {
                    let Some(hub) = weak_hub.upgrade() else {
                        break;
                    };
                    hub.coordinator_tick_once();
                    sleep_interruptible(COORDINATOR_TICK_INTERVAL, &running);
                }
            });
        match spawned {
            Ok(join_handle) => {
                *self
                    .ticker_worker
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(join_handle);
            }
            Err(_) => self.ticker_running.store(false, Ordering::Release),
        }
    }

    fn stop_coordinator_ticker(&self) {
        self.ticker_running.store(false, Ordering::Release);
        let maybe_handle = self
            .ticker_worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(join_handle) = maybe_handle {
            let _ = join_handle.join();
        }
    }

    fn coordinator_tick_once(&self) {
        let (daily_on, perf_on) = {
            let st = self.lock_state();
            (st.flags.daily, st.flags.perf)
        };
        if daily_on {
            self.daily.tick(current_unix_secs());
        }
        if perf_on {
            self.sample_perf_if_due(false);
        }
        self.push_snapshot_to_ui();
    }

    fn upgrade_runtime(&self) -> Option<Arc<ShellRuntime>> {
        self.runtime
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(Weak::upgrade)
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, HubMutableState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn mail_service(&self) -> &MailService {
        self.mail.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn service_running_flags(&self) -> [bool; 5] {
        [
            self.shelf.status().running,
            self.mail.status().running,
            self.daily.status().running,
            self.ai.status().running,
            self.sense.status().running,
        ]
    }
}

impl Drop for IslandModuleHub {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn reconcile_service(service: &dyn IslandServiceProvider, want_running: bool) {
    let is_running = service.status().running;
    if want_running && !is_running {
        service.start();
    } else if !want_running && is_running {
        service.stop();
    }
}

fn default_daily_storage_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rune-mac-shell").join("island_daily.json")
}

fn sleep_interruptible(total: Duration, running: &AtomicBool) {
    let mut remaining = total;
    while !remaining.is_zero() && running.load(Ordering::Acquire) {
        let slice = remaining.min(COORDINATOR_SLEEP_SLICE);
        thread::sleep(slice);
        remaining = remaining.saturating_sub(slice);
    }
}
