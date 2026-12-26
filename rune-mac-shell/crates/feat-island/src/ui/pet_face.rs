//! Pure-vector animated Nano Pet expression ("灵动表情") state machine sitting on the left of
//! the compact NanoIsland capsule (and top of vertical rails).
//!
//! Supports 14 expressive moods (`Awake`, `Curious`, `Waking`, `Happy`, `Wink`, `Satisfied`,
//! `Celebrate`, `NewMessage`, `Music` with 3 singing sub-poses, `Focused`, `Busy`, `Worried`,
//! `Dozing`, `Sleeping`), smooth 2D pointer gaze tracking, idle sleep + staggered-eye wake-up,
//! strict 0-FPS idle between gentle periodic blinks, and full `Reduce Motion` compatibility.

use macos_kit::Spring1D;
use shell_island_core::{IslandAlertKind, IslandHubSnapshot};

use super::state::{IslandPhase, NanoIslandState};

/// Total duration (seconds) of a single natural blink.
const PET_BLINK_DURATION_SECS: f32 = 0.18;
/// Idle interval (seconds) between gentle periodic blinks (`> 8.0 s` overflow rotation cadence).
const PET_BLINK_INTERVAL_SECS: f32 = 9.0;
/// Duration (seconds) of a single poke happy reaction.
const PET_HAPPY_DURATION_SECS: f32 = 1.8;
/// Duration (seconds) of a combo-poke playful wink reaction.
const PET_WINK_DURATION_SECS: f32 = 1.6;
/// Window (seconds) during which a second poke triggers a playful [`PetMood::Wink`].
const PET_POKE_COMBO_WINDOW_SECS: f32 = 3.5;
/// Duration (seconds) of the water-logged satisfied reaction.
const PET_SATISFIED_DURATION_SECS: f32 = 2.0;
/// Duration (seconds) of the AI Agent completion celebration heart reaction.
const PET_CELEBRATE_DURATION_SECS: f32 = 2.6;
/// Duration (seconds) of the incoming IM message alert reaction.
const PET_NEW_MESSAGE_DURATION_SECS: f32 = 2.4;
/// Duration (seconds) of the staggered-eye wake-up animation from dozing/sleeping.
const PET_WAKING_DURATION_SECS: f32 = 0.55;
/// Idle seconds in `Awake` before entering [`PetMood::Dozing`].
pub(crate) const PET_DOZE_IDLE_SECS: f32 = 120.0;
/// Idle seconds in `Awake`/`Dozing` before entering [`PetMood::Sleeping`].
pub(crate) const PET_SLEEP_IDLE_SECS: f32 = 240.0;
/// Seconds per sub-pose while grooving in [`PetMood::Music`].
const PET_MUSIC_POSE_PERIOD_SECS: f32 = 10.0;

/// Expressive mood rendered by the compact Nano Pet face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetMood {
    #[default]
    Awake,
    Curious,
    Waking,
    Happy,
    Wink,
    Satisfied,
    Celebrate,
    NewMessage,
    Music,
    Focused,
    Busy,
    Worried,
    Dozing,
    Sleeping,
}

/// Sub-pose cycled gently during [`PetMood::Music`] playback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetMusicPose {
    #[default]
    Groove,
    Hum,
    Sparkle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PetReaction {
    mood: PetMood,
    rem_secs: f32,
    age: f32,
}

/// Deterministic vector animation state for the compact Nano Pet face.
#[derive(Clone, Debug)]
pub(crate) struct PetFaceState {
    pub mood: PetMood,
    pub(crate) left_h: Spring1D,
    pub(crate) right_h: Spring1D,
    pub(crate) left_dy: Spring1D,
    pub(crate) right_dy: Spring1D,
    pub(crate) gaze_x: Spring1D,
    pub(crate) gaze_y: Spring1D,
    reaction: Option<PetReaction>,
    poke_combo_rem: f32,
    music_age: f32,
    idle_secs: f32,
    pointer_gaze: Option<[f32; 2]>,
    blink_elapsed: f32,
    blinking: bool,
    pub blink_cooldown_secs: Option<f32>,
    was_hovered: bool,
    observed_im_total: Option<u32>,
    observed_alert_id: Option<String>,
}

