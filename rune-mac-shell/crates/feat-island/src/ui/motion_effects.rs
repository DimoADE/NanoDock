//! Modular motion choreography helpers for NanoIsland:
//! - Directional interruptible page-turn transitions & anti-ghosting header crossfade
//! - Elastic pagination pill springs (`5 <-> 14 DIP`)
//! - Single-shot brand-colored Edge Sweep Light ("消息沿光") with 6 s follow-up attenuation
//! - Smooth `0.42 s` album accent RGB crossfade (zero luminance flash on track change)
//! - Lyric line & resident rotation micro-lift fade (`±3.5 DIP`, `0.20 s`)
//! - Asymmetric Attack/Release WASAPI FFT envelope filter
//! - Main-island drag lift & magnetic-edge arrival squish physics
//! - Unified WWDC25 tactile press energize helper (`macos_kit::apply_glass_press_energize`)

use std::time::{Duration, Instant};

use macos_kit::{
    MacTheme, Spring1D, apply_glass_press_energize,
    motion::{GLASS_PRESS_BUTTON_SCALE, GLASS_PRESS_PILL_SCALE},
};
use rune::{Color, El, Shadow, Spring, el};
use shell_island_core::{ImAppKind, IslandAlertBanner, IslandAlertKind};
use shell_ui::colors::IslandPalette;

use super::model::{IslandDockMode, IslandStyleMode};
use super::pet_face::PetFaceState;
use super::state::NanoIslandState;

/// Directional page-turn slide distance in DIP.
pub(crate) const PAGE_TURN_SLIDE_DIP: f32 = 28.0;
/// Total duration (seconds) of the directional expanded page-turn transition.
pub(crate) const PAGE_TURN_DURATION_SECS: f32 = 0.32;
/// Duration (seconds) over which the outgoing page fades out (complementary to incoming).
const PAGE_OUTGOING_FADE_SECS: f32 = 0.19;
/// Outgoing title fade-out window (seconds) before incoming title appears (prevents ghosting).
const PAGE_TITLE_OUT_SECS: f32 = 0.095;
/// Incoming title fade-in end time (seconds).
const PAGE_TITLE_IN_END_SECS: f32 = 0.22;

/// Compact inactive / active pagination indicator widths (DIP).
pub(crate) const PAGINATION_DOT_INACTIVE_W: f32 = 5.0;
pub(crate) const PAGINATION_DOT_ACTIVE_W: f32 = 14.0;
const PAGINATION_DOT_RESPONSE_S: f32 = 0.24;
const PAGINATION_DOT_DAMPING: f32 = 0.84;

/// Single-shot Edge Sweep Light total duration (seconds).
pub(crate) const EDGE_SWEEP_DURATION_SECS: f32 = 1.45;
/// Cooldown window during which subsequent alerts play at attenuated strength.
const EDGE_SWEEP_FOLLOWUP_WINDOW: Duration = Duration::from_secs(6);
const EDGE_SWEEP_FOLLOWUP_STRENGTH: f32 = 0.45;

/// Album accent crossfade duration (seconds).
const ACCENT_FADE_DURATION_SECS: f32 = 0.42;
/// Micro-lift fade duration (seconds) for lyric lines and resident overflow page rotations.
const TEXT_MICRO_FADE_SECS: f32 = 0.20;
/// Main-island snap arrival squish recovery duration (seconds).
const DRAG_ARRIVAL_SQUISH_SECS: f32 = 0.14;

/// Classic / CreamWarm press-down micro-compression scale (subtle tactile sink).
const SOLID_PRESS_BUTTON_SCALE: f32 = 0.94;
const SOLID_PRESS_PILL_SCALE: f32 = 0.96;

#[inline]
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Frame-rate-independent exponential approach (`rate` in 1/s).
#[inline]
pub(crate) fn exp_approach(cur: f32, target: f32, rate: f32, dt: f32) -> f32 {
    if !dt.is_finite() || dt <= 0.0 {
        return cur;
    }
    cur + (target - cur) * (1.0 - (-rate * dt).exp())
}

/// Interruptible directional page-turn animation state for Expanded NanoIsland.
#[derive(Clone, Debug, Default)]
pub(crate) struct PageTurnAnim {
    pub from_page: Option<String>,
    pub elapsed: f32,
    pub from_offset: f32,
    pub to_offset: f32,
    pub from_opacity: f32,
    pub from_title_opacity: f32,
}

