use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use rune::WindowHandle;
use shell_compositor::{
    ClickThroughSubclass, HostBackdropController, InteractiveHitRegions, PendingDpiSlot, RectPx,
    ensure_shell_overlay_topmost, set_shell_overlay_fullscreen_hidden,
    sync_window_click_through_ex_style,
};
use shell_ui::{DOCK_AUTO_HIDE_OFFSET_Y_DIP, DOCK_WINDOW_HEIGHT_DIP, DockBoundsDip};
use shell_win32::OleDropTargetGuard;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};

use crate::layout::ShellWindowLayout;
use crate::os_services::live_window_capture::dock::worker::BackdropCapture;
use crate::state::{DOCK_FISHEYE_HEADROOM_DIP, ShellRuntime};

use super::optical_bridge::{
    OpticalBridgeHandle, compute_dock_lens_cache_footprint_px,
    should_hide_dock_host_backdrop_for_optical_lens,
};
use super::vsync_bridge::{
    DOCK_VSYNC_HANDLES, DOCK_VSYNC_HIDDEN, DOCK_VSYNC_POPOVER_OPEN,
    compute_effective_dock_hit_rect_px, dock_backdrop_region, keep_open_popover_above_dock,
    reset_dock_vsync_hit_cache,
};

/// Extra vertical hit-test headroom (in DIPs) above the resting Dock squircle pill so
/// hovering the upper portion of 1.48x magnified icons never drops into `HTTRANSPARENT`.
pub(super) const DOCK_HIT_HEADROOM_DIP: f32 = DOCK_FISHEYE_HEADROOM_DIP;

/// Live Win32 compositor attachment for the Dock window (retained for the lifetime of the app).
pub(crate) struct DockCompositorState {
    pub(crate) capture: Option<BackdropCapture>,
    allow_screenshots: bool,
    pub(super) blur_percent: u32,
    // Declare OLE drop guard before `window_handle` so `RevokeDragDrop` runs while the HWND is live.
    pub(crate) ole_drop_guard: Option<OleDropTargetGuard>,
    pub(crate) window_handle: Option<WindowHandle>,
    pub(crate) hwnd: isize,
    pub(crate) dpi_scale: f32,
    pub(crate) window_pos_px: (i32, i32),
    pub(crate) window_size_px: (i32, i32),
    pub(crate) auto_hidden: bool,
    pub(crate) fullscreen_hidden: bool,
    pub(crate) reduce_transparency: bool,
    pub(crate) hit_regions: InteractiveHitRegions,
    pub(crate) runtime: Option<Weak<ShellRuntime>>,
    pub(crate) subclass: Option<ClickThroughSubclass>,
    pub(crate) pending_dpi_slot: Option<Arc<PendingDpiSlot>>,
    pub(crate) backdrop: Option<HostBackdropController>,
    pub(crate) optical_bridge: Option<OpticalBridgeHandle>,
    pub(crate) dock_frosted: bool,
    pub(crate) host_backdrop_attach_failed: bool,
    pub(crate) latest_bounds: Option<DockBoundsDip>,
    pub(crate) latest_hit_rect: Option<DockBoundsDip>,
    pub(crate) last_hit_rect_px: Option<RectPx>,
    pub(crate) latest_lens_rect_px: Option<[i32; 4]>,
    pub(crate) migration_cloaked: bool,
    pub(crate) migration_ready_to_uncloak: bool,
    pub(crate) migration_expect_hidden: bool,
    pub(crate) migration_cloaked_at: Option<Instant>,
    pub(crate) last_presented_hide_progress: f32,
}

const DOCK_MIGRATION_CLOAK_SAFETY_MS: u64 = 180;

fn set_dock_window_dwm_cloaked(hwnd: isize, cloaked: bool) {
    if hwnd == 0 {
        return;
    }
    let val: u32 = u32::from(cloaked);
    unsafe {
        let _ = DwmSetWindowAttribute(
            HWND(hwnd as *mut c_void),
            DWMWA_CLOAK,
            (&val as *const u32).cast(),
            size_of::<u32>() as u32,
        );
    }
}

