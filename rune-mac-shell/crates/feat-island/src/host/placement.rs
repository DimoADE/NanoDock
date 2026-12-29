//! Multi-edge physical-pixel placement, auto-hide probe alignment, EdgeNotch flush detection,
//! and frame-locked `HostBackdrop` / `WM_NCHITTEST` sync for [`NanoIslandController`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use rune::AppHandle;
use shell_compositor::island_surface::{
    IslandDockEdge, IslandHorizontalAlign, IslandPlacementInput, IslandSurfaceController,
    compute_auto_hide_wake_zone_px, compute_island_window_rect_px, compute_symmetric_safe_width_px,
    is_island_rect_flush_to_anchor_edge,
};
use shell_compositor::{BackdropRegion, RectPx};
use shell_win32::{DisplayDescriptor, get_cursor_pos_px};

use crate::ui::{
    ISLAND_COMPACT_IDLE_SHRINK_SECS, ISLAND_DETACHED_RADIUS_DIP, IslandPhase, IslandStyleMode,
    NanoIslandState,
};

use super::bridge_api::IslandHostBridge;
use super::config::{
    align_to_compositor_align, apply_compact_oled_shift_for_edge_px, compute_island_lens_rect_px,
    compute_island_menubar_avoidance_dip, compute_menubar_safe_center_gap_px,
    dock_edge_to_island_edge, dock_mode_to_compositor_edge, island_backdrop_style,
    prefs_to_ui_config, prefs_to_v2_config, should_enable_island_backdrop,
    should_hide_island_host_backdrop_for_optical_lens, should_use_island_optical_lens,
};
use super::controller::NanoIslandController;
use super::cursor_hit::point_inside_capsule_or_aux_px;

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
#[cfg(test)]
pub(crate) const MAIN_WINDOW_SHADOW_PAD_DIP: f32 = 16.0;

/// Minimum outer padding (DIP) in `EdgeNotch` mode so concave shoulder ears never clip.
#[cfg(test)]
pub(crate) const EDGE_NOTCH_MIN_PAD_DIP: f32 = 18.0;

/// Controller-side mirror of NanoIsland's 30-second compact idle canvas shrink state.
#[derive(Clone, Debug)]
pub(super) struct CompactIdleState {
    pub(super) shrunk: bool,
    pub(super) elapsed_secs: f32,
    pub(super) last_can_shrink: bool,
    pub(super) last_compact_width_dip: Option<f32>,
    pub(super) parked_compact_width_dip: Option<f32>,
    pub(super) shrunk_flag: Arc<AtomicBool>,
}

impl Default for CompactIdleState {
    fn default() -> Self {
        Self {
            shrunk: false,
            elapsed_secs: 0.0,
            last_can_shrink: true,
            last_compact_width_dip: None,
            parked_compact_width_dip: None,
            shrunk_flag: Arc::new(AtomicBool::new(false)),
        }
    }
}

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
    pub(crate) can_shrink_compact: bool,
    pub(crate) compact_size_dip: (f32, f32),
    pub(crate) text_input_focused: bool,
}

impl IslandFrameSnapshot {
    /// Captures a frame-locked snapshot of the active NanoIsland geometry and chrome flags.
    pub(crate) fn from_state(st: &NanoIslandState) -> Self {
        let rect = st.current_capsule_rect_dip(st.canvas_size_dip.0, st.canvas_size_dip.1);
        Self {
            style_mode: st.config.style_mode,
            reduce_transparency: st.reduce_transparency,
            phase: st.phase,
            edge_notch_active: st.is_effective_edge_notch(),
            has_bridge_drag: st.bridge_drag.is_some(),
            capsule_rect_dip: rect,
            capsule_radius_dip: st.capsule_corner_radius_dip(rect),
            detached_rect_dip: st
                .bridge_drag
                .as_ref()
                .map(|d| d.rendered_detached_rect_dip()),
            alert_rect_dip: st.alert_banner_rect_dip(st.canvas_size_dip.0, st.canvas_size_dip.1),
            im_wing_rect_dip: st.im_wing_rect_dip(st.canvas_size_dip.0, st.canvas_size_dip.1),
            animating_bounds: st.is_bounds_animating(),
            can_shrink_compact: st.can_shrink_compact_canvas(),
            compact_size_dip: st.compact_size_dip(),
            text_input_focused: st.has_focused_text_input(),
        }
    }
}

