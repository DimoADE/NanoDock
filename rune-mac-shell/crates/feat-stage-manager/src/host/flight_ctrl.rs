//! Interruptible 3D flight transition controller ([`ActiveFlightController`]) split from [`super::cloak`].

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::{Duration, Instant};

use crate::ui::{
    GroupPose3D, Rect2D, SidebarEdge, Spring1D, StageBadgeInput, StageBadgeLayout,
    StageCardInput, StageCardLayout, StageManagerEngine, StageSpringPreset, WindowFlightEndpoints,
    WindowFlightSample, compute_group_badges_layout_with_card, compute_group_cards_layout,
    compute_group_pose, evaluate_flight_frame_with_arc_amp,
};
use shell_win32::MinAnimateSuppressor;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsZoomed, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
};

use super::bus::rect_phys_to_dip;
use super::cloak::{
    FlightHandoffPolicy, force_activate_stage_leader, reveal_incoming_group_atomically,
    should_apply_landing_workarea_clamp,
};
use super::service::{OrchestratorState, now_epoch_ms};
use super::filter::{compensate_dwm_frame_for_set_window_pos, query_extended_or_window_rect};
use super::service_events::cloak_and_freeze_if_minimized;
use super::topology::clamp_window_rect_to_monitor_work_area;
use super::wgc_capture::WgcCapturePool;

/// Per-card custom sidebar pose/layout/badge override aligning 3D flight endpoints 1:1 with
/// `solve_stage_fan_group` (eliminating start/end frame snap jumps across collapsed & fanned modes).
#[derive(Clone, Debug)]
pub(super) struct CustomCardFlightSpec {
    pub(super) pose: GroupPose3D,
    pub(super) card: StageCardLayout,
    pub(super) badges: Vec<StageBadgeLayout>,
}

/// Maximum hold window after flight arrival for non-prewarmable or minimized (`IsIconic`) windows
/// before releasing the 1:1 landed flight cover if async `SC_RESTORE` / WGC paint has not yet
/// completed. Incoming windows stay minimized until landing (`tc == 1.0`) and restore underneath
/// the opaque 1:1 landed cover; cover releases immediately on the first fresh post-restore WGC
/// frame (strictly after `!IsIconic`) or at this safety ceiling (relaxed to `650 ms` for iGPUs).
pub const NON_PREWARMABLE_HOLD_MAX_MS: u64 = 650;

/// Maximum hold ceiling (`80 ms`, matching v0.2.6) once a restored incoming window has already
/// transitioned out of `IsIconic` so static windows that emit no new WGC frame do not freeze the
/// landed flight cover for `650 ms` and pop abruptly on timeout.
pub const POST_RESTORE_FRESH_FRAME_MAX_MS: u64 = 80;

/// Maximum brief pre-takeoff hold (`64 ms`) for an outgoing `MinimizedFallback` flight card while
/// async `SW_SHOWMINNOACTIVE` / `SC_MINIMIZE` finishes hiding the real desktop window, preventing
/// the real window from lingering visible behind the shrinking 3D card.
pub const OUTGOING_CLOAK_HOLD_MAX_MS: u64 = 64;

/// Minimum wall-clock hold time (`32 ms`, ~2 frames at 60 Hz) after standard flight landing
/// commit so high-refresh displays or burst ticks never drop the landed flight cover before DWM
/// latches the uncloaked real window.
pub const MIN_COMMIT_HOLD_MS: u64 = 32;

/// Notification emitted when a landed incoming window transitions from `IsIconic` to `!IsIconic`
/// (or hits the post-landing safety timeout while still awaiting restore).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RestoredIncomingWindow {
    pub(super) monitor: String,
    pub(super) hwnd: isize,
    pub(super) should_activate: bool,
    pub(super) was_minimized_fallback: bool,
    pub(super) timed_out: bool,
}

/// Pure per-tick outputs produced by [`ActiveFlightController::tick`].
#[derive(Default)]
pub(super) struct FlightTickOutput {
    pub(super) arrived_in_by_mon: Vec<(String, Vec<isize>)>,
    pub(super) restored_from_iconic: Vec<RestoredIncomingWindow>,
    pub(super) arrived_out: Vec<isize>,
    pub(super) monitors_with_arrived_out: Vec<String>,
}

