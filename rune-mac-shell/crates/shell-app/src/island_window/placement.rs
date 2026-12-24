//! Multi-edge physical-pixel placement, Win32 surface attachment/visibility operations,
//! monitor/OLED tracking, auto-hide probe alignment, EdgeNotch flush detection, compact alert
//! banner headroom, and frame-locked `HostBackdrop` / `WM_NCHITTEST` sync for
//! [`NanoIslandController`].

use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use rune::{AppHandle, WindowHandle};
use shell_compositor::island_surface::{
    IslandDockEdge, IslandPlacementInput, IslandSurfaceController, compute_auto_hide_wake_zone_px,
    compute_island_window_rect_px, compute_symmetric_safe_width_px,
    is_island_rect_flush_to_anchor_edge,
};
use shell_compositor::{BackdropRegion, RectPx};
use shell_ui::island::{
    ISLAND_DETACHED_RADIUS_DIP, IslandPhase, IslandStyleMode, NanoIslandState,
};
use shell_win32::{
    DisplayDescriptor, DropTargetEvent, DropTargetHandler, DropZoneEffect, OleDropTargetGuard,
    get_cursor_pos_px, log_warn,
};

use crate::state::ShellRuntime;

use super::config::{
    align_to_compositor_align, apply_compact_oled_shift_for_edge_px,
    compute_menubar_safe_center_gap_px, dock_edge_to_island_edge, dock_mode_to_compositor_edge,
    island_backdrop_style, prefs_to_ui_config, prefs_to_v2_config, should_enable_island_backdrop,
};
use super::controller::NanoIslandController;
use super::cursor_hit::point_inside_capsule_or_aux_px;
use super::detached_pool::clamp_detached_slots_for_topology;

/// Deferred main-window visibility command returned from locked [`NanoIslandController`]
/// methods and executed *after* dropping the controller mutex so synchronous Rune `on_window`
/// / `on_window_released` callbacks can never self-deadlock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MainWindowOp {
    #[default]
    None,
    ShowAt(i32, i32),
    Show,
    Hide,
}

impl MainWindowOp {
    pub(crate) fn apply(self, handle: Option<&AppHandle<NanoIslandState>>) {
        let Some(h) = handle else {
            return;
        };
        match self {
            Self::None => {}
            Self::ShowAt(x, y) => {
                h.set_position((x, y));
                h.show();
            }
            Self::Show => h.show(),
            Self::Hide => h.hide(),
        }
    }
}

/// Inserts a live non-zero HWND into the shared lock-free registry read by `all_island_hwnds()`.
pub(crate) fn register_live_hwnd(live_hwnds: &RwLock<Vec<isize>>, hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut guard = live_hwnds.write().unwrap_or_else(|e| e.into_inner());
    if !guard.contains(&hwnd) {
        guard.push(hwnd);
    }
}

/// Removes a closed HWND from the shared lock-free registry.
pub(crate) fn unregister_live_hwnd(live_hwnds: &RwLock<Vec<isize>>, hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut guard = live_hwnds.write().unwrap_or_else(|e| e.into_inner());
    guard.retain(|&h| h != hwnd);
}

/// Outer shadow breathing margin (DIP) around the compact/expanded capsule inside the main window.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const MAIN_WINDOW_SHADOW_PAD_DIP: f32 = 16.0;

/// Minimum outer padding (DIP) in `EdgeNotch` mode so concave shoulder ears never clip.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const EDGE_NOTCH_MIN_PAD_DIP: f32 = 18.0;

/// Per-frame visual state snapshot read in `.on_frame_drawn` without re-locking Rune state.
#[derive(Clone, Debug)]
pub(crate) struct IslandFrameSnapshot {
    pub(crate) style_mode: IslandStyleMode,
    pub(crate) reduce_transparency: bool,
    pub(crate) phase: IslandPhase,
    pub(crate) edge_notch_active: bool,
    pub(crate) has_bridge_drag: bool,
    pub(crate) capsule_rect_dip: [f32; 4],
    pub(crate) capsule_radius_dip: f32,
    pub(crate) detached_rect_dip: Option<[f32; 4]>,
    pub(crate) alert_rect_dip: Option<[f32; 4]>,
    pub(crate) im_wing_rect_dip: Option<[f32; 4]>,
    pub(crate) animating_bounds: bool,
}

/// Computes the outer canvas padding (DIP) around the capsule body for `(shape_style, edge, phase)`.
#[cfg_attr(not(test), allow(dead_code))]
#[inline]
pub(crate) fn compute_surface_pad_dip(
    shape_style: u32,
    edge: IslandDockEdge,
    phase: IslandPhase,
) -> f32 {
    if shape_style == 1 {
        MAIN_WINDOW_SHADOW_PAD_DIP.max(EDGE_NOTCH_MIN_PAD_DIP)
    } else if edge == IslandDockEdge::TopMenubarFusion && phase == IslandPhase::Compact {
        8.0
    } else {
        MAIN_WINDOW_SHADOW_PAD_DIP
    }
}

