//! Window Fan hover-dwell, diagonal Safe Triangle corridor, and seam-crossing state machine
//! plus ShellRuntime thumbnail request tracking.

use std::sync::atomic::Ordering;

use crate::state::runtime::ShellRuntime;

/// Seam-crossing grace duration (ms) keeping an open Window Fan alive while the pointer travels
/// across the gap between the Dock icon and the Window Fan card.
pub const WINDOW_FAN_SEAM_GRACE_MS: u64 = 150;

/// Maximum stall duration (ms) inside the diagonal Safe Triangle without moving closer to the
/// open Window Fan card before protection releases (so pausing on a neighbor Dock icon switches
/// cleanly).
const WINDOW_FAN_CORRIDOR_STALL_MS: u64 = 140;

/// Maximum total duration (ms) a single diagonal corridor traversal may protect an open Window
/// Fan before requiring the pointer to reach the preview card.
const WINDOW_FAN_CORRIDOR_MAX_MS: u64 = 520;

/// Snapshot of a Dock slot currently under the pointer for Window Fan hover-dwell tracking.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowFanHoveredSlot {
    pub monitor_hmonitor: isize,
    pub app_id: String,
    pub window_count: usize,
    pub anchor_x_dip: f32,
}

/// Pure tick input for [`WindowFanHoverMachine`].
#[derive(Debug, Clone, PartialEq)]
pub struct WindowFanTickInput {
    pub now_ms: u64,
    pub dwell_ms: u64,
    pub hovered_slot: Option<WindowFanHoveredSlot>,
    pub cursor_in_fan_card: bool,
    pub suppressed_by_ui: bool,
}

/// Physical screen-space cursor & optional card geometry for diagonal Safe Triangle evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowFanCorridorGeometry {
    pub cursor_px: (i32, i32),
    /// `[left, top, right, bottom]` of the open Window Fan card in physical pixels, once laid out.
    pub card_rect_px: Option<[i32; 4]>,
    pub scale: f32,
}

/// Output action produced by [`WindowFanHoverMachine::tick`].
#[derive(Debug, Clone, PartialEq)]
pub enum WindowFanAction {
    None,
    Open {
        monitor_hmonitor: isize,
        app_id: String,
        anchor_x_dip: f32,
    },
    Close,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct DiagonalCorridorState {
    /// Last cursor coordinate observed while hovering the active Dock icon.
    anchor_px: Option<(i32, i32)>,
    /// Timestamp when the pointer first left the active Dock icon into the safe triangle.
    started_ms: Option<u64>,
    /// Last timestamp when the pointer made progress toward the open preview card.
    last_progress_ms: u64,
    /// Minimum primary-axis distance (px) from the preview card achieved during this traversal.
    min_axis_dist_px: i32,
}

impl DiagonalCorridorState {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn record_anchor(&mut self, cursor_px: (i32, i32)) {
        self.anchor_px = Some(cursor_px);
        self.started_ms = None;
        self.last_progress_ms = 0;
        self.min_axis_dist_px = i32::MAX;
    }

