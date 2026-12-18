//! Continuous slider physics controller, live `MagnifyLens` tracker, and drag step handler.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{Color, Direction, Drag, Live, Phase, Spring, Tx};

use crate::interaction::{
    PointerSession, RUBBER_BAND_CONTROL_COEFF, RUBBER_BAND_CONTROL_LIMIT, Spring1D,
    TransientGlassDriver, rubber_band_signed,
};

use crate::controls::{read_ref, write_ref};

use super::{
    SLIDER_FINE_SCRUB_SCALE, SLIDER_TRACK_FLY_SPRING, SliderBinding, apply_slider_magnetic_detent,
};

const MAX_CACHED_SLIDER_TRACKERS: usize = 256;
const LENS_OPACITY_EPS: f32 = 0.001;

/// Computes a conservative settle window for the slider `MagnifyLens` release fade-out spring
/// (`1.0 -> 0.0`) so the glass lens stays mounted until convergence before unmounting.
#[inline]
pub(super) fn slider_lens_rebound_duration(spring: Spring, reduce_motion: bool) -> Duration {
    if reduce_motion
        || spring == Spring::NONE
        || !spring.duration.is_finite()
        || spring.duration <= 0.0
    {
        return Duration::ZERO;
    }
    let omega = std::f32::consts::TAU / spring.duration.max(0.05);
    let zeta = spring.zeta().clamp(0.45, 2.0);
    let settle_s = (7.601 / (zeta * omega) + 0.06).clamp(0.18, 1.20);
    Duration::from_secs_f32(settle_s)
}

/// Stateful macOS 27 continuous physics controller for [`super::MacSlider`] (`interactions.md` §1.3):
/// - Grab-offset zero-jump on knob hit vs `0.22s` spring fly-in on track click.
/// - `±3.5px` magnetic detents (ticks + center-biased midpoint).
/// - `Option / Alt` `0.25x` fine-scrub disabling all detents.
/// - Rubber-band visual overshoot outside `[0.0, 1.0]` while keeping logical value clamped.
/// - `TransientGlassDriver::slider_lens()` (`Convex Squircle`, `frost_mix -> 0.0`).
#[derive(Clone, Debug)]
pub struct MacSliderInteraction {
    pub session: PointerSession,
    pub visual_frac: Spring1D,
    pub glass: TransientGlassDriver,
    grab_offset_x: f32,
    hit_knob: bool,
    last_pointer_x: f32,
    fine_anchor_px: Option<f32>,
    fine_anchor_frac: f32,
    last_logical_frac: f32,
    pre_drag_frac: f32,
    travel_px: f32,
    knob_w: f32,
    center_biased: bool,
    ticks: Option<usize>,
}

impl MacSliderInteraction {
    /// Creates a settled slider interaction controller initialized at `frac ∈ [0.0, 1.0]`.
    pub fn new(initial_frac: f32, center_biased: bool, ticks: Option<usize>) -> Self {
        let f = initial_frac.clamp(0.0, 1.0);
        Self {
            session: PointerSession::new(),
            visual_frac: Spring1D::from_apple(f, 0.22, 1.0),
            glass: TransientGlassDriver::slider_lens(),
            grab_offset_x: 0.0,
            hit_knob: false,
            last_pointer_x: 0.0,
            fine_anchor_px: None,
            fine_anchor_frac: f,
            last_logical_frac: f,
            pre_drag_frac: f,
            travel_px: 160.0,
            knob_w: 20.0,
            center_biased,
            ticks,
        }
    }

