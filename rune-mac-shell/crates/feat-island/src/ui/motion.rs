//! Spring choreography, decoupled timer/spring stepping, alert pulse pacing, and strict
//! zero-FPS Rune poll driver for NanoIsland.

use std::time::Duration;

use macos_kit::Spring2D;
use rune::{Live, Tx};
use shell_island_core::IslandAlertKind;

use super::bridge_layer::{
    MorphFrame, MorphTopology, compute_compact_layer_geom, compute_expanded_layer_geom,
    is_hidden_edge_strip_active,
};
use super::model::{
    ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP,
    ISLAND_DETACH_HANDOFF_TIMEOUT_SECS, ISLAND_LEAVE_DELAY_SECS, ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_SHELF, ISLAND_RESIDENT_ROTATE_SECS, IslandBridgeAutoAnim, IslandBridgeDragState,
    IslandPhase, IslandStepResult, rect_edge_gap_dip_f32,
};
use super::state::NanoIslandState;

/// Pure-`f32` live animation bindings shared between `island/bridge_layer.rs` and `step_springs`
/// so intermediate `expand_progress` / `edge_reveal` frames skip full view-tree rebuilds via
/// `tx.live_only()`.
#[derive(Clone)]
pub(super) struct IslandLiveMotion {
    pub shell_rect: Live<[f32; 4]>,
    pub content_clip_rect: Live<[f32; 4]>,
    pub compact_rect: Live<[f32; 4]>,
    pub compact_opacity: Live<f32>,
    pub compact_scale: Live<f32>,
    pub expanded_rect: Live<[f32; 4]>,
    pub expanded_opacity: Live<f32>,
    pub expanded_scale: Live<f32>,
    pub strip_veil_opacity: Live<f32>,
    pub last_built_corner_r: f32,
}

impl Default for IslandLiveMotion {
    fn default() -> Self {
        Self {
            shell_rect: Live::new([0.0, 0.0, 1.0, 1.0]),
            content_clip_rect: Live::new([0.0, 0.0, 1.0, 1.0]),
            compact_rect: Live::new([0.0, 0.0, 1.0, 1.0]),
            compact_opacity: Live::new(1.0),
            compact_scale: Live::new(1.0),
            expanded_rect: Live::new([0.0, 0.0, 1.0, 1.0]),
            expanded_opacity: Live::new(0.0),
            expanded_scale: Live::new(1.0),
            strip_veil_opacity: Live::new(0.0),
            last_built_corner_r: 0.0,
        }
    }
}

impl std::fmt::Debug for IslandLiveMotion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IslandLiveMotion")
            .field("last_built_corner_r", &self.last_built_corner_r)
            .finish_non_exhaustive()
    }
}

pub(super) const ISLAND_EXPAND_RESPONSE_S: f32 = 0.30;
pub(super) const ISLAND_EXPAND_DAMPING: f32 = 0.72;
pub(super) const ISLAND_EXPAND_H_RESPONSE_S: f32 = 0.37;
pub(super) const ISLAND_EXPAND_H_DAMPING: f32 = 0.75;
pub(super) const ISLAND_COLLAPSE_RESPONSE_S: f32 = 0.19;
pub(super) const ISLAND_COLLAPSE_DAMPING: f32 = 1.00;
pub(super) const ISLAND_SWELL_RESPONSE_S: f32 = 0.22;
pub(super) const ISLAND_SWELL_DAMPING: f32 = 0.80;
pub(super) const ISLAND_ALERT_REVEAL_RESPONSE_S: f32 = 0.26;
pub(super) const ISLAND_ALERT_REVEAL_DAMPING: f32 = 0.80;
pub(super) const ISLAND_ALERT_DRAG_RESPONSE_S: f32 = 0.22;
pub(super) const ISLAND_ALERT_DRAG_DAMPING: f32 = 0.82;
pub(super) const ISLAND_REVEAL_RESPONSE_S: f32 = 0.30;
pub(super) const ISLAND_REVEAL_DAMPING: f32 = 0.78;
pub(super) const ISLAND_HIDE_RESPONSE_S: f32 = 0.22;
pub(super) const ISLAND_HIDE_DAMPING: f32 = 1.00;
pub(super) const ISLAND_BRIDGE_RESPONSE_S: f32 = 0.16;
pub(super) const ISLAND_REDUCE_MOTION_FADE_RESPONSE_S: f32 = 0.024;
pub(super) const ISLAND_DETACH_SPRING_RESPONSE_S: f32 = 0.34;
pub(super) const ISLAND_DETACH_SPRING_DAMPING: f32 = 0.86;