impl PageTurnAnim {
    /// Starts or smoothly interrupts a directional transition from `prev_page` to `next_page`.
    /// `dir > 0.0` slides the incoming page in from the right; `dir < 0.0` from the left.
    pub(crate) fn start(
        &mut self,
        prev_page: String,
        next_page: &str,
        dir: f32,
        reduce_motion: bool,
    ) {
        if prev_page == next_page || reduce_motion {
            self.clear();
            return;
        }
        let dir_sign = if dir < 0.0 { -1.0 } else { 1.0 };
        let outgoing = self.outgoing_opacity();
        let returning = outgoing > 0.5 && self.from_page.as_deref() == Some(next_page);
        let next_offset = if returning {
            self.from_offset
        } else {
            dir_sign * PAGE_TURN_SLIDE_DIP
        };
        if outgoing > 0.5 && !returning {
            self.from_opacity = outgoing;
            self.from_title_opacity = self.outgoing_title_opacity();
        } else {
            self.from_offset = self.incoming_offset();
            self.from_opacity = (1.0 - outgoing).clamp(0.0, 1.0);
            self.from_title_opacity = self.incoming_title_opacity();
            self.from_page = Some(prev_page);
        }
        self.to_offset = next_offset;
        self.elapsed = 0.0;
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.from_page = None;
        self.elapsed = PAGE_TURN_DURATION_SECS;
        self.from_offset = 0.0;
        self.to_offset = 0.0;
        self.from_opacity = 0.0;
        self.from_title_opacity = 0.0;
    }

    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.from_page.is_some() && self.elapsed < PAGE_TURN_DURATION_SECS
    }

    pub(crate) fn step(&mut self, dt: f32, reduce_motion: bool) -> bool {
        if !self.is_active() {
            return false;
        }
        if reduce_motion {
            self.clear();
            return true;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed >= PAGE_TURN_DURATION_SECS {
            self.clear();
        }
        true
    }

    #[inline]
    pub(crate) fn incoming_offset(&self) -> f32 {
        if !self.is_active() {
            return 0.0;
        }
        self.to_offset * (1.0 - smoothstep(0.0, PAGE_TURN_DURATION_SECS, self.elapsed))
    }

    #[inline]
    pub(crate) fn outgoing_opacity(&self) -> f32 {
        if !self.is_active() {
            return 0.0;
        }
        self.from_opacity * (1.0 - smoothstep(0.0, PAGE_OUTGOING_FADE_SECS, self.elapsed))
    }

    #[inline]
    pub(crate) fn incoming_opacity(&self) -> f32 {
        if !self.is_active() {
            return 1.0;
        }
        (1.0 - self.outgoing_opacity()).clamp(0.0, 1.0)
    }

    #[inline]
    pub(crate) fn outgoing_title_opacity(&self) -> f32 {
        if !self.is_active() {
            return 0.0;
        }
        self.from_title_opacity * (1.0 - smoothstep(0.0, PAGE_TITLE_OUT_SECS, self.elapsed))
    }

    #[inline]
    pub(crate) fn incoming_title_opacity(&self) -> f32 {
        if !self.is_active() {
            return 1.0;
        }
        smoothstep(PAGE_TITLE_OUT_SECS, PAGE_TITLE_IN_END_SECS, self.elapsed)
    }
}

/// Elastic spring widths for bottom expanded pagination indicator pills (`5 <-> 14 DIP`).
#[derive(Clone, Debug, Default)]
pub(crate) struct PaginationDotSprings {
    dots: Vec<Spring1D>,
}

impl PaginationDotSprings {
    pub(crate) fn sync_targets(&mut self, count: usize, active_idx: usize, reduce_motion: bool) {
        if self.dots.len() != count {
            self.dots = (0..count)
                .map(|i| {
                    let w = if i == active_idx {
                        PAGINATION_DOT_ACTIVE_W
                    } else {
                        PAGINATION_DOT_INACTIVE_W
                    };
                    Spring1D::from_apple(w, PAGINATION_DOT_RESPONSE_S, PAGINATION_DOT_DAMPING).dip()
                })
                .collect();
            return;
        }
        for (i, dot) in self.dots.iter_mut().enumerate() {
            let target = if i == active_idx {
                PAGINATION_DOT_ACTIVE_W
            } else {
                PAGINATION_DOT_INACTIVE_W
            };
            dot.set_target_with_motion(target, reduce_motion);
        }
    }

