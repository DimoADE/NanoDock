//! Modular service orchestrator (`IslandModuleHub`) for NanoIsland v2.
//!
//! Strictly honors `NanoIslandPreferences`:
//! - When `prefs.enabled == false` or a module toggle is off, the corresponding service is
//!   stopped (zero background worker threads, zero OS/network polling).
//! - Wires [`NanoDockShelfBridge`], auto-feeds `MailService::take_extracted_invites()` into
//!   `DailyService::ingest_mail_ics_invite(...)`, bridges `shell-sysmon` for performance & safe
//!   dev-port release, aggregates [`LiveActivityBus`] + local clock/lunar + highest-priority
//!   [`IslandAlertBanner`] into [`IslandHubSnapshot`], and routes [`IslandAction`] commands.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock, Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rune::AppHandle;
use shell_compositor::island_surface::drop_event_paths_as_strings;
use shell_compositor::{DockSurfaceEvent, DockSurfaceEventHook};
use shell_island_ai::AiHubService;
use shell_island_core::{
    IslandAction, IslandAlertBanner, IslandHubSnapshot, IslandServiceProvider, LiveActivityEntry,
    ShelfAction, ShelfSubTab, SysPerfSnapshot,
};
use shell_island_daily::DailyService;
use shell_island_mail::MailService;
use shell_island_sense::{RawWirelessDevice, SenseService};
use shell_island_shelf::ShelfService;
use shell_sysmon::SysmonSampler;
use shell_ui::island::{IslandPhase, NanoIslandState};
use shell_win32::{NanoIslandPreferences, open_path_safely};

use crate::state::ShellRuntime;

use super::audio_bridge::IslandAudioBridge;
use super::bridge_server::IslandBridgeServer;
pub(crate) use super::ecosystem_bridge::NanoDockShelfBridge;
use super::ecosystem_bridge::{
    current_unix_secs, default_daily_storage_path, format_builtin_page_summary,
    local_clock_and_lunar, reconcile_service, should_offload_ui_action,
};
use super::live_activity::LiveActivityBus;
use super::module_hub_media::{HubMediaState, NetworkRttProbe};
use super::perf_bridge::PerfDiskHistory;

const COORDINATOR_TICK_INTERVAL: Duration = Duration::from_secs(2);
const MAX_PENDING_STARTUP_IM: usize = 32;

#[derive(Clone, Copy, Default)]
pub(super) struct ActiveFlags {
    pub(super) enabled: bool,
    pub(super) media: bool,
    pub(super) shelf: bool,
    pub(super) mail: bool,
    pub(super) daily: bool,
    pub(super) ai: bool,
    pub(super) perf: bool,
    pub(super) network: bool,
    pub(super) devices: bool,
    pub(super) messages: bool,
    pub(super) privacy: bool,
}

impl ActiveFlags {
    #[inline]
    pub(super) fn from_prefs(prefs: &NanoIslandPreferences) -> Self {
        let on = prefs.enabled;
        Self {
            enabled: on,
            media: on && prefs.show_media_lyrics,
            shelf: on && (prefs.enable_shelf || prefs.enable_clipboard),
            mail: on && prefs.enable_mail,
            daily: on && (prefs.enable_calendar || prefs.enable_todos || prefs.enable_health),
            ai: on && (prefs.enable_ai_quota || prefs.enable_ai_agents),
            perf: on && (prefs.enable_performance || prefs.enable_network),
            network: on && prefs.enable_network,
            devices: on && prefs.enable_devices,
            messages: on && prefs.enable_messages,
            privacy: on && prefs.enable_privacy,
        }
    }

    #[inline]
    const fn sense_needed(self) -> bool {
        self.devices || self.messages || self.privacy || self.media
    }
}

struct PendingImNotif {
    app_id: String,
    app_name: String,
    title: String,
    body: String,
    emit_alert: bool,
}

#[derive(Default)]
pub(super) struct HubMutableState {
    pub(super) flags: ActiveFlags,
    pending_flags: Option<ActiveFlags>,
    last_wireless_devices: Option<Vec<RawWirelessDevice>>,
    pending_im_notifs: VecDeque<PendingImNotif>,
    pending_im_flashes: VecDeque<(isize, String, String)>,
    pub(super) perf_subtab: u8,
    pub(super) cached_perf: SysPerfSnapshot,
    pub(super) last_perf_sample: Option<Instant>,
    pub(super) last_perf_was_full: bool,
    pub(super) cached_weather_text: String,
    pub(super) active_alert: Option<IslandAlertBanner>,
    pub(super) active_alert_expires_at: Option<Instant>,
    pub(super) dismissed_alert_ids: Vec<String>,
    last_pushed_snapshot: Option<IslandHubSnapshot>,
}

