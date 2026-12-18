//! Dwell and corner-click detection driven by the shell's existing cursor samples.

use crate::DisplayDescriptor;
use crate::dock_store::HotCornerAction;

const HOT_CORNER_DWELL_MS: u64 = 180;

#[derive(Default)]
pub struct HotCorners {
    candidate: Option<(isize, usize, HotCornerAction)>,
    entered_ms: u64,
    latched: bool,
    prev_button_down: bool,
}

impl HotCorners {
    /// Returns `true` when the cursor is resting in an active hot corner awaiting dwell or click.
    #[inline]
    pub fn is_armed(&self) -> bool {
        self.candidate.is_some() && !self.latched
    }

    /// Dwell-only corner sampling (preserved for backward compatibility).
    pub fn sample(
        &mut self,
        now_ms: u64,
        display: &DisplayDescriptor,
        cursor: (i32, i32),
        actions: [HotCornerAction; 4],
        suppressed: bool,
    ) -> Option<HotCornerAction> {
        self.sample_with_click(now_ms, display, cursor, actions, suppressed, false)
    }

    /// Samples the cursor against the four display corners.
    ///
    /// Supports both macOS-style dwell (`180 ms` in the corner) and Windows taskbar bottom-right
    /// style instant corner click (pressing a mouse button after entering the corner unpressed).
    /// Entering a corner while already dragging (`mouse_button_down == true` on entry) or while
    /// `suppressed` is latched until the cursor leaves the corner hysteresis zone.
    pub fn sample_with_click(
        &mut self,
        now_ms: u64,
        display: &DisplayDescriptor,
        (x, y): (i32, i32),
        actions: [HotCornerAction; 4],
        suppressed: bool,
        mouse_button_down: bool,
    ) -> Option<HotCornerAction> {
        let scale = display.metrics.scale.clamp(1.0, 4.0);
        let enter_radius = ((4.0 * scale).round() as u32).clamp(4, 10);
        let leave_radius = ((14.0 * scale).round() as u32).clamp(14, 32);
        let radius = if self.latched {
            leave_radius
        } else {
            enter_radius
        };

        let (left, top) = display.metrics.origin_phys;
        let (width, height) = display.metrics.size_phys;
        let right = left.saturating_add(width);
        let bottom = top.saturating_add(height);
        let index = [
            (left, top),
            (right - 1, top),
            (left, bottom - 1),
            (right - 1, bottom - 1),
        ]
        .iter()
        .position(|&(cx, cy)| cx.abs_diff(x) < radius && cy.abs_diff(y) < radius);

        let Some(index) = index else {
            self.candidate = None;
            self.entered_ms = 0;
            self.latched = false;
            self.prev_button_down = mouse_button_down;
            return None;
        };

        let action = actions[index];
        let key = (display.hmonitor, index, action);
        let fresh_entry = self.candidate != Some(key);
        if fresh_entry {
            self.candidate = Some(key);
            self.entered_ms = now_ms;
            // Suppress accidental triggers when dragging into a corner with a button already held.
            self.latched = mouse_button_down || suppressed || action == HotCornerAction::Off;
        } else {
            self.latched |= suppressed || action == HotCornerAction::Off;
        }

        let clicked_in_corner = !fresh_entry && mouse_button_down && !self.prev_button_down;
        self.prev_button_down = mouse_button_down;

        if self.latched {
            return None;
        }
        if clicked_in_corner || now_ms.saturating_sub(self.entered_ms) >= HOT_CORNER_DWELL_MS {
            self.latched = true;
            return Some(action);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_has_dwell_hysteresis_and_suppression_on_secondary_display() {
        let display = DisplayDescriptor::from_raw(2, -1280, 0, 0, 720, 96, false);
        let mut corners = HotCorners::default();
        let mut actions = [HotCornerAction::Off; 4];
        actions[3] = HotCornerAction::Launcher;
        let mut tick = |ms, x, muted| corners.sample(ms, &display, (x, 719), actions, muted);
        assert_eq!(tick(0, -1, false), None);
        assert_eq!(tick(180, -1, false), Some(HotCornerAction::Launcher));
        assert_eq!(tick(400, -6, false), None);
        assert_eq!(tick(600, -1, false), None);
        assert_eq!(tick(700, -20, false), None);
        assert_eq!(tick(750, -1, true), None);
        assert_eq!(tick(1100, -1, false), None);
        assert_eq!(tick(1200, -20, false), None);
        assert_eq!(tick(1250, -1, false), None);
        assert_eq!(tick(1450, -1, false), Some(HotCornerAction::Launcher));
    }

    #[test]
    fn corner_click_triggers_return_to_desktop_immediately_but_drag_is_suppressed() {
        let display = DisplayDescriptor::from_raw(1, 0, 0, 1920, 1080, 144, true);
        let mut corners = HotCorners::default();
        let mut actions = [HotCornerAction::Off; 4];
        actions[3] = HotCornerAction::Desktop;

        // Entering the corner without holding a button arms it; clicking triggers immediately.
        assert_eq!(
            corners.sample_with_click(0, &display, (1916, 1076), actions, false, false),
            None
        );
        assert!(corners.is_armed());
        assert_eq!(
            corners.sample_with_click(40, &display, (1916, 1076), actions, false, true),
            Some(HotCornerAction::Desktop)
        );
        assert!(!corners.is_armed());
        // Holding the button down or hovering inside the hysteresis zone does not re-trigger.
        assert_eq!(
            corners.sample_with_click(300, &display, (1916, 1076), actions, false, true),
            None
        );

        // Leave corner completely to reset latch.
        assert_eq!(
            corners.sample_with_click(400, &display, (1850, 1000), actions, false, false),
            None
        );

        // Dragging into the corner with mouse button already held must stay suppressed.
        assert_eq!(
            corners.sample_with_click(500, &display, (1919, 1079), actions, false, true),
            None
        );
        assert_eq!(
            corners.sample_with_click(900, &display, (1919, 1079), actions, false, false),
            None
        );
    }
}