    pub(crate) fn step(&mut self, dt: f32, reduce_motion: bool) -> (bool, bool) {
        let mut animating = false;
        let mut moved = false;
        for dot in &mut self.dots {
            if dot.is_animating() {
                let prev = dot.value();
                dot.step_with_motion(dt, reduce_motion);
                moved |= (dot.value() - prev).abs() > 0.04;
                animating |= dot.is_animating();
            }
        }
        (animating, moved)
    }

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.dots.iter().any(Spring1D::is_animating)
    }

    #[inline]
    pub(crate) fn width_for(&self, idx: usize, active: bool) -> f32 {
        self.dots
            .get(idx)
            .map(Spring1D::value)
            .unwrap_or(if active {
                PAGINATION_DOT_ACTIVE_W
            } else {
                PAGINATION_DOT_INACTIVE_W
            })
            .clamp(PAGINATION_DOT_INACTIVE_W, PAGINATION_DOT_ACTIVE_W + 2.0)
    }
}

/// Smooth `0.42 s` RGB crossfade for album artwork tinting so track changes never flash.
#[derive(Clone, Debug, Default)]
pub(crate) struct AccentColorFade {
    from_rgb: Option<[f32; 3]>,
    to_rgb: Option<[f32; 3]>,
    elapsed: f32,
}

impl AccentColorFade {
    pub(crate) fn set_target(&mut self, target: Option<[u8; 3]>, reduce_motion: bool) {
        let next = target.map(|rgb| [f32::from(rgb[0]), f32::from(rgb[1]), f32::from(rgb[2])]);
        if next == self.to_rgb {
            return;
        }
        if reduce_motion {
            self.from_rgb = next;
            self.to_rgb = next;
            self.elapsed = ACCENT_FADE_DURATION_SECS;
            return;
        }
        let current = self.current_f32();
        self.from_rgb = current.or(next);
        self.to_rgb = next;
        self.elapsed = if self.from_rgb == self.to_rgb {
            ACCENT_FADE_DURATION_SECS
        } else {
            0.0
        };
    }

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.from_rgb != self.to_rgb && self.elapsed < ACCENT_FADE_DURATION_SECS
    }

    pub(crate) fn step(&mut self, dt: f32, reduce_motion: bool) -> bool {
        if !self.is_animating() {
            return false;
        }
        if reduce_motion {
            self.from_rgb = self.to_rgb;
            self.elapsed = ACCENT_FADE_DURATION_SECS;
            return true;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed >= ACCENT_FADE_DURATION_SECS {
            self.from_rgb = self.to_rgb;
            self.elapsed = ACCENT_FADE_DURATION_SECS;
        }
        true
    }

    fn current_f32(&self) -> Option<[f32; 3]> {
        let t = ease_out_cubic(self.elapsed / ACCENT_FADE_DURATION_SECS);
        match (self.from_rgb, self.to_rgb) {
            (Some(a), Some(b)) => Some([
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]),
            (None, Some(b)) => Some(b),
            (Some(a), None) if t < 0.99 => Some(a),
            _ => None,
        }
    }

    /// Returns the smoothly blended RGB triplet for `island_palette_for_style_tinted`.
    pub(crate) fn current_rgb(&self, fallback: Option<[u8; 3]>) -> Option<[u8; 3]> {
        if self.to_rgb.is_none() && self.from_rgb.is_none() {
            return fallback;
        }
        self.current_f32().map(|rgb| {
            [
                rgb[0].round().clamp(0.0, 255.0) as u8,
                rgb[1].round().clamp(0.0, 255.0) as u8,
                rgb[2].round().clamp(0.0, 255.0) as u8,
            ]
        })
    }
}

/// Lightweight micro-lift fade (`0.20 s`, `3.5 DIP` upward slide + opacity fade-in) for synced
/// lyric line changes and resident bar overflow page rotation.
#[derive(Clone, Debug)]
pub(crate) struct MicroLiftFade {
    elapsed: f32,
}

impl Default for MicroLiftFade {
    fn default() -> Self {
        Self {
            elapsed: TEXT_MICRO_FADE_SECS,
        }
    }
}