impl Default for PetFaceState {
    fn default() -> Self {
        Self {
            mood: PetMood::Awake,
            left_h: Spring1D::from_apple(8.2, 0.22, 0.78).dip(),
            right_h: Spring1D::from_apple(8.2, 0.22, 0.78).dip(),
            left_dy: Spring1D::from_apple(0.0, 0.22, 0.80).dip(),
            right_dy: Spring1D::from_apple(0.0, 0.22, 0.80).dip(),
            gaze_x: Spring1D::from_apple(0.0, 0.22, 0.82).dip(),
            gaze_y: Spring1D::from_apple(0.0, 0.22, 0.82).dip(),
            reaction: None,
            poke_combo_rem: 0.0,
            music_age: 0.0,
            idle_secs: 0.0,
            pointer_gaze: None,
            blink_elapsed: PET_BLINK_DURATION_SECS,
            blinking: false,
            blink_cooldown_secs: None,
            was_hovered: false,
            observed_im_total: None,
            observed_alert_id: None,
        }
    }
}

/// Snapshot of live NanoIsland telemetry consumed by [`PetFaceState::step`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct PetContext {
    pub visible: bool,
    pub has_live_activity_feed: bool,
    pub pointer_inside: bool,
    pub media_playing: bool,
    pub focus_active: bool,
    pub busy_progress: Option<f32>,
    pub worried: bool,
    pub drag_lift: f32,
    pub reduce_motion: bool,
}

impl PetFaceState {
    /// Starts a transient expressive reaction, resetting idle sleep progress.
    fn start_reaction(&mut self, mood: PetMood, duration: f32, reduce_motion: bool) {
        self.reaction = Some(PetReaction {
            mood,
            rem_secs: duration,
            age: 0.0,
        });
        self.idle_secs = 0.0;
        self.blinking = false;
        self.mood = mood;
        if reduce_motion {
            let (lh, rh, ldy, rdy, gx, gy) = Self::pose_for_mood(mood, PetMusicPose::Groove);
            self.left_h.snap(lh);
            self.right_h.snap(rh);
            self.left_dy.snap(ldy);
            self.right_dy.snap(rdy);
            self.gaze_x.snap(gx);
            self.gaze_y.snap(gy);
        }
    }

    /// Interactive poke on the pet face: first poke triggers [`PetMood::Happy`], a follow-up poke
    /// within [`PET_POKE_COMBO_WINDOW_SECS`] triggers a playful [`PetMood::Wink`].
    pub(crate) fn poke(&mut self, reduce_motion: bool) {
        let do_wink = self.poke_combo_rem > 0.0 && self.mood != PetMood::Wink;
        if do_wink {
            self.poke_combo_rem = 0.0;
            self.start_reaction(PetMood::Wink, PET_WINK_DURATION_SECS, reduce_motion);
        } else {
            self.poke_combo_rem = PET_POKE_COMBO_WINDOW_SECS;
            self.start_reaction(PetMood::Happy, PET_HAPPY_DURATION_SECS, reduce_motion);
        }
    }

    /// Triggers a satisfied water-logged reaction with a crisp sky-blue droplet badge.
    pub(crate) fn trigger_satisfied(&mut self, reduce_motion: bool) {
        self.start_reaction(PetMood::Satisfied, PET_SATISFIED_DURATION_SECS, reduce_motion);
    }

    /// Triggers an AI Agent completion celebration reaction with heart + twin sparkles.
    pub(crate) fn trigger_celebrate(&mut self, reduce_motion: bool) {
        self.start_reaction(PetMood::Celebrate, PET_CELEBRATE_DURATION_SECS, reduce_motion);
    }

    /// Triggers a lively incoming IM message glance toward the right IM side-wing + bubble badge.
    pub(crate) fn trigger_new_message(&mut self, reduce_motion: bool) {
        self.start_reaction(
            PetMood::NewMessage,
            PET_NEW_MESSAGE_DURATION_SECS,
            reduce_motion,
        );
    }

