//! Live GPU transform handles, VSync pointer-move coalescing, and cached vector ruler geometry
//! for [`super::state::ShotOverlayState`].

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rune::{Color, Live, Shape};

use super::loupe_view::{LOUPE_H_DIP, LOUPE_W_DIP};
use super::placement::{SHOT_VIEWPORT_MARGIN_DIP, compute_loupe_placement};
use super::state::ShotOverlayState;

/// VSync coalescing cadence (~125 Hz) for high-polling-rate (500-1000 Hz) mice so pointer move
/// callbacks do not flood overlay state sync and tree rebuilds on every HID packet.
const SHOT_POINTER_VSYNC_INTERVAL: Duration = Duration::from_micros(8_000);
const MAX_LIVE_SLOTS: usize = 16;
const MAX_RULER_CACHE_ENTRIES: usize = 16;

pub(crate) const HINT_CARD_W_DIP: f32 = 256.0;
pub(crate) const HINT_CARD_H_DIP: f32 = 92.0;

/// GPU-side [`Live`] transform handles driven directly on pointer move without rebuilding the
/// full overlay element tree.
#[derive(Clone)]
pub(crate) struct ShotOverlayLiveHandles {
    pub(crate) crosshair_h_offset: Live<[f32; 2]>,
    pub(crate) crosshair_v_offset: Live<[f32; 2]>,
    pub(crate) crosshair_opacity: Live<f32>,
    pub(crate) loupe_offset: Live<[f32; 2]>,
    pub(crate) hint_card_offset: Live<[f32; 2]>,
}

impl Default for ShotOverlayLiveHandles {
    fn default() -> Self {
        Self {
            crosshair_h_offset: Live::new([0.0, 0.0]),
            crosshair_v_offset: Live::new([0.0, 0.0]),
            crosshair_opacity: Live::new(0.0),
            loupe_offset: Live::new([0.0, 0.0]),
            hint_card_offset: Live::new([SHOT_VIEWPORT_MARGIN_DIP, 0.0]),
        }
    }
}

struct ShotOverlayLiveSlot {
    state_addr: usize,
    handles: ShotOverlayLiveHandles,
    last_dispatch_at: Option<Instant>,
    last_dispatched_pos: Option<(f32, f32)>,
    pending_move: Option<(f32, f32)>,
}

impl ShotOverlayLiveSlot {
    fn new(state_addr: usize) -> Self {
        Self {
            state_addr,
            handles: ShotOverlayLiveHandles::default(),
            last_dispatch_at: None,
            last_dispatched_pos: None,
            pending_move: None,
        }
    }
}

fn live_slot_pool() -> &'static Mutex<Vec<ShotOverlayLiveSlot>> {
    static POOL: OnceLock<Mutex<Vec<ShotOverlayLiveSlot>>> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(Vec::with_capacity(4)))
}

#[inline]
fn state_addr(state: &ShotOverlayState) -> usize {
    std::ptr::from_ref(state) as usize
}

#[inline]
pub(crate) fn compute_hint_card_origin(state: &ShotOverlayState, cursor: Option<(f32, f32)>) -> (f32, f32) {
    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let vh = state.viewport_h_dip.max(200.0);
    let vw = state.viewport_w_dip.max(320.0);
    let default_y = (vh - HINT_CARD_H_DIP - margin).max(margin);
    let dodge_right = cursor.is_some_and(|(cx, cy)| {
        cx < HINT_CARD_W_DIP + margin + 32.0 && cy > default_y - 32.0
    });
    let card_x = if dodge_right {
        (vw - HINT_CARD_W_DIP - margin).max(margin)
    } else {
        margin
    };
    (card_x, default_y)
}

fn snap_handles_from_state(
    handles: &ShotOverlayLiveHandles,
    state: &ShotOverlayState,
    cursor_override: Option<(f32, f32)>,
) {
    let vw = state.viewport_w_dip.max(1.0);
    let vh = state.viewport_h_dip.max(1.0);
    let cursor = cursor_override.or(state.cursor_dip);

    if let Some((cx, cy)) = cursor {
        handles.crosshair_h_offset.snap([0.0, cy.clamp(0.0, vh)]);
        handles.crosshair_v_offset.snap([cx.clamp(0.0, vw), 0.0]);
        handles.crosshair_opacity.snap(1.0);
    } else {
        handles.crosshair_opacity.snap(0.0);
    }

    let (loupe_cx, loupe_cy) = cursor_override.unwrap_or((
        state.loupe.cursor_x_dip,
        state.loupe.cursor_y_dip,
    ));
    let (lx, ly) = compute_loupe_placement(
        loupe_cx,
        loupe_cy,
        vw,
        vh,
        LOUPE_W_DIP,
        LOUPE_H_DIP,
    );
    handles.loupe_offset.snap([lx, ly]);

    let (hint_x, _hint_y) = compute_hint_card_origin(state, cursor);
    handles.hint_card_offset.snap([hint_x, 0.0]);
}

fn with_live_slot<R>(state: &ShotOverlayState, f: impl FnOnce(&mut ShotOverlayLiveSlot) -> R) -> R {
    let addr = state_addr(state);
    let mut guard = live_slot_pool().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = guard.iter().position(|slot| slot.state_addr == addr) {
        return f(&mut guard[pos]);
    }
    if guard.len() >= MAX_LIVE_SLOTS {
        guard.remove(0);
    }
    guard.push(ShotOverlayLiveSlot::new(addr));
    let last = guard.len() - 1;
    f(&mut guard[last])
}

