//! Per-HWND concurrent Genie session controllers (`Reversible` and `UnhideAndFocus`) driven
//! frame-by-frame by the multi-session actor loop without blocking any other active slot.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use shell_compositor::{
    GenieRect, GenieSessionFrame, GenieSessionStep, HandoffHoldConfig, HandoffHoldFsm,
    HandoffPhase, LiveTextureUpdate,
};
use shell_win32::{
    GENIE_SETTLE_EPS_U, GenieCloakPath, GenieHandoffPlanner, GeniePhase, GenieRegistry,
    GenieSnapshotCache, GenieTarget, GenieWin32Command, LayeredRestoreToken, LayeredWindowOps,
    MinAnimateSuppressor, WS_EX_NOREDIRECTIONBITMAP_BIT, Win32LayeredWindowOps,
    WindowBgraSnapshot, global_focus_intent_clock, is_live_window, is_window_minimized,
    minimize_window, restore_minimized_window_atomic, try_cloak_via_layered_alpha,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

use crate::os_services::live_window_capture::LiveWindowCapture;

use super::capture_slot::{LiveCaptureSlot, ensure_path_b_wgc_probe};
use super::client::to_genie_rect;
use super::routing::{
    MINIMIZE_SETTLE_POLL, MINIMIZE_SETTLE_TIMEOUT, PassiveMinimizeTickVerdict,
    RESTORE_REOPEN_TIMEOUT, arm_delayed_pre_capture, evaluate_passive_minimize_tick,
    focus_uncloaked_window, issue_minimize_group_non_blocking, issue_restore_non_blocking,
    minimize_hwnd_group, poll_non_blocking_restore_settle, restore_sync_with_focus_gate,
    restore_window_no_activate, should_force_minimize_for_session, wait_until_minimized,
};
use super::scheduler::{
    FinishFlushGate, Frame0Gate, POST_UNCLOAK_REQUIRED_DWM_FLUSHES, RestoreFocusDisposition,
    evaluate_restore_focus,
};
pub(super) use super::unhide_session::UnhideSessionController;

/// Session controller state shared by every Win32 commit of one reversible Genie session.
pub(super) struct GenieSessionControllerImpl {
    pub(super) hwnd: isize,
    pub(super) all_hwnds: Vec<isize>,
    pub(super) relaunch_path: Option<PathBuf>,
    pub(super) registry: &'static GenieRegistry,
    pub(super) planner: GenieHandoffPlanner,
    pub(super) start_u: f32,
    pub(super) icon_rect: Cell<GenieRect>,
    /// Focus-intent generation token captured when this session was initiated or reversed.
    pub(super) focus_gen: Cell<u64>,
    pub(super) cloak_token: RefCell<Option<LayeredRestoreToken>>,
    pub(super) capture_slot: RefCell<LiveCaptureSlot>,
    /// `MinAnimateSuppressor` held across Path B `HandoffHold` and non-blocking minimize settle.
    pub(super) hold_min_anim: RefCell<Option<MinAnimateSuppressor>>,
    pub(super) hold_fsm: RefCell<Option<HandoffHoldFsm>>,
    pub(super) hold_started: Cell<Option<Instant>>,
    /// Non-blocking deadline while waiting for `IsIconic(hwnd)` after posting `SC_MINIMIZE` at
    /// u = 1 convergence so this slot never sleeps or stalls concurrent sibling slots.
    pub(super) minimize_settle_deadline: Cell<Option<Instant>>,
    /// Non-blocking deadline while waiting for `IsIconic(hwnd)` to clear after `SC_RESTORE`.
    pub(super) restore_settle_deadline: Cell<Option<Instant>>,
    /// Path A restore reached `u = 0` while still iconic; keep cloak up until `!IsIconic`.
    pub(super) restore_pending_path_a_uncloak: Cell<bool>,
    /// Post-uncloak opaque hold gate guaranteeing DWM composes the uncloaked window before closing.
    pub(super) finish_flush_gate: RefCell<FinishFlushGate>,
    pub(super) pre_restore_frame_seq: AtomicU64,
    pub(super) last_tick: Cell<Instant>,
    pub(super) prev_phase: Cell<GeniePhase>,
    /// Path A restore: keep the cached sheet until the first non-empty live frame latches.
    pub(super) needs_first_visible_check: Cell<bool>,
    /// A convergence finalize executed; the next step atomically settles the FSM.
    pub(super) pending_finish: Cell<bool>,
    /// Set once Frame 0 has been drawn, shown, and DWM-flushed (`on_after_frame0` ran).
    pub(super) after_frame0_done: Cell<bool>,
    pub(super) final_target: Cell<Option<GenieTarget>>,
    /// `true` for user-initiated Dock/MenuBar commands; `false` for passive OS minimize hooks.
    pub(super) is_explicit: Cell<bool>,
    /// Tracks whether a passive minimize session ever observed `IsIconic(hwnd) == true`.
    pub(super) saw_iconic_for_passive_minimize: Cell<bool>,
    /// Brief non-blocking cover hold deadline (ms since `session_started`, `0` = inactive) on
    /// Path B (`Uncloakable`) minimize while waiting for async `SC_MINIMIZE` to hide the real
    /// window (`IsIconic`), preventing residual desktop ghosting.
    pub(super) path_b_minimize_cover_deadline_ms: Cell<u32>,
    pub(super) session_started: Instant,
}

/// Maximum pre-takeoff cover hold (`80 ms`) for Path B (`Uncloakable`) minimize while waiting for
/// the target process to honor async `SC_MINIMIZE` and disappear from the desktop.
const PATH_B_MINIMIZE_COVER_HOLD_MAX_MS: u32 = 80;

/// Fast handoff cover config for standard Path B (`Uncloakable` DComp/Chromium/Qt) restores that
/// do NOT carry `WS_EX_NOREDIRECTIONBITMAP`: `min_cover_ms = 0` releases immediately as soon as
/// WGC delivers a genuinely painted (non-blank, non-white-flash) frame, while `max_hold_ms = 450`
/// covers Electron/Chromium swapchain re-compositing without exposing a transient white surface.
const PATH_B_FAST_HANDOFF_HOLD: HandoffHoldConfig = HandoffHoldConfig {
    min_cover_ms: 0,
    max_hold_ms: 450,
    dissolve_frames: 2,
};

impl GenieSessionControllerImpl {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        hwnd: isize,
        all_hwnds: Vec<isize>,
        relaunch_path: Option<PathBuf>,
        registry: &'static GenieRegistry,
        initial_path: GenieCloakPath,
        cloak_token: Option<LayeredRestoreToken>,
        start_u: f32,
        is_iconic: bool,
        generation: u64,
        target: GenieTarget,
        icon_rect: GenieRect,
        focus_gen: u64,
        is_explicit: bool,
        now: Instant,
    ) -> Self {
        Self {
            hwnd,
            all_hwnds,
            relaunch_path,
            registry,
            planner: GenieHandoffPlanner::new(initial_path, is_iconic, generation, target),
            start_u,
            icon_rect: Cell::new(icon_rect),
            focus_gen: Cell::new(focus_gen),
            cloak_token: RefCell::new(cloak_token),
            capture_slot: RefCell::new(LiveCaptureSlot::default()),
            hold_min_anim: RefCell::new(None),
            hold_fsm: RefCell::new(None),
            hold_started: Cell::new(None),
            minimize_settle_deadline: Cell::new(None),
            restore_settle_deadline: Cell::new(None),
            restore_pending_path_a_uncloak: Cell::new(false),
            finish_flush_gate: RefCell::new(FinishFlushGate::default()),
            pre_restore_frame_seq: AtomicU64::new(0),
            last_tick: Cell::new(now),
            prev_phase: Cell::new(GeniePhase::Animating {
                target,
                u: start_u,
                velocity: 0.0,
                generation,
            }),
            needs_first_visible_check: Cell::new(false),
            pending_finish: Cell::new(false),
            after_frame0_done: Cell::new(false),
            final_target: Cell::new(None),
            is_explicit: Cell::new(is_explicit),
            saw_iconic_for_passive_minimize: Cell::new(is_iconic),
            path_b_minimize_cover_deadline_ms: Cell::new(0),
            session_started: now,
        }
    }

    // Cell accessors use Cell::get(&field) explicitly to satisfy architecture_lints.
    fn hold_started(&self) -> Option<Instant> {
        Cell::get(&self.hold_started)
    }

    fn minimize_settle_deadline(&self) -> Option<Instant> {
        Cell::get(&self.minimize_settle_deadline)
    }

    fn restore_settle_deadline(&self) -> Option<Instant> {
        Cell::get(&self.restore_settle_deadline)
    }

    fn complete_path_a_restore_uncloak(&mut self) {
        self.capture_slot.borrow_mut().close_async();
        self.release_cloak();
        if self.restore_focus_disposition().should_focus() {
            focus_uncloaked_window(self.hwnd);
        }
        self.hold_min_anim.borrow_mut().take();
        self.restore_pending_path_a_uncloak.set(false);
        self.finish_flush_gate
            .borrow_mut()
            .arm(POST_UNCLOAK_REQUIRED_DWM_FLUSHES);
    }

    fn poll_pending_restore_or_finish_hold(
        &mut self,
        now: Instant,
        dwm_flushed: bool,
    ) -> Option<GenieSessionStep> {
        let phase_now = self.registry.peek(self.hwnd);
        let flipped_mid_settle = phase_now
            .generation()
            .is_some_and(|g| g != self.planner.generation());
        if Cell::get(&self.restore_pending_path_a_uncloak) {
            if flipped_mid_settle {
                self.restore_pending_path_a_uncloak.set(false);
                self.restore_settle_deadline.set(None);
                self.hold_min_anim.borrow_mut().take();
                return Some(self.try_finish(GenieTarget::Restored, now));
            }
            if let Some(deadline) = self.restore_settle_deadline()
                && poll_non_blocking_restore_settle(
                    self.hwnd,
                    self.current_focus_gen(),
                    deadline,
                    now,
                    self.relaunch_path.as_deref(),
                )
                .is_none()
            {
                return Some(GenieSessionStep::Hold { opacity: 1.0 });
            }
            self.restore_settle_deadline.set(None);
            self.complete_path_a_restore_uncloak();
            return Some(GenieSessionStep::Hold { opacity: 1.0 });
        }
        if self.finish_flush_gate.borrow().is_active() {
            if flipped_mid_settle || self.finish_flush_gate.borrow_mut().advance_on_tick(dwm_flushed)
            {
                self.finish_flush_gate.borrow_mut().clear();
                return Some(self.try_finish(GenieTarget::Restored, now));
            }
            return Some(GenieSessionStep::Hold { opacity: 1.0 });
        }
        None
    }

    fn needs_first_visible_check(&self) -> bool {
        Cell::get(&self.needs_first_visible_check)
    }

    fn is_pending_finish(&self) -> bool {
        Cell::get(&self.pending_finish)
    }

    fn current_focus_gen(&self) -> u64 {
        Cell::get(&self.focus_gen)
    }

    pub(super) fn set_focus_gen(&self, focus_gen: u64) {
        if focus_gen != 0 {
            self.focus_gen.set(focus_gen);
        }
    }

    fn is_explicit(&self) -> bool {
        Cell::get(&self.is_explicit)
    }

    pub(super) fn promote_to_explicit(&self) {
        self.is_explicit.set(true);
    }

    fn arm_path_b_minimize_cover_hold(&self) {
        let elapsed_ms = Instant::now()
            .saturating_duration_since(self.session_started)
            .as_millis()
            .min(u128::from(u32::MAX - PATH_B_MINIMIZE_COVER_HOLD_MAX_MS)) as u32;
        self.path_b_minimize_cover_deadline_ms
            .set(elapsed_ms.saturating_add(PATH_B_MINIMIZE_COVER_HOLD_MAX_MS).max(1));
    }

    fn handle_minimize_primary_now(&mut self, leaving_hold: bool) {
        self.hold_fsm.borrow_mut().take();
        self.hold_started.set(None);
        if leaving_hold {
            self.capture_slot.borrow_mut().close_async();
        }
        if self.is_explicit() {
            self.acquire_hold_min_anim();
            let _ = minimize_window(self.hwnd);
            self.planner.set_iconic(true);
            if self.planner.path() == GenieCloakPath::Uncloakable
                && !is_window_minimized(self.hwnd)
            {
                self.arm_path_b_minimize_cover_hold();
            }
        } else if is_window_minimized(self.hwnd) {
            self.saw_iconic_for_passive_minimize.set(true);
            self.planner.set_iconic(true);
        } else if self.planner.path() == GenieCloakPath::Uncloakable {
            self.arm_path_b_minimize_cover_hold();
        }
    }

    fn settle_minimized(&mut self, close_capture_and_uncloak: bool) {
        if close_capture_and_uncloak {
            self.capture_slot.borrow_mut().close_async();
        }
        if !self.is_explicit() {
            let iconic = is_window_minimized(self.hwnd);
            self.planner.set_iconic(iconic);
            self.hold_min_anim.borrow_mut().take();
            self.release_cloak();
            self.pending_finish.set(true);
            return;
        }
        self.acquire_hold_min_anim();
        let iconic = issue_minimize_group_non_blocking(self.hwnd, &self.all_hwnds);
        self.planner.set_iconic(iconic);
        if iconic {
            self.hold_min_anim.borrow_mut().take();
            if close_capture_and_uncloak {
                self.release_cloak();
            }
            self.pending_finish.set(true);
        } else {
            self.minimize_settle_deadline
                .set(Some(Instant::now() + MINIMIZE_SETTLE_TIMEOUT));
        }
    }

    fn check_passive_minimize_alive(&self, now: Instant) -> bool {
        if self.is_explicit() {
            return true;
        }
        match evaluate_passive_minimize_tick(
            Cell::get(&self.saw_iconic_for_passive_minimize),
            is_window_minimized(self.hwnd),
            Cell::get(&self.after_frame0_done),
            now.saturating_duration_since(self.session_started),
        ) {
            PassiveMinimizeTickVerdict::Continue { observed_iconic } => {
                if observed_iconic {
                    self.saw_iconic_for_passive_minimize.set(true);
                }
                true
            }
            PassiveMinimizeTickVerdict::AbortExternallyRestored => false,
        }
    }

    fn abort_passive_minimize(&mut self, now: Instant) -> GenieSessionStep {
        self.cleanup_handles();
        self.release_cloak();
        self.registry.settle(self.hwnd, now);
        GenieSessionStep::Finish
    }

    pub(super) fn current_icon_rect(&self) -> GenieRect {
        Cell::get(&self.icon_rect)
    }

    pub(super) fn settled_target(&self) -> Option<GenieTarget> {
        Cell::get(&self.final_target)
    }

    pub(super) fn waits_vblank_after_frame0(&self) -> bool {
        !self.planner.flags().is_iconic && self.start_u <= GENIE_SETTLE_EPS_U
    }

    fn ensure_cloak(&self) {
        if self.cloak_token.borrow().is_none() {
            *self.cloak_token.borrow_mut() = try_cloak_via_layered_alpha(self.hwnd);
        }
    }

    fn release_cloak(&self) {
        if let Some(token) = self.cloak_token.borrow_mut().take() {
            token.restore();
        }
    }

    fn acquire_hold_min_anim(&self) {
        if self.hold_min_anim.borrow().is_none() {
            *self.hold_min_anim.borrow_mut() = Some(MinAnimateSuppressor::acquire());
        }
    }

    fn restore_focus_disposition(&self) -> RestoreFocusDisposition {
        evaluate_restore_focus(global_focus_intent_clock(), self.current_focus_gen())
    }
}