/// Builds client-local interactive hit-test rectangles and DirectComposition `HostBackdrop`
/// regions for a drawn frame snapshot (including detached liquid-bridge pill and alert banner).
pub(crate) fn build_frame_hit_and_backdrop_regions(
    snap: &IslandFrameSnapshot,
    expanded_target_rect_dip: Option<[f32; 4]>,
) -> (Vec<[f32; 4]>, Vec<BackdropRegion>) {
    let mut hit_rects = Vec::with_capacity(4);
    let mut primary_hit = snap.capsule_rect_dip;
    if let Some(target_rect) = expanded_target_rect_dip {
        primary_hit = union_rect_dip(primary_hit, target_rect);
    }
    hit_rects.push(primary_hit);

    let mut backdrop_regions = Vec::with_capacity(4);
    let min_extent = snap.capsule_rect_dip[2].min(snap.capsule_rect_dip[3]);
    let skip_primary_backdrop = min_extent <= 10.0;
    if !skip_primary_backdrop {
        let cap_r = snap
            .capsule_radius_dip
            .max(1.0)
            .min(min_extent * 0.5);
        if snap.edge_notch_active {
            let x = snap.capsule_rect_dip[0] + 1.0;
            let y = snap.capsule_rect_dip[1] + 1.0;
            let w = (snap.capsule_rect_dip[2] - 2.0).max(1.0);
            let h = (snap.capsule_rect_dip[3] - 2.0).max(1.0);
            let r = (cap_r - 1.0).max(1.0).min(w.min(h) * 0.5);
            backdrop_regions.push(BackdropRegion::new(x, y, w, h, r));
        } else {
            backdrop_regions.push(BackdropRegion::new(
                snap.capsule_rect_dip[0],
                snap.capsule_rect_dip[1],
                snap.capsule_rect_dip[2],
                snap.capsule_rect_dip[3],
                cap_r,
            ));
        }
    }
    if let Some(det) = snap.detached_rect_dip {
        hit_rects.push(det);
        let det_r = ISLAND_DETACHED_RADIUS_DIP
            .min(det[2].min(det[3]) * 0.5)
            .max(1.0);
        backdrop_regions.push(BackdropRegion::new(det[0], det[1], det[2], det[3], det_r));
    }
    if let Some(alert) = snap.alert_rect_dip {
        hit_rects.push(alert);
        let alert_r = 16.0_f32.min(alert[2].min(alert[3]) * 0.5).max(1.0);
        backdrop_regions.push(BackdropRegion::new(
            alert[0], alert[1], alert[2], alert[3], alert_r,
        ));
    }
    if let Some(wing) = snap.im_wing_rect_dip {
        hit_rects.push(wing);
        let wing_r = (wing[2].min(wing[3]) * 0.5).clamp(1.0, 16.0);
        backdrop_regions.push(BackdropRegion::new(
            wing[0], wing[1], wing[2], wing[3], wing_r,
        ));
    }
    (hit_rects, backdrop_regions)
}

#[inline]
pub(super) fn union_rect_dip(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let x1 = (a[0] + a[2]).max(b[0] + b[2]);
    let y1 = (a[1] + a[3]).max(b[1] + b[3]);
    [x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0)]
}

impl NanoIslandController {
    /// Frame-locked `HostBackdrop` & precision `WM_NCHITTEST` hit-region sync invoked from
    /// Rune's `.on_frame_drawn`. Also cleans up timed-out bridge handoff sessions once the UI
    /// clears `bridge_drag`.
    pub(crate) fn sync_frame_backdrop(
        &mut self,
        snap: &IslandFrameSnapshot,
        runtime: &ShellRuntime,
    ) {
        if !self.prefs.enabled {
            return;
        }
        if snap.phase == IslandPhase::Compact && !snap.animating_bounds {
            self.cached_compact_rect_dip = Some(snap.capsule_rect_dip);
        } else if snap.phase == IslandPhase::Expanded && !snap.animating_bounds {
            self.cached_expanded_rect_dip = Some(snap.capsule_rect_dip);
        }
        let expanded_target = if snap.phase == IslandPhase::Expanded && snap.animating_bounds {
            // While expanding, immediately cover the target expanded footprint in client coordinates
            // so WM_NCHITTEST never drops to HTTRANSPARENT mid-spring and causes hover jitter.
            let target = self
                .cached_expanded_rect_dip
                .unwrap_or_else(|| self.target_capsule_rect_dip_for_phase(IslandPhase::Expanded));
            self.cached_expanded_rect_dip = Some(target);
            Some(target)
        } else {
            None
        };
        let (hit_rects, backdrop_regions) =
            build_frame_hit_and_backdrop_regions(snap, expanded_target);
        self.last_im_wing_rect_dip = snap.im_wing_rect_dip;
        self.last_alert_rect_dip = snap.alert_rect_dip;
        if let Some(surf) = self.surface.as_mut() {
            surf.set_animating(snap.animating_bounds);
        }
        self.sync_hit_regions(&hit_rects);
        self.sync_cursor_hit_cache_frame(snap);

        let enable_bd = should_enable_island_backdrop(snap.style_mode, snap.reduce_transparency);
        let style = island_backdrop_style(self.blur_percent, snap.style_mode);
        if let Some(surf) = self.surface.as_mut() {
            let _ = surf.sync_backdrop_regions(&backdrop_regions, style, enable_bd);
        }

        // Two-phase bridge takeover handoff: hide the standalone detached card ONLY once the main
        // window has actually painted its first bridge frame (`has_bridge_drag == true`).
        if snap.has_bridge_drag
            && let Some(sess) = self.bridge_session.as_mut()
            && sess.pending_hide_detached
        {
            sess.pending_hide_detached = false;
            let wid = sess.widget_id.clone();
            self.detached_pool.set_window_hidden_for_bridge(&wid, true);
        }

        if self
            .bridge_session
            .as_ref()
            .is_some_and(|s| s.awaiting_detached_ready)
            && !snap.has_bridge_drag
        {
            let was_expanded = self
                .bridge_session
                .take()
                .is_some_and(|s| s.canvas_expanded_for_bridge);
            self.phase = IslandPhase::Compact;
            self.set_polled_cursor_inside(None);
            self.sync_cursor_hit_cache_active();
            if was_expanded {
                self.reposition_main_window(runtime, self.should_be_visible());
            }
            return;
        }

        if self.bridge_session.is_none() && self.main_drag.is_none() && snap.phase != self.phase {
            self.on_phase_changed(snap.phase, runtime);
        }
    }

