//! Modular service orchestrator (`IslandModuleHub`) for NanoIsland.
//!
//! Integrates Layer 3 [`IslandPluginRegistry`] + revision-diff [`IslandSnapshotCache`]
//! (`Arc<IslandHubSnapshot>`) over the five built-in domain services (`ShelfService`,
//! `MailService`, `DailyService`, `AiHubService`, `SenseService`):
//! - When `prefs.enabled == false` or a module toggle is off, the corresponding service is
//!   stopped (zero background worker threads, zero OS/network polling).
//! - Idle [`IslandModuleHub::snapshot_arc`] polls perform **zero deep copies** (`Arc::ptr_eq`
//!   remains `true`); dirty polls incrementally refresh only domains whose plugin `revision` or
//!   enabled flag changed.
//! - Redundant UI pushes are skipped before cloning into `NanoIslandState`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock, Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use nano_config::NanoIslandPreferences;
use nano_shell_api::SharedShelfHub;
use rune::AppHandle;
use shell_island_ai::AiHubService;
use shell_island_core::{
    IslandAction, IslandAlertBanner, IslandHubSnapshot, LiveActivityEntry, SysPerfSnapshot,
};
use shell_island_daily::DailyService;
use shell_island_mail::MailService;
use shell_island_sense::{RawWirelessDevice, SenseService};
use shell_island_shelf::ShelfService;
use shell_sysmon::SysmonSampler;

use crate::plugin_registry::{IslandPluginRegistry, IslandSnapshotCache};
use crate::plugins::{
    BuiltinIslandPlugins, BuiltinIslandServices, register_builtin_service_plugins,
};
use crate::ui::{IslandMediaActivity, IslandPhase, NanoIslandState};

use super::audio_bridge::IslandAudioBridge;
use super::bridge_api::{IslandAudioBackend, IslandHostBridge, NoopIslandAudioBackend};
use super::bridge_server::IslandBridgeServer;
pub(crate) use super::ecosystem_bridge::NanoDockShelfBridge;
use super::ecosystem_bridge::{default_daily_storage_path, reconcile_service};
use super::live_activity::LiveActivityBus;
use super::module_hub_media::HubMediaState;
use super::module_hub_snapshot::CachedSnapshotKey;
use super::network_probe::NetworkRttProbe;
use super::page_summary::{format_builtin_page_summary, should_offload_ui_action};
use super::perf_bridge::PerfDiskHistory;
use super::shared_shelf_sync::{SharedShelfHubRef, SharedShelfSync};

const MAX_PENDING_STARTUP_IM: usize = 32;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct ActiveFlags {
    pub(super) enabled: bool,
    pub(super) media: bool,
    pub(super) shelf: bool,
    pub(super) shelf_files: bool,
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
            shelf_files: on && prefs.enable_shelf,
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
    pub(super) last_snap_key: Option<CachedSnapshotKey>,
    pub(super) last_pushed_arc: Option<Arc<IslandHubSnapshot>>,
}

type MediaActivityPushCallback = Arc<dyn Fn(IslandMediaActivity) + Send + Sync>;
type CompactIdleTickCallback = Arc<dyn Fn(f32) + Send + Sync>;
type CompactIdleUnshrinkCallback = Arc<dyn Fn() + Send + Sync>;