/// Central NanoIsland v3 modular hub managing lazy lifecycle, ecosystem bridges, and snapshots.
pub(crate) struct IslandModuleHub {
    pub(super) is_headless: bool,
    pub(super) shelf: Arc<ShelfService>,
    pub(super) mail: Arc<MailService>,
    pub(super) daily: Arc<DailyService>,
    pub(super) ai: Arc<AiHubService>,
    pub(super) sense: Arc<SenseService>,
    pub(super) live_activities: Arc<LiveActivityBus>,
    pub(super) audio_bridge: Arc<IslandAudioBridge>,
    pub(super) bridge_server: Arc<IslandBridgeServer>,
    runtime: Arc<RwLock<Option<Weak<ShellRuntime>>>>,
    pub(super) island_handle: Arc<RwLock<Option<AppHandle<NanoIslandState>>>>,
    pub(super) state: Arc<Mutex<HubMutableState>>,
    pub(super) media_state: Mutex<HubMediaState>,
    pub(super) network_rtt: Arc<NetworkRttProbe>,
    pub(super) perf_sampler: Mutex<Option<SysmonSampler>>,
    pub(super) perf_disk_history: Mutex<PerfDiskHistory>,
    pub(super) ui_visible: AtomicBool,
    pub(super) ui_expanded: AtomicBool,
    pub(super) has_detached_perf: AtomicBool,
    pub(super) show_resident_perf: AtomicBool,
    perf_refresh_in_flight: Arc<AtomicBool>,
    cached_snapshot: Arc<RwLock<IslandHubSnapshot>>,
    prefs_tx: Mutex<Option<mpsc::Sender<NanoIslandPreferences>>>,
    prefs_worker: Mutex<Option<JoinHandle<()>>>,
    ticker_running: Arc<AtomicBool>,
    ticker_wake: Arc<(Mutex<()>, Condvar)>,
    ticker_worker: Mutex<Option<JoinHandle<()>>>,
}

