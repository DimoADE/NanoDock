use std::sync::{Arc, Mutex, OnceLock, RwLock};

use rune::WindowHandle;
use shell_compositor::{
    BackdropRegion, BackdropStyle, HostBackdropController, InteractiveHitRegions,
    MenuSurfaceSubclass, PendingDpiSlot, ensure_menubar_overlay_topmost_interactive,
    get_hwnd_dpi_scale, set_menubar_fullscreen_hidden,
};
use shell_ui::MenuBarBackdropMode;
use shell_win32::MonitorMetrics;

use crate::layout::{
    MAX_GPU_SURFACE_DIM_PX, ShellWindowLayout, compute_shell_layout,
    menubar_interactive_client_rect_px,
};
use crate::popovers::PopoverMonitorContext;
use crate::state::ShellRuntime;

use super::hit_test::sync_menubar_title_capture_regions_for_monitor;

/// Global slot cleared on exit so `App::on_window_geometry` (plain `fn` pointer) can forward
/// MenuBar resize/DPI events to `MenuBarCompositorState`.
pub(crate) static MENUBAR_COMPOSITOR_SLOT: OnceLock<Mutex<Option<Arc<Mutex<MenuBarCompositorState>>>>> =
    OnceLock::new();

/// Scales the MenuBar's DirectComposition `HostBackdrop` Gaussian blur sigma by `blur_percent`
/// (`0..=100`), matching `BackdropStyle::dock_and_menubar().blur_sigma` at `100%`.
#[inline]
pub(super) fn menubar_backdrop_blur_sigma(blur_percent: u32) -> f32 {
    BackdropStyle::dock_and_menubar().blur_sigma * (blur_percent.min(100) as f32 / 100.0)
}

/// Live Win32 compositor attachment for one `MenuBar` window (primary or secondary monitor,
/// fixed `28 DIP` height).
pub(crate) struct MenuBarCompositorState {
    pub(crate) monitor_id: isize,
    pub(crate) is_primary: bool,
    pub(crate) layout_slot: Arc<RwLock<ShellWindowLayout>>,
    pub(crate) pending_reconfigure: Arc<Mutex<Option<ShellWindowLayout>>>,
    pub(crate) window_handle: Option<WindowHandle>,
    pub(crate) hwnd: isize,
    pub(crate) dpi_scale: f32,
    pub(crate) size_dip: (f32, f32),
    pub(crate) backdrop_mode: MenuBarBackdropMode,
    pub(crate) reduce_transparency: bool,
    pub(crate) tray_background: u32,
    pub(crate) blur_percent: u32,
    pub(crate) fullscreen_hidden: bool,
    pub(crate) backdrop_visible_applied: bool,
    pub(crate) slide_progress: f32,
    pub(crate) slide_progress_applied: f32,
    pub(crate) capture_regions: InteractiveHitRegions,
    pub(crate) surface_subclass: Option<MenuSurfaceSubclass>,
    pub(crate) pending_dpi_slot: Option<Arc<PendingDpiSlot>>,
    pub(crate) backdrop: Option<HostBackdropController>,
}

impl MenuBarCompositorState {
    pub(crate) fn new() -> Self {
        Self::new_for_monitor(0, true, compute_shell_layout((0, 0), (1920, 1080), 1.0))
    }

    pub(crate) fn new_for_monitor(monitor_id: isize, is_primary: bool, layout: ShellWindowLayout) -> Self {
        Self {
            monitor_id,
            is_primary,
            layout_slot: Arc::new(RwLock::new(layout)),
            pending_reconfigure: Arc::new(Mutex::new(None)),
            window_handle: None,
            hwnd: 0,
            dpi_scale: layout.scale.max(0.5) as f32,
            size_dip: layout.menubar_size_dip,
            backdrop_mode: MenuBarBackdropMode::TahoeTransparent,
            reduce_transparency: false,
            tray_background: 2,
            blur_percent: 100,
            fullscreen_hidden: false,
            backdrop_visible_applied: false,
            slide_progress: 1.0,
            slide_progress_applied: 1.0,
            capture_regions: InteractiveHitRegions::new(),
            surface_subclass: None,
            pending_dpi_slot: None,
            backdrop: None,
        }
    }