    /// Starts a pointer press at logical `x` inside `[0, track_width]`.
    /// Returns `(jumped_to_frac, hit_knob)`: `Some(new_frac)` when clicking empty track (fly-in),
    /// or `None` when grabbing the knob (zero-jump).
    #[allow(clippy::too_many_arguments)]
    pub fn pointer_down(
        &mut self,
        logical_x: f32,
        y: f32,
        track_width: f32,
        knob_w: f32,
        current_frac: f32,
        fine_scrub: bool,
        reduce_motion: bool,
    ) -> (Option<f32>, bool) {
        let f = current_frac.clamp(0.0, 1.0);
        self.knob_w = knob_w.max(4.0);
        self.travel_px = (track_width - self.knob_w).max(1.0);
        self.pre_drag_frac = f;
        self.last_logical_frac = f;
        self.last_pointer_x = logical_x;
        self.fine_anchor_px = None;
        self.session.begin([logical_x, y]);
        self.glass.set_active(true, reduce_motion);

        let knob_center = self.knob_w * 0.5 + f * self.travel_px;
        let offset = logical_x - knob_center;
        if offset.abs() <= self.knob_w * 0.5 + 2.0 {
            self.hit_knob = true;
            self.grab_offset_x = offset;
            self.visual_frac.snap(f);
            (None, true)
        } else {
            self.hit_knob = false;
            self.grab_offset_x = 0.0;
            let raw = ((logical_x - self.knob_w * 0.5) / self.travel_px).clamp(0.0, 1.0);
            let snapped = apply_slider_magnetic_detent(
                raw,
                self.travel_px,
                self.center_biased,
                self.ticks,
                fine_scrub,
            );
            self.last_logical_frac = snapped;
            // Track click triggers 0.22s spring fly-in (`interactions.md` §1.3).
            self.visual_frac
                .set_target_with_motion(snapped, reduce_motion);
            (Some(snapped), false)
        }
    }

    /// Updates continuous drag at logical `x`, returning `(logical_frac, visual_overshoot_frac)`.
    pub fn pointer_move(
        &mut self,
        logical_x: f32,
        y: f32,
        fine_scrub: bool,
        reduce_motion: bool,
    ) -> (f32, f32) {
        self.session.update([logical_x, y], true);
        let raw_unclamped = if fine_scrub {
            let anchor_x = *self.fine_anchor_px.get_or_insert_with(|| {
                self.fine_anchor_frac = self.last_logical_frac;
                self.last_pointer_x
            });
            self.fine_anchor_frac
                + ((logical_x - anchor_x) * SLIDER_FINE_SCRUB_SCALE) / self.travel_px
        } else {
            self.fine_anchor_px = None;
            ((logical_x - self.grab_offset_x) - self.knob_w * 0.5) / self.travel_px
        };
        self.last_pointer_x = logical_x;

        let logical = if (0.0..=1.0).contains(&raw_unclamped) {
            apply_slider_magnetic_detent(
                raw_unclamped,
                self.travel_px,
                self.center_biased,
                self.ticks,
                fine_scrub,
            )
        } else {
            raw_unclamped.clamp(0.0, 1.0)
        };
        let visual = if reduce_motion {
            logical
        } else {
            rubber_band_signed(
                raw_unclamped,
                0.0,
                1.0,
                RUBBER_BAND_CONTROL_LIMIT,
                RUBBER_BAND_CONTROL_COEFF,
            )
        };
        self.last_logical_frac = logical;
        self.visual_frac.snap(visual);
        self.glass
            .set_drag_velocity(self.session.velocity_px_per_sec()[0], reduce_motion);
        (logical, visual)
    }

    /// Completes drag or reverts to `pre_drag_frac` on cancel, returning final logical fraction.
    pub fn pointer_up(&mut self, cancelled: bool, reduce_motion: bool) -> f32 {
        if cancelled {
            self.session.cancel();
            self.last_logical_frac = self.pre_drag_frac;
        } else {
            let pos = self.session.current_pos();
            self.session.end(pos, true);
        }
        self.fine_anchor_px = None;
        self.glass.set_active(false, reduce_motion);
        self.glass.set_drag_velocity(0.0, reduce_motion);
        self.visual_frac
            .set_target_with_motion(self.last_logical_frac, reduce_motion);
        self.last_logical_frac
    }

    /// Steps internal fly-in & `MagnifyLens` springs by `dt` seconds.
    pub fn step(&mut self, dt: f32, reduce_motion: bool) -> (f32, f32) {
        let vf = self.visual_frac.step_with_motion(dt, reduce_motion);
        let glass = self.glass.step(dt, reduce_motion);
        (vf, glass.presence)
    }

    /// Current grab offset recorded on `pointer_down` (`0.0` for track clicks).
    #[inline]
    pub const fn grab_offset_x(&self) -> f32 {
        self.grab_offset_x
    }