    /// Forwards exact client-local DIP interactive hit rects in physical pixels to
    /// [`IslandSurfaceController::update_hit_regions`] so transparent canvas outside the pill
    /// passes clicks straight through (`HTTRANSPARENT`). Skips lock/mask churn when unchanged.
    pub(crate) fn sync_hit_regions(&mut self, rects_dip: &[[f32; 4]]) {
        if self.last_hit_rects_dip.as_slice() == rects_dip {
            return;
        }
        self.last_hit_rects_dip = rects_dip.to_vec();
        let Some(surf) = self.surface.as_ref() else {
            return;
        };
        let scale = self.active_dpi_scale.max(0.5);
        let rects_px: Vec<RectPx> = rects_dip
            .iter()
            .filter(|r| r[2] > 0.5 && r[3] > 0.5)
            .map(|r| RectPx::from_dip(r[0], r[1], r[2], r[3], scale))
            .collect();
        surf.update_hit_regions(rects_px);
    }

    pub(super) fn apply_main_bounds_px(&mut self, rect_px: RectPx, show: bool) {
        self.last_window_rect_px = Some(rect_px);
        if let Some(surf) = self.surface.as_mut() {
            surf.set_dpi_scale(self.active_dpi_scale);
            let _ = surf.set_bounds_px(rect_px, show);
        }
    }

    pub(super) fn target_capsule_rect_dip_for_phase(&self, phase: IslandPhase) -> [f32; 4] {
        let dpi = self.active_dpi_scale.max(0.5);
        let Some(rect_px) = self.last_window_rect_px else {
            return [0.0, 0.0, 260.0, 44.0];
        };
        if phase == IslandPhase::Compact
            && let Some(cached) = self.cached_compact_rect_dip
        {
            return cached;
        }
        if phase == IslandPhase::Expanded
            && let Some(cached) = self.cached_expanded_rect_dip
        {
            return cached;
        }
        let canvas_w = (rect_px.width() as f32 / dpi).max(1.0);
        let canvas_h = (rect_px.height() as f32 / dpi).max(1.0);
        let mut probe = NanoIslandState::new(prefs_to_ui_config(&self.prefs));
        probe.set_v2_config(prefs_to_v2_config(&self.prefs));
        probe.config.scale_percent = self.effective_scale_percent();
        probe.menubar_safe_width_dip = self.last_safe_width_dip;
        probe.actually_flush = self.last_actually_flush;
        // `Expanded` and `HiddenEdge` geometry depends strictly on preferences/dock_mode, never
        // on live `IslandHubSnapshot` or `media`; avoid deep-cloning the hub snapshot for them.
        if phase == IslandPhase::Compact {
            probe.hub = self.module_hub.snapshot_cached();
            probe.media = self.last_media.clone();
            probe.sync_compact_width_target(true);
        }
        probe.phase = phase;
        match phase {
            IslandPhase::HiddenEdge => {
                probe.edge_reveal.snap(0.0);
                probe.expand_progress.snap(0.0);
            }
            IslandPhase::Expanded => {
                probe.edge_reveal.snap(1.0);
                probe.expand_progress.snap(1.0);
            }
            _ => {
                probe.edge_reveal.snap(1.0);
                probe.expand_progress.snap(0.0);
            }
        }
        probe.current_capsule_rect_dip(canvas_w, canvas_h)
    }

    /// Returns the screen-space physical pixel rectangle of the actual rendered main capsule
    /// (NOT the full transparent canvas) for `phase`.
    pub(super) fn main_capsule_screen_rect_px(&self, phase: IslandPhase) -> Option<RectPx> {
        let win = self.last_window_rect_px?;
        let cap = self.target_capsule_rect_dip_for_phase(phase);
        let dpi = self.active_dpi_scale.max(0.5);
        let local = RectPx::from_dip(cap[0], cap[1], cap[2], cap[3], dpi);
        Some(RectPx::new(
            win.left.saturating_add(local.left),
            win.top.saturating_add(local.top),
            win.left.saturating_add(local.right),
            win.top.saturating_add(local.bottom),
        ))
    }