impl IslandModuleHub {
    /// Creates a dormant [`IslandModuleHub`] with zero background threads started.
    pub(crate) fn new(is_headless: bool) -> Self {
        let runtime = Arc::new(RwLock::new(None));
        let island_handle = Arc::new(RwLock::new(None));
        let live_activities = Arc::new(LiveActivityBus::new());
        let audio_bridge = Arc::new(IslandAudioBridge::new(
            is_headless,
            Arc::clone(&island_handle),
        ));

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
        let mail = Arc::new(if is_headless {
            MailService::new()
        } else {
            MailService::new_default()
        });
        let ai = Arc::new(if is_headless {
            AiHubService::new()
        } else {
            AiHubService::new_default()
        });
        let bridge_server = Arc::new(IslandBridgeServer::new(
            ai.approval_center(),
            Arc::clone(&live_activities),
        ));

        Self {
            is_headless,
            shelf,
            mail,
            daily,
            ai,
            sense: Arc::new(SenseService::with_defaults()),
            live_activities,
            audio_bridge,
            bridge_server,
            runtime,
            island_handle,
            state: Arc::new(Mutex::new(HubMutableState::default())),
            media_state: Mutex::new(HubMediaState::new()),
            network_rtt: Arc::new(NetworkRttProbe::default()),
            perf_sampler: Mutex::new(None),
            perf_disk_history: Mutex::new(PerfDiskHistory::default()),
            ui_visible: AtomicBool::new(is_headless),
            ui_expanded: AtomicBool::new(false),
            has_detached_perf: AtomicBool::new(false),
            show_resident_perf: AtomicBool::new(true),
            perf_refresh_in_flight: Arc::new(AtomicBool::new(false)),
            cached_snapshot: Arc::new(RwLock::new(IslandHubSnapshot::default())),
            prefs_tx: Mutex::new(None),
            prefs_worker: Mutex::new(None),
            ticker_running: Arc::new(AtomicBool::new(false)),
            ticker_wake: Arc::new((Mutex::new(()), Condvar::new())),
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
        let notify = move || {
            if let Some(hub) = weak_hub.upgrade() {
                hub.push_snapshot_to_ui();
            }
        };
        let weak_hub_sense = Arc::downgrade(self);
        let notify_sense = move || {
            if let Some(hub) = weak_hub_sense.upgrade() {
                hub.push_snapshot_to_ui();
                hub.push_live_media_to_runtime();
            }
        };
        let notify_arc: Arc<dyn Fn() + Send + Sync> = Arc::new(notify.clone());
        self.live_activities.set_on_change(notify.clone());
        self.audio_bridge
            .set_on_sessions_changed(Arc::clone(&notify_arc));
        self.shelf.set_on_change(notify.clone());
        self.mail.set_on_change(Arc::clone(&notify_arc));
        self.daily.set_on_change(notify_arc);
        self.ai.set_on_change(notify);
        self.sense.set_on_change(notify_sense);
    }

    /// Returns the shared [`LiveActivityBus`] for NanoArchive/NanoFiles/Update/Cleaner progress.
    #[allow(dead_code)]
    pub(crate) fn live_activity_bus(&self) -> Arc<LiveActivityBus> {
        Arc::clone(&self.live_activities)
    }

    /// Lazily starts enabled module services and stops disabled ones (zero threads when off).
    ///
    /// In live desktop mode (`!self.is_headless`), dispatches reconciliation onto a coalescing
    /// background worker so the Main UI Thread NEVER blocks on service locks or `JoinHandle::join`.
    pub(crate) fn sync_preferences(self: &Arc<Self>, prefs: &NanoIslandPreferences) {
        let target_flags = ActiveFlags::from_prefs(prefs);
        {
            let mut st = self.lock_state();
            st.pending_flags = Some(target_flags);
        }
        if self.is_headless {
            self.sync_preferences_inner(prefs);
            return;
        }
        let mut tx_slot = self.prefs_tx.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tx) = tx_slot.as_ref()
            && tx.send(prefs.clone()).is_ok()
        {
            return;
        }
        let (tx, rx) = mpsc::channel::<NanoIslandPreferences>();
        let _ = tx.send(prefs.clone());
        let weak_hub = Arc::downgrade(self);
        if let Ok(handle) = thread::Builder::new()
            .name("nanoisland-hub-ctl".to_owned())
            .spawn(move || {
                while let Ok(mut next) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        next = newer;
                    }
                    let Some(hub) = weak_hub.upgrade() else {
                        break;
                    };
                    hub.sync_preferences_inner(&next);
                }
            })
        {
            *tx_slot = Some(tx);
            *self
                .prefs_worker
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(handle);
        } else {
            drop(tx_slot);
            self.sync_preferences_inner(prefs);
        }
    }

    fn sync_preferences_inner(self: &Arc<Self>, prefs: &NanoIslandPreferences) {
        self.apply_fine_grained_prefs(prefs);

        let want = ActiveFlags::from_prefs(prefs);

        reconcile_service(self.shelf.as_ref(), want.shelf);
        reconcile_service(self.mail.as_ref(), want.mail);
        reconcile_service(self.daily.as_ref(), want.daily);
        reconcile_service(self.ai.as_ref(), want.ai);
        reconcile_service(self.sense.as_ref(), want.sense_needed());
        self.audio_bridge.set_enabled(want.media);

        let (replay_bt, replay_notifs, replay_flashes) = {
            let mut st = self.lock_state();
            if !want.perf {
                st.cached_perf = SysPerfSnapshot::default();
                st.last_perf_sample = None;
                st.last_perf_was_full = false;
            }
            if !want.network {
                self.network_rtt.clear();
            }
            if !want.enabled {
                st.active_alert = None;
                st.active_alert_expires_at = None;
                st.cached_weather_text.clear();
                st.last_pushed_snapshot = None;
            }
            st.flags = want;
            st.pending_flags = None;
            let bt = if want.devices {
                st.last_wireless_devices.clone()
            } else {
                None
            };
            let notifs: Vec<PendingImNotif> = if want.messages {
                st.pending_im_notifs.drain(..).collect()
            } else {
                st.pending_im_notifs.clear();
                Vec::new()
            };
            let flashes: Vec<(isize, String, String)> = if want.messages {
                st.pending_im_flashes.drain(..).collect()
            } else {
                st.pending_im_flashes.clear();
                Vec::new()
            };
            (bt, notifs, flashes)
        };
        if !want.perf {
            *self
                .perf_sampler
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            self.perf_disk_history
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
        if !want.media {
            self.media_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear_playback();
        }
        if let Some(devices) = replay_bt {
            self.sense.sync_external_wireless_devices(devices);
        }
        for n in replay_notifs {
            self.sense.ingest_im_notification_ex(
                &n.app_id,
                &n.app_name,
                &n.title,
                &n.body,
                n.emit_alert,
            );
        }
        for (hwnd, exe, title) in replay_flashes {
            let _ = self.sense.ingest_im_window_flash(hwnd, &exe, &title);
        }

        if prefs.enabled && !self.is_headless {
            self.bridge_server.start();
            self.start_coordinator_ticker();
            self.push_snapshot_to_ui();
        } else {
            self.bridge_server.stop();
            self.stop_coordinator_ticker();
            if !prefs.enabled {
                *self
                    .cached_snapshot
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = IslandHubSnapshot::default();
            }
        }
    }

    /// Returns the latest cached [`IslandHubSnapshot`] without acquiring any background service lock.
    pub(crate) fn snapshot_cached(&self) -> IslandHubSnapshot {
        self.cached_snapshot
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Reads only the cached album dominant accent RGB without cloning the full snapshot.
    #[inline]
    pub(crate) fn album_accent_rgb_cached(&self) -> Option<[u8; 3]> {
        self.cached_snapshot
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .album_accent_rgb
    }

    /// Reads only the cached IM unread list without cloning the full [`IslandHubSnapshot`].
    pub(crate) fn im_unreads_cached(&self) -> Vec<shell_island_core::ImUnreadEntry> {
        let guard = self
            .cached_snapshot
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        if guard.devices.im_unreads.is_empty() {
            Vec::new()
        } else {
            guard.devices.im_unreads.clone()
        }
    }

    /// Synchronizes live UI visibility & phase from [`NanoIslandController`] so collapsed /
    /// hidden states automatically throttle expensive background telemetry and pause FFT capture,
    /// while expanding immediately hydrates full telemetry asynchronously.
    pub(crate) fn set_ui_visibility(self: &Arc<Self>, visible: bool, phase: IslandPhase) {
        let was_visible = self.ui_visible.swap(visible, Ordering::AcqRel);
        let expanded = visible && phase == IslandPhase::Expanded;
        let was_expanded = self.ui_expanded.swap(expanded, Ordering::AcqRel);
        let wave_visible = visible && phase != IslandPhase::HiddenEdge;
        self.audio_bridge.set_ui_visible(wave_visible);

        if expanded && !was_expanded {
            self.trigger_perf_refresh_async();
        } else if visible && !was_visible {
            let hub = Arc::clone(self);
            if !self.is_headless {
                crate::os_services::thread_pool::submit_mta(move || {
                    hub.push_snapshot_to_ui();
                    hub.push_live_media_to_runtime();
                });
            }
        }
    }

    /// Tracks whether any standalone detached performance/network full card is open so full
    /// telemetry stays live even when the main island is collapsed.
    #[inline]
    pub(crate) fn set_has_detached_perf(&self, has: bool) {
        self.has_detached_perf.store(has, Ordering::Release);
    }

    /// Triggers a single-flight background full performance refresh (e.g. immediately upon
    /// expanding the island from lightweight Compact mode).
    pub(crate) fn trigger_perf_refresh_async(self: &Arc<Self>) {
        if self.is_headless {
            return;
        }
        let need = {
            let st = self.lock_state();
            st.flags.perf && !st.last_perf_was_full
        };
        if !need || self.perf_refresh_in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        let hub = Arc::clone(self);
        let in_flight = Arc::clone(&self.perf_refresh_in_flight);
        crate::os_services::thread_pool::submit_mta(move || {
            hub.sample_perf_if_due(true);
            hub.push_snapshot_to_ui();
            in_flight.store(false, Ordering::Release);
        });
    }

    /// Returns `true` when an unexpired alert banner is currently active for compact display.
    #[allow(dead_code)]
    pub(crate) fn has_active_compact_alert(&self) -> bool {
        self.expire_active_alert_if_due();
        self.lock_state().active_alert.is_some()
    }

    /// Returns `true` when an unexpired alert should pierce fullscreen/maximized auto-avoidance.
    #[allow(dead_code)]
    pub(crate) fn has_piercing_alert(&self) -> bool {
        self.expire_active_alert_if_due();
        self.lock_state()
            .active_alert
            .as_ref()
            .is_some_and(|a| a.kind.pierces_avoidance())
    }

    /// Returns a live concise summary string for detached NanoIsland v2 built-in modules.
    #[allow(dead_code)]
    pub(crate) fn summary_for_builtin_page(&self, widget_id: &str) -> Option<String> {
        let snap = self.snapshot_cached();
        format_builtin_page_summary(widget_id, &snap)
    }

    /// Dispatches an [`IslandAction`] from the Rune UI without blocking UI frames:
    /// potentially blocking I/O, network, OCR, or hardware actions run on a background worker
    /// thread and push the refreshed snapshot upon completion; fast in-memory actions execute
    /// synchronously and immediately push the updated snapshot.
    #[allow(dead_code)]
    pub(crate) fn dispatch_action_for_ui(self: &Arc<Self>, action: IslandAction) {
        if !self.is_headless && should_offload_ui_action(&action) {
            let hub = Arc::clone(self);
            crate::os_services::thread_pool::submit_mta(move || {
                hub.dispatch_action(action);
                hub.push_snapshot_to_ui();
            });
            return;
        }
        self.dispatch_action(action);
        self.push_snapshot_to_ui();
    }

    /// Switches the Shelf/Clipboard page to the File Drop Shelf tab only if not already active.
    pub(crate) fn focus_shelf_tab_for_drop(&self) {
        if self.shelf.snapshot().active_tab != ShelfSubTab::Shelf {
            let _ = self.shelf.handle_action(&IslandAction::Shelf(ShelfAction::SwitchTab(
                ShelfSubTab::Shelf,
            )));
            self.push_snapshot_to_ui();
        }
    }

    /// Adds dropped file/folder paths into the File Drop Shelf and pushes the refreshed snapshot.
    pub(crate) fn add_dropped_files(&self, paths: Vec<String>) -> usize {
        if paths.is_empty() {
            return 0;
        }
        if self.shelf.snapshot().active_tab != ShelfSubTab::Shelf {
            let _ = self.shelf.handle_action(&IslandAction::Shelf(ShelfAction::SwitchTab(
                ShelfSubTab::Shelf,
            )));
        }
        let added = self.shelf.add_files(paths);
        self.push_snapshot_to_ui();
        added
    }

    /// Adds dropped paths, opens the Shelf tab, expands NanoIsland, and pushes the snapshot.
    pub(crate) fn add_dropped_files_and_focus_shelf(&self, paths: Vec<String>) -> usize {
        let added = self.add_dropped_files(paths);
        let handle = self
            .island_handle
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(h) = handle {
            h.update(|st, tx| {
                st.open_page_and_expand("__shelf__");
                tx.wake_after(Duration::ZERO);
            });
        }
        added
    }

    /// Builds the `DockSurfaceEventHook` for `IslandSurfaceController`, routing `PointerLeave` to
    /// Daozai's 120ms debounced leave handler in `Expanded` phase (avoiding false blocks against
    /// the oversized fixed transparent canvas) or `on_ui_hover_leave()` otherwise, and `DropFiles`
    /// to the File Drop Shelf.
    pub(crate) fn build_surface_event_hook(
        self: &Arc<Self>,
        handle: Option<AppHandle<NanoIslandState>>,
    ) -> DockSurfaceEventHook {
        let hub = Arc::clone(self);
        Arc::new(move |ev| match ev {
            DockSurfaceEvent::PointerLeave => {
                if let Some(ref h) = handle {
                    h.update(|st, tx| {
                        if st.phase == IslandPhase::Expanded {
                            if st.sync_external_cursor_presence(false, 0.0) {
                                tx.wake_after(Duration::ZERO);
                            }
                        } else {
                            st.on_ui_hover_leave();
                        }
                    });
                }
            }
            DockSurfaceEvent::DropFiles(drop_ev) => {
                let paths = drop_event_paths_as_strings(&drop_ev);
                if !paths.is_empty() {
                    let _ = hub.add_dropped_files_and_focus_shelf(paths);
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
        self.ingest_im_notification_ex(app_id, "", title, body, true);
    }

    /// Feeds an external WPN IM notification with display `app_name` and optional banner suppression.
    pub(crate) fn ingest_im_notification_ex(
        &self,
        app_id: &str,
        app_name: &str,
        title: &str,
        body: &str,
        emit_alert: bool,
    ) {
        let ready = {
            let mut st = self.lock_state();
            if st.flags.messages {
                true
            } else if st.pending_flags.is_some_and(|f| f.messages) {
                if st.pending_im_notifs.len() >= MAX_PENDING_STARTUP_IM {
                    st.pending_im_notifs.pop_front();
                }
                st.pending_im_notifs.push_back(PendingImNotif {
                    app_id: app_id.to_owned(),
                    app_name: app_name.to_owned(),
                    title: title.to_owned(),
                    body: body.to_owned(),
                    emit_alert,
                });
                false
            } else {
                false
            }
        };
        if !ready {
            return;
        }
        self.sense
            .ingest_im_notification_ex(app_id, app_name, title, body, emit_alert);
        self.push_snapshot_to_ui();
    }

    /// Feeds a Win32 `HSHELL_FLASH` event into `SenseService`'s IM unread monitor.
    pub(crate) fn ingest_im_window_flash(&self, hwnd: isize, app_id_or_exe: &str, title: &str) {
        let ready = {
            let mut st = self.lock_state();
            if st.flags.messages {
                true
            } else if st.pending_flags.is_some_and(|f| f.messages) {
                if st.pending_im_flashes.len() >= MAX_PENDING_STARTUP_IM {
                    st.pending_im_flashes.pop_front();
                }
                st.pending_im_flashes.push_back((
                    hwnd,
                    app_id_or_exe.to_owned(),
                    title.to_owned(),
                ));
                false
            } else {
                false
            }
        };
        if !ready {
            return;
        }
        if self.sense.ingest_im_window_flash(hwnd, app_id_or_exe, title) {
            self.push_snapshot_to_ui();
        }
    }

    /// Synchronizes WinRT Bluetooth peripherals discovered by `OsServicesHub` into `SenseService`.
    /// Always caches the latest WinRT list so enabling/starting the Devices island never loses
    /// the initial startup snapshot due to async `sync_preferences` ordering.
    pub(crate) fn sync_external_wireless_devices(&self, devices: Vec<RawWirelessDevice>) {
        let active_now = {
            let mut st = self.lock_state();
            st.last_wireless_devices = Some(devices.clone());
            st.flags.devices
        };
        if !active_now {
            return;
        }
        self.sense.sync_external_wireless_devices(devices);
        self.push_snapshot_to_ui();
    }

    /// Dispatches a unified [`IslandAction`] from the pure Rune UI to the owning service/bridge.
    pub(crate) fn dispatch_action(&self, action: IslandAction) -> bool {
        match &action {
            IslandAction::ToggleKeepExpanded | IslandAction::MediaToggleLyricsPanel => true,
            IslandAction::MediaSeekBps(bps) => self.handle_media_seek_bps(*bps),
            IslandAction::MediaSetVolumePercent(pct) => self.handle_media_set_volume_percent(*pct),
            IslandAction::MediaToggleMute => self.handle_media_toggle_mute(),
            IslandAction::MediaSetAppVolume { group_id, percent } => {
                self.handle_media_set_app_volume(*group_id, *percent)
            }
            IslandAction::MediaToggleAppMute(group_id) => {
                self.handle_media_toggle_app_mute(*group_id)
            }
            IslandAction::MediaToggleIslandLyrics => self.handle_media_toggle_island_lyrics(),
            IslandAction::MediaAdjustLyricOffsetMs(delta) => {
                self.handle_media_adjust_lyric_offset_ms(*delta)
            }
            IslandAction::MediaRetryLyrics => self.handle_media_retry_lyrics(),
            IslandAction::MediaLaunchPlayer => true,
            IslandAction::Shelf(_) => self.shelf.handle_action(&action),
            IslandAction::Mail(_) => {
                let ok = self.mail.handle_action(&action);
                self.drain_mail_side_effects();
                ok
            }
            IslandAction::Daily(_) => {
                let ok = self.daily.handle_action(&action);
                if let Some(url) = self.daily.take_pending_open_url()
                    && url
                        .get(..8)
                        .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
                    && !self.is_headless
                {
                    let _ = open_path_safely(Path::new(&url));
                }
                ok
            }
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
        self.expire_active_alert_if_due();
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
        let weather_text = if flags.enabled {
            self.resolve_weather_text()
        } else {
            String::new()
        };

        let snap = IslandHubSnapshot {
            shelf: if flags.shelf { self.shelf.snapshot() } else { Default::default() },
            mail: if flags.mail { self.mail.snapshot() } else { Default::default() },
            daily: daily_snap,
            ai: if flags.ai { self.ai.snapshot() } else { Default::default() },
            perf,
            devices: if flags.devices || flags.messages || flags.privacy {
                self.sense.snapshot()
            } else {
                Default::default()
            },
            live_activities: self.live_activities.snapshot(),
            audio_sessions: if flags.media {
                self.audio_bridge.mixer_entries()
            } else {
                Vec::new()
            },
            active_alert,
            clock_text,
            lunar_short,
            weather_text,
            focus_remaining_text,
            album_accent_rgb: self.current_album_accent_rgb(),
        };
        *self
            .cached_snapshot
            .write()
            .unwrap_or_else(PoisonError::into_inner) = snap.clone();
        snap
    }

    /// Pushes the latest [`IslandHubSnapshot`] into Rune's `NanoIslandState` only if changed
    /// (preserving strict 0-FPS idle when nothing updated).
    pub(crate) fn push_snapshot_to_ui(&self) {
        if !self.lock_state().flags.enabled {
            return;
        }
        if !self.is_headless
            && !self.ui_visible.load(Ordering::Acquire)
            && !self.has_detached_perf.load(Ordering::Acquire)
            && !self.has_active_compact_alert()
        {
            return;
        }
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
        self.prefs_tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = self
            .prefs_worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = handle.join();
        }
        self.stop_coordinator_ticker();
        self.bridge_server.stop();
        self.shelf.stop();
        self.mail.stop();
        self.daily.stop();
        self.ai.stop();
        self.sense.stop();
        self.audio_bridge.stop_all();
        self.live_activities.clear();
        {
            let mut st = self.lock_state();
            st.flags = ActiveFlags::default();
            st.cached_perf = SysPerfSnapshot::default();
            st.last_perf_sample = None;
            st.cached_weather_text.clear();
            st.active_alert = None;
            st.active_alert_expires_at = None;
            st.last_pushed_snapshot = None;
        }
        *self
            .perf_sampler
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        self.perf_disk_history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn start_coordinator_ticker(self: &Arc<Self>) {
        if self.ticker_running.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak_hub = Arc::downgrade(self);
        let running = Arc::clone(&self.ticker_running);
        let wake = Arc::clone(&self.ticker_wake);
        let spawned = thread::Builder::new()
            .name("nanoisland-module-hub".to_owned())
            .spawn(move || {
                while running.load(Ordering::Acquire) {
                    let Some(hub) = weak_hub.upgrade() else {
                        break;
                    };
                    hub.coordinator_tick_once();
                    let (lock, cv) = &*wake;
                    let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
                    if !running.load(Ordering::Acquire) {
                        break;
                    }
                    let _ = cv.wait_timeout(guard, COORDINATOR_TICK_INTERVAL);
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
        let (lock, cv) = &*self.ticker_wake;
        let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
        cv.notify_all();
        drop(guard);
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
        self.expire_active_alert_if_due();
        self.bridge_server.tick_expire_cli_activities();
        let (daily_on, perf_on, network_on, media_on) = {
            let st = self.lock_state();
            (st.flags.daily, st.flags.perf, st.flags.network, st.flags.media)
        };
        let ui_vis = self.is_headless || self.ui_visible.load(Ordering::Acquire);
        let detached_perf = self.has_detached_perf.load(Ordering::Acquire);
        if daily_on {
            self.daily.tick(current_unix_secs());
        }
        if perf_on && (ui_vis || detached_perf) {
            self.sample_perf_if_due(false);
        }
        if network_on && (ui_vis || detached_perf) {
            self.trigger_network_rtt_probe(false);
        }
        if media_on && ui_vis {
            self.push_live_media_to_runtime();
        }
        if ui_vis || detached_perf || self.has_active_compact_alert() {
            self.push_snapshot_to_ui();
        }
    }

    pub(super) fn upgrade_runtime(&self) -> Option<Arc<ShellRuntime>> {
        self.runtime
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(Weak::upgrade)
    }

    pub(super) fn lock_state(&self) -> std::sync::MutexGuard<'_, HubMutableState> {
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