    /// Whether the most recent `pointer_down` hit the knob directly (`true`) or track (`false`).
    #[inline]
    pub const fn hit_knob(&self) -> bool {
        self.hit_knob
    }

    /// Returns `true` while any internal spring needs frames.
    #[inline]
    pub fn is_animating(&self) -> bool {
        self.visual_frac.is_animating() || self.glass.is_animating()
    }
}

pub(super) struct SliderLiveTracker {
    dragging_active: AtomicBool,
    lens_mounted: AtomicBool,
    lens_rebound_until: Mutex<Option<Instant>>,
    pub(super) idle_opacity: Live<f32>,
    pub(super) lens_opacity: Live<f32>,
    pub(super) lens_rect: Live<[f32; 4]>,
    pub(super) track_fill: Live<Color>,
    fine_anchor: Mutex<Option<(f32, f32)>>,
    last_drag_sample: Mutex<Option<(Instant, f32)>>,
}

impl SliderLiveTracker {
    fn new(lens_rect: [f32; 4], track_fill: Color) -> Self {
        Self {
            dragging_active: AtomicBool::new(false),
            lens_mounted: AtomicBool::new(false),
            lens_rebound_until: Mutex::new(None),
            idle_opacity: Live::new(1.0),
            lens_opacity: Live::new(0.0),
            lens_rect: Live::new(lens_rect),
            track_fill: Live::new(track_fill),
            fine_anchor: Mutex::new(None),
            last_drag_sample: Mutex::new(None),
        }
    }

    /// Returns `true` while the slider is actively pressed/dragging, has non-zero lens opacity,
    /// or is still completing its release rebound animation; returns `false` in fully settled
    /// rest state so resting sliders mount zero `liquid_glass` nodes.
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
        lens_rect: [f32; 4],
        forced_lens: bool,
        track_fill: Color,
        reduce_motion: bool,
        reduce_transparency: bool,
        rebound_duration: Duration,
    ) {
        if self.dragging_active.load(Ordering::Relaxed) {
            return;
        }
        let was_lens_visible = rune::Live::get(&self.lens_opacity) > LENS_OPACITY_EPS;
        if reduce_transparency {
            self.clear_lens_rebound();
            self.idle_opacity.snap(1.0);
            self.lens_opacity.snap(0.0);
            self.lens_rect.snap(lens_rect);
            if reduce_motion {
                self.track_fill.snap(track_fill);
            } else {
                self.track_fill.set(track_fill);
            }
        } else if forced_lens {
            self.clear_lens_rebound();
            self.idle_opacity.snap(0.0);
            self.lens_opacity.snap(1.0);
            self.lens_rect.snap(lens_rect);
            self.track_fill.snap(track_fill);
        } else if reduce_motion {
            self.clear_lens_rebound();
            self.idle_opacity.snap(1.0);
            self.lens_opacity.snap(0.0);
            self.lens_rect.snap(lens_rect);
            self.track_fill.snap(track_fill);
        } else {
            if was_lens_visible {
                self.arm_lens_rebound(rebound_duration);
            }
            self.idle_opacity.set(1.0);
            self.lens_opacity.set(0.0);
            self.lens_rect.set(lens_rect);
            self.track_fill.set(track_fill);
        }
    }
}

type SliderTrackerCache = HashMap<u64, HashMap<String, Arc<SliderLiveTracker>>>;

thread_local! {
    static SLIDER_TRACKERS: RefCell<SliderTrackerCache> = RefCell::new(HashMap::new());
}

pub(super) fn cached_slider_tracker(
    key: &str,
    lens_rect: [f32; 4],
    track_fill: Color,
) -> Arc<SliderLiveTracker> {
    let runtime_id = rune::current_runtime_id();
    SLIDER_TRACKERS.with(|cache| {
        let mut entries = cache.borrow_mut();
        if let Some(existing) = entries.get(&runtime_id).and_then(|m| m.get(key)) {
            return Arc::clone(existing);
        }
        let total: usize = entries.values().map(HashMap::len).sum();
        if total >= MAX_CACHED_SLIDER_TRACKERS {
            for bucket in entries.values_mut() {
                bucket.retain(|_, t| Arc::strong_count(t) > 1);
            }
            entries.retain(|_, bucket| !bucket.is_empty());
            if entries.values().map(HashMap::len).sum::<usize>() >= MAX_CACHED_SLIDER_TRACKERS {
                entries.clear();
            }
        }
        let tracker = Arc::new(SliderLiveTracker::new(lens_rect, track_fill));
        entries
            .entry(runtime_id)
            .or_default()
            .insert(key.to_owned(), Arc::clone(&tracker));
        tracker
    })
}

