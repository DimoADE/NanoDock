use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{Color, Direction, Drag, El, Live, Phase, Spring, Tx};

use crate::interaction::{PointerPhase, rubber_band_signed};
use crate::theme::{ControlState, MacTheme, SurfaceContext};
use crate::tokens::colors::{lerp_color, over_color, srgb_rgba};
use crate::tokens::sizes::SwitchSizeMetrics;

use super::interaction::MacSwitchInteraction;
use super::switch::MacSwitch;

const MAX_CACHED_SWITCH_TRACKERS: usize = 256;
const LENS_OPACITY_EPS: f32 = 0.001;

/// Computes a conservative wall-clock settle window for a `MagnifyLens` opacity spring
/// (`1.0 -> 0.0`) so the lens stays mounted throughout release rebound before unmounting.
#[inline]
pub(super) fn lens_rebound_settle_duration(spring: Spring, reduce_motion: bool) -> Duration {
    if reduce_motion
        || spring == Spring::NONE
        || !spring.duration.is_finite()
        || spring.duration <= 0.0
    {
        return Duration::ZERO;
    }
    let omega = std::f32::consts::TAU / spring.duration.max(0.05);
    let zeta = spring.zeta().clamp(0.45, 2.0);
    // Exponential envelope e^(-zeta * omega * t) <= 0.0005 => t >= ln(2000) / (zeta * omega).
    let settle_s = (7.601 / (zeta * omega) + 0.06).clamp(0.18, 1.20);
    Duration::from_secs_f32(settle_s)
}

/// Official macOS 27 5-size horizontal overhang outside each switch track edge during `MagnifyLens`
/// press (`_Knob 475:191`: `(-5,8) / (-5,9) / (-6,10) / (-6.5,11.5) / (-9,16)`).
#[inline]
pub(super) fn switch_clicked_overhang_outside(metrics: SwitchSizeMetrics) -> f32 {
    let is_mini = (metrics.track_width - 36.0).abs() < 0.25
        && (metrics.knob_clicked_width - 33.0).abs() < 0.25;
    let is_small = (metrics.track_width - 44.0).abs() < 0.25
        && (metrics.knob_clicked_width - 40.0).abs() < 0.25;
    if is_mini || is_small {
        5.0
    } else if (metrics.track_width - 54.0).abs() < 0.25
        && (metrics.knob_clicked_width - 50.0).abs() < 0.25
    {
        6.0
    } else if (metrics.track_width - 64.0).abs() < 0.25
        && (metrics.knob_clicked_width - 59.0).abs() < 0.25
    {
        6.5
    } else if (metrics.track_width - 80.0).abs() < 0.25
        && (metrics.knob_clicked_width - 73.0).abs() < 0.25
    {
        9.0
    } else {
        let inset_y = (metrics.track_height - metrics.knob_height) * 0.5;
        ((metrics.knob_clicked_width - metrics.knob_width) * 0.5 - inset_y).max(0.0)
    }
}

/// Computes the in-track solid knob geometry `[x, y, w, h]` used under `reduce_transparency`
/// (where a `1.55x` opaque white lens droplet would completely cover the `24pt` switch track and
/// hide its On/Off state): gently stretches the solid thumb horizontally by `~16%` inside the track.
#[inline]
pub(super) fn rt_switch_knob_rect_at(
    metrics: SwitchSizeMetrics,
    t: f32,
    presence: f32,
) -> [f32; 4] {
    let p = presence.clamp(0.0, 1.0);
    let inset = (metrics.track_height - metrics.knob_height) * 0.5;
    let max_inner_w = (metrics.track_width - inset * 2.0 - 4.0).max(metrics.knob_width);
    let w = (metrics.knob_width * (1.0 + 0.16 * p)).min(max_inner_w);
    let off_x = inset;
    let on_x = metrics.track_width - inset - w;
    let x = off_x + (on_x - off_x) * t;
    [x, inset, w, metrics.knob_height]
}

