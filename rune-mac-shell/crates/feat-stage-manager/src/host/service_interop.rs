//! Interop helpers on [`StageManagerHandle`] and [`OrchestratorState`] for:
//! 1. Protecting shell trigger bars (MenuBar / Dock) and the active Popover from premature
//!    dismissal on raw `ExternalPointerDown` events.
//! 2. Synchronously handshaking external shell folder opens (`OwnAppJoinActiveStage`) so an
//!    in-process NanoFiles window opened from a third-party app joins the active desktop stage
//!    alongside that app instead of being cloaked into the sidebar or evicting the caller.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsWindow, IsWindowVisible,
};

use crate::ui::StageManagerConfig;

use super::bus::{BusEvent, OverlayYieldSnapshot};
use super::cloak::{
    DeferredExternalRestore, restore_deferred_external_iconic_hwnd,
    reveal_incoming_group_atomically,
};
use super::filter::{
    SingleProbe, is_hwnd_eligible_for_stage_minimize, probe_single_window,
    query_extended_or_window_rect,
};
use super::fullscreen_guard::{needs_periodic_fullscreen_sweep, next_deferred_rebuild_wait_ms};
use super::overlay_scene::StageGpuShared;
use super::service::{
    OrchestratorState, StageManagerHandle, rebuild_topology_and_hosts, snapshot_own_hwnds,
};
use super::service_events::{
    apply_effects, cloak_and_freeze_if_minimized, handle_win_show_with_focus,
    register_record_bookkeeping,
};

const JOIN_ACTIVE_STAGE_TTL: Duration = Duration::from_secs(2);
const DEVICE_RECOVERY_COOLDOWN: Duration = Duration::from_millis(500);
const EXTERNAL_RESTORE_VERIFY_DELAY: Duration = Duration::from_millis(180);
const FRAME0_CLOAK_DELAY: Duration = Duration::from_millis(16);

pub fn decode_stage_config_json(raw: &str) -> StageManagerConfig {
    serde_json::from_str::<StageManagerConfig>(raw).unwrap_or_default()
}

pub fn encode_stage_config_json(cfg: &StageManagerConfig) -> String {
    serde_json::to_string_pretty(cfg).unwrap_or_else(|_| "{}".to_string())
}

fn config_file_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("rune-mac-shell").join("stage_manager.json"))
}

pub(super) fn load_config_from_disk() -> StageManagerConfig {
    config_file_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| decode_stage_config_json(&s))
        .unwrap_or_default()
}

