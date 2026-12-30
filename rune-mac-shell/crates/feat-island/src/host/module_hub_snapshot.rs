//! Incremental revision-diff snapshot assembly, action dispatch, and zero-deep-copy UI push
//! for [`IslandModuleHub`].

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::thread;
use std::time::Duration;

use nano_shell_api::IslandCardPlugin;
use shell_island_core::{
    DailyAction, HealthKind, IslandAction, IslandHubSnapshot, IslandServiceProvider,
    SysPerfSnapshot,
};
use shell_win32::open_path_safely;

use super::ecosystem_bridge::{current_unix_secs, local_clock_and_lunar};
use super::module_hub::{ActiveFlags, IslandModuleHub};
use super::shared_shelf_sync::is_shelf_files_mutation;

const COORDINATOR_TICK_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct CachedSnapshotKey {
    host_rev: u64,
    live_rev: u64,
    clock_text: String,
    lunar_short: String,
    weather_text: String,
    album_accent_rgb: Option<[u8; 3]>,
    flags: ActiveFlags,
    plugin_revs: [u64; 5],
}

impl IslandModuleHub {
    /// Returns the latest cached `Arc<IslandHubSnapshot>` with zero deep copies.
    #[must_use]
    pub fn snapshot_cached_arc(&self) -> Arc<IslandHubSnapshot> {
        Arc::clone(
            &self
                .cached_snapshot
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Returns the latest cached [`IslandHubSnapshot`] without acquiring any background service lock.
    #[must_use]
    pub fn snapshot_cached(&self) -> IslandHubSnapshot {
        (*self.snapshot_cached_arc()).clone()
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

    /// Dispatches a unified [`IslandAction`] from the pure Rune UI to the owning service/bridge.
    pub fn dispatch_action(&self, action: IslandAction) -> bool {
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
            IslandAction::Shelf(shelf_act) => {
                let ok = self.shelf.handle_action(&action);
                if ok {
                    let _ = self.builtin_plugins.shelf.notify_changed();
                    if is_shelf_files_mutation(shelf_act) {
                        self.publish_shelf_to_shared_hub();
                    }
                }
                ok
            }
            IslandAction::Mail(_) => {
                let ok = self.mail.handle_action(&action);
                if ok {
                    let _ = self.builtin_plugins.mail.notify_changed();
                }
                self.drain_mail_side_effects();
                ok
            }
            IslandAction::Daily(daily_act) => {
                match daily_act {
                    DailyAction::LogWater(_) => {
                        self.dismiss_active_health_alert(Some(HealthKind::Water));
                    }
                    DailyAction::AckHealthReminder(kind) => {
                        self.dismiss_active_health_alert(Some(*kind));
                    }
                    _ => {}
                }
                let ok = self.daily.handle_action(&action);
                if ok {
                    let _ = self.builtin_plugins.daily.notify_changed();
                }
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
            IslandAction::Ai(_) => {
                let ok = self.ai.handle_action(&action);
                if ok {
                    let _ = self.builtin_plugins.ai.notify_changed();
                }
                ok
            }
            IslandAction::Sense(sense_act) => {
                let ok = self.handle_sense_or_perf_action(sense_act, &action);
                if ok {
                    let _ = self.builtin_plugins.sense.notify_changed();
                }
                ok
            }
            IslandAction::DismissAlert(id) => {
                self.dismiss_alert(id);
                true
            }
            IslandAction::TriggerAlertAction { alert_id, payload } => {
                self.dismiss_alert(alert_id);
                self.dispatch_alert_payload(payload, &action)
            }
        }
    }

    fn current_plugin_revisions(&self) -> [u64; 5] {
        [
            self.builtin_plugins.shelf.revision(),
            self.builtin_plugins.mail.revision(),
            self.builtin_plugins.daily.revision(),
            self.builtin_plugins.ai.revision(),
            self.builtin_plugins.sense.revision(),
        ]
    }

    /// Polls [`IslandSnapshotCache`] with per-plugin `revision` diffing, returning
    /// `(Arc<IslandHubSnapshot>, changed)`.
    ///
    /// When all plugins and host-side fields remain unchanged since the last poll, returns the
    /// cached `Arc<IslandHubSnapshot>` directly (`changed == false`, `Arc::ptr_eq == true`) with
    /// **zero deep copies**.
    #[must_use]
    pub fn snapshot_arc(&self) -> (Arc<IslandHubSnapshot>, bool) {
        self.expire_active_alert_if_due();
        self.drain_mail_side_effects();
        self.collect_service_alerts();

        let (clock_text, lunar_short) = local_clock_and_lunar();
        let flags = self.lock_state().flags;
        let weather_text = if flags.enabled {
            self.resolve_weather_text()
        } else {
            String::new()
        };
        let album_accent_rgb = self.current_album_accent_rgb();
        let host_rev = self.host_revision.load(Ordering::Acquire);
        let live_rev = self.live_activities.revision();
        let plugin_revs = self.current_plugin_revisions();

        let next_key = CachedSnapshotKey {
            host_rev,
            live_rev,
            clock_text: clock_text.clone(),
            lunar_short: lunar_short.clone(),
            weather_text: weather_text.clone(),
            album_accent_rgb,
            flags,
            plugin_revs,
        };

        let (prev_key, host_changed) = {
            let st = self.lock_state();
            let host_changed = match st.last_snap_key.as_ref() {
                None => true,
                Some(prev) => {
                    prev.host_rev != next_key.host_rev
                        || prev.live_rev != next_key.live_rev
                        || prev.clock_text != next_key.clock_text
                        || prev.lunar_short != next_key.lunar_short
                        || prev.weather_text != next_key.weather_text
                        || prev.album_accent_rgb != next_key.album_accent_rgb
                        || prev.flags != next_key.flags
                }
            };
            (st.last_snap_key.clone(), host_changed)
        };

        if host_changed {
            self.snapshot_cache.invalidate();
        }

        let poll = self
            .snapshot_cache
            .poll_if_changed(&self.plugin_registry, |_cards, prev_hub| {
                self.rebuild_incremental_snapshot(
                    prev_hub,
                    prev_key.as_ref(),
                    flags,
                    plugin_revs,
                    clock_text,
                    lunar_short,
                    weather_text,
                    album_accent_rgb,
                )
            });

        if poll.changed {
            {
                let mut st = self.lock_state();
                st.last_snap_key = Some(next_key);
            }
            *self
                .cached_snapshot
                .write()
                .unwrap_or_else(PoisonError::into_inner) = Arc::clone(&poll.hub);
        }
        (poll.hub, poll.changed)
    }

    #[allow(clippy::too_many_arguments)]
    fn rebuild_incremental_snapshot(
        &self,
        prev_hub: &IslandHubSnapshot,
        prev_key: Option<&CachedSnapshotKey>,
        flags: ActiveFlags,
        plugin_revs: [u64; 5],
        clock_text: String,
        lunar_short: String,
        weather_text: String,
        album_accent_rgb: Option<[u8; 3]>,
    ) -> IslandHubSnapshot {
        let prev_revs = prev_key.map(|k| k.plugin_revs);
        let prev_flags = prev_key.map(|k| k.flags);
        let dirty_domain = |idx: usize, was_on: Option<bool>, is_on: bool| -> bool {
            was_on != Some(is_on) || prev_revs.is_none_or(|r| r[idx] != plugin_revs[idx])
        };

        let shelf = if !flags.shelf {
            Default::default()
        } else if dirty_domain(0, prev_flags.map(|f| f.shelf), flags.shelf) {
            self.builtin_plugins.shelf.domain_snapshot()
        } else {
            prev_hub.shelf.clone()
        };

        let mail = if !flags.mail {
            Default::default()
        } else if dirty_domain(1, prev_flags.map(|f| f.mail), flags.mail) {
            self.builtin_plugins.mail.domain_snapshot()
        } else {
            prev_hub.mail.clone()
        };

        let daily = if !flags.daily {
            Default::default()
        } else if dirty_domain(2, prev_flags.map(|f| f.daily), flags.daily) {
            self.builtin_plugins.daily.domain_snapshot()
        } else {
            prev_hub.daily.clone()
        };

        let ai = if !flags.ai {
            Default::default()
        } else if dirty_domain(3, prev_flags.map(|f| f.ai), flags.ai) {
            self.builtin_plugins.ai.domain_snapshot()
        } else {
            prev_hub.ai.clone()
        };

        let sense_on = flags.devices || flags.messages || flags.privacy;
        let prev_sense_on = prev_flags.map(|f| f.devices || f.messages || f.privacy);
        let devices = if !sense_on {
            Default::default()
        } else if dirty_domain(4, prev_sense_on, sense_on) {
            self.builtin_plugins.sense.domain_snapshot()
        } else {
            prev_hub.devices.clone()
        };

        let (perf, active_alert) = {
            let st = self.lock_state();
            let perf = if flags.perf {
                st.cached_perf.clone()
            } else {
                SysPerfSnapshot::default()
            };
            (perf, st.active_alert.clone())
        };
        let focus_remaining_text = if flags.daily && daily.health.focus_dnd_active {
            "专注中".to_owned()
        } else {
            String::new()
        };

        IslandHubSnapshot {
            shelf,
            mail,
            daily,
            ai,
            perf,
            devices,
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
            album_accent_rgb,
        }
    }

    /// Aggregates all enabled services, `LiveActivityBus`, highest-priority alert, and local
    /// clock/lunar summary into an owned [`IslandHubSnapshot`].
    #[must_use]
    pub fn snapshot(&self) -> IslandHubSnapshot {
        (*self.snapshot_arc().0).clone()
    }

    /// Pushes the latest [`IslandHubSnapshot`] into Rune's `NanoIslandState` only if changed
    /// (zero-deep-copy idle short-circuit preserving strict 0-FPS idle).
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
        let (snap_arc, changed) = self.snapshot_arc();
        {
            let mut st = self.lock_state();
            if !changed
                && st
                    .last_pushed_arc
                    .as_ref()
                    .is_some_and(|prev| Arc::ptr_eq(prev, &snap_arc))
            {
                return;
            }
            if st
                .last_pushed_arc
                .as_deref()
                .is_some_and(|prev| prev == snap_arc.as_ref())
            {
                st.last_pushed_arc = Some(snap_arc);
                return;
            }
            st.last_pushed_arc = Some(Arc::clone(&snap_arc));
        }
        let owned = (*snap_arc).clone();
        if (owned.active_alert.is_some()
            || owned.devices.im_unreads.iter().any(|e| e.unread_count > 0))
            && let Some(cb) = self
                .on_compact_idle_unshrink
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        {
            cb();
        }
        handle.update(move |ui_state, tx| {
            ui_state.set_hub_snapshot(owned);
            tx.wake_after(Duration::ZERO);
        });
    }

    /// Stops all background threads, persists service state, and clears transient activities.
    pub fn shutdown(&self) {
        *self
            .shared_shelf_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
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
        self.builtin_plugins.stop_all();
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
            st.last_pushed_arc = None;
            st.last_snap_key = None;
        }
        self.snapshot_cache.invalidate();
        *self
            .perf_sampler
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        self.perf_disk_history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub(super) fn start_coordinator_ticker(self: &Arc<Self>) {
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

    pub(super) fn stop_coordinator_ticker(&self) {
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
        if ui_vis
            && !self.is_headless
            && !self.ui_expanded.load(Ordering::Acquire)
            && let Some(cb) = self
                .on_compact_idle_tick
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        {
            cb(COORDINATOR_TICK_INTERVAL.as_secs_f32());
        }
    }
}