/// Interpolates the switch knob `[x, y, w, h]` continuously across normalized track position
/// `t` (allowing rubber-band overshoot outside `[0, 1]`), `presence` (`0.0` rest -> `1.0` clicked
/// `MagnifyLens`), and area-preserving velocity stretch `(scale_x, scale_y)`.
pub fn switch_knob_rect_at(
    metrics: SwitchSizeMetrics,
    t: f32,
    presence: f32,
    scale_x: f32,
    scale_y: f32,
) -> [f32; 4] {
    let p = presence.clamp(0.0, 1.0);
    let (rest_off, clicked_off) = MacSwitch::knob_geometries(metrics, false);
    let (rest_on, clicked_on) = MacSwitch::knob_geometries(metrics, true);

    let rest_x = rest_off[0] + (rest_on[0] - rest_off[0]) * t;
    let clicked_x = clicked_off[0] + (clicked_on[0] - clicked_off[0]) * t;

    let base_w = rest_off[2] + (clicked_off[2] - rest_off[2]) * p;
    let base_h = rest_off[3] + (clicked_off[3] - rest_off[3]) * p;
    let sx = if scale_x.is_finite() {
        scale_x.clamp(1.0, 1.14)
    } else {
        1.0
    };
    let sy = if scale_y.is_finite() {
        scale_y.clamp(0.85, 1.0)
    } else {
        1.0
    };
    let w = base_w * sx;
    let h = base_h * sy;

    let base_x = rest_x + (clicked_x - rest_x) * p;
    let base_y = rest_off[1] + (clicked_off[1] - rest_off[1]) * p;
    let cx = base_x + base_w * 0.5;
    let cy = base_y + base_h * 0.5;
    [cx - w * 0.5, cy - h * 0.5, w, h]
}

// ---------------------------------------------------------------------------
// Internal Switch Track Palette & Live MagnifyLens Tracker
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub(super) struct SwitchTrackColors {
    pub(super) off_idle: Color,
    pub(super) off_pressed: Color,
    pub(super) on_idle: Color,
    pub(super) on_pressed: Color,
    pub(super) use_over_glass_blend: bool,
    pub(super) border: Color,
}

pub(super) fn resolve_switch_track_colors(
    theme: &MacTheme,
    state: ControlState,
    disabled: bool,
) -> SwitchTrackColors {
    let over_glass = theme.context == SurfaceContext::OverGlass;
    let base_ink = if theme.dark { Color::WHITE } else { Color::BLACK };

    if theme.reduce_transparency {
        let off_idle = if theme.dark {
            srgb_rgba(58, 60, 68, if disabled { 0.95 } else { 0.98 })
        } else {
            srgb_rgba(218, 220, 226, if disabled { 0.95 } else { 0.98 })
        };
        let off_pressed = if theme.dark {
            srgb_rgba(74, 76, 86, 0.98)
        } else {
            srgb_rgba(196, 198, 206, 0.98)
        };
        let accent = theme.accent_color();
        let on_idle = accent.alpha(if disabled { 0.95 } else { 0.99 });
        let press_tint = if theme.dark {
            Color::WHITE.alpha(0.08)
        } else {
            Color::BLACK.alpha(0.08)
        };
        let on_pressed = over_color(press_tint, on_idle).alpha(0.99);
        let border = if theme.dark {
            Color::WHITE.alpha(if theme.high_contrast { 0.55 } else { 0.24 })
        } else {
            Color::BLACK.alpha(if theme.high_contrast { 0.55 } else { 0.22 })
        };
        return SwitchTrackColors {
            off_idle,
            off_pressed,
            on_idle,
            on_pressed,
            use_over_glass_blend: false,
            border,
        };
    }

    // Official `Toggles - Switches (121:12161)`:
    // - Off: Labels/Primary (0.85) × 0.10 = 0.085 Idle (`468:810`), × 0.19 = 0.1615 Clicked
    //   (`474:1096`), × 0.06 = 0.051 Disabled (`468:806`, blends softly into `#1E1E1E`).
    // - On (`468:808` Idle, `474:1111` Clicked, `468:812` Disabled): Accents/Blue (or vibrant blue
    //   Over-Glass) with `opacity = 1.0` matching `4347:10671` / `478:932` pixel ground truth;
    //   Clicked overlays Fills - Opaque/Secondary (`0.08`).
    let off_alpha = if disabled {
        0.85 * 0.06
    } else if state == ControlState::Hover {
        0.85 * 0.13
    } else {
        0.85 * 0.10
    };
    let off_idle = base_ink.alpha(off_alpha);
    let off_pressed = base_ink.alpha(0.85 * 0.19);

    let accent_base = if over_glass {
        theme.accent.vibrant(theme.dark, theme.high_contrast)
    } else {
        theme.accent_color()
    };
    let on_idle = accent_base;
    let press_mod = if theme.dark {
        Color::WHITE.alpha(0.08)
    } else {
        Color::BLACK.alpha(0.08)
    };
    let on_pressed = if disabled {
        on_idle
    } else {
        over_color(press_mod, accent_base)
    };

    let border = if theme.high_contrast {
        base_ink.alpha(0.55)
    } else {
        Color::TRANSPARENT
    };

    SwitchTrackColors {
        off_idle,
        off_pressed,
        on_idle,
        on_pressed,
        use_over_glass_blend: over_glass,
        border,
    }
}