impl MicroLiftFade {
    pub(crate) fn trigger(&mut self, reduce_motion: bool) {
        self.elapsed = if reduce_motion {
            TEXT_MICRO_FADE_SECS
        } else {
            0.0
        };
    }

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.elapsed < TEXT_MICRO_FADE_SECS
    }

    pub(crate) fn step(&mut self, dt: f32, reduce_motion: bool) -> bool {
        if !self.is_animating() {
            return false;
        }
        if reduce_motion {
            self.elapsed = TEXT_MICRO_FADE_SECS;
            return true;
        }
        self.elapsed = (self.elapsed + dt.max(0.0)).min(TEXT_MICRO_FADE_SECS);
        true
    }

    /// Returns `(offset_y_dip, opacity)` for the newly arrived text/slot content.
    #[inline]
    pub(crate) fn sample(&self, reduce_motion: bool) -> (f32, f32) {
        if reduce_motion || !self.is_animating() {
            return (0.0, 1.0);
        }
        let k = ease_out_cubic(self.elapsed / TEXT_MICRO_FADE_SECS);
        ((1.0 - k) * 3.5, 0.25 + 0.75 * k)
    }
}

/// Asymmetric Attack/Release envelope filter for real per-process WASAPI FFT bands so audio bars
/// snap sharply on drum transients and decay smoothly without jitter.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FftEnvelopeFilter {
    smoothed: [f32; 4],
    active: bool,
}

impl FftEnvelopeFilter {
    pub(crate) fn update(&mut self, target: Option<[f32; 4]>, dt: f32, reduce_motion: bool) {
        let Some(raw) = target else {
            self.active = false;
            self.smoothed = [0.0; 4];
            return;
        };
        if reduce_motion || !self.active {
            self.smoothed = raw;
            self.active = true;
            return;
        }
        for (cur, tgt) in self.smoothed.iter_mut().zip(raw) {
            let rate = if tgt > *cur { 28.0 } else { 10.0 };
            *cur = exp_approach(*cur, tgt, rate, dt).clamp(0.0, 1.0);
        }
    }

    #[inline]
    pub(crate) fn levels(&self, fallback: [f32; 4]) -> [f32; 4] {
        if self.active { self.smoothed } else { fallback }
    }

    pub(crate) fn reset(&mut self) {
        self.active = false;
        self.smoothed = [0.0; 4];
    }
}

/// Main-island magnetic edge drag feel: spring-lifted pickup + short arrival squish on release.
#[derive(Clone, Debug)]
pub(crate) struct MainDragPhysics {
    pub lift: Spring1D,
    pub arrival_elapsed: f32,
}

impl Default for MainDragPhysics {
    fn default() -> Self {
        Self {
            lift: Spring1D::from_apple(0.0, 0.24, 0.62),
            arrival_elapsed: DRAG_ARRIVAL_SQUISH_SECS,
        }
    }
}

impl MainDragPhysics {
    pub(crate) fn set_dragging(&mut self, dragging: bool, reduce_motion: bool) {
        if dragging {
            self.lift.set_target_with_motion(1.0, reduce_motion);
            if !reduce_motion {
                self.lift.set_velocity(self.lift.velocity().max(3.5));
            }
        } else {
            let was_lifted = self.lift.target() > 0.5 || self.lift.value() > 0.15;
            self.lift.set_target_with_motion(0.0, reduce_motion);
            if was_lifted && !reduce_motion {
                self.arrival_elapsed = 0.0;
            }
        }
    }

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.lift.is_animating() || self.arrival_elapsed < DRAG_ARRIVAL_SQUISH_SECS
    }

    pub(crate) fn step(&mut self, dt: f32, reduce_motion: bool) -> (bool, bool) {
        let mut moved = false;
        if self.lift.is_animating() {
            let prev = self.lift.value();
            self.lift.step_with_motion(dt, reduce_motion);
            moved |= (self.lift.value() - prev).abs() > 1e-4;
        }
        if self.arrival_elapsed < DRAG_ARRIVAL_SQUISH_SECS {
            if reduce_motion {
                self.arrival_elapsed = DRAG_ARRIVAL_SQUISH_SECS;
            } else {
                self.arrival_elapsed =
                    (self.arrival_elapsed + dt.max(0.0)).min(DRAG_ARRIVAL_SQUISH_SECS);
            }
            moved = true;
        }
        (self.is_animating(), moved)
    }

    /// Returns `(scale_w, scale_h)` multiplier for the main capsule during pickup/snap-arrival.
    pub(crate) fn scale_wh(&self, vertical: bool, reduce_motion: bool) -> (f32, f32) {
        if reduce_motion {
            return (1.0, 1.0);
        }
        let lift = self.lift.value().clamp(0.0, 1.25);
        let arrival = 1.0 - smoothstep(0.0, DRAG_ARRIVAL_SQUISH_SECS, self.arrival_elapsed);
        let along = 1.0 + 0.045 * lift + 0.025 * arrival;
        let across = (1.0 + 0.075 * lift) * (1.0 - 0.10 * arrival);
        if vertical {
            (across, along)
        } else {
            (along, across)
        }
    }
}