/// Computes the outer canvas padding (DIP) around the capsule body for `(shape_style, edge, phase)`.
#[cfg(test)]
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
/// regions for a drawn frame snapshot.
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
        let cap_r = snap.capsule_radius_dip.max(1.0).min(min_extent * 0.5);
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
    /// Rune's `.on_frame_drawn`.
    pub(crate) fn sync_frame_backdrop(
        &mut self,
        snap: &IslandFrameSnapshot,
        host: &dyn IslandHostBridge,
    ) {
        if !self.prefs.enabled {
            return;
        }
        self.compact_idle.last_can_shrink = snap.can_shrink_compact;
        if snap.phase == IslandPhase::Compact && !snap.animating_bounds {
            self.cached_compact_rect_dip = Some(snap.capsule_rect_dip);
            self.compact_idle.last_compact_width_dip = Some(snap.compact_size_dip.0);
        } else if snap.phase == IslandPhase::Expanded && !snap.animating_bounds {
            self.cached_expanded_rect_dip = Some(snap.capsule_rect_dip);
        }
        let width_drifted = self
            .compact_idle
            .parked_compact_width_dip
            .is_some_and(|pw| (snap.compact_size_dip.0 - pw).abs() > 2.0);
        if self.compact_idle.shrunk
            && (!snap.can_shrink_compact || snap.phase != IslandPhase::Compact || width_drifted)
        {
            self.unshrink_compact_canvas(host);
        } else if !snap.can_shrink_compact || snap.phase != IslandPhase::Compact {
            self.compact_idle.elapsed_secs = 0.0;
        }
        let expanded_target = if snap.phase == IslandPhase::Expanded && snap.animating_bounds {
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
        let want_focusable = snap.text_input_focused && snap.phase == IslandPhase::Expanded;
        if let Some(surf) = self.surface.as_mut() {
            surf.set_animating(snap.animating_bounds);
            let _ = surf.set_keyboard_focusable(want_focusable);
        }
        self.sync_hit_regions(&hit_rects);
        self.sync_cursor_hit_cache_frame(snap);
        self.sync_frame_optical_lens(snap);

        let hide_bd_for_lens = self.blur_percent > 0
            && should_hide_island_host_backdrop_for_optical_lens(
                snap.style_mode,
                snap.reduce_transparency,
                self.optical_probe.has_live_lens_frame(),
            );
        let enable_bd = should_enable_island_backdrop(snap.style_mode, snap.reduce_transparency)
            && !hide_bd_for_lens;
        let style = island_backdrop_style(self.blur_percent, snap.style_mode);
        if let Some(surf) = self.surface.as_mut() {
            let _ = surf.sync_backdrop_regions(&backdrop_regions, style, enable_bd);
        }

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
                self.reposition_main_window(host, self.should_be_visible());
            }
            return;
        }

        if self.bridge_session.is_none() && self.main_drag.is_none() && snap.phase != self.phase {
            self.on_phase_changed(snap.phase, host);
        } else if !snap.animating_bounds
            && matches!(snap.phase, IslandPhase::Compact | IslandPhase::Expanded)
        {
            self.sync_menubar_avoidance(host);
        }
    }

    fn sync_frame_optical_lens(&mut self, snap: &IslandFrameSnapshot) {
        let want_lens = self.should_be_visible()
            && self.blur_percent > 0
            && should_use_island_optical_lens(snap.style_mode, snap.reduce_transparency)
            && !self.is_headless;
        let Some(capture) = self.capture.as_mut() else {
            return;
        };
        let hwnd = self.surface.as_ref().map_or(0, IslandSurfaceController::hwnd);
        if want_lens
            && hwnd != 0
            && let Some(win) = self.last_window_rect_px
        {
            let lens_rect = compute_island_lens_rect_px(
                win,
                self.active_dpi_scale,
                snap.capsule_rect_dip,
                &[
                    snap.detached_rect_dip,
                    snap.alert_rect_dip,
                    snap.im_wing_rect_dip,
                ],
            );
            let allow_ss = !self.prefs.exclude_from_capture && self.allow_screenshots;
            capture.sync_with_lens(
                hwnd,
                (win.left, win.top),
                (win.width(), win.height()),
                Some(lens_rect),
                true,
                allow_ss,
            );
        } else {
            capture.stop();
        }
    }

    /// Forwards exact client-local DIP interactive hit rects in physical pixels to
    /// [`shell_compositor::island_surface::IslandSurfaceController::update_hit_regions`].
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
        probe.locale = self.locale;
        if phase == IslandPhase::Compact {
            probe.hub = self.module_hub.snapshot_cached();
            probe.media = self.last_media.clone();
            probe.network = self.last_network;
            probe.sync_compact_width_target(true);
            if let Some(live_w) = self.compact_idle.last_compact_width_dip {
                probe.compact_width_spring.snap(live_w);
            }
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

    pub(super) fn im_wing_screen_rect_px(&self) -> Option<RectPx> {
        self.client_dip_rect_to_screen_px(self.last_im_wing_rect_dip?)
    }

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

    pub(super) fn compute_wake_zone_screen_rect_px(&self, host: &dyn IslandHostBridge) -> RectPx {
        let mon = self.resolve_target_monitor(host);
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
        let menubar_h_px =
            if edge == IslandDockEdge::TopFloating && host.tray_hidden_on_monitor(hmon) {
                0
            } else {
                host.current_overlay_layout().menubar_height_px
            };
        let safe_gap_px = if edge == IslandDockEdge::TopMenubarFusion {
            compute_menubar_safe_center_gap_px(hmon, is_primary, mon_bounds, dpi_scale)
        } else {
            None
        };
        let (dock_edge, dock_rect_px) = match host.dock_geometry_on_monitor(hmon) {
            Some((de, dr)) => (Some(dock_edge_to_island_edge(de)), Some(dr)),
            None => (None, None),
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

    pub(super) fn sync_top_edge_exclusion(&self, host: &dyn IslandHostBridge) {
        let edge = dock_mode_to_compositor_edge(self.prefs.dock_mode);
        let is_top_edge = matches!(
            edge,
            IslandDockEdge::TopMenubarFusion | IslandDockEdge::TopFloating
        );
        let next = if self.should_be_visible() && is_top_edge {
            let wake = self.compute_wake_zone_screen_rect_px(host);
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
        self.sync_menubar_avoidance(host);
    }

    /// Synchronizes the live top-edge NanoIsland horizontal footprint into `MenuBarState` so tray
    /// icons, quick launchers, and status capsules skip or collect around the island in BOTH
    /// `Compact` and `Expanded` phases (and immediately clear when hidden/disabled).
    pub(super) fn sync_menubar_avoidance(&self, host: &dyn IslandHostBridge) {
        let cap_px = match self.phase {
            IslandPhase::Expanded => {
                let target = self.main_capsule_screen_rect_px(IslandPhase::Expanded);
                let live = self.live_capsule_screen_rect_px();
                match (live, target) {
                    (Some(a), Some(b)) => Some(RectPx::new(
                        a.left.min(b.left),
                        a.top.min(b.top),
                        a.right.max(b.right),
                        a.bottom.max(b.bottom),
                    )),
                    (a, b) => a.or(b),
                }
            }
            IslandPhase::Compact => {
                let target = self.main_capsule_screen_rect_px(IslandPhase::Compact);
                let live = self.live_capsule_screen_rect_px();
                match (live, target) {
                    (Some(l), Some(t)) if l.height() <= t.height() + 24 => Some(l),
                    (_, Some(t)) => Some(t),
                    (l, None) => l,
                }
            }
            _ => self.main_capsule_screen_rect_px(IslandPhase::Compact),
        };
        let span = compute_island_menubar_avoidance_dip(
            self.prefs.enabled,
            self.should_be_visible(),
            self.screenshot_yielded,
            self.phase,
            self.prefs.dock_mode,
            self.prefs.shape_style == 1 && self.last_actually_flush,
            self.active_monitor_hmon,
            self.active_monitor_bounds_px,
            self.active_dpi_scale,
            cap_px,
            self.im_wing_screen_rect_px(),
        );
        host.sync_menubar_avoidance(span);
    }

    pub(super) fn reposition_main_window(&mut self, host: &dyn IslandHostBridge, show: bool) {
        let (base_rect_px, safe_width_dip, actually_flush) =
            self.compute_main_rect_px(host, self.phase);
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
        let shrunk = self.compact_idle.shrunk && self.phase == IslandPhase::Compact;
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.canvas_size_dip = canvas_dip;
                st.menubar_safe_width_dip = safe_width_dip;
                st.oled_shift_dip = oled_dip;
                st.actually_flush = actually_flush;
                st.compact_idle_shrunk = shrunk;
                st.compact_idle_elapsed_secs = if shrunk {
                    ISLAND_COMPACT_IDLE_SHRINK_SECS
                } else {
                    0.0
                };
                st.sync_compact_width_target(false);
            });
        }
        self.apply_main_bounds_px(rect_px, show);
        self.sync_top_edge_exclusion(host);
        self.refresh_cursor_hit_cache(host);
    }

    /// Returns the lock-free atomic flag mirrored with [`CompactIdleState::shrunk`].
    pub(crate) fn compact_idle_shrunk_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.compact_idle.shrunk_flag)
    }

    /// Resets controller-side compact idle shrink bookkeeping without issuing an HWND resize.
    #[inline]
    pub(super) fn clear_compact_idle_state(&mut self) {
        self.compact_idle.shrunk = false;
        self.compact_idle.elapsed_secs = 0.0;
        self.compact_idle.parked_compact_width_dip = None;
        self.compact_idle.shrunk_flag.store(false, Ordering::Release);
    }

    /// Immediately restores the fixed main canvas if currently compact-idle-shrunk.
    /// Returns `true` when the canvas transitioned from parked back to full fixed size.
    pub(crate) fn unshrink_compact_canvas(&mut self, host: &dyn IslandHostBridge) -> bool {
        self.compact_idle.elapsed_secs = 0.0;
        if !self.compact_idle.shrunk {
            return false;
        }
        self.compact_idle.shrunk = false;
        self.compact_idle.parked_compact_width_dip = None;
        self.compact_idle.shrunk_flag.store(false, Ordering::Release);
        if self.should_be_visible()
            && self.bridge_session.is_none()
            && self.main_drag.is_none()
        {
            self.reposition_main_window(host, true);
        } else if let Some(h) = &self.island_handle {
            h.update(|st, _| {
                let _ = st.reset_compact_idle_shrink();
            });
        }
        true
    }

    /// Advances the 30-second compact idle canvas shrink timer from a low-frequency host tick.
    /// Returns `true` when the HWND canvas transitioned between fixed and parked sizes.
    pub(crate) fn advance_compact_idle(
        &mut self,
        dt_secs: f32,
        host: &dyn IslandHostBridge,
    ) -> bool {
        let dt = if dt_secs.is_finite() {
            dt_secs.max(0.0)
        } else {
            0.0
        };
        let eligible = self.should_be_visible()
            && self.phase == IslandPhase::Compact
            && self.bridge_session.is_none()
            && self.main_drag.is_none()
            && self.compact_idle.last_can_shrink
            && self.last_polled_cursor_inside != Some(true)
            && self.last_im_wing_rect_dip.is_none()
            && self.last_alert_rect_dip.is_none();
        if !eligible {
            return self.unshrink_compact_canvas(host);
        }
        if self.compact_idle.shrunk {
            return false;
        }
        self.compact_idle.elapsed_secs += dt;
        if self.compact_idle.elapsed_secs < ISLAND_COMPACT_IDLE_SHRINK_SECS {
            return false;
        }
        self.compact_idle.shrunk = true;
        self.compact_idle.parked_compact_width_dip = self.compact_idle.last_compact_width_dip;
        self.compact_idle.shrunk_flag.store(true, Ordering::Release);
        self.reposition_main_window(host, true);
        true
    }

    pub(super) fn resolve_target_monitor(
        &self,
        host: &dyn IslandHostBridge,
    ) -> Option<DisplayDescriptor> {
        let topo = host.current_monitor_topology();
        if self.prefs.monitor_policy == 1 {
            if !self.is_headless
                && let Some((cx, cy)) = get_cursor_pos_px()
                && let Some(&desc) = topo.monitor_at_point(cx, cy)
            {
                return Some(desc);
            }
            if self.active_monitor_hmon != 0
                && let Some(desc) = topo
                    .monitors()
                    .iter()
                    .copied()
                    .find(|m| m.hmonitor == self.active_monitor_hmon)
            {
                return Some(desc);
            }
        }
        topo.primary()
            .copied()
            .or_else(|| topo.monitors().first().copied())
    }

    /// Computes `(window_rect_px, menubar_safe_width_dip, actually_flush)` for the main canvas on
    /// the resolved target monitor: uses `fixed_canvas_size_dip()` across all normal transitions
    /// and shrinks to `compact_parked_canvas_size_dip()` only when `compact_idle.shrunk` is active
    /// in `IslandPhase::Compact`.
    pub(crate) fn compute_main_rect_px(
        &mut self,
        host: &dyn IslandHostBridge,
        phase: IslandPhase,
    ) -> (RectPx, Option<f32>, bool) {
        let mon = self.resolve_target_monitor(host);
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
        let menubar_h_px = host.current_overlay_layout().menubar_height_px;
        let safe_gap_px = if edge == IslandDockEdge::TopMenubarFusion {
            compute_menubar_safe_center_gap_px(hmon, is_primary, mon_bounds, dpi_scale)
        } else {
            None
        };
        let safe_width_dip = compute_symmetric_safe_width_px(mon_bounds, safe_gap_px)
            .map(|w_px| (w_px.max(0) as f32) / dpi_scale);

        let (dock_edge, dock_rect_px) = match host.dock_geometry_on_monitor(hmon) {
            Some((de, dr)) => (Some(dock_edge_to_island_edge(de)), Some(dr)),
            None => (None, None),
        };

        let want_flush = self.prefs.shape_style == 1;
        let mut probe_state = NanoIslandState::new(prefs_to_ui_config(&self.prefs));
        probe_state.set_v2_config(prefs_to_v2_config(&self.prefs));
        probe_state.config.scale_percent = self.effective_scale_percent();
        probe_state.menubar_safe_width_dip = safe_width_dip;
        probe_state.actually_flush = want_flush;
        probe_state.phase = phase;
        probe_state.sync_compact_width_target(true);
        if let Some(live_w) = self.compact_idle.last_compact_width_dip {
            probe_state.compact_width_spring.snap(live_w);
        }
        probe_state.compact_idle_shrunk =
            self.compact_idle.shrunk && phase == IslandPhase::Compact;

        let canvas_size_px = |st: &NanoIslandState| -> (i32, i32) {
            let (canvas_w_dip, canvas_h_dip) = st.effective_canvas_size_dip();
            let mut surf_w_px = ((canvas_w_dip * dpi_scale).ceil().max(1.0) as i32)
                .min(mon_bounds.width().max(1));
            let surf_h_px = ((canvas_h_dip * dpi_scale).ceil().max(1.0) as i32)
                .min(mon_bounds.height().max(1));
            // Match physical-pixel parity with `mon_bounds.width()` in Center alignment so parked
            // compact canvases and full fixed canvases share the exact same screen X center
            // (`0.0 px` drift at 125%/150%/175% DPI on shrink/unshrink).
            if align == IslandHorizontalAlign::Center
                && !matches!(
                    edge,
                    IslandDockEdge::LeftVertical | IslandDockEdge::RightVertical
                )
                && (mon_bounds.width() - surf_w_px) & 1 != 0
                && surf_w_px < mon_bounds.width()
            {
                surf_w_px += 1;
            }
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
}