pub(super) fn save_config_to_disk(cfg: &StageManagerConfig) {
    let Some(path) = config_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let json = encode_stage_config_json(cfg);
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

impl StageManagerHandle {
    /// Notifies Stage Manager immediately after an in-process NanoDock application window finishes
    /// registering via `shell_win32::register_own_app_window`, eliminating the creation race where
    /// Win32 emits `EVENT_OBJECT_SHOW` before Rune's `.on_window` callback registers the HWND or
    /// before `SetForegroundWindow` transfers focus from the previous active window (which would
    /// otherwise misclassify the newly opened own app window as background and cloak it into the
    /// Stage Manager sidebar).
    pub fn notify_own_app_window_shown(&self, hwnd: isize) {
        if hwnd == 0 || !self.is_enabled() {
            return;
        }
        self.post_if_active(BusEvent::WinForeground(hwnd));
    }

    /// Notifies Stage Manager immediately when an in-process NanoDock application window closes.
    pub fn notify_own_app_window_closed(&self, hwnd: isize) {
        if hwnd == 0 || !self.is_enabled() {
            return;
        }
        self.post_if_active(BusEvent::WinDestroy(hwnd));
    }

    /// Returns `true` wait-free when Stage Manager is enabled and actively manages `hwnd`.
    #[inline]
    pub fn is_enabled_and_manages(&self, hwnd: isize) -> bool {
        self.config.load().enabled && self.managed_hwnds.load().contains(&hwnd)
    }

    #[inline]
    pub fn tracked_hwnd_location(&self, hwnd: isize) -> Option<(String, String)> {
        self.hwnd_to_monitor.load().get(&hwnd).cloned()
    }

    #[inline]
    pub fn is_app_in_active_stage(&self, monitor: &str, app_key: &str) -> bool {
        self.active_app_keys
            .load()
            .contains(&(monitor.to_string(), app_key.to_string()))
    }

    pub fn is_app_in_background_sidebar(&self, monitor: &str, app_key: &str) -> bool {
        self.sidebar_app_keys
            .load()
            .contains(&(monitor.to_string(), app_key.to_string()))
    }

    pub fn set_shell_anchors(&self, menubar: isize, dock: isize, popover: isize) {
        self.set_shell_overlay_anchors(vec![menubar, dock, popover], popover);
    }

    pub fn set_shell_overlay_anchors(&self, anchors: Vec<isize>, popover_hwnd: isize) {
        self.popover_hwnd.store(popover_hwnd, Ordering::Release);
        let mut dedup = Vec::with_capacity(anchors.len());
        for h in anchors {
            if h != 0 && !dedup.contains(&h) {
                dedup.push(h);
            }
        }
        self.shell_anchors.store(Arc::new(dedup));
    }

    pub fn set_reduce_motion_override(&self, enabled: bool) {
        self.reduce_motion_override.store(enabled, Ordering::Release);
        if let Some(bus) = self.active_bus.load().as_ref() {
            bus.set_reduce_motion_override(enabled);
            bus.post(BusEvent::ThemeOrMotionChanged);
        }
    }

    pub fn notify_theme_changed(&self) {
        self.post_if_active(BusEvent::ThemeOrMotionChanged);
    }

    pub fn set_desktop_widgets_hwnd(&self, hwnd: isize) {
        self.desktop_widgets_hwnd.store(hwnd, Ordering::Release);
    }

    pub fn set_desktop_widgets_hwnds(&self, hwnds: Vec<isize>) {
        let primary = hwnds.first().copied().unwrap_or(0);
        self.desktop_widgets_hwnd.store(primary, Ordering::Release);
        self.desktop_widgets_hwnds.store(Arc::new(hwnds));
    }

    /// Asynchronously asks desktop widgets to verify Z-order after wallpaper clicks or Stage Manager reveal-desktop.
    pub fn notify_desktop_revealed(&self) {
        if let Some(bridge) = &self.bridge {
            bridge.on_desktop_revealed();
        }
        let hwnds = self.desktop_widgets_hwnds.load();
        if !hwnds.is_empty() {
            for &hwnd in hwnds.iter() {
                if hwnd != 0 {
                    let _ = shell_compositor::post_desktop_widgets_zorder_sync(hwnd);
                }
            }
            return;
        }
        let hwnd = self.desktop_widgets_hwnd.load(Ordering::Acquire);
        if hwnd != 0 {
            let _ = shell_compositor::post_desktop_widgets_zorder_sync(hwnd);
        }
    }

    pub fn set_overlay_yield_state(
        &self,
        screenshot_yielded: bool,
        non_topmost_target_hwnd: Option<isize>,
        fullscreen_monitor_rects: Vec<(i32, i32, i32, i32)>,
    ) {
        self.overlay_yield.store(Arc::new(OverlayYieldSnapshot {
            screenshot_yielded,
            non_topmost_target_hwnd,
            fullscreen_monitor_rects: fullscreen_monitor_rects.clone(),
        }));
        if let Some(bus) = self.active_bus.load().as_ref() {
            bus.set_screenshot_yielded(screenshot_yielded);
            bus.post(BusEvent::OverlayYieldChanged {
                screenshot_yielded,
                non_topmost_target_hwnd,
                fullscreen_monitor_rects,
            });
        }
    }

    /// Updates screenshot-yield state and optional non-topmost target HWND while preserving any
    /// previously published `fullscreen_monitor_rects`.
    pub fn set_screenshot_yield_state(
        &self,
        yielded: bool,
        non_topmost_target_hwnd: Option<isize>,
    ) {
        let mut preserved_rects = Vec::new();
        self.overlay_yield.rcu(|current| {
            preserved_rects = current.fullscreen_monitor_rects.clone();
            Arc::new(OverlayYieldSnapshot {
                screenshot_yielded: yielded,
                non_topmost_target_hwnd,
                fullscreen_monitor_rects: current.fullscreen_monitor_rects.clone(),
            })
        });
        if let Some(bus) = self.active_bus.load().as_ref() {
            bus.set_screenshot_yielded(yielded);
            bus.post(BusEvent::OverlayYieldChanged {
                screenshot_yielded: yielded,
                non_topmost_target_hwnd,
                fullscreen_monitor_rects: preserved_rects,
            });
        }
    }

    /// Records visible shell overlay HWNDs (MenuBars, Dock, Popover) whose own pointer handlers
    /// and `OutsideClickDismissGuard` manage popover toggling/switching, so `ExternalPointerDown`
    /// never races ahead of them and causes a close-then-reopen flash.
    pub fn set_popover_dismiss_exempt_hwnds(&self, hwnds: Vec<isize>) {
        let mut dedup = Vec::with_capacity(hwnds.len());
        for h in hwnds {
            if h != 0 && !dedup.contains(&h) {
                dedup.push(h);
            }
        }
        self.popover_exempt_hwnds.store(Arc::new(dedup));
    }

    #[inline]
    pub(super) fn popover_exempt_hwnds(&self) -> Arc<Vec<isize>> {
        self.popover_exempt_hwnds.load_full()
    }

    /// Synchronously marks `hwnd` as joining the current active desktop stage and posts
    /// [`BusEvent::OwnAppJoinActiveStage`] to `T4`.
    ///
    /// Recording the intent before posting eliminates any ordering race where Win32's
    /// `EVENT_OBJECT_SHOW` or `EVENT_SYSTEM_FOREGROUND` reaches `T4` ahead of the bus event.
    pub fn notify_own_app_join_active_stage(&self, hwnd: isize) {
        if hwnd == 0 || !self.is_enabled() {
            return;
        }
        let now = Instant::now();
        if let Ok(mut pending) = self.pending_join_active_stage.lock() {
            pending.retain(|_, dl| *dl > now);
            pending.insert(hwnd, now + JOIN_ACTIVE_STAGE_TTL);
        }
        self.post_if_active(BusEvent::OwnAppJoinActiveStage(hwnd));
    }

    /// Looks up `(monitor, app_key)` in the published background sidebar set by case-insensitive
    /// candidate key (used when `WindowTracker` drops a DWM-cloaked window from `entry.windows`).
    pub fn find_background_sidebar_entry_by_keys(
        &self,
        candidates: &[String],
    ) -> Option<(String, String)> {
        let guard = self.sidebar_app_keys.load();
        for cand in candidates {
            let trimmed = cand.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((mon, key)) = guard
                .iter()
                .find(|(_, k)| k.eq_ignore_ascii_case(trimmed))
            {
                return Some((mon.clone(), key.clone()));
            }
        }
        None
    }

    /// Returns `true` when `hwnd` currently has an unexpired join-active-stage reservation.
    pub(super) fn is_pending_join_active_stage(&self, hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        let now = Instant::now();
        self.pending_join_active_stage
            .lock()
            .ok()
            .is_some_and(|mut pending| {
                pending.retain(|_, dl| *dl > now);
                pending.contains_key(&hwnd)
            })
    }

    /// Notifies `T4` that an active/foreground window changed geometry or maximized/fullscreen
    /// state (e.g. clicking Maximize, `Win+Up`, or `F11`) so sidebar occlusion updates promptly.
    pub fn notify_active_window_geometry_changed(&self) {
        if self.is_enabled() {
            self.post_if_active(BusEvent::ActiveWindowGeometryChanged);
        }
    }

    /// Consumes an unexpired join-active-stage reservation for `hwnd`.
    pub(super) fn take_pending_join_active_stage(&self, hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        let now = Instant::now();
        self.pending_join_active_stage
            .lock()
            .ok()
            .is_some_and(|mut pending| {
                pending.retain(|_, dl| *dl > now);
                pending.remove(&hwnd).is_some()
            })
    }

    /// Unified minimize arbitration predicate for Wave 2 callers (MenuBar `"win:minimize"`,
    /// `GenieMinimizeHook`, Dock actions).
    ///
    /// Returns `true` whenever Stage Manager is enabled and either:
    /// - `hwnd` is already present in the published `managed_hwnds` snapshot (including
    ///   `owned_popups`), OR
    /// - `hwnd` is a normal Stage-Manager-eligible top-level app window that `T4` has not yet
    ///   finished publishing into `managed_hwnds` (eliminating dual-flight races on slow iGPUs).
    pub fn is_enabled_and_should_handle_minimize(&self, hwnd: isize) -> bool {
        if hwnd == 0 || !self.is_enabled() {
            return false;
        }
        let managed = self.managed_hwnds.load();
        if managed.contains(&hwnd) {
            return true;
        }
        let mut own_set: HashSet<isize> = self
            .own_hwnds
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        for &h in self.shell_anchors.load().iter() {
            if h != 0 {
                own_set.insert(h);
            }
        }
        for &h in self.popover_exempt_hwnds.load().iter() {
            if h != 0 {
                own_set.insert(h);
            }
        }
        for &h in self.desktop_widgets_hwnds.load().iter() {
            if h != 0 {
                own_set.insert(h);
            }
        }
        let pop = self.popover_hwnd();
        if pop != 0 {
            own_set.insert(pop);
        }
        is_hwnd_eligible_for_stage_minimize(HWND(hwnd as *mut c_void), &own_set, &managed)
    }

    /// Returns `true` when Stage Manager is enabled and `hwnd` is either managed by Stage Manager
    /// (sidebar, active stage, or `owned_popups`) or cloaked via `MinimizedFallback`, so the Dock
    /// minimized-tile strip suppresses duplicate tiles.
    pub fn is_enabled_and_hides_from_dock_minimized(&self, hwnd: isize) -> bool {
        if hwnd == 0 || !self.is_enabled() {
            return false;
        }
        self.managed_hwnds.load().contains(&hwnd)
            || self.minimized_fallback_hwnds.load().contains(&hwnd)
    }

    /// Routes an explicit minimize/stash request (e.g. MenuBar `"win:minimize"`) to `T4` when
    /// Stage Manager is enabled and owns `hwnd`, triggering Stage Manager's flight-and-cloak path
    /// instead of Dock Genie. Returns `true` if Stage Manager accepted the request.
    pub fn request_minimize_window(&self, hwnd: isize) -> bool {
        if !self.is_enabled_and_should_handle_minimize(hwnd) {
            return false;
        }
        self.post_if_active(BusEvent::RequestMinimizeWindow(hwnd));
        true
    }
}

/// Computes a safe animation step `dt` after draining the current `BusEvent` batch.
///
/// When transitioning from idle (`!was_animating`) into a newly launched animation
/// (`animating_now`), returns `0.001` so takeoff never jumps across an idle sleep interval.
#[inline]
pub(super) fn compute_animation_dt(
    was_animating: bool,
    animating_now: bool,
    now: Instant,
    last_tick: Instant,
) -> f32 {
    if was_animating && animating_now {
        now.saturating_duration_since(last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.050)
    } else {
        0.001
    }
}

/// Computes remaining `MsgWaitForMultipleObjectsEx` timeout (in ms) to pace active animations
/// against the display refresh interval without spinning or flooding iGPU command queues.
#[inline]
pub(super) fn remaining_frame_wait_ms(
    last_present: Instant,
    frame_interval: Duration,
    now: Instant,
) -> u32 {
    let target = last_present + frame_interval;
    match target.checked_duration_since(now) {
        Some(rem) => (rem.as_millis() as u32).clamp(1, 17),
        None => 0,
    }
}

/// Computes the idle `MsgWaitForMultipleObjectsEx` timeout across wake collapse, delayed flight
/// swapchain shrinking (`8 s`), WGC drag-resume, deferred rebuild, and liveness sweeps.
pub(super) fn compute_idle_wait_timeout_ms(st: &OrchestratorState, now_wait: Instant) -> u32 {
    let mut next_ms = super::service_sidebar_input::next_wake_wait_ms(st, now_wait);
    if let Some(shrink_ms) = st
        .overlays
        .next_flight_shrink_wait_ms(now_wait, st.handle.is_low_cost_igpu())
    {
        next_ms = Some(next_ms.map_or(shrink_ms, |w| w.min(shrink_ms)));
    }
    if let Some(resume_dl) = st.wgc_resume_after {
        let wgc_ms = resume_dl
            .saturating_duration_since(now_wait)
            .as_millis()
            .clamp(8, 250) as u32;
        next_ms = Some(next_ms.map_or(wgc_ms, |w| w.min(wgc_ms)));
    }
    if let Some(rebuild_ms) = next_deferred_rebuild_wait_ms(st, now_wait) {
        next_ms = Some(next_ms.map_or(rebuild_ms, |w| w.min(rebuild_ms)));
    }
    if let Some(ext_dl) = st
        .pending_external_restore_verify
        .values()
        .map(|&(dl, _)| dl)
        .min()
    {
        let ext_ms = ext_dl
            .saturating_duration_since(now_wait)
            .as_millis()
            .clamp(8, 250) as u32;
        next_ms = Some(next_ms.map_or(ext_ms, |w| w.min(ext_ms)));
    }
    if st.engine.config.enabled
        && (!st.engine.windows.is_empty() || needs_periodic_fullscreen_sweep(st))
    {
        let sweep_due = st.last_liveness_sweep_at + Duration::from_millis(1000);
        let sweep_ms = sweep_due
            .saturating_duration_since(now_wait)
            .as_millis()
            .clamp(8, 1000) as u32;
        next_ms = Some(next_ms.map_or(sweep_ms, |w| w.min(sweep_ms)));
    }
    next_ms.unwrap_or(INFINITE)
}

/// Arms post-activation verification for any externally activated iconic windows whose Win32
/// restore command was deferred to avoid racing Windows `Alt+Tab`'s own queued `SC_RESTORE`.
pub(super) fn schedule_deferred_external_restores(
    st: &mut OrchestratorState,
    deferred: Vec<DeferredExternalRestore>,
) {
    if deferred.is_empty() {
        return;
    }
    let dl = Instant::now() + EXTERNAL_RESTORE_VERIFY_DELAY;
    for item in deferred {
        st.pending_external_restore_verify
            .insert(item.hwnd, (dl, item.was_maximized));
    }
}

/// Completes deferred external-activation checks: if the OS (`Alt+Tab`) already restored the
/// window (`!IsIconic`), clears cleanly with zero duplicate restore commands; only if the window
/// is still `active_stage` AND still `IsIconic` after the settle window does it issue a fallback.
pub(super) fn process_pending_external_restore_verifies(st: &mut OrchestratorState, now: Instant) {
    if st.pending_external_restore_verify.is_empty() {
        return;
    }
    let mut ready = Vec::new();
    let mut done_or_stale = Vec::new();
    for (&hwnd, &(dl, was_maximized)) in &st.pending_external_restore_verify {
        let h = HWND(hwnd as *mut c_void);
        let still_valid_active = st.engine.config.enabled
            && st.engine.is_hwnd_in_active_stage(hwnd)
            && !st.cloaks.contains(hwnd)
            && unsafe { IsWindow(Some(h)).as_bool() };
        if !still_valid_active || !unsafe { IsIconic(h).as_bool() } {
            done_or_stale.push(hwnd);
        } else if now >= dl {
            ready.push((hwnd, was_maximized));
        }
    }
    for hwnd in done_or_stale {
        st.pending_external_restore_verify.remove(&hwnd);
    }
    for (hwnd, was_maximized) in ready {
        st.pending_external_restore_verify.remove(&hwnd);
        restore_deferred_external_iconic_hwnd(hwnd, was_maximized);
        st.wgc.unfreeze_thumbnail(hwnd);
        if let Some(mon) = st.engine.windows.get(&hwnd).map(|r| r.monitor_device.clone()) {
            st.mark_monitor_dirty(&mon);
        }
    }
}

/// Drains deferred external-restore checks and Frame-0 fallback cloaks (`16 ms`) on `T4`.
pub(super) fn drain_pending_cloaks_after_frame0(st: &mut OrchestratorState, now: Instant) {
    process_pending_external_restore_verifies(st, now);
    if st.pending_cloak_after_frame0.is_empty() {
        return;
    }
    let mut keep = Vec::new();
    let items = std::mem::take(&mut st.pending_cloak_after_frame0);
    for (mon, hwnds, armed_at) in items {
        if now.saturating_duration_since(armed_at) >= FRAME0_CLOAK_DELAY {
            for h in hwnds {
                if !st.engine.is_hwnd_in_active_stage(h) {
                    let _ = cloak_and_freeze_if_minimized(st, h);
                }
            }
            st.mark_monitor_dirty(&mon);
        } else {
            keep.push((mon, hwnds, armed_at));
        }
    }
    st.pending_cloak_after_frame0 = keep;
}

/// Cleanly restores all cloaked windows, releases persistent `MinAnimate` suppression, and tears
/// down overlays/WGC streams when the `T4` orchestrator thread exits.
pub(super) fn teardown_orchestrator(st: &mut OrchestratorState) {
    st.drag_visuals.external = None;
    st.last_drag_sample_at = None;
    st.wgc_resume_after = None;
    st.pending_post_drag_wgc_hwnd = None;
    st.post_drag_cloak_grace.clear();
    st.pending_cloak_after_frame0.clear();
    st.pending_external_restore_verify.clear();
    shell_compositor::set_shell_overlay_topmost_drag_paused(false);
    st.bus.set_stage_enabled(false);
    st.bus.set_wgc_drag_paused(false);
    st.bus.set_screenshot_yielded(false);
    let eff = st.engine.disable_all();
    apply_effects(st, eff);
    let lingering = st.cloaks.cloaked_hwnds();
    if !lingering.is_empty() {
        reveal_incoming_group_atomically(&lingering, None, &mut st.cloaks, st.wal.as_ref());
    }
    st.min_animate.release();
    st.handle.publish_stage_animating(false);
    st.proc_watch.clear_all();
    if st.overlays.hide_all(&st.gpu) {
        st.gpu.commit_dcomp();
    }
    st.thumb_backfill.clear();
    st.wgc.close_all();
}

/// Handles an explicit minimize/stash request routed from shell UI (e.g. MenuBar `"win:minimize"`
/// via [`StageManagerHandle::request_minimize_window`]). Admits freshly-opened untracked windows
/// on demand and routes them through Stage Manager's flight-and-cloak path instead of Dock Genie.
pub(super) fn handle_request_minimize_window(
    st: &mut OrchestratorState,
    hwnd: isize,
    now_ms: u64,
) {
    if !st.engine.config.enabled || hwnd == 0 {
        return;
    }
    let target_hwnd = st
        .engine
        .windows
        .iter()
        .find_map(|(&owner, rec)| rec.owned_popups.contains(&hwnd).then_some(owner))
        .unwrap_or(hwnd);
    if !st.engine.is_tracked(target_hwnd) {
        handle_win_show_with_focus(st, target_hwnd, true);
    }
    if st.cloaks.contains(target_hwnd) {
        st.wgc.freeze_thumbnail(target_hwnd);
        return;
    }
    if !unsafe { IsIconic(HWND(target_hwnd as *mut c_void)).as_bool() } {
        let rc = query_extended_or_window_rect(HWND(target_hwnd as *mut c_void));
        if rc.left > -16_000 && rc.top > -16_000 && rc.right > rc.left && rc.bottom > rc.top {
            st.saved_desk_rect_px
                .insert(target_hwnd, (rc.left, rc.top, rc.right, rc.bottom));
        }
        let _ = st.wgc.capture_fresh_before_cloak(&st.gpu, target_hwnd);
    }
    let mut eff = st.engine.on_minimize_started(target_hwnd, now_ms);
    if eff.is_empty()
        && st.engine.is_hwnd_in_active_stage(target_hwnd)
        && let Some(rec) = st.engine.windows.get(&target_hwnd).cloned()
    {
        // Explicit user minimize right after a flight landing may hit `self_mutations`: fall
        // back to stashing the active app when it is the sole window of that app in the stage.
        let same_app_count = st
            .engine
            .workspaces
            .get(&rec.monitor_device)
            .and_then(|ws| ws.active_stage.and_then(|aid| ws.groups.get(&aid)))
            .map_or(0, |g| {
                g.windows
                    .iter()
                    .filter(|h| {
                        st.engine
                            .windows
                            .get(h)
                            .is_some_and(|r| r.app_key == rec.app_key)
                    })
                    .count()
            });
        if same_app_count <= 1 {
            eff = st
                .engine
                .eject_or_stash_active_app(&rec.monitor_device, &rec.app_key, now_ms);
        }
    }
    if !eff.is_empty() {
        st.wgc.freeze_thumbnail(target_hwnd);
        apply_effects(st, eff);
        st.mark_all_monitors_dirty();
    }
}

/// Self-heals `T4` graphics state after D3D11 Device Lost (e.g. iGPU TDR or sleep/wake reset)
/// by dropping stale WGC sessions/overlays, recreating [`StageGpuShared`] and the icon array,
/// rebuilding every monitor's sidebar and flight windows, and ensuring active-stage windows are
/// never left stranded behind a cancelled flight.
pub(super) fn recover_from_device_lost(st: &mut OrchestratorState) -> bool {
    let now = Instant::now();
    if st
        .last_device_recovery_at
        .is_some_and(|t| now.saturating_duration_since(t) < DEVICE_RECOVERY_COOLDOWN)
    {
        return false;
    }
    st.last_device_recovery_at = Some(now);

    st.wgc.close_all();
    st.flights.flights.clear();
    st.handle.publish_stage_animating(false);
    st.drag_visuals.clear_gpu_caches();
    st.overlays.clear_all();
    let _ = crate::preview::notify_preview_device_lost();
    if let Some(bridge) = &st.handle.bridge {
        bridge.on_device_lost();
    }

    // Ensure no currently active-stage window stays cloaked if a flight was interrupted by TDR.
    let active_cloaked: Vec<isize> = st
        .cloaks
        .cloaked_hwnds()
        .into_iter()
        .filter(|&h| st.engine.is_hwnd_in_active_stage(h))
        .collect();
    if !active_cloaked.is_empty() {
        reveal_incoming_group_atomically(&active_cloaked, None, &mut st.cloaks, st.wal.as_ref());
    }

    let Ok(new_gpu) = StageGpuShared::new_with_bridge(st.handle.bridge.as_deref()) else {
        return false;
    };
    if st.icons.rebuild_for_device(&new_gpu).is_err() {
        return false;
    }
    st.gpu = new_gpu;
    rebuild_topology_and_hosts(st);
    if st.screenshot_yielded {
        st.overlays
            .demote_all_below_screenshot(st.screenshot_non_topmost_target);
    }
    st.mark_all_monitors_dirty();
    true
}

/// Pure rectangle containment helper (`left <= x <= right && top <= y <= bottom`) for tests and
/// live Win32 hit-testing.
#[inline]
pub(super) fn point_in_any_rect_px(rects: &[(i32, i32, i32, i32)], pt: (i32, i32)) -> bool {
    rects
        .iter()
        .any(|&(l, t, r, b)| pt.0 >= l && pt.0 <= r && pt.1 >= t && pt.1 <= b)
}

fn point_in_visible_window_rect(hwnd: isize, pt: (i32, i32)) -> bool {
    if hwnd == 0 {
        return false;
    }
    let h = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(h)).as_bool() } || !unsafe { IsWindowVisible(h).as_bool() } {
        return false;
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(h, &mut rc) }.is_err() {
        return false;
    }
    point_in_any_rect_px(&[(rc.left, rc.top, rc.right, rc.bottom)], pt)
}