    /// Returns the screen-space physical pixel rectangle of the live rendered main capsule
    /// (from the most recent frame's hit rects, falling back to `main_capsule_screen_rect_px`).
    pub(super) fn live_capsule_screen_rect_px(&self) -> Option<RectPx> {
        let win = self.last_window_rect_px?;
        let Some(cap) = self.last_hit_rects_dip.first().copied() else {
            return self.main_capsule_screen_rect_px(self.phase);
        };
        if cap[2] <= 0.5 || cap[3] <= 0.5 {
            return self.main_capsule_screen_rect_px(self.phase);
        }
        let dpi = self.active_dpi_scale.max(0.5);
        let local = RectPx::from_dip(cap[0], cap[1], cap[2], cap[3], dpi);
        Some(RectPx::new(
            win.left.saturating_add(local.left),
            win.top.saturating_add(local.top),
            win.left.saturating_add(local.right),
            win.top.saturating_add(local.bottom),
        ))
    }

    /// Returns the screen-space physical pixel rectangle of the live external IM side-wing
    /// capsule from the most recent drawn frame, if visible.
    pub(super) fn im_wing_screen_rect_px(&self) -> Option<RectPx> {
        self.client_dip_rect_to_screen_px(self.last_im_wing_rect_dip?)
    }

    /// Returns the screen-space physical pixel rectangle of the live floating alert banner
    /// from the most recent drawn frame, if visible.
    pub(super) fn alert_screen_rect_px(&self) -> Option<RectPx> {
        self.client_dip_rect_to_screen_px(self.last_alert_rect_dip?)
    }

    pub(super) fn client_dip_rect_to_screen_px(&self, rect: [f32; 4]) -> Option<RectPx> {
        let win = self.last_window_rect_px?;
        if rect[2] <= 0.5 || rect[3] <= 0.5 {
            return None;
        }
        let dpi = self.active_dpi_scale.max(0.5);
        let local = RectPx::from_dip(rect[0], rect[1], rect[2], rect[3], dpi);
        Some(RectPx::new(
            win.left.saturating_add(local.left),
            win.top.saturating_add(local.top),
            win.left.saturating_add(local.right),
            win.top.saturating_add(local.bottom),
        ))
    }

    /// Returns `true` when screen cursor `(cx, cy)` lies inside `cap_rect` (padded by `tol_px`),
    /// inside the external IM side-wing (or floating alert banner when `include_alert`), or inside
    /// the narrow gap bridging `cap_rect` and that companion surface.
    pub(super) fn cursor_inside_island_or_im_wing_px(
        &self,
        cap_rect: RectPx,
        cx: i32,
        cy: i32,
        tol_px: i32,
        include_alert: bool,
    ) -> bool {
        point_inside_capsule_or_aux_px(
            cap_rect,
            self.im_wing_screen_rect_px(),
            if include_alert {
                self.alert_screen_rect_px()
            } else {
                None
            },
            cx,
            cy,
            tol_px,
        )
    }

    /// Computes the generous screen-space physical pixel wake hot-zone along the docked edge
    /// for auto-hide reveal.
    pub(super) fn compute_wake_zone_screen_rect_px(&self, runtime: &ShellRuntime) -> RectPx {
        let mon = self.resolve_target_monitor(runtime);
        let (hmon, is_primary, mon_bounds, work_area, dpi_scale) = match mon {
            Some(desc) => {
                let (l, t, r, b) = desc.metrics.monitor_rect_px();
                let (wl, wt, wr, wb) = desc.work_rect_px();
                (
                    desc.hmonitor,
                    desc.is_primary,
                    RectPx::new(l, t, r, b),
                    RectPx::new(wl, wt, wr, wb),
                    desc.metrics.scale.max(0.5),
                )
            }
            None => (
                self.active_monitor_hmon,
                true,
                self.active_monitor_bounds_px,
                self.active_monitor_bounds_px,
                self.active_dpi_scale.max(0.5),
            ),
        };
        let edge = dock_mode_to_compositor_edge(self.prefs.dock_mode);
        let align = align_to_compositor_align(self.prefs.horizontal_align);
        // When the top MenuBar is hidden on this monitor in TopFloating mode, extend the wake
        // strip up to `mon_bounds.top` so hovering the top-center edge directly wakes NanoIsland.
        let menubar_h_px = if edge == IslandDockEdge::TopFloating
            && runtime.tray_hidden_on_monitor(hmon)
        {
            0
        } else {
            runtime.current_layout().menubar_size_px.1 as i32
        };
        let safe_gap_px = if edge == IslandDockEdge::TopMenubarFusion {
            compute_menubar_safe_center_gap_px(hmon, is_primary, mon_bounds, dpi_scale)
        } else {
            None
        };
        let dock_layout = runtime.current_dock_layout();
        let same_dock_mon =
            hmon == 0 || runtime.active_dock_monitor() == 0 || runtime.active_dock_monitor() == hmon;
        let (dock_edge, dock_rect_px) = if same_dock_mon {
            let (dl, dt, dr, db) = dock_layout.dock_rect_px();
            (
                Some(dock_edge_to_island_edge(runtime.dock_position())),
                Some(RectPx::new(dl, dt, dr, db)),
            )
        } else {
            (None, None)
        };
        compute_auto_hide_wake_zone_px(&IslandPlacementInput {
            monitor_bounds_px: mon_bounds,
            work_area_px: work_area,
            menubar_height_px: menubar_h_px,
            menubar_safe_center_gap_px: safe_gap_px,
            dock_edge,
            dock_rect_px,
            surface_size_px: (1, 1),
            island_edge: edge,
            align,
            scale_factor: dpi_scale,
            flush_to_edge: self.prefs.shape_style == 1,
        })
    }

