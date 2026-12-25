//! Pure-vector animated Nano Pet expression ("灵动表情") sitting on the left of the compact
//! NanoIsland capsule (and top of vertical rails).
//!
//! Zero raster images (`Gate 24` compliant), zero `unsafe`, zero hardcoded colors (all hues come
//! from [`IslandPalette`]), strict 0-FPS idle between gentle periodic blinks, and full
//! `Reduce Motion` / Light / Dark / Reduce Transparency support.

use std::time::Duration;

use macos_kit::Spring1D;
use rune::{Color, El, Spring, el};
use shell_ui::colors::IslandPalette;

use super::host_handlers::{island_main_drag, island_press};
use super::motion_effects::apply_island_pill_press;
use super::state::{IslandPhase, NanoIslandState};

/// Total duration (seconds) of a single natural blink.
const PET_BLINK_DURATION_SECS: f32 = 0.18;
/// Idle interval (seconds) between gentle periodic blinks (`> 8.0 s` overflow rotation cadence).
const PET_BLINK_INTERVAL_SECS: f32 = 9.0;
/// Duration (seconds) of the interactive poke/celebration happy reaction.
const PET_HAPPY_DURATION_SECS: f32 = 1.8;

/// Expressive mood rendered by the compact Nano Pet face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetMood {
    #[default]
    Awake,
    Curious,
    Happy,
    Music,
    Focused,
    Worried,
}

/// Deterministic vector animation state for the compact Nano Pet face.
#[derive(Clone, Debug)]
pub(crate) struct PetFaceState {
    pub mood: PetMood,
    left_h: Spring1D,
    right_h: Spring1D,
    left_dy: Spring1D,
    right_dy: Spring1D,
    gaze_x: Spring1D,
    happy_rem_secs: f32,
    happy_age: f32,
    blink_elapsed: f32,
    blinking: bool,
    pub blink_cooldown_secs: Option<f32>,
    was_hovered: bool,
}