impl DockCompositorState {
    pub(crate) fn new() -> Self {
        Self {
            capture: None,
            allow_screenshots: true,
            blur_percent: shell_ui::dock::DEFAULT_DOCK_BLUR_PERCENT,
            ole_drop_guard: None,
            window_handle: None,
            hwnd: 0,
            dpi_scale: 1.0,
            window_pos_px: (0, 0),
            window_size_px: (1920, DOCK_WINDOW_HEIGHT_DIP as i32),
            auto_hidden: false,
            fullscreen_hidden: false,
            reduce_transparency: false,
            hit_regions: InteractiveHitRegions::new(),
            runtime: None,
            subclass: None,
            pending_dpi_slot: None,
            backdrop: None,
            optical_bridge: None,
            dock_frosted: false,
            host_backdrop_attach_failed: !shell_compositor::is_host_backdrop_supported(),
            latest_bounds: None,
            latest_hit_rect: None,
            last_hit_rect_px: None,
            latest_lens_rect_px: None,
            migration_cloaked: false,
            migration_ready_to_uncloak: false,
            migration_expect_hidden: false,
            migration_cloaked_at: None,
            last_presented_hide_progress: 0.0,
        }
    }

    /// Arms or clears whether the upcoming/active cross-monitor migration expects the Dock to
    /// present a hidden frame on the destination monitor before `DWMWA_CLOAK` may be lifted.
    pub(crate) fn set_migration_expect_hidden(&mut self, expect_hidden: bool) {
        self.migration_expect_hidden = expect_hidden;
    }

    /// Cloaks the Dock HWND via `DWMWA_CLOAK = 1` and hides `HostBackdrop` before a cross-monitor
    /// reposition so the old swapchain, `WM_DPICHANGED` rescale bounce, and dual surface
    /// reconfigurations never flash on screen while keeping `IsWindowVisible == true` for Rune.
    pub(crate) fn begin_migration_cloak(&mut self) {
        let expect_hidden = self.migration_expect_hidden || self.auto_hidden;
        self.begin_migration_cloak_expecting_hidden(expect_hidden);
    }

    /// Cloaks the Dock HWND via `DWMWA_CLOAK = 1` for a cross-monitor reposition while explicitly
    /// recording whether the destination monitor must present a hidden frame before uncloaking.
    pub(crate) fn begin_migration_cloak_expecting_hidden(&mut self, expect_hidden: bool) {
        self.migration_expect_hidden = expect_hidden;
        self.last_presented_hide_progress = 0.0;
        if let Some(backdrop) = self.backdrop.as_mut() {
            let _ = backdrop.hide();
        }
        self.latest_lens_rect_px = None;
        self.sync_capture();
        if self.hwnd != 0 {
            if !self.migration_cloaked {
                set_dock_window_dwm_cloaked(self.hwnd, true);
            }
            self.migration_cloaked = true;
            self.migration_ready_to_uncloak = false;
            self.migration_cloaked_at = Some(Instant::now());
        }
    }

    /// Marks Phase 2 DPI & `wgpu::Surface` sync complete so the next `on_frame_drawn` lifts
    /// `DWMWA_CLOAK` atomically once the target monitor's first crisp frame is presented.
    pub(crate) fn mark_migration_sync_ready(&mut self) {
        if self.migration_cloaked {
            self.migration_ready_to_uncloak = true;
        }
    }

    /// Lifts `DWMWA_CLOAK` once Phase 2 has completed and a matching frame has presented (or when
    /// forced by teardown / fullscreen-hide / safety timeout).
    pub(crate) fn finish_migration_uncloak_if_ready(&mut self, force: bool) {
        if self.migration_cloaked && (self.migration_ready_to_uncloak || force) {
            self.migration_cloaked = false;
            self.migration_ready_to_uncloak = false;
            self.migration_expect_hidden = false;
            self.migration_cloaked_at = None;
            set_dock_window_dwm_cloaked(self.hwnd, false);
            if force && !self.fullscreen_hidden && !self.auto_hidden {
                if let Some(bounds) = self.latest_bounds {
                    self.apply_bounds(bounds);
                }
                self.sync_capture();
            }
        }
    }

    fn is_presented_frame_hidden(&self, raw_bounds: DockBoundsDip, axis_depth_dip: f32) -> bool {
        self.auto_hidden
            && (raw_bounds.y >= axis_depth_dip - 1.0 || self.last_presented_hide_progress >= 0.99)
    }

    fn should_hold_migration_cloak(&self, raw_bounds: DockBoundsDip, axis_depth_dip: f32) -> bool {
        if !self.migration_cloaked {
            return false;
        }
        !self.migration_ready_to_uncloak
            || (self.migration_expect_hidden
                && !self.is_presented_frame_hidden(raw_bounds, axis_depth_dip))
    }

