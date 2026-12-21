//! Cascading submenu geometry synchronization (`WM_NCHITTEST`, dual `HostBackdrop`, and
//! `OutsideClickDismissGuard` bounds).

use shell_compositor::{
    RectPx, expand_card_rect_with_shadow_margin_px, show_popover_window_with_regions,
};
use shell_ui::{MenuSubmenuLayoutDip, compute_menu_submenu_layout_dip, popover_corner_radius_dip};
use shell_win32::apply_window_rect_region;

use crate::state::ShellRuntime;

use super::state::PopoverController;

struct SubmenuRegionGeometry {
    outer_rect_px: RectPx,
    interactive_client_rects: Vec<RectPx>,
    backdrop_regions: Vec<(f32, f32, f32, f32, f32)>,
    submenu_screen_px: Option<RectPx>,
    bridge_screen_px: Option<RectPx>,
}

fn relative_to_window(rect: RectPx, outer: RectPx) -> RectPx {
    RectPx::new(
        rect.left - outer.left,
        rect.top - outer.top,
        rect.right - outer.left,
        rect.bottom - outer.top,
    )
}

fn bounding_rect(a: RectPx, b: RectPx) -> RectPx {
    RectPx::new(
        a.left.min(b.left),
        a.top.min(b.top),
        a.right.max(b.right),
        a.bottom.max(b.bottom),
    )
}

// Grow before the new frame, shrink only after it replaces the old one. A direct
// switch can grow one axis and shrink the other. None means the full HWND.
fn menu_clip_transition(
    current: Option<RectPx>,
    next: Option<RectPx>,
    full: RectPx,
) -> (Option<RectPx>, Option<RectPx>) {
    let Some(next) = next else {
        return (None, None);
    };
    let both = bounding_rect(current.unwrap_or(full), next);
    ((both != full).then_some(both), (both != next).then_some(next))
}

fn menu_canvas_rect_px(
    parent_screen_px: RectPx,
    layout: &MenuSubmenuLayoutDip,
    scale: f32,
) -> RectPx {
    let parent_off_x_px = (layout.parent_rect[0] * scale).round() as i32;
    let parent_off_y_px = (layout.parent_rect[1] * scale).round() as i32;
    let group_left = parent_screen_px.left - parent_off_x_px;
    let group_top = parent_screen_px.top - parent_off_y_px;
    let group_w_px = (layout.total_size.0 * scale).ceil().max(1.0) as i32;
    let group_h_px = (layout.total_size.1 * scale).ceil().max(1.0) as i32;
    RectPx::new(
        group_left,
        group_top,
        group_left + group_w_px,
        group_top + group_h_px,
    )
}

fn compute_submenu_region_geometry(
    parent_screen_px: RectPx,
    layout: &MenuSubmenuLayoutDip,
    corner_radius: f32,
    scale: f32,
    shadow_margin: f32,
) -> SubmenuRegionGeometry {
    let group_rect_px = menu_canvas_rect_px(parent_screen_px, layout, scale);
    let (outer_rect_px, inner_group_client_px) =
        expand_card_rect_with_shadow_margin_px(group_rect_px, shadow_margin, scale);
    let m_dip_x = inner_group_client_px.left as f32 / scale;
    let m_dip_y = inner_group_client_px.top as f32 / scale;

    let rect_dip_to_client_px = |r: [f32; 4]| -> RectPx {
        RectPx::new(
            inner_group_client_px.left + (r[0] * scale).round() as i32,
            inner_group_client_px.top + (r[1] * scale).round() as i32,
            inner_group_client_px.left + ((r[0] + r[2]) * scale).ceil() as i32,
            inner_group_client_px.top + ((r[1] + r[3]) * scale).ceil() as i32,
        )
    };
    let client_to_screen_px = |rc: RectPx| -> RectPx {
        RectPx::new(
            outer_rect_px.left + rc.left,
            outer_rect_px.top + rc.top,
            outer_rect_px.left + rc.right,
            outer_rect_px.top + rc.bottom,
        )
    };

    let mut interactive_client_rects = Vec::with_capacity(3);
    let parent_client_px = relative_to_window(parent_screen_px, outer_rect_px);
    interactive_client_rects.push(parent_client_px);

    let mut backdrop_regions = Vec::with_capacity(2);
    backdrop_regions.push((
        m_dip_x + layout.parent_rect[0],
        m_dip_y + layout.parent_rect[1],
        layout.parent_rect[2],
        layout.parent_rect[3],
        corner_radius,
    ));

    let submenu_screen_px = layout.submenu_rect.map(|sr| {
        let sr_client = rect_dip_to_client_px(sr);
        interactive_client_rects.push(sr_client);
        backdrop_regions.push((
            m_dip_x + sr[0],
            m_dip_y + sr[1],
            sr[2],
            sr[3],
            corner_radius,
        ));
        client_to_screen_px(sr_client)
    });
    let bridge_screen_px = layout.bridge_rect.map(|br| {
        let br_client = rect_dip_to_client_px(br);
        interactive_client_rects.push(br_client);
        client_to_screen_px(br_client)
    });

    SubmenuRegionGeometry {
        outer_rect_px,
        interactive_client_rects,
        backdrop_regions,
        submenu_screen_px,
        bridge_screen_px,
    }
}

