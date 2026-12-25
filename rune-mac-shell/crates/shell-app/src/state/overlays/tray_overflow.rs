//! Hover-dwell, top-down diagonal Safe Triangle corridor, and seam-crossing state machine
//! for the MenuBar `[ ⊞ ]` Tray Icon Collection overflow row popover.

use std::sync::atomic::Ordering;

use shell_win32::ScreenRectPx;

use crate::state::runtime::ShellRuntime;

/// Brief hover dwell (ms) on `[ ⊞ ]` before expanding the overflow tray icon row, snappy on
/// intentional hover while avoiding flashes during quick horizontal sweeps across the MenuBar.
pub const TRAY_OVERFLOW_OPEN_DWELL_MS: u64 = 70;

/// Seam-crossing grace (ms) keeping the expanded tray icon row alive across brief overshoots
/// between `[ ⊞ ]` and the popover card.
pub const TRAY_OVERFLOW_SEAM_GRACE_MS: u64 = 160;

/// Maximum stall duration (ms) inside the top-down Safe Triangle without progressing downward
/// toward the expanded row before protection releases.
const TRAY_OVERFLOW_CORRIDOR_STALL_MS: u64 = 180;

/// Maximum total duration (ms) a single diagonal Safe Triangle traversal may hold the row open.
const TRAY_OVERFLOW_CORRIDOR_MAX_MS: u64 = 560;

/// Live physical screen geometry and overflow item IDs of one monitor's `[ ⊞ ]` button.
#[derive(Clone, Debug, PartialEq)]
pub struct TrayCollectionSlotSnapshot {
    pub monitor_id: isize,
    pub rect_px: ScreenRectPx,
    pub anchor_x_dip: f32,
    pub overflow_ids: Vec<String>,
}

/// Pure tick input for [`TrayOverflowHoverMachine`].
#[derive(Clone, Debug, PartialEq)]
pub struct TrayOverflowTickInput {
    pub now_ms: u64,
    pub dwell_ms: u64,
    /// Monitor ID when the cursor is currently over a visible `[ ⊞ ]` button (with non-empty overflow).
    pub hovered_monitor: Option<(isize, f32)>,
    /// `true` when the cursor lies inside the open `TrayOverflow` popover card (with small outer slack).
    pub cursor_in_card: bool,
    /// `true` when another popover/menu, tray drag, screenshot overlay, or Escape suppresses it.
    pub suppressed_by_ui: bool,
}

/// Physical screen-space cursor & card geometry for top-down diagonal Safe Triangle evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrayOverflowCorridorGeometry {
    pub cursor_px: (i32, i32),
    /// `[left, top, right, bottom]` of the open `TrayOverflow` card in physical pixels.
    pub card_rect_px: Option<[i32; 4]>,
    pub scale: f32,
}

/// Output action emitted by [`TrayOverflowHoverMachine::tick`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayOverflowAction {
    None,
    Open {
        monitor_id: isize,
        anchor_x_dip: f32,
    },
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TopDownSafeTriangleState {
    anchor_px: Option<(i32, i32)>,
    started_ms: Option<u64>,
    last_progress_ms: u64,
    min_dist_to_top_px: i32,
}

impl TopDownSafeTriangleState {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn record_anchor(&mut self, cursor_px: (i32, i32)) {
        self.anchor_px = Some(cursor_px);
        self.started_ms = None;
        self.last_progress_ms = 0;
        self.min_dist_to_top_px = i32::MAX;
    }