    /// Safety deadline guaranteeing the Dock can never remain cloaked if a redraw is suppressed.
    pub(crate) fn release_expired_migration_cloak(&mut self) {
        if self.migration_cloaked
            && self
                .migration_cloaked_at
                .is_some_and(|at| at.elapsed() >= Duration::from_millis(DOCK_MIGRATION_CLOAK_SAFETY_MS))
        {
            self.finish_migration_uncloak_if_ready(true);
        }
    }

    pub(crate) fn bind_runtime(&mut self, runtime: &Arc<ShellRuntime>) {
        self.hit_regions = runtime.dock_hit_regions.clone();
        self.runtime = Some(Arc::downgrade(runtime));
    }

    pub(crate) fn sync_vsync_hidden_flag(&self) {
        DOCK_VSYNC_HIDDEN.store(
            self.auto_hidden || self.fullscreen_hidden,
            Ordering::Release,
        );
    }

    pub(crate) fn set_allow_screenshots(&mut self, allow: bool) {
        if self.allow_screenshots != allow {
            self.allow_screenshots = allow;
            self.sync_capture();
        }
    }

    pub(crate) fn set_blur_percent(&mut self, percent: u32) {
        let percent = percent.min(100);
        if self.blur_percent == percent {
            return;
        }
        let active_changed = (self.blur_percent == 0) != (percent == 0);
        self.blur_percent = percent;
        if active_changed {
            self.sync_capture();
        }
        if percent > 0
            && let Some(backdrop) = &mut self.backdrop
            && let Err(error) = backdrop.set_blur_sigma(shell_ui::dock::dock_frost_radius(percent) * 0.5)
        {
            eprintln!("[Dock] cannot change backdrop blur: {error}");
        }
    }

    pub(crate) fn sync_capture(&mut self) {
        if let Some(capture) = &mut self.capture {
            capture.sync_with_lens(
                self.hwnd,
                self.window_pos_px,
                self.window_size_px,
                self.latest_lens_rect_px,
                !self.fullscreen_hidden
                    && !self.auto_hidden
                    && !self.reduce_transparency
                    && !self.migration_cloaked
                    && self.blur_percent > 0,
                self.allow_screenshots,
            );
        }
    }