/// Fetches (or initializes) and snaps GPU [`Live`] transform handles for `state` during view build.
pub(crate) fn sync_overlay_live_handles(state: &ShotOverlayState) -> ShotOverlayLiveHandles {
    with_live_slot(state, |slot| {
        snap_handles_from_state(&slot.handles, state, None);
        slot.handles.clone()
    })
}

/// Updates live crosshair/loupe/hint transforms immediately and applies VSync frame coalescing for
/// high-frequency pointer move callbacks. Returns `Some((x, y))` when the host callback should run.
pub(crate) fn update_live_cursor_and_batch_move(
    state: &mut ShotOverlayState,
    x: f32,
    y: f32,
) -> Option<(f32, f32)> {
    state.cursor_dip = Some((x, y));
    state.loupe.cursor_x_dip = x;
    state.loupe.cursor_y_dip = y;

    let now = Instant::now();
    with_live_slot(state, |slot| {
        snap_handles_from_state(&slot.handles, state, Some((x, y)));
        let should_dispatch = slot.last_dispatch_at.is_none_or(|last| {
            now.saturating_duration_since(last) >= SHOT_POINTER_VSYNC_INTERVAL
        });
        if should_dispatch {
            slot.last_dispatch_at = Some(now);
            slot.last_dispatched_pos = Some((x, y));
            slot.pending_move = None;
            Some((x, y))
        } else {
            slot.pending_move = Some((x, y));
            None
        }
    })
}

/// Snaps live handles and resets pointer-move pacing when a drag begins.
pub(crate) fn reset_pointer_batch_on_down(state: &mut ShotOverlayState, x: f32, y: f32) {
    state.cursor_dip = Some((x, y));
    state.loupe.cursor_x_dip = x;
    state.loupe.cursor_y_dip = y;
    with_live_slot(state, |slot| {
        snap_handles_from_state(&slot.handles, state, Some((x, y)));
        slot.last_dispatch_at = None;
        slot.last_dispatched_pos = Some((x, y));
        slot.pending_move = None;
    });
}

/// Flushes any coalesced trailing pointer position before `on_pointer_up` commits a drag/annotation.
pub(crate) fn take_pending_move_for_up(
    state: &ShotOverlayState,
    x: f32,
    y: f32,
) -> Option<(f32, f32)> {
    with_live_slot(state, |slot| {
        let had_pending = slot.pending_move.take().is_some();
        let moved_since_last = slot.last_dispatched_pos.is_none_or(|(lx, ly)| {
            (lx - x).abs() > 0.25 || (ly - y).abs() > 0.25
        });
        slot.last_dispatch_at = None;
        slot.last_dispatched_pos = Some((x, y));
        if had_pending || moved_since_last {
            Some((x, y))
        } else {
            None
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RulerShapeKey {
    horizontal: bool,
    span_tenths: u32,
    scale_centis: u32,
    color_bits: [u32; 4],
}

fn ruler_shape_cache() -> &'static Mutex<Vec<(RulerShapeKey, Shape)>> {
    static CACHE: OnceLock<Mutex<Vec<(RulerShapeKey, Shape)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::with_capacity(8)))
}

/// Returns a cached single-[`Shape`] tick strip for either the horizontal top ruler or vertical
/// left ruler, collapsing 280+ unkeyed tick elements into 2 GPU vector shapes.
pub(crate) fn cached_ruler_ticks_shape(
    horizontal: bool,
    span_dip: f32,
    scale: f32,
    tick_color: Color,
) -> Shape {
    let span = span_dip.max(1.0);
    let key = RulerShapeKey {
        horizontal,
        span_tenths: (span * 10.0).round() as u32,
        scale_centis: (scale * 100.0).round() as u32,
        color_bits: [
            tick_color.r.to_bits(),
            tick_color.g.to_bits(),
            tick_color.b.to_bits(),
            tick_color.a.to_bits(),
        ],
    };

    {
        let guard = ruler_shape_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, shape)) = guard.iter().find(|(k, _)| *k == key) {
            return shape.clone();
        }
    }

    let step_phys = 10_i32;
    let max_ticks = if horizontal {
        ((span * scale) as i32 / step_phys).clamp(0, 160)
    } else {
        ((span * scale) as i32 / step_phys).clamp(0, 120)
    };

    let mut shape = if horizontal {
        Shape::new().view_box(span, 16.0)
    } else {
        Shape::new().view_box(16.0, span)
    };

    for idx in 0..=max_ticks {
        let px = idx * step_phys;
        let pos_dip = px as f32 / scale;
        if pos_dip > span {
            break;
        }
        let tick_len = if px % 100 == 0 {
            10.0
        } else if px % 50 == 0 {
            7.0
        } else {
            4.0
        };
        let rect = if horizontal {
            let x0 = pos_dip;
            let x1 = (pos_dip + 1.0).min(span);
            let y0 = 16.0 - tick_len;
            [[x0, y0], [x1, y0], [x1, 16.0], [x0, 16.0]]
        } else {
            let x0 = 16.0 - tick_len;
            let y0 = pos_dip;
            let y1 = (pos_dip + 1.0).min(span);
            [[x0, y0], [16.0, y0], [16.0, y1], [x0, y1]]
        };
        shape = shape.fill(rect, tick_color);
    }

    let mut guard = ruler_shape_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, existing)) = guard.iter().find(|(k, _)| *k == key) {
        return existing.clone();
    }
    if guard.len() >= MAX_RULER_CACHE_ENTRIES {
        guard.remove(0);
    }
    guard.push((key, shape.clone()));
    shape
}