    pub(crate) fn with_initial_appearance(
        mut self,
        backdrop_mode: MenuBarBackdropMode,
        reduce_transparency: bool,
    ) -> Self {
        self.backdrop_mode = backdrop_mode;
        self.reduce_transparency = reduce_transparency;
        self
    }

    pub(crate) fn with_initial_tray_backdrop(
        mut self,
        tray_background: u32,
        blur_percent: u32,
    ) -> Self {
        self.tray_background = tray_background;
        self.blur_percent = blur_percent.min(100);
        self
    }

    pub(crate) fn desired_backdrop_region(&self) -> Option<(BackdropRegion, f32)> {
        if self.fullscreen_hidden
            || self.reduce_transparency
            || self.backdrop_mode == MenuBarBackdropMode::TahoeTransparent
            || self.tray_background == 1
            || self.blur_percent == 0
        {
            return None;
        }
        if self.size_dip.0 > 0.0 && self.size_dip.1 > 0.0 {
            let p = self.slide_progress.clamp(0.0, 1.0);
            if p <= 0.01 {
                return None;
            }
            Some((
                BackdropRegion::new(0.0, 0.0, self.size_dip.0, self.size_dip.1 * p, 0.0),
                self.dpi_scale.max(0.5),
            ))
        } else {
            None
        }
    }

    pub(crate) fn reconcile_backdrop_visibility(&mut self, force_update: bool) {
        let desired = self.desired_backdrop_region();
        let opacity = (self.slide_progress.clamp(0.0, 1.0) * 1.35).min(1.0);
        if let Some(backdrop) = self.backdrop.as_mut() {
            match desired {
                Some((region, scale)) => {
                    if force_update || !self.backdrop_visible_applied {
                        let _ = backdrop.set_opacity(opacity);
                        match backdrop.update_region(region, scale) {
                            Ok(()) => {
                                self.backdrop_visible_applied = true;
                                self.slide_progress_applied = self.slide_progress;
                            }
                            Err(err) => eprintln!(
                                "[shell-app] MenuBar HostBackdrop update_region failed: {err}"
                            ),
                        }
                    }
                }
                None => {
                    if force_update || self.backdrop_visible_applied {
                        let _ = backdrop.hide();
                        self.backdrop_visible_applied = false;
                        self.slide_progress_applied = self.slide_progress;
                    }
                }
            }
        } else {
            self.backdrop_visible_applied = false;
        }
    }

    /// Synchronizes DirectComposition `HostBackdrop` height & opacity with the presented MenuBar
    /// slide-in / slide-out progress (`0.0` hidden -> `1.0` resting) so the frosted glass bar
    /// glides seamlessly in lockstep with Rune's `menubar-root` content.
    pub(crate) fn sync_slide_progress(&mut self, progress: f32) {
        let p = progress.clamp(0.0, 1.0);
        if (self.slide_progress_applied - p).abs() < 0.005
            && (p <= 0.01 || p >= 0.995 || self.backdrop_visible_applied)
        {
            self.slide_progress = p;
            return;
        }
        self.slide_progress = p;
        if self.fullscreen_hidden {
            return;
        }
        self.reconcile_backdrop_visibility(true);
    }

    pub(crate) fn current_monitor_context(&self, runtime: &ShellRuntime) -> PopoverMonitorContext {
        let lay = *self.layout_slot.read().unwrap_or_else(|e| e.into_inner());
        let metrics = MonitorMetrics::from_raw(
            lay.monitor_origin.0,
            lay.monitor_origin.1,
            lay.monitor_origin.0 + lay.monitor_size_px.0 as i32,
            lay.monitor_origin.1 + lay.monitor_size_px.1 as i32,
            (lay.scale * 96.0).round().max(48.0) as u32,
        );
        let eff_id = if self.is_primary {
            let pid = runtime.primary_monitor_id();
            if pid != 0 { pid } else { self.monitor_id }
        } else {
            self.monitor_id
        };
        PopoverMonitorContext::for_menubar(eff_id, metrics, lay, self.hwnd)
    }