    pub(crate) fn sync_presented_hide_progress(&mut self, hide_progress: f32) {
        self.last_presented_hide_progress = if hide_progress.is_finite() {
            hide_progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let Some(rt) = self.runtime.as_ref().and_then(Weak::upgrade) {
            let prev = rt.dock_hide_progress();
            rt.set_dock_hide_progress(hide_progress);
            if prev < shell_ui::HOME_INDICATOR_DOCK_RETRACT_EMERGE_PROGRESS
                && hide_progress >= shell_ui::HOME_INDICATOR_DOCK_RETRACT_EMERGE_PROGRESS
            {
                rt.notify_autohide_poller();
            }
        }
    }

    pub(crate) fn set_auto_hidden(&mut self, hidden: bool) {
        self.auto_hidden = hidden;
        if self.migration_cloaked {
            self.migration_expect_hidden = hidden;
        }
        self.sync_vsync_hidden_flag();
        self.last_hit_rect_px = None;
        reset_dock_vsync_hit_cache();
        self.hit_regions.set_click_through_all(hidden);
        if hidden {
            if let Some(sub) = self.subclass.as_ref()
                && sub.is_pointer_drag_capturing()
            {
                let _ = sub.end_pointer_drag_capture();
            }
            // Hidden Dock MUST return HTTRANSPARENT unconditionally across the ENTIRE Dock HWND
            // (including the bottom edge) so bottom scrollbars/status bars remain 100% clickable.
            self.hit_regions.clear();
            if self.hwnd != 0 {
                let _ = sync_window_click_through_ex_style(self.hwnd, true);
            }
        } else if self.hwnd != 0
            && !self.fullscreen_hidden
            && !self
                .runtime
                .as_ref()
                .and_then(Weak::upgrade)
                .is_some_and(|rt| rt.is_screenshot_yield_active())
        {
            // Re-assert HWND_TOPMOST without moving, resizing, or activating (`SWP_NOMOVE |
            // SWP_NOSIZE`) so Bottom-Edge Peek rises above maximized windows with 0 surface resize.
            let _ = ensure_shell_overlay_topmost(self.hwnd);
            if let Some(rt) = self.runtime.as_ref().and_then(Weak::upgrade) {
                keep_open_popover_above_dock(&rt);
            }
        }
        if let Some(bounds) = self.latest_bounds
            && !self.migration_cloaked
        {
            self.apply_bounds(bounds);
        }
    }

    #[inline]
    pub(crate) fn is_fullscreen_hidden(&self) -> bool {
        self.fullscreen_hidden
    }

    pub(crate) fn set_fullscreen_hidden(
        &mut self,
        hidden: bool,
        currently_auto_hidden: bool,
        resting_bounds: DockBoundsDip,
    ) {
        self.fullscreen_hidden = hidden;
        if hidden {
            self.sync_capture();
        }
        self.last_hit_rect_px = None;
        reset_dock_vsync_hit_cache();
        if self.hwnd == 0 {
            self.sync_vsync_hidden_flag();
            return;
        }
        if hidden {
            self.finish_migration_uncloak_if_ready(true);
            self.sync_vsync_hidden_flag();
            if let Some(sub) = self.subclass.as_ref() {
                sub.set_paint_suppressed(true);
                if sub.is_pointer_drag_capturing() {
                    let _ = sub.end_pointer_drag_capture();
                }
            }
            self.hit_regions.set_click_through_all(true);
            self.hit_regions.clear();
            if let Err(err) =
                set_shell_overlay_fullscreen_hidden(self.hwnd, true, self.backdrop.as_mut(), None)
            {
                eprintln!("[shell-app] Dock set_shell_overlay_fullscreen_hidden(true) failed: {err}");
            }
        } else {
            self.auto_hidden = currently_auto_hidden;
            self.sync_vsync_hidden_flag();
            if let Some(sub) = self.subclass.as_ref() {
                sub.set_paint_suppressed(false);
            }
            if let Err(err) =
                set_shell_overlay_fullscreen_hidden(self.hwnd, false, self.backdrop.as_mut(), None)
            {
                eprintln!(
                    "[shell-app] Dock set_shell_overlay_fullscreen_hidden(false) failed: {err}"
                );
            }
            if currently_auto_hidden {
                let settled = DockBoundsDip {
                    y: resting_bounds.y + DOCK_AUTO_HIDE_OFFSET_Y_DIP,
                    ..resting_bounds
                };
                self.latest_bounds = Some(settled);
                self.hit_regions.set_click_through_all(true);
                self.hit_regions.clear();
                let _ = sync_window_click_through_ex_style(self.hwnd, true);
                if let Some(backdrop) = self.backdrop.as_mut() {
                    let _ = backdrop.hide();
                }
            } else {
                self.hit_regions.set_click_through_all(false);
                if !self.migration_cloaked {
                    let bounds = self.latest_bounds.unwrap_or(resting_bounds);
                    self.apply_bounds(bounds);
                }
            }
        }
    }

    #[inline]
    pub(crate) fn is_host_backdrop_unavailable(&self) -> bool {
        !shell_compositor::is_host_backdrop_supported() || self.host_backdrop_attach_failed
    }

    #[inline]
    pub(crate) fn is_low_cost_igpu(&self) -> bool {
        self.optical_bridge
            .as_ref()
            .is_some_and(OpticalBridgeHandle::is_low_cost_igpu)
    }

    #[inline]
    pub(crate) fn is_optical_desktop_lens_live(&self) -> bool {
        let has_live = self
            .optical_bridge
            .as_ref()
            .is_some_and(OpticalBridgeHandle::has_live_lens_frame);
        should_hide_dock_host_backdrop_for_optical_lens(
            self.reduce_transparency,
            self.dock_frosted,
            self.blur_percent,
            has_live,
        )
    }

    /// Synchronizes Dock frosted mode, `HostBackdropController::set_animating`, and the fixed
    /// physical-pixel blur-pyramid cache envelope so hover magnification avoids re-blurring.
    pub(crate) fn sync_presented_optical_state(
        &mut self,
        frosted: bool,
        resting_bounds: DockBoundsDip,
        animated_bounds: DockBoundsDip,
        max_scale: f32,
        is_animating: bool,
    ) {
        self.dock_frosted = frosted;
        if let Some(backdrop) = self.backdrop.as_mut() {
            backdrop.set_animating(is_animating);
        }
        if let Some(ref bridge) = self.optical_bridge {
            let scale = self.dpi_scale.max(0.5);
            let orientation = self
                .runtime
                .as_ref()
                .and_then(Weak::upgrade)
                .map(|rt| rt.current_dock_layout().dock_orientation())
                .unwrap_or_default();
            let win_w_dip = self.window_size_px.0 as f32 / scale;
            let resting_oriented = orientation.bounds(win_w_dip, resting_bounds);
            let animated_oriented = orientation.bounds(win_w_dip, animated_bounds);
            let footprint = compute_dock_lens_cache_footprint_px(
                resting_oriented,
                animated_oriented,
                self.window_size_px,
                scale,
                max_scale,
                orientation,
            );
            bridge.set_lens_cache_footprint(footprint);
        }
    }

    /// Synchronizes DirectComposition `HostBackdrop` and `InteractiveHitRegions` strictly AFTER
    /// Rune presents the matching DX12 frame (`App::on_frame_drawn`), guaranteeing 1:1 lockstep
    /// dual-slot commits with zero mid-frame tearing and zero per-mousemove Win32 churn.
    pub(crate) fn sync_presented_frame(
        &mut self,
        bounds: DockBoundsDip,
        hit_rect_dip: DockBoundsDip,
        reduce_transparency: bool,
    ) {
        self.reduce_transparency = reduce_transparency;
        self.latest_bounds = Some(bounds);
        self.latest_hit_rect = Some(hit_rect_dip);
        let popover_open = self
            .runtime
            .as_ref()
            .and_then(Weak::upgrade)
            .map(|rt| {
                rt.publish_dock_anim_x_span(bounds.x, bounds.x + bounds.width);
                rt.publish_dock_pill_height_dip(bounds.height);
                rt.is_dock_popover_open()
            })
            .unwrap_or(false);
        DOCK_VSYNC_POPOVER_OPEN.store(popover_open, Ordering::Release);
        let scale = self.dpi_scale.max(0.5);
        let orientation = self.runtime.as_ref().and_then(Weak::upgrade)
            .map(|rt| rt.current_dock_layout().dock_orientation()).unwrap_or_default();
        let raw_bounds = bounds;
        let win_w_dip = self.window_size_px.0 as f32 / scale;
        let win_h_dip = self.window_size_px.1 as f32 / scale;
        let axis_depth_dip = orientation.dimensions((win_w_dip, win_h_dip)).1;
        let bounds = orientation.bounds(win_w_dip, bounds);
        let hit_rect_dip = orientation.bounds(win_w_dip, hit_rect_dip);
        self.latest_lens_rect_px = Some(compute_lens_rect_px(
            self.window_pos_px,
            self.window_size_px,
            bounds,
            scale,
        ));
        self.sync_capture();
        if self.fullscreen_hidden {
            return;
        }
        if self.should_hold_migration_cloak(raw_bounds, axis_depth_dip) {
            if let Some(backdrop) = self.backdrop.as_mut() {
                let _ = backdrop.hide();
            }
            return;
        }
        let hide_backdrop_for_optical_lens = self.is_optical_desktop_lens_live();
        if self.auto_hidden {
            self.hit_regions.set_click_through_all(true);
            self.hit_regions.clear();
            self.last_hit_rect_px = None;
            let rt_reduce_motion = self
                .runtime
                .as_ref()
                .and_then(Weak::upgrade)
                .is_some_and(|rt| rt.effective_reduce_motion());
            if self.blur_percent == 0
                || self.reduce_transparency
                || hide_backdrop_for_optical_lens
                || rt_reduce_motion
                || raw_bounds.y >= axis_depth_dip - 1.0
                || self.last_presented_hide_progress >= 0.99
            {
                if let Some(backdrop) = self.backdrop.as_mut() {
                    let _ = backdrop.hide();
                }
            } else if let Some(backdrop) = self.backdrop.as_mut() {
                if backdrop.bounds_clip_size_px() != Some(self.window_size_px) {
                    let _ = backdrop.set_bounds_clip_px(
                        self.window_size_px.0 as f32,
                        self.window_size_px.1 as f32,
                    );
                }
                if let Some(region) = dock_backdrop_region(bounds, win_h_dip) {
                    let _ = backdrop.update_circular_rounded_region(region, scale);
                } else {
                    let _ = backdrop.hide();
                }
            }
            self.finish_migration_uncloak_if_ready(false);
            return;
        }

        self.hit_regions.set_click_through_all(false);
        let hit_rect =
            compute_effective_dock_hit_rect_px(bounds, hit_rect_dip, popover_open, scale);
        if self.last_hit_rect_px != Some(hit_rect) {
            self.last_hit_rect_px = Some(hit_rect);
            if hit_rect.is_empty() {
                self.hit_regions.clear();
            } else {
                self.hit_regions.set_single_region(hit_rect);
            }
            DOCK_VSYNC_HANDLES.with(|cell| {
                if let Some(h) = cell.borrow_mut().as_mut() {
                    h.last_hit_rect_px = Some(hit_rect);
                }
            });
        }

        if let Some(backdrop) = self.backdrop.as_mut() {
            if backdrop.bounds_clip_size_px() != Some(self.window_size_px) {
                let _ = backdrop.set_bounds_clip_px(
                    self.window_size_px.0 as f32,
                    self.window_size_px.1 as f32,
                );
            }
            if self.blur_percent == 0
                || self.reduce_transparency
                || hide_backdrop_for_optical_lens
            {
                let _ = backdrop.hide();
            } else if let Some(region) = dock_backdrop_region(bounds, win_h_dip) {
                if let Err(err) = backdrop.update_circular_rounded_region(region, scale) {
                    eprintln!(
                        "[shell-app] Dock HostBackdrop update_circular_rounded_region failed: {err}"
                    );
                }
            } else {
                let _ = backdrop.hide();
            }
        }
        if self.migration_cloaked && self.migration_ready_to_uncloak {
            self.finish_migration_uncloak_if_ready(false);
            self.sync_capture();
        }
    }

    /// Lightweight `on_bounds_changed` metadata mirror: publishes live animated X span and pill
    /// height into `ShellRuntime` without forcing a pre-`Present` DirectComposition commit while
    /// active VSync frames synchronize `HostBackdrop` post-`Present` in `sync_presented_frame`.
    pub(crate) fn record_bounds_from_callback(&mut self, bounds: DockBoundsDip) {
        self.latest_bounds = Some(bounds);
        if let Some(rt) = self.runtime.as_ref().and_then(Weak::upgrade) {
            rt.publish_dock_anim_x_span(bounds.x, bounds.x + bounds.width);
            rt.publish_dock_pill_height_dip(bounds.height);
            self.reduce_transparency = rt.effective_reduce_transparency();
            DOCK_VSYNC_POPOVER_OPEN.store(rt.is_dock_popover_open(), Ordering::Release);
        }
        // Only apply immediately during auto-hide retraction teardown or headless mode; visible
        // hover/slide frames commit `HostBackdrop` strictly post-Present inside `on_frame_drawn`.
        // Never uncloak a migration-cloaked HWND from pre-Present `on_bounds_changed` callbacks.
        if !self.migration_cloaked && (self.auto_hidden || self.hwnd == 0) {
            self.apply_bounds(bounds);
        }
    }

    pub(crate) fn apply_bounds(&mut self, bounds: DockBoundsDip) {
        let fallback_hit = self.latest_hit_rect.unwrap_or_else(|| {
            let headroom_dip = self
                .runtime
                .as_ref()
                .and_then(Weak::upgrade)
                .map(|rt| {
                    if rt.is_dock_popover_open() {
                        return 0.0;
                    }
                    let lay = rt.current_dock_layout();
                    let m = lay.dock_scale_metrics();
                    let lift =
                        (m.effective_icon_dip * (lay.dock_layout_config.max_scale - 1.0)).max(0.0);
                    (lift + 6.0).max(DOCK_HIT_HEADROOM_DIP)
                })
                .unwrap_or(DOCK_HIT_HEADROOM_DIP);
            let hit_y = (bounds.y - headroom_dip).max(0.0);
            DockBoundsDip {
                x: bounds.x,
                y: hit_y,
                width: bounds.width,
                height: bounds.height + (bounds.y - hit_y),
                radius: bounds.radius,
            }
        });
        let reduce_transparency = self
            .runtime
            .as_ref()
            .and_then(Weak::upgrade)
            .map_or(self.reduce_transparency, |rt| {
                rt.effective_reduce_transparency()
            });
        self.sync_presented_frame(bounds, fallback_hit, reduce_transparency);
    }

    #[allow(dead_code)]
    pub(crate) fn latest_horizontal_span_dip(&self, fallback: DockBoundsDip) -> (f32, f32) {
        self.latest_bounds
            .map_or((fallback.x, fallback.x + fallback.width), |b| {
                (b.x, b.x + b.width)
            })
    }

    #[allow(dead_code)]
    pub(crate) fn hit_contains_screen_point(&self, screen_x: i32, screen_y: i32) -> bool {
        let client_x = screen_x - self.window_pos_px.0;
        let client_y = screen_y - self.window_pos_px.1;
        self.hit_regions.contains_point(client_x, client_y)
    }

    /// Updates cached Dock compositor geometry metadata prior to a lock-free atomic `SetWindowPos`.
    /// NEVER invokes `SetWindowPos` while `&mut self` (`Mutex<DockCompositorState>`) is locked.
    pub(crate) fn apply_layout_metadata_only(
        &mut self,
        _layout: ShellWindowLayout,
        pos_px: (i32, i32),
        size_px: (i32, i32),
        dpi_scale: f32,
    ) {
        let clamped_scale = dpi_scale.max(0.5);
        let geometry_or_dpi_changed =
            self.window_size_px != size_px || (self.dpi_scale - clamped_scale).abs() > 1e-3;
        self.window_pos_px = pos_px;
        self.window_size_px = size_px;
        self.dpi_scale = clamped_scale;
        self.last_hit_rect_px = None;
        self.latest_hit_rect = None;
        if geometry_or_dpi_changed {
            self.latest_bounds = None;
            self.latest_lens_rect_px = None;
        }
        if let Some(ref sub) = self.subclass {
            sub.set_cached_dpi_scale(self.dpi_scale);
        }
        if let Some(ref mut backdrop) = self.backdrop {
            let _ = backdrop.set_bounds_clip_px(size_px.0 as f32, size_px.1 as f32);
        }
    }

    pub(crate) fn post_state_updated(&self) -> bool {
        self.subclass
            .as_ref()
            .is_some_and(ClickThroughSubclass::post_state_updated)
    }

    pub(crate) fn set_anim_timer_active(&mut self, active: bool) {
        if let Some(ref mut backdrop) = self.backdrop {
            backdrop.set_animating(active);
        }
        if let Some(ref sub) = self.subclass {
            sub.set_anim_timer_active(active);
        }
    }
}

fn compute_lens_rect_px(
    window_pos_px: (i32, i32),
    window_size_px: (i32, i32),
    bounds: DockBoundsDip,
    scale: f32,
) -> [i32; 4] {
    let win_x1 = window_pos_px.0.saturating_add(window_size_px.0.max(0));
    let win_y1 = window_pos_px.1.saturating_add(window_size_px.1.max(0));
    let x0 = window_pos_px.0.saturating_add((bounds.x * scale).floor() as i32);
    let y0 = window_pos_px.1.saturating_add((bounds.y * scale).floor() as i32);
    let x1 = window_pos_px
        .0
        .saturating_add(((bounds.x + bounds.width) * scale).ceil() as i32);
    let y1 = window_pos_px
        .1
        .saturating_add(((bounds.y + bounds.height) * scale).ceil() as i32);
    [
        x0.clamp(window_pos_px.0, win_x1),
        y0.clamp(window_pos_px.1, win_y1),
        x1.clamp(window_pos_px.0, win_x1),
        y1.clamp(window_pos_px.1, win_y1),
    ]
}

#[cfg(test)]
mod migration_cloak_tests {
    use super::*;

