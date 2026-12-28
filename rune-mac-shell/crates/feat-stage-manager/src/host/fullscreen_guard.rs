//! Fullscreen game suspension, `T4`-local foreground fullscreen monitor detection, and
//! post-fullscreen debounced topology rebuild guard for Stage Manager.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::filter::query_live_fullscreen_monitor_devices;
use super::overlay_wnd::{YieldExitZOrderInput, resolve_overlay_yield_zorder_transition};
use super::service::{
    OrchestratorState, rebuild_topology_and_hosts, snapshot_own_hwnds, sync_all_windows_initial,
};
use super::service_events::{apply_effects, prune_dead_windows};
use super::topology::MonitorStageTopology;

const POST_FULLSCREEN_TOPOLOGY_SETTLE_MS: u64 = 400;

/// Tracks live `T4`-local fullscreen monitor devices and deferred post-fullscreen topology rebuilds.
#[derive(Default)]
pub(super) struct FullscreenGuardState {
    pub(super) live_fullscreen_devices: HashSet<String>,
    pub(super) deferred_topology_rebuild_after_fs: bool,
    pub(super) deferred_topology_rebuild_at: Option<Instant>,
}

/// Returns `true` when monitor `m` is currently hosting an exclusive D3D or fullscreen game
/// (requires full sidebar hide and WGC suspension with zero hover wake).
#[inline]
pub(super) fn is_monitor_game_fullscreen(
    st: &OrchestratorState,
    m: &MonitorStageTopology,
) -> bool {
    st.fs_guard.live_fullscreen_devices.contains(&m.device)
}

/// Returns `true` when monitor `m` is currently hosting any fullscreen app or game, matching by:
/// 1) `T4`'s own live foreground / `QUNS_RUNNING_D3D_FULL_SCREEN` device-name check (immune to
///    main-UI-thread stalls and transient exclusive-fullscreen resolution switches), OR
/// 2) Exact physical rect OR same-origin physical rect pushed by `autohide_poller`.
#[inline]
pub(super) fn is_monitor_fullscreen(st: &OrchestratorState, m: &MonitorStageTopology) -> bool {
    if is_monitor_game_fullscreen(st, m) {
        return true;
    }
    st.fullscreen_monitor_rects.iter().any(|&r| {
        r == m.monitor_rect_phys
            || (r.0 == m.monitor_rect_phys.0 && r.1 == m.monitor_rect_phys.1)
    })
}

/// Returns `true` when any display currently hosts a fullscreen app or game.
#[inline]
pub(super) fn any_monitor_fullscreen(st: &OrchestratorState) -> bool {
    !st.fs_guard.live_fullscreen_devices.is_empty()
        || !st.fullscreen_monitor_rects.is_empty()
        || st.topo.iter().any(|m| is_monitor_fullscreen(st, m))
}

#[inline]
pub(super) fn needs_periodic_fullscreen_sweep(st: &OrchestratorState) -> bool {
    !st.fs_guard.live_fullscreen_devices.is_empty()
        || st.fs_guard.deferred_topology_rebuild_after_fs
}

#[inline]
pub(super) fn next_deferred_rebuild_wait_ms(
    st: &OrchestratorState,
    now_wait: Instant,
) -> Option<u32> {
    st.fs_guard.deferred_topology_rebuild_at.map(|dl| {
        dl.saturating_duration_since(now_wait)
            .as_millis()
            .clamp(8, 450) as u32
    })
}

/// Refreshes `T4`'s local foreground fullscreen monitor set and arms/cancels any deferred
/// post-fullscreen topology rebuild cleanly.
pub(super) fn refresh_live_fullscreen_state(st: &mut OrchestratorState, now: Instant) {
    let own = snapshot_own_hwnds(st);
    let next = query_live_fullscreen_monitor_devices(&own);
    if next != st.fs_guard.live_fullscreen_devices {
        st.fs_guard.live_fullscreen_devices = next;
        st.mark_all_monitors_dirty();
    }
    if any_monitor_fullscreen(st) {
        st.fs_guard.deferred_topology_rebuild_at = None;
    } else if st.fs_guard.deferred_topology_rebuild_after_fs
        && st.fs_guard.deferred_topology_rebuild_at.is_none()
    {
        st.fs_guard.deferred_topology_rebuild_at =
            Some(now + Duration::from_millis(POST_FULLSCREEN_TOPOLOGY_SETTLE_MS));
    }
}

/// Handles `BusEvent::DisplayTopologyChanged`: freezes topology rebuilds while a fullscreen game
/// owns a monitor (temporary resolution switch) and rebuilds normally once back on desktop.
pub(super) fn handle_display_topology_changed(st: &mut OrchestratorState) {
    st.is_rdp = super::topology::detect_rdp_or_remote_session();
    refresh_live_fullscreen_state(st, Instant::now());
    if any_monitor_fullscreen(st) {
        st.fs_guard.deferred_topology_rebuild_after_fs = true;
        st.fs_guard.deferred_topology_rebuild_at = None;
        st.mark_all_monitors_dirty();
        return;
    }
    st.fs_guard.deferred_topology_rebuild_after_fs = false;
    st.fs_guard.deferred_topology_rebuild_at = None;
    rebuild_topology_and_hosts(st);
    if st.engine.config.enabled {
        sync_all_windows_initial(st);
        let eff = st.engine.enable_all();
        apply_effects(st, eff);
    }
    st.mark_all_monitors_dirty();
}