/// Color identity for the single-shot Edge Sweep Light ("消息沿光").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SweepAccent {
    Im(ImAppKind),
    Otp,
    Ai,
    Meeting,
    Privacy,
    Health,
    Info,
}

/// Single-shot brand-colored Edge Sweep Light running once along the capsule perimeter on new
/// alert/IM arrival, then settling strictly to 0 FPS.
#[derive(Clone, Debug, Default)]
pub(crate) struct EdgeSweepLight {
    active_elapsed: f32,
    running: bool,
    strength: f32,
    accent: Option<SweepAccent>,
    last_trigger_at: Option<Instant>,
    seen_alert_id: Option<String>,
    last_im_total: u32,
}

impl EdgeSweepLight {
    pub(crate) fn observe_snapshot(
        &mut self,
        alert: Option<&IslandAlertBanner>,
        im_total: u32,
        latest_im_app: Option<ImAppKind>,
        reduce_motion: bool,
    ) {
        let mut trigger_accent: Option<SweepAccent> = None;
        if let Some(a) = alert {
            if self.seen_alert_id.as_deref() != Some(a.id.as_str()) {
                self.seen_alert_id = Some(a.id.clone());
                trigger_accent = Some(match a.kind {
                    IslandAlertKind::ImMessage => {
                        latest_im_app.map_or(SweepAccent::Info, SweepAccent::Im)
                    }
                    IslandAlertKind::OtpVerification => SweepAccent::Otp,
                    IslandAlertKind::AiAgentDone
                    | IslandAlertKind::AiAgentApproval
                    | IslandAlertKind::TerminalCommandDone => SweepAccent::Ai,
                    IslandAlertKind::MeetingReminder => SweepAccent::Meeting,
                    IslandAlertKind::PrivacyWarning => SweepAccent::Privacy,
                    IslandAlertKind::HealthReminder => SweepAccent::Health,
                    IslandAlertKind::InputHud | IslandAlertKind::Info => SweepAccent::Info,
                });
            }
        } else {
            self.seen_alert_id = None;
        }

        if trigger_accent.is_none() && im_total > self.last_im_total {
            trigger_accent = Some(latest_im_app.map_or(SweepAccent::Info, SweepAccent::Im));
        }
        self.last_im_total = im_total;

        if let Some(accent) = trigger_accent
            && !reduce_motion
        {
            let now = Instant::now();
            let follow_up = self.last_trigger_at.is_some_and(|prev| {
                now.saturating_duration_since(prev) < EDGE_SWEEP_FOLLOWUP_WINDOW
            });
            self.last_trigger_at = Some(now);
            self.strength = if follow_up {
                EDGE_SWEEP_FOLLOWUP_STRENGTH
            } else {
                1.0
            };
            self.accent = Some(accent);
            self.active_elapsed = 0.0;
            self.running = true;
        }
    }

    #[cfg(test)]
    pub(crate) fn strength(&self) -> f32 {
        self.strength
    }

    #[cfg(test)]
    pub(crate) fn backdate_last_trigger(&mut self, ago: Duration) {
        self.last_trigger_at = Instant::now().checked_sub(ago);
    }

    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.running && self.active_elapsed < EDGE_SWEEP_DURATION_SECS
    }

    pub(crate) fn step(&mut self, dt: f32, reduce_motion: bool) -> bool {
        if !self.running {
            return false;
        }
        if reduce_motion {
            self.running = false;
            return true;
        }
        self.active_elapsed += dt.max(0.0);
        if self.active_elapsed >= EDGE_SWEEP_DURATION_SECS {
            self.running = false;
        }
        true
    }

    fn resolve_color(&self, palette: &IslandPalette) -> Color {
        match self.accent.unwrap_or(SweepAccent::Info) {
            SweepAccent::Im(ImAppKind::WeChat) => palette.accent_im,
            SweepAccent::Im(ImAppKind::Qq | ImAppKind::DingTalk | ImAppKind::WeCom) => {
                palette.accent_hud
            }
            SweepAccent::Im(ImAppKind::Feishu) => palette.accent_health,
            SweepAccent::Otp => palette.accent_otp,
            SweepAccent::Ai => palette.accent_ai,
            SweepAccent::Meeting => palette.accent_daily,
            SweepAccent::Privacy => palette.accent_danger,
            SweepAccent::Health => palette.accent_health,
            SweepAccent::Info => palette.accent_hud,
        }
    }
}