    #[test]
    fn migration_cloak_holds_through_old_frame_and_uncloaks_after_phase2_present() {
        let mut dc = DockCompositorState::new();
        dc.hwnd = 0; // headless: no Win32 DWM call
        dc.migration_cloaked = true;
        dc.migration_ready_to_uncloak = false;
        dc.migration_cloaked_at = Some(Instant::now());

        let bounds = DockBoundsDip {
            x: 400.0,
            y: 40.0,
            width: 500.0,
            height: 64.0,
            radius: 18.0,
        };
        // Pre-Phase-2 stale frame must NOT lift the migration cloak.
        dc.sync_presented_frame(bounds, bounds, false);
        assert!(dc.migration_cloaked);
        assert!(!dc.migration_ready_to_uncloak);

        // After Phase 2 finishes geometry/DPI sync, the next presented frame uncloaks atomically.
        dc.mark_migration_sync_ready();
        assert!(dc.migration_ready_to_uncloak);
        dc.sync_presented_frame(bounds, bounds, false);
        assert!(!dc.migration_cloaked);
        assert!(!dc.migration_ready_to_uncloak);
    }

    #[test]
    fn migration_cloak_safety_timeout_recovers_if_redraw_never_arrives() {
        let mut dc = DockCompositorState::new();
        dc.migration_cloaked = true;
        dc.migration_ready_to_uncloak = false;
        dc.migration_expect_hidden = true;
        dc.auto_hidden = true;
        dc.migration_cloaked_at =
            Some(Instant::now() - Duration::from_millis(DOCK_MIGRATION_CLOAK_SAFETY_MS + 20));
        dc.release_expired_migration_cloak();
        assert!(!dc.migration_cloaked);
        assert!(!dc.migration_ready_to_uncloak);
        assert!(!dc.migration_expect_hidden);
        assert!(dc.migration_cloaked_at.is_none());
    }