impl NanoIslandState {
    /// Returns `true` while expand/collapse, hover-swell, edge-reveal, drag-physics, or elastic
    /// compact-width springs are in motion.
    #[inline]
    pub fn is_bounds_animating(&self) -> bool {
        self.expand_progress.is_animating()
            || self.expand_height_progress.is_animating()
            || self.hover_swell.is_animating()
            || self.edge_reveal.is_animating()
            || self.compact_width_spring.is_animating()
            || self.fx.drag_physics.is_animating()
    }

    #[inline]
    pub(super) fn has_animating_springs(&self) -> bool {
        self.is_bounds_animating()
            || self.bridge_opacity.is_animating()
            || self.alert_reveal.is_animating()
            || self.alert_drag_spring.is_animating()
            || self.fx.is_animating()
            || self
                .bridge_drag
                .as_ref()
                .is_some_and(|d| d.spring.x.is_animating() || d.spring.y.is_animating())
    }

    /// Returns the effective vertical expand progress, keeping full backwards compatibility when
    /// tests or headless scene builders snap `expand_progress` directly without touching
    /// `expand_height_progress`.
    #[inline]
    pub(crate) fn effective_expand_height_t(&self) -> f32 {
        if !self.expand_progress.is_animating()
            && (self.expand_progress.value() - self.expand_height_progress.value()).abs() > 0.05
        {
            return self.expand_progress.value();
        }
        self.expand_height_progress.value()
    }

    pub(super) fn apply_expand_target(&mut self, target: f32) {
        // Keep height spring aligned if external code snapped `expand_progress` directly.
        if !self.expand_progress.is_animating()
            && !self.expand_height_progress.is_animating()
            && (self.expand_progress.value() - self.expand_height_progress.value()).abs() > 0.01
        {
            self.expand_height_progress.snap(self.expand_progress.value());
        }
        if target > 0.5 {
            self.expand_progress
                .set_apple_params(ISLAND_EXPAND_RESPONSE_S, ISLAND_EXPAND_DAMPING);
            self.expand_height_progress
                .set_apple_params(ISLAND_EXPAND_H_RESPONSE_S, ISLAND_EXPAND_H_DAMPING);
        } else {
            self.expand_progress
                .set_apple_params(ISLAND_COLLAPSE_RESPONSE_S, ISLAND_COLLAPSE_DAMPING);
            self.expand_height_progress
                .set_apple_params(ISLAND_COLLAPSE_RESPONSE_S, ISLAND_COLLAPSE_DAMPING);
        }
        self.expand_progress
            .set_target_with_motion(target, self.reduce_motion);
        self.expand_height_progress
            .set_target_with_motion(target, self.reduce_motion);
    }

    pub(super) fn apply_hover_swell_target(&mut self, target: f32) {
        self.hover_swell
            .set_apple_params(ISLAND_SWELL_RESPONSE_S, ISLAND_SWELL_DAMPING);
        if self.reduce_motion {
            self.hover_swell.snap(0.0);
        } else {
            self.hover_swell.set_target(target.clamp(0.0, 1.0));
        }
    }