/// Aggregated secondary motion state bundle kept out of `NanoIslandState` boilerplate to
/// maintain clean module boundaries and zero-FPS idle settlement.
#[derive(Clone, Debug)]
pub(crate) struct IslandMotionExtras {
    pub page_turn: PageTurnAnim,
    pub pagination_dots: PaginationDotSprings,
    pub edge_sweep: EdgeSweepLight,
    pub accent_fade: AccentColorFade,
    pub lyric_fade: MicroLiftFade,
    pub resident_rotate_fade: MicroLiftFade,
    pub fft_filter: FftEnvelopeFilter,
    pub drag_physics: MainDragPhysics,
    pub health_ring_spring: Spring1D,
    pub todo_ratio_spring: Spring1D,
    pub health_ring_initialized: bool,
    pub todo_ratio_initialized: bool,
    pub last_alert_id_for_reveal: Option<String>,
    pub last_lyric_line_seen: String,
    pub pet: PetFaceState,
}

impl Default for IslandMotionExtras {
    fn default() -> Self {
        Self {
            page_turn: PageTurnAnim::default(),
            pagination_dots: PaginationDotSprings::default(),
            edge_sweep: EdgeSweepLight::default(),
            accent_fade: AccentColorFade::default(),
            lyric_fade: MicroLiftFade::default(),
            resident_rotate_fade: MicroLiftFade::default(),
            fft_filter: FftEnvelopeFilter::default(),
            drag_physics: MainDragPhysics::default(),
            health_ring_spring: Spring1D::from_apple(0.0, 0.32, 0.88),
            todo_ratio_spring: Spring1D::from_apple(0.0, 0.28, 0.90),
            health_ring_initialized: false,
            todo_ratio_initialized: false,
            last_alert_id_for_reveal: None,
            last_lyric_line_seen: String::new(),
            pet: PetFaceState::default(),
        }
    }
}

impl IslandMotionExtras {
    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.page_turn.is_active()
            || self.pagination_dots.is_animating()
            || self.edge_sweep.is_active()
            || self.accent_fade.is_animating()
            || self.lyric_fade.is_animating()
            || self.resident_rotate_fade.is_animating()
            || self.drag_physics.is_animating()
            || self.health_ring_spring.is_animating()
            || self.todo_ratio_spring.is_animating()
            || self.pet.is_animating()
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn sync_daily_metrics(
        &mut self,
        snapshot: &shell_island_core::IslandHubSnapshot,
        reduce_motion: bool,
    ) {
        let goal = snapshot.daily.health.water_goal_ml.max(1) as f32;
        let water_ratio = (snapshot.daily.health.water_drank_ml as f32 / goal).clamp(0.0, 1.0);
        if !self.health_ring_initialized || reduce_motion {
            self.health_ring_spring.snap(water_ratio);
            self.health_ring_initialized = true;
        } else {
            self.health_ring_spring.set_target(water_ratio);
        }
        let total = snapshot.daily.todos.len();
        let done = snapshot.daily.todos.iter().filter(|t| t.completed).count();
        let todo_ratio = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if !self.todo_ratio_initialized || reduce_motion {
            self.todo_ratio_spring.snap(todo_ratio);
            self.todo_ratio_initialized = true;
        } else {
            self.todo_ratio_spring.set_target(todo_ratio);
        }
    }

