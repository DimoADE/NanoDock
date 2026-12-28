//! Exact-deadline zero-idle-wakeup poll loop, motion spring stepper, live clock tick scheduling,
//! and root declarative Rune view function for desktop widgets.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::{Cx, El, Tx, el};
use shell_ui::motion::{
    AnalyticSpring1D, SPRING_WIDGET_DOTS_REVEAL, SPRING_WIDGET_GRID_SNAP,
    SPRING_WIDGET_STACK_RELAY, SPRING_WIDGET_VALUE_SMOOTH,
};
use shell_widget_ir::{KeyedWidgetNode, WidgetHealthState, WidgetNode};

use super::card::{DRAG_SURFACE_CONTRACT_DELAY_SECS, render_desktop_widget_card};
use super::stack_motion::render_external_drag_preview;
use super::state::{DesktopWidgetCardView, DesktopWidgetsState};

/// Target wake interval for [`ClockTickMode::Sweep`] (~30 fps instead of 120–240 fps VSync).
const SWEEP_CLOCK_WAKE_INTERVAL_SECS: f64 = 0.033;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ClockTickMode {
    Minute,
    Second,
    Sweep,
}

/// Exact-deadline poll driving 30 fps clock sweep, spring grid snap, stack flip,
/// smooth metric bars, Smart Stack dot auto-hide (`1.8s`), and Dev Mode 2Hz flash blink with
/// **0 idle wakeups** once springs settle, occluded, or no live clock is active.
pub fn desktop_widgets_poll(s: &mut DesktopWidgetsState, now: f64, tx: &mut Tx) -> bool {
    if !s.cards_cache_synced && !s.cards.is_empty() {
        s.refresh_card_poll_cache();
    }
    let prev_now = s.now_s;
    s.now_s = now;
    let dt = if prev_now > 0.0 && now > prev_now {
        (now - prev_now).clamp(1.0 / 360.0, 0.05) as f32
    } else {
        1.0 / 120.0
    };
    let mut dirty = s.sync_canvas_geometry_from_live_surface();
    dirty |= step_motion_springs(s, dt);
    let vsync_needed = springs_active(s);
    let shimmer_needed = !s.reduce_motion && !s.aod_mode && !s.occluded && s.has_skeleton_loading;
    if shimmer_needed {
        dirty = true;
    }

    if !s.dots_visible_until.is_empty() {
        let before = s.dots_visible_until.len();
        s.dots_visible_until.retain(|_, &mut until| now <= until);
        if s.dots_visible_until.len() != before {
            dirty = true;
        }
    }

    let mut next_wake: Option<f64> = s.dots_visible_until.values().copied().fold(None, |acc, t| {
        Some(acc.map_or(t, |cur: f64| cur.min(t)))
    });

    if s.drag_session.is_some() {
        s.drag_contract_pending = false;
        s.drag_contract_at = None;
    } else if s.drag_contract_pending && !s.has_active_card_position_motion() {
        let deadline = *s
            .drag_contract_at
            .get_or_insert(now + DRAG_SURFACE_CONTRACT_DELAY_SECS);
        if now >= deadline {
            s.drag_contract_pending = false;
            s.drag_contract_at = None;
            if let Some(cb) = s.callbacks.on_card_drag_settled.clone() {
                cb();
            }
        } else {
            next_wake = Some(next_wake.map_or(deadline, |cur| cur.min(deadline)));
        }
    }

    if let Some((_id, _rect, deadline)) = s.flash_rect {
        if now > deadline {
            s.flash_rect = None;
            dirty = true;
        } else {
            let prev_half = (prev_now * 2.0).floor() as i64;
            let cur_half = (now * 2.0).floor() as i64;
            if prev_half != cur_half {
                dirty = true;
            }
            let next_toggle = ((cur_half + 1) as f64) * 0.5;
            let flash_wake = next_toggle.min(deadline);
            next_wake = Some(next_wake.map_or(flash_wake, |cur| cur.min(flash_wake)));
        }
    }

    let (clock_dirty, clock_wake) = step_live_clock(s, now);
    dirty |= clock_dirty;
    if let Some(cw) = clock_wake {
        next_wake = Some(next_wake.map_or(cw, |cur| cur.min(cw)));
    }

    if vsync_needed || shimmer_needed {
        if dirty {
            tx.instant();
        } else {
            tx.live_only();
        }
        tx.wake_after(Duration::ZERO);
    } else if let Some(t) = next_wake {
        if !dirty {
            tx.live_only();
        }
        tx.wake_at(t);
    }
    dirty
}