    pub(super) fn apply_edge_reveal_target(&mut self, target: f32) {
        if target > 0.5 {
            self.edge_reveal
                .set_apple_params(ISLAND_REVEAL_RESPONSE_S, ISLAND_REVEAL_DAMPING);
        } else {
            self.edge_reveal
                .set_apple_params(ISLAND_HIDE_RESPONSE_S, ISLAND_HIDE_DAMPING);
        }
        self.edge_reveal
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
                    self.apply_hover_swell_target(0.0);
                    structure_changed |= self.set_phase(IslandPhase::Expanded);
                    let pages = self.available_page_ids();
                    let active_idx = self.active_page_index();
                    self.fx
                        .pagination_dots
                        .sync_targets(pages.len(), active_idx, true);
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
                    && !self.file_drag_hovering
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
                    self.apply_edge_reveal_target(0.0);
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
                    self.apply_edge_reveal_target(0.0);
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
                        self.fx.resident_rotate_fade.trigger(self.reduce_motion);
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

    /// Pushes current pure-`f32` shell/layer geometry, opacity, and scale into `live_motion`
    /// handles so `tx.live_only()` frames move smoothly without view-tree reconstruction.
    pub(super) fn sync_live_motion_handles_for(&self, canvas_w: f32, canvas_h: f32) {
        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        let rect = self.current_capsule_rect_dip(cw, ch);
        let m = MorphFrame::compute(self, rect);
        let (compact_rect, compact_scale) = compute_compact_layer_geom(self, m);
        let (expanded_rect, expanded_scale) = compute_expanded_layer_geom(self, m);
        self.live_motion.shell_rect.snap(rect);
        self.live_motion
            .content_clip_rect
            .snap([0.0, 0.0, rect[2], rect[3]]);
        self.live_motion.compact_rect.snap(compact_rect);
        self.live_motion.compact_opacity.snap(m.compact_opacity);
        self.live_motion.compact_scale.snap(compact_scale);
        self.live_motion.expanded_rect.snap(expanded_rect);
        self.live_motion.expanded_opacity.snap(m.expanded_opacity);
        self.live_motion.expanded_scale.snap(expanded_scale);
        self.live_motion
            .strip_veil_opacity
            .snap(m.strip_blend_opacity);
    }

    fn step_springs(&mut self, dt: f32) -> (bool, bool) {
        let rm = self.reduce_motion;
        let mut needs_frame = false;
        let mut structure_changed = false;

        let (cw, ch) = (
            self.canvas_size_dip.0.max(1.0),
            self.canvas_size_dip.1.max(1.0),
        );
        let prev_rect = self.current_capsule_rect_dip(cw, ch);
        let prev_hidden = is_hidden_edge_strip_active(self);
        let prev_topo = MorphTopology::of(self, prev_rect);
        let prev_morph_animating = self.expand_progress.is_animating()
            || self.expand_height_progress.is_animating()
            || self.hover_swell.is_animating()
            || self.edge_reveal.is_animating()
            || self.fx.drag_physics.is_animating();

        let mut morph_moved = false;
        if self.expand_progress.is_animating() {
            let prev = self.expand_progress.value();
            self.expand_progress.step_with_motion(dt, rm);
            morph_moved |= (self.expand_progress.value() - prev).abs() > 1e-4;
            needs_frame |= self.expand_progress.is_animating();
        }
        if self.expand_height_progress.is_animating() {
            let prev = self.expand_height_progress.value();
            self.expand_height_progress.step_with_motion(dt, rm);
            morph_moved |= (self.expand_height_progress.value() - prev).abs() > 1e-4;
            needs_frame |= self.expand_height_progress.is_animating();
        }
        if self.hover_swell.is_animating() {
            let prev = self.hover_swell.value();
            self.hover_swell.step_with_motion(dt, rm);
            morph_moved |= (self.hover_swell.value() - prev).abs() > 1e-4;
            needs_frame |= self.hover_swell.is_animating();
        }
        let (drag_anim, drag_moved) = self.fx.drag_physics.step(dt, rm);
        morph_moved |= drag_moved;
        needs_frame |= drag_anim;
        if self.edge_reveal.is_animating() {
            let prev = self.edge_reveal.value();
            self.edge_reveal.step_with_motion(dt, rm);
            morph_moved |= (self.edge_reveal.value() - prev).abs() > 1e-4;
            needs_frame |= self.edge_reveal.is_animating();
        }
        if self.bridge_opacity.is_animating() {
            let prev = self.bridge_opacity.value();
            self.bridge_opacity.step_unit_clamped(dt);
            structure_changed |= (self.bridge_opacity.value() - prev).abs() > 1e-4;
            needs_frame |= self.bridge_opacity.is_animating();
        }
        let (fx_frame, fx_changed) = self.step_secondary_effects(dt, rm);
        needs_frame |= fx_frame;
        structure_changed |= fx_changed;
        let desired_w = super::resident_bar::desired_compact_width_dip(self);
        if (self.compact_width_spring.target - desired_w).abs() > 0.25 {
            if (self.compact_width_spring.target - desired_w).abs() > 2.0 {
                self.reset_compact_idle_shrink();
            }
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

        if morph_moved || structure_changed {
            let next_rect = self.current_capsule_rect_dip(cw, ch);
            let next_hidden = is_hidden_edge_strip_active(self);
            let next_topo = MorphTopology::of(self, next_rect);
            let next_corner_r = self.capsule_corner_radius_dip(next_rect);
            let next_morph_animating = self.expand_progress.is_animating()
                || self.expand_height_progress.is_animating()
                || self.hover_swell.is_animating()
                || self.edge_reveal.is_animating()
                || self.fx.drag_physics.is_animating();
            let radius_step = (next_corner_r - self.live_motion.last_built_corner_r).abs() >= 1.25;
            let needs_morph_rebuild = prev_hidden != next_hidden
                || prev_topo != next_topo
                || (prev_morph_animating && !next_morph_animating)
                || radius_step
                || self.is_effective_edge_notch()
                || self.bridge_drag.is_some()
                || self.im_wing_rect_dip(cw, ch).is_some()
                || self.alert_banner_rect_dip(cw, ch).is_some();
            if needs_morph_rebuild {
                self.live_motion.last_built_corner_r = next_corner_r;
                structure_changed = true;
            }
            self.sync_live_motion_handles_for(cw, ch);
        }

        let (b_frame, b_changed) = self.step_bridge_auto_anim(dt, rm);
        (needs_frame || b_frame, structure_changed || b_changed)
    }

    fn step_secondary_effects(&mut self, dt: f32, rm: bool) -> (bool, bool) {
        let mut needs_frame = false;
        let mut changed = false;
        if self.alert_reveal.is_animating() {
            let prev = self.alert_reveal.value();
            self.alert_reveal.step_with_motion(dt, rm);
            changed |= (self.alert_reveal.value() - prev).abs() > 1e-4;
            needs_frame |= self.alert_reveal.is_animating();
        }
        if self.alert_drag_spring.is_animating() {
            let prev = self.alert_drag_spring.value();
            self.alert_drag_spring.step_with_motion(dt, rm);
            self.alert_drag_offset_x = self.alert_drag_spring.value();
            changed |= (self.alert_drag_offset_x - prev).abs() > 0.05;
            needs_frame |= self.alert_drag_spring.is_animating();
        }
        let (fx_anim, fx_changed) = self.fx.step_secondary(dt, rm, self.live_audio_levels);
        (needs_frame || fx_anim, changed || fx_changed)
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
        let pet_ctx = super::pet_face::pet_context_for(self);
        let (pet_needs_frame, pet_changed) = self.fx.pet.step(pet_ctx, timer_dt, spring_dt);
        let needs_frame = springs_need_frame || pet_needs_frame || self.has_animating_springs();
        let mut structure_changed = timer_changed || spring_changed || pet_changed;

        let waveform_visible = match self.phase {
            IslandPhase::HiddenEdge => false,
            IslandPhase::Expanded => self.active_page_id() == ISLAND_PAGE_MEDIA,
            _ => {
                if self.has_any_v2_module() {
                    self.v2.show_resident_music_wave
                        || super::resident_bar::is_lyric_takeover_active(self)
                } else {
                    self.active_page_id() == ISLAND_PAGE_MEDIA
                }
            }
        };
        // When live per-process WASAPI FFT (`live_audio_levels`) is actively feeding 30 Hz updates,
        // avoid stacking a second phase-offset 30 Hz synthetic timer on top of it (which doubled
        // redraws to 45–60 Hz). Also stay strictly 0 FPS when no waveform is visible.
        let media_playing = self.media.as_ref().is_some_and(|m| m.playing)
            && waveform_visible
            && self.live_audio_levels.is_none()
            && !self.reduce_motion;
        let alert_pulsing = self.hub.active_alert.as_ref().is_some_and(|a| {
            matches!(
                a.kind,
                IslandAlertKind::PrivacyWarning
                    | IslandAlertKind::AiAgentApproval
                    | IslandAlertKind::AiAgentDone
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
                self.fx.pet.next_wake_secs(),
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

    /// Launches a smooth spring-choreographed Liquid Bridge detachment out of `main_rect_dip`
    /// toward `target_xy_dip` (`detached_size_dip`), stretching and cleanly snapping the metaball
    /// neck before invoking `callbacks.on_detach_module`.
    pub fn start_animated_detach(
        &mut self,
        widget_id: String,
        main_rect_dip: [f32; 4],
        target_xy_dip: [f32; 2],
        detached_size_dip: (f32, f32),
    ) {
        let start_x = main_rect_dip[0] + (main_rect_dip[2] - detached_size_dip.0) * 0.5;
        let start_y = main_rect_dip[1] + (main_rect_dip[3] - detached_size_dip.1) * 0.5;
        let start_rect = [start_x, start_y, detached_size_dip.0, detached_size_dip.1];
        self.begin_detach_drag_anchored(widget_id, start_rect, Some(main_rect_dip));
        self.expand_progress.snap(0.0);
        self.expand_height_progress.snap(0.0);
        if self.reduce_motion || !self.config.enable_liquid_bridge {
            let final_rect = [
                target_xy_dip[0],
                target_xy_dip[1],
                detached_size_dip.0,
                detached_size_dip.1,
            ];
            let gap = rect_edge_gap_dip_f32(main_rect_dip, final_rect)
                .max(ISLAND_BRIDGE_RELEASE_GAP_DIP + 1.0);
            self.update_bridge_proximity(final_rect, gap);
            let _ = self.finish_detach_drag();
            return;
        }
        if let Some(drag) = &mut self.bridge_drag {
            drag.detached_rect_dip = [
                target_xy_dip[0],
                target_xy_dip[1],
                detached_size_dip.0,
                detached_size_dip.1,
            ];
            drag.spring.set_target_with_motion(target_xy_dip, false);
            drag.auto_anim = Some(IslandBridgeAutoAnim::Detaching { target_xy_dip });
        }
    }

    /// Smoothly pulls an active bridged pill into the main capsule center before finalizing merge
    /// via `callbacks.on_merge_module`.
    pub fn start_animated_merge(&mut self) -> bool {
        let main_rect =
            self.current_capsule_rect_dip(self.canvas_size_dip.0, self.canvas_size_dip.1);
        if self.reduce_motion || !self.config.enable_liquid_bridge {
            return self.finish_detach_drag();
        }
        let Some(drag) = &mut self.bridge_drag else {
            return false;
        };
        let target_xy = [
            main_rect[0] + (main_rect[2] - drag.detached_rect_dip[2]) * 0.5,
            main_rect[1] + (main_rect[3] - drag.detached_rect_dip[3]) * 0.5,
        ];
        drag.spring.set_target_with_motion(target_xy, false);
        drag.auto_anim = Some(IslandBridgeAutoAnim::Merging {
            target_xy_dip: target_xy,
        });
        self.set_phase(IslandPhase::BridgingMerge);
        self.apply_bridge_opacity_target(1.0);
        true
    }

    /// Updates the anchored `main_rect_dip` of an active bridge drag without resetting springs.
    pub fn set_bridge_main_rect(&mut self, main_rect_dip: Option<[f32; 4]>) {
        if let Some(drag) = &mut self.bridge_drag {
            drag.main_rect_dip = main_rect_dip;
        }
    }

    /// Updates detached capsule position & gap with strict `64 DIP` activate / `80 DIP` release
    /// hysteresis for the GPU liquid merge bridge.
    pub fn update_bridge_proximity(&mut self, detached_rect_dip: [f32; 4], gap_dip: f32) {
        let safe_gap = if gap_dip.is_finite() {
            gap_dip.max(0.0)
        } else {
            f32::INFINITY
        };
        let currently_bridging = self.phase == IslandPhase::BridgingMerge;
        let next_bridging = if currently_bridging {
            safe_gap <= ISLAND_BRIDGE_RELEASE_GAP_DIP
        } else {
            safe_gap <= ISLAND_BRIDGE_ACTIVATE_GAP_DIP
        };
        let bridge_t = if next_bridging {
            ((ISLAND_BRIDGE_RELEASE_GAP_DIP - safe_gap) / ISLAND_BRIDGE_RELEASE_GAP_DIP)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let reduce_motion = self.reduce_motion;
        if let Some(drag) = &mut self.bridge_drag {
            drag.detached_rect_dip = detached_rect_dip;
            drag.gap_dip = safe_gap;
            drag.bridge_t = bridge_t;
            drag.spring.set_target_with_motion(
                [detached_rect_dip[0], detached_rect_dip[1]],
                reduce_motion,
            );
        }
        if next_bridging {
            self.set_phase(IslandPhase::BridgingMerge);
            self.apply_bridge_opacity_target(1.0);
        } else {
            self.set_phase(IslandPhase::DraggingDetach);
            self.apply_bridge_opacity_target(0.0);
        }
    }

    /// Finalizes a pending detached-window handoff the exact frame the standalone detached HWND
    /// paints its first frame, clearing the held pill from the main canvas without flicker.
    pub fn complete_detached_handoff(&mut self, widget_id: &str) -> bool {
        let matches_pending = self.bridge_drag.as_ref().is_some_and(|drag| {
            drag.is_awaiting_handoff() && (widget_id.is_empty() || drag.widget_id == widget_id)
        });
        if !matches_pending {
            return false;
        }
        self.bridge_drag = None;
        self.bridge_opacity.snap(0.0);
        self.set_phase(IslandPhase::Compact);
        if !self.pointer_inside {
            self.arm_auto_hide_if_enabled();
        }
        true
    }

    /// Completes an active detach/merge drag. Returns `true` if merged back into the main island,
    /// or `false` if detached as a standalone floating island.
    pub fn finish_detach_drag(&mut self) -> bool {
        let merged = self.phase == IslandPhase::BridgingMerge;
        if let Some(drag) = self.bridge_drag.take() {
            if merged {
                if let Some(cb) = &self.callbacks.on_merge_module {
                    cb(drag.widget_id);
                }
            } else if !drag.detach_dispatched
                && let Some(cb) = &self.callbacks.on_detach_module
            {
                cb(
                    drag.widget_id,
                    [drag.detached_rect_dip[0], drag.detached_rect_dip[1]],
                );
            }
        }
        self.set_phase(IslandPhase::Compact);
        self.apply_bridge_opacity_target(0.0);
        if !self.pointer_inside {
            self.arm_auto_hide_if_enabled();
        }
        merged
    }

    /// Enters [`IslandPhase::BridgingMerge`] for `widget_id` starting at `start_rect_dip`.
    pub fn begin_detach_drag(&mut self, widget_id: String, start_rect_dip: [f32; 4]) {
        self.begin_detach_drag_anchored(widget_id, start_rect_dip, None);
    }

    /// Enters [`IslandPhase::BridgingMerge`] with an optional anchored `main_rect_dip` inside an
    /// expanded cross-window bridge canvas so the main capsule stays pixel-locked.
    pub fn begin_detach_drag_anchored(
        &mut self,
        widget_id: String,
        start_rect_dip: [f32; 4],
        main_rect_dip: Option<[f32; 4]>,
    ) {
        self.reset_compact_idle_shrink();
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
        self.apply_hover_swell_target(0.0);
        self.fx.page_turn.clear();
        self.apply_expand_target(0.0);
        self.apply_edge_reveal_target(1.0);
        let spring = Spring2D::from_apple(
            [start_rect_dip[0], start_rect_dip[1]],
            ISLAND_DETACH_SPRING_RESPONSE_S,
            ISLAND_DETACH_SPRING_DAMPING,
        )
        .dip();
        self.bridge_drag = Some(IslandBridgeDragState {
            widget_id,
            detached_rect_dip: start_rect_dip,
            main_rect_dip,
            gap_dip: 0.0,
            bridge_t: 1.0,
            spring,
            auto_anim: None,
            detach_dispatched: false,
            handoff_hold_secs: None,
        });
        self.set_phase(IslandPhase::BridgingMerge);
        self.apply_bridge_opacity_target(1.0);
    }

    /// Handles an external OS file drag entering NanoIsland: strictly requires the Drop Shelf
    /// component (`v2.enable_shelf`) to be enabled, records whether the drag auto-expanded the
    /// island, activates drop-target highlight, and expands directly onto [`ISLAND_PAGE_SHELF`].
    pub fn begin_file_drag_to_shelf(&mut self) -> bool {
        if !self.v2.enable_shelf
            || self.bridge_drag.is_some()
            || matches!(
                self.phase,
                IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
            )
        {
            return false;
        }
        if !self.file_drag_hovering {
            self.file_drag_auto_expanded = self.phase != IslandPhase::Expanded;
        }
        self.reset_compact_idle_shrink();
        self.file_drag_hovering = true;
        self.pointer_inside = true;
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
        self.open_page_and_expand(ISLAND_PAGE_SHELF)
    }

    /// Finalizes an external OS file drag over NanoIsland:
    /// - `dropped == true`: clears the hover highlight while keeping [`ISLAND_PAGE_SHELF`]
    ///   expanded so the user immediately sees the staged files.
    /// - `dropped == false` (`DragLeave`): clears the hover highlight and smoothly schedules
    ///   collapse if this drag auto-expanded an unpinned island.
    pub fn end_file_drag_to_shelf(&mut self, dropped: bool) -> bool {
        let was_hovering = self.file_drag_hovering;
        let was_auto = self.file_drag_auto_expanded;
        self.file_drag_hovering = false;
        self.file_drag_auto_expanded = false;
        if dropped {
            self.pointer_inside = true;
            self.leave_delay_secs = None;
            self.expand_grace_secs = 0.28;
            if self.v2.enable_shelf {
                let _ = self.open_page_and_expand(ISLAND_PAGE_SHELF);
            }
            return true;
        }
        if was_auto
            && self.phase == IslandPhase::Expanded
            && !self.keep_expanded
            && self.bridge_drag.is_none()
        {
            self.leave_delay_secs = Some(ISLAND_LEAVE_DELAY_SECS);
            return true;
        }
        was_hovering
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
        if !res.structure_changed {
            tx.live_only();
        }
        tx.wake_after(Duration::ZERO);
    } else if let Some(rem) = res.next_wake_secs {
        if !res.structure_changed {
            tx.live_only();
        }
        tx.wake_at(now + f64::from(rem).max(1.0 / 360.0));
    } else {
        if !res.structure_changed {
            tx.live_only();
        }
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