    pub(crate) fn step_secondary(
        &mut self,
        dt: f32,
        rm: bool,
        live_audio_levels: Option<[f32; 4]>,
    ) -> (bool, bool) {
        let mut needs_frame = false;
        let mut changed = false;
        if self.page_turn.step(dt, rm) {
            changed = true;
            needs_frame |= self.page_turn.is_active();
        }
        let (dots_anim, dots_moved) = self.pagination_dots.step(dt, rm);
        changed |= dots_moved;
        needs_frame |= dots_anim;
        if self.edge_sweep.step(dt, rm) {
            changed = true;
            needs_frame |= self.edge_sweep.is_active();
        }
        if self.accent_fade.step(dt, rm) {
            changed = true;
            needs_frame |= self.accent_fade.is_animating();
        }
        if self.lyric_fade.step(dt, rm) {
            changed = true;
            needs_frame |= self.lyric_fade.is_animating();
        }
        if self.resident_rotate_fade.step(dt, rm) {
            changed = true;
            needs_frame |= self.resident_rotate_fade.is_animating();
        }
        if self.health_ring_spring.is_animating() {
            let prev = self.health_ring_spring.value();
            self.health_ring_spring.step_with_motion(dt, rm);
            changed |= (self.health_ring_spring.value() - prev).abs() > 1e-4;
            needs_frame |= self.health_ring_spring.is_animating();
        }
        if self.todo_ratio_spring.is_animating() {
            let prev = self.todo_ratio_spring.value();
            self.todo_ratio_spring.step_with_motion(dt, rm);
            changed |= (self.todo_ratio_spring.value() - prev).abs() > 1e-4;
            needs_frame |= self.todo_ratio_spring.is_animating();
        }
        if live_audio_levels.is_some() && dt > 0.0 {
            self.fft_filter.update(live_audio_levels, dt, rm);
        }
        (needs_frame, changed)
    }
}

/// Renders the symmetric dual-beam Edge Sweep Light ("消息沿光") hugging the primary capsule
/// perimeter on new IM/OTP/AI alerts, fading out smoothly as the island expands.
pub(crate) fn render_edge_sweep_light(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
    corner_r: f32,
) -> Option<El> {
    if !s.fx.edge_sweep.is_active() || s.reduce_motion {
        return None;
    }
    let expand_fade = 1.0 - smoothstep(0.0, 0.40, s.expand_progress.value());
    if expand_fade <= 0.01 {
        return None;
    }
    let t = s.fx.edge_sweep.active_elapsed;
    let u = ((t - 0.06) / 0.96).clamp(0.0, 1.0);
    let eased = if u < 0.5 {
        2.0 * u * u
    } else {
        1.0 - 2.0 * (1.0 - u) * (1.0 - u)
    };
    let beam_alpha = smoothstep(0.04, 0.18, t)
        * (1.0 - smoothstep(0.92, 1.18, t))
        * s.fx.edge_sweep.strength
        * expand_fade;
    let afterglow_alpha = 0.24
        * smoothstep(0.12, 0.45, t)
        * (1.0 - smoothstep(0.85, EDGE_SWEEP_DURATION_SECS, t))
        * s.fx.edge_sweep.strength
        * expand_fade;
    if beam_alpha <= 0.004 && afterglow_alpha <= 0.004 {
        return None;
    }

    let [x, y, w, h] = rect;
    let color = s.fx.edge_sweep.resolve_color(palette);
    let vertical = s.config.dock_mode.is_vertical();
    let mut layer = el()
        .key("island-edge-sweep-light")
        .absolute(x, y)
        .size(w, h)
        .radius(corner_r)
        .motion(Spring::NONE)
        .inert();

    if afterglow_alpha > 0.004 {
        layer = layer.border(1.25, color.alpha((afterglow_alpha * 0.85).clamp(0.0, 0.75)));
    }

    if beam_alpha > 0.004 {
        if vertical {
            let beam_len = (h * 0.30).clamp(16.0, 44.0);
            let travel = ((h - beam_len) * 0.5).max(0.0) * eased;
            let mid_y = (h - beam_len) * 0.5;
            let edge_x = if s.config.dock_mode == IslandDockMode::LeftVertical {
                (w - 2.5).max(0.0)
            } else {
                0.0
            };
            for (idx, by) in [mid_y - travel, mid_y + travel].into_iter().enumerate() {
                layer = layer.child(
                    el().key(format!("island-edge-sweep-v-{idx}"))
                        .absolute(edge_x, by.clamp(0.0, (h - beam_len).max(0.0)))
                        .size(2.5, beam_len)
                        .radius(1.25)
                        .fill(color.alpha(beam_alpha.clamp(0.0, 0.95)))
                        .box_shadow(Shadow::core_animation(
                            0.0,
                            0.0,
                            10.0,
                            color.alpha((beam_alpha * 0.65).clamp(0.0, 0.65)),
                        ))
                        .motion(Spring::NONE),
                );
            }
        } else {
            let beam_len = (w * 0.28).clamp(24.0, 68.0);
            let travel = ((w - beam_len) * 0.5).max(0.0) * eased;
            let mid_x = (w - beam_len) * 0.5;
            let edge_y = if s.config.dock_mode == IslandDockMode::BottomEdge {
                0.0
            } else {
                (h - 2.5).max(0.0)
            };
            for (idx, bx) in [mid_x - travel, mid_x + travel].into_iter().enumerate() {
                layer = layer.child(
                    el().key(format!("island-edge-sweep-h-{idx}"))
                        .absolute(bx.clamp(0.0, (w - beam_len).max(0.0)), edge_y)
                        .size(beam_len, 2.5)
                        .radius(1.25)
                        .fill(color.alpha(beam_alpha.clamp(0.0, 0.95)))
                        .box_shadow(Shadow::core_animation(
                            0.0,
                            0.0,
                            10.0,
                            color.alpha((beam_alpha * 0.65).clamp(0.0, 0.65)),
                        ))
                        .motion(Spring::NONE),
                );
            }
        }
    }
    Some(layer)
}