impl GenieSessionControllerImpl {
    /// Executes planner commands with real Win32 side effects (exactly-once per generation).
    ///
    /// Strictly non-blocking: `PathASettleMinimized` / `PathBSettleMinimized` never `sleep` while
    /// waiting for `IsIconic(hwnd)`, and all restore handoffs respect `focus_gen` so superseded
    /// animations always uncloak/restore without stealing foreground focus.
    pub(super) fn execute(&mut self, commands: Vec<GenieWin32Command>, dev: &ID3D11Device) {
        for command in commands {
            match command {
                GenieWin32Command::CloakWindow => {
                    self.ensure_cloak();
                    if self.cloak_token.borrow().is_none() {
                        let target = self
                            .registry
                            .peek(self.hwnd)
                            .target()
                            .unwrap_or(GenieTarget::Minimized);
                        self.planner.downgrade_to_uncloakable(target);
                        if !self.planner.flags().is_iconic && target == GenieTarget::Minimized {
                            let follow = self.planner.on_after_frame0(target, self.start_u);
                            self.execute(follow, dev);
                        }
                    }
                }
                GenieWin32Command::MinimizePrimaryNow
                | GenieWin32Command::MinimizePrimaryLeavingHold => {
                    self.handle_minimize_primary_now(
                        command == GenieWin32Command::MinimizePrimaryLeavingHold,
                    );
                }
                GenieWin32Command::CommitRestore => {
                    // Path A at u <= 0.35: strictly non-blocking (< 0.1 ms). If focus_gen was
                    // already superseded by another click, restore without activating foreground.
                    let _guard = MinAnimateSuppressor::acquire();
                    self.registry
                        .note_sc_restore_sent(self.hwnd, Instant::now());
                    if self.restore_focus_disposition().should_focus() {
                        let _ = restore_minimized_window_atomic(self.hwnd);
                    } else {
                        restore_window_no_activate(self.hwnd);
                    }
                    self.needs_first_visible_check.set(true);
                }
                GenieWin32Command::PathASettleMinimized => self.settle_minimized(true),
                GenieWin32Command::PathASettleRestored => {
                    let mut restored = !is_window_minimized(self.hwnd);
                    if !restored {
                        let _guard = MinAnimateSuppressor::acquire();
                        self.registry
                            .note_sc_restore_sent(self.hwnd, Instant::now());
                        restored = issue_restore_non_blocking(self.hwnd, self.current_focus_gen());
                    }
                    if restored {
                        self.restore_settle_deadline.set(None);
                        self.complete_path_a_restore_uncloak();
                    } else {
                        self.acquire_hold_min_anim();
                        self.restore_pending_path_a_uncloak.set(true);
                        self.restore_settle_deadline
                            .set(Some(Instant::now() + RESTORE_REOPEN_TIMEOUT));
                    }
                }
                GenieWin32Command::PathBSettleMinimized => self.settle_minimized(false),
                GenieWin32Command::PathBSettleRestored => {
                    self.registry.enter_hold(self.hwnd);
                    let needs_acrylic_cover = Win32LayeredWindowOps
                        .get_ex_style(self.hwnd)
                        .is_some_and(|ex| (ex & WS_EX_NOREDIRECTIONBITMAP_BIT) != 0);
                    let hold_cfg = if needs_acrylic_cover {
                        HandoffHoldConfig::default()
                    } else {
                        PATH_B_FAST_HANDOFF_HOLD
                    };
                    let mut fsm = HandoffHoldFsm::new(hold_cfg);
                    fsm.begin_hold();
                    *self.hold_fsm.borrow_mut() = Some(fsm);
                    self.hold_started.set(Some(Instant::now()));
                    self.pre_restore_frame_seq.store(
                        self.capture_slot
                            .borrow()
                            .capture
                            .as_ref()
                            .map_or(0, LiveWindowCapture::frame_seq),
                        Ordering::Release,
                    );
                    self.acquire_hold_min_anim();
                    self.registry
                        .note_sc_restore_sent(self.hwnd, Instant::now());
                    if issue_restore_non_blocking(self.hwnd, self.current_focus_gen()) {
                        self.restore_settle_deadline.set(None);
                        ensure_path_b_wgc_probe(&self.capture_slot, self.hwnd, dev);
                    } else {
                        self.restore_settle_deadline
                            .set(Some(Instant::now() + RESTORE_REOPEN_TIMEOUT));
                    }
                }
            }
        }
    }