#[derive(Clone, Copy)]
pub(super) struct SliderVisualEnv {
    pub(super) rest_kw: f32,
    pub(super) clicked_kw: f32,
    pub(super) clicked_kh: f32,
    pub(super) hit_h: f32,
    pub(super) edge_to_edge: bool,
    pub(super) track_idle_fill: Color,
    pub(super) track_pressed_fill: Color,
    pub(super) reduce_motion: bool,
    pub(super) reduce_transparency: bool,
    pub(super) lens_rebound_duration: Duration,
    pub(super) velocity_stretch: f32,
    pub(super) lens_expand_scale: f32,
    pub(super) rubber_limit: f32,
    pub(super) rubber_coeff: f32,
}

struct DragStepCtx<'a> {
    b: SliderBinding,
    live: &'a Rc<RefCell<f32>>,
    tracker: &'a SliderLiveTracker,
    vis: SliderVisualEnv,
    w: f32,
    travel: f32,
    fine_scrub: bool,
    exp_mul: f32,
}

#[inline]
fn drag_logical_x(d: &Drag, x: f32) -> f32 {
    if d.direction() == Direction::Rtl {
        d.w - x
    } else {
        x
    }
}

#[inline]
fn drag_raw_frac(lx: f32, knob_w: f32, travel: f32) -> f32 {
    if travel > 0.0 {
        (lx - knob_w * 0.5) / travel
    } else {
        0.0
    }
}

#[inline]
fn drag_to_value(b: SliderBinding, travel: f32, raw_frac: f32, fine_scrub: bool) -> f32 {
    let detented = if (0.0..=1.0).contains(&raw_frac) {
        apply_slider_magnetic_detent(raw_frac, travel, b.center_biased, b.ticks, fine_scrub)
    } else {
        raw_frac.clamp(0.0, 1.0)
    };
    b.value_for_frac(detented, !fine_scrub)
}

#[inline]
fn drag_grab_offset(b: SliderBinding, d: &Drag, travel: f32, pre_value: f32) -> f32 {
    let knob_center = b.knob_w * 0.5 + b.frac(pre_value) * travel;
    let start_lx = drag_logical_x(d, d.start_x);
    if (start_lx - knob_center).abs() <= b.knob_w * 0.5 + 2.0 {
        start_lx - knob_center
    } else {
        0.0
    }
}

#[inline]
fn drag_lens_rect(
    vis: SliderVisualEnv,
    w: f32,
    travel: f32,
    exp_mul: f32,
    visual_frac: f32,
    stretch: [f32; 2],
) -> [f32; 4] {
    let cx = if vis.edge_to_edge {
        visual_frac * w
    } else {
        vis.rest_kw * 0.5 + visual_frac * travel
    };
    let gw = (vis.clicked_kw * exp_mul + 2.0) * stretch[0];
    let gh = (vis.clicked_kh * exp_mul + 2.0) * stretch[1];
    let lx = cx - gw * 0.5;
    let ly = (vis.hit_h - gh) * 0.5;
    [lx, ly, gw, gh]
}

