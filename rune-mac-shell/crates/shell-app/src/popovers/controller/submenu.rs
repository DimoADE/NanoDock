//! Cascading submenu pre-allocated outer frame placement and geometry synchronization
//! (`WM_NCHITTEST`, dual `HostBackdrop`, and `OutsideClickDismissGuard` bounds).

use rune::WindowHandle;
use shell_compositor::{
    BackdropRegion, CompositorError, HostBackdropController, MAX_SAFE_WINDOW_EXTENT_PX,
    MonitorBoundsPx, POPOVER_EDGE_MARGIN_DIP, PopoverAnchor, RectPx, RepositionGuard,
    compute_popover_rect_px, expand_card_rect_with_shadow_margin_px, get_hwnd_dpi_scale,
    notify_window_geometry_sync_at, show_popover_window_with_regions,
};
use shell_ui::{
    MenuSubmenuLayoutDip, MenuSubmenuSide, POPOVER_SUBMENU_GAP_DIP, PopoverContent,
    compute_max_submenu_width_dip, compute_menu_submenu_layout_dip, popover_corner_radius_dip,
};

use crate::state::ShellRuntime;

use super::state::PopoverController;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::popovers) struct InitialPopoverPlacement {
    pub(in crate::popovers) card_rect_px: RectPx,
    pub(in crate::popovers) outer_rect_px: RectPx,
    pub(in crate::popovers) inner_card_client_rect_px: RectPx,
    pub(in crate::popovers) card_offset_dip: (f32, f32),
    pub(in crate::popovers) submenu_side: MenuSubmenuSide,
}

