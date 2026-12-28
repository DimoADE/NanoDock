//! Strongly-typed [`IslandHostHandle`] replacing `dyn Any` controller slots and
//! `dyn IslandRuntimeHooks` with lock-free / coalesced UI-thread dispatch.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use nano_config::NanoIslandPreferences;
use rune::AppHandle;
use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    LiveActivityEntry, MailAccountConfig, MailAccountSummary,
};
use shell_island_sense::RawWirelessDevice;

use crate::plugin_registry::{IslandPluginRegistry, IslandSnapshotCache};
use crate::ui::{IslandMediaActivity, IslandSystemHudActivity, NanoIslandState};

use super::bridge_api::{IslandHostBridge, IslandMediaSnapshot};
use super::config::IslandEcologySnapshot;
use super::controller::NanoIslandController;
use super::cursor_hit::{CursorFastEval, IslandCursorHitCache};
use super::module_hub::IslandModuleHub;
use super::placement::MainWindowOp;

/// Stores `value` into `slot` (replacing any older queued update) and returns `true` only on the
/// `None -> Some` transition so at most one deferred UI-thread flush is scheduled at a time.
#[inline]
pub(super) fn coalesce_pending<T>(slot: &Mutex<Option<T>>, value: T) -> bool {
    slot.lock()
        .map(|mut pending| pending.replace(value).is_none())
        .unwrap_or(false)
}

type PendingEcologyBatch = IslandEcologySnapshot;
type PendingCursorTick = (Option<(i32, i32)>, bool, u64);

/// Strongly-typed Layer 3 host handle coordinating [`NanoIslandController`] and
/// [`IslandModuleHub`] from `shell-app` and [`crate::IslandFeature`] with zero `dyn Any`.
pub struct IslandHostHandle {
    pub(super) host: Arc<dyn IslandHostBridge>,
    pub(super) controller: Arc<Mutex<NanoIslandController>>,
    pub(super) module_hub: Arc<IslandModuleHub>,
    pub(super) island_handle: AppHandle<NanoIslandState>,
    pub(super) visible_for_hud: Arc<AtomicBool>,
    pub(super) live_hwnds: Arc<RwLock<Vec<isize>>>,
    pub(super) top_edge_exclusion: Arc<RwLock<Option<(isize, i32, i32)>>>,
    pub(super) cursor_hit_cache: Arc<RwLock<IslandCursorHitCache>>,
    pub(super) shared_polled_inside: Arc<AtomicU8>,
    pub(super) compact_idle_shrunk: Arc<AtomicBool>,
    pub(super) pending_media: Arc<Mutex<Option<Option<IslandMediaActivity>>>>,
    pub(super) pending_hud: Arc<Mutex<Option<IslandSystemHudActivity>>>,
    pub(super) pending_lyric: Arc<Mutex<Option<Option<String>>>>,
    pub(super) pending_network: Arc<Mutex<Option<(f32, f32)>>>,
    pub(super) pending_widget_trees: Arc<AtomicBool>,
    pub(super) pending_ecology: Arc<Mutex<Option<PendingEcologyBatch>>>,
    pub(super) pending_cursor_tick: Arc<Mutex<Option<PendingCursorTick>>>,
    pub(super) shutdown_done: AtomicBool,
}

impl IslandHostHandle {
    /// Returns the underlying [`NanoIslandController`] mutex handle.
    #[inline]
    #[must_use]
    pub fn controller(&self) -> &Arc<Mutex<NanoIslandController>> {
        &self.controller
    }

    /// Returns the shared [`IslandModuleHub`].
    #[inline]
    #[must_use]
    pub fn module_hub(&self) -> &Arc<IslandModuleHub> {
        &self.module_hub
    }

    /// Returns a clone of the Rune [`AppHandle<NanoIslandState>`].
    #[inline]
    #[must_use]
    pub fn app_handle(&self) -> AppHandle<NanoIslandState> {
        self.island_handle.clone()
    }

    /// Returns the shared [`IslandPluginRegistry`] owned by the hub.
    #[inline]
    #[must_use]
    pub fn plugin_registry(&self) -> Arc<IslandPluginRegistry> {
        self.module_hub.plugin_registry()
    }