/// Computes segmented smooth transition `(opacity, scale, use_vertical)` for the IM unread
/// side-wing across `Compact <-> Expanded`, avoiding the abrupt flip at `expand_progress == 0.35`.
pub(crate) fn im_wing_transition(
    s: &NanoIslandState,
    dock_vertical: bool,
) -> Option<(f32, f32, bool)> {
    let t = s.expand_progress.value().clamp(0.0, 1.0);
    if dock_vertical {
        return Some((1.0, 1.0, true));
    }
    if s.reduce_motion {
        let vertical = s.phase == super::model::IslandPhase::Expanded || t > 0.5;
        return Some((1.0, 1.0, vertical));
    }
    if t <= 0.42 {
        let a = 1.0 - smoothstep(0.05, 0.34, t);
        if a <= 0.01 {
            return None;
        }
        Some((a, 0.86 + 0.14 * a, false))
    } else {
        let a = smoothstep(0.56, 0.94, t);
        if a <= 0.01 {
            return None;
        }
        Some((a, 0.86 + 0.14 * a, true))
    }
}

/// Builds a lightweight [`MacTheme`] mirroring NanoIsland's polarity, Reduce Transparency, and
/// Reduce Motion flags for [`macos_kit::apply_glass_press_energize`].
#[inline]
fn island_press_theme(s: &NanoIslandState) -> MacTheme {
    let is_dark = s.effective_dark() && !s.config.style_mode.is_cream_warm();
    let mut theme = if is_dark {
        MacTheme::dark()
    } else {
        MacTheme::light()
    };
    theme.reduce_transparency = s.reduce_transparency;
    theme.reduce_motion = s.reduce_motion;
    theme
}

/// Applies calibrated tactile press feedback onto an interactive NanoIsland button:
/// - LiquidGlass / Frosted / FloatingCloud: subtle outward Liquid Glass swell + internal glow
/// - Classic / CreamWarm: crisp subtle tactile compression (`0.94×`)
/// - Reduce Motion: non-spatial press highlight (`<= 80 ms` release fade)
#[inline]
pub(crate) fn apply_island_press(node: El, s: &NanoIslandState) -> El {
    let scale = match s.config.style_mode {
        IslandStyleMode::LiquidGlass
        | IslandStyleMode::Frosted
        | IslandStyleMode::FloatingCloud => GLASS_PRESS_BUTTON_SCALE,
        IslandStyleMode::Classic | IslandStyleMode::CreamWarm => SOLID_PRESS_BUTTON_SCALE,
    };
    apply_glass_press_energize(node, scale, &island_press_theme(s))
}

/// Applies calibrated tactile press feedback onto a compact pill / resident chip button.
#[inline]
pub(crate) fn apply_island_pill_press(node: El, s: &NanoIslandState) -> El {
    let scale = match s.config.style_mode {
        IslandStyleMode::LiquidGlass
        | IslandStyleMode::Frosted
        | IslandStyleMode::FloatingCloud => GLASS_PRESS_PILL_SCALE,
        IslandStyleMode::Classic | IslandStyleMode::CreamWarm => SOLID_PRESS_PILL_SCALE,
    };
    apply_glass_press_energize(node, scale, &island_press_theme(s))
}