    fn evaluate(&mut self, now_ms: u64, geom: WindowFanCorridorGeometry) -> bool {
        let Some(card_rect) = geom.card_rect_px else {
            return false;
        };
        let (cx, cy) = geom.cursor_px;
        let [left, top, right, bottom] = card_rect;
        if cx >= left && cx <= right && cy >= top && cy <= bottom {
            self.started_ms = None;
            return true;
        }
        let Some((ax, ay)) = self.anchor_px else {
            return false;
        };
        let scale = geom.scale.clamp(1.0, 4.0);
        let apex_pad = (16.0 * scale).round() as i32;
        let edge_pad = (22.0 * scale).round() as i32;
        let retreat_tolerance = (10.0 * scale).round() as i32;

        let Some((apex, edge_a, edge_b, axis_dist)) =
            safe_triangle_for_card((ax, ay), (cx, cy), card_rect, apex_pad, edge_pad)
        else {
            self.started_ms = None;
            return false;
        };

        if !point_in_triangle((cx, cy), apex, edge_a, edge_b) {
            self.started_ms = None;
            return false;
        }

        let started = match self.started_ms {
            Some(ts) => ts,
            None => {
                self.started_ms = Some(now_ms);
                self.last_progress_ms = now_ms;
                self.min_axis_dist_px = axis_dist;
                return true;
            }
        };

        if now_ms.saturating_sub(started) >= WINDOW_FAN_CORRIDOR_MAX_MS {
            self.started_ms = None;
            return false;
        }
        if axis_dist > self.min_axis_dist_px.saturating_add(retreat_tolerance) {
            self.started_ms = None;
            return false;
        }
        if axis_dist < self.min_axis_dist_px {
            self.min_axis_dist_px = axis_dist;
            self.last_progress_ms = now_ms;
            return true;
        }
        if now_ms.saturating_sub(self.last_progress_ms) >= WINDOW_FAN_CORRIDOR_STALL_MS {
            self.started_ms = None;
            return false;
        }
        true
    }
}

type SafeTriangle = ((i32, i32), (i32, i32), (i32, i32), i32);

fn safe_triangle_for_card(
    (ax, ay): (i32, i32),
    (cx, cy): (i32, i32),
    [left, top, right, bottom]: [i32; 4],
    apex_pad: i32,
    edge_pad: i32,
) -> Option<SafeTriangle> {
    if ay > bottom {
        // Bottom Dock: preview card sits above the Dock icon.
        Some((
            (ax, ay.saturating_add(apex_pad)),
            (left.saturating_sub(edge_pad), bottom),
            (right.saturating_add(edge_pad), bottom),
            (cy - bottom).max(0),
        ))
    } else if ax < left {
        // Left Dock: preview card sits to the right of the Dock icon.
        Some((
            (ax.saturating_sub(apex_pad), ay),
            (left, top.saturating_sub(edge_pad)),
            (left, bottom.saturating_add(edge_pad)),
            (left - cx).max(0),
        ))
    } else if ax > right {
        // Right Dock: preview card sits to the left of the Dock icon.
        Some((
            (ax.saturating_add(apex_pad), ay),
            (right, top.saturating_sub(edge_pad)),
            (right, bottom.saturating_add(edge_pad)),
            (cx - right).max(0),
        ))
    } else if ay < top {
        // Top fallback: preview card sits below the anchor.
        Some((
            (ax, ay.saturating_sub(apex_pad)),
            (left.saturating_sub(edge_pad), top),
            (right.saturating_add(edge_pad), top),
            (top - cy).max(0),
        ))
    } else {
        None
    }
}

#[inline]
fn cross_i64(a: (i32, i32), b: (i32, i32), p: (i32, i32)) -> i64 {
    i64::from(b.0 - a.0) * i64::from(p.1 - a.1) - i64::from(b.1 - a.1) * i64::from(p.0 - a.0)
}

#[inline]
fn point_in_triangle(p: (i32, i32), a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> bool {
    let d1 = cross_i64(a, b, p);
    let d2 = cross_i64(b, c, p);
    let d3 = cross_i64(c, a, p);
    let has_neg = d1 < 0 || d2 < 0 || d3 < 0;
    let has_pos = d1 > 0 || d2 > 0 || d3 > 0;
    !(has_neg && has_pos)
}

/// Deterministic hover-dwell, diagonal Safe Triangle, & seam-crossing state machine for the Dock
/// window preview:
/// - Triggers at most once per hover visit after `dwell_ms` (default `400 ms`) when `window_count > 0`.
/// - Skips icons without windows.
/// - Protects diagonal pointer movement from the active Dock icon toward any card in the open
///   Window Fan (even when briefly sweeping across adjacent running app icons).
/// - Enforces `150 ms` seam-crossing grace between the Dock slot and the open Window Fan card.
/// - Immediately suppresses & closes on drag start, context menu open, Dock click, or `Escape`,
///   and never reopens until the pointer leaves that icon slot and re-enters.
#[derive(Debug, Default)]
pub struct WindowFanHoverMachine {
    hovered_key: Option<(isize, String)>,
    dwell_started_ms: Option<u64>,
    shown_for_visit: bool,
    suppressed_for_visit: bool,
    active_fan: Option<(isize, String)>,
    seam_left_ms: Option<u64>,
    corridor: DiagonalCorridorState,
}

impl WindowFanHoverMachine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the Window Fan as currently open for `(monitor_hmonitor, app_id)`.
    pub fn mark_opened(&mut self, monitor_hmonitor: isize, app_id: String) {
        self.active_fan = Some((monitor_hmonitor, app_id.clone()));
        self.hovered_key = Some((monitor_hmonitor, app_id));
        self.shown_for_visit = true;
        self.seam_left_ms = None;
        self.corridor.started_ms = None;
    }

    /// Dismisses any active Window Fan and suppresses reopening for the remainder of the current
    /// hover visit until the pointer leaves the hovered slot and re-enters.
    pub fn dismiss_and_suppress_visit(&mut self) {
        self.active_fan = None;
        self.seam_left_ms = None;
        self.dwell_started_ms = None;
        self.suppressed_for_visit = true;
        self.corridor.reset();
    }

    /// Returns `(monitor_hmonitor, app_id)` while a Window Fan is currently open.
    pub fn active_fan(&self) -> Option<(isize, &str)> {
        self.active_fan
            .as_ref()
            .map(|(hmon, id)| (*hmon, id.as_str()))
    }

    /// Advances the hover-dwell & seam-crossing state machine without diagonal corridor geometry.
    #[allow(dead_code)]
    pub fn tick(&mut self, input: WindowFanTickInput) -> WindowFanAction {
        self.tick_with_geometry(input, None)
    }

    /// Advances the hover-dwell, diagonal Safe Triangle corridor, & seam-crossing state machine.
    pub fn tick_with_geometry(
        &mut self,
        input: WindowFanTickInput,
        geometry: Option<WindowFanCorridorGeometry>,
    ) -> WindowFanAction {
        let multi_hover = input
            .hovered_slot
            .as_ref()
            .filter(|slot| slot.window_count > 0);
        let hovered_pair = multi_hover.map(|slot| (slot.monitor_hmonitor, slot.app_id.clone()));

        if input.suppressed_by_ui {
            let was_open = self.active_fan.is_some();
            self.active_fan = None;
            self.seam_left_ms = None;
            self.dwell_started_ms = None;
            self.corridor.reset();
            if hovered_pair.is_some() {
                self.hovered_key = hovered_pair;
                self.suppressed_for_visit = true;
            } else {
                self.hovered_key = None;
                self.shown_for_visit = false;
                self.suppressed_for_visit = false;
            }
            return if was_open {
                WindowFanAction::Close
            } else {
                WindowFanAction::None
            };
        }

        if let Some(ref active) = self.active_fan {
            let on_active_slot = hovered_pair.as_ref() == Some(active);
            if on_active_slot {
                if let Some(geom) = geometry {
                    self.corridor.record_anchor(geom.cursor_px);
                }
                self.seam_left_ms = None;
                return WindowFanAction::None;
            }

            let in_safe_corridor =
                geometry.is_some_and(|geom| self.corridor.evaluate(input.now_ms, geom));
            if in_safe_corridor || (input.cursor_in_fan_card && hovered_pair.is_none()) {
                self.seam_left_ms = None;
                return WindowFanAction::None;
            }

            // Switching directly onto a *different* multi-window Dock slot closes the old fan
            // once the pointer is no longer traversing the diagonal Safe Triangle toward the
            // open preview card, then starts dwelling on the newly hovered app.
            if let Some(slot) = multi_hover {
                let next_key = (slot.monitor_hmonitor, slot.app_id.clone());
                if next_key != *active {
                    self.active_fan = None;
                    self.seam_left_ms = None;
                    self.corridor.reset();
                    self.hovered_key = Some(next_key);
                    self.dwell_started_ms = Some(input.now_ms);
                    self.shown_for_visit = false;
                    self.suppressed_for_visit = false;
                    return WindowFanAction::Close;
                }
            }

            let left_at = *self.seam_left_ms.get_or_insert(input.now_ms);
            if input.now_ms.saturating_sub(left_at) >= WINDOW_FAN_SEAM_GRACE_MS {
                self.active_fan = None;
                self.seam_left_ms = None;
                self.corridor.reset();
                if hovered_pair.is_none() {
                    self.hovered_key = None;
                    self.dwell_started_ms = None;
                    self.shown_for_visit = false;
                    self.suppressed_for_visit = false;
                }
                return WindowFanAction::Close;
            }
            return WindowFanAction::None;
        }

        // No active Window Fan: evaluate hover dwell on multi-window Dock icons.
        let Some(slot) = multi_hover else {
            self.hovered_key = None;
            self.dwell_started_ms = None;
            self.shown_for_visit = false;
            self.suppressed_for_visit = false;
            self.corridor.reset();
            return WindowFanAction::None;
        };

        let key = (slot.monitor_hmonitor, slot.app_id.clone());
        if self.hovered_key.as_ref() != Some(&key) {
            self.hovered_key = Some(key);
            self.dwell_started_ms = Some(input.now_ms);
            self.shown_for_visit = false;
            self.suppressed_for_visit = false;
            self.corridor.reset();
            return WindowFanAction::None;
        }

        if let Some(geom) = geometry {
            self.corridor.record_anchor(geom.cursor_px);
        }

        if self.shown_for_visit || self.suppressed_for_visit {
            return WindowFanAction::None;
        }

        let started = *self.dwell_started_ms.get_or_insert(input.now_ms);
        if input.now_ms.saturating_sub(started) >= input.dwell_ms {
            self.shown_for_visit = true;
            self.active_fan = Some((slot.monitor_hmonitor, slot.app_id.clone()));
            self.seam_left_ms = None;
            self.corridor.started_ms = None;
            return WindowFanAction::Open {
                monitor_hmonitor: slot.monitor_hmonitor,
                app_id: slot.app_id.clone(),
                anchor_x_dip: slot.anchor_x_dip,
            };
        }

        WindowFanAction::None
    }
}

impl ShellRuntime {
    /// Allocates a new monotonically increasing Window Fan thumbnail request ID.
    pub fn next_fan_request_id(&self) -> u64 {
        self.window_fan
            .fan_request_id
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }

