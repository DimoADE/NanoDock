//! Cascading submenu geometry synchronization (`WM_NCHITTEST`, dual `HostBackdrop`, and
//! `OutsideClickDismissGuard` bounds).

use rune::WindowHandle;
use shell_compositor::{
    MAX_SAFE_WINDOW_EXTENT_PX, RectPx, RepositionGuard, expand_card_rect_with_shadow_margin_px,
    get_hwnd_dpi_scale, notify_window_geometry_sync_at, show_popover_window_with_regions,
};
use shell_ui::{
    MenuSubmenuLayoutDip, POPOVER_SHADOW_MARGIN_DIP, compute_menu_submenu_layout_dip,
    popover_corner_radius_dip,
};

use crate::state::ShellRuntime;

use super::state::PopoverController;

struct SubmenuRegionGeometry {
    outer_rect_px: RectPx,
    interactive_client_rects: Vec<RectPx>,
    backdrop_regions: Vec<(f32, f32, f32, f32, f32)>,
    submenu_screen_px: Option<RectPx>,
    bridge_screen_px: Option<RectPx>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SubmenuGeometrySyncPlan {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    target_dpi: u32,
    needs_dpi_sync: bool,
}

impl SubmenuGeometrySyncPlan {
    #[inline]
    fn dpi_to_sync(self) -> Option<u32> {
        self.needs_dpi_sync.then_some(self.target_dpi)
    }
}

fn compute_submenu_geometry_sync_plan(
    outer_rect_px: RectPx,
    target_scale: f32,
    rune_scale: Option<f64>,
    hwnd_scale: f32,
    pending_dpi_seen: bool,
) -> Option<SubmenuGeometrySyncPlan> {
    let width = outer_rect_px.width();
    let height = outer_rect_px.height();
    if width <= 0
        || height <= 0
        || width > MAX_SAFE_WINDOW_EXTENT_PX
        || height > MAX_SAFE_WINDOW_EXTENT_PX
    {
        return None;
    }
    let clamped_scale = if target_scale.is_finite() {
        target_scale.max(0.5)
    } else {
        1.0
    };
    let target_dpi = (clamped_scale * 96.0).round().clamp(48.0, 960.0) as u32;
    let needs_dpi_sync = pending_dpi_seen
        || rune_scale
            .map(|s| (s as f32 - clamped_scale).abs() > 1e-3)
            .unwrap_or_else(|| (hwnd_scale - clamped_scale).abs() > 1e-3);
    Some(SubmenuGeometrySyncPlan {
        x: outer_rect_px.left,
        y: outer_rect_px.top,
        width,
        height,
        target_dpi,
        needs_dpi_sync,
    })
}

fn compute_submenu_region_geometry(
    parent_screen_px: RectPx,
    layout: &MenuSubmenuLayoutDip,
    corner_radius: f32,
    scale: f32,
    shadow_margin: f32,
) -> SubmenuRegionGeometry {
    let parent_off_x_px = (layout.parent_rect[0] * scale).round() as i32;
    let parent_off_y_px = (layout.parent_rect[1] * scale).round() as i32;
    let group_left = parent_screen_px.left - parent_off_x_px;
    let group_top = parent_screen_px.top - parent_off_y_px;
    let group_w_px = (layout.total_size.0 * scale).ceil().max(1.0) as i32;
    let group_h_px = (layout.total_size.1 * scale).ceil().max(1.0) as i32;
    let group_rect_px = RectPx::new(
        group_left,
        group_top,
        group_left + group_w_px,
        group_top + group_h_px,
    );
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
    let parent_client_px = rect_dip_to_client_px(layout.parent_rect);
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
    fn drain_surface_subclass_pending_geometry(&self) -> bool {
        if let Some(ref sub_arc) = self.surface_subclass
            && let Ok(sub) = sub_arc.lock()
        {
            let pending_dpi = sub.take_pending_dpi_change().is_some();
            let _ = sub.take_pending_geometry_change();
            pending_dpi
        } else {
            false
        }
    }

    fn apply_submenu_window_geometry(
        &mut self,
        geom: &SubmenuRegionGeometry,
        scale: f32,
        reduce_transparency: bool,
        runtime: &ShellRuntime,
    ) {
        let rune_scale = self.window_handle.as_ref().and_then(WindowHandle::scale);
        let prev_hwnd_scale = get_hwnd_dpi_scale(self.hwnd).max(0.5);

        // Resize/reposition the native HWND and dual `HostBackdrop` atomically under
        // `RepositionGuard` (never via async `WindowHandle::resize_instant`), then deliver a
        // synchronous `notify_window_geometry_sync_at` so winit/Rune's DPI scale, swapchain, and
        // logical viewport match `geom.outer_rect_px` 1:1 on both expand and collapse.
        let show_res = {
            let _reposition_guard = RepositionGuard::enter(self.hwnd);
            let mut hidden_backdrop = None;
            let active_backdrop = if reduce_transparency {
                if let Some(bd) = self.backdrop.as_mut() {
                    let _ = bd.hide();
                }
                &mut hidden_backdrop
            } else {
                &mut self.backdrop
            };
            show_popover_window_with_regions(
                self.hwnd,
                active_backdrop,
                geom.outer_rect_px,
                &geom.backdrop_regions,
                scale,
            )
        };
        if let Err(err) = show_res {
            eprintln!(
                "[shell-app] sync_submenu_geometry show_popover_window_with_regions failed: {err}"
            );
            return;
        }

        let pending_dpi_seen = self.drain_surface_subclass_pending_geometry();
        if let Some(plan) = compute_submenu_geometry_sync_plan(
            geom.outer_rect_px,
            scale,
            rune_scale,
            prev_hwnd_scale,
            pending_dpi_seen,
        ) {
            if let Err(err) = notify_window_geometry_sync_at(
                self.hwnd,
                plan.x,
                plan.y,
                plan.width,
                plan.height,
                plan.dpi_to_sync(),
            ) {
                eprintln!(
                    "[shell-app] sync_submenu_geometry notify_window_geometry_sync_at failed: {err}"
                );
            } else if plan.needs_dpi_sync {
                let _ = self.drain_surface_subclass_pending_geometry();
            }
            // Wake Rune's event loop (without calling `popover_handle.update`) so any
            // `WindowEvent::Resized` buffered while inside `RedrawRequested` / `WakeEvent::App`
            // drains on the immediate next turn with zero stall.
            runtime.windows.popover_handle.wake();
        }
    }

    fn update_submenu_dismiss_target(
        &mut self,
        parent_screen_px: RectPx,
        geom: &SubmenuRegionGeometry,
    ) {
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

    /// Resizes and repositions the shared `PopoverWindow` (`WM_NCHITTEST` interactive rects, dual
    /// `HostBackdrop` clip visuals, and `OutsideClickDismissGuard` bounds) when a cascading
    /// submenu opens or closes, keeping the parent card's screen origin invariant.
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
        let shadow_margin = if self.release_on_close {
            POPOVER_SHADOW_MARGIN_DIP
        } else {
            0.0
        };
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
        self.apply_submenu_window_geometry(&geom, scale, reduce_transparency, runtime);

        let lens_rect_px = if let Some(sub_px) = geom.submenu_screen_px {
            [
                parent_screen_px.left.min(sub_px.left),
                parent_screen_px.top.min(sub_px.top),
                parent_screen_px.right.max(sub_px.right),
                parent_screen_px.bottom.max(sub_px.bottom),
            ]
        } else {
            [
                parent_screen_px.left,
                parent_screen_px.top,
                parent_screen_px.right,
                parent_screen_px.bottom,
            ]
        };
        self.sync_standard_popover_glass_capture(
            runtime,
            geom.outer_rect_px,
            lens_rect_px,
            reduce_transparency,
        );

        self.update_submenu_dismiss_target(parent_screen_px, &geom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::{
        MenuSubmenuSide, PopoverContent, UiLocale, build_apple_menu_items_with_search_hotkey,
    };

    fn sample_apple_menu_with_system_tools() -> (PopoverContent, usize) {
        let items = build_apple_menu_items_with_search_hotkey(UiLocale::ZhCn, true, "Alt+Space");
        let tools_idx = items
            .iter()
            .position(|it| it.effective_id(false) == Some("apple:sub:system_tools"))
            .expect("system tools submenu entry must exist");
        (PopoverContent::Menu { title: None, items }, tools_idx)
    }

    #[test]
    fn submenu_expand_and_collapse_keep_parent_origin_and_sync_full_physical_width() {
        let (content, tools_idx) = sample_apple_menu_with_system_tools();
        let scale = 1.5_f32;
        let corner_radius = popover_corner_radius_dip(&content);

        let base_layout =
            compute_menu_submenu_layout_dip(&content, None, MenuSubmenuSide::Right).unwrap();
        let parent_w_px = (base_layout.parent_rect[2] * scale).ceil() as i32;
        let parent_h_px = (base_layout.parent_rect[3] * scale).ceil() as i32;
        let parent_screen_px = RectPx::new(12, 54, 12 + parent_w_px, 54 + parent_h_px);

        let collapsed_geom = compute_submenu_region_geometry(
            parent_screen_px,
            &base_layout,
            corner_radius,
            scale,
            POPOVER_SHADOW_MARGIN_DIP,
        );
        assert_eq!(collapsed_geom.backdrop_regions.len(), 1);
        assert_eq!(collapsed_geom.interactive_client_rects.len(), 1);
        assert!(collapsed_geom.submenu_screen_px.is_none());

        let expanded_layout =
            compute_menu_submenu_layout_dip(&content, Some(tools_idx), MenuSubmenuSide::Right)
                .unwrap();
        let expanded_geom = compute_submenu_region_geometry(
            parent_screen_px,
            &expanded_layout,
            corner_radius,
            scale,
            POPOVER_SHADOW_MARGIN_DIP,
        );
        assert_eq!(expanded_geom.backdrop_regions.len(), 2);
        assert_eq!(expanded_geom.interactive_client_rects.len(), 3);
        let sub_px = expanded_geom
            .submenu_screen_px
            .expect("expanded submenu screen rect");
        assert!(expanded_geom.outer_rect_px.width() > collapsed_geom.outer_rect_px.width());
        assert_eq!(
            expanded_geom.outer_rect_px.left, collapsed_geom.outer_rect_px.left,
            "right-expanding submenu must preserve outer left origin"
        );
        assert!(sub_px.right <= expanded_geom.outer_rect_px.right);

        let expand_plan = compute_submenu_geometry_sync_plan(
            expanded_geom.outer_rect_px,
            scale,
            Some(1.5),
            1.5,
            false,
        )
        .expect("valid expand sync plan");
        assert_eq!(expand_plan.width, expanded_geom.outer_rect_px.width());
        assert_eq!(expand_plan.height, expanded_geom.outer_rect_px.height());
        assert_eq!(expand_plan.dpi_to_sync(), None);

        // Collapsing back restores exact initial outer rect and sync target dimensions.
        let collapse_plan = compute_submenu_geometry_sync_plan(
            collapsed_geom.outer_rect_px,
            scale,
            Some(1.5),
            1.5,
            false,
        )
        .expect("valid collapse sync plan");
        assert_eq!(collapse_plan.x, collapsed_geom.outer_rect_px.left);
        assert_eq!(collapse_plan.width, collapsed_geom.outer_rect_px.width());
        assert_eq!(collapse_plan.height, collapsed_geom.outer_rect_px.height());
    }

    #[test]
    fn submenu_geometry_sync_plan_flags_dpi_mismatch_and_rejects_invalid_bounds() {
        let rect = RectPx::new(100, 42, 940, 560);
        // Rune cached scale disagrees with monitor DPI -> must request DPI sync (144 DPI).
        let mismatch =
            compute_submenu_geometry_sync_plan(rect, 1.5, Some(1.0), 1.5, false).unwrap();
        assert!(mismatch.needs_dpi_sync);
        assert_eq!(mismatch.dpi_to_sync(), Some(144));

        // Left-side expansion shifts outer left origin while keeping parent card screen origin intact.
        let (content, tools_idx) = sample_apple_menu_with_system_tools();
        let left_layout =
            compute_menu_submenu_layout_dip(&content, Some(tools_idx), MenuSubmenuSide::Left)
                .unwrap();
        let parent_px = RectPx::new(1400, 54, 1400 + 432, 54 + 450);
        let left_geom = compute_submenu_region_geometry(
            parent_px,
            &left_layout,
            popover_corner_radius_dip(&content),
            1.5,
            POPOVER_SHADOW_MARGIN_DIP,
        );
        let parent_client = left_geom.interactive_client_rects[0];
        assert_eq!(left_geom.outer_rect_px.left + parent_client.left, parent_px.left);
        assert!(left_geom.outer_rect_px.left < parent_px.left);

        // Zero / oversized bounds are rejected safely.
        assert!(compute_submenu_geometry_sync_plan(RectPx::new(0, 0, 0, 100), 1.5, Some(1.5), 1.5, false).is_none());
        assert!(
            compute_submenu_geometry_sync_plan(
                RectPx::new(0, 0, MAX_SAFE_WINDOW_EXTENT_PX + 1, 100),
                1.5,
                Some(1.5),
                1.5,
                false,
            )
            .is_none()
        );
    }
}
