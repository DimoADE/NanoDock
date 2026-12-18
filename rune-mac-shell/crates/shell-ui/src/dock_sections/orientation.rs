use crate::{DockBoundsDip, DockState};

/// The fisheye solver works in (along edge, toward edge) coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockOrientation {
    #[default]
    Bottom,
    Left,
    Right,
}

impl DockOrientation {
    pub fn dimensions(self, (width, height): (f32, f32)) -> (f32, f32) {
        if self == Self::Bottom { (width, height) } else { (height, width) }
    }

    pub fn point(self, width: f32, x: f32, y: f32) -> (f32, f32) {
        match self {
            Self::Bottom => (x, y),
            Self::Left => (y, width - x),
            Self::Right => (y, x),
        }
    }

    pub fn rect(self, width: f32, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        match self {
            Self::Bottom => [x, y, w, h],
            Self::Left => [width - y - h, x, h, w],
            Self::Right => [y, x, h, w],
        }
    }

    pub fn bounds(self, width: f32, bounds: DockBoundsDip) -> DockBoundsDip {
        let [x, y, width, height] = self.rect(width, [bounds.x, bounds.y, bounds.width, bounds.height]);
        DockBoundsDip { x, y, width, height, radius: bounds.radius }
    }
}

impl DockState {
    pub fn set_orientation(&mut self, orientation: DockOrientation) {
        if self.orientation != orientation {
            self.cancel_drag();
            self.orientation = orientation;
            self.on_pointer_leave();
        }
    }

    pub fn canvas_size(&self) -> (f32, f32) {
        self.orientation.dimensions(self.window_size)
    }

    pub fn axis_point(&self, x: f32, y: f32) -> (f32, f32) {
        self.orientation.point(self.canvas_size().0, x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upright_side_icons_hit_their_original_slot() {
        for orientation in [DockOrientation::Left, DockOrientation::Right] {
            let rect = orientation.rect(320.0, [100.0, 250.0, 44.0, 44.0]);
            assert_eq!(orientation.point(320.0, rect[0] + 22.0, rect[1] + 22.0), (122.0, 272.0));
        }
    }

    #[test]
    fn insertion_preview_retargets_and_returns_to_rest() {
        let mut item = crate::DockItemState::new("a", "A");
        item.is_pinned = true;
        let mut state = DockState::new(vec![item], Default::default(), (620.0, 160.0));
        let rest = state.slot_anchor_x_dip(0);
        assert!(state.set_external_pin_preview(Some(0)));
        assert!(!state.set_external_pin_preview(Some(0)));
        state.step_animations(1.0 / 60.0);
        let first = state.slot_anchor_x_dip(0);
        assert!(first > rest);
        for _ in 0..90 { state.step_animations(1.0 / 60.0); }
        assert!(state.slot_anchor_x_dip(0) > first);
        state.set_external_pin_preview(Some(1));
        for _ in 0..90 { state.step_animations(1.0 / 60.0); }
        assert!(state.slot_anchor_x_dip(0) < rest);
        state.set_external_pin_preview(None);
        for _ in 0..90 { state.step_animations(1.0 / 60.0); }
        assert_eq!(state.slot_anchor_x_dip(0), rest);
        assert!(!state.has_active_drag_slide());
    }

    #[test]
    fn vertical_hover_hit_and_drag_share_the_same_axis() {
        for side in [DockOrientation::Left, DockOrientation::Right] {
            let mut item = crate::DockItemState::new("a", "A");
            item.is_pinned = true;
            let mut state = DockState::new(vec![item], Default::default(), (420.0, 820.0));
            state.set_orientation(side);
            state.set_window_size(420.0, 820.0);
            state.set_monitor_width_dip(820.0);
            let cx = state.slot_anchor_x_dip(0);
            let bounds = state.current_resting_bounds();
            let [x, y, ..] = side.rect(420.0, [cx, bounds.y + bounds.height / 2.0, 0.0, 0.0]);
            assert_eq!(state.hit_test_slot_dip(x, y), Some(0));
            assert!(state.update_hover_pointer_dip(Some((x, y))));
            state.step_animations(1.0 / 60.0);
            assert!(state.is_tooltip_visible());
            assert!(state.on_pointer_down_drag(x, y));
            assert!(state.on_pointer_move_drag(210.0, y));
            assert!(state.is_drag_pending_unpin());
        }
    }
}
