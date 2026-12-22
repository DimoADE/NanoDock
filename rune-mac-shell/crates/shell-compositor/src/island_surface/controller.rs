//! Win32 + DirectComposition overlay surface controller for NanoIsland.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_NOTOPMOST, HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetWindowDisplayAffinity, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE,
};

use crate::backdrop::{
    BackdropRegion, BackdropStyle, FIGMA_CORNER_SMOOTHING_DEFAULT, HostBackdropController,
};
use crate::hit_test::{
    ClickThroughSubclass, DisplayChangeHook, DockDragCancelHook, DockDragCaptureHandle,
    DockSurfaceEventHook, InteractiveHitRegions, PendingDpiReposition, PendingGeometryChange,
    RectPx, RepositionGuard,
};
use crate::window_style::{
    apply_overlay_styles, ensure_shell_overlay_topmost, get_hwnd_dpi_scale,
    is_shell_overlay_screenshot_yielded, notify_window_geometry_sync_at, record_set_window_pos,
    validate_hwnd, yield_shell_overlay_below_screenshot,
};
use crate::{CompositorError, Result};

/// Configures a NanoIsland overlay window for pure DirectComposition + `HostBackdrop` rendering:
///
/// - Enforces `WS_POPUP` and strips `WS_VISIBLE` so the surface starts hidden (`0 fps`).
/// - Enforces `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` while explicitly stripping
///   `WS_EX_APPWINDOW`, `WS_EX_LAYERED`, and `WS_EX_TRANSPARENT` so DirectComposition
///   `WS_EX_NOREDIRECTIONBITMAP` + `HostBackdrop` never suffers layered-window corruption and
///   [`ClickThroughSubclass`] owns precision `WM_NCHITTEST` routing (`HTCLIENT` vs `HTTRANSPARENT`).
/// - Sets `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND` on Windows 11+.
pub fn configure_island_overlay_window(hwnd: isize) -> Result<()> {
    apply_overlay_styles(hwnd, false, true, false, false, "island_overlay")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct CachedBoundsState {
    rect_px: Option<RectPx>,
    visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct CaptureExclusionCache {
    excluded: bool,
}

impl CaptureExclusionCache {
    pub(super) const fn new() -> Self {
        Self { excluded: false }
    }

    #[inline]
    pub(super) const fn is_excluded(&self) -> bool {
        self.excluded
    }

    /// Invokes `apply(exclude)` only when `exclude` differs from the cached state, committing
    /// the new state strictly after `apply` succeeds. Returns `Ok(true)` if applied, `Ok(false)`
    /// on a cached no-op.
    pub(super) fn apply_if_changed<F>(&mut self, exclude: bool, apply: F) -> Result<bool>
    where
        F: FnOnce(bool) -> Result<()>,
    {
        if self.excluded == exclude {
            return Ok(false);
        }
        apply(exclude)?;
        self.excluded = exclude;
        Ok(true)
    }
}

/// Win32 + DirectComposition surface controller for a NanoIsland overlay HWND (main capsule,
/// detached floating pill, or same-monitor metaball bridge canvas).
pub struct IslandSurfaceController {
    hwnd: isize,
    dpi_scale: f32,
    hit_regions: InteractiveHitRegions,
    click_through: ClickThroughSubclass,
    backdrop: Option<HostBackdropController>,
    backdrop_style: BackdropStyle,
    backdrop_enabled: bool,
    capture_exclusion: CaptureExclusionCache,
    visible: AtomicBool,
    bounds_cache: Mutex<CachedBoundsState>,
}

impl IslandSurfaceController {
    /// Configures non-layered topmost overlay styles, installs [`ClickThroughSubclass`] for
    /// precision `WM_NCHITTEST` air click-through, and attaches [`HostBackdropController`] with
    /// `style`, starting hidden (`0 fps`).
    pub fn attach(hwnd: isize, style: BackdropStyle) -> Result<Self> {
        Self::attach_with_event_hook(hwnd, style, None)
    }

    /// Same as [`Self::attach`], installing an optional [`DockSurfaceEventHook`] for pointer/leave
    /// and state-wakeup events.
    pub fn attach_with_event_hook(
        hwnd: isize,
        style: BackdropStyle,
        on_event: Option<DockSurfaceEventHook>,
    ) -> Result<Self> {
        configure_island_overlay_window(hwnd)?;
        let dpi_scale = get_hwnd_dpi_scale(hwnd).max(0.5);
        let hit_regions = InteractiveHitRegions::new();
        hit_regions.set_click_through_all(true);

        let click_through =
            ClickThroughSubclass::install_with_events(hwnd, hit_regions.clone(), false, on_event)?;
        click_through.set_long_press_enabled(false);
        click_through.set_paint_suppressed(true);

        let backdrop = match HostBackdropController::attach_with_style(hwnd, style) {
            Ok(mut bd) => {
                let _ = bd.atomic_clear_and_hide();
                Some(bd)
            }
            Err(err) => {
                eprintln!(
                    "[shell-compositor] warning: IslandSurface HostBackdropController attach failed: {err}"
                );
                None
            }
        };

        let hwnd_win = validate_hwnd(hwnd)?;
        // SAFETY: `hwnd_win` passed `IsWindow`; ensure initial hidden + validated state (`0 fps`).
        unsafe {
            let _ = ShowWindow(hwnd_win, SW_HIDE);
            let _ = ValidateRect(Some(hwnd_win), None);
        }

        Ok(Self {
            hwnd,
            dpi_scale,
            hit_regions,
            click_through,
            backdrop,
            backdrop_style: style,
            backdrop_enabled: true,
            capture_exclusion: CaptureExclusionCache::new(),
            visible: AtomicBool::new(false),
            bounds_cache: Mutex::new(CachedBoundsState::default()),
        })
    }

    /// Replaces the client-local physical-pixel interactive rectangles (`HTCLIENT`).
    ///
    /// Updates both the lock-free atomic bounding cache and exact region list inside
    /// [`InteractiveHitRegions`]. Passing an empty list (or only empty rectangles) makes the
    /// entire window click-through (`HTTRANSPARENT`).
    pub fn update_hit_regions(&self, rects_px: Vec<RectPx>) {
        let active: Vec<RectPx> = rects_px.into_iter().filter(|r| !r.is_empty()).collect();
        if active.is_empty() {
            self.hit_regions.clear();
            self.hit_regions.set_click_through_all(true);
        } else {
            self.hit_regions.set_regions(&active);
            self.hit_regions.set_click_through_all(false);
        }
    }

    /// Enables or disables unconditional whole-window `WM_NCHITTEST -> HTTRANSPARENT` passthrough.
    #[inline]
    pub fn set_click_through_all(&self, enabled: bool) {
        self.hit_regions.set_click_through_all(enabled);
    }

    /// Synchronizes DirectComposition `HostBackdrop` squircle clips for the active NanoIsland
    /// capsule/detached regions.
    ///
    /// When `enabled == false` (e.g. Obsidian OLED mode or Reduce Transparency), `regions` is
    /// empty, or the surface is hidden, cleanly clears and hides `HostBackdrop` with zero blur
    /// ghosting.
    pub fn sync_backdrop_regions(
        &mut self,
        regions: &[BackdropRegion],
        style: BackdropStyle,
        enabled: bool,
    ) -> Result<()> {
        self.backdrop_enabled = enabled;
        if !enabled || regions.is_empty() || !self.is_visible() {
            if let Some(bd) = self.backdrop.as_mut() {
                bd.atomic_clear_and_hide()?;
            }
            return Ok(());
        }

        let need_reattach = self.backdrop.is_none()
            || (self.backdrop_style.saturation - style.saturation).abs() >= 1e-3
            || self.backdrop_style.use_effect_brush != style.use_effect_brush;
        if need_reattach {
            // Release any existing `DesktopWindowTarget` before re-attaching with a new effect brush.
            self.backdrop = None;
            match HostBackdropController::attach_with_style(self.hwnd, style) {
                Ok(bd) => {
                    self.backdrop = Some(bd);
                    self.backdrop_style = style;
                }
                Err(err) => {
                    eprintln!(
                        "[shell-compositor] warning: IslandSurface HostBackdrop reattach failed: {err}"
                    );
                    return Ok(());
                }
            }
        } else if (self.backdrop_style.blur_sigma - style.blur_sigma).abs() >= 1e-3
            && let Some(bd) = self.backdrop.as_mut()
        {
            let _ = bd.set_blur_sigma(style.blur_sigma);
            self.backdrop_style.blur_sigma = style.blur_sigma;
        }

        if let Some(bd) = self.backdrop.as_mut() {
            bd.update_regions_with_smoothing(regions, self.dpi_scale, FIGMA_CORNER_SMOOTHING_DEFAULT)?;
        }
        Ok(())
    }

    /// Positions and resizes the NanoIsland HWND in physical screen pixels without stealing focus,
    /// respecting [`is_shell_overlay_screenshot_yielded`] and skipping redundant `SetWindowPos`
    /// calls when both `rect_px` and `show` visibility are unchanged.
    pub fn set_bounds_px(&self, rect_px: RectPx, show: bool) -> Result<()> {
        let hwnd_win = validate_hwnd(self.hwnd)?;
        let w = rect_px.width();
        let h = rect_px.height();
        if w <= 0 || h <= 0 {
            return Ok(());
        }

        let (unchanged, size_changed) = {
            let guard = self
                .bounds_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let same = guard.rect_px == Some(rect_px) && guard.visible == show;
            let resized = guard
                .rect_px
                .is_none_or(|prev| prev.width() != w || prev.height() != h);
            (same, resized)
        };
        if unchanged {
            return Ok(());
        }

        if show {
            self.click_through.set_paint_suppressed(false);
        }

        {
            let _reposition_guard = RepositionGuard::enter(self.hwnd);
            record_set_window_pos(self.hwnd);
            let (z_insert, flags) = if show {
                let z = if is_shell_overlay_screenshot_yielded() {
                    HWND_NOTOPMOST
                } else {
                    HWND_TOPMOST
                };
                (Some(z), SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER)
            } else {
                (None, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER)
            };

            // SAFETY: `hwnd_win` passed `IsWindow`; `RepositionGuard` defers synchronous reentrancy.
            unsafe {
                SetWindowPos(hwnd_win, z_insert, rect_px.left, rect_px.top, w, h, flags).map_err(
                    |e| CompositorError::win32("SetWindowPos(island_surface::set_bounds_px)", e.to_string()),
                )?;
            }
        }

        self.visible.store(show, Ordering::Release);
        {
            let mut guard = self
                .bounds_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.rect_px = Some(rect_px);
            guard.visible = show;
        }

        // `RepositionGuard` swallows synchronous `WM_SIZE`/`WM_WINDOWPOSCHANGED`/`WM_DPICHANGED`
        // during `SetWindowPos`. Immediately flush the reconciled geometry to winit/Rune so the
        // wgpu swapchain and layout viewport track compact <-> expanded resizes 1:1.
        let pending_dpi = self.click_through.take_pending_dpi_change();
        let _ = self.click_through.take_pending_geometry_change();
        if size_changed || pending_dpi.is_some() {
            let target_dpi = pending_dpi.map(|d| d.dpi_y.clamp(48, 960));
            let _ = notify_window_geometry_sync_at(
                self.hwnd,
                rect_px.left,
                rect_px.top,
                w,
                h,
                target_dpi,
            );
            let _ = self.click_through.take_pending_geometry_change();
        }
        Ok(())
    }

    /// Atomically clears `HostBackdrop`, disables hit-testing, suppresses `WM_PAINT`, and hides
    /// the NanoIsland HWND (`SW_HIDE`, `0 fps`).
    pub fn hide(&mut self) -> Result<()> {
        let _ = self.click_through.end_pointer_drag_capture();
        self.hit_regions.set_click_through_all(true);
        self.hit_regions.clear();
        self.click_through.set_paint_suppressed(true);
        self.visible.store(false, Ordering::Release);
        {
            let mut guard = self
                .bounds_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.rect_px = None;
            guard.visible = false;
        }
        if let Some(bd) = self.backdrop.as_mut() {
            bd.atomic_clear_and_hide()?;
        }
        let hwnd_win = validate_hwnd(self.hwnd)?;
        // SAFETY: `hwnd_win` passed `IsWindow`.
        unsafe {
            let _ = ShowWindow(hwnd_win, SW_HIDE);
            let _ = ValidateRect(Some(hwnd_win), None);
        }
        Ok(())
    }

    /// Re-asserts topmost Z-order with zero perturbation when already above normal windows,
    /// respecting active screenshot yield and window-drag pauses.
    pub fn ensure_topmost(&self) -> Result<()> {
        ensure_shell_overlay_topmost(self.hwnd)
    }

    /// Temporarily yields Z-order below an active screenshot capture overlay.
    pub fn yield_below_screenshot(&self, target_hwnd: Option<isize>) -> Result<()> {
        yield_shell_overlay_below_screenshot(self.hwnd, target_hwnd)
    }

    /// Toggles `WDA_EXCLUDEFROMCAPTURE` vs `WDA_NONE` via `SetWindowDisplayAffinity` so the
    /// NanoIsland surface can be hidden from screen recordings and screenshots.
    ///
    /// Cached internally to avoid redundant Win32 calls when the desired state is unchanged.
    pub fn set_exclude_from_capture(&mut self, exclude: bool) -> Result<()> {
        let hwnd = self.hwnd;
        let _ = self.capture_exclusion.apply_if_changed(exclude, |target| {
            let hwnd_win = validate_hwnd(hwnd)?;
            let affinity = if target {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            // SAFETY: `hwnd_win` passed `IsWindow` validation and belongs to the current process.
            unsafe { SetWindowDisplayAffinity(hwnd_win, affinity) }.map_err(|e| {
                CompositorError::win32(
                    "SetWindowDisplayAffinity(island_surface::set_exclude_from_capture)",
                    e.to_string(),
                )
            })
        })?;
        Ok(())
    }

    /// Returns `true` if `WDA_EXCLUDEFROMCAPTURE` is currently active on this island surface.
    #[inline]
    pub fn is_excluded_from_capture(&self) -> bool {
        self.capture_exclusion.is_excluded()
    }

    /// Enables or disables Win32 `WM_DROPFILES` (`DragAcceptFiles`) on this island surface.
    ///
    /// When enabled, dropped file/folder batches are decoded cleanly with RAII `DragFinish` and
    /// forwarded through the installed [`DockSurfaceEventHook`] as
    /// [`crate::DockSurfaceEvent::DropFiles`].
    pub fn set_file_drop_enabled(&mut self, enabled: bool) {
        if self.click_through.is_file_drop_enabled() == enabled {
            return;
        }
        let _ = self.click_through.set_file_drop_enabled(enabled);
    }

    /// Returns `true` if `WM_DROPFILES` (`DragAcceptFiles`) is currently enabled on this island
    /// surface.
    #[inline]
    pub fn is_file_drop_enabled(&self) -> bool {
        self.click_through.is_file_drop_enabled()
    }

    /// Updates the cached per-monitor DPI scale factor for backdrop geometry and Win32 pointer
    /// event conversion.
    pub fn set_dpi_scale(&mut self, dpi_scale: f32) {
        if dpi_scale.is_finite() && dpi_scale >= 0.5 {
            self.dpi_scale = dpi_scale;
            self.click_through.set_cached_dpi_scale(dpi_scale);
        }
    }

    /// Installs or clears the pointer/wakeup [`DockSurfaceEventHook`] callback.
    pub fn set_event_hook(&self, on_event: Option<DockSurfaceEventHook>) {
        self.click_through.set_event_hook(on_event);
    }

    /// Installs or clears the [`DisplayChangeHook`] callback (`WM_DISPLAYCHANGE` / `WM_DPICHANGED`).
    pub fn set_display_change_hook(&self, on_display_change: Option<DisplayChangeHook>) {
        self.click_through.set_display_change_hook(on_display_change);
    }

    /// Installs or clears the [`DockDragCancelHook`] invoked when an active pointer-drag mouse
    /// capture is unexpectedly cancelled (`WM_CAPTURECHANGED`, `WM_CANCELMODE`, or teardown).
    pub fn set_drag_cancel_hook(&self, on_cancel: Option<DockDragCancelHook>) {
        self.click_through.set_drag_cancel_hook(on_cancel);
    }

    /// Acquires Win32 mouse capture (`SetCapture`) for this island HWND during an active pointer
    /// drag so fast drags outside the capsule stay tracked and recover cleanly on
    /// `WM_CAPTURECHANGED` / `WM_CANCELMODE`.
    #[inline]
    pub fn begin_pointer_drag_capture(&self) -> Result<()> {
        self.click_through.begin_pointer_drag_capture()
    }

    /// Unconditionally releases Win32 mouse capture (`ReleaseCapture`) if held by this island HWND.
    ///
    /// Returns `true` if pointer-drag capture was active prior to this call.
    #[inline]
    pub fn end_pointer_drag_capture(&self) -> bool {
        self.click_through.end_pointer_drag_capture()
    }

    /// Enables or disables Win32 pointer-drag mouse capture on this island HWND.
    #[inline]
    pub fn set_pointer_drag_capture(&self, active: bool) -> Result<()> {
        self.click_through.set_pointer_drag_capture(active)
    }

    /// Returns `true` while pointer-drag mouse capture is active on this island HWND.
    #[inline]
    pub fn is_pointer_drag_capturing(&self) -> bool {
        self.click_through.is_pointer_drag_capturing()
    }

    /// Returns a cloneable, lock-free [`DockDragCaptureHandle`] for engaging, releasing, or
    /// querying pointer-drag capture without locking the outer controller mutex.
    #[inline]
    pub fn drag_capture_handle(&self) -> DockDragCaptureHandle {
        self.click_through.drag_capture_handle()
    }

    /// Coalesces and posts [`crate::WM_APP_STATE_UPDATED`] to wake the island UI loop on demand.
    #[inline]
    pub fn post_state_updated(&self) -> bool {
        self.click_through.post_state_updated()
    }

    /// Starts or stops the repeating `8 ms` high-resolution animation timer on the island HWND.
    #[inline]
    pub fn set_anim_timer_active(&self, active: bool) {
        self.click_through.set_anim_timer_active(active);
    }

    /// Atomically takes any deferred `WM_DPICHANGED` payload captured while repositioning.
    #[inline]
    pub fn take_pending_dpi_change(&self) -> Option<PendingDpiReposition> {
        self.click_through.take_pending_dpi_change()
    }

    /// Atomically takes any deferred `WM_WINDOWPOSCHANGED` / `WM_SIZE` / `WM_MOVE` update.
    #[inline]
    pub fn take_pending_geometry_change(&self) -> Option<PendingGeometryChange> {
        self.click_through.take_pending_geometry_change()
    }

    /// Returns the raw `HWND` value as `isize`.
    #[inline]
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Returns the cached DPI scale factor for this island surface.
    #[inline]
    pub fn dpi_scale(&self) -> f32 {
        self.dpi_scale
    }

    /// Returns `true` if the surface is currently visible.
    #[inline]
    pub fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    /// Returns `true` when `WM_PAINT` is suppressed (`0 fps` hidden state).
    #[inline]
    pub fn is_paint_suppressed(&self) -> bool {
        self.click_through.is_paint_suppressed()
    }

    /// Returns `true` if `HostBackdrop` rendering is currently enabled (false for Obsidian/Reduce Transparency).
    #[inline]
    pub fn is_backdrop_enabled(&self) -> bool {
        self.backdrop_enabled
    }

    /// Returns the shared [`InteractiveHitRegions`] bound to this island surface.
    #[inline]
    pub fn hit_regions(&self) -> &InteractiveHitRegions {
        &self.hit_regions
    }

    /// Returns a read-only reference to the attached [`HostBackdropController`], if available.
    #[inline]
    pub fn backdrop(&self) -> Option<&HostBackdropController> {
        self.backdrop.as_ref()
    }
}
