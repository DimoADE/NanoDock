//! Spring choreography, decoupled timer/spring stepping, alert pulse pacing, and strict
//! zero-FPS Rune poll driver for NanoIsland.

use std::time::Duration;

use rune::Tx;
use shell_island_core::IslandAlertKind;

use super::model::{
    ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP,
    ISLAND_DETACH_HANDOFF_TIMEOUT_SECS, ISLAND_RESIDENT_ROTATE_SECS, IslandBridgeAutoAnim,
    IslandPhase, IslandStepResult, rect_edge_gap_dip_f32,
};
use super::state::NanoIslandState;

pub(super) const ISLAND_EXPAND_RESPONSE_S: f32 = 0.24;
pub(super) const ISLAND_EXPAND_DAMPING: f32 = 0.90;
pub(super) const ISLAND_COLLAPSE_RESPONSE_S: f32 = 0.18;
pub(super) const ISLAND_BRIDGE_RESPONSE_S: f32 = 0.16;
pub(super) const ISLAND_REDUCE_MOTION_FADE_RESPONSE_S: f32 = 0.024;
pub(super) const ISLAND_DETACH_SPRING_RESPONSE_S: f32 = 0.34;
pub(super) const ISLAND_DETACH_SPRING_DAMPING: f32 = 0.86;

impl NanoIslandState {
    /// Returns `true` while expand/collapse, edge-reveal, or elastic compact-width springs are in motion.
    #[inline]
    pub fn is_bounds_animating(&self) -> bool {
        self.expand_progress.is_animating()
            || self.edge_reveal.is_animating()
            || self.compact_width_spring.is_animating()
    }

    #[inline]
    pub(super) fn has_animating_springs(&self) -> bool {
        self.expand_progress.is_animating()
            || self.edge_reveal.is_animating()
            || self.bridge_opacity.is_animating()
            || self.compact_width_spring.is_animating()
            || self
                .bridge_drag
                .as_ref()
                .is_some_and(|d| d.spring.x.is_animating() || d.spring.y.is_animating())
    }

    pub(super) fn apply_expand_target(&mut self, target: f32) {
        if target > 0.5 {
            self.expand_progress
                .set_apple_params(ISLAND_EXPAND_RESPONSE_S, ISLAND_EXPAND_DAMPING);
        } else {
            self.expand_progress
                .set_apple_params(ISLAND_COLLAPSE_RESPONSE_S, 1.0);
        }
        self.expand_progress
            .set_target_with_motion(target, self.reduce_motion);
    }

    pub(super) fn apply_bridge_opacity_target(&mut self, target: f32) {
        let response = if self.reduce_motion {
            ISLAND_REDUCE_MOTION_FADE_RESPONSE_S
        } else {
            ISLAND_BRIDGE_RESPONSE_S
        };
        self.bridge_opacity.set_apple_params(response, 1.0);
        self.bridge_opacity.set_target(target.clamp(0.0, 1.0));
    }