    /// After a convergence finalize: settle atomically iff the generation is still current,
    /// otherwise the user flipped during handoff and the sheet keeps flying smoothly.
    fn try_finish(&mut self, target: GenieTarget, now: Instant) -> GenieSessionStep {
        self.pending_finish.set(false);
        self.minimize_settle_deadline.set(None);
        self.restore_settle_deadline.set(None);
        self.restore_pending_path_a_uncloak.set(false);
        self.path_b_minimize_cover_deadline_ms.set(0);
        self.finish_flush_gate.borrow_mut().clear();
        let settled_target = if target == GenieTarget::Minimized
            && !self.is_explicit()
            && !is_window_minimized(self.hwnd)
        {
            None
        } else {
            Some(target)
        };
        if self
            .registry
            .settle_if_unchanged(self.hwnd, self.planner.generation(), now)
        {
            self.final_target.set(settled_target);
            return GenieSessionStep::Finish;
        }
        let next = match self.registry.peek(self.hwnd) {
            GeniePhase::Animating {
                target,
                generation,
                ..
            } => Some((generation, target)),
            _ => None,
        };
        let Some((generation, new_target)) = next else {
            self.final_target.set(settled_target);
            return GenieSessionStep::Finish;
        };
        let iconic_now = is_window_minimized(self.hwnd) || !is_live_window(self.hwnd);
        self.planner.on_reopened(generation, new_target, iconic_now);
        if self.planner.path() == GenieCloakPath::LayeredAlpha {
            self.ensure_cloak();
        }
        self.hold_fsm.borrow_mut().take();
        self.hold_started.set(None);
        self.hold_min_anim.borrow_mut().take();
        self.last_tick.set(now);
        let u = self.registry.peek(self.hwnd).u().unwrap_or(self.start_u);
        GenieSessionStep::Render { u, opacity: 1.0 }
    }