    /// Synchronizes the DirectComposition `HostBackdrop` visual strictly after Rune presents a
    /// frame with `(mode, reduce_transparency)`, preserving previously synced `tray_background`
    /// and `blur_percent`.
    #[allow(dead_code)]
    pub(crate) fn sync_presented_backdrop_mode(
        &mut self,
        mode: MenuBarBackdropMode,
        reduce_transparency: bool,
    ) {
        self.sync_presented_backdrop_appearance(
            mode,
            reduce_transparency,
            self.tray_background,
            self.blur_percent,
        );
    }

    /// Synchronizes the DirectComposition `HostBackdrop` visual strictly after Rune presents a
    /// frame with `(mode, reduce_transparency, tray_background, blur_percent)`, preventing
    /// dual-slot DWM desynchronization, hiding blur when `tray_background == 1` (transparent) or
    /// `blur_percent == 0`, and skipping Win32/DComp calls when nothing changed.
    pub(crate) fn sync_presented_backdrop_appearance(
        &mut self,
        mode: MenuBarBackdropMode,
        reduce_transparency: bool,
        tray_background: u32,
        blur_percent: u32,
    ) {
        let blur_percent = blur_percent.min(100);
        let visibility_inputs_changed = self.backdrop_mode != mode
            || self.reduce_transparency != reduce_transparency
            || self.tray_background != tray_background
            || (self.blur_percent == 0) != (blur_percent == 0);
        let blur_changed = self.blur_percent != blur_percent;
        self.backdrop_mode = mode;
        self.reduce_transparency = reduce_transparency;
        self.tray_background = tray_background;
        self.blur_percent = blur_percent;

        if blur_changed
            && blur_percent > 0
            && let Some(backdrop) = self.backdrop.as_mut()
        {
            let sigma = menubar_backdrop_blur_sigma(blur_percent);
            if let Err(err) = backdrop.set_blur_sigma(sigma) {
                eprintln!("[shell-app] MenuBar HostBackdrop set_blur_sigma failed: {err}");
            }
        }

        if self.fullscreen_hidden {
            return;
        }
        let want_backdrop = !reduce_transparency
            && mode != MenuBarBackdropMode::TahoeTransparent
            && tray_background != 1
            && blur_percent > 0;
        if !visibility_inputs_changed && self.backdrop_visible_applied == want_backdrop {
            return;
        }
        self.reconcile_backdrop_visibility(visibility_inputs_changed);
    }

    pub(crate) fn begin_fullscreen_hide(&mut self) {
        if self.hwnd == 0 {
            self.fullscreen_hidden = true;
            self.backdrop_visible_applied = false;
        }
        // Keep the window & backdrop alive during the slide-up animation; `sync_slide_progress`
        // shrinks and fades the backdrop smoothly until `finish_fullscreen_hide()` hides the HWND.
    }

    pub(crate) fn finish_fullscreen_hide(&mut self) {
        self.fullscreen_hidden = true;
        self.backdrop_visible_applied = false;
        self.slide_progress = 0.0;
        self.slide_progress_applied = 0.0;
        if let Some(ref sub) = self.surface_subclass {
            sub.set_paint_suppressed(true);
        }
        if self.hwnd == 0 {
            return;
        }
        if let Err(err) =
            set_menubar_fullscreen_hidden(self.hwnd, true, self.backdrop.as_mut(), None)
        {
            eprintln!("[shell-app] MenuBar finish_fullscreen_hide failed: {err}");
        }
    }

    pub(crate) fn begin_fullscreen_show(&mut self) {
        self.begin_fullscreen_show_animated(false);
    }