/// Central NanoIsland modular hub managing lazy service lifecycle, [`IslandPluginRegistry`],
/// revision-diff [`IslandSnapshotCache`], ecosystem bridges, and snapshots.
pub struct IslandModuleHub {
    pub(super) is_headless: bool,
    pub(super) shelf: Arc<ShelfService>,
    pub(super) mail: Arc<MailService>,
    pub(super) daily: Arc<DailyService>,
    pub(super) ai: Arc<AiHubService>,
    pub(super) sense: Arc<SenseService>,
    pub(super) plugin_registry: Arc<IslandPluginRegistry>,
    pub(super) snapshot_cache: Arc<IslandSnapshotCache>,
    pub(super) builtin_plugins: BuiltinIslandPlugins,
    pub(super) host_revision: Arc<AtomicU64>,
    pub(super) self_weak: Arc<RwLock<Weak<Self>>>,
    pub(super) shared_shelf_sync: Mutex<Option<SharedShelfSync>>,
    pub(super) live_activities: Arc<LiveActivityBus>,
    pub(super) audio_bridge: Arc<IslandAudioBridge>,
    pub(super) bridge_server: Arc<IslandBridgeServer>,
    host: Arc<RwLock<Option<Arc<dyn IslandHostBridge>>>>,
    pub(super) island_handle: Arc<RwLock<Option<AppHandle<NanoIslandState>>>>,
    pub(super) on_media_activity: RwLock<Option<MediaActivityPushCallback>>,
    pub(super) on_compact_idle_tick: RwLock<Option<CompactIdleTickCallback>>,
    pub(super) on_compact_idle_unshrink: RwLock<Option<CompactIdleUnshrinkCallback>>,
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
    pub(super) cached_snapshot: Arc<RwLock<Arc<IslandHubSnapshot>>>,
    pub(super) prefs_tx: Mutex<Option<mpsc::Sender<NanoIslandPreferences>>>,
    pub(super) prefs_worker: Mutex<Option<JoinHandle<()>>>,
    pub(super) ticker_running: Arc<AtomicBool>,
    pub(super) ticker_wake: Arc<(Mutex<()>, Condvar)>,
    pub(super) ticker_worker: Mutex<Option<JoinHandle<()>>>,
}

impl IslandModuleHub {
    /// Creates a dormant [`IslandModuleHub`] with zero background threads started.
    #[must_use]
    pub fn new(is_headless: bool) -> Self {
        Self::new_with_backends(
            is_headless,
            Arc::new(NoopIslandAudioBackend),
            Arc::new(IslandPluginRegistry::new()),
            Arc::new(IslandSnapshotCache::new()),
        )
    }