    fn poll_handoff_ready(&mut self) -> bool {
        self.capture_slot.borrow_mut().take_handoff_ready()
    }

    fn hold_tick(&mut self, dev: &ID3D11Device, frame: GenieSessionFrame) -> GenieSessionStep {
        let now = frame.now;
        self.last_tick.set(now);
        if let Some(deadline) = self.restore_settle_deadline()
            && poll_non_blocking_restore_settle(
                self.hwnd,
                self.current_focus_gen(),
                deadline,
                now,
                self.relaunch_path.as_deref(),
            )
            .is_some()
        {
            self.restore_settle_deadline.set(None);
            ensure_path_b_wgc_probe(&self.capture_slot, self.hwnd, dev);
        }
        let Some(hold_started) = self.hold_started() else {
            return GenieSessionStep::Hold { opacity: 1.0 };
        };
        let wgc_new_frame = self.poll_handoff_ready();
        let elapsed_ms = now
            .saturating_duration_since(hold_started)
            .as_millis()
            .min(u128::from(u32::MAX)) as u32;
        let (step, complete) = {
            let mut slot = self.hold_fsm.borrow_mut();
            let Some(fsm) = slot.as_mut() else {
                return GenieSessionStep::Hold { opacity: 1.0 };
            };
            match fsm.phase() {
                HandoffPhase::Holding => {
                    fsm.on_hold_tick(wgc_new_frame, frame.dwm_flushed, elapsed_ms);
                    (GenieSessionStep::Hold { opacity: fsm.opacity() }, false)
                }
                HandoffPhase::Dissolving => {
                    let (alpha, next) = fsm.advance_dissolve_frame();
                    (
                        GenieSessionStep::Hold { opacity: alpha },
                        next == HandoffPhase::Complete,
                    )
                }
                HandoffPhase::Animating | HandoffPhase::Complete => {
                    (GenieSessionStep::Hold { opacity: fsm.opacity() }, true)
                }
            }
        };
        if complete {
            self.capture_slot.borrow_mut().close_async();
            self.hold_min_anim.borrow_mut().take();
            return self.try_finish(GenieTarget::Restored, now);
        }
        step
    }