pub(in crate::popovers) struct SubmenuRegionGeometry {
    pub(in crate::popovers) outer_rect_px: RectPx,
    pub(in crate::popovers) interactive_client_rects: Vec<RectPx>,
    pub(in crate::popovers) backdrop_regions: Vec<(f32, f32, f32, f32, f32)>,
    pub(in crate::popovers) submenu_screen_px: Option<RectPx>,
    pub(in crate::popovers) bridge_screen_px: Option<RectPx>,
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

#[inline]
pub(in crate::popovers) fn submenu_needs_window_resize(
    allocated_outer_rect_px: Option<RectPx>,
    target_outer_rect_px: RectPx,
) -> bool {
    allocated_outer_rect_px != Some(target_outer_rect_px)
}

fn resolve_submenu_side_for_content(
    max_sub_w: f32,
    monitor: MonitorBoundsPx,
    parent_card_rect_px: RectPx,
    scale: f32,
) -> MenuSubmenuSide {
    if max_sub_w <= 0.0 {
        return MenuSubmenuSide::Right;
    }
    let right_avail_dip = (monitor.right - parent_card_rect_px.right) as f32 / scale;
    let left_avail_dip = (parent_card_rect_px.left - monitor.left) as f32 / scale;
    if right_avail_dip < max_sub_w + POPOVER_SUBMENU_GAP_DIP + POPOVER_EDGE_MARGIN_DIP
        && left_avail_dip > right_avail_dip
    {
        MenuSubmenuSide::Left
    } else {
        MenuSubmenuSide::Right
    }
}

fn clamp_parent_card_for_submenu_envelope(
    card_rect_px: RectPx,
    layout: &MenuSubmenuLayoutDip,
    monitor: MonitorBoundsPx,
    scale: f32,
) -> RectPx {
    let edge_margin_px = (POPOVER_EDGE_MARGIN_DIP * scale).round() as i32;
    let parent_off_x_px = (layout.parent_rect[0] * scale).round() as i32;
    let parent_off_y_px = (layout.parent_rect[1] * scale).round() as i32;
    let group_w_px = (layout.total_size.0 * scale).ceil().max(1.0) as i32;
    let group_h_px = (layout.total_size.1 * scale).ceil().max(1.0) as i32;

    let min_group_x = monitor.left.saturating_add(edge_margin_px);
    let max_group_x = monitor
        .right
        .saturating_sub(edge_margin_px)
        .saturating_sub(group_w_px)
        .max(min_group_x);
    let raw_group_left = card_rect_px.left - parent_off_x_px;
    let dx = raw_group_left.clamp(min_group_x, max_group_x) - raw_group_left;

    let min_group_y = monitor.top.saturating_add(edge_margin_px);
    let max_group_y = monitor
        .bottom
        .saturating_sub(edge_margin_px)
        .saturating_sub(group_h_px)
        .max(min_group_y);
    let raw_group_top = card_rect_px.top - parent_off_y_px;
    let dy = raw_group_top.clamp(min_group_y, max_group_y) - raw_group_top;

    RectPx::new(
        card_rect_px.left + dx,
        card_rect_px.top + dy,
        card_rect_px.right + dx,
        card_rect_px.bottom + dy,
    )
}

/// Computes initial popover card screen bounds and transparent outer HWND bounds.
///
/// For menus containing at least one enabled cascading submenu, pre-allocates the full combined
/// envelope (width + vertical headroom) on the chosen `MenuSubmenuSide` clamped inside `monitor`,
/// while keeping `inner_card_client_rect_px` and `card_offset_dip` strictly restricted to the
/// visible parent card so expanding/switching/collapsing submenus requires zero HWND/SwapChain
/// resizes and reserved blank space stays click-through and backdrop-free.
pub(in crate::popovers) fn compute_initial_popover_placement(
    anchor: PopoverAnchor,
    content: Option<&PopoverContent>,
    size_dip: (f32, f32),
    preferred_submenu_side: Option<MenuSubmenuSide>,
    monitor: MonitorBoundsPx,
    scale: f32,
    shadow_margin: f32,
) -> InitialPopoverPlacement {
    let safe_scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let card_rect_px = compute_popover_rect_px(anchor, size_dip, monitor, safe_scale);
    if let Some(menu_content) = content {
        let max_sub_w = compute_max_submenu_width_dip(menu_content);
        if max_sub_w > 0.0 {
            let submenu_side = preferred_submenu_side.unwrap_or_else(|| {
                resolve_submenu_side_for_content(max_sub_w, monitor, card_rect_px, safe_scale)
            });
            if let Some(layout) =
                compute_menu_submenu_layout_dip(menu_content, None, submenu_side)
            {
                let clamped_card_px = clamp_parent_card_for_submenu_envelope(
                    card_rect_px,
                    &layout,
                    monitor,
                    safe_scale,
                );
                let geom = compute_submenu_region_geometry(
                    clamped_card_px,
                    &layout,
                    0.0,
                    safe_scale,
                    shadow_margin,
                );
                let inner_card_client_rect_px = geom.interactive_client_rects[0];
                let card_offset_dip = (geom.backdrop_regions[0].0, geom.backdrop_regions[0].1);
                return InitialPopoverPlacement {
                    card_rect_px: clamped_card_px,
                    outer_rect_px: geom.outer_rect_px,
                    inner_card_client_rect_px,
                    card_offset_dip,
                    submenu_side,
                };
            }
        }
    }
    let (outer_rect_px, inner_card_client_rect_px) =
        expand_card_rect_with_shadow_margin_px(card_rect_px, shadow_margin, safe_scale);
    let card_offset_dip = (
        inner_card_client_rect_px.left as f32 / safe_scale,
        inner_card_client_rect_px.top as f32 / safe_scale,
    );
    InitialPopoverPlacement {
        card_rect_px,
        outer_rect_px,
        inner_card_client_rect_px,
        card_offset_dip,
        submenu_side: MenuSubmenuSide::Right,
    }
}

fn sync_backdrop_regions_in_place(
    backdrop: &mut Option<HostBackdropController>,
    card_regions_dip: &[(f32, f32, f32, f32, f32)],
    dpi_scale: f32,
    reduce_transparency: bool,
) -> std::result::Result<(), CompositorError> {
    let Some(bd) = backdrop.as_mut() else {
        return Ok(());
    };
    if reduce_transparency {
        return bd.hide();
    }
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let inset_px = 0.5 / scale;
    let regions: Vec<BackdropRegion> = card_regions_dip
        .iter()
        .filter_map(|&(x, y, w, h, r)| {
            let safe_w = if w.is_finite() { w.max(0.0) } else { 0.0 };
            let safe_h = if h.is_finite() { h.max(0.0) } else { 0.0 };
            let cw = (safe_w - 2.0 * inset_px).max(0.0);
            let ch = (safe_h - 2.0 * inset_px).max(0.0);
            if cw <= 0.0 || ch <= 0.0 {
                return None;
            }
            let safe_x = if x.is_finite() { x } else { 0.0 };
            let safe_y = if y.is_finite() { y } else { 0.0 };
            let safe_r = if r.is_finite() { r.max(0.0) } else { 0.0 };
            Some(BackdropRegion::new(
                safe_x + inset_px,
                safe_y + inset_px,
                cw,
                ch,
                (safe_r - inset_px).max(0.0),
            ))
        })
        .collect();
    bd.update_regions_with_smoothing(&regions, scale, 0.0)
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

pub(in crate::popovers) fn compute_submenu_region_geometry(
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
        // Fast path (pre-allocated transparent outer frame): the live HWND and Rune SwapChain
        // already cover `geom.outer_rect_px`, so update ONLY the DirectComposition `HostBackdrop`
        // regions in place without calling `SetWindowPos` / `resize_instant`. The current frame
        // renders the complete submenu in one pass with zero SwapChain-resize clipping race.
        if !submenu_needs_window_resize(self.active_outer_rect_px, geom.outer_rect_px) {
            if let Err(err) = sync_backdrop_regions_in_place(
                &mut self.backdrop,
                &geom.backdrop_regions,
                scale,
                reduce_transparency,
            ) {
                eprintln!(
                    "[shell-app] sync_submenu_geometry sync_backdrop_regions_in_place failed: {err}"
                );
            }
            return;
        }

        // Fallback path: if the target outer bounds ever exceed the pre-allocated frame, resize
        // the native HWND and dual `HostBackdrop` atomically under `RepositionGuard` and deliver
        // a synchronous geometry notification so winit/Rune's swapchain catches up cleanly.
        let rune_scale = self.window_handle.as_ref().and_then(WindowHandle::scale);
        let prev_hwnd_scale = get_hwnd_dpi_scale(self.hwnd).max(0.5);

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
        self.active_outer_rect_px = Some(geom.outer_rect_px);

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

    /// Synchronizes `WM_NCHITTEST` interactive rects, `HostBackdrop` clip visuals, Liquid Glass
    /// capture lens, and `OutsideClickDismissGuard` bounds when a cascading submenu opens,
    /// switches, or closes — keeping the parent card's screen origin invariant and performing zero
    /// HWND/SwapChain resize whenever the pre-allocated outer frame already covers the target.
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
        let shadow_margin = self.active_shadow_margin();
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

    #[test]
    fn submenu_geometry_sync_plan_flags_dpi_mismatch_and_rejects_invalid_bounds() {
        let rect = RectPx::new(100, 42, 940, 560);
        // Rune cached scale disagrees with monitor DPI -> must request DPI sync (144 DPI).
        let mismatch =
            compute_submenu_geometry_sync_plan(rect, 1.5, Some(1.0), 1.5, false).unwrap();
        assert!(mismatch.needs_dpi_sync);
        assert_eq!(mismatch.dpi_to_sync(), Some(144));

        // Matching scale needs no DPI sync.
        let exact = compute_submenu_geometry_sync_plan(rect, 1.5, Some(1.5), 1.5, false).unwrap();
        assert!(!exact.needs_dpi_sync);
        assert_eq!(exact.dpi_to_sync(), None);
        assert_eq!((exact.x, exact.y, exact.width, exact.height), (100, 42, 840, 518));

        // Zero / oversized bounds are rejected safely.
        assert!(
            compute_submenu_geometry_sync_plan(RectPx::new(0, 0, 0, 100), 1.5, Some(1.5), 1.5, false)
                .is_none()
        );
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