    fn step_timers(&mut self, dt: f32, step_handoff: bool) -> bool {
        let mut structure_changed = false;
        if self.expand_grace_secs > 0.0 {
            self.expand_grace_secs = (self.expand_grace_secs - dt).max(0.0);
        }
        if let Some(rem) = self.hover_timer_secs.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.hover_timer_secs = None;
                if self.pointer_inside
                    && self.phase == IslandPhase::Compact
                    && self.bridge_drag.is_none()
                {
                    self.expand_grace_secs = 0.28;
                    structure_changed |= self.set_phase(IslandPhase::Expanded);
                    self.apply_expand_target(1.0);
                }
            }
        }
        if let Some(rem) = self.leave_delay_secs.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.leave_delay_secs = None;
                if self.phase == IslandPhase::Expanded
                    && !self.keep_expanded
                    && self.bridge_drag.is_none()
                {
                    self.pointer_inside = false;
                    self.expand_grace_secs = 0.0;
                    self.collapse();
                    structure_changed = true;
                }
            }
        }
        let mut handoff_expired = false;
        if step_handoff
            && let Some(drag) = self.bridge_drag.as_mut()
            && let Some(rem) = drag.handoff_hold_secs.as_mut()
        {
            *rem -= dt;
            if *rem <= 0.0 {
                handoff_expired = true;
            }
        }
        if handoff_expired {
            self.bridge_drag = None;
            self.bridge_opacity.snap(0.0);
            let _ = self.set_phase(IslandPhase::Compact);
            if !self.pointer_inside {
                self.arm_auto_hide_if_enabled();
            }
            structure_changed = true;
        }
        if let Some(hud) = self.system_hud.as_mut() {
            hud.expires_in_secs -= dt;
            if hud.expires_in_secs <= 0.0 {
                self.system_hud = None;
                structure_changed = true;
            }
        }
        if let Some(rem) = self.wake_banner_timer_secs.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.wake_banner_timer_secs = None;
                if self.return_to_hidden_after_wake
                    && !self.pointer_inside
                    && self.phase == IslandPhase::Compact
                    && !self.keep_expanded
                    && self.bridge_drag.is_none()
                {
                    self.return_to_hidden_after_wake = false;
                    structure_changed |= self.set_phase(IslandPhase::HiddenEdge);
                    self.edge_reveal
                        .set_target_with_motion(0.0, self.reduce_motion);
                } else {
                    self.return_to_hidden_after_wake = false;
                    self.arm_auto_hide_if_enabled();
                }
            }
        }
        if let Some(rem) = self.auto_hide_timer_secs.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.auto_hide_timer_secs = None;
                if self.config.auto_hide
                    && !self.pointer_inside
                    && !self.keep_expanded
                    && self.phase == IslandPhase::Compact
                    && self.wake_banner_timer_secs.is_none()
                    && self.bridge_drag.is_none()
                {
                    structure_changed |= self.set_phase(IslandPhase::HiddenEdge);
                    self.edge_reveal
                        .set_target_with_motion(0.0, self.reduce_motion);
                }
            }
        }
        structure_changed |= self.step_resident_rotation_timer(dt);
        structure_changed
    }

    fn step_resident_rotation_timer(&mut self, dt: f32) -> bool {
        let can_rotate = self.v2.resident_overflow_rotate
            && self.phase == IslandPhase::Compact
            && !self.config.dock_mode.is_vertical()
            && self.bridge_drag.is_none()
            && super::resident_bar::resident_bar_has_overflow(
                self,
                super::resident_bar::compact_max_width_dip(self),
            );
        if can_rotate {
            match self.resident_rotation_timer_secs.as_mut() {
                Some(rem) => {
                    *rem -= dt;
                    if *rem <= 0.0 {
                        self.resident_rotation_epoch =
                            self.resident_rotation_epoch.wrapping_add(1);
                        *rem = ISLAND_RESIDENT_ROTATE_SECS;
                        return true;
                    }
                }
                None => {
                    self.resident_rotation_timer_secs = Some(ISLAND_RESIDENT_ROTATE_SECS);
                }
            }
        } else if self.resident_rotation_timer_secs.is_some() {
            self.resident_rotation_timer_secs = None;
        }
        false
    }

    fn step_bridge_auto_anim(&mut self, dt: f32, rm: bool) -> (bool, bool) {
        let mut needs_frame = false;
        let mut structure_changed = false;
        let mut auto_finish = false;
        let mut dispatch_detach: Option<(String, [f32; 2])> = None;
        let mut enter_detach_phase = false;
        let main_rect =
            self.current_capsule_rect_dip(self.canvas_size_dip.0, self.canvas_size_dip.1);
        if let Some(drag) = &mut self.bridge_drag {
            if drag.spring.x.is_animating() || drag.spring.y.is_animating() {
                drag.spring.x.step_with_motion(dt, rm);
                drag.spring.y.step_with_motion(dt, rm);
                structure_changed = true;
            }
            let still = drag.spring.x.is_animating() || drag.spring.y.is_animating();
            needs_frame |= still;
            if let Some(auto_kind) = drag.auto_anim {
                let rendered = drag.rendered_detached_rect_dip();
                let live_gap = rect_edge_gap_dip_f32(main_rect, rendered);
                drag.gap_dip = live_gap;
                match auto_kind {
                    IslandBridgeAutoAnim::Detaching { target_xy_dip } => {
                        let keep = if self.phase == IslandPhase::BridgingMerge {
                            live_gap <= ISLAND_BRIDGE_RELEASE_GAP_DIP
                        } else {
                            live_gap <= ISLAND_BRIDGE_ACTIVATE_GAP_DIP
                        };
                        drag.bridge_t = if keep {
                            ((ISLAND_BRIDGE_RELEASE_GAP_DIP - live_gap)
                                / ISLAND_BRIDGE_RELEASE_GAP_DIP)
                                .clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        if !keep && self.phase != IslandPhase::DraggingDetach {
                            enter_detach_phase = true;
                        }
                        let dist = (rendered[0] - target_xy_dip[0])
                            .hypot(rendered[1] - target_xy_dip[1]);
                        if !still || dist <= 1.25 {
                            drag.spring.snap(target_xy_dip);
                            drag.detached_rect_dip[0] = target_xy_dip[0];
                            drag.detached_rect_dip[1] = target_xy_dip[1];
                            drag.gap_dip = ISLAND_BRIDGE_RELEASE_GAP_DIP + 16.0;
                            drag.bridge_t = 0.0;
                            drag.auto_anim = None;
                            drag.handoff_hold_secs = Some(ISLAND_DETACH_HANDOFF_TIMEOUT_SECS);
                            if !drag.detach_dispatched {
                                drag.detach_dispatched = true;
                                dispatch_detach = Some((drag.widget_id.clone(), target_xy_dip));
                            }
                            enter_detach_phase = true;
                            needs_frame = false;
                            structure_changed = true;
                        }
                    }
                    IslandBridgeAutoAnim::Merging { target_xy_dip } => {
                        drag.bridge_t = ((ISLAND_BRIDGE_RELEASE_GAP_DIP - live_gap)
                            / ISLAND_BRIDGE_RELEASE_GAP_DIP)
                            .clamp(0.0, 1.0);
                        let dist = (rendered[0] - target_xy_dip[0])
                            .hypot(rendered[1] - target_xy_dip[1]);
                        if !still || dist <= 2.0 {
                            auto_finish = true;
                        }
                    }
                }
            }
        }
        if enter_detach_phase {
            structure_changed |= self.set_phase(IslandPhase::DraggingDetach);
            self.apply_bridge_opacity_target(0.0);
        }
        if let Some((widget_id, target_xy)) = dispatch_detach
            && let Some(cb) = &self.callbacks.on_detach_module
        {
            cb(widget_id, target_xy);
        }
        if auto_finish {
            let _ = self.finish_detach_drag();
            structure_changed = true;
        }
        (needs_frame, structure_changed)
    }

    fn step_springs(&mut self, dt: f32) -> (bool, bool) {
        let rm = self.reduce_motion;
        let mut needs_frame = false;
        let mut structure_changed = false;

        if self.expand_progress.is_animating() {
            let prev = self.expand_progress.value();
            self.expand_progress.step_with_motion(dt, rm);
            structure_changed |= (self.expand_progress.value() - prev).abs() > 1e-4;
            needs_frame |= self.expand_progress.is_animating();
        }
        if self.edge_reveal.is_animating() {
            let prev = self.edge_reveal.value();
            self.edge_reveal.step_with_motion(dt, rm);
            structure_changed |= (self.edge_reveal.value() - prev).abs() > 1e-4;
            needs_frame |= self.edge_reveal.is_animating();
        }
        if self.bridge_opacity.is_animating() {
            let prev = self.bridge_opacity.value();
            self.bridge_opacity.step_unit_clamped(dt);
            structure_changed |= (self.bridge_opacity.value() - prev).abs() > 1e-4;
            needs_frame |= self.bridge_opacity.is_animating();
        }
        let desired_w = super::resident_bar::desired_compact_width_dip(self);
        if (self.compact_width_spring.target - desired_w).abs() > 0.25 {
            self.compact_width_spring
                .set_target_with_motion(desired_w, rm);
            if rm {
                structure_changed = true;
            }
        }
        if self.compact_width_spring.is_animating() {
            let prev = self.compact_width_spring.value();
            self.compact_width_spring.step_with_motion(dt, rm);
            structure_changed |= (self.compact_width_spring.value() - prev).abs() > 0.05;
            needs_frame |= self.compact_width_spring.is_animating();
        }
        let (b_frame, b_changed) = self.step_bridge_auto_anim(dt, rm);
        (needs_frame || b_frame, structure_changed || b_changed)
    }

    /// Advances already-moving springs by `spring_dt` and timers by wall-clock `timer_dt` so
    /// long idle wakeups never dilate auto-hide/HUD countdowns and newly triggered springs start
    /// cleanly at `dt = 0.0` on frame 0.
    pub fn step_with_dts(&mut self, timer_dt: f32, spring_dt: f32) -> IslandStepResult {
        let timer_dt = if timer_dt.is_finite() {
            timer_dt.max(0.0)
        } else {
            0.0
        };
        let spring_dt = if spring_dt.is_finite() {
            spring_dt.max(0.0)
        } else {
            0.0
        };

        let had_handoff_before = self
            .bridge_drag
            .as_ref()
            .is_some_and(|d| d.handoff_hold_secs.is_some());
        let (springs_need_frame, spring_changed) = self.step_springs(spring_dt);
        let timer_changed = self.step_timers(timer_dt, had_handoff_before);
        let needs_frame = springs_need_frame || self.has_animating_springs();
        let mut structure_changed = timer_changed || spring_changed;

        let media_playing = self.media.as_ref().is_some_and(|m| m.playing)
            && self.phase != IslandPhase::HiddenEdge
            && !self.reduce_motion;
        let alert_pulsing = self.hub.active_alert.as_ref().is_some_and(|a| {
            matches!(
                a.kind,
                IslandAlertKind::PrivacyWarning | IslandAlertKind::AiAgentDone
            )
        }) && self.phase != IslandPhase::HiddenEdge
            && !self.reduce_motion;

        let ambient_wake_secs = if media_playing || alert_pulsing {
            let phase_delta = spring_dt * std::f32::consts::TAU * 1.4;
            self.waveform_phase =
                (self.waveform_phase + phase_delta) % std::f32::consts::TAU;
            if alert_pulsing {
                self.alert_pulse_phase =
                    (self.alert_pulse_phase + phase_delta) % std::f32::consts::TAU;
            }
            structure_changed = true;
            // Pace steady ambient waveform bars and alert pulse lamps to 30 Hz once springs settle.
            Some(1.0 / 30.0)
        } else {
            None
        };

        let handoff_hold_secs = self
            .bridge_drag
            .as_ref()
            .and_then(|d| d.handoff_hold_secs);
        let next_wake_secs = if needs_frame {
            None
        } else {
            min_positive_timer([
                self.hover_timer_secs,
                self.leave_delay_secs,
                self.auto_hide_timer_secs,
                self.wake_banner_timer_secs,
                self.resident_rotation_timer_secs,
                self.system_hud.as_ref().map(|h| h.expires_in_secs),
                ambient_wake_secs,
                handoff_hold_secs,
            ])
        };
        IslandStepResult {
            needs_frame,
            next_wake_secs,
            structure_changed,
        }
    }

    /// Advances springs, timers, and ambient phases deterministically by `dt` seconds.
    ///
    /// Strictly zero-FPS idle: returns `needs_frame == false` and `next_wake_secs == None` when
    /// settled with no pending timers and no actively playing media waveform or pulsing alert.
    pub fn step(&mut self, dt: f32) -> IslandStepResult {
        self.step_with_dts(dt, dt)
    }
}

/// Strict zero-FPS Rune poll driver for [`NanoIslandState`], separating unclamped wall-clock
/// `wall_dt` for timers from `1/30 s`-clamped `anim_dt` for springs.
pub fn nano_island_poll(s: &mut NanoIslandState, now: f64, tx: &mut Tx) -> bool {
    let wall_dt = match s.last_poll_now {
        Some(prev) if now > prev => (now - prev).clamp(0.0, 3600.0) as f32,
        _ => 0.0,
    };
    let anim_dt = wall_dt.min(1.0 / 30.0);
    s.last_poll_now = Some(now);
    let res = s.step_with_dts(wall_dt, anim_dt);
    if res.needs_frame {
        tx.wake_after(Duration::ZERO);
    } else if let Some(rem) = res.next_wake_secs {
        tx.wake_at(now + f64::from(rem).max(1.0 / 360.0));
    } else {
        s.last_poll_now = None;
    }
    res.structure_changed
}

fn min_positive_timer<const N: usize>(timers: [Option<f32>; N]) -> Option<f32> {
    timers
        .into_iter()
        .flatten()
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(None, |acc: Option<f32>, v| {
            Some(acc.map_or(v, |cur| cur.min(v)))
        })
}
