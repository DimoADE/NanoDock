//! Continuous four-edge magnetic dragging for the main NanoIsland capsule.

use shell_compositor::RectPx;
use shell_compositor::island_surface::{
    IslandDockEdge, IslandHorizontalAlign, nearest_edge_for_point, snap_point_to_edge,
};

use crate::ui::{IslandDragPhase, IslandPhase};

use super::bridge_api::IslandHostBridge;
use super::config::{
    compositor_align_to_pref, compositor_edge_to_dock_mode, prefs_to_ui_config,
};
use super::controller::NanoIslandController;
use super::detached_full_card::upgrade_top_edge_for_menubar_fusion;

/// Live state tracked while the user drags the main NanoIsland capsule across screen edges.
#[derive(Clone, Copy, Debug)]
pub(super) struct MainIslandDragState {
    pub(super) grab_offset_px: (i32, i32),
    pub(super) window_size_px: (i32, i32),
    pub(super) snapped_on_edge: bool,
}

impl NanoIslandController {
    /// Snaps the main island to the closest monitor edge during legacy single-point drag updates.
    pub(crate) fn handle_drag_main_island(
        &mut self,
        cursor_px: (i32, i32),
        host: &dyn IslandHostBridge,
    ) {
        self.handle_drag_main_island_phase(IslandDragPhase::Move, cursor_px, host);
    }

    /// Tracks continuous main-island dragging across the screen with magnetic four-edge snapping
    /// (automatically morphing into vertical rails on left/right edges and snapping to the nearest
    /// edge on release).
    pub(crate) fn handle_drag_main_island_phase(
        &mut self,
        phase: IslandDragPhase,
        cursor_px: (i32, i32),
        host: &dyn IslandHostBridge,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let (mon_bounds, dpi) = self.resolve_drag_monitor_bounds(cursor_px, host);
        match phase {
            IslandDragPhase::Down => self.handle_main_drag_down(cursor_px, host),
            IslandDragPhase::Move => {
                self.handle_main_drag_move(cursor_px, mon_bounds, dpi, host);
            }
            IslandDragPhase::Up => self.handle_main_drag_up(cursor_px, mon_bounds, host),
            IslandDragPhase::Cancel => self.handle_main_drag_cancel(host),
        }
    }

    fn handle_main_drag_down(&mut self, cursor_px: (i32, i32), host: &dyn IslandHostBridge) {
        let _ = self.unshrink_compact_canvas(host);
        let win = self
            .last_window_rect_px
            .unwrap_or_else(|| self.compute_main_rect_px(host, IslandPhase::Compact).0);
        self.main_drag = Some(MainIslandDragState {
            grab_offset_px: (win.left - cursor_px.0, win.top - cursor_px.1),
            window_size_px: (win.width().max(1), win.height().max(1)),
            snapped_on_edge: true,
        });
        self.sync_cursor_hit_cache_active();
        if let Some(surf) = self.surface.as_ref() {
            let _ = surf.begin_pointer_drag_capture();
        }
        if let Some(h) = &self.island_handle {
            h.update(|st, _| st.set_main_dragging(true));
        }
    }

    fn handle_main_drag_move(
        &mut self,
        cursor_px: (i32, i32),
        mon_bounds: RectPx,
        dpi: f32,
        host: &dyn IslandHostBridge,
    ) {
        let was_snapped = self.main_drag.is_some_and(|d| d.snapped_on_edge);
        let threshold_dip = if was_snapped { 52.0 } else { 28.0 };
        let threshold_px = (threshold_dip * dpi).round() as i32;
        let menubar_h = host.current_overlay_layout().menubar_height_px;
        if let Some((raw_edge, align)) = snap_point_to_edge(cursor_px, mon_bounds, threshold_px) {
            let edge = upgrade_top_edge_for_menubar_fusion(
                raw_edge, align, cursor_px, mon_bounds, menubar_h,
            );
            let next_mode = compositor_edge_to_dock_mode(edge);
            let next_align = compositor_align_to_pref(align);
            let edge_changed = !was_snapped
                || self.prefs.dock_mode != next_mode
                || self.prefs.horizontal_align != next_align;
            if edge_changed {
                self.apply_snapped_edge(edge, align, host, false);
            }
            if let Some(d) = self.main_drag.as_mut() {
                d.snapped_on_edge = true;
                if let Some(win) = self.last_window_rect_px {
                    d.window_size_px = (win.width().max(1), win.height().max(1));
                }
            }
            return;
        }
        let (w, h, ox, oy) = match self.main_drag.as_mut() {
            Some(d) => {
                if d.snapped_on_edge {
                    d.snapped_on_edge = false;
                    d.grab_offset_px = (-d.window_size_px.0 / 2, -d.window_size_px.1 / 2);
                }
                (
                    d.window_size_px.0,
                    d.window_size_px.1,
                    d.grab_offset_px.0,
                    d.grab_offset_px.1,
                )
            }
            None => {
                let win = self
                    .last_window_rect_px
                    .unwrap_or_else(|| self.compute_main_rect_px(host, IslandPhase::Compact).0);
                (
                    win.width().max(1),
                    win.height().max(1),
                    -win.width() / 2,
                    -win.height() / 2,
                )
            }
        };
        let nx = (cursor_px.0 + ox)
            .clamp(mon_bounds.left, (mon_bounds.right - w).max(mon_bounds.left));
        let ny = (cursor_px.1 + oy)
            .clamp(mon_bounds.top, (mon_bounds.bottom - h).max(mon_bounds.top));
        let next_rect = RectPx::new(nx, ny, nx + w, ny + h);
        if self.last_window_rect_px != Some(next_rect) {
            self.apply_main_bounds_px(next_rect, true);
        }
    }