    /// Invalidates all in-flight Window Fan thumbnail requests by advancing the monotonic ID.
    pub fn invalidate_fan_requests(&self) -> u64 {
        self.next_fan_request_id()
    }

    /// Returns the latest active Window Fan thumbnail request ID.
    #[inline]
    pub fn current_fan_request_id(&self) -> u64 {
        self.window_fan.fan_request_id.load(Ordering::Acquire)
    }

    /// Advances the Window Fan hover-dwell & seam-crossing state machine.
    #[allow(dead_code)]
    pub fn tick_window_fan(&self, input: WindowFanTickInput) -> WindowFanAction {
        self.tick_window_fan_with_geometry(input, None)
    }

    /// Advances the Window Fan hover-dwell, diagonal Safe Triangle, & seam-crossing state machine.
    pub fn tick_window_fan_with_geometry(
        &self,
        input: WindowFanTickInput,
        geometry: Option<WindowFanCorridorGeometry>,
    ) -> WindowFanAction {
        self.window_fan
            .window_fan_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tick_with_geometry(input, geometry)
    }

    /// Records that a Window Fan has opened for `(monitor_hmonitor, app_id)`.
    pub fn mark_window_fan_opened(&self, monitor_hmonitor: isize, app_id: String) {
        self.window_fan
            .window_fan_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mark_opened(monitor_hmonitor, app_id);
    }

