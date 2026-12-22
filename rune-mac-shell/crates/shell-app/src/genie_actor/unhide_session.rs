//! Non-blocking concurrent controller for `UnhideAndFocus`: animates the sheet out of the Dock
//! (`u: 1.0 -> 0.0`) using Apple's asymmetric restore Bezier, then executes a focus-generation-
//! gated unhide handoff underneath a Path-B `HandoffHoldFsm` cover while other slots keep running.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use shell_compositor::{
    GenieRect, GenieSessionFrame, GenieSessionStep, HandoffHoldConfig, HandoffHoldFsm,
    HandoffPhase, LiveTextureUpdate,
};
use shell_win32::{GenieTarget, MinAnimateSuppressor, genie_forward_curve};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

use crate::os_services::live_window_capture::LiveWindowCapture;

use super::capture_slot::{LiveCaptureSlot, ensure_path_b_wgc_probe};
use super::routing::run_unhide_handoff_gated;

pub(super) struct UnhideSessionController {
    pub(super) focus_hwnd: isize,
    pub(super) unhide_hwnds: Vec<isize>,
    pub(super) z_order_back_to_front: Vec<isize>,
    pub(super) icon_rect: GenieRect,
    pub(super) duration_s: f32,
    pub(super) elapsed_s: f32,
    pub(super) last_tick: Instant,
    pub(super) focus_gen: u64,
    pub(super) handoff_ran: bool,
    pub(super) hold_fsm: Option<HandoffHoldFsm>,
    pub(super) hold_started: Option<Instant>,
    pub(super) hold_min_anim: Option<MinAnimateSuppressor>,
    pub(super) capture_slot: RefCell<LiveCaptureSlot>,
    pub(super) pre_restore_frame_seq: AtomicU64,
}

impl UnhideSessionController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        focus_hwnd: isize,
        unhide_hwnds: Vec<isize>,
        z_order_back_to_front: Vec<isize>,
        icon_rect: GenieRect,
        duration_ms: u32,
        focus_gen: u64,
        now: Instant,
    ) -> Self {
        Self {
            focus_hwnd,
            unhide_hwnds,
            z_order_back_to_front,
            icon_rect,
            duration_s: (f32::from(duration_ms.max(80) as u16) / 1000.0).max(0.08),
            elapsed_s: 0.0,
            last_tick: now,
            focus_gen,
            handoff_ran: false,
            hold_fsm: None,
            hold_started: None,
            hold_min_anim: None,
            capture_slot: RefCell::new(LiveCaptureSlot::default()),
            pre_restore_frame_seq: AtomicU64::new(0),
        }
    }

    pub(super) fn poll_live_frame(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
    ) -> Option<LiveTextureUpdate> {
        self.hold_fsm.as_ref()?;
        ensure_path_b_wgc_probe(&self.capture_slot, self.focus_hwnd, dev);
        self.capture_slot.borrow_mut().poll_live_update_for_handoff(
            self.focus_hwnd,
            self.pre_restore_frame_seq.load(Ordering::Acquire),
            dev,
            ctx,
        )
    }

    pub(super) fn tick(
        &mut self,
        dev: &ID3D11Device,
        frame: GenieSessionFrame,
    ) -> GenieSessionStep {
        let now = frame.now;
        let dt = now
            .saturating_duration_since(std::mem::replace(&mut self.last_tick, now))
            .as_secs_f32()
            .clamp(0.0, 0.1);

        if let Some(fsm) = self.hold_fsm.as_mut() {
            let hold_started = self.hold_started.unwrap_or(now);
            let wgc_new_frame = self.capture_slot.borrow_mut().take_handoff_ready();
            let elapsed_ms = now
                .saturating_duration_since(hold_started)
                .as_millis()
                .min(u128::from(u32::MAX)) as u32;
            let (step, complete) = match fsm.phase() {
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
            };
            if complete {
                self.cleanup_handles();
                return GenieSessionStep::Finish;
            }
            return step;
        }

        self.elapsed_s = (self.elapsed_s + dt).min(self.duration_s);
        let frac = (self.elapsed_s / self.duration_s).clamp(0.0, 1.0);
        if frac >= 1.0 - 1.0e-5 {
            self.trigger_handoff(dev, now);
            return GenieSessionStep::Hold { opacity: 1.0 };
        }
        let (eased, _) = genie_forward_curve(GenieTarget::Restored, frac);
        let u = (1.0 - eased).clamp(0.0, 1.0);
        GenieSessionStep::Render { u, opacity: 1.0 }
    }

    fn trigger_handoff(&mut self, dev: &ID3D11Device, now: Instant) {
        self.handoff_ran = true;
        if self.hold_min_anim.is_none() {
            self.hold_min_anim = Some(MinAnimateSuppressor::acquire());
        }
        self.pre_restore_frame_seq.store(
            self.capture_slot
                .borrow()
                .capture
                .as_ref()
                .map_or(0, LiveWindowCapture::frame_seq),
            Ordering::Release,
        );
        run_unhide_handoff_gated(
            self.focus_hwnd,
            &self.unhide_hwnds,
            &self.z_order_back_to_front,
            self.focus_gen,
        );
        ensure_path_b_wgc_probe(&self.capture_slot, self.focus_hwnd, dev);
        let mut fsm = HandoffHoldFsm::new(HandoffHoldConfig::default());
        fsm.begin_hold();
        self.hold_fsm = Some(fsm);
        self.hold_started = Some(now);
    }

    pub(super) fn cleanup_handles(&mut self) {
        self.capture_slot.borrow_mut().close_async();
        self.hold_min_anim.take();
        self.hold_fsm.take();
        self.hold_started = None;
    }

    pub(super) fn emergency_cleanup(&mut self) {
        self.capture_slot.borrow_mut().close();
        if !self.handoff_ran {
            let _guard = self
                .hold_min_anim
                .take()
                .unwrap_or_else(MinAnimateSuppressor::acquire);
            run_unhide_handoff_gated(
                self.focus_hwnd,
                &self.unhide_hwnds,
                &self.z_order_back_to_front,
                self.focus_gen,
            );
            self.handoff_ran = true;
        }
        self.hold_min_anim.take();
        self.hold_fsm.take();
        self.hold_started = None;
    }
}