/// Preset/physics parameters governing one group flight launch.
#[derive(Clone, Copy, Debug)]
pub(super) struct FlightLaunchStyle {
    pub(super) spring_preset: StageSpringPreset,
    pub(super) arc_amp: f32,
    pub(super) is_single_extract: bool,
}

/// Active proxy window entry in a bidirectional 3D flight transition.
pub(super) struct ActiveFlightWindow {
    pub(super) hwnd: isize,
    /// Overflow/popup HWNDs synchronized at arrival & exit alongside this visual card.
    pub(super) companion_hwnds: Vec<isize>,
    pub(super) monitor: String,
    pub(super) is_incoming: bool,
    pub(super) policy: FlightHandoffPolicy,
    pub(super) arc_amp: f32,
    pub(super) spring: Spring1D,
    pub(super) endpoints: WindowFlightEndpoints,
    pub(super) srv: ID3D11ShaderResourceView,
    pub(super) has_thumbnail: bool,
    /// `true` when `srv` was bound from a `1:1` native `full_res_tex` rather than `512x384` mip.
    pub(super) has_full_res: bool,
    pub(super) badges: Vec<StageBadgeLayout>,
    pub(super) finished_committed: bool,
    pub(super) landed_at: Option<Instant>,
    pub(super) hold_until: Option<Instant>,
    /// `true` while a landed incoming window is still `IsIconic` waiting for async `SC_RESTORE`
    /// / `SW_SHOWMAXIMIZED` to complete before unfreezing WGC and checking fresh frames.
    pub(super) awaiting_restore: bool,
    /// Timestamp when `awaiting_restore` first observed `!IsIconic`; fresh WGC frame checks
    /// require a frame timestamp at or after this instant.
    pub(super) restored_at: Option<Instant>,
    /// Whether `force_activate_stage_leader` should run once async restore finishes (`!IsIconic`).
    pub(super) needs_post_restore_activate: bool,
    /// Whether this landed window had been cloaked via `CloakMethod::MinimizedFallback`.
    pub(super) was_minimized_fallback: bool,
    /// Optional `MinAnimateSuppressor` held throughout async restore until the cover releases.
    pub(super) restore_min_anim_guard: Option<MinAnimateSuppressor>,
    /// Brief pre-takeoff hold deadline for an outgoing `MinimizedFallback` card while waiting for
    /// `IsIconic(hwnd) == true` so the real window vanishes before the 3D card shrinks away.
    pub(super) outgoing_cloak_hold_until: Option<Instant>,
}

/// Evaluates all in-flight 3D proxy transitions on `T4` (velocity-preserving reversal + WGC hold).
#[derive(Default)]
pub(super) struct ActiveFlightController {
    pub(super) flights: Vec<ActiveFlightWindow>,
    hold_frames_after_commit: HashMap<isize, (u8, Instant)>,
}

impl ActiveFlightController {
    #[inline]
    pub(super) fn is_animating(&self) -> bool {
        !self.flights.is_empty() || !self.hold_frames_after_commit.is_empty()
    }

    #[inline]
    pub(super) fn is_animating_monitor(&self, monitor: &str) -> bool {
        self.flights.iter().any(|f| f.monitor == monitor)
    }

    pub(super) fn flying_hwnds(&self) -> HashSet<isize> {
        self.flights.iter().map(|f| f.hwnd).collect()
    }

    /// Immediately removes a closed/purged window from active flight animations & landing holds.
    pub(super) fn remove_hwnd(&mut self, hwnd: isize) {
        self.flights.retain(|f| f.hwnd != hwnd);
        for f in &mut self.flights {
            f.companion_hwnds.retain(|&h| h != hwnd);
        }
        self.hold_frames_after_commit.remove(&hwnd);
    }