    /// Reveals the MenuBar HWND for slide-in (keeping the frosted `HostBackdrop` at `0` height
    /// until the first animated frame presents when `!reduce_motion`, preventing a static glass
    /// slab pop-in flash).
    pub(crate) fn begin_fullscreen_show_animated(&mut self, reduce_motion: bool) {
        self.fullscreen_hidden = false;
        if reduce_motion {
            self.slide_progress = 1.0;
            self.slide_progress_applied = 1.0;
        } else if self.slide_progress <= 0.01 {
            self.slide_progress = 0.0;
            self.slide_progress_applied = 0.0;
            self.backdrop_visible_applied = false;
        }
        if let Some(ref sub) = self.surface_subclass {
            sub.set_paint_suppressed(false);
        }
        if self.hwnd == 0 {
            return;
        }
        let restore_region = if reduce_motion {
            self.desired_backdrop_region()
        } else {
            None
        };
        match set_menubar_fullscreen_hidden(
            self.hwnd,
            false,
            self.backdrop.as_mut(),
            restore_region,
        ) {
            Ok(()) => {
                self.backdrop_visible_applied = restore_region.is_some() && self.backdrop.is_some();
            }
            Err(err) => {
                eprintln!("[shell-app] MenuBar begin_fullscreen_show failed: {err}");
            }
        }
        if self
            .pending_reconfigure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            let _ = self.post_state_updated();
        }
    }

    pub(crate) fn finish_fullscreen_show(&mut self) {
        self.fullscreen_hidden = false;
        self.slide_progress = 1.0;
        self.apply_geometry(self.size_dip.0, self.size_dip.1, self.dpi_scale);
        if self.hwnd != 0 {
            let _ = ensure_menubar_overlay_topmost_interactive(self.hwnd);
        }
    }

    pub(crate) fn apply_geometry(&mut self, width_dip: f32, height_dip: f32, scale: f32) {
        self.size_dip = (width_dip, height_dip);
        self.dpi_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else if self.hwnd != 0 {
            get_hwnd_dpi_scale(self.hwnd)
        } else {
            1.0
        };
        sync_menubar_title_capture_regions_for_monitor(
            &self.capture_regions,
            self.monitor_id,
            self.is_primary,
            self.dpi_scale,
        );
        // Always lock `MenuSurfaceSubclass` interactive hit rect to pure local client coordinates
        // `(0, 0, client_w, client_h)` — NEVER carrying negative X or positive Y monitor origin!
        if width_dip > 0.0 && height_dip > 0.0 {
            let client_w_px = (width_dip * self.dpi_scale)
                .round()
                .clamp(1.0, MAX_GPU_SURFACE_DIM_PX as f32) as u32;
            let client_h_px = (height_dip * self.dpi_scale)
                .round()
                .clamp(1.0, MAX_GPU_SURFACE_DIM_PX as f32) as u32;
            if let Some(ref sub) = self.surface_subclass {
                sub.set_interactive_client_rect(Some(menubar_interactive_client_rect_px((
                    client_w_px,
                    client_h_px,
                ))));
            }
        }
        if self.fullscreen_hidden {
            return;
        }
        self.reconcile_backdrop_visibility(true);
    }

    /// Enqueues an unlocked atomic MenuBar reposition/DPI resync to execute on the next top-level
    /// `WM_APP_STATE_UPDATED` pump tick (NEVER invokes `SetWindowPos` while locked!).
    pub(crate) fn enqueue_reconfigure_layout(&mut self, layout: ShellWindowLayout) {
        *self.layout_slot.write().unwrap_or_else(|e| e.into_inner()) = layout;
        if self.hwnd == 0 {
            return;
        }
        *self
            .pending_reconfigure
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(layout);
        let _ = self.post_state_updated();
    }

    pub(crate) fn post_state_updated(&self) -> bool {
        self.surface_subclass
            .as_ref()
            .is_some_and(MenuSurfaceSubclass::post_state_updated)
    }

    pub(crate) fn begin_drag_capture(&self) {
        if let Some(sub) = self.surface_subclass.as_ref() {
            let _ = sub.begin_drag_capture();
        }
    }

    pub(crate) fn end_drag_capture(&self) {
        if let Some(sub) = self.surface_subclass.as_ref() {
            sub.end_drag_capture();
        }
    }

    pub(crate) fn detach_hwnd(&mut self, runtime: &ShellRuntime) {
        let old_hwnd = self.hwnd;
        self.pending_dpi_slot = None;
        self.surface_subclass = None;
        self.backdrop = None;
        self.window_handle = None;
        self.hwnd = 0;
        if old_hwnd != 0 {
            runtime.unregister_own_hwnd(old_hwnd);
        }
    }
}