    fn evaluate(&mut self, now_ms: u64, geom: TrayOverflowCorridorGeometry) -> bool {
        let Some([left, top, right, bottom]) = geom.card_rect_px else {
            return false;
        };
        let (cx, cy) = geom.cursor_px;
        if cx >= left && cx <= right && cy >= top && cy <= bottom {
            self.started_ms = None;
            return true;
        }
        let Some((ax, ay)) = self.anchor_px else {
            return false;
        };
        if ay >= top {
            self.started_ms = None;
            return false;
        }
        let scale = geom.scale.clamp(1.0, 4.0);
        let apex_pad = (14.0 * scale).round() as i32;
        let edge_pad = (18.0 * scale).round() as i32;
        let retreat_tolerance = (8.0 * scale).round() as i32;

        let apex = (ax, ay.saturating_sub(apex_pad));
        let edge_l = (left.saturating_sub(edge_pad), top);
        let edge_r = (right.saturating_add(edge_pad), top);
        if !point_in_triangle((cx, cy), apex, edge_l, edge_r) {
            self.started_ms = None;
            return false;
        }

        let dist_to_top = (top - cy).max(0);
        let started = match self.started_ms {
            Some(ts) => ts,
            None => {
                self.started_ms = Some(now_ms);
                self.last_progress_ms = now_ms;
                self.min_dist_to_top_px = dist_to_top;
                return true;
            }
        };

        if now_ms.saturating_sub(started) >= TRAY_OVERFLOW_CORRIDOR_MAX_MS {
            self.reset();
            return false;
        }
        if dist_to_top > self.min_dist_to_top_px.saturating_add(retreat_tolerance) {
            self.reset();
            return false;
        }
        if dist_to_top < self.min_dist_to_top_px {
            self.min_dist_to_top_px = dist_to_top;
            self.last_progress_ms = now_ms;
            return true;
        }
        if now_ms.saturating_sub(self.last_progress_ms) >= TRAY_OVERFLOW_CORRIDOR_STALL_MS {
            self.reset();
            return false;
        }
        true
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

/// Deterministic hover-dwell, top-down Safe Triangle corridor, and seam-crossing state machine
/// for the MenuBar `[ ⊞ ]` Tray Icon Collection overflow row.
#[derive(Debug, Default)]
pub struct TrayOverflowHoverMachine {
    hovered_monitor: Option<isize>,
    dwell_started_ms: Option<u64>,
    suppressed_for_visit: bool,
    active_monitor: Option<isize>,
    seam_left_ms: Option<u64>,
    corridor: TopDownSafeTriangleState,
}

impl TrayOverflowHoverMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mark_opened(&mut self, monitor_id: isize) {
        self.active_monitor = Some(monitor_id);
        self.hovered_monitor = Some(monitor_id);
        self.seam_left_ms = None;
        self.suppressed_for_visit = false;
        self.corridor.started_ms = None;
    }

    pub fn dismiss_and_suppress_visit(&mut self) {
        self.active_monitor = None;
        self.seam_left_ms = None;
        self.dwell_started_ms = None;
        self.suppressed_for_visit = true;
        self.corridor.reset();
    }

    pub fn active_monitor(&self) -> Option<isize> {
        self.active_monitor
    }

    pub fn tick(
        &mut self,
        input: TrayOverflowTickInput,
        geometry: Option<TrayOverflowCorridorGeometry>,
    ) -> TrayOverflowAction {
        let hovered_mon = input.hovered_monitor.map(|(m, _)| m);

        if input.suppressed_by_ui {
            let was_open = self.active_monitor.is_some();
            self.active_monitor = None;
            self.seam_left_ms = None;
            self.dwell_started_ms = None;
            self.corridor.reset();
            if hovered_mon.is_some() {
                self.hovered_monitor = hovered_mon;
                self.suppressed_for_visit = true;
            } else {
                self.hovered_monitor = None;
                self.suppressed_for_visit = false;
            }
            return if was_open {
                TrayOverflowAction::Close
            } else {
                TrayOverflowAction::None
            };
        }

        if let Some(active_mon) = self.active_monitor {
            if hovered_mon == Some(active_mon) {
                if let Some(geom) = geometry {
                    self.corridor.record_anchor(geom.cursor_px);
                }
                self.seam_left_ms = None;
                return TrayOverflowAction::None;
            }

            let in_safe_corridor =
                geometry.is_some_and(|geom| self.corridor.evaluate(input.now_ms, geom));
            if in_safe_corridor || input.cursor_in_card {
                self.seam_left_ms = None;
                return TrayOverflowAction::None;
            }

            let left_at = *self.seam_left_ms.get_or_insert(input.now_ms);
            if input.now_ms.saturating_sub(left_at) >= TRAY_OVERFLOW_SEAM_GRACE_MS {
                self.active_monitor = None;
                self.seam_left_ms = None;
                self.corridor.reset();
                if hovered_mon.is_none() {
                    self.hovered_monitor = None;
                    self.dwell_started_ms = None;
                    self.suppressed_for_visit = false;
                }
                return TrayOverflowAction::Close;
            }
            return TrayOverflowAction::None;
        }

        let Some((mon_id, anchor_x_dip)) = input.hovered_monitor else {
            self.hovered_monitor = None;
            self.dwell_started_ms = None;
            self.suppressed_for_visit = false;
            self.corridor.reset();
            return TrayOverflowAction::None;
        };

        if self.hovered_monitor != Some(mon_id) {
            self.hovered_monitor = Some(mon_id);
            self.dwell_started_ms = Some(input.now_ms);
            self.suppressed_for_visit = false;
            self.corridor.reset();
            if let Some(geom) = geometry {
                self.corridor.record_anchor(geom.cursor_px);
            }
            if input.dwell_ms == 0 {
                self.active_monitor = Some(mon_id);
                return TrayOverflowAction::Open {
                    monitor_id: mon_id,
                    anchor_x_dip,
                };
            }
            return TrayOverflowAction::None;
        }

        if let Some(geom) = geometry {
            self.corridor.record_anchor(geom.cursor_px);
        }

        if self.suppressed_for_visit {
            return TrayOverflowAction::None;
        }

        let started = *self.dwell_started_ms.get_or_insert(input.now_ms);
        if input.now_ms.saturating_sub(started) >= input.dwell_ms {
            self.active_monitor = Some(mon_id);
            self.seam_left_ms = None;
            self.corridor.started_ms = None;
            return TrayOverflowAction::Open {
                monitor_id: mon_id,
                anchor_x_dip,
            };
        }

        TrayOverflowAction::None
    }
}

impl ShellRuntime {
    pub fn set_tray_overflow_open(&self, open: bool) {
        self.is_tray_overflow_open.store(open, Ordering::Release);
    }