#[inline]
fn expand_switch_lens_rect(rect: [f32; 4]) -> [f32; 4] {
    [rect[0] - 1.0, rect[1] - 1.0, rect[2] + 2.0, rect[3] + 2.0]
}

pub(super) struct SwitchLiveTracker {
    interaction: Mutex<MacSwitchInteraction>,
    pub(super) idle_rect: Live<[f32; 4]>,
    pub(super) lens_rect: Live<[f32; 4]>,
    pub(super) idle_opacity: Live<f32>,
    pub(super) lens_opacity: Live<f32>,
    pub(super) track_fill: Live<Color>,
    dragging_active: AtomicBool,
    lens_mounted: AtomicBool,
    lens_rebound_until: Mutex<Option<Instant>>,
}

impl SwitchLiveTracker {
    pub(super) fn new(rest_rect: [f32; 4], clicked_rect: [f32; 4], on: bool, fill: Color) -> Self {
        Self {
            interaction: Mutex::new(MacSwitchInteraction::new(on)),
            idle_rect: Live::new(rest_rect),
            lens_rect: Live::new(expand_switch_lens_rect(clicked_rect)),
            idle_opacity: Live::new(1.0),
            lens_opacity: Live::new(0.0),
            track_fill: Live::new(fill),
            dragging_active: AtomicBool::new(false),
            lens_mounted: AtomicBool::new(false),
            lens_rebound_until: Mutex::new(None),
        }
    }

    /// Returns `true` while the switch is actively pressed/dragging, has non-zero lens opacity,
    /// or is still completing its release rebound animation; returns `false` when completely at
    /// rest so resting switches mount zero `liquid_glass` nodes.
    pub(super) fn needs_lens_node(&self) -> bool {
        if self.dragging_active.load(Ordering::Relaxed)
            || rune::Live::get(&self.lens_opacity) > LENS_OPACITY_EPS
        {
            return true;
        }
        let mut guard = self
            .lens_rebound_until
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(deadline) = *guard {
            if Instant::now() < deadline {
                return true;
            }
            *guard = None;
        }
        false
    }

    #[inline]
    pub(super) fn is_lens_mounted(&self) -> bool {
        self.lens_mounted.load(Ordering::Relaxed)
    }

    #[inline]
    pub(super) fn set_lens_mounted(&self, mounted: bool) {
        self.lens_mounted.store(mounted, Ordering::Relaxed);
    }

    pub(super) fn arm_lens_rebound(&self, duration: Duration) {
        let mut guard = self
            .lens_rebound_until
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = if duration.is_zero() {
            None
        } else {
            Some(Instant::now() + duration)
        };
    }

    pub(super) fn clear_lens_rebound(&self) {
        if let Ok(mut guard) = self.lens_rebound_until.lock() {
            *guard = None;
        }
    }