impl PopoverController {
    /// Size the host before hover. Only the visible parent is interactive on first show.
    pub(super) fn initial_window_rects(&self, card: RectPx, scale: f32) -> (RectPx, RectPx) {
        let margin = self.active_shadow_margin();
        let layout = self.active_content.as_ref().and_then(|content| {
            compute_menu_submenu_layout_dip(content, None, self.active_submenu_side)
        });
        let Some(layout) = layout.filter(|l| l.total_size.0 > l.parent_rect[2]) else {
            return expand_card_rect_with_shadow_margin_px(card, margin, scale);
        };
        let canvas = menu_canvas_rect_px(card, &layout, scale);
        let (outer, _) = expand_card_rect_with_shadow_margin_px(canvas, margin, scale);
        (outer, relative_to_window(card, outer))
    }

    /// Monitor capture must stay anchored to the original parent, even on hover.
    pub(super) fn menu_monitor_anchor(&self, outer: RectPx) -> Option<[i32; 4]> {
        if self.allow_screenshots
            || !matches!(self.active_content, Some(shell_ui::PopoverContent::Menu { .. }))
        {
            return None;
        }
        let (parent, _) = expand_card_rect_with_shadow_margin_px(
            self.active_parent_card_rect_px?,
            self.active_shadow_margin(),
            self.dpi_scale.max(0.5),
        );
        (parent != outer).then_some([parent.left, parent.top, parent.right, parent.bottom])
    }

    // HTTRANSPARENT alone does not pass a click to a different process. Clip the unused
    // canvas to the old menu bounds, including its shadow, and reset on shared HWND reuse.
    pub(super) fn menu_clip_for(&self, outer: RectPx, visible: RectPx, scale: f32) -> Option<RectPx> {
        let (paint, _) =
            expand_card_rect_with_shadow_margin_px(visible, self.active_shadow_margin(), scale);
        (paint != outer).then(|| relative_to_window(paint, outer))
    }

    pub(super) fn apply_menu_clip(&mut self, clip: Option<RectPx>) {
        if self.menu_clip == clip {
            return;
        }
        let region = clip.map(|r| (r.left, r.top, r.right, r.bottom));
        apply_window_rect_region(self.hwnd, region.as_ref().map(std::slice::from_ref));
        self.menu_clip = clip;
    }