    #[test]
    fn migration_cloak_expecting_hidden_holds_until_hidden_frame_presents() {
        let mut dc = DockCompositorState::new();
        dc.hwnd = 0; // headless: no Win32 DWM call
        dc.migration_cloaked = true;
        dc.migration_ready_to_uncloak = false;
        dc.migration_expect_hidden = true;
        dc.migration_cloaked_at = Some(Instant::now());
        dc.mark_migration_sync_ready();

        let visible = DockBoundsDip {
            x: 400.0,
            y: 40.0,
            width: 500.0,
            height: 64.0,
            radius: 18.0,
        };
        // Even after Phase 2 sync-ready, a stale visible frame before `auto_hidden` flips must stay cloaked.
        dc.sync_presented_frame(visible, visible, false);
        assert!(dc.migration_cloaked);
        assert!(dc.migration_expect_hidden);

        // Phase 1 flips `auto_hidden = true`, yet a stale visible swapchain frame must still stay cloaked.
        dc.set_auto_hidden(true);
        dc.sync_presented_hide_progress(0.0);
        dc.sync_presented_frame(visible, visible, false);
        assert!(dc.migration_cloaked);
        assert!(dc.migration_expect_hidden);

        // Pre-Present `on_bounds_changed` callback from `snap_auto_hidden(true)` must NOT uncloak early.
        let hidden = DockBoundsDip {
            y: DOCK_WINDOW_HEIGHT_DIP + 36.0,
            ..visible
        };
        let empty_hit = DockBoundsDip {
            x: 400.0,
            y: DOCK_WINDOW_HEIGHT_DIP,
            width: 0.0,
            height: 0.0,
            radius: 18.0,
        };
        dc.record_bounds_from_callback(hidden);
        assert!(dc.migration_cloaked);

        // Once the real hidden frame presents, DWM cloak lifts atomically and all flags reset.
        dc.sync_presented_hide_progress(1.0);
        dc.sync_presented_frame(hidden, empty_hit, false);
        assert!(!dc.migration_cloaked);
        assert!(!dc.migration_ready_to_uncloak);
        assert!(!dc.migration_expect_hidden);
        assert!(dc.migration_cloaked_at.is_none());
    }