    /// Observes a newly pushed [`IslandHubSnapshot`] to fire [`PetMood::Celebrate`] on new
    /// `AiAgentDone` alerts and [`PetMood::NewMessage`] on incoming IM unreads / `ImMessage`.
    pub(crate) fn observe_snapshot(
        &mut self,
        snapshot: &IslandHubSnapshot,
        im_total: u32,
        reduce_motion: bool,
    ) {
        let next_alert_id = snapshot.active_alert.as_ref().map(|a| a.id.clone());
        let is_initial = self.observed_im_total.is_none();
        let prev_im = self.observed_im_total.unwrap_or(im_total);
        let alert_changed = !is_initial && next_alert_id != self.observed_alert_id;
        self.observed_im_total = Some(im_total);
        self.observed_alert_id = next_alert_id;
        if is_initial {
            return;
        }
        if alert_changed && let Some(alert) = &snapshot.active_alert {
            match alert.kind {
                IslandAlertKind::AiAgentDone => {
                    self.trigger_celebrate(reduce_motion);
                    return;
                }
                IslandAlertKind::ImMessage => {
                    self.trigger_new_message(reduce_motion);
                    return;
                }
                _ => {}
            }
        }
        if im_total > prev_im {
            self.trigger_new_message(reduce_motion);
        }
    }

    /// Updates smooth 2D pointer gaze from coordinates relative to the pet face anchor (DIP).
    pub(crate) fn set_pointer_delta(&mut self, dx: f32, dy: f32, reduce_motion: bool) {
        if reduce_motion || !dx.is_finite() || !dy.is_finite() {
            self.pointer_gaze = None;
            return;
        }
        let gx = ((dx / (dx.abs() + 90.0)) * 2.5).clamp(-2.5, 2.5);
        let gy = ((dy / (dy.abs() + 42.0)) * 1.5).clamp(-1.5, 1.5);
        self.pointer_gaze = Some([gx, gy]);
        self.idle_secs = 0.0;
    }

    /// Triggers a single natural blink immediately (skipped under `reduce_motion`).
    pub(crate) fn trigger_blink(&mut self, reduce_motion: bool) {
        if reduce_motion {
            self.blinking = false;
            return;
        }
        self.blinking = true;
        self.blink_elapsed = 0.0;
    }

    /// Current music sub-pose cycled cleanly during [`PetMood::Music`].
    #[inline]
    pub(crate) fn music_pose(&self) -> PetMusicPose {
        let idx = ((self.music_age / PET_MUSIC_POSE_PERIOD_SECS).floor() as usize) % 3;
        match idx {
            0 => PetMusicPose::Groove,
            1 => PetMusicPose::Hum,
            _ => PetMusicPose::Sparkle,
        }
    }