    pub(super) fn on_after_frame0(&mut self, dev: &ID3D11Device) {
        self.after_frame0_done.set(true);
        let target = self
            .registry
            .peek(self.hwnd)
            .target()
            .unwrap_or(GenieTarget::Minimized);
        let commands = self.planner.on_after_frame0(target, self.start_u);
        self.execute(commands, dev);
        self.last_tick.set(Instant::now());
    }

    pub(super) fn poll_live_frame(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
    ) -> Option<LiveTextureUpdate> {
        if self.minimize_settle_deadline().is_some()
            || Cell::get(&self.restore_pending_path_a_uncloak)
            || self.finish_flush_gate.borrow().is_active()
        {
            return None;
        }
        match self.planner.path() {
            GenieCloakPath::LayeredAlpha => {
                if !Cell::get(&self.after_frame0_done) && !self.planner.flags().is_iconic {
                    return None;
                }
                let iconic = is_window_minimized(self.hwnd);
                let mut slot = self.capture_slot.borrow_mut();
                if slot.should_start_lazy_capture(iconic) {
                    slot.start_lazy_capture_async(self.hwnd, dev, "Path A");
                }
                slot.poll_live_update(
                    self.hwnd,
                    self.needs_first_visible_check(),
                    dev,
                    ctx,
                )
            }
            GenieCloakPath::Uncloakable => {
                if self.hold_fsm.borrow().is_none() {
                    return None;
                }
                ensure_path_b_wgc_probe(&self.capture_slot, self.hwnd, dev);
                self.capture_slot.borrow_mut().poll_live_update_for_handoff(
                    self.hwnd,
                    self.pre_restore_frame_seq.load(Ordering::Acquire),
                    dev,
                    ctx,
                )
            }
        }
    }

