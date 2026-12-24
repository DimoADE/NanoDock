use rune::Live;

use crate::motion::{
    SPRING_STACK_EDITOR_CAROUSEL, SPRING_WINDOW_FAN_LIFT, SPRING_WINDOW_FAN_OPEN,
};
use crate::tokens::{CC_PAD_DIP, WINDOW_FAN_MAX_CARDS};

use super::PopoverActiveRuntime;
use super::super::stack_editor::stack_editor_size_dip;
use super::super::window_fan_layout::{animated_card_pose, compute_window_fan_arc_layout};
use super::content::PopoverContent;
use super::state::PopoverState;

/// Per-card pure-`f32` live animation handles for [`PopoverContent::WindowFan`] so open/hover
/// lift springs update card position, rotation, scale, and opacity via `tx.live_only()` without
/// rebuilding the popover view tree or re-running Taffy layout on every VSync frame.
pub(crate) struct WindowFanCardLive {
    pub rect: Live<[f32; 4]>,
    pub rotation: Live<f32>,
    pub scale: Live<f32>,
    pub opacity: Live<f32>,
}

impl Default for WindowFanCardLive {
    fn default() -> Self {
        Self {
            rect: Live::new([0.0, 0.0, 1.0, 1.0]),
            rotation: Live::new(0.0),
            scale: Live::new(1.0),
            opacity: Live::new(1.0),
        }
    }
}

/// Per-entry pure-`f32` live animation handles for [`PopoverContent::StackEditor`] carousel
/// scrolling so intermediate spring frames skip rebuilding nested `WidgetTree` preview cards.
pub(crate) struct StackEditorSlotLive {
    pub rect: Live<[f32; 4]>,
    pub scale: Live<f32>,
    pub opacity: Live<f32>,
}

impl Default for StackEditorSlotLive {
    fn default() -> Self {
        Self {
            rect: Live::new([0.0, 0.0, 1.0, 1.0]),
            scale: Live::new(1.0),
            opacity: Live::new(1.0),
        }
    }
}

impl PopoverState {
    /// Synchronizes all [`WindowFanCardLive`] handles to the current spring positions.
    /// Returns `true` if the live-slot vector length changed and requires a tree rebuild to bind.
    pub(crate) fn sync_window_fan_live_handles(&mut self) -> bool {
        let (PopoverContent::WindowFan { windows, .. }, PopoverActiveRuntime::WindowFan(rt)) =
            (&self.content, &mut self.active_runtime)
        else {
            if let PopoverActiveRuntime::WindowFan(rt) = &mut self.active_runtime {
                let had = !rt.live.is_empty();
                rt.live.clear();
                return had;
            }
            return false;
        };
        let count = windows.len().min(WINDOW_FAN_MAX_CARDS);
        let len_changed = rt.live.len() != count;
        if len_changed {
            rt.live.resize_with(count, WindowFanCardLive::default);
        }
        if count == 0 {
            return len_changed;
        }
        let visible = &windows[..count];
        let layout = compute_window_fan_arc_layout(visible);
        let open_t = rt.open.pos;
        for (idx, live) in rt.live.iter().enumerate() {
            let lift = rt.lifts.get(idx).map_or(0.0, |s| s.pos);
            let (pose, alpha) = animated_card_pose(&layout, idx, open_t, lift);
            let left = pose.center_x - pose.width * 0.5;
            let top = pose.center_y - pose.height;
            live.rect.snap([left, top, pose.width, pose.height]);
            live.rotation.snap(pose.angle_deg.to_radians());
            live.scale.snap(pose.scale);
            live.opacity.snap(alpha);
        }
        len_changed
    }