fn step_live_clock(s: &mut DesktopWidgetsState, now: f64) -> (bool, Option<f64>) {
    let Some(mode) = active_live_clock_mode(s) else {
        let cleared = s.live_clock_secs_of_day.take().is_some();
        return (cleared, None);
    };
    let unix_secs_f = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let sod = (unix_secs_f + f64::from(s.local_utc_offset_secs)).rem_euclid(86_400.0);
    match mode {
        ClockTickMode::Sweep if !s.reduce_motion => {
            s.live_clock_secs_of_day = Some(sod);
            (true, Some(now + SWEEP_CLOCK_WAKE_INTERVAL_SECS))
        }
        ClockTickMode::Sweep | ClockTickMode::Second => {
            let floored = sod.floor();
            let changed = s.live_clock_secs_of_day.map(f64::floor) != Some(floored);
            if changed {
                s.live_clock_secs_of_day = Some(floored);
            }
            let rem = (1.0 - sod.fract()).clamp(0.02, 1.0);
            (changed, Some(now + rem))
        }
        ClockTickMode::Minute => {
            let floored_min = (sod / 60.0).floor() * 60.0;
            let changed = s.live_clock_secs_of_day != Some(floored_min);
            if changed {
                s.live_clock_secs_of_day = Some(floored_min);
            }
            let rem = (60.0 - sod.rem_euclid(60.0)).clamp(0.05, 60.0);
            (changed, Some(now + rem))
        }
    }
}

pub(crate) fn collect_tree_value_springs(
    inst_id: u64,
    node: &KeyedWidgetNode,
    reduce_motion: bool,
    springs: &mut BTreeMap<String, AnalyticSpring1D>,
    keep_keys: &mut HashSet<String>,
) {
    let key = format!("w{inst_id}-{}", node.key);
    match &node.node {
        WidgetNode::ProgressRing { value_01, .. } | WidgetNode::LinearGauge { value_01, .. } => {
            let v = if value_01.is_finite() {
                value_01.clamp(0.0, 1.0)
            } else {
                0.0
            };
            keep_keys.insert(key.clone());
            if let Some(sp) = springs.get_mut(&key) {
                if reduce_motion {
                    sp.snap_to(v);
                } else {
                    sp.retarget_unit_progress(v);
                }
            } else {
                springs.insert(key, AnalyticSpring1D::normalized(v));
            }
        }
        WidgetNode::Column { children, .. }
        | WidgetNode::Row { children, .. }
        | WidgetNode::ZStack { children } => {
            for c in children {
                collect_tree_value_springs(inst_id, c, reduce_motion, springs, keep_keys);
            }
        }
        WidgetNode::CardSection { child, .. } => {
            collect_tree_value_springs(inst_id, child, reduce_motion, springs, keep_keys);
        }
        _ => {}
    }
}

fn step_motion_springs(s: &mut DesktopWidgetsState, dt: f32) -> bool {
    let mut changed = false;
    let dragging_id = s.drag_session.as_ref().map(|d| d.card_id);
    let reduce = s.reduce_motion;

    for (&id, (sx, sy)) in &mut s.card_pos_springs {
        if dragging_id == Some(id) {
            if let Some(sess) = &s.drag_session {
                sx.snap_to(sess.live_x);
                sy.snap_to(sess.live_y);
            }
            continue;
        }
        if reduce {
            if !sx.settled || !sy.settled {
                sx.snap_to(sx.target);
                sy.snap_to(sy.target);
                changed = true;
            }
        } else {
            changed |= sx.step(SPRING_WIDGET_GRID_SNAP, dt);
            changed |= sy.step(SPRING_WIDGET_GRID_SNAP, dt);
        }
    }

    for tr in s.stack_relay_transitions.values_mut() {
        if reduce {
            if !tr.spring.settled {
                tr.spring.snap_to(tr.spring.target);
                changed = true;
            }
        } else {
            changed |= tr.spring.step_unit_progress(SPRING_WIDGET_STACK_RELAY, dt);
        }
    }
    s.stack_relay_transitions
        .retain(|_, tr| !tr.spring.settled);

    for card in &s.cards {
        if !card.is_stack() {
            continue;
        }
        let show_dots = card.has_multiple_enabled_pages()
            && (s.hovered_card_id == Some(card.card_id)
                || s.dots_hovered_card_id == Some(card.card_id)
                || s.dots_visible_until
                    .get(&card.card_id)
                    .is_some_and(|&until| s.now_s <= until)
                || s.stack_relay_transitions.contains_key(&card.card_id));
        let target = if show_dots { 1.0 } else { 0.0 };
        let sp = s
            .stack_dots_opacity
            .entry(card.card_id)
            .or_insert_with(|| AnalyticSpring1D::normalized(0.0));
        if reduce {
            if (sp.pos - target).abs() > 0.0 || !sp.settled {
                sp.snap_to(target);
                changed = true;
            }
        } else {
            sp.retarget_unit_progress(target);
            changed |= sp.step_unit_progress(SPRING_WIDGET_DOTS_REVEAL, dt);
        }
    }

    for sp in s.value_springs.values_mut() {
        if reduce {
            if !sp.settled {
                sp.snap_to(sp.target);
                changed = true;
            }
        } else {
            changed |= sp.step_unit_progress(SPRING_WIDGET_VALUE_SMOOTH, dt);
        }
    }
    changed
}