    #[inline]
    pub fn is_tray_overflow_open(&self) -> bool {
        self.is_tray_overflow_open.load(Ordering::Acquire)
    }

    pub fn update_tray_collection_slot(
        &self,
        monitor_id: isize,
        slot: Option<TrayCollectionSlotSnapshot>,
    ) {
        let mut guard = self
            .tray_collection_slots
            .write()
            .unwrap_or_else(|e| e.into_inner());
        match slot {
            Some(s) if !s.rect_px.is_empty() && !s.overflow_ids.is_empty() => {
                guard.insert(monitor_id, s);
            }
            _ => {
                guard.remove(&monitor_id);
            }
        }
    }

    pub fn tray_collection_slot_for_monitor(
        &self,
        monitor_id: isize,
    ) -> Option<TrayCollectionSlotSnapshot> {
        self.tray_collection_slots
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&monitor_id)
            .cloned()
    }

    pub fn find_hovered_tray_collection_slot(
        &self,
        cursor_px: (i32, i32),
    ) -> Option<TrayCollectionSlotSnapshot> {
        let guard = self
            .tray_collection_slots
            .read()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .find(|slot| {
                !slot.rect_px.is_empty()
                    && !slot.overflow_ids.is_empty()
                    && cursor_px.0 >= slot.rect_px.left
                    && cursor_px.0 < slot.rect_px.right
                    && cursor_px.1 >= slot.rect_px.top
                    && cursor_px.1 < slot.rect_px.bottom
            })
            .cloned()
    }