    /// Synchronizes all [`StackEditorSlotLive`] handles to the stack editor carousel spring.
    /// Returns `true` if a new live entry was inserted and requires a tree rebuild to bind.
    pub(crate) fn sync_stack_editor_live_handles(&mut self) -> bool {
        let (PopoverContent::StackEditor(ed), PopoverActiveRuntime::StackEditor(rt)) =
            (&self.content, &mut self.active_runtime)
        else {
            if let PopoverActiveRuntime::StackEditor(rt) = &mut self.active_runtime {
                let had = !rt.live.is_empty();
                rt.live.clear();
                return had;
            }
            return false;
        };
        let mut inserted = false;
        let (panel_w, panel_h) = stack_editor_size_dip(ed);
        let well_h = (panel_h - 196.0).clamp(210.0, 290.0);
        let well_w = (panel_w - CC_PAD_DIP * 2.0 - 20.0).max(240.0);
        let (raw_w, raw_h) = ed.size.dimensions_dip();
        let fit_scale = ((well_w - 52.0) / raw_w)
            .min((well_h - 76.0) / raw_h)
            .min(0.96);
        let disp_w = raw_w * fit_scale;
        let disp_h = raw_h * fit_scale;
        let stride = disp_h + 46.0;
        let base_top = ((well_h - disp_h) * 0.5 - 10.0).max(18.0);
        let scroll_pos = rt.scroll.pos;
        let card_x = (well_w - disp_w) * 0.5;

        rt.live
            .retain(|id, _| ed.entries.iter().any(|e| e.instance_id == *id));

        for (idx, entry) in ed.entries.iter().enumerate() {
            let delta = idx as f32 - scroll_pos;
            let card_y = base_top + delta * stride;
            let slot_scale = (1.0 - delta.abs() * 0.06).clamp(0.86, 1.0);
            let slot_alpha = (1.0 - (delta.abs() - 0.85).max(0.0) * 0.7).clamp(0.45, 1.0);
            let is_dragged_here = ed.drag_active_instance == Some(entry.instance_id);
            let (dx, dy) = if is_dragged_here && !ed.drag_outside {
                (ed.drag_offset_dip[0] * 0.35, ed.drag_offset_dip[1] * 0.35)
            } else {
                (0.0, 0.0)
            };
            let live = rt.live.entry(entry.instance_id).or_insert_with(|| {
                inserted = true;
                StackEditorSlotLive::default()
            });
            live.rect
                .snap([card_x + dx, card_y + dy, disp_w, disp_h + 26.0]);
            live.scale.snap(slot_scale);
            live.opacity.snap(slot_alpha);
        }
        inserted
    }

    pub(crate) fn step_stack_editor_spring(&mut self, dt: f32) -> (bool, bool) {
        let prev_visible_mask = match (&self.content, &self.active_runtime) {
            (PopoverContent::StackEditor(ed), PopoverActiveRuntime::StackEditor(rt))
                if !rt.scroll.settled =>
            {
                let pos = rt.scroll.pos;
                let mut vis = Vec::with_capacity(ed.entries.len());
                for (idx, entry) in ed.entries.iter().enumerate() {
                    if (idx as f32 - pos).abs() <= 1.7 {
                        vis.push(entry.instance_id);
                    }
                }
                vis
            }
            _ => return (false, false),
        };

        let reduce_motion = self.reduce_motion;
        let (moved, settled) = {
            let Some(rt) = self.stack_editor_runtime_mut() else {
                return (false, false);
            };
            let moved =
                rt.scroll
                    .step_with_motion(SPRING_STACK_EDITOR_CAROUSEL, dt, reduce_motion);
            (moved, rt.scroll.settled)
        };
        let next_visible_mask = match (&self.content, &self.active_runtime) {
            (PopoverContent::StackEditor(ed), PopoverActiveRuntime::StackEditor(rt)) => {
                let pos = rt.scroll.pos;
                let mut vis = Vec::with_capacity(ed.entries.len());
                for (idx, entry) in ed.entries.iter().enumerate() {
                    if (idx as f32 - pos).abs() <= 1.7 {
                        vis.push(entry.instance_id);
                    }
                }
                vis
            }
            _ => Vec::new(),
        };
        let handles_changed = self.sync_stack_editor_live_handles();
        let topology_changed = prev_visible_mask != next_visible_mask;
        let needs_rebuild = (moved && (topology_changed || settled)) || handles_changed;
        (needs_rebuild, !settled)
    }