    pub(super) fn sync_rest(
        &self,
        metrics: SwitchSizeMetrics,
        on: bool,
        forced_lens: bool,
        fill: Color,
        reduce_motion: bool,
        rebound_duration: Duration,
    ) {
        if self.dragging_active.load(Ordering::Relaxed) {
            return;
        }
        let was_lens_visible = rune::Live::get(&self.lens_opacity) > LENS_OPACITY_EPS;
        let (rest_rect, clicked_rect) = MacSwitch::knob_geometries(metrics, on);
        let lens_rect = expand_switch_lens_rect(clicked_rect);
        if let Ok(mut inter) = self.interaction.lock() {
            inter.sync_checked(on, reduce_motion);
        }
        if forced_lens {
            self.clear_lens_rebound();
            self.idle_rect.snap(rest_rect);
            self.lens_rect.snap(lens_rect);
            self.idle_opacity.snap(0.0);
            self.lens_opacity.snap(1.0);
            self.track_fill.snap(fill);
        } else if reduce_motion {
            self.clear_lens_rebound();
            self.idle_rect.snap(rest_rect);
            self.lens_rect.snap(lens_rect);
            self.idle_opacity.snap(1.0);
            self.lens_opacity.snap(0.0);
            self.track_fill.snap(fill);
        } else {
            if was_lens_visible {
                self.arm_lens_rebound(rebound_duration);
            }
            self.idle_rect.set(rest_rect);
            self.lens_rect.set(lens_rect);
            self.idle_opacity.set(1.0);
            self.lens_opacity.set(0.0);
            self.track_fill.set(fill);
        }
    }
}

type SwitchTrackerCache = HashMap<u64, HashMap<String, Arc<SwitchLiveTracker>>>;

thread_local! {
    static SWITCH_TRACKERS: RefCell<SwitchTrackerCache> = RefCell::new(HashMap::new());
}

pub(super) fn cached_switch_tracker(
    path: &str,
    rest_rect: [f32; 4],
    clicked_rect: [f32; 4],
    on: bool,
    fill: Color,
) -> Arc<SwitchLiveTracker> {
    let runtime_id = rune::current_runtime_id();
    SWITCH_TRACKERS.with(|cache| {
        let mut entries = cache.borrow_mut();
        if let Some(existing) = entries.get(&runtime_id).and_then(|m| m.get(path)) {
            return Arc::clone(existing);
        }
        let total: usize = entries.values().map(HashMap::len).sum();
        if total >= MAX_CACHED_SWITCH_TRACKERS {
            for bucket in entries.values_mut() {
                bucket.retain(|_, t| Arc::strong_count(t) > 1);
            }
            entries.retain(|_, bucket| !bucket.is_empty());
            if entries.values().map(HashMap::len).sum::<usize>() >= MAX_CACHED_SWITCH_TRACKERS {
                entries.clear();
            }
        }
        let tracker = Arc::new(SwitchLiveTracker::new(rest_rect, clicked_rect, on, fill));
        entries
            .entry(runtime_id)
            .or_default()
            .insert(path.to_owned(), Arc::clone(&tracker));
        tracker
    })
}

#[derive(Clone, Copy)]
pub(super) struct SwitchDragEnv {
    pub(super) metrics: SwitchSizeMetrics,
    pub(super) initial_on: bool,
    pub(super) colors: SwitchTrackColors,
    pub(super) reduce_motion: bool,
    pub(super) reduce_transparency: bool,
    pub(super) lens_rebound_duration: Duration,
    pub(super) velocity_stretch: f32,
    pub(super) lens_expand_scale: f32,
    pub(super) rubber_limit: f32,
    pub(super) rubber_coeff: f32,
}