    pub(super) fn tick(
        &mut self,
        dev: &ID3D11Device,
        _ctx: &ID3D11DeviceContext,
        frame: GenieSessionFrame,
    ) -> GenieSessionStep {
        let now = frame.now;
        if let Some(slot) = self.registry.take_dock_slot_override(self.hwnd) {
            self.icon_rect.set(to_genie_rect(slot));
        }
        if let Some(fg) = self.registry.take_focus_gen_override(self.hwnd) {
            self.set_focus_gen(fg);
        }

        // Non-blocking Path A / Path B post-SC_MINIMIZE settle poll (zero sleep!).
        if let Some(deadline) = self.minimize_settle_deadline() {
            let phase_now = self.registry.peek(self.hwnd);
            let flipped_mid_settle = phase_now
                .generation()
                .is_some_and(|g| g != self.planner.generation());
            if flipped_mid_settle {
                self.minimize_settle_deadline.set(None);
                self.hold_min_anim.borrow_mut().take();
                return self.try_finish(GenieTarget::Minimized, now);
            }
            let iconic = is_window_minimized(self.hwnd) || !is_live_window(self.hwnd);
            if iconic || now >= deadline {
                self.planner.set_iconic(iconic);
                self.minimize_settle_deadline.set(None);
                self.hold_min_anim.borrow_mut().take();
                self.release_cloak();
                return self.try_finish(GenieTarget::Minimized, now);
            }
            return GenieSessionStep::Render {
                u: 1.0,
                opacity: 0.0,
            };
        }

        if let Some(step) = self.poll_pending_restore_or_finish_hold(now, frame.dwm_flushed) {
            return step;
        }

        let phase = self.registry.peek(self.hwnd);
        let prev = self.prev_phase.replace(phase);
        match phase {
            GeniePhase::Idle => GenieSessionStep::Finish,
            GeniePhase::HandoffHold { .. } => self.hold_tick(dev, frame),
            GeniePhase::Animating { target, .. } => {
                if target == GenieTarget::Minimized && !self.check_passive_minimize_alive(now) {
                    return self.abort_passive_minimize(now);
                }
                let cover_dl_ms = Cell::get(&self.path_b_minimize_cover_deadline_ms);
                if target == GenieTarget::Minimized && cover_dl_ms > 0 {
                    let elapsed_ms = now
                        .saturating_duration_since(self.session_started)
                        .as_millis()
                        .min(u128::from(u32::MAX)) as u32;
                    if is_window_minimized(self.hwnd) {
                        self.saw_iconic_for_passive_minimize.set(true);
                        self.planner.set_iconic(true);
                        self.path_b_minimize_cover_deadline_ms.set(0);
                        self.last_tick.set(now);
                    } else if elapsed_ms >= cover_dl_ms {
                        self.path_b_minimize_cover_deadline_ms.set(0);
                        self.last_tick.set(now);
                    } else {
                        self.last_tick.set(now);
                        return GenieSessionStep::Render {
                            u: self.start_u,
                            opacity: 1.0,
                        };
                    }
                } else if cover_dl_ms > 0 {
                    self.path_b_minimize_cover_deadline_ms.set(0);
                }
                let dt = now
                    .saturating_duration_since(self.last_tick.replace(now))
                    .as_secs_f32();
                let tick = self.registry.tick(self.hwnd, dt);
                let commands = self.planner.on_tick(&tick, prev);
                self.execute(commands, dev);
                if self.minimize_settle_deadline().is_some() {
                    return GenieSessionStep::Render {
                        u: 1.0,
                        opacity: 0.0,
                    };
                }
                if Cell::get(&self.restore_pending_path_a_uncloak)
                    || self.finish_flush_gate.borrow().is_active()
                {
                    return GenieSessionStep::Hold { opacity: 1.0 };
                }
                if self.is_pending_finish() {
                    return self.try_finish(tick.target, now);
                }
                if matches!(
                    self.registry.peek(self.hwnd),
                    GeniePhase::HandoffHold { .. }
                ) {
                    return GenieSessionStep::Hold { opacity: 1.0 };
                }
                GenieSessionStep::Render {
                    u: tick.u,
                    opacity: 1.0,
                }
            }
        }
    }