fn handle_slider_drag_down(
    ctx: &DragStepCtx<'_>,
    d: &mut Drag,
    tx: &mut Tx,
    emit: &mut impl FnMut(f32, bool, &mut Tx),
) {
    let pre = read_ref(ctx.live);
    d.data = pre;
    if let Ok(mut slot) = ctx.tracker.fine_anchor.lock() {
        *slot = None;
    }
    let lx = drag_logical_x(d, d.x);
    if let Ok(mut slot) = ctx.tracker.last_drag_sample.lock() {
        *slot = Some((Instant::now(), lx));
    }
    ctx.tracker.dragging_active.store(true, Ordering::Relaxed);
    ctx.tracker.clear_lens_rebound();
    let knob_center = ctx.b.knob_w * 0.5 + ctx.b.frac(pre) * ctx.travel;
    let hit_knob = (lx - knob_center).abs() <= ctx.b.knob_w * 0.5 + 2.0;

    let visual_f = if !hit_knob {
        // Track click: jump value and fly thumb smoothly on 0.22s spring.
        let raw = drag_raw_frac(lx, ctx.b.knob_w, ctx.travel);
        let next = drag_to_value(ctx.b, ctx.travel, raw, ctx.fine_scrub);
        write_ref(ctx.live, next);
        if !ctx.vis.reduce_motion {
            tx.motion(SLIDER_TRACK_FLY_SPRING);
        }
        emit(next, false, tx);
        ctx.b.frac(next)
    } else {
        if !ctx.vis.reduce_transparency && !ctx.tracker.is_lens_mounted() {
            tx.local_only();
        } else {
            tx.live_only();
        }
        ctx.b.frac(pre)
    };

    let lr = drag_lens_rect(ctx.vis, ctx.w, ctx.travel, ctx.exp_mul, visual_f, [1.0, 1.0]);
    if ctx.vis.reduce_transparency {
        ctx.tracker.idle_opacity.snap(1.0);
        ctx.tracker.lens_opacity.snap(0.0);
        ctx.tracker.lens_rect.snap(lr);
        if ctx.vis.reduce_motion {
            ctx.tracker.track_fill.snap(ctx.vis.track_pressed_fill);
        } else {
            ctx.tracker.track_fill.set(ctx.vis.track_pressed_fill);
        }
    } else if ctx.vis.reduce_motion {
        ctx.tracker.idle_opacity.snap(0.0);
        ctx.tracker.lens_opacity.snap(1.0);
        ctx.tracker.lens_rect.snap(lr);
        ctx.tracker.track_fill.snap(ctx.vis.track_pressed_fill);
    } else {
        ctx.tracker.idle_opacity.set(0.0);
        ctx.tracker.lens_opacity.set(1.0);
        ctx.tracker.lens_rect.set(lr);
        ctx.tracker.track_fill.set(ctx.vis.track_pressed_fill);
    }
}

fn handle_slider_drag_move(
    ctx: &DragStepCtx<'_>,
    d: &Drag,
    tx: &mut Tx,
    emit: &mut impl FnMut(f32, bool, &mut Tx),
) {
    let grab = drag_grab_offset(ctx.b, d, ctx.travel, d.data);
    let lx = drag_logical_x(d, d.x);
    let now = Instant::now();
    let vx = if let Ok(mut slot) = ctx.tracker.last_drag_sample.lock() {
        let vel = if let Some((prev_t, prev_x)) = *slot {
            let dt = now.saturating_duration_since(prev_t).as_secs_f32().max(0.004);
            ((lx - prev_x) / dt).clamp(-2400.0, 2400.0)
        } else {
            0.0
        };
        *slot = Some((now, lx));
        vel
    } else {
        0.0
    };

    let raw_frac = if ctx.fine_scrub {
        let mut guard = ctx
            .tracker
            .fine_anchor
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (anchor_x, anchor_frac) = *guard.get_or_insert_with(|| {
            let cur = ctx.b.frac(read_ref(ctx.live));
            (lx, cur)
        });
        if ctx.travel > 0.0 {
            anchor_frac + ((lx - anchor_x) * SLIDER_FINE_SCRUB_SCALE) / ctx.travel
        } else {
            anchor_frac
        }
    } else {
        if let Ok(mut guard) = ctx.tracker.fine_anchor.lock() {
            *guard = None;
        }
        drag_raw_frac(lx - grab, ctx.b.knob_w, ctx.travel)
    };

    let next = drag_to_value(ctx.b, ctx.travel, raw_frac, ctx.fine_scrub);
    let visual_frac = if ctx.vis.reduce_motion {
        ctx.b.frac(next)
    } else if !(0.0..=1.0).contains(&raw_frac) {
        rubber_band_signed(
            raw_frac,
            0.0,
            1.0,
            ctx.vis.rubber_limit,
            ctx.vis.rubber_coeff,
        )
    } else {
        ctx.b.frac(next)
    };
    let stretch = if ctx.vis.reduce_motion {
        [1.0, 1.0]
    } else {
        let overscroll = (raw_frac - raw_frac.clamp(0.0, 1.0)).abs();
        let vel_gain = (ctx.vis.velocity_stretch / 0.14).clamp(0.0, 3.0);
        let stretch = (vx.abs() * 0.00011 * vel_gain + overscroll * 0.36).clamp(0.0, 0.22);
        let sx = 1.0 + stretch;
        [sx, 1.0 / sx.sqrt()]
    };
    let lr = drag_lens_rect(
        ctx.vis,
        ctx.w,
        ctx.travel,
        ctx.exp_mul,
        visual_frac,
        stretch,
    );
    if ctx.vis.reduce_motion {
        ctx.tracker.lens_rect.snap(lr);
    } else {
        ctx.tracker.lens_rect.set(lr);
    }
    write_ref(ctx.live, next);
    tx.instant();
    emit(next, false, tx);
}