#[inline]
pub(super) fn scaled_switch_lens_rect(rect: [f32; 4], expand_scale: f32) -> [f32; 4] {
    let mul = (expand_scale / 1.55).clamp(0.82, 1.32);
    if (mul - 1.0).abs() < 1e-4 {
        return rect;
    }
    let cx = rect[0] + rect[2] * 0.5;
    let cy = rect[1] + rect[3] * 0.5;
    let w = rect[2] * mul;
    let h = rect[3] * mul;
    [cx - w * 0.5, cy - h * 0.5, w, h]
}

fn apply_switch_down_state(tracker: &SwitchLiveTracker, env: &SwitchDragEnv, pre_t: f32) {
    let clicked_rect = expand_switch_lens_rect(scaled_switch_lens_rect(
        switch_knob_rect_at(env.metrics, pre_t, 1.0, 1.0, 1.0),
        env.lens_expand_scale,
    ));
    let active_fill = lerp_color(
        env.colors.off_pressed,
        env.colors.on_pressed,
        pre_t.clamp(0.0, 1.0),
    );
    if env.reduce_transparency {
        let rt_pressed = rt_switch_knob_rect_at(env.metrics, pre_t, 1.0);
        if env.reduce_motion {
            tracker.idle_rect.snap(rt_pressed);
            tracker.idle_opacity.snap(1.0);
            tracker.lens_opacity.snap(0.0);
            tracker.track_fill.snap(active_fill);
        } else {
            tracker.idle_rect.set(rt_pressed);
            tracker.idle_opacity.set(1.0);
            tracker.lens_opacity.set(0.0);
            tracker.track_fill.set(active_fill);
        }
    } else if env.reduce_motion {
        tracker.lens_rect.snap(clicked_rect);
        tracker.idle_opacity.snap(0.0);
        tracker.lens_opacity.snap(1.0);
        tracker.track_fill.snap(active_fill);
    } else {
        tracker.lens_rect.set(clicked_rect);
        tracker.idle_opacity.set(0.0);
        tracker.lens_opacity.set(1.0);
        tracker.track_fill.set(active_fill);
    }
}