    fn handle_main_drag_up(
        &mut self,
        cursor_px: (i32, i32),
        mon_bounds: RectPx,
        host: &dyn IslandHostBridge,
    ) {
        let was_snapped = self.main_drag.take().is_some_and(|d| d.snapped_on_edge);
        if let Some(surf) = self.surface.as_ref() {
            let _ = surf.end_pointer_drag_capture();
        }
        if let Some(h) = &self.island_handle {
            h.update(|st, _| st.set_main_dragging(false));
        }
        if !was_snapped
            && let Some((raw_edge, align)) = nearest_edge_for_point(cursor_px, mon_bounds)
        {
            let menubar_h = host.current_overlay_layout().menubar_height_px;
            let edge = upgrade_top_edge_for_menubar_fusion(
                raw_edge, align, cursor_px, mon_bounds, menubar_h,
            );
            self.apply_snapped_edge(edge, align, host, true);
        } else {
            let final_mode = self.prefs.dock_mode;
            let final_align = self.prefs.horizontal_align;
            let _ = host.commit_island_preferences(Box::new(move |island| {
                island.dock_mode = final_mode;
                island.horizontal_align = final_align;
            }));
            self.reposition_main_window(host, true);
            host.refresh_settings_window();
        }
    }

    fn handle_main_drag_cancel(&mut self, host: &dyn IslandHostBridge) {
        self.main_drag = None;
        self.sync_cursor_hit_cache_active();
        if let Some(surf) = self.surface.as_ref() {
            let _ = surf.end_pointer_drag_capture();
        }
        if let Some(h) = &self.island_handle {
            h.update(|st, _| st.set_main_dragging(false));
        }
        self.reposition_main_window(host, true);
    }

    fn resolve_drag_monitor_bounds(
        &mut self,
        cursor_px: (i32, i32),
        host: &dyn IslandHostBridge,
    ) -> (RectPx, f32) {
        let topo = host.current_monitor_topology();
        if let Some(&desc) = topo.monitor_at_point(cursor_px.0, cursor_px.1) {
            let (l, t, r, b) = desc.metrics.monitor_rect_px();
            let bounds = RectPx::new(l, t, r, b);
            let dpi = desc.metrics.scale.max(0.5);
            if self.prefs.monitor_policy == 1 {
                self.active_monitor_hmon = desc.hmonitor;
                self.active_monitor_bounds_px = bounds;
                self.active_dpi_scale = dpi;
            }
            return (bounds, dpi);
        }
        (self.active_monitor_bounds_px, self.active_dpi_scale.max(0.5))
    }

    fn apply_snapped_edge(
        &mut self,
        edge: IslandDockEdge,
        align: IslandHorizontalAlign,
        host: &dyn IslandHostBridge,
        persist: bool,
    ) {
        let next_mode = compositor_edge_to_dock_mode(edge);
        let next_align = compositor_align_to_pref(align);
        let changed =
            self.prefs.dock_mode != next_mode || self.prefs.horizontal_align != next_align;
        self.prefs.dock_mode = next_mode;
        self.prefs.horizontal_align = next_align;
        if changed && persist {
            let _ = host.commit_island_preferences(Box::new(move |island| {
                island.dock_mode = next_mode;
                island.horizontal_align = next_align;
            }));
        }
        let ui_cfg = prefs_to_ui_config(&self.prefs);
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.apply_config(ui_cfg));
        }
        self.reposition_main_window(host, true);
        if changed && persist {
            host.refresh_settings_window();
        }
    }
}