fn handle_slider_drag_up(
    ctx: &DragStepCtx<'_>,
    d: &Drag,
    tx: &mut Tx,
    emit: &mut impl FnMut(f32, bool, &mut Tx),
) {
    ctx.tracker.dragging_active.store(false, Ordering::Relaxed);
    if !ctx.vis.reduce_motion && !ctx.vis.reduce_transparency && ctx.tracker.is_lens_mounted() {
        ctx.tracker.arm_lens_rebound(ctx.vis.lens_rebound_duration);
        tx.wake_after(ctx.vis.lens_rebound_duration + Duration::from_millis(16));
    } else {
        ctx.tracker.clear_lens_rebound();
    }
    if let Ok(mut slot) = ctx.tracker.fine_anchor.lock() {
        *slot = None;
    }
    if let Ok(mut slot) = ctx.tracker.last_drag_sample.lock() {
        *slot = None;
    }
    let final_val = if d.cancelled() {
        write_ref(ctx.live, d.data);
        emit(d.data, true, tx);
        d.data
    } else {
        let grab = drag_grab_offset(ctx.b, d, ctx.travel, d.data);
        let lx = drag_logical_x(d, d.x);
        let next = if ctx.fine_scrub {
            read_ref(ctx.live)
        } else {
            let raw = drag_raw_frac(lx - grab, ctx.b.knob_w, ctx.travel);
            drag_to_value(ctx.b, ctx.travel, raw, ctx.fine_scrub)
        };
        write_ref(ctx.live, next);
        emit(next, true, tx);
        next
    };
    let lr = drag_lens_rect(
        ctx.vis,
        ctx.w,
        ctx.travel,
        ctx.exp_mul,
        ctx.b.frac(final_val),
        [1.0, 1.0],
    );
    if ctx.vis.reduce_motion {
        ctx.tracker.idle_opacity.snap(1.0);
        ctx.tracker.lens_opacity.snap(0.0);
        ctx.tracker.lens_rect.snap(lr);
        ctx.tracker.track_fill.snap(ctx.vis.track_idle_fill);
    } else {
        ctx.tracker.idle_opacity.set(1.0);
        ctx.tracker.lens_opacity.set(0.0);
        ctx.tracker.lens_rect.set(lr);
        ctx.tracker.track_fill.set(ctx.vis.track_idle_fill);
    }
}

pub(super) fn handle_slider_drag(
    b: SliderBinding,
    live: &Rc<RefCell<f32>>,
    tracker: &SliderLiveTracker,
    vis: SliderVisualEnv,
    d: &mut Drag,
    tx: &mut Tx,
    mut emit: impl FnMut(f32, bool, &mut Tx),
) {
    let w = d.w.max(b.knob_w);
    let travel = (w - b.knob_w).max(0.0);
    let ctx = DragStepCtx {
        b,
        live,
        tracker,
        vis,
        w,
        travel,
        fine_scrub: tx.mods().alt,
        exp_mul: (vis.lens_expand_scale / 1.55).clamp(0.82, 1.32),
    };
    match d.phase {
        Phase::Down => handle_slider_drag_down(&ctx, d, tx, &mut emit),
        Phase::Move => handle_slider_drag_move(&ctx, d, tx, &mut emit),
        Phase::Up => handle_slider_drag_up(&ctx, d, tx, &mut emit),
    }
}