pub(super) fn step_switch_drag_live(
    tracker: &SwitchLiveTracker,
    env: SwitchDragEnv,
    d: &mut Drag,
    tx: &mut Tx,
) -> Option<bool> {
    let rtl = d.direction() == Direction::Rtl;
    let logical_x = if rtl { d.w - d.x } else { d.x };
    let inside = d.x >= -6.0 && d.x <= d.w + 6.0 && d.y >= -6.0 && d.y <= d.h + 6.0;
    let (rest_off, _) = MacSwitch::knob_geometries(env.metrics, false);
    let (rest_on, _) = MacSwitch::knob_geometries(env.metrics, true);
    let travel = (rest_on[0] - rest_off[0]).abs().max(1.0);

    let mut inter = tracker
        .interaction
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    match d.phase {
        Phase::Down => {
            tracker.dragging_active.store(true, Ordering::Relaxed);
            tracker.clear_lens_rebound();
            inter.pointer_down([logical_x, d.y], travel, env.initial_on, env.reduce_motion);
            apply_switch_down_state(tracker, &env, inter.position.target());
            if !env.reduce_transparency && !tracker.is_lens_mounted() {
                tx.local_only();
            } else {
                tx.live_only();
            }
            None
        }
        Phase::Move => {
            let phase = inter.pointer_move([logical_x, d.y], inside, env.reduce_motion);
            let engaged = matches!(phase, PointerPhase::Dragging | PointerPhase::ArmedInside);
            let raw_t = if phase == PointerPhase::Dragging {
                let dx = inter.session.delta()[0];
                let start_t = if env.initial_on { 1.0 } else { 0.0 };
                let unclamped = start_t + dx / travel;
                if env.reduce_motion {
                    unclamped.clamp(0.0, 1.0)
                } else {
                    rubber_band_signed(unclamped, 0.0, 1.0, env.rubber_limit, env.rubber_coeff)
                }
            } else {
                inter.position.target()
            };
            let t = raw_t;
            let [sx, sy] = if phase == PointerPhase::Dragging && !env.reduce_motion {
                let vx = inter.session.velocity_px_per_sec()[0].abs();
                let gain = (env.velocity_stretch / 0.14).clamp(0.0, 3.0);
                let extra = (vx * 0.00018 * gain).clamp(0.0, 0.18);
                let sx = 1.0 + extra;
                [sx, 1.0 / sx.sqrt()]
            } else {
                [1.0, 1.0]
            };
            let lens_rect = expand_switch_lens_rect(scaled_switch_lens_rect(
                switch_knob_rect_at(env.metrics, t, 1.0, sx, sy),
                env.lens_expand_scale,
            ));
            let rest_rect = if env.reduce_transparency {
                rt_switch_knob_rect_at(env.metrics, t, if engaged { 1.0 } else { 0.0 })
            } else {
                switch_knob_rect_at(env.metrics, t, 0.0, 1.0, 1.0)
            };
            let fill = if engaged {
                lerp_color(
                    env.colors.off_pressed,
                    env.colors.on_pressed,
                    t.clamp(0.0, 1.0),
                )
            } else {
                lerp_color(env.colors.off_idle, env.colors.on_idle, t.clamp(0.0, 1.0))
            };
            if env.reduce_motion {
                tracker.lens_rect.snap(lens_rect);
                tracker.idle_rect.snap(rest_rect);
                tracker.track_fill.snap(fill);
            } else if phase == PointerPhase::Dragging {
                tracker.lens_rect.set(lens_rect);
                tracker.idle_rect.snap(rest_rect);
                tracker.track_fill.snap(fill);
            } else {
                tracker.lens_rect.set(lens_rect);
                tracker.idle_rect.set(rest_rect);
                tracker.track_fill.set(fill);
            }
            if env.reduce_transparency {
                tracker.idle_opacity.set(1.0);
                tracker.lens_opacity.set(0.0);
            } else if engaged {
                tracker.idle_opacity.set(0.0);
                tracker.lens_opacity.set(1.0);
            } else {
                tracker.idle_opacity.set(1.0);
                tracker.lens_opacity.set(0.0);
            }
            if engaged && !env.reduce_transparency && !tracker.is_lens_mounted() {
                tx.local_only();
            } else {
                tx.live_only();
            }
            None
        }
        Phase::Up => {
            tracker.dragging_active.store(false, Ordering::Relaxed);
            if !env.reduce_motion && !env.reduce_transparency && tracker.is_lens_mounted() {
                tracker.arm_lens_rebound(env.lens_rebound_duration);
                tx.wake_after(env.lens_rebound_duration + Duration::from_millis(16));
            } else {
                tracker.clear_lens_rebound();
            }
            let committed = if d.cancelled() {
                inter.cancel(env.reduce_motion);
                None
            } else {
                inter.pointer_up([logical_x, d.y], inside, env.reduce_motion)
            };
            let final_on = committed.unwrap_or(env.initial_on);
            let (final_rest, final_clicked) = MacSwitch::knob_geometries(env.metrics, final_on);
            let final_clicked = expand_switch_lens_rect(scaled_switch_lens_rect(
                final_clicked,
                env.lens_expand_scale,
            ));
            let final_fill = if final_on {
                env.colors.on_idle
            } else {
                env.colors.off_idle
            };
            if env.reduce_motion {
                tracker.idle_rect.snap(final_rest);
                tracker.lens_rect.snap(final_clicked);
                tracker.idle_opacity.snap(1.0);
                tracker.lens_opacity.snap(0.0);
                tracker.track_fill.snap(final_fill);
            } else {
                tracker.idle_rect.set(final_rest);
                tracker.lens_rect.set(final_clicked);
                tracker.idle_opacity.set(1.0);
                tracker.lens_opacity.set(0.0);
                tracker.track_fill.set(final_fill);
            }
            let toggled = committed.is_some_and(|next| next != env.initial_on);
            if !toggled {
                tx.live_only();
            }
            committed.filter(|&next| next != env.initial_on)
        }
    }
}

pub(super) type BindSwitchToggleFn = Box<dyn FnOnce(El, Arc<SwitchLiveTracker>, SwitchDragEnv) -> El>;