    /// Arms explicit async-restore tracking on a just-landed incoming flight window that is still
    /// `IsIconic` after `reveal_incoming_group_atomically`. Returns `true` if `hwnd` is tracked by
    /// an active landed incoming flight card (and will later emit [`RestoredIncomingWindow`]).
    pub(super) fn mark_awaiting_restore(
        &mut self,
        hwnd: isize,
        should_activate: bool,
        was_minimized_fallback: bool,
        now: Instant,
        min_anim_guard: Option<MinAnimateSuppressor>,
    ) -> bool {
        if let Some(f) = self
            .flights
            .iter_mut()
            .find(|f| f.hwnd == hwnd && f.is_incoming && f.finished_committed)
        {
            f.awaiting_restore = true;
            f.restored_at = None;
            f.needs_post_restore_activate = should_activate;
            f.was_minimized_fallback = was_minimized_fallback;
            if min_anim_guard.is_some() {
                f.restore_min_anim_guard = min_anim_guard;
            }
            if f.hold_until.is_none() {
                f.hold_until = Some(now + Duration::from_millis(NON_PREWARMABLE_HOLD_MAX_MS));
            }
            self.hold_frames_after_commit.remove(&hwnd);
            true
        } else {
            false
        }
    }

    /// Clears `awaiting_restore` when a landed incoming window restored synchronously during
    /// `reveal_incoming_group_atomically`, recording `restored_at = Some(now)` immediately and
    /// tightening `hold_until` to [`POST_RESTORE_FRESH_FRAME_MAX_MS`] so static windows hand off
    /// crisply without a 650 ms frozen cover pop.
    pub(super) fn mark_restored_immediately(&mut self, hwnd: isize, now: Instant) {
        if let Some(f) = self
            .flights
            .iter_mut()
            .find(|f| f.hwnd == hwnd && f.is_incoming && f.finished_committed)
        {
            f.awaiting_restore = false;
            f.restored_at = Some(now);
            if let Some(dl) = f.hold_until {
                let capped = now + Duration::from_millis(POST_RESTORE_FRESH_FRAME_MAX_MS);
                f.hold_until = Some(dl.min(capped));
            }
        }
    }

    /// Holds an outgoing `MinimizedFallback` flight card at `t = 0.0` briefly (capped at
    /// [`OUTGOING_CLOAK_HOLD_MAX_MS`]) until the target process finishes minimizing (`IsIconic`),
    /// preventing residual real-window bleed-through behind the shrinking 3D card.
    pub(super) fn mark_outgoing_awaiting_cloak(&mut self, hwnd: isize, now: Instant) {
        if let Some(f) = self
            .flights
            .iter_mut()
            .find(|f| f.hwnd == hwnd && !f.is_incoming && !f.finished_committed)
        {
            f.outgoing_cloak_hold_until =
                Some(now + Duration::from_millis(OUTGOING_CLOAK_HOLD_MAX_MS));
        }
    }