fn springs_active(s: &DesktopWidgetsState) -> bool {
    s.card_pos_springs
        .values()
        .any(|(sx, sy)| !sx.settled || !sy.settled)
        || s.stack_relay_transitions.values().any(|tr| !tr.spring.settled)
        || s.stack_dots_opacity.values().any(|sp| !sp.settled)
        || s.value_springs.values().any(|sp| !sp.settled)
}

pub(crate) fn compute_any_card_skeleton_loading(cards: &[DesktopWidgetCardView]) -> bool {
    cards.iter().any(|card| {
        card.active_entry().is_some_and(|entry| {
            matches!(
                entry.health,
                WidgetHealthState::Ok { .. } | WidgetHealthState::UiWarn { .. }
            ) && entry
                .tree
                .as_ref()
                .is_none_or(|t| t.skeleton_loading || t.size != card.size)
        })
    })
}

fn active_live_clock_mode(s: &DesktopWidgetsState) -> Option<ClockTickMode> {
    if !s.clock_live_enabled || s.aod_mode || s.occluded {
        return None;
    }
    s.cached_clock_mode
}

pub(crate) fn compute_cards_clock_mode(cards: &[DesktopWidgetCardView]) -> Option<ClockTickMode> {
    let mut best: Option<ClockTickMode> = None;
    for card in cards {
        if let Some(entry) = card.active_entry()
            && let Some(tree) = &entry.tree
            && let Some(mode) = tree_live_clock_mode(&tree.root)
        {
            best = Some(best.map_or(mode, |cur| cur.max(mode)));
        }
    }
    best
}

fn tree_live_clock_mode(node: &KeyedWidgetNode) -> Option<ClockTickMode> {
    match &node.node {
        WidgetNode::AnalogClock {
            live: true,
            show_seconds,
            sweep_seconds,
            ..
        } => Some(if !*show_seconds {
            ClockTickMode::Minute
        } else if *sweep_seconds {
            ClockTickMode::Sweep
        } else {
            ClockTickMode::Second
        }),
        WidgetNode::Column { children, .. }
        | WidgetNode::Row { children, .. }
        | WidgetNode::ZStack { children } => {
            let mut best: Option<ClockTickMode> = None;
            for c in children {
                if let Some(mode) = tree_live_clock_mode(c) {
                    best = Some(best.map_or(mode, |cur| cur.max(mode)));
                }
            }
            best
        }
        WidgetNode::CardSection { child, .. } => tree_live_clock_mode(child),
        _ => None,
    }
}

/// Root declarative Rune view function for the transparent `desktop_widgets` surface.
pub fn desktop_widgets_view(
    state: &DesktopWidgetsState,
    _cx: &mut Cx<DesktopWidgetsState>,
) -> El {
    let canvas_size = state.effective_canvas_size_dip();
    let mut root = el()
        .key("desktop-widgets-root")
        .w(canvas_size[0].max(1.0))
        .h(canvas_size[1].max(1.0));
    for card in &state.cards {
        root = root.child(render_desktop_widget_card(state, card));
    }
    if let Some(preview) = &state.external_drag_preview {
        root = root.child(render_external_drag_preview(state, preview));
    }
    root
}