    /// Change only the visible regions on hover. A queued Rune resize can otherwise trail the
    /// first submenu paint even though the native window has already grown.
    ///
    /// Invoked from `PopoverState::on_submenu_changed`; MUST NEVER call `popover_handle.update`.
    pub fn sync_submenu_geometry(
        &mut self,
        open_submenu_index: Option<usize>,
        runtime: &ShellRuntime,
    ) {
        self.active_open_submenu = open_submenu_index;
        if self.hwnd == 0 {
            return;
        }
        let Some(ref content) = self.active_content else {
            return;
        };
        let Some(parent_screen_px) = self.active_parent_card_rect_px else {
            return;
        };
        let Some(layout) =
            compute_menu_submenu_layout_dip(content, open_submenu_index, self.active_submenu_side)
        else {
            return;
        };

        let scale = self.dpi_scale.max(0.5);
        let shadow_margin = self.shadow_margin(content);
        let corner_radius = popover_corner_radius_dip(content);
        let geom = compute_submenu_region_geometry(
            parent_screen_px,
            &layout,
            corner_radius,
            scale,
            shadow_margin,
        );

        self.active_card_rect_px = Some(parent_screen_px);
        self.active_submenu_card_rect_px = geom.submenu_screen_px;

        if let Some(ref sub_arc) = self.surface_subclass
            && let Ok(sub) = sub_arc.lock()
        {
            sub.set_interactive_client_rects(&geom.interactive_client_rects);
        }

        let reduce_transparency = runtime.effective_reduce_transparency();
        let mut hidden_backdrop = None;
        let active_backdrop = if reduce_transparency {
            if let Some(bd) = self.backdrop.as_mut() {
                let _ = bd.hide();
            }
            &mut hidden_backdrop
        } else {
            &mut self.backdrop
        };
        if let Err(err) = show_popover_window_with_regions(
            self.hwnd,
            active_backdrop,
            geom.outer_rect_px,
            &geom.backdrop_regions,
            self.dpi_scale,
        ) {
            eprintln!(
                "[shell-app] sync_submenu_geometry show_popover_window_with_regions failed: {err}"
            );
        }
        let visible = geom.submenu_screen_px.map_or(parent_screen_px, |sub| {
            bounding_rect(parent_screen_px, sub)
        });
        let outer = geom.outer_rect_px;
        let full = RectPx::new(0, 0, outer.width(), outer.height());
        let next = self.menu_clip_for(outer, visible, scale);
        let (now, after_draw) = menu_clip_transition(self.menu_clip, next, full);
        self.pending_menu_clip = after_draw;
        self.apply_menu_clip(now);
        self.sync_standard_popover_glass_capture(
            runtime,
            outer,
            [visible.left, visible.top, visible.right, visible.bottom],
            reduce_transparency,
        );

        if let Some(ref mut target) = self.active_dismiss_target {
            target.fallback_popover_rect_px = parent_screen_px;
            let mut extras = Vec::with_capacity(2);
            if let Some(sub_px) = geom.submenu_screen_px {
                extras.push(sub_px);
            }
            if let Some(br_px) = geom.bridge_screen_px {
                extras.push(br_px);
            }
            target.extra_popover_rects_px = extras;
            if let Some(guard) = self.dismiss_guard.as_ref()
                && !guard.is_dismissed()
            {
                guard.update_target(target.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submenu_clip_preserves_the_last_frame_until_the_next_is_drawn() {
        let full = RectPx::new(0, 0, 840, 900);
        let parent = RectPx::new(0, 0, 540, 782);
        let wide = RectPx::new(0, 0, 840, 782);
        let tall = RectPx::new(0, 0, 720, 900);

        // A wider child should be readable immediately, even if the menu was just closed.
        assert_eq!(menu_clip_transition(Some(parent), Some(wide), full), (Some(wide), None));
        let (now, pending) = menu_clip_transition(Some(wide), Some(parent), full);
        assert_eq!((now, pending), (Some(wide), Some(parent)));
        assert_eq!(menu_clip_transition(now, Some(wide), full), (Some(wide), None));

        // Both the last wide frame and the first tall frame must fit during a direct switch.
        assert_eq!(menu_clip_transition(Some(wide), Some(tall), full), (None, Some(tall)));
        assert_eq!(menu_clip_transition(None, Some(parent), full), (None, Some(parent)));
        assert_eq!(menu_clip_transition(Some(tall), None, full), (None, None));
    }
}