/// Periodic `T4` maintenance tick: refreshes live fullscreen state, prunes dead windows once per
/// second, and executes any due post-fullscreen topology rebuild once display mode settles.
pub(super) fn tick_liveness_and_fullscreen(
    st: &mut OrchestratorState,
    now: Instant,
    in_move_size_now: bool,
) {
    if st.engine.config.enabled
        && !in_move_size_now
        && now.saturating_duration_since(st.last_liveness_sweep_at) >= Duration::from_millis(1000)
    {
        refresh_live_fullscreen_state(st, now);
        if !st.engine.windows.is_empty() {
            prune_dead_windows(st);
        } else {
            st.last_liveness_sweep_at = now;
        }
        if !st.screenshot_yielded {
            let decision = resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
                was_yielded: false,
                next_yielded: false,
                global_yielded: shell_compositor::is_shell_overlay_screenshot_yielded(),
                pending_restore: st.overlays.pending_zorder_restore_after_yield,
                any_visible_sidebar_missing_topmost: st
                    .overlays
                    .any_visible_sidebar_missing_topmost(),
            });
            st.overlays.pending_zorder_restore_after_yield = decision.next_pending_restore;
            if decision.should_restore_now {
                let anchors = st.handle.shell_anchors();
                st.overlays.restore_all_zorder_below_shell(&anchors);
                st.mark_all_monitors_dirty();
            }
        }
        let topo_snap = st.topo.clone();
        for m in &topo_snap {
            let expanded = st
                .overlays
                .sidebars
                .get(&m.device)
                .is_some_and(|s| s.is_visible_expanded());
            let wake_open = st.wake_expanded.get(&m.device).copied().unwrap_or(false)
                || st.hovered_slot.get(&m.device).copied().flatten().is_some();
            if expanded
                && !wake_open
                && (is_monitor_fullscreen(st, m)
                    || super::service_render::is_monitor_sidebar_occluded_live(st, m))
            {
                st.mark_monitor_dirty(&m.device);
            }
        }
    }
    if !st.fs_guard.deferred_topology_rebuild_after_fs {
        return;
    }
    let Some(dl) = st.fs_guard.deferred_topology_rebuild_at else {
        return;
    };
    if now < dl {
        return;
    }
    refresh_live_fullscreen_state(st, now);
    if any_monitor_fullscreen(st) {
        return;
    }
    handle_display_topology_changed(st);
}

/// Pure policy deciding whether Stage Manager should hold a persistent `MinAnimateSuppressor`
/// while managing desktop windows (`enabled && !reduce_motion`).
#[inline]
pub const fn should_hold_stage_min_animate_guard(enabled: bool, reduce_motion: bool) -> bool {
    enabled && !reduce_motion
}

/// Lifecycle holder for Stage Manager's persistent `MinAnimate` suppression guard.
///
/// Generic over guard type `G` (defaulting to [`shell_win32::MinAnimateSuppressor`] in production)
/// so unit tests can verify enable / disable / `reduce_motion` transitions against a mock
/// `MinAnimateState` without touching OS `SPI_SETANIMATION` state.
pub(super) struct StageMinAnimateHolder<G = shell_win32::MinAnimateSuppressor> {
    guard: Option<G>,
}

impl<G> Default for StageMinAnimateHolder<G> {
    fn default() -> Self {
        Self { guard: None }
    }
}

impl<G> StageMinAnimateHolder<G> {
    #[inline]
    #[cfg(test)]
    pub(super) fn is_active(&self) -> bool {
        self.guard.is_some()
    }

    /// Reconciles the held guard with `(enabled, reduce_motion)`, invoking `acquire` only on
    /// `false -> true` transitions and dropping the guard on `true -> false` transitions.
    /// Returns `true` when the held state actually changed.
    pub(super) fn sync_with(
        &mut self,
        enabled: bool,
        reduce_motion: bool,
        acquire: impl FnOnce() -> G,
    ) -> bool {
        let want = should_hold_stage_min_animate_guard(enabled, reduce_motion);
        match (want, self.guard.is_some()) {
            (true, false) => {
                self.guard = Some(acquire());
                true
            }
            (false, true) => {
                self.guard = None;
                true
            }
            _ => false,
        }
    }

    #[inline]
    pub(super) fn release(&mut self) {
        self.guard = None;
    }
}

impl StageMinAnimateHolder<shell_win32::MinAnimateSuppressor> {
    #[inline]
    pub(super) fn sync(&mut self, enabled: bool, reduce_motion: bool) -> bool {
        self.sync_with(enabled, reduce_motion, shell_win32::MinAnimateSuppressor::acquire)
    }
}