    /// Returns the shared revision-diff [`IslandSnapshotCache`] owned by the hub.
    #[inline]
    #[must_use]
    pub fn snapshot_cache(&self) -> Arc<IslandSnapshotCache> {
        self.module_hub.snapshot_cache()
    }

    /// Opens the NanoIsland Component Library / Gallery workshop via the host bridge.
    pub fn open_gallery(&self) {
        self.host.open_gallery_workshop();
    }

    /// Rebinds per-app CoreAudio session notifications after a default render device change.
    pub fn rebind_audio_default_endpoint(&self) {
        self.module_hub.rebind_audio_default_endpoint();
    }

    /// Applies screenshot yield (`yield_below_screenshot` / `ensure_topmost`) on the UI thread.
    pub fn apply_screenshot_yield(&self, yielded: bool, target: Option<isize>) {
        let ctrl_arc = Arc::clone(&self.controller);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.apply_screenshot_yield(yielded, target);
            }
        }));
    }

    fn schedule_media_update(&self, next: Option<IslandMediaActivity>) {
        if coalesce_pending(&self.pending_media, next) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_media = Arc::clone(&self.pending_media);
            self.host.run_on_ui_thread(Box::new(move || {
                let latest = pending_media.lock().ok().and_then(|mut g| g.take());
                if let Some(media_opt) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    match media_opt {
                        Some(media) => ctrl.push_media(media),
                        None => ctrl.clear_media(),
                    }
                }
            }));
        }
    }

    /// Toggles NanoIsland visibility/expansion from the global `ToggleIsland` shortcut.
    pub fn toggle(&self) {
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                let op = ctrl.toggle_from_shortcut(&host_ui, &weak);
                (ctrl.app_handle_clone(), op)
            } else {
                (None, MainWindowOp::None)
            };
            op.apply(handle_opt.as_ref());
        }));
    }

    /// Hot-syncs persisted [`NanoIslandPreferences`] into [`NanoIslandController`] and
    /// [`IslandModuleHub`].
    pub fn sync_preferences(&self, prefs: &NanoIslandPreferences) {
        let next = prefs.clone();
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                let op = ctrl.sync_preferences(&next, &host_ui, &weak);
                (ctrl.app_handle_clone(), op)
            } else {
                (None, MainWindowOp::None)
            };
            op.apply(handle_opt.as_ref());
        }));
    }

    /// Live-previews NanoIsland scale (retained for API compatibility; scale locked at 100%).
    pub fn preview_scale(&self, scale_percent: Option<u32>) {
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.preview_scale(scale_percent, host_ui.as_ref());
            }
        }));
    }

    /// Synchronizes global dark/light theme, Reduce Transparency, Reduce Motion, and locale.
    pub fn sync_appearance(&self) {
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.sync_appearance(&host_ui, &weak);
            }
        }));
    }

    /// Recalls all detached floating NanoIsland windows back into the main island.
    pub fn recall_all_detached(&self) {
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.recall_all_detached(host_ui.as_ref());
            }
        }));
    }

    /// Pushes a live [`IslandMediaActivity`] into NanoIsland.
    pub fn push_media(&self, media: IslandMediaActivity) {
        self.schedule_media_update(Some(media));
    }

    /// Pushes a raw GSMTC [`IslandMediaSnapshot`] through the media/lyrics pipeline.
    pub fn push_media_snapshot(&self, media: IslandMediaSnapshot) {
        let (vol_01, muted) = self.host.system_volume_state();
        let act = self.module_hub.update_media_snapshot(media, vol_01, muted);
        self.schedule_media_update(act);
    }

    /// Synchronizes live master audio volume/mute into NanoIsland's inline media bar.
    pub fn push_media_volume(&self, volume_01: f32, muted: bool) {
        if let Some(act) = self.module_hub.update_media_volume(volume_01, muted) {
            self.schedule_media_update(Some(act));
        }
    }

    /// Clears stale media playback state inside NanoIsland.
    pub fn clear_media(&self) {
        self.schedule_media_update(None);
    }

    /// Pushes a synchronized `.lrc` lyric line into NanoIsland.
    pub fn push_lyric(&self, lyric: Option<String>) {
        if coalesce_pending(&self.pending_lyric, lyric) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_lyric = Arc::clone(&self.pending_lyric);
            self.host.run_on_ui_thread(Box::new(move || {
                let latest = pending_lyric.lock().ok().and_then(|mut g| g.take());
                if let Some(lyric_opt) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.push_lyric(lyric_opt);
                }
            }));
        }
    }

    /// Pushes live network throughput `(down_kbps, up_kbps)` into NanoIsland.
    pub fn push_network(&self, down_kbps: f32, up_kbps: f32) {
        if coalesce_pending(&self.pending_network, (down_kbps, up_kbps)) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_network = Arc::clone(&self.pending_network);
            self.host.run_on_ui_thread(Box::new(move || {
                let latest = pending_network.lock().ok().and_then(|mut g| g.take());
                if let Some((down, up)) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.push_network(down, up);
                }
            }));
        }
    }

    /// Routes a transient system HUD notification into NanoIsland; returns `true` if accepted.
    ///
    /// Performs a fast lock-free eligibility check on the caller thread so background threads
    /// never acquire `Mutex<NanoIslandController>`.
    pub fn push_hud(&self, hud: IslandSystemHudActivity) -> bool {
        if !self.visible_for_hud.load(Ordering::Acquire)
            || !self.host.island_preferences().show_system_hud
        {
            return false;
        }
        if coalesce_pending(&self.pending_hud, hud) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_hud = Arc::clone(&self.pending_hud);
            let host_ui = Arc::clone(&self.host);
            self.host.run_on_ui_thread(Box::new(move || {
                let latest = pending_hud.lock().ok().and_then(|mut g| g.take());
                if let Some(next_hud) = latest {
                    let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                        let (_, op) = ctrl.push_hud(next_hud, host_ui.as_ref());
                        (ctrl.app_handle_clone(), op)
                    } else {
                        (None, MainWindowOp::None)
                    };
                    op.apply(handle_opt.as_ref());
                }
            }));
        }
        true
    }

    /// Returns `true` when NanoIsland is currently visible and able to host transient HUDs.
    #[inline]
    #[must_use]
    pub fn is_visible_for_hud(&self) -> bool {
        self.visible_for_hud.load(Ordering::Acquire)
    }

    /// Notifies NanoIsland that monitor topology or DPI layout changed.
    pub fn on_display_topology_changed(&self) {
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                let op = ctrl.on_display_topology_changed(&host_ui, &weak);
                (ctrl.app_handle_clone(), op)
            } else {
                (None, MainWindowOp::None)
            };
            op.apply(handle_opt.as_ref());
        }));
    }

    /// Notifies NanoIsland that the cursor moved onto a different monitor (Follow-Cursor policy).
    pub fn on_cursor_monitor_changed(&self) {
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                let op = ctrl.on_cursor_monitor_changed(host_ui.as_ref());
                (ctrl.app_handle_clone(), op)
            } else {
                (None, MainWindowOp::None)
            };
            op.apply(handle_opt.as_ref());
        }));
    }

    /// Triggers a 1-minute OLED burn-in mitigation pixel-shift step inside NanoIsland.
    pub fn on_oled_shift_tick(&self) {
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_oled_shift_tick(host_ui.as_ref());
            }
        }));
    }

    /// Advances the low-frequency 30-second compact-idle canvas shrink clock from the module
    /// hub's coordinator ticker. Lock-free no-op once shrunk (preserving strict 0-FPS idle).
    pub(crate) fn on_compact_idle_tick(&self, dt_secs: f32) {
        if !self.visible_for_hud.load(Ordering::Acquire)
            || self.compact_idle_shrunk.load(Ordering::Acquire)
        {
            return;
        }
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                let _ = ctrl.advance_compact_idle(dt_secs, host_ui.as_ref());
            }
        }));
    }

    /// Immediately restores the fixed main canvas if currently compact-idle-shrunk (lock-free
    /// no-op when not shrunk).
    pub(crate) fn request_unshrink_if_shrunk(&self) {
        if !self.compact_idle_shrunk.load(Ordering::Acquire) {
            return;
        }
        let ctrl_arc = Arc::clone(&self.controller);
        let host_ui = Arc::clone(&self.host);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                let _ = ctrl.unshrink_compact_canvas(host_ui.as_ref());
            }
        }));
    }

    /// Processes live cursor coordinates from `autohide_poller` with a lock-free geometric fast path.
    pub fn on_cursor_poller_tick(
        &self,
        cursor_px: Option<(i32, i32)>,
        mouse_pressed_edge: bool,
        now_ms: u64,
    ) {
        if !self.visible_for_hud.load(Ordering::Acquire) {
            return;
        }
        let fast_eval = self
            .cursor_hit_cache
            .read()
            .map(|cache| cache.evaluate(cursor_px, mouse_pressed_edge))
            .unwrap_or(CursorFastEval::Ignore);
        match fast_eval {
            CursorFastEval::Ignore => return,
            CursorFastEval::Inside(inside) => {
                let code = if inside { 2 } else { 1 };
                if self.shared_polled_inside.load(Ordering::Acquire) == code {
                    return;
                }
            }
            CursorFastEval::OutsideClick => {}
        }
        let should_schedule = self
            .pending_cursor_tick
            .lock()
            .map(|mut pending| {
                let was_none = pending.is_none();
                let merged_click = mouse_pressed_edge || pending.as_ref().is_some_and(|p| p.1);
                *pending = Some((cursor_px, merged_click, now_ms));
                was_none
            })
            .unwrap_or(false);
        if should_schedule {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_tick = Arc::clone(&self.pending_cursor_tick);
            let host_ui = Arc::clone(&self.host);
            self.host.run_on_ui_thread(Box::new(move || {
                let latest = pending_tick.lock().ok().and_then(|mut g| g.take());
                if let Some((cursor, clicked, ts_ms)) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.on_cursor_poller_tick(cursor, clicked, ts_ms, host_ui.as_ref());
                }
            }));
        }
    }

    /// Collapses an unpinned expanded NanoIsland when an external foreground window takes focus.
    pub fn on_external_foreground_changed(&self) {
        if !self.visible_for_hud.load(Ordering::Acquire) {
            return;
        }
        let ctrl_arc = Arc::clone(&self.controller);
        self.host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_external_foreground_changed();
            }
        }));
    }

    /// Propagates live fullscreen, maximized, and covering-app state to NanoIsland avoidance policy.
    pub fn sync_ecology(&self, ecology: IslandEcologySnapshot) {
        if coalesce_pending(&self.pending_ecology, ecology) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_ecology = Arc::clone(&self.pending_ecology);
            let host_ui = Arc::clone(&self.host);
            self.host.run_on_ui_thread(Box::new(move || {
                let latest = pending_ecology.lock().ok().and_then(|mut g| g.take());
                if let Some(ecology) = latest {
                    let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                        let op = ctrl.sync_ecology_state(ecology, host_ui.as_ref());
                        (ctrl.app_handle_clone(), op)
                    } else {
                        (None, MainWindowOp::None)
                    };
                    op.apply(handle_opt.as_ref());
                }
            }));
        }
    }

    /// Refreshes mounted & detached NanoIsland plugin widget trees.
    pub fn sync_widget_trees(&self) {
        if !self.pending_widget_trees.swap(true, Ordering::AcqRel) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_flag = Arc::clone(&self.pending_widget_trees);
            let host_ui = Arc::clone(&self.host);
            self.host.run_on_ui_thread(Box::new(move || {
                pending_flag.store(false, Ordering::Release);
                if let Ok(mut ctrl) = ctrl_arc.lock() {
                    ctrl.sync_widget_trees(host_ui.as_ref());
                }
            }));
        }
    }

    /// Returns every live NanoIsland HWND (main + detached floating windows).
    #[must_use]
    pub fn all_island_hwnds(&self) -> Vec<isize> {
        self.live_hwnds
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns the exclusive horizontal screen-pixel span `[left, right)` along the top screen
    /// edge reserved for NanoIsland on `monitor_hmon`.
    #[must_use]
    pub fn top_edge_exclusion_x_px(&self, monitor_hmon: isize) -> Option<(i32, i32)> {
        let guard = self
            .top_edge_exclusion
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let (hmon, left, right) = (*guard)?;
        if hmon == 0 || monitor_hmon == 0 || hmon == monitor_hmon {
            Some((left, right))
        } else {
            None
        }
    }

    pub fn push_live_activity(&self, entry: LiveActivityEntry) {
        self.module_hub.push_live_activity(entry);
    }

    pub fn finish_live_activity(&self, task_id: &str) {
        self.module_hub.finish_live_activity(task_id);
    }

    pub fn ingest_im_notification(&self, app_id: &str, title: &str, body: &str) {
        self.module_hub.ingest_im_notification(app_id, title, body);
    }

    pub fn ingest_im_notification_ex(
        &self,
        app_id: &str,
        app_name: &str,
        title: &str,
        body: &str,
        emit_alert: bool,
    ) {
        self.module_hub
            .ingest_im_notification_ex(app_id, app_name, title, body, emit_alert);
    }

    pub fn ingest_im_window_flash(&self, hwnd: isize, app_id_or_exe: &str, title: &str) {
        self.module_hub
            .ingest_im_window_flash(hwnd, app_id_or_exe, title);
    }

    pub fn notify_im_window_topology_changed(&self) {
        self.module_hub.notify_im_window_topology_changed();
    }

    pub fn sync_wireless_devices(&self, devices: Vec<RawWirelessDevice>) {
        self.module_hub.sync_external_wireless_devices(devices);
    }

    #[must_use]
    pub fn mail_account_summaries(&self) -> Vec<MailAccountSummary> {
        self.module_hub.mail_account_summaries()
    }

    pub fn upsert_mail_account(
        &self,
        config: MailAccountConfig,
        password: String,
    ) -> Result<(), String> {
        self.module_hub.upsert_mail_account(config, password)
    }

    pub fn delete_mail_account(&self, account_id: &str) {
        self.module_hub.delete_mail_account(account_id);
    }

    pub fn sync_mail_now(&self) {
        self.module_hub.sync_mail_now();
    }

    #[must_use]
    pub fn calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
        self.module_hub.calendar_account_summaries()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_calendar_account(
        &self,
        account_id: String,
        label: String,
        provider: CalendarProviderKind,
        endpoint_url: String,
        username: String,
        password: String,
    ) -> Result<(), String> {
        self.module_hub.upsert_calendar_account(
            account_id,
            label,
            provider,
            endpoint_url,
            username,
            password,
        )
    }

    pub fn delete_calendar_account(&self, account_id: &str) {
        self.module_hub.delete_calendar_account(account_id);
    }

    pub fn sync_calendar_now(&self) {
        self.module_hub.sync_calendar_now();
    }

    #[must_use]
    pub fn ai_account_summaries(&self) -> Vec<AiAccountSummary> {
        self.module_hub.ai_account_summaries()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_ai_account(
        &self,
        account_id: String,
        label: String,
        provider: AiProviderKind,
        endpoint_url: String,
        api_key: String,
        pin_on_resident_bar: bool,
    ) -> Result<(), String> {
        self.module_hub.upsert_ai_account(
            account_id,
            label,
            provider,
            endpoint_url,
            api_key,
            pin_on_resident_bar,
        )
    }

    pub fn delete_ai_account(&self, account_id: &str) {
        self.module_hub.delete_ai_account(account_id);
    }

    pub fn sync_ai_now(&self) {
        self.module_hub.sync_ai_now();
    }

    /// Cleanly tears down main and detached NanoIsland windows and stops all hub workers.
    /// Idempotent across repeated calls.
    pub fn shutdown(&self) {
        if self.shutdown_done.swap(true, Ordering::AcqRel) {
            return;
        }
        let (handle_opt, op) = if let Ok(mut ctrl) = self.controller.lock() {
            let op = ctrl.shutdown(self.host.as_ref());
            (ctrl.app_handle_clone(), op)
        } else {
            (None, MainWindowOp::None)
        };
        op.apply(handle_opt.as_ref());
        self.module_hub.shutdown();
    }
}