    #[test]
    fn migration_cloak_expecting_hidden_waits_for_reduce_motion_fade_complete() {
        let mut dc = DockCompositorState::new();
        dc.hwnd = 0;
        dc.auto_hidden = true;
        dc.migration_cloaked = true;
        dc.migration_expect_hidden = true;
        dc.migration_cloaked_at = Some(Instant::now());
        dc.mark_migration_sync_ready();

        let in_place = DockBoundsDip {
            x: 400.0,
            y: 40.0,
            width: 500.0,
            height: 64.0,
            radius: 18.0,
        };
        dc.sync_presented_hide_progress(0.45);
        dc.sync_presented_frame(in_place, in_place, false);
        assert!(dc.migration_cloaked);

        dc.sync_presented_hide_progress(1.0);
        dc.sync_presented_frame(in_place, in_place, false);
        assert!(!dc.migration_cloaked);
        assert!(!dc.migration_expect_hidden);
    }

    #[test]
    fn optical_desktop_lens_suppresses_double_blur_backdrop_only_in_liquid_glass_mode() {
        let mut dc = DockCompositorState::new();
        let bridge = OpticalBridgeHandle::new();
        dc.optical_bridge = Some(bridge.clone());
        assert!(!dc.is_optical_desktop_lens_live());

        bridge.set_live_lens_frame_for_test(true);
        assert!(dc.is_optical_desktop_lens_live());

        // Switching to Frosted mode or Reduce Transparency immediately restores HostBackdrop path.
        dc.dock_frosted = true;
        assert!(!dc.is_optical_desktop_lens_live());
        dc.dock_frosted = false;
        dc.reduce_transparency = true;
        assert!(!dc.is_optical_desktop_lens_live());
    }
}