    /// Closing a bubble while moving directly to another icon should preserve
    /// the dwell timer already started on the new icon.
    pub fn window_fan_closed(&self) {
        self.invalidate_fan_requests();
        let mut machine = self
            .window_fan
            .window_fan_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if machine.active_fan.is_some() {
            machine.dismiss_and_suppress_visit();
        }
    }

    /// Dismisses any active Window Fan visit, advances `fan_request_id` to cancel stale background
    /// thumbnail jobs, and suppresses reopening while the pointer stays stationary on that icon.
    pub fn dismiss_window_fan_visit(&self) {
        let _ = self.invalidate_fan_requests();
        self.window_fan
            .window_fan_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dismiss_and_suppress_visit();
    }

    /// Returns `(monitor_hmonitor, app_id)` if a Window Fan is currently active.
    #[allow(dead_code)]
    pub fn active_window_fan_target(&self) -> Option<(isize, String)> {
        self.window_fan
            .window_fan_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_fan()
            .map(|(h, id)| (h, id.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(app_id: &str, window_count: usize, anchor_x_dip: f32) -> WindowFanHoveredSlot {
        WindowFanHoveredSlot {
            monitor_hmonitor: 1,
            app_id: app_id.to_string(),
            window_count,
            anchor_x_dip,
        }
    }

    fn geom(cursor_px: (i32, i32), card_rect_px: Option<[i32; 4]>) -> Option<WindowFanCorridorGeometry> {
        Some(WindowFanCorridorGeometry {
            cursor_px,
            card_rect_px,
            scale: 1.0,
        })
    }

    fn open_terminal_fan(m: &mut WindowFanHoverMachine) {
        // During dwell, the card rect is not yet known (`None`), yet cursor anchor is still captured.
        assert_eq!(
            m.tick_with_geometry(
                WindowFanTickInput {
                    now_ms: 0,
                    dwell_ms: 400,
                    hovered_slot: Some(slot("terminal", 3, 500.0)),
                    cursor_in_fan_card: false,
                    suppressed_by_ui: false,
                },
                geom((500, 1045), None),
            ),
            WindowFanAction::None
        );
        assert!(matches!(
            m.tick_with_geometry(
                WindowFanTickInput {
                    now_ms: 400,
                    dwell_ms: 400,
                    hovered_slot: Some(slot("terminal", 3, 500.0)),
                    cursor_in_fan_card: false,
                    suppressed_by_ui: false,
                },
                geom((500, 1045), None),
            ),
            WindowFanAction::Open { .. }
        ));
    }

    #[test]
    fn diagonal_move_to_rightmost_card_across_running_neighbor_stays_open() {
        let mut m = WindowFanHoverMachine::new();
        // Wide 3-window fan spanning x=[260..840], y=[820..970] above Dock at y=1045.
        let card = Some([260, 820, 840, 970]);
        open_terminal_fan(&mut m);

        // Diagonal sweep from Terminal (500, 1045) to rightmost card (760, 940), sweeping right
        // across running neighbor Typora (window_count = 1) and the Downloads gap.
        let path = [
            (420, (545, 1036), Some(slot("typora", 1, 560.0)), false),
            (460, (595, 1022), Some(slot("typora", 1, 560.0)), false),
            (500, (645, 1006), None, false),
            (540, (695, 990), None, false),
            (580, (740, 965), None, true),
        ];
        for (now_ms, cursor, hovered_slot, in_card) in path {
            let action = m.tick_with_geometry(
                WindowFanTickInput {
                    now_ms,
                    dwell_ms: 400,
                    hovered_slot,
                    cursor_in_fan_card: in_card,
                    suppressed_by_ui: false,
                },
                geom(cursor, card),
            );
            assert_eq!(
                action,
                WindowFanAction::None,
                "fan closed prematurely at t={now_ms} cursor={cursor:?}"
            );
        }
        assert_eq!(m.active_fan(), Some((1, "terminal")));
    }

    #[test]
    fn pausing_on_neighbor_or_moving_away_from_card_closes_fan_promptly() {
        let mut m = WindowFanHoverMachine::new();
        let card = Some([260, 820, 840, 970]);
        open_terminal_fan(&mut m);

        // Move horizontally onto Typora without advancing upward and pause there.
        assert_eq!(
            m.tick_with_geometry(
                WindowFanTickInput {
                    now_ms: 420,
                    dwell_ms: 400,
                    hovered_slot: Some(slot("typora", 1, 560.0)),
                    cursor_in_fan_card: false,
                    suppressed_by_ui: false,
                },
                geom((555, 1045), card),
            ),
            WindowFanAction::None
        );
        // After stall threshold (140 ms), safe corridor releases and closes the old fan.
        assert_eq!(
            m.tick_with_geometry(
                WindowFanTickInput {
                    now_ms: 570,
                    dwell_ms: 400,
                    hovered_slot: Some(slot("typora", 1, 560.0)),
                    cursor_in_fan_card: false,
                    suppressed_by_ui: false,
                },
                geom((555, 1045), card),
            ),
            WindowFanAction::Close
        );
    }

    #[test]
    fn retreating_downward_breaks_safe_corridor_immediately() {
        let mut m = WindowFanHoverMachine::new();
        let card = Some([260, 820, 840, 970]);
        open_terminal_fan(&mut m);

        assert_eq!(
            m.tick_with_geometry(
                WindowFanTickInput {
                    now_ms: 420,
                    dwell_ms: 400,
                    hovered_slot: Some(slot("typora", 1, 560.0)),
                    cursor_in_fan_card: false,
                    suppressed_by_ui: false,
                },
                geom((550, 1030), card),
            ),
            WindowFanAction::None
        );
        // Pulling back down by > 10 px retreats away from the preview card -> closes immediately.
        assert_eq!(
            m.tick_with_geometry(
                WindowFanTickInput {
                    now_ms: 450,
                    dwell_ms: 400,
                    hovered_slot: Some(slot("typora", 1, 560.0)),
                    cursor_in_fan_card: false,
                    suppressed_by_ui: false,
                },
                geom((550, 1052), card),
            ),
            WindowFanAction::Close
        );
    }
}