    /// Creates a dormant [`IslandModuleHub`] backed by caller-provided audio backend,
    /// [`IslandPluginRegistry`], and [`IslandSnapshotCache`].
    #[must_use]
    pub fn new_with_backends(
        is_headless: bool,
        audio_backend: Arc<dyn IslandAudioBackend>,
        plugin_registry: Arc<IslandPluginRegistry>,
        snapshot_cache: Arc<IslandSnapshotCache>,
    ) -> Self {
        let host = Arc::new(RwLock::new(None));
        let island_handle = Arc::new(RwLock::new(None));
        let live_activities = Arc::new(LiveActivityBus::new());
        let audio_bridge = Arc::new(IslandAudioBridge::new(
            is_headless,
            audio_backend,
            Arc::clone(&island_handle),
        ));

        let shelf = Arc::new(if is_headless {
            ShelfService::new(None)
        } else {
            ShelfService::new_default()
        });
        let bridge = Arc::new(NanoDockShelfBridge::new(
            Arc::clone(&host),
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
        let sense = Arc::new(SenseService::with_defaults());

        let builtin_plugins = register_builtin_service_plugins(
            &plugin_registry,
            BuiltinIslandServices {
                ai: Arc::clone(&ai),
                daily: Arc::clone(&daily),
                mail: Arc::clone(&mail),
                sense: Arc::clone(&sense),
                shelf: Arc::clone(&shelf),
            },
        )
        .unwrap_or_else(|_| {
            // Fallback when caller passed a pre-populated registry: still construct fresh
            // local adapters so revision diffing remains self-contained.
            let fresh_reg = IslandPluginRegistry::new();
            register_builtin_service_plugins(
                &fresh_reg,
                BuiltinIslandServices {
                    ai: Arc::clone(&ai),
                    daily: Arc::clone(&daily),
                    mail: Arc::clone(&mail),
                    sense: Arc::clone(&sense),
                    shelf: Arc::clone(&shelf),
                },
            )
            .expect("fresh IslandPluginRegistry accepts built-in plugins")
        });

        let bridge_server = Arc::new(IslandBridgeServer::new(
            ai.approval_center(),
            Arc::clone(&live_activities),
        ));
        let self_weak = Arc::new(RwLock::new(Weak::new()));
        let shared_shelf_sync = if is_headless {
            None
        } else {
            Some(Self::create_shared_shelf_sync(
                SharedShelfHubRef::Global,
                Arc::clone(&shelf),
                Arc::clone(&builtin_plugins.shelf),
                Arc::clone(&self_weak),
            ))
        };

        Self {
            is_headless,
            shelf,
            mail,
            daily,
            ai,
            sense,
            plugin_registry,
            snapshot_cache,
            builtin_plugins,
            host_revision: Arc::new(AtomicU64::new(1)),
            self_weak,
            shared_shelf_sync: Mutex::new(shared_shelf_sync),
            live_activities,
            audio_bridge,
            bridge_server,
            host,
            island_handle,
            on_media_activity: RwLock::new(None),
            on_compact_idle_tick: RwLock::new(None),
            on_compact_idle_unshrink: RwLock::new(None),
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
            cached_snapshot: Arc::new(RwLock::new(Arc::new(IslandHubSnapshot::default()))),
            prefs_tx: Mutex::new(None),
            prefs_worker: Mutex::new(None),
            ticker_running: Arc::new(AtomicBool::new(false)),
            ticker_wake: Arc::new((Mutex::new(()), Condvar::new())),
            ticker_worker: Mutex::new(None),
        }
    }

    /// Returns the shared [`IslandPluginRegistry`] populated with the five built-in domain plugins.
    #[must_use]
    pub fn plugin_registry(&self) -> Arc<IslandPluginRegistry> {
        Arc::clone(&self.plugin_registry)
    }

    /// Returns the shared revision-diff [`IslandSnapshotCache`].
    #[must_use]
    pub fn snapshot_cache(&self) -> Arc<IslandSnapshotCache> {
        Arc::clone(&self.snapshot_cache)
    }

    /// Registers low-frequency compact-idle shrink tick and pre-alert unshrink callbacks wired
    /// from [`super::host_wire::wire_callbacks_and_hooks`].
    pub(crate) fn set_compact_idle_hooks(
        &self,
        on_tick: Option<CompactIdleTickCallback>,
        on_unshrink: Option<CompactIdleUnshrinkCallback>,
    ) {
        *self
            .on_compact_idle_tick
            .write()
            .unwrap_or_else(PoisonError::into_inner) = on_tick;
        *self
            .on_compact_idle_unshrink
            .write()
            .unwrap_or_else(PoisonError::into_inner) = on_unshrink;
    }

    /// Binds [`IslandHostBridge`], `AppHandle<NanoIslandState>`, and an optional callback for
    /// forwarding refreshed media activities into the island controller.
    pub(crate) fn bind_bridge_and_handle(
        self: &Arc<Self>,
        host: Arc<dyn IslandHostBridge>,
        handle: AppHandle<NanoIslandState>,
        on_media_activity: Option<MediaActivityPushCallback>,
    ) {
        *self
            .self_weak
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(self);
        *self.host.write().unwrap_or_else(PoisonError::into_inner) = Some(host);
        *self
            .island_handle
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(handle);
        *self
            .on_media_activity
            .write()
            .unwrap_or_else(PoisonError::into_inner) = on_media_activity;

        let weak_hub = Arc::downgrade(self);
        let notify_host = move || {
            if let Some(hub) = weak_hub.upgrade() {
                hub.bump_host_revision();
                hub.push_snapshot_to_ui();
            }
        };
        let notify_host_arc: Arc<dyn Fn() + Send + Sync> = Arc::new(notify_host.clone());
        self.live_activities.set_on_change(notify_host);
        self.audio_bridge.set_on_sessions_changed(notify_host_arc);

        let bind_plugin_push = |plugin_notify: Arc<dyn Fn() + Send + Sync>, push_media: bool| {
            let weak = Arc::downgrade(self);
            move || {
                plugin_notify();
                if let Some(hub) = weak.upgrade() {
                    hub.push_snapshot_to_ui();
                    if push_media {
                        hub.push_live_media_to_runtime();
                    }
                }
            }
        };

        let shelf_p = Arc::clone(&self.builtin_plugins.shelf);
        self.shelf.set_on_change(bind_plugin_push(
            Arc::new(move || {
                let _ = shelf_p.notify_changed();
            }),
            false,
        ));
        let mail_p = Arc::clone(&self.builtin_plugins.mail);
        self.mail.set_on_change(Arc::new(bind_plugin_push(
            Arc::new(move || {
                let _ = mail_p.notify_changed();
            }),
            false,
        )));
        let daily_p = Arc::clone(&self.builtin_plugins.daily);
        self.daily.set_on_change(Arc::new(bind_plugin_push(
            Arc::new(move || {
                let _ = daily_p.notify_changed();
            }),
            false,
        )));
        let ai_p = Arc::clone(&self.builtin_plugins.ai);
        self.ai.set_on_change(bind_plugin_push(
            Arc::new(move || {
                let _ = ai_p.notify_changed();
            }),
            false,
        ));
        let sense_p = Arc::clone(&self.builtin_plugins.sense);
        self.sense.set_on_change(bind_plugin_push(
            Arc::new(move || {
                let _ = sense_p.notify_changed();
            }),
            true,
        ));
    }

    #[inline]
    pub(super) fn bump_host_revision(&self) {
        self.host_revision.fetch_add(1, Ordering::AcqRel);
    }

    /// Returns the shared [`LiveActivityBus`].
    #[must_use]
    pub fn live_activity_bus(&self) -> Arc<LiveActivityBus> {
        Arc::clone(&self.live_activities)
    }

    /// Rebinds per-app CoreAudio session notifications after a default audio endpoint switch.
    pub fn rebind_audio_default_endpoint(&self) {
        self.audio_bridge.rebind_default_endpoint();
    }

    /// Lazily starts enabled module services and stops disabled ones (zero threads when off).
    pub(crate) fn sync_preferences(self: &Arc<Self>, prefs: &NanoIslandPreferences) {
        *self
            .self_weak
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(self);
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
        let want = ActiveFlags::from_prefs(prefs);

        reconcile_service(self.shelf.as_ref(), want.shelf);
        reconcile_service(self.mail.as_ref(), want.mail);
        reconcile_service(self.daily.as_ref(), want.daily);
        reconcile_service(self.ai.as_ref(), want.ai);
        reconcile_service(self.sense.as_ref(), want.sense_needed());
        self.audio_bridge.set_enabled(want.media);
        self.apply_fine_grained_prefs(prefs);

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
                st.last_pushed_arc = None;
                st.last_snap_key = None;
                self.ai.clear_pending_alerts();
            } else if !st.flags.enabled || !st.flags.ai {
                // Enabling NanoIsland / AI Agent monitoring must never replay historical
                // completion alerts that were queued while the feature was off.
                self.ai.clear_pending_alerts();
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
            let _ = self.builtin_plugins.sense.notify_changed();
        }
        for n in replay_notifs {
            self.sense.ingest_im_notification_ex(
                &n.app_id,
                &n.app_name,
                &n.title,
                &n.body,
                n.emit_alert,
            );
            let _ = self.builtin_plugins.sense.notify_changed();
        }
        for (hwnd, exe, title) in replay_flashes {
            if self.sense.ingest_im_window_flash(hwnd, &exe, &title) {
                let _ = self.builtin_plugins.sense.notify_changed();
            }
        }

        self.bump_host_revision();
        self.snapshot_cache.invalidate();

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
                    .unwrap_or_else(PoisonError::into_inner) =
                    Arc::new(IslandHubSnapshot::default());
            }
        }
    }

    /// Synchronizes live UI visibility & phase from [`NanoIslandController`].
    pub(crate) fn set_ui_visibility(self: &Arc<Self>, visible: bool, phase: IslandPhase) {
        let was_visible = self.ui_visible.swap(visible, Ordering::AcqRel);
        let expanded = visible && phase == IslandPhase::Expanded;
        let was_expanded = self.ui_expanded.swap(expanded, Ordering::AcqRel);
        let wave_visible = visible && phase != IslandPhase::HiddenEdge;
        self.audio_bridge.set_ui_visible(wave_visible);

        if expanded && !was_expanded {
            self.trigger_perf_refresh_async();
        } else if visible && !was_visible && !self.is_headless {
            let hub = Arc::clone(self);
            if let Some(host) = self.host_bridge() {
                host.submit_mta(Box::new(move || {
                    hub.push_snapshot_to_ui();
                    hub.push_live_media_to_runtime();
                }));
            }
        }
    }

    /// Tracks whether any standalone detached performance/network full card is open.
    #[inline]
    pub(crate) fn set_has_detached_perf(&self, has: bool) {
        self.has_detached_perf.store(has, Ordering::Release);
    }

    /// Triggers a single-flight background full performance refresh.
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
        if let Some(host) = self.host_bridge() {
            host.submit_mta(Box::new(move || {
                hub.sample_perf_if_due(true);
                hub.push_snapshot_to_ui();
                in_flight.store(false, Ordering::Release);
            }));
        } else {
            in_flight.store(false, Ordering::Release);
        }
    }

    /// Returns `true` when an unexpired alert banner is currently active for compact display.
    pub(crate) fn has_active_compact_alert(&self) -> bool {
        self.expire_active_alert_if_due();
        self.collect_service_alerts();
        self.lock_state().active_alert.is_some()
    }

    /// Returns `true` when an unexpired alert should pierce fullscreen/maximized auto-avoidance.
    #[cfg(test)]
    pub(crate) fn has_piercing_alert(&self) -> bool {
        self.expire_active_alert_if_due();
        self.collect_service_alerts();
        self.lock_state()
            .active_alert
            .as_ref()
            .is_some_and(|a| a.kind.pierces_avoidance())
    }

    /// Returns a live concise summary string for detached NanoIsland built-in modules.
    #[must_use]
    pub fn summary_for_builtin_page(&self, widget_id: &str) -> Option<String> {
        let snap = self.snapshot_cached_arc();
        format_builtin_page_summary(widget_id, &snap)
    }

    /// Dispatches an [`IslandAction`] from the Rune UI without blocking UI frames.
    pub(crate) fn dispatch_action_for_ui(self: &Arc<Self>, action: IslandAction) {
        if !self.is_headless
            && should_offload_ui_action(&action)
            && let Some(host) = self.host_bridge()
        {
            let hub = Arc::clone(self);
            host.submit_mta(Box::new(move || {
                hub.dispatch_action(action);
                hub.push_snapshot_to_ui();
            }));
            return;
        }
        self.dispatch_action(action);
        self.push_snapshot_to_ui();
    }

    /// Upserts an external Live Activity ring.
    pub fn push_live_activity(&self, entry: LiveActivityEntry) {
        self.live_activities.upsert_activity(entry);
    }

    /// Finishes and removes an external Live Activity ring by `task_id`.
    pub fn finish_live_activity(&self, task_id: &str) {
        let _ = self.live_activities.finish_activity(task_id);
    }

    /// Feeds an external WPN IM notification into `SenseService` when devices/IM is active.
    pub fn ingest_im_notification(&self, app_id: &str, title: &str, body: &str) {
        self.ingest_im_notification_ex(app_id, "", title, body, true);
    }

    /// Feeds an external WPN IM notification with display `app_name` and optional banner suppression.
    pub fn ingest_im_notification_ex(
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
        let _ = self.builtin_plugins.sense.notify_changed();
        self.push_snapshot_to_ui();
    }

    /// Feeds a Win32 `HSHELL_FLASH` event into `SenseService`'s IM unread monitor.
    pub fn ingest_im_window_flash(&self, hwnd: isize, app_id_or_exe: &str, title: &str) {
        let ready = {
            let mut st = self.lock_state();
            if st.flags.messages {
                true
            } else if st.pending_flags.is_some_and(|f| f.messages) {
                if let Some(existing) = st
                    .pending_im_flashes
                    .iter_mut()
                    .find(|(h, _, _)| hwnd != 0 && *h == hwnd)
                {
                    existing.1 = app_id_or_exe.to_owned();
                    existing.2 = title.to_owned();
                } else {
                    if st.pending_im_flashes.len() >= MAX_PENDING_STARTUP_IM {
                        st.pending_im_flashes.pop_front();
                    }
                    st.pending_im_flashes.push_back((
                        hwnd,
                        app_id_or_exe.to_owned(),
                        title.to_owned(),
                    ));
                }
                false
            } else {
                false
            }
        };
        if !ready {
            return;
        }
        if self.sense.ingest_im_window_flash(hwnd, app_id_or_exe, title) {
            let _ = self.builtin_plugins.sense.notify_changed();
            self.push_snapshot_to_ui();
        }
    }

    /// Wakes `SenseService` immediately when top-level foreground window focus changes so
    /// focusing an IM client clears its unread badge without waiting for the idle fallback timer.
    pub fn notify_im_window_topology_changed(&self) {
        if self.lock_state().flags.messages {
            self.sense.notify_window_topology_changed();
        }
    }

    /// Synchronizes WinRT Bluetooth peripherals discovered by the host into `SenseService`.
    pub fn sync_external_wireless_devices(&self, devices: Vec<RawWirelessDevice>) {
        let active_now = {
            let mut st = self.lock_state();
            st.last_wireless_devices = Some(devices.clone());
            st.flags.devices
        };
        if !active_now {
            return;
        }
        self.sense.sync_external_wireless_devices(devices);
        let _ = self.builtin_plugins.sense.notify_changed();
        self.push_snapshot_to_ui();
    }

    pub(super) fn host_bridge(&self) -> Option<Arc<dyn IslandHostBridge>> {
        self.host
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn lock_state(&self) -> std::sync::MutexGuard<'_, HubMutableState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn create_shared_shelf_sync(
        hub_ref: SharedShelfHubRef,
        shelf: Arc<ShelfService>,
        shelf_plugin: Arc<crate::plugins::ShelfPlugin>,
        self_weak: Arc<RwLock<Weak<Self>>>,
    ) -> SharedShelfSync {
        let on_remote_sync: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let weak = self_weak
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(hub) = weak.upgrade() {
                hub.push_snapshot_to_ui();
            }
        });
        SharedShelfSync::attach(hub_ref, shelf, shelf_plugin, on_remote_sync)
    }

    /// Attaches bidirectional DropShelf sync to a specific [`SharedShelfHub`] instance.
    pub fn attach_shared_shelf_hub(&self, shared_hub: Arc<SharedShelfHub>) {
        let sync = Self::create_shared_shelf_sync(
            SharedShelfHubRef::Custom(shared_hub),
            Arc::clone(&self.shelf),
            Arc::clone(&self.builtin_plugins.shelf),
            Arc::clone(&self.self_weak),
        );
        *self
            .shared_shelf_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(sync);
    }

    /// Attaches bidirectional DropShelf sync to [`nano_shell_api::global_shared_shelf_hub`].
    pub fn attach_global_shared_shelf_hub(&self) {
        let sync = Self::create_shared_shelf_sync(
            SharedShelfHubRef::Global,
            Arc::clone(&self.shelf),
            Arc::clone(&self.builtin_plugins.shelf),
            Arc::clone(&self.self_weak),
        );
        *self
            .shared_shelf_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(sync);
    }

    pub(super) fn publish_shelf_to_shared_hub(&self) {
        let guard = self
            .shared_shelf_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(sync) = guard.as_ref() {
            let _ = sync.publish_from_shelf(&self.shelf);
        }
    }

    #[cfg(test)]
    pub(crate) fn shelf_files_for_test(&self) -> Vec<shell_island_core::ShelfFileEntry> {
        self.shelf.snapshot().files
    }

    #[cfg(test)]
    pub(crate) fn mail_service(&self) -> &MailService {
        self.mail.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn service_running_flags(&self) -> [bool; 5] {
        use shell_island_core::IslandServiceProvider;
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