    /// Age (seconds) of the current transient reaction (`0.0` when none).
    #[inline]
    pub(crate) fn reaction_age(&self) -> f32 {
        self.reaction.map_or(0.0, |r| r.age)
    }

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.blinking
            || self.reaction.is_some()
            || self.left_h.is_animating()
            || self.right_h.is_animating()
            || self.left_dy.is_animating()
            || self.right_dy.is_animating()
            || self.gaze_x.is_animating()
            || self.gaze_y.is_animating()
    }

    #[inline]
    pub(crate) fn next_wake_secs(&self) -> Option<f32> {
        if self.is_animating() {
            return None;
        }
        let mut best = self.blink_cooldown_secs.filter(|v| v.is_finite() && *v > 0.0);
        let sleep_rem = match self.mood {
            PetMood::Awake if self.blink_cooldown_secs.is_some() => {
                Some((PET_DOZE_IDLE_SECS - self.idle_secs).max(0.5))
            }
            PetMood::Dozing => Some((PET_SLEEP_IDLE_SECS - self.idle_secs).max(0.5)),
            _ => None,
        };
        if let Some(rem) = sleep_rem {
            best = Some(best.map_or(rem, |cur| cur.min(rem)));
        }
        best
    }

    #[inline]
    fn base_mood_for_context(&self, ctx: PetContext) -> PetMood {
        if ctx.worried {
            PetMood::Worried
        } else if ctx.pointer_inside && ctx.visible {
            PetMood::Curious
        } else if ctx.media_playing {
            PetMood::Music
        } else if ctx.focus_active {
            PetMood::Focused
        } else if ctx.busy_progress.is_some() {
            PetMood::Busy
        } else if self.idle_secs >= PET_SLEEP_IDLE_SECS {
            PetMood::Sleeping
        } else if self.idle_secs >= PET_DOZE_IDLE_SECS {
            PetMood::Dozing
        } else {
            PetMood::Awake
        }
    }

    #[inline]
    fn mood_for_context(&self, ctx: PetContext) -> PetMood {
        if let Some(r) = self.reaction {
            r.mood
        } else {
            self.base_mood_for_context(ctx)
        }
    }

    #[inline]
    fn pose_for_mood(mood: PetMood, music_pose: PetMusicPose) -> (f32, f32, f32, f32, f32, f32) {
        match mood {
            PetMood::Awake => (8.2, 8.2, 0.0, 0.0, 0.0, 0.0),
            PetMood::Curious => (9.2, 10.0, 0.45, -0.50, 1.15, 0.0),
            PetMood::Waking => (8.2, 8.2, 0.0, 0.0, 0.0, 0.0),
            PetMood::Happy | PetMood::Satisfied | PetMood::Celebrate => {
                (5.2, 5.2, -0.35, -0.35, 0.0, 0.0)
            }
            PetMood::Wink => (8.6, 5.2, -0.20, -0.35, 0.35, 0.0),
            PetMood::NewMessage => (9.4, 9.8, -0.25, -0.35, 2.0, -0.35),
            PetMood::Music => match music_pose {
                PetMusicPose::Groove => (6.4, 6.4, 0.45, 0.45, 0.0, 0.0),
                PetMusicPose::Hum => (5.2, 5.2, 0.25, 0.25, 0.0, 0.0),
                PetMusicPose::Sparkle => (7.8, 7.2, 0.20, -0.20, 0.45, -0.15),
            },
            PetMood::Focused => (5.2, 5.2, 0.30, 0.30, 0.0, 0.0),
            PetMood::Busy => (5.8, 5.8, 0.20, 0.20, 0.0, 0.15),
            PetMood::Worried => (6.8, 5.0, 0.25, 0.85, -0.60, 0.15),
            PetMood::Dozing => (3.0, 3.0, 1.35, 1.35, 0.0, 0.40),
            PetMood::Sleeping => (2.0, 2.0, 1.45, 1.45, 0.0, 0.40),
        }
    }

    /// Snaps mood and eye springs immediately to the resting pose for `ctx` (used on initial
    /// layout snap and headless snapshots so idle state starts strictly at 0-FPS).
    pub(crate) fn snap_to_context(&mut self, ctx: PetContext) {
        self.mood = self.mood_for_context(ctx);
        let (lh, rh, ldy, rdy, gx, gy) = Self::pose_for_mood(self.mood, self.music_pose());
        self.left_h.snap(lh);
        self.right_h.snap(rh);
        self.left_dy.snap(ldy);
        self.right_dy.snap(rdy);
        self.gaze_x.snap(gx);
        self.gaze_y.snap(gy);
        self.blinking = false;
    }

    /// Advances eye springs, reactions, idle sleep progression, music sub-poses, and gentle
    /// periodic blinking. Returns `(needs_frame, structure_changed)`.
    pub(crate) fn step(
        &mut self,
        ctx: PetContext,
        timer_dt: f32,
        spring_dt: f32,
    ) -> (bool, bool) {
        let mut changed = false;
        let wall = timer_dt.max(0.0);
        let anim = spring_dt.max(0.0);

        if self.poke_combo_rem > 0.0 {
            self.poke_combo_rem = (self.poke_combo_rem - wall).max(0.0);
        }

        if let Some(mut r) = self.reaction {
            r.rem_secs = (r.rem_secs - wall).max(0.0);
            r.age += anim;
            changed = true;
            self.reaction = (r.rem_secs > 0.0).then_some(r);
        }

        // Gentle blink when pointer leaves the compact island back to rest.
        if self.was_hovered && !ctx.pointer_inside && ctx.visible && !ctx.reduce_motion {
            self.trigger_blink(false);
        }
        if !ctx.pointer_inside {
            self.pointer_gaze = None;
        }
        self.was_hovered = ctx.pointer_inside && ctx.visible;

        // Track continuous idle time only when visible in calm awake/dozing state.
        let calm_idle = ctx.visible
            && ctx.has_live_activity_feed
            && self.reaction.is_none()
            && !ctx.pointer_inside
            && !ctx.media_playing
            && !ctx.focus_active
            && ctx.busy_progress.is_none()
            && !ctx.worried;
        let was_resting = matches!(self.mood, PetMood::Dozing | PetMood::Sleeping);
        if calm_idle {
            self.idle_secs = (self.idle_secs + wall).min(PET_SLEEP_IDLE_SECS + 1.0);
        } else if self.reaction.is_none() {
            self.idle_secs = 0.0;
            if was_resting && ctx.visible && !ctx.reduce_motion {
                self.start_reaction(PetMood::Waking, PET_WAKING_DURATION_SECS, false);
                changed = true;
            }
        }

        let next_mood = self.mood_for_context(ctx);
        if next_mood != self.mood {
            self.mood = next_mood;
            changed = true;
        }

        if self.mood == PetMood::Music && ctx.visible && !ctx.reduce_motion {
            let prev_pose = self.music_pose();
            self.music_age += anim;
            if self.music_pose() != prev_pose {
                changed = true;
            }
        } else if self.mood != PetMood::Music {
            self.music_age = 0.0;
        }

        let (mut lh, mut rh, mut ldy, mut rdy, mut gx, mut gy) =
            Self::pose_for_mood(self.mood, self.music_pose());

        // Staggered-eye wake-up curve (left eye opens slightly before right eye).
        if let Some(r) = self.reaction
            && r.mood == PetMood::Waking
        {
            let l_u = smoothstep(0.04, 0.34, r.age);
            let r_u = smoothstep(0.18, 0.50, r.age);
            lh = 1.8 + 6.4 * l_u;
            rh = 1.8 + 6.4 * r_u;
            ldy = (1.0 - l_u) * 1.1;
            rdy = (1.0 - r_u) * 1.1;
            changed = true;
        }

        // Smooth 2D pointer gaze tracking while hovering / curious, or busy progress scan.
        if !ctx.reduce_motion {
            if let Some([pgx, pgy]) = self.pointer_gaze
                && matches!(
                    self.mood,
                    PetMood::Curious | PetMood::Awake | PetMood::Focused | PetMood::Busy
                )
            {
                gx = pgx;
                gy = pgy;
            } else if self.mood == PetMood::Busy
                && let Some(prog) = ctx.busy_progress
            {
                gx = ((prog.clamp(0.0, 1.0) - 0.5) * 2.6).clamp(-1.4, 1.4);
            }
            let drag_gaze = (ctx.drag_lift * 1.4).clamp(-1.8, 1.8);
            gx = (gx + drag_gaze).clamp(-2.5, 2.5);
        }

        self.left_h.set_target_with_motion(lh, ctx.reduce_motion);
        self.right_h.set_target_with_motion(rh, ctx.reduce_motion);
        self.left_dy.set_target_with_motion(ldy, ctx.reduce_motion);
        self.right_dy.set_target_with_motion(rdy, ctx.reduce_motion);
        self.gaze_x.set_target_with_motion(gx, ctx.reduce_motion);
        self.gaze_y.set_target_with_motion(gy, ctx.reduce_motion);

        for sp in [
            &mut self.left_h,
            &mut self.right_h,
            &mut self.left_dy,
            &mut self.right_dy,
            &mut self.gaze_x,
            &mut self.gaze_y,
        ] {
            if sp.is_animating() {
                let prev = sp.value();
                sp.step_with_motion(anim, ctx.reduce_motion);
                changed |= (sp.value() - prev).abs() > 0.02;
            }
        }

        // Gentle periodic blink on open-eye moods when visible with live data.
        let can_periodic_blink = ctx.visible
            && ctx.has_live_activity_feed
            && !ctx.reduce_motion
            && matches!(
                self.mood,
                PetMood::Awake
                    | PetMood::Curious
                    | PetMood::Focused
                    | PetMood::Busy
                    | PetMood::Worried
                    | PetMood::Dozing
            );
        if self.blinking {
            if ctx.reduce_motion || !ctx.visible {
                self.blinking = false;
            } else {
                self.blink_elapsed += anim;
                changed = true;
                if self.blink_elapsed >= PET_BLINK_DURATION_SECS {
                    self.blinking = false;
                    self.blink_cooldown_secs =
                        can_periodic_blink.then_some(PET_BLINK_INTERVAL_SECS);
                }
            }
        } else if can_periodic_blink {
            match self.blink_cooldown_secs.as_mut() {
                Some(rem) => {
                    *rem -= wall;
                    if *rem <= 0.0 {
                        self.trigger_blink(false);
                        self.blink_cooldown_secs = None;
                        changed = true;
                    }
                }
                None => {
                    self.blink_cooldown_secs = Some(PET_BLINK_INTERVAL_SECS);
                }
            }
        } else {
            self.blink_cooldown_secs = None;
        }

        (self.is_animating(), changed)
    }

    #[inline]
    pub(crate) fn blink_open_factor(&self, reduce_motion: bool) -> f32 {
        if reduce_motion || !self.blinking {
            return 1.0;
        }
        let u = (self.blink_elapsed / PET_BLINK_DURATION_SECS).clamp(0.0, 1.0);
        (1.0 - (u * std::f32::consts::PI).sin()).clamp(0.18, 1.0)
    }

    #[inline]
    pub(crate) fn bounce_offset_y(&self, s: &NanoIslandState) -> f32 {
        if s.reduce_motion {
            return 0.0;
        }
        let age = self.reaction_age();
        match self.mood {
            PetMood::Happy | PetMood::Celebrate => {
                -(age * 7.5).sin().abs() * 2.2 * (-age * 0.78).exp()
            }
            PetMood::Wink | PetMood::NewMessage => {
                -(age * 9.0).sin().abs() * 1.6 * (-age * 1.1).exp()
            }
            PetMood::Satisfied => (age * 7.2).sin() * 1.1 * (-age * 0.9).exp(),
            PetMood::Music => {
                let bass = s
                    .live_audio_levels
                    .map(|raw| s.fx.fft_filter.levels(raw)[0])
                    .unwrap_or(0.35);
                let groove = (s.waveform_phase * 1.35).sin();
                groove * (0.55 + bass * 0.65)
            }
            _ => 0.0,
        }
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates whether the Nano Pet has any warning/stress condition (low battery, high CPU,
/// or active camera privacy capture).
pub(crate) fn is_pet_worried(s: &NanoIslandState) -> bool {
    let low_bt = s
        .hub
        .devices
        .wireless_devices
        .iter()
        .any(|d| d.connected && (d.low_battery || d.battery_percent.is_some_and(|p| p <= 20)));
    let hot_cpu = s.hub.perf.cpu_percent.is_finite() && s.hub.perf.cpu_percent >= 85.0;
    let camera_active = s.hub.devices.privacy.camera_active;
    low_bt || hot_cpu || camera_active
}

/// Evaluates whether the compact resident Nano Pet face should currently be shown.
#[inline]
pub(crate) fn is_pet_slot_enabled(s: &NanoIslandState) -> bool {
    s.v2.show_resident_pet
        && s.has_any_v2_module()
        && !super::resident_bar::is_lyric_takeover_active(s)
}

/// Evaluates live context snapshot for [`PetFaceState::step`].
pub(crate) fn pet_context_for(s: &NanoIslandState) -> PetContext {
    let visible = is_pet_slot_enabled(s)
        && s.phase == IslandPhase::Compact
        && s.bridge_drag.is_none()
        && s.has_any_v2_module();
    let has_live_activity_feed = !s.hub.clock_text.trim().is_empty()
        || s.media.is_some()
        || !s.hub.focus_remaining_text.trim().is_empty()
        || !s.hub.weather_text.trim().is_empty()
        || !s.hub.live_activities.is_empty()
        || s.pointer_inside;
    let busy_progress = (!s.hub.live_activities.is_empty()).then(|| {
        let sum: f32 = s
            .hub
            .live_activities
            .iter()
            .map(|a| a.progress_01.clamp(0.0, 1.0))
            .sum();
        sum / s.hub.live_activities.len() as f32
    });
    PetContext {
        visible,
        has_live_activity_feed,
        pointer_inside: s.pointer_inside,
        media_playing: s.media.as_ref().is_some_and(|m| m.playing),
        focus_active: !s.hub.focus_remaining_text.trim().is_empty(),
        busy_progress,
        worried: is_pet_worried(s),
        drag_lift: s.fx.drag_physics.lift.value(),
        reduce_motion: s.reduce_motion,
    }
}

impl NanoIslandState {
    /// Interactive poke on the compact left-side Nano Pet expression (first poke smiles, quick
    /// follow-up poke triggers a playful wink).
    pub fn poke_pet_face(&mut self) {
        self.fx.pet.poke(self.reduce_motion);
    }

    /// Triggers the AI Agent completion celebration heart + sparkle expression.
    pub fn trigger_pet_celebrate(&mut self) {
        self.fx.pet.trigger_celebrate(self.reduce_motion);
    }

    /// Triggers the incoming IM message alert glance + chat bubble expression.
    pub fn trigger_pet_new_message(&mut self) {
        self.fx.pet.trigger_new_message(self.reduce_motion);
    }

    /// Triggers the satisfied water-logged expression with a sky-blue droplet badge.
    pub fn trigger_pet_satisfied(&mut self) {
        self.fx.pet.trigger_satisfied(self.reduce_motion);
    }

    /// Updates the Nano Pet's 2D eye gaze from a local pointer position `(x, y)` inside the
    /// primary shell (`shell_w × shell_h` DIP).
    pub fn set_pet_pointer_local(&mut self, x: f32, y: f32, shell_w: f32, shell_h: f32) {
        if self.phase != IslandPhase::Compact || !is_pet_slot_enabled(self) {
            return;
        }
        let vertical = self.config.dock_mode.is_vertical();
        let (ax, ay) = if vertical {
            (shell_w * 0.5, 22.0)
        } else {
            (26.0, shell_h * 0.5)
        };
        self.fx
            .pet
            .set_pointer_delta(x - ax, y - ay, self.reduce_motion);
    }

    /// Returns the current [`PetMood`] rendered by the compact Nano Pet face.
    #[inline]
    pub fn pet_mood(&self) -> PetMood {
        self.fx.pet.mood
    }
}

#[cfg(test)]
mod tests {
    use shell_island_core::{
        DailyAction, ImAppKind, ImUnreadEntry, IslandAction, IslandAlertBanner, IslandAlertKind,
        IslandHubSnapshot, LiveActivityEntry, LiveActivityKind,
    };

    use super::*;
    use crate::ui::{
        IslandMediaActivity, NanoIslandConfig, NanoIslandV2Config, nano_island_window_view,
    };

    fn make_active_state() -> NanoIslandState {
        let mut s = NanoIslandState::new(NanoIslandConfig::default());
        s.set_v2_config(NanoIslandV2Config::all_enabled());
        s.hub.clock_text = "14:28".into();
        let (cw, ch) = s.fixed_canvas_size_dip();
        s.canvas_size_dip = (cw, ch);
        s.sync_compact_width_target(true);
        s
    }

    #[test]
    fn pet_reacts_to_im_messages_ai_done_water_combo_wink_and_busy() {
        let mut s = make_active_state();
        let (cw, ch) = s.canvas_size_dip;

        // Baseline snapshot seeds observed IM count without spuriously triggering NewMessage.
        let base = IslandHubSnapshot {
            clock_text: "14:28".into(),
            ..Default::default()
        };
        s.set_hub_snapshot(base.clone());
        assert_eq!(s.pet_mood(), PetMood::Awake);

        // 1. Incoming IM unread triggers NewMessage with chat bubble and rightward glance.
        let mut with_im = base.clone();
        with_im.devices.im_unreads.push(ImUnreadEntry {
            id: "wx-1".into(),
            app: ImAppKind::WeChat,
            account_label: "WeChat".into(),
            preview_text: Some("Alice: Hi!".into()),
            unread_count: 2,
            target_hwnd: 0,
        });
        s.set_hub_snapshot(with_im.clone());
        let _ = s.step(0.12);
        assert_eq!(s.pet_mood(), PetMood::NewMessage);
        assert!(s.fx.pet.gaze_x.value() > 0.5);
        {
            let mut rt = rune::Runtime::new(
                s.clone(),
                nano_island_window_view,
                (cw, ch),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            assert!(rt.find("island-pet-im-bubble").is_some());
        }

        // 2. AI Agent Done alert triggers Celebrate with heart + twin sparkle.
        let mut with_ai_done = with_im;
        with_ai_done.active_alert = Some(IslandAlertBanner {
            id: "ai-done-1".into(),
            kind: IslandAlertKind::AiAgentDone,
            title: "Done".into(),
            body: "All green".into(),
            action_label: None,
            action_payload: None,
            ttl_secs: 10,
        });
        s.set_hub_snapshot(with_ai_done);
        let _ = s.step(0.05);
        assert_eq!(s.pet_mood(), PetMood::Celebrate);
        {
            let mut rt = rune::Runtime::new(
                s.clone(),
                nano_island_window_view,
                (cw, ch),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            assert!(rt.find("island-pet-heart").is_some());
            assert!(rt.find("island-pet-celebrate-star-l").is_some());
        }

        // 3. Logging water triggers Satisfied with sky-blue water droplet.
        s.dispatch_hub_action(IslandAction::Daily(DailyAction::LogWater(250)));
        let _ = s.step(0.05);
        assert_eq!(s.pet_mood(), PetMood::Satisfied);
        {
            let mut rt = rune::Runtime::new(
                s.clone(),
                nano_island_window_view,
                (cw, ch),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            assert!(rt.find("island-pet-water-drop").is_some());
        }

        // 4. First poke -> Happy, quick follow-up poke -> playful Wink + star.
        s.poke_pet_face();
        assert_eq!(s.pet_mood(), PetMood::Happy);
        s.poke_pet_face();
        let _ = s.step(0.05);
        assert_eq!(s.pet_mood(), PetMood::Wink);
        {
            let mut rt = rune::Runtime::new(
                s.clone(),
                nano_island_window_view,
                (cw, ch),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            assert!(rt.find("island-pet-wink-r").is_some());
            assert!(rt.find("island-pet-wink-star").is_some());
        }

        // 5. After reaction expires, an active LiveActivity shows Busy mood.
        s.hub.live_activities.push(LiveActivityEntry {
            task_id: "zip-1".into(),
            kind: LiveActivityKind::Archive,
            title: "Zip".into(),
            detail: String::new(),
            progress_01: 0.8,
            cancellable: false,
        });
        let _ = s.step(3.0);
        assert_eq!(s.pet_mood(), PetMood::Busy);
    }

    #[test]
    fn pet_dozes_sleeps_at_zero_fps_wakes_staggered_tracks_pointer_and_cycles_music() {
        let mut s = make_active_state();
        let (cw, ch) = s.canvas_size_dip;

        // Advance past 120 s -> Dozing, then past 240 s -> Sleeping.
        let _ = s.step(PET_DOZE_IDLE_SECS + 1.0);
        assert_eq!(s.pet_mood(), PetMood::Dozing);
        let _ = s.step(PET_SLEEP_IDLE_SECS);
        assert_eq!(s.pet_mood(), PetMood::Sleeping);

        // Settle sleeping eye springs and confirm strict 0-FPS idle while asleep.
        for _ in 0..90 {
            if !s.step(1.0 / 60.0).needs_frame {
                break;
            }
        }
        let asleep_idle = s.step(1.0 / 60.0);
        assert!(!asleep_idle.needs_frame, "sleeping pet must settle to 0 FPS");
        assert!(asleep_idle.next_wake_secs.is_none());
        {
            let mut rt = rune::Runtime::new(
                s.clone(),
                nano_island_window_view,
                (cw, ch),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            assert!(rt.find("island-pet-sleep-l").is_some());
            assert!(rt.find("island-pet-sleep-z").is_some());
        }

        // Hover wakes sleeping pet through staggered Waking -> Curious with 2D pointer gaze.
        s.pointer_inside = true;
        s.set_pet_pointer_local(220.0, 34.0, 260.0, 36.0);
        let _ = s.step(0.16);
        assert_eq!(s.pet_mood(), PetMood::Waking);
        let _ = s.step(0.6);
        assert_eq!(s.pet_mood(), PetMood::Curious);
        for _ in 0..40 {
            let _ = s.step(1.0 / 60.0);
        }
        assert!(s.fx.pet.gaze_x.value() > 0.8);
        assert!(s.fx.pet.gaze_y.value() > 0.2);

        // Music cycles through Groove -> Hum -> Sparkle poses cleanly.
        s.pointer_inside = false;
        s.set_media(Some(IslandMediaActivity {
            playing: true,
            title: "Jazz".into(),
            ..Default::default()
        }));
        let _ = s.step(0.05);
        assert_eq!(s.pet_mood(), PetMood::Music);
        assert_eq!(s.fx.pet.music_pose(), PetMusicPose::Groove);
        for _ in 0..350 {
            let _ = s.step(1.0 / 30.0);
        }
        assert_eq!(s.fx.pet.music_pose(), PetMusicPose::Hum);
        for _ in 0..350 {
            let _ = s.step(1.0 / 30.0);
        }
        assert_eq!(s.fx.pet.music_pose(), PetMusicPose::Sparkle);
    }
}