    /// Updates the lock-free top-edge exclusion span `[left_px, right_px)` reserved for NanoIsland
    /// so auto-hide MenuBar/tray peek ignores cursor entry inside NanoIsland's top wake zone.
    pub(super) fn sync_top_edge_exclusion(&self, runtime: &ShellRuntime) {
        let edge = dock_mode_to_compositor_edge(self.prefs.dock_mode);
        let is_top_edge = matches!(
            edge,
            IslandDockEdge::TopMenubarFusion | IslandDockEdge::TopFloating
        );
        let next = if self.should_be_visible() && is_top_edge {
            let wake = self.compute_wake_zone_screen_rect_px(runtime);
            let mut left = wake.left;
            let mut right = wake.right;
            if let Some(cap) = self.main_capsule_screen_rect_px(IslandPhase::Compact) {
                left = left.min(cap.left);
                right = right.max(cap.right);
            }
            if self.phase == IslandPhase::Expanded
                && let Some(exp) = self.main_capsule_screen_rect_px(IslandPhase::Expanded)
            {
                left = left.min(exp.left);
                right = right.max(exp.right);
            }
            if let Some(wing) = self.im_wing_screen_rect_px() {
                left = left.min(wing.left);
                right = right.max(wing.right);
            }
            let pad = (12.0 * self.active_dpi_scale.max(0.5)).round() as i32;
            let mon = self.active_monitor_bounds_px;
            let ex_left = left.saturating_sub(pad).max(mon.left);
            let ex_right = right.saturating_add(pad).min(mon.right);
            (ex_right > ex_left).then_some((self.active_monitor_hmon, ex_left, ex_right))
        } else {
            None
        };
        *self
            .top_edge_exclusion
            .write()
            .unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub(super) fn reposition_main_window(&mut self, runtime: &ShellRuntime, show: bool) {
        let (base_rect_px, safe_width_dip, actually_flush) =
            self.compute_main_rect_px(runtime, self.phase);
        self.last_actually_flush = actually_flush;
        self.last_safe_width_dip = safe_width_dip;
        let dpi = self.active_dpi_scale.max(0.5);
        let edge = dock_mode_to_compositor_edge(self.prefs.dock_mode);
        let flush_to_edge = self.prefs.shape_style == 1 && actually_flush;
        let (rect_px, oled_dip) = apply_compact_oled_shift_for_edge_px(
            base_rect_px,
            self.active_monitor_bounds_px,
            dpi,
            edge,
            flush_to_edge,
            self.prefs.oled_pixel_shift && self.phase == IslandPhase::Compact,
        );
        if self.phase == IslandPhase::Compact {
            self.last_compact_rect_px = Some(rect_px);
        }
        let canvas_dip = (rect_px.width() as f32 / dpi, rect_px.height() as f32 / dpi);
        // Pre-sync hit regions for the NEW window's client-local coordinate space BEFORE
        // `SetWindowPos`, so synchronous `WM_NCHITTEST` fired during resize never returns
        // `HTTRANSPARENT` and triggers a spurious hover-collapse oscillation.
        self.last_window_rect_px = Some(rect_px);
        self.cached_compact_rect_dip = None;
        self.cached_expanded_rect_dip = None;
        if show {
            let target_hit = self.target_capsule_rect_dip_for_phase(self.phase);
            if self.phase == IslandPhase::Compact {
                self.cached_compact_rect_dip = Some(target_hit);
            } else if self.phase == IslandPhase::Expanded {
                self.cached_expanded_rect_dip = Some(target_hit);
            }
            self.sync_hit_regions(&[target_hit]);
        }
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.canvas_size_dip = canvas_dip;
                st.menubar_safe_width_dip = safe_width_dip;
                st.oled_shift_dip = oled_dip;
                st.actually_flush = actually_flush;
                st.sync_compact_width_target(false);
            });
        }
        self.apply_main_bounds_px(rect_px, show);
        self.sync_top_edge_exclusion(runtime);
        self.refresh_cursor_hit_cache(runtime);
    }

    pub(super) fn resolve_target_monitor(&self, runtime: &ShellRuntime) -> Option<DisplayDescriptor> {
        let topo = runtime.current_monitor_topology();
        if self.prefs.monitor_policy == 1
            && let Some((cx, cy)) = get_cursor_pos_px()
            && let Some(&desc) = topo.monitor_at_point(cx, cy)
        {
            return Some(desc);
        }
        topo.primary()
            .copied()
            .or_else(|| topo.monitors().first().copied())
    }

    /// Computes `(window_rect_px, menubar_safe_width_dip, actually_flush)` for the fixed generous
    /// transparent main canvas on the resolved target monitor, honoring symmetric MenuBar safe
    /// width, Dock overlap avoidance, and EdgeNotch anchor-edge flush detection (with automatic
    /// 36 DIP all-sides fallback when downgraded to Capsule).
    pub(crate) fn compute_main_rect_px(
        &mut self,
        runtime: &ShellRuntime,
        _phase: IslandPhase,
    ) -> (RectPx, Option<f32>, bool) {
        let mon = self.resolve_target_monitor(runtime);
        let (hmon, is_primary, mon_bounds, work_area, dpi_scale) = match mon {
            Some(desc) => {
                let (l, t, r, b) = desc.metrics.monitor_rect_px();
                let (wl, wt, wr, wb) = desc.work_rect_px();
                (
                    desc.hmonitor,
                    desc.is_primary,
                    RectPx::new(l, t, r, b),
                    RectPx::new(wl, wt, wr, wb),
                    desc.metrics.scale.max(0.5),
                )
            }
            None => (
                0,
                true,
                self.active_monitor_bounds_px,
                self.active_monitor_bounds_px,
                self.active_dpi_scale.max(0.5),
            ),
        };
        self.active_monitor_hmon = hmon;
        self.active_monitor_bounds_px = mon_bounds;
        self.active_dpi_scale = dpi_scale;

        let edge = dock_mode_to_compositor_edge(self.prefs.dock_mode);
        let align = align_to_compositor_align(self.prefs.horizontal_align);
        let layout = runtime.current_layout();
        let menubar_h_px = layout.menubar_size_px.1 as i32;
        let safe_gap_px = if edge == IslandDockEdge::TopMenubarFusion {
            compute_menubar_safe_center_gap_px(hmon, is_primary, mon_bounds, dpi_scale)
        } else {
            None
        };
        let safe_width_dip = compute_symmetric_safe_width_px(mon_bounds, safe_gap_px)
            .map(|w_px| (w_px.max(0) as f32) / dpi_scale);

        let dock_layout = runtime.current_dock_layout();
        let same_dock_mon =
            hmon == 0 || runtime.active_dock_monitor() == 0 || runtime.active_dock_monitor() == hmon;
        let (dock_edge, dock_rect_px) = if same_dock_mon {
            let (dl, dt, dr, db) = dock_layout.dock_rect_px();
            (
                Some(dock_edge_to_island_edge(runtime.dock_position())),
                Some(RectPx::new(dl, dt, dr, db)),
            )
        } else {
            (None, None)
        };

        let want_flush = self.prefs.shape_style == 1;
        let mut probe_state = NanoIslandState::new(prefs_to_ui_config(&self.prefs));
        probe_state.set_v2_config(prefs_to_v2_config(&self.prefs));
        probe_state.config.scale_percent = self.effective_scale_percent();
        probe_state.menubar_safe_width_dip = safe_width_dip;
        probe_state.actually_flush = want_flush;
        probe_state.sync_compact_width_target(true);

        let canvas_size_px = |st: &NanoIslandState| -> (i32, i32) {
            let (canvas_w_dip, canvas_h_dip) = st.fixed_canvas_size_dip();
            let surf_w_px = ((canvas_w_dip * dpi_scale).ceil().max(1.0) as i32)
                .min(mon_bounds.width().max(1));
            let surf_h_px = ((canvas_h_dip * dpi_scale).ceil().max(1.0) as i32)
                .min(mon_bounds.height().max(1));
            (surf_w_px, surf_h_px)
        };

        let mut input = IslandPlacementInput {
            monitor_bounds_px: mon_bounds,
            work_area_px: work_area,
            menubar_height_px: menubar_h_px,
            menubar_safe_center_gap_px: safe_gap_px,
            dock_edge,
            dock_rect_px,
            surface_size_px: canvas_size_px(&probe_state),
            island_edge: edge,
            align,
            scale_factor: dpi_scale,
            flush_to_edge: want_flush,
        };
        let mut rect = compute_island_window_rect_px(&input);
        let actually_flush = is_island_rect_flush_to_anchor_edge(
            rect,
            mon_bounds,
            edge,
            menubar_h_px,
            dock_edge,
            dock_rect_px,
        );
        if want_flush && !actually_flush {
            probe_state.actually_flush = false;
            input.flush_to_edge = false;
            input.surface_size_px = canvas_size_px(&probe_state);
            rect = compute_island_window_rect_px(&input);
        }
        (rect, safe_width_dip, actually_flush)
    }

    /// Attaches [`IslandSurfaceController`] on the newly created Rune windowless HWND.
    /// Returns a deferred [`MainWindowOp`] so callers apply `hide()` AFTER dropping the mutex.
    pub(crate) fn attach_hwnd(
        &mut self,
        handle: &WindowHandle,
        hwnd: isize,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            self.pending_show = false;
            return MainWindowOp::Hide;
        }
        self.window_handle = Some(handle.clone());
        runtime.set_island_hwnd(hwnd);
        register_live_hwnd(&self.live_hwnds, hwnd);

        let style = island_backdrop_style(
            self.blur_percent,
            IslandStyleMode::from_pref(self.prefs.style_mode),
        );
        let event_hook = self
            .module_hub
            .build_surface_event_hook(self.island_handle.clone());
        match IslandSurfaceController::attach_with_event_hook(hwnd, style, Some(event_hook)) {
            Ok(mut surf) => {
                self.active_dpi_scale = surf.dpi_scale().max(0.5);
                let _ = surf.set_exclude_from_capture(self.prefs.exclude_from_capture);
                let rt_cancel = Arc::downgrade(runtime);
                let ctrl_cancel = Weak::clone(self_weak);
                surf.set_drag_cancel_hook(Some(Arc::new(move |_reason| {
                    if let (Some(rt), Some(ctrl_arc)) = (rt_cancel.upgrade(), ctrl_cancel.upgrade())
                    {
                        let rt_ui = Arc::clone(&rt);
                        rt.windows.menubar_handle.update_if(move |_, _| {
                            if let Ok(mut ctrl) = ctrl_arc.lock() {
                                ctrl.abort_active_bridge_and_drag(&rt_ui);
                            }
                            false
                        });
                    }
                })));
                self.surface = Some(surf);
                self.sync_file_drop_target();
            }
            Err(err) => {
                log_warn(format!(
                    "nano-island IslandSurfaceController::attach failed: {err}"
                ));
                self.surface = None;
            }
        }

        if self.should_be_visible() {
            self.pending_show = false;
            self.reposition_main_window(runtime, true);
            MainWindowOp::None
        } else {
            self.hide_main_surface(false)
        }
    }

    /// Installs or revokes the Windows OLE `IDropTarget` (`OleDropTargetGuard`) on the main
    /// NanoIsland HWND so files dragged from NanoFiles (`DoDragDrop`) and Explorer smoothly
    /// auto-expand the Drop Shelf and land in `ShelfService`, falling back to `WM_DROPFILES`
    /// if OLE registration fails.
    pub(super) fn sync_file_drop_target(&mut self) {
        let enabled = self.prefs.enabled && self.prefs.enable_shelf_clip;
        if !enabled || self.is_headless {
            self.ole_drop_target = None;
            if let Some(surf) = self.surface.as_mut() {
                surf.set_file_drop_enabled(enabled);
            }
            return;
        }
        let Some(hwnd) = self.surface.as_ref().map(IslandSurfaceController::hwnd) else {
            self.ole_drop_target = None;
            return;
        };
        if hwnd == 0 || self.ole_drop_target.is_some() {
            return;
        }
        if let Some(surf) = self.surface.as_mut() {
            surf.set_file_drop_enabled(false);
        }
        let hub = Arc::clone(&self.module_hub);
        let handle = self.island_handle.clone();
        let handler: DropTargetHandler = Arc::new(move |ev: DropTargetEvent| match ev {
            DropTargetEvent::DragEnter { .. } => {
                hub.focus_shelf_tab_for_drop();
                if let Some(ref h) = handle {
                    h.update(|st, tx| {
                        st.open_page_and_expand("__shelf_clip__");
                        tx.wake_after(Duration::ZERO);
                    });
                }
                DropZoneEffect::PinItem
            }
            DropTargetEvent::DragOver { .. } => DropZoneEffect::PinItem,
            DropTargetEvent::DragLeave => DropZoneEffect::None,
            DropTargetEvent::Drop { files, .. } => {
                let paths: Vec<String> = files
                    .into_iter()
                    .filter_map(|p| {
                        let s = p.to_string_lossy().into_owned();
                        (!s.trim().is_empty()).then_some(s)
                    })
                    .collect();
                if paths.is_empty() {
                    return DropZoneEffect::None;
                }
                let _ = hub.add_dropped_files_and_focus_shelf(paths);
                DropZoneEffect::PinItem
            }
        });
        match OleDropTargetGuard::register(hwnd, handler) {
            Ok(guard) => {
                self.ole_drop_target = Some(guard);
            }
            Err(err) => {
                log_warn(format!(
                    "nano-island OleDropTargetGuard::register failed (falling back to WM_DROPFILES): {err}"
                ));
                if let Some(surf) = self.surface.as_mut() {
                    surf.set_file_drop_enabled(true);
                }
            }
        }
    }

    /// Cleans up [`IslandSurfaceController`] and unregisters own HWND when Rune releases it.
    pub(crate) fn on_hwnd_released(&mut self, runtime: &ShellRuntime) {
        self.ole_drop_target = None;
        if let Some(surface) = self.surface.take() {
            let old_hwnd = surface.hwnd();
            drop(surface);
            if old_hwnd != 0 {
                unregister_live_hwnd(&self.live_hwnds, old_hwnd);
                runtime.set_island_hwnd(0);
                runtime.unregister_own_hwnd(old_hwnd);
            }
        }
        self.window_handle = None;
        self.last_im_wing_rect_dip = None;
        self.last_alert_rect_dip = None;
        self.cached_compact_rect_dip = None;
        self.cached_expanded_rect_dip = None;
        self.cached_wake_zone_px = None;
        self.last_hit_rects_dip.clear();
        self.sync_cursor_hit_cache_active();
        if !self.pending_show {
            self.last_window_rect_px = None;
            *self
                .top_edge_exclusion
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// Repositions the main island onto the cursor's current monitor when Follow-Cursor policy is on.
    pub(crate) fn on_cursor_monitor_changed(&mut self, runtime: &ShellRuntime) {
        if !self.prefs.enabled
            || self.prefs.monitor_policy != 1
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
            || !self.should_be_visible()
        {
            return;
        }
        if let Some(desc) = self.resolve_target_monitor(runtime)
            && desc.hmonitor != self.active_monitor_hmon
        {
            self.reposition_main_window(runtime, true);
        }
    }

    /// Advances compact-mode OLED burn-in mitigation pixel shifting on the 1-minute timer tick.
    pub(crate) fn on_oled_shift_tick(&mut self, runtime: &ShellRuntime) {
        if !self.prefs.enabled
            || !self.prefs.oled_pixel_shift
            || self.phase != IslandPhase::Compact
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
            || !self.should_be_visible()
        {
            return;
        }
        self.reposition_main_window(runtime, true);
    }

    /// Applies screenshot yield (`yield_below_screenshot` / `ensure_topmost`) across main &
    /// detached island surfaces.
    #[allow(dead_code)]
    pub(crate) fn apply_screenshot_yield(&mut self, yielded: bool, target: Option<isize>) {
        self.screenshot_yielded = yielded;
        if !self.prefs.enabled {
            return;
        }
        if let Some(surf) = self.surface.as_ref()
            && surf.is_visible()
        {
            if yielded {
                let _ = surf.yield_below_screenshot(target);
            } else {
                let _ = surf.ensure_topmost();
            }
        }
        self.detached_pool.apply_screenshot_yield(yielded, target);
    }

    /// Re-clamps detached slots and repositions main island on monitor topology / DPI changes.
    pub(crate) fn on_display_topology_changed(
        &mut self,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            return;
        }
        self.abort_active_bridge_and_drag(runtime);
        let topo = runtime.current_monitor_topology();
        if clamp_detached_slots_for_topology(&mut self.prefs, &topo) {
            let clamped = self.prefs.detached_plugins.clone();
            let _ = runtime.commit_settings(|cfg| {
                cfg.preferences.island.detached_plugins = clamped;
            });
        }
        self.reconcile_detached_pool(runtime, self_weak);
        if self.should_be_visible() {
            self.reposition_main_window(runtime, true);
        }
    }

    pub(super) fn ensure_main_window_shown(&mut self, runtime: &ShellRuntime) -> MainWindowOp {
        if !self.prefs.enabled {
            return MainWindowOp::None;
        }
        if self.surface.is_none() {
            let (rect_px, safe_width_dip, actually_flush) =
                self.compute_main_rect_px(runtime, self.phase);
            self.last_actually_flush = actually_flush;
            self.last_safe_width_dip = safe_width_dip;
            self.last_window_rect_px = Some(rect_px);
            self.pending_show = true;
            return MainWindowOp::ShowAt(rect_px.left, rect_px.top);
        }
        self.reposition_main_window(runtime, true);
        MainWindowOp::Show
    }

    pub(super) fn hide_main_surface(&mut self, release_gpu: bool) -> MainWindowOp {
        self.pending_show = false;
        self.last_im_wing_rect_dip = None;
        self.last_alert_rect_dip = None;
        self.set_polled_cursor_inside(None);
        self.sync_cursor_hit_cache_active();
        *self
            .top_edge_exclusion
            .write()
            .unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(surf) = self.surface.as_mut() {
            surf.set_animating(false);
            let _ = surf.hide();
        }
        if release_gpu {
            MainWindowOp::Hide
        } else {
            MainWindowOp::None
        }
    }
}