    pub(crate) fn step_window_fan_springs(&mut self, now: f64, fallback_dt: f32) -> (bool, bool) {
        if !matches!(self.content, PopoverContent::WindowFan { .. }) {
            return (false, false);
        }
        let reduce_motion = self.reduce_motion;
        let (changed, topology_changed, still_active) = {
            let Some(rt) = self.window_fan_runtime_mut() else {
                return (false, false);
            };
            let open_moving = !rt.open.settled;
            let lift_moving = rt.lifts.iter().any(|s| !s.settled);
            if !open_moving && !lift_moving {
                if rt.hovered.is_none()
                    && rt
                        .top
                        .is_some_and(|i| rt.lifts.get(i).is_none_or(|s| s.pos <= 0.005))
                {
                    rt.top = None;
                    return (true, false);
                }
                return (false, false);
            }
            let step_dt = if rt.last_step_now > 0.0 && now > rt.last_step_now {
                (now - rt.last_step_now).clamp(1.0 / 360.0, 0.05) as f32
            } else {
                fallback_dt
            };
            let mut changed = false;
            if open_moving {
                changed |= rt
                    .open
                    .step_with_motion(SPRING_WINDOW_FAN_OPEN, step_dt, reduce_motion);
            }
            for spring in &mut rt.lifts {
                if !spring.settled {
                    changed |=
                        spring.step_with_motion(SPRING_WINDOW_FAN_LIFT, step_dt, reduce_motion);
                }
            }
            rt.last_step_now = now;
            let mut topology_changed = false;
            if rt.hovered.is_none()
                && rt
                    .top
                    .is_some_and(|i| rt.lifts.get(i).is_none_or(|s| s.pos <= 0.005))
            {
                rt.top = None;
                topology_changed = true;
            }
            let still_active = !rt.open.settled || rt.lifts.iter().any(|s| !s.settled);
            if !still_active {
                rt.last_step_now = 0.0;
            }
            (changed, topology_changed, still_active)
        };
        let handles_changed = self.sync_window_fan_live_handles();
        // Intermediate spring frames push pure-f32 Live rect/rotation/scale/opacity handles via
        // `tx.live_only()` with zero tree rebuild; rebuild only on paint-order change, handle
        // allocation, or final settle.
        let needs_rebuild = topology_changed || handles_changed || (changed && !still_active);
        (needs_rebuild, still_active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::UiLocale;
    use crate::popover::{
        PopoverCallbacks, StackEditorEntryView, StackEditorState, WindowFanCard,
    };

    #[test]
    fn window_fan_and_stack_editor_intermediate_springs_skip_tree_rebuilds() {
        let cards = vec![
            WindowFanCard::new(101, "Alpha", true, false),
            WindowFanCard::new(102, "Beta", false, false),
        ];
        let mut fan = PopoverState::new(
            PopoverContent::WindowFan {
                app_id: "code".into(),
                app_name: "Code".into(),
                windows: cards,
                locale: UiLocale::EnUs,
            },
            PopoverCallbacks::default(),
        );
        fan.open(fan.content.clone());
        let (rebuilt, active) = fan.step_window_fan_springs(0.016, 1.0 / 60.0);
        assert!(active, "window fan open spring should still be animating");
        assert!(!rebuilt, "intermediate window fan spring frames must run live_only");

        let mut stack = PopoverState::new(
            PopoverContent::StackEditor(StackEditorState {
                card_id: 1,
                size: shell_widget_ir::WidgetSize::Small,
                smart_rotate: true,
                active_index: 0,
                entries: vec![
                    StackEditorEntryView {
                        instance_id: 1,
                        widget_id: "clock".into(),
                        display_name: "Clock".into(),
                        enabled: true,
                        tree: None,
                    },
                    StackEditorEntryView {
                        instance_id: 2,
                        widget_id: "weather".into(),
                        display_name: "Weather".into(),
                        enabled: true,
                        tree: None,
                    },
                ],
                available_templates: Vec::new(),
                show_add_grid: false,
                drag_active_instance: None,
                drag_offset_dip: [0.0, 0.0],
                drag_outside: false,
                locale: UiLocale::EnUs,
            }),
            PopoverCallbacks::default(),
        );
        stack.retarget_stack_editor_scroll(1.0);
        let (se_rebuilt, se_active) = stack.step_stack_editor_spring(1.0 / 60.0);
        assert!(se_active, "stack editor scroll spring should still be animating");
        assert!(!se_rebuilt, "intermediate stack editor scroll frames with stable visibility must run live_only");
    }
}