    pub fn has_any_tray_collection_slot(&self) -> bool {
        !self
            .tray_collection_slots
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    pub fn tick_tray_overflow(
        &self,
        input: TrayOverflowTickInput,
        geometry: Option<TrayOverflowCorridorGeometry>,
    ) -> TrayOverflowAction {
        self.tray_overflow_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tick(input, geometry)
    }

    pub fn mark_tray_overflow_opened(&self, monitor_id: isize) {
        self.tray_overflow_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mark_opened(monitor_id);
    }

    pub fn dismiss_tray_overflow_visit(&self) {
        self.tray_overflow_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dismiss_and_suppress_visit();
    }

    pub fn active_tray_overflow_monitor(&self) -> Option<isize> {
        self.tray_overflow_machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_monitor()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geom(cursor_px: (i32, i32), card_rect_px: Option<[i32; 4]>) -> Option<TrayOverflowCorridorGeometry> {
        Some(TrayOverflowCorridorGeometry {
            cursor_px,
            card_rect_px,
            scale: 1.0,
        })
    }

    fn open_collection(m: &mut TrayOverflowHoverMachine) {
        assert_eq!(
            m.tick(
                TrayOverflowTickInput {
                    now_ms: 0,
                    dwell_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
                    hovered_monitor: Some((1, 1200.0)),
                    cursor_in_card: false,
                    suppressed_by_ui: false,
                },
                geom((1200, 14), None),
            ),
            TrayOverflowAction::None
        );
        assert_eq!(
            m.tick(
                TrayOverflowTickInput {
                    now_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
                    dwell_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
                    hovered_monitor: Some((1, 1200.0)),
                    cursor_in_card: false,
                    suppressed_by_ui: false,
                },
                geom((1200, 14), None),
            ),
            TrayOverflowAction::Open {
                monitor_id: 1,
                anchor_x_dip: 1200.0,
            }
        );
    }

    #[test]
    fn diagonal_move_from_collection_icon_to_outer_row_icon_stays_open() {
        let mut m = TrayOverflowHoverMachine::new();
        // Expanded row sits at y=[34..72], x=[1060..1340] directly below MenuBar (y=0..28).
        let card = Some([1060, 34, 1340, 72]);
        open_collection(&mut m);

        // Diagonal sweep down-right from [⊞] (1200, 14) to rightmost icon (1310, 50).
        let path = [
            (90, (1228, 18), false),
            (110, (1252, 23), false),
            (130, (1276, 28), false),
            (150, (1296, 33), false),
            (170, (1310, 48), true),
        ];
        for (now_ms, cursor, in_card) in path {
            let action = m.tick(
                TrayOverflowTickInput {
                    now_ms,
                    dwell_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
                    hovered_monitor: None,
                    cursor_in_card: in_card,
                    suppressed_by_ui: false,
                },
                geom(cursor, card),
            );
            assert_eq!(
                action,
                TrayOverflowAction::None,
                "tray overflow closed prematurely along safe triangle at t={now_ms} cursor={cursor:?}"
            );
        }
        assert_eq!(m.active_monitor(), Some(1));
    }

    #[test]
    fn retreating_upward_or_leaving_card_closes_cleanly() {
        let mut m = TrayOverflowHoverMachine::new();
        let card = Some([1060, 34, 1340, 72]);
        open_collection(&mut m);

        // Enter safe triangle moving down slightly.
        assert_eq!(
            m.tick(
                TrayOverflowTickInput {
                    now_ms: 90,
                    dwell_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
                    hovered_monitor: None,
                    cursor_in_card: false,
                    suppressed_by_ui: false,
                },
                geom((1220, 24), card),
            ),
            TrayOverflowAction::None
        );
        // Retreat upward away from card and wait past seam grace -> closes.
        assert_eq!(
            m.tick(
                TrayOverflowTickInput {
                    now_ms: 110,
                    dwell_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
                    hovered_monitor: None,
                    cursor_in_card: false,
                    suppressed_by_ui: false,
                },
                geom((1220, 10), card),
            ),
            TrayOverflowAction::None
        );
        assert_eq!(
            m.tick(
                TrayOverflowTickInput {
                    now_ms: 110 + TRAY_OVERFLOW_SEAM_GRACE_MS,
                    dwell_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
                    hovered_monitor: None,
                    cursor_in_card: false,
                    suppressed_by_ui: false,
                },
                geom((1220, 10), card),
            ),
            TrayOverflowAction::Close
        );
    }
}