    /// Cancels any stale *incoming* flight cards on `monitor` when an external `Alt+Tab`/hotkey
    /// activation interrupts an in-progress switch mid-flight.
    pub(super) fn cancel_incoming_for_monitor(&mut self, monitor: &str) {
        for f in &self.flights {
            if f.monitor == monitor && f.is_incoming {
                self.hold_frames_after_commit.remove(&f.hwnd);
                for &c in &f.companion_hwnds {
                    self.hold_frames_after_commit.remove(&c);
                }
            }
        }
        self.flights
            .retain(|f| !(f.monitor == monitor && f.is_incoming));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn launch_group_flight(
        &mut self,
        monitor: &str,
        slot_rect_dip: Rect2D,
        edge: SidebarEdge,
        hover_t: f32,
        is_incoming: bool,
        cards: &[StageCardInput],
        all_group_hwnds: &[isize],
        badges_in: &[StageBadgeInput],
        srvs: &HashMap<isize, (ID3D11ShaderResourceView, bool)>,
        policies: &HashMap<isize, FlightHandoffPolicy>,
        fallback_srv: &ID3D11ShaderResourceView,
        style: FlightLaunchStyle,
        reduce_motion: bool,
        custom_cards: Option<&[CustomCardFlightSpec]>,
    ) {
        let per_card_specs = match custom_cards {
            Some(specs) if !specs.is_empty() => specs.to_vec(),
            _ => build_fallback_flight_specs(slot_rect_dip, edge, hover_t, cards, badges_in),
        };
        let solved_set: HashSet<isize> = per_card_specs.iter().map(|s| s.card.hwnd).collect();
        let extra_companions: Vec<isize> = all_group_hwnds
            .iter()
            .copied()
            .filter(|h| !solved_set.contains(h))
            .collect();
        let start_tc = if is_incoming { 0.0 } else { 1.0 };
        let target_tc = if is_incoming { 1.0 } else { 0.0 };

        for spec in per_card_specs {
            let card = spec.card;
            let pose = spec.pose;
            let policy = policies
                .get(&card.hwnd)
                .copied()
                .unwrap_or(FlightHandoffPolicy::PreWarmedStandard);
            let endpoints = WindowFlightEndpoints {
                hwnd: card.hwnd,
                card_index: card.card_index,
                edge,
                side_pose: pose,
                side_card: card,
                desk_rect_dip: cards
                    .iter()
                    .find(|c| c.hwnd == card.hwnd)
                    .map(|c| c.desktop_rect_dip)
                    .unwrap_or(slot_rect_dip),
            };
            let companions = if card.card_index == 0 {
                extra_companions.clone()
            } else {
                Vec::new()
            };
            let card_badges = spec.badges;

            self.hold_frames_after_commit.remove(&card.hwnd);
            if let Some(existing) = self.flights.iter_mut().find(|f| f.hwnd == card.hwnd) {
                existing.monitor = monitor.to_string();
                existing.is_incoming = is_incoming;
                existing.companion_hwnds = companions;
                existing.policy = policy;
                existing.arc_amp = style.arc_amp;
                existing.endpoints = endpoints;
                existing.badges = card_badges;
                if let Some((s, is_full)) = srvs.get(&card.hwnd)
                    && (*is_full || !existing.has_full_res)
                {
                    existing.srv = s.clone();
                    existing.has_thumbnail = true;
                    existing.has_full_res = *is_full;
                }
                existing.finished_committed = false;
                existing.landed_at = None;
                existing.hold_until = None;
                existing.awaiting_restore = false;
                existing.restored_at = None;
                existing.needs_post_restore_activate = false;
                existing.was_minimized_fallback = false;
                existing.restore_min_anim_guard = None;
                existing.outgoing_cloak_hold_until = None;
                let sp = Spring1D::flight_for_preset(
                    existing.spring.value,
                    card.card_index,
                    is_incoming,
                    style.is_single_extract,
                    style.spring_preset,
                );
                existing.spring.stiffness = sp.stiffness;
                existing.spring.damping = sp.damping;
                existing.spring.set_target(target_tc);
                if reduce_motion {
                    existing.spring.snap(target_tc);
                }
                continue;
            }

            let mut spring = Spring1D::flight_for_preset(
                start_tc,
                card.card_index,
                is_incoming,
                style.is_single_extract,
                style.spring_preset,
            );
            spring.set_target(target_tc);
            if reduce_motion {
                spring.snap(target_tc);
            }
            let (srv, has_thumbnail, has_full_res) = match srvs.get(&card.hwnd) {
                Some((s, is_full)) => (s.clone(), true, *is_full),
                None => (fallback_srv.clone(), false, false),
            };
            self.flights.push(ActiveFlightWindow {
                hwnd: card.hwnd,
                companion_hwnds: companions,
                monitor: monitor.to_string(),
                is_incoming,
                policy,
                arc_amp: style.arc_amp,
                spring,
                endpoints,
                srv,
                has_thumbnail,
                has_full_res,
                badges: card_badges,
                finished_committed: false,
                landed_at: None,
                hold_until: None,
                awaiting_restore: false,
                restored_at: None,
                needs_post_restore_activate: false,
                was_minimized_fallback: false,
                restore_min_anim_guard: None,
                outgoing_cloak_hold_until: None,
            });
        }
    }

    pub(super) fn tick(
        &mut self,
        dt: f32,
        reduce_motion: bool,
        wgc: &WgcCapturePool,
        now: Instant,
    ) -> FlightTickOutput {
        self.tick_with(
            dt,
            reduce_motion,
            |hwnd, since| wgc.has_fresh_frame_since(hwnd, since),
            is_hwnd_iconic_win32,
            now,
        )
    }

    pub(super) fn tick_with(
        &mut self,
        dt: f32,
        reduce_motion: bool,
        has_fresh_frame: impl Fn(isize, Instant) -> bool,
        is_iconic: impl Fn(isize) -> bool,
        now: Instant,
    ) -> FlightTickOutput {
        let mut arrived_in_by_mon: HashMap<String, Vec<isize>> = HashMap::new();
        let mut restored_from_iconic = Vec::new();
        let mut arrived_out = Vec::new();
        let mut monitors_with_arrived_out: HashSet<String> = HashSet::new();

        self.advance_post_landing_holds(
            &has_fresh_frame,
            &is_iconic,
            now,
            &mut restored_from_iconic,
        );

        let mut pending_incoming_mons: HashMap<String, bool> = HashMap::new();
        for f in &mut self.flights {
            if !f.is_incoming
                && !f.finished_committed
                && let Some(hold_dl) = f.outgoing_cloak_hold_until
            {
                if is_iconic(f.hwnd) || now >= hold_dl {
                    f.outgoing_cloak_hold_until = None;
                } else {
                    continue;
                }
            }
            let mut moving = f.spring.tick(dt, reduce_motion);
            if moving
                && !reduce_motion
                && (f.spring.value - f.spring.target).abs() < 0.008
                && f.spring.velocity.abs() < 0.12
            {
                f.spring.snap(f.spring.target);
                moving = false;
            }
            if !f.finished_committed {
                if f.is_incoming {
                    let all_ready = pending_incoming_mons
                        .entry(f.monitor.clone())
                        .or_insert(true);
                    if moving {
                        *all_ready = false;
                    }
                } else if !moving {
                    f.finished_committed = true;
                    monitors_with_arrived_out.insert(f.monitor.clone());
                    arrived_out.push(f.hwnd);
                    arrived_out.extend_from_slice(&f.companion_hwnds);
                }
            }
        }

        self.commit_arrived_incoming_groups(
            pending_incoming_mons,
            reduce_motion,
            &is_iconic,
            now,
            &mut arrived_in_by_mon,
        );

        self.flights.retain(|f| {
            if !f.finished_committed {
                return true;
            }
            f.is_incoming
                && (f.hold_until.is_some() || self.hold_frames_after_commit.contains_key(&f.hwnd))
        });
        FlightTickOutput {
            arrived_in_by_mon: arrived_in_by_mon.into_iter().collect(),
            restored_from_iconic,
            arrived_out,
            monitors_with_arrived_out: monitors_with_arrived_out.into_iter().collect(),
        }
    }

    fn advance_post_landing_holds(
        &mut self,
        has_fresh_frame: &impl Fn(isize, Instant) -> bool,
        is_iconic: &impl Fn(isize) -> bool,
        now: Instant,
        restored_from_iconic: &mut Vec<RestoredIncomingWindow>,
    ) {
        for f in &mut self.flights {
            if !(f.finished_committed && f.is_incoming) {
                continue;
            }
            if let Some(dl) = f.hold_until {
                let iconic_now = is_iconic(f.hwnd);
                if now >= dl {
                    if f.awaiting_restore {
                        f.awaiting_restore = false;
                        restored_from_iconic.push(RestoredIncomingWindow {
                            monitor: f.monitor.clone(),
                            hwnd: f.hwnd,
                            should_activate: f.needs_post_restore_activate && !iconic_now,
                            was_minimized_fallback: f.was_minimized_fallback,
                            timed_out: iconic_now,
                        });
                    }
                    f.hold_until = None;
                    f.restore_min_anim_guard = None;
                    continue;
                }
                if iconic_now {
                    // Window is still minimized (`IsIconic`): hold cover and never let stale
                    // or transitional WGC frames drop cover early.
                    f.awaiting_restore = true;
                    continue;
                }
                if f.awaiting_restore {
                    // Transitioned `IsIconic -> !IsIconic`: record `restored_at`, tighten the
                    // post-restore cover ceiling to `POST_RESTORE_FRESH_FRAME_MAX_MS` (80 ms) so
                    // static windows do not stall for 650 ms, and let the orchestrator unfreeze WGC.
                    f.awaiting_restore = false;
                    f.restored_at = Some(now);
                    let post_cap = now + Duration::from_millis(POST_RESTORE_FRESH_FRAME_MAX_MS);
                    f.hold_until = Some(dl.min(post_cap));
                    restored_from_iconic.push(RestoredIncomingWindow {
                        monitor: f.monitor.clone(),
                        hwnd: f.hwnd,
                        should_activate: f.needs_post_restore_activate,
                        was_minimized_fallback: f.was_minimized_fallback,
                        timed_out: false,
                    });
                    continue;
                }
                let fresh_since = f.restored_at.or(f.landed_at);
                if fresh_since.is_some_and(|t| has_fresh_frame(f.hwnd, t)) {
                    f.hold_until = None;
                    f.restore_min_anim_guard = None;
                }
            } else {
                let release_early = !is_iconic(f.hwnd)
                    && f.landed_at.is_some_and(|t| has_fresh_frame(f.hwnd, t));
                if release_early
                    && let Some((rem, min_until)) = self.hold_frames_after_commit.get_mut(&f.hwnd)
                    && now >= *min_until
                {
                    *rem = (*rem).min(1);
                }
            }
        }

        self.hold_frames_after_commit.retain(|_, (frames, min_until)| {
            *frames = frames.saturating_sub(1);
            *frames > 0 || now < *min_until
        });
    }

    fn commit_arrived_incoming_groups(
        &mut self,
        pending_incoming_mons: HashMap<String, bool>,
        reduce_motion: bool,
        is_iconic: &impl Fn(isize) -> bool,
        now: Instant,
        arrived_in_by_mon: &mut HashMap<String, Vec<isize>>,
    ) {
        // Atomic group landing per monitor: commit all incoming cards together in strict
        // back-to-front order (`card_index` descending -> `card_index == 0` frontmost last)
        // so companion cards never steal focus from the frontmost stage leader on staggered frames.
        for (mon, all_ready) in pending_incoming_mons {
            if !all_ready {
                continue;
            }
            let mut indices: Vec<usize> = self
                .flights
                .iter()
                .enumerate()
                .filter_map(|(idx, f)| {
                    (f.is_incoming && !f.finished_committed && f.monitor == mon).then_some(idx)
                })
                .collect();
            indices.sort_by(|&a, &b| {
                self.flights[b]
                    .endpoints
                    .card_index
                    .cmp(&self.flights[a].endpoints.card_index)
            });
            let list = arrived_in_by_mon.entry(mon).or_default();
            let mut extra_back_companions = Vec::new();
            for &idx in &indices {
                let f = &mut self.flights[idx];
                f.finished_committed = true;
                f.landed_at = Some(now);
                f.restored_at = None;
                f.needs_post_restore_activate = false;
                f.was_minimized_fallback = false;
                if f.policy == FlightHandoffPolicy::NonPrewarmableHold180ms && !reduce_motion {
                    f.hold_until = Some(now + Duration::from_millis(NON_PREWARMABLE_HOLD_MAX_MS));
                    f.awaiting_restore = is_iconic(f.hwnd);
                    self.hold_frames_after_commit.remove(&f.hwnd);
                } else {
                    f.hold_until = None;
                    f.awaiting_restore = false;
                    // Hold at least 2 compositor ticks AND `MIN_COMMIT_HOLD_MS` (32 ms) after
                    // uncloak so DWM latches the restored window on iGPUs before the opaque
                    // flight cover detaches (eliminating handoff flicker).
                    self.hold_frames_after_commit.insert(
                        f.hwnd,
                        (2, now + Duration::from_millis(MIN_COMMIT_HOLD_MS)),
                    );
                }
                extra_back_companions.extend_from_slice(&f.companion_hwnds);
            }
            for h in extra_back_companions {
                if !list.contains(&h) {
                    list.push(h);
                }
            }
            for &idx in &indices {
                let h = self.flights[idx].hwnd;
                if !list.contains(&h) {
                    list.push(h);
                }
            }
        }
    }

    pub(super) fn evaluate_for_monitor(
        &self,
        monitor: &str,
    ) -> Vec<(&ActiveFlightWindow, WindowFlightSample, f32)> {
        self.flights
            .iter()
            .filter(|f| f.monitor == monitor)
            .map(|f| {
                let sample = evaluate_flight_frame_with_arc_amp(
                    &f.endpoints,
                    f.spring.value,
                    f.is_incoming,
                    f.arc_amp,
                );
                (f, sample, 1.0)
            })
            .collect()
    }
}

#[inline]
fn is_hwnd_iconic_win32(raw_hwnd: isize) -> bool {
    raw_hwnd != 0 && unsafe { IsIconic(HWND(raw_hwnd as *mut c_void)).as_bool() }
}

/// Orders landing HWNDs strictly back-to-front according to `monitor`'s authoritative
/// `active_stage` window stack (placing any `owned_popups` right above their owner window)
/// and resolves the true frontmost stage leader for focus activation.
pub fn resolve_landing_zorder_and_focus(
    engine: &StageManagerEngine,
    monitor: &str,
    arrived_hwnds: &[isize],
) -> (Vec<isize>, Option<isize>) {
    if arrived_hwnds.is_empty() {
        return (Vec::new(), None);
    }
    let arrived_set: HashSet<isize> = arrived_hwnds.iter().copied().collect();
    let mut ordered = Vec::with_capacity(arrived_hwnds.len());
    let mut seen = HashSet::with_capacity(arrived_hwnds.len());
    let mut best_focus: Option<isize> = None;

    if let Some(ws) = engine.workspaces.get(monitor)
        && let Some(aid) = ws.active_stage
        && let Some(group) = ws.groups.get(&aid)
    {
        for &win_h in &group.windows {
            let owner_arrived = arrived_set.contains(&win_h);
            if owner_arrived && seen.insert(win_h) {
                ordered.push(win_h);
                best_focus = Some(win_h);
            }
            if let Some(rec) = engine.windows.get(&win_h) {
                for &popup_h in &rec.owned_popups {
                    if popup_h != 0
                        && (owner_arrived || arrived_set.contains(&popup_h))
                        && seen.insert(popup_h)
                    {
                        ordered.push(popup_h);
                        if best_focus == Some(win_h) {
                            best_focus = Some(popup_h);
                        }
                    }
                }
            }
        }
    }

    for &h in arrived_hwnds {
        if h != 0 && seen.insert(h) {
            ordered.push(h);
        }
    }
    let focus = best_focus.or_else(|| ordered.last().copied());
    (ordered, focus)
}

fn build_fallback_flight_specs(
    slot_rect_dip: Rect2D,
    edge: SidebarEdge,
    hover_t: f32,
    cards: &[StageCardInput],
    badges_in: &[StageBadgeInput],
) -> Vec<CustomCardFlightSpec> {
    let p = compute_group_pose(slot_rect_dip, edge, hover_t);
    let (_, sc) = compute_group_cards_layout(cards, slot_rect_dip, edge, hover_t);
    let sb = compute_group_badges_layout_with_card(
        badges_in,
        slot_rect_dip,
        edge,
        hover_t,
        sc.last(),
    );
    sc.into_iter()
        .map(|card| {
            let badges = if card.card_index == 0 {
                sb.clone()
            } else {
                Vec::new()
            };
            CustomCardFlightSpec {
                pose: p,
                card,
                badges,
            }
        })
        .collect()
}

pub(super) fn process_flight_arrivals(
    st: &mut OrchestratorState,
    tick_out: FlightTickOutput,
    now: Instant,
) {
    let FlightTickOutput {
        arrived_in_by_mon,
        restored_from_iconic,
        arrived_out,
        monitors_with_arrived_out,
    } = tick_out;
    let now_ms = now_epoch_ms();

    for (mon, in_hwnds) in arrived_in_by_mon {
        // Defensive guard against mid-flight interruption: only reveal arrived windows that still
        // belong to `ws.active_stage` (any superseded window stays cloaked cleanly).
        let still_active_in: Vec<isize> = st
            .engine
            .workspaces
            .get(&mon)
            .and_then(|ws| ws.active_stage.and_then(|aid| ws.groups.get(&aid)))
            .map(|g| {
                in_hwnds
                    .into_iter()
                    .filter(|&h| g.contains_hwnd(h))
                    .collect()
            })
            .unwrap_or_default();
        if !still_active_in.is_empty() {
            let (ordered_hwnds, focus) =
                resolve_landing_zorder_and_focus(&st.engine, &mon, &still_active_in);
            let min_fallback_set: HashSet<isize> = ordered_hwnds
                .iter()
                .copied()
                .filter(|&h| {
                    st.cloaks.is_minimized_fallback(h)
                        || unsafe { IsIconic(HWND(h as *mut c_void)).as_bool() }
                })
                .collect();
            st.engine.on_flight_landing(&mon, &ordered_hwnds, now_ms);
            reveal_incoming_group_atomically(
                &ordered_hwnds,
                focus,
                &mut st.cloaks,
                st.wal.as_ref(),
            );
            for &h in &ordered_hwnds {
                let hwnd = HWND(h as *mut c_void);
                let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
                let was_min_fallback = min_fallback_set.contains(&h);
                if is_iconic
                    && st.flights.mark_awaiting_restore(
                        h,
                        focus == Some(h),
                        was_min_fallback,
                        now,
                        Some(MinAnimateSuppressor::acquire()),
                    )
                {
                    // Async `SC_RESTORE` / `SW_SHOWMAXIMIZED` is still in flight on the target
                    // window thread: keep the 1:1 landed cover up and keep WGC frozen until
                    // `tick_with` observes `!IsIconic(h)` so pre-restore frames never drop cover.
                    continue;
                }
                st.flights.mark_restored_immediately(h, now);
                apply_landing_workarea_clamp_for_hwnd(st, &mon, h, was_min_fallback);
                st.wgc.unfreeze_thumbnail(h);
            }
            st.mark_monitor_dirty(&mon);
        }
    }

    for item in restored_from_iconic {
        handle_restored_incoming_window(st, item);
    }

    for h in arrived_out {
        if !st.engine.is_hwnd_in_active_stage(h) {
            let _ = cloak_and_freeze_if_minimized(st, h);
        }
        if let Some(mon) = st.engine.windows.get(&h).map(|r| r.monitor_device.clone()) {
            st.mark_monitor_dirty(&mon);
        }
    }
    for mon in monitors_with_arrived_out {
        st.mark_monitor_dirty(&mon);
    }

    let active_mons: Vec<String> = st.engine.workspaces.keys().cloned().collect();
    for mon in active_mons {
        if let Some(ws) = st.engine.workspaces.get_mut(&mon)
            && ws.transition_in_progress
            && !st.flights.is_animating_monitor(&mon)
        {
            ws.transition_in_progress = false;
            ws.transition_started_ms = 0;
        }
    }
}

fn handle_restored_incoming_window(st: &mut OrchestratorState, item: RestoredIncomingWindow) {
    // Always unfreeze WGC (even on safety timeout) so the thumbnail slot is never left stranded.
    st.wgc.unfreeze_thumbnail(item.hwnd);
    if !item.timed_out && st.engine.is_hwnd_in_active_stage(item.hwnd) {
        apply_landing_workarea_clamp_for_hwnd(
            st,
            &item.monitor,
            item.hwnd,
            item.was_minimized_fallback,
        );
        if item.should_activate {
            // `force_activate_stage_leader` intentionally returned early while `IsIconic` was
            // true at landing; now that `!IsIconic` is confirmed, finish activating the leader.
            force_activate_stage_leader(item.hwnd);
        }
    }
    st.mark_monitor_dirty(&item.monitor);
}

fn apply_landing_workarea_clamp_for_hwnd(
    st: &mut OrchestratorState,
    monitor: &str,
    raw_hwnd: isize,
    was_minimized_fallback: bool,
) {
    let Some(work_rect_phys) = st
        .topo
        .iter()
        .find(|t| t.device == monitor)
        .map(|t| t.work_rect_phys)
    else {
        return;
    };
    let Some(rec) = st.engine.windows.get_mut(&raw_hwnd) else {
        return;
    };
    let hwnd = HWND(raw_hwnd as *mut c_void);
    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let is_zoomed = unsafe { IsZoomed(hwnd).as_bool() };
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
        let cur_px = (rc.left, rc.top, rc.right, rc.bottom);
        if should_apply_landing_workarea_clamp(
            was_minimized_fallback,
            is_iconic,
            is_zoomed,
            cur_px,
        ) && let Some(fix_px) = clamp_window_rect_to_monitor_work_area(
            cur_px,
            st.saved_desk_rect_px.get(&raw_hwnd).copied(),
            work_rect_phys,
        ) {
            let ext_rc = query_extended_or_window_rect(hwnd);
            let swp_px = compensate_dwm_frame_for_set_window_pos(
                fix_px,
                cur_px,
                (ext_rc.left, ext_rc.top, ext_rc.right, ext_rc.bottom),
            );
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    swp_px.0,
                    swp_px.1,
                    (swp_px.2 - swp_px.0).max(120),
                    (swp_px.3 - swp_px.1).max(80),
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            st.saved_desk_rect_px.insert(raw_hwnd, fix_px);
            rec.desktop_rect_dip = rect_phys_to_dip(
                fix_px.0,
                fix_px.1,
                fix_px.2,
                fix_px.3,
                rec.dpi_scale,
            );
        }
    }
}