impl Default for PetFaceState {
    fn default() -> Self {
        Self {
            mood: PetMood::Awake,
            left_h: Spring1D::from_apple(8.2, 0.22, 0.78).dip(),
            right_h: Spring1D::from_apple(8.2, 0.22, 0.78).dip(),
            left_dy: Spring1D::from_apple(0.0, 0.22, 0.80).dip(),
            right_dy: Spring1D::from_apple(0.0, 0.22, 0.80).dip(),
            gaze_x: Spring1D::from_apple(0.0, 0.24, 0.82).dip(),
            happy_rem_secs: 0.0,
            happy_age: 0.0,
            blink_elapsed: PET_BLINK_DURATION_SECS,
            blinking: false,
            blink_cooldown_secs: None,
            was_hovered: false,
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
    pub worried: bool,
    pub drag_lift: f32,
    pub reduce_motion: bool,
}

impl PetFaceState {
    /// Triggers a playful happy smile + cheek blush + gentle bounce reaction.
    pub(crate) fn trigger_happy(&mut self, reduce_motion: bool) {
        self.happy_rem_secs = PET_HAPPY_DURATION_SECS;
        self.happy_age = 0.0;
        self.blinking = false;
        self.mood = PetMood::Happy;
        if reduce_motion {
            self.left_h.snap(3.4);
            self.right_h.snap(3.4);
            self.left_dy.snap(0.0);
            self.right_dy.snap(0.0);
            self.gaze_x.snap(0.0);
        }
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

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.blinking
            || self.happy_rem_secs > 0.0
            || self.left_h.is_animating()
            || self.right_h.is_animating()
            || self.left_dy.is_animating()
            || self.right_dy.is_animating()
            || self.gaze_x.is_animating()
    }

    #[inline]
    pub(crate) fn next_wake_secs(&self) -> Option<f32> {
        if self.is_animating() {
            return None;
        }
        self.blink_cooldown_secs.filter(|v| v.is_finite() && *v > 0.0)
    }

    #[inline]
    fn mood_for_context(&self, ctx: PetContext) -> PetMood {
        if self.happy_rem_secs > 0.0 {
            PetMood::Happy
        } else if ctx.worried {
            PetMood::Worried
        } else if ctx.pointer_inside && ctx.visible {
            PetMood::Curious
        } else if ctx.media_playing {
            PetMood::Music
        } else if ctx.focus_active {
            PetMood::Focused
        } else {
            PetMood::Awake
        }
    }

    #[inline]
    fn pose_for_mood(mood: PetMood) -> (f32, f32, f32, f32, f32) {
        match mood {
            PetMood::Awake => (8.2, 8.2, 0.0, 0.0, 0.0),
            PetMood::Curious => (9.2, 10.0, 0.55, -0.55, 1.4),
            PetMood::Happy => (5.2, 5.2, -0.35, -0.35, 0.0),
            PetMood::Music => (6.4, 6.4, 0.45, 0.45, 0.0),
            PetMood::Focused => (5.2, 5.2, 0.3, 0.3, 0.0),
            PetMood::Worried => (6.8, 5.0, 0.25, 0.85, -0.6),
        }
    }

    /// Snaps mood and eye springs immediately to the resting pose for `ctx` (used on initial
    /// layout snap and headless snapshots so idle state starts strictly at 0-FPS).
    pub(crate) fn snap_to_context(&mut self, ctx: PetContext) {
        self.mood = self.mood_for_context(ctx);
        let (lh, rh, ldy, rdy, gx) = Self::pose_for_mood(self.mood);
        self.left_h.snap(lh);
        self.right_h.snap(rh);
        self.left_dy.snap(ldy);
        self.right_dy.snap(rdy);
        self.gaze_x.snap(gx);
        self.blinking = false;
    }

    /// Advances eye springs, happy reaction countdown, and gentle idle blinking.
    /// Returns `(needs_frame, structure_changed)`.
    pub(crate) fn step(
        &mut self,
        ctx: PetContext,
        timer_dt: f32,
        spring_dt: f32,
    ) -> (bool, bool) {
        let mut changed = false;

        if self.happy_rem_secs > 0.0 {
            self.happy_rem_secs = (self.happy_rem_secs - timer_dt).max(0.0);
            self.happy_age += spring_dt.max(0.0);
            changed = true;
        }

        // Gentle blink when pointer leaves the compact island back to Awake.
        if self.was_hovered && !ctx.pointer_inside && ctx.visible && !ctx.reduce_motion {
            self.trigger_blink(false);
        }
        self.was_hovered = ctx.pointer_inside && ctx.visible;

        let next_mood = self.mood_for_context(ctx);
        if next_mood != self.mood {
            self.mood = next_mood;
            changed = true;
        }

        let (lh, rh, ldy, rdy, gx) = Self::pose_for_mood(self.mood);
        let drag_gaze = if ctx.reduce_motion {
            0.0
        } else {
            (ctx.drag_lift * 1.4).clamp(-1.8, 1.8)
        };
        self.left_h.set_target_with_motion(lh, ctx.reduce_motion);
        self.right_h.set_target_with_motion(rh, ctx.reduce_motion);
        self.left_dy.set_target_with_motion(ldy, ctx.reduce_motion);
        self.right_dy.set_target_with_motion(rdy, ctx.reduce_motion);
        self.gaze_x
            .set_target_with_motion(gx + drag_gaze, ctx.reduce_motion);

        for sp in [
            &mut self.left_h,
            &mut self.right_h,
            &mut self.left_dy,
            &mut self.right_dy,
            &mut self.gaze_x,
        ] {
            if sp.is_animating() {
                let prev = sp.value();
                sp.step_with_motion(spring_dt, ctx.reduce_motion);
                changed |= (sp.value() - prev).abs() > 0.02;
            }
        }

        // Advance active blink or arm the gentle 9s idle blink timer when visible with live data.
        let can_periodic_blink = ctx.visible
            && ctx.has_live_activity_feed
            && !ctx.reduce_motion
            && matches!(
                self.mood,
                PetMood::Awake | PetMood::Curious | PetMood::Focused | PetMood::Worried
            );
        if self.blinking {
            if ctx.reduce_motion || !ctx.visible {
                self.blinking = false;
            } else {
                self.blink_elapsed += spring_dt.max(0.0);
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
                    *rem -= timer_dt;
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
    fn blink_open_factor(&self, reduce_motion: bool) -> f32 {
        if reduce_motion || !self.blinking {
            return 1.0;
        }
        let u = (self.blink_elapsed / PET_BLINK_DURATION_SECS).clamp(0.0, 1.0);
        (1.0 - (u * std::f32::consts::PI).sin()).clamp(0.18, 1.0)
    }

    #[inline]
    fn bounce_offset_y(&self, s: &NanoIslandState) -> f32 {
        if s.reduce_motion {
            return 0.0;
        }
        match self.mood {
            PetMood::Happy => {
                -(self.happy_age * 7.5).sin().abs() * 2.1 * (-self.happy_age * 0.85).exp()
            }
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
    s.v2.show_resident_pet && s.has_any_v2_module() && !super::resident_bar::is_lyric_takeover_active(s)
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
        || s.pointer_inside;
    PetContext {
        visible,
        has_live_activity_feed,
        pointer_inside: s.pointer_inside,
        media_playing: s.media.as_ref().is_some_and(|m| m.playing),
        focus_active: !s.hub.focus_remaining_text.trim().is_empty(),
        worried: is_pet_worried(s),
        drag_lift: s.fx.drag_physics.lift.value(),
        reduce_motion: s.reduce_motion,
    }
}

/// Renders a single crescent smile-eye built from five tightly overlapping round dots so it stays
/// crisp over translucent Liquid Glass surfaces without needing an opaque background cutout.
fn render_smile_eye(
    key_prefix: &'static str,
    cx: f32,
    cy: f32,
    color: Color,
) -> El {
    let r = 2.15;
    el().key(key_prefix)
        .absolute(cx - 4.1, cy - 3.0)
        .size(8.2, 6.0)
        .motion(Spring::NONE)
        .child(
            el().absolute(0.0, 2.7)
                .size(r, r)
                .radius(r * 0.5)
                .fill(color),
        )
        .child(
            el().absolute(1.5, 1.1)
                .size(r, r)
                .radius(r * 0.5)
                .fill(color),
        )
        .child(
            el().absolute(3.05, 0.35)
                .size(r, r)
                .radius(r * 0.5)
                .fill(color),
        )
        .child(
            el().absolute(4.6, 1.1)
                .size(r, r)
                .radius(r * 0.5)
                .fill(color),
        )
        .child(
            el().absolute(6.05, 2.7)
                .size(r, r)
                .radius(r * 0.5)
                .fill(color),
        )
}

/// Renders the pure-vector animated Nano Pet face (`28 × 24 DIP` horizontal, `32 × 24 DIP`
/// vertical). Clicking pokes the pet to trigger a happy smile + blush bounce reaction.
pub(crate) fn render_pet_face_slot(
    s: &NanoIslandState,
    label: &'static str,
    palette: &IslandPalette,
    vertical: bool,
) -> El {
    let pet = &s.fx.pet;
    let w = if vertical { 32.0 } else { 28.0 };
    let h = 24.0;
    let cx = w * 0.5;
    let cy = h * 0.5 + pet.bounce_offset_y(s);
    let gx = if s.reduce_motion {
        0.0
    } else {
        pet.gaze_x.value().clamp(-2.2, 2.2)
    };
    let open = pet.blink_open_factor(s.reduce_motion);
    let ink = palette.text_primary;

    let mut canvas = el()
        .key(if vertical {
            "island-vpet-canvas"
        } else {
            "island-pet-canvas"
        })
        .size(w, h)
        .motion(Spring::NONE);

    // Music headphones accent on left/right flanks + sleek headband when playing.
    if pet.mood == PetMood::Music {
        let hp = palette.accent_media;
        canvas = canvas
            .child(
                el().key("island-pet-hp-l")
                    .absolute(cx - 12.6, cy - 3.6)
                    .size(2.4, 8.0)
                    .radius(1.2)
                    .fill(hp.alpha(0.94))
                    .motion(Spring::NONE),
            )
            .child(
                el().key("island-pet-hp-r")
                    .absolute(cx + 10.2, cy - 3.6)
                    .size(2.4, 8.0)
                    .radius(1.2)
                    .fill(hp.alpha(0.94))
                    .motion(Spring::NONE),
            )
            .child(
                el().key("island-pet-hp-band")
                    .absolute(cx - 8.2, cy - 8.4)
                    .size(16.4, 1.8)
                    .radius(0.9)
                    .fill(hp.alpha(0.72))
                    .motion(Spring::NONE),
            );
    }

    if pet.mood == PetMood::Happy {
        let blush = palette.accent_media.alpha(0.58);
        canvas = canvas
            .child(render_smile_eye("island-pet-smile-l", cx - 5.4 + gx, cy - 0.6, ink))
            .child(render_smile_eye("island-pet-smile-r", cx + 5.4 + gx, cy - 0.6, ink))
            .child(
                el().key("island-pet-blush-l")
                    .absolute(cx - 10.6 + gx, cy + 3.4)
                    .size(4.0, 2.2)
                    .radius(1.1)
                    .fill(blush)
                    .motion(Spring::NONE),
            )
            .child(
                el().key("island-pet-blush-r")
                    .absolute(cx + 6.6 + gx, cy + 3.4)
                    .size(4.0, 2.2)
                    .radius(1.1)
                    .fill(blush)
                    .motion(Spring::NONE),
            );
    } else {
        let eye_w = 3.8;
        let lh = (pet.left_h.value() * open).clamp(1.6, 10.6);
        let rh = (pet.right_h.value() * open).clamp(1.6, 10.6);
        let ly = cy + pet.left_dy.value() - lh * 0.5;
        let ry = cy + pet.right_dy.value() - rh * 0.5;
        canvas = canvas
            .child(
                el().key("island-pet-eye-l")
                    .absolute(cx - 5.6 + gx - eye_w * 0.5, ly)
                    .size(eye_w, lh)
                    .radius(eye_w * 0.5)
                    .fill(ink)
                    .motion(Spring::NONE),
            )
            .child(
                el().key("island-pet-eye-r")
                    .absolute(cx + 5.6 + gx - eye_w * 0.5, ry)
                    .size(eye_w, rh)
                    .radius(eye_w * 0.5)
                    .fill(ink)
                    .motion(Spring::NONE),
            );
    }

    // Crisp exclamation mark on top-right when low battery, hot CPU, or camera active.
    if pet.mood == PetMood::Worried {
        let badge_color = if s.hub.devices.privacy.camera_active {
            palette.accent_danger
        } else {
            palette.accent_warning
        };
        canvas = canvas
            .child(
                el().key("island-pet-worried-stem")
                    .absolute(cx + 10.0, cy - 7.8)
                    .size(1.8, 4.4)
                    .radius(0.9)
                    .fill(badge_color)
                    .motion(Spring::NONE),
            )
            .child(
                el().key("island-pet-worried-dot")
                    .absolute(cx + 10.0, cy - 2.3)
                    .size(1.8, 1.8)
                    .radius(0.9)
                    .fill(badge_color)
                    .motion(Spring::NONE),
            );
    }

    let chip = el()
        .key(if vertical {
            "island-vslot-pet"
        } else {
            "island-slot-pet"
        })
        .role("button")
        .label(label)
        .size(w, h)
        .radius(8.0)
        .continuous_corners()
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_drag_handler(island_main_drag())
        .on_press(island_press(|state, tx| {
            state.poke_pet_face();
            tx.wake_after(Duration::ZERO);
        }))
        .child(canvas);
    apply_island_pill_press(chip, s)
}