    pub(super) fn cleanup_handles(&mut self) {
        self.capture_slot.borrow_mut().close_async();
        self.hold_min_anim.borrow_mut().take();
        self.minimize_settle_deadline.set(None);
        self.restore_settle_deadline.set(None);
        self.restore_pending_path_a_uncloak.set(false);
        self.path_b_minimize_cover_deadline_ms.set(0);
        self.finish_flush_gate.borrow_mut().clear();
    }

    /// Error/abort cleanup: never leave a window cloaked, stuck mid-transition, or with a live FSM
    /// entry, while strictly honoring `focus_gen` so aborted restores never steal foreground focus.
    pub(super) fn emergency_cleanup(&mut self) {
        self.hold_fsm.borrow_mut().take();
        self.hold_started.set(None);
        self.minimize_settle_deadline.set(None);
        self.restore_settle_deadline.set(None);
        self.restore_pending_path_a_uncloak.set(false);
        self.path_b_minimize_cover_deadline_ms.set(0);
        self.finish_flush_gate.borrow_mut().clear();
        self.capture_slot.borrow_mut().close();
        self.hold_min_anim.borrow_mut().take();
        let target = self.registry.peek(self.hwnd).target();
        let iconic = is_window_minimized(self.hwnd);
        let disposition = self.restore_focus_disposition();
        {
            let _guard = MinAnimateSuppressor::acquire();
            match target {
                Some(GenieTarget::Minimized)
                    if !iconic
                        && should_force_minimize_for_session(
                            GenieTarget::Minimized,
                            self.is_explicit(),
                        ) =>
                {
                    minimize_hwnd_group(self.hwnd, &self.all_hwnds);
                    wait_until_minimized(
                        self.hwnd,
                        MINIMIZE_SETTLE_TIMEOUT,
                        MINIMIZE_SETTLE_POLL,
                    );
                }
                Some(GenieTarget::Restored) if iconic => {
                    restore_sync_with_focus_gate(
                        self.hwnd,
                        self.relaunch_path.as_deref(),
                        self.current_focus_gen(),
                    );
                }
                _ => {}
            }
        }
        self.release_cloak();
        if target == Some(GenieTarget::Restored)
            && !is_window_minimized(self.hwnd)
            && disposition.should_focus()
        {
            focus_uncloaked_window(self.hwnd);
        }
        self.registry.settle(self.hwnd, Instant::now());
    }
}