/// Returns `true` when `pt` falls inside the live Popover or any registered shell trigger bar
/// (primary/secondary MenuBar, Dock) that handles its own popover click/toggle logic.
pub(super) fn point_in_popover_or_exempt_window(st: &OrchestratorState, pt: (i32, i32)) -> bool {
    if point_in_visible_window_rect(st.handle.popover_hwnd(), pt) {
        return true;
    }
    let exempt = st.handle.popover_exempt_hwnds();
    exempt
        .iter()
        .any(|&h| point_in_visible_window_rect(h, pt))
}

/// Admits or pulls `hwnd` directly into the monitor's current `active_stage` alongside existing
/// desktop windows (e.g. third-party app A + NanoFiles), without cloaking `hwnd` or evicting A.
pub(super) fn handle_own_app_join_active_stage(st: &mut OrchestratorState, hwnd: isize) {
    if !st.engine.config.enabled || st.screenshot_yielded || hwnd == 0 {
        return;
    }
    let own = snapshot_own_hwnds(st);
    let cloaked_set: std::collections::HashSet<isize> =
        st.cloaks.cloaked_hwnds().into_iter().collect();
    // Only consume the pending join reservation once the window is live & visible enough to probe;
    // if Rune's `attach_hwnd` fired just before `handle.show()`, keep the reservation armed so the
    // follow-up `WinShow` / `WinForeground` completes the join cleanly.
    if let SingleProbe::Record(rec) =
        probe_single_window(HWND(hwnd as *mut c_void), &own, &cloaked_set)
    {
        let _ = st.handle.take_pending_join_active_stage(hwnd);
        let mon = rec.monitor_device.clone();
        register_record_bookkeeping(st, &rec);
        let eff = st.engine.upsert_window_joining_active_stage(rec);
        apply_effects(st, eff);
        st.mark_monitor_dirty(&mon);
    }
}

#[cfg(test)]
mod interop_timing_tests {
    use super::*;

    #[test]
    fn compute_animation_dt_avoids_idle_takeoff_jump() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(500);
        // Idle -> animating takeoff must clamp to 1 ms instead of jumping across idle sleep.
        assert!((compute_animation_dt(false, true, t1, t0) - 0.001).abs() < 1e-6);
        // Steady animation uses real frame delta clamped to 50 ms ceiling.
        let t2 = t0 + Duration::from_millis(16);
        assert!((compute_animation_dt(true, true, t2, t0) - 0.016).abs() < 0.001);
        assert!((compute_animation_dt(true, true, t1, t0) - 0.050).abs() < 1e-6);
        assert!((compute_animation_dt(true, false, t2, t0) - 0.001).abs() < 1e-6);
    }

    #[test]
    fn remaining_frame_wait_ms_tracks_refresh_budget() {
        let t0 = Instant::now();
        let interval = Duration::from_millis(16);
        assert_eq!(remaining_frame_wait_ms(t0, interval, t0 + Duration::from_millis(6)), 10);
        assert_eq!(remaining_frame_wait_ms(t0, interval, t0 + Duration::from_millis(20)), 0);
    }
}