#[cfg(test)]
mod handoff_tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::island_window::bridge::BridgeSession;
    use crate::island_window::tests::build_test_runtime;

    #[test]
    fn sync_frame_backdrop_handoff_timeout_restores_cursor_hit_cache_active_and_polled_inside() {
        let rt = build_test_runtime();
        let mut ctrl = NanoIslandController::new(true);
        ctrl.prefs.enabled = true;
        ctrl.phase = IslandPhase::DraggingDetach;
        ctrl.set_polled_cursor_inside(Some(true));
        ctrl.bridge_session = Some(BridgeSession {
            widget_id: "__media__".to_owned(),
            bridging: false,
            last_detached_rect_px: RectPx::new(200, 120, 660, 388),
            canvas_rect_px: None,
            animated_handoff: true,
            awaiting_detached_ready: true,
            main_capsule_px: RectPx::new(830, 8, 1090, 52),
            canvas_expanded_for_bridge: false,
            pending_hide_detached: false,
        });
        ctrl.sync_cursor_hit_cache_active();

        let (cache_handle, polled_atom) = ctrl.cursor_hit_cache_handles();
        assert!(!cache_handle.read().unwrap().active);
        assert_eq!(polled_atom.load(Ordering::Acquire), 2);

        let snap = IslandFrameSnapshot {
            style_mode: IslandStyleMode::LiquidGlass,
            reduce_transparency: false,
            phase: IslandPhase::Compact,
            edge_notch_active: false,
            has_bridge_drag: false,
            capsule_rect_dip: [16.0, 16.0, 260.0, 44.0],
            capsule_radius_dip: 22.0,
            detached_rect_dip: None,
            alert_rect_dip: None,
            im_wing_rect_dip: None,
            animating_bounds: false,
        };
        ctrl.sync_frame_backdrop(&snap, &rt);

        assert!(ctrl.bridge_session.is_none());
        assert_eq!(ctrl.phase, IslandPhase::Compact);
        assert_eq!(ctrl.last_polled_cursor_inside, None);
        assert_eq!(polled_atom.load(Ordering::Acquire), 0);
        let cache = cache_handle.read().unwrap();
        assert!(cache.active);
        assert_eq!(cache.phase, IslandPhase::Compact);
    }
}