// ---------------------------------------------------------------------------
// Unified Active Slot Container
// ---------------------------------------------------------------------------

pub(super) enum ActiveSessionState {
    Reversible(GenieSessionControllerImpl),
    Unhide(UnhideSessionController),
}

/// One in-flight window slot managed by the concurrent Genie actor frame scheduler.
pub(super) struct ActiveGenieSession {
    pub(super) hwnd: isize,
    pub(super) dock_hwnd: isize,
    pub(super) snapshot: WindowBgraSnapshot,
    pub(super) frame0_gate: Frame0Gate,
    pub(super) in_hold: bool,
    pub(super) state: ActiveSessionState,
}

impl ActiveGenieSession {
    pub(super) fn run_after_frame0(&mut self, dev: &ID3D11Device) {
        if let ActiveSessionState::Reversible(ref mut ctrl) = self.state {
            ctrl.on_after_frame0(dev);
        }
    }

    pub(super) fn poll_live_frame(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
    ) -> Option<LiveTextureUpdate> {
        match &mut self.state {
            ActiveSessionState::Reversible(ctrl) => ctrl.poll_live_frame(dev, ctx),
            ActiveSessionState::Unhide(ctrl) => ctrl.poll_live_frame(dev, ctx),
        }
    }

    pub(super) fn tick(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        frame: GenieSessionFrame,
    ) -> GenieSessionStep {
        match &mut self.state {
            ActiveSessionState::Reversible(ctrl) => ctrl.tick(dev, ctx, frame),
            ActiveSessionState::Unhide(ctrl) => ctrl.tick(dev, frame),
        }
    }

    pub(super) fn current_icon_rect(&self) -> GenieRect {
        match &self.state {
            ActiveSessionState::Reversible(ctrl) => ctrl.current_icon_rect(),
            ActiveSessionState::Unhide(ctrl) => ctrl.icon_rect,
        }
    }

    pub(super) fn emergency_cleanup(&mut self) {
        match &mut self.state {
            ActiveSessionState::Reversible(ctrl) => ctrl.emergency_cleanup(),
            ActiveSessionState::Unhide(ctrl) => ctrl.emergency_cleanup(),
        }
    }

    pub(super) fn finalize_bookkeeping(
        mut self,
        cache: &Arc<Mutex<GenieSnapshotCache>>,
        delayed_pre_captures: &mut HashMap<isize, Instant>,
        disk_cache_dirty: &mut bool,
    ) {
        match &mut self.state {
            ActiveSessionState::Reversible(ctrl) => {
                ctrl.cleanup_handles();
                let final_target = ctrl.settled_target();
                let registry = ctrl.registry;
                if !registry.is_active(self.hwnd) {
                    match final_target {
                        Some(GenieTarget::Minimized) => {
                            let disk_job = {
                                let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
                                guard
                                    .promote_to_minimized_ram_only(self.hwnd)
                                    .or_else(|| guard.insert_ram_only(self.hwnd, self.snapshot))
                            };
                            if let Some((dir, snap)) = disk_job {
                                let hwnd_bg = self.hwnd;
                                crate::os_services::thread_pool::submit_mta(move || {
                                    GenieSnapshotCache::persist_snapshot_to_disk_dir(
                                        &dir, hwnd_bg, &snap,
                                    );
                                });
                            }
                            *disk_cache_dirty = true;
                        }
                        Some(GenieTarget::Restored) => {
                            cache
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .remove(self.hwnd);
                            arm_delayed_pre_capture(delayed_pre_captures, self.hwnd);
                        }
                        None => {}
                    }
                }
            }
            ActiveSessionState::Unhide(ctrl) => {
                ctrl.cleanup_handles();
                {
                    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
                    guard.remove(ctrl.focus_hwnd);
                    for &h in &ctrl.unhide_hwnds {
                        guard.remove(h);
                    }
                }
                arm_delayed_pre_capture(delayed_pre_captures, ctrl.focus_hwnd);
            }
        }
    }
}
