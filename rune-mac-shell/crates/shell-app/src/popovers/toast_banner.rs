//! Floating top-right desktop Toast Notification Banner window controller (Tasks 3.3 & 3.4).
//!
//! Bridges `shell_app::os_services::wpn` (`WpnEvent`, `activate`, `balloon`, `SHQueryUserNotificationState`),
//! `shell_ui::toast_banner` (`ToastBannerState`, `ToastPresentationPolicy`), and
//! `shell_compositor::toast_banner` (`ToastBannerSurfaceController`).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use rune::WindowHandle;
use shell_compositor::{
    CursorMonitorInfo, DockSurfaceEvent, MAX_SAFE_WINDOW_EXTENT_PX, RectPx, RepositionGuard,
    TOAST_BANNER_DEFAULT_CORNER_RADIUS_DIP, TOAST_BANNER_DEFAULT_MARGIN_RIGHT_DIP,
    TOAST_BANNER_DEFAULT_SHADOW_MARGIN_DIP, TOAST_BANNER_DEFAULT_TOP_GAP_DIP,
    ToastBannerPlacement, ToastBannerSurfaceController, compute_toast_banner_placement,
    get_cursor_monitor_info, get_hwnd_dpi_scale, get_window_rect_px,
    notify_window_geometry_sync_at,
};
use shell_ui::{
    MENUBAR_HEIGHT_DIP, POPOVER_SHADOW_MARGIN_DIP, RgbaImage, TOAST_BANNER_DEFAULT_HEIGHT_DIP,
    TOAST_BANNER_WIDTH_DIP, ToastBannerCallbacks, ToastBannerInput, ToastBannerState,
    ToastPresentationPolicy, ToastPushOutcome,
};
use shell_win32::ShellTrayBalloonEvent;

use crate::os_services::wpn::{
    ActivationTarget, NIN_BALLOONTIMEOUT, TrayBalloon, TrayBalloonAction,
    TrayBalloonCallbackTarget, WpnEvent, WpnNotification, activate_notification_async,
    convert_tray_balloon, post_balloon_event, post_balloon_show, post_balloon_user_click,
    query_user_notification_state,
};
use crate::os_services::wpn_notification_to_system_item_on_mta;
use crate::popovers::{PopoverController, build_notification_center_state};
use crate::state::ShellRuntime;
use crate::watchdog::{UiStage, enter_ui_stage};

fn refresh_notification_center_if_open(
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if !runtime.is_notification_center_open() {
        return;
    }
    let rt_nc = Arc::clone(runtime);
    let pop_nc = Arc::clone(popovers);
    runtime.popover_handle.update(move |state, _| {
        let _stage = enter_ui_stage(UiStage::StatusApply);
        if let Ok(mut ctrl) = pop_nc.try_lock() {
            ctrl.refresh_open_notification_center_in_place_with_state(
                Some(state),
                &rt_nc,
                &pop_nc,
            );
        } else {
            let next_nc = build_notification_center_state(&rt_nc);
            state.update_notification_center(next_nc);
        }
    });
}

/// Converts a [`WpnNotification`] and optional straight-alpha RGBA icon into a
/// `shell_ui::ToastBannerInput`.
pub fn build_toast_banner_input(
    notif: &WpnNotification,
    icon_rgba: Option<RgbaImage>,
) -> ToastBannerInput {
    ToastBannerInput::new(
        notif.id,
        notif.aumid.clone(),
        notif.app_name.clone(),
        notif.title.clone(),
        notif.body.clone(),
    )
    .with_tag(notif.tag.clone())
    .with_group(notif.group.clone())
    .with_arrival_time(notif.arrival_unix_secs)
    .with_icon_rgba(icon_rgba)
}

/// Pure-Rust presentation policy evaluation helper combining Shell Do Not Disturb, pre-takeover
/// `NOC_GLOBAL_SETTING_TOASTS_ENABLED == 0`, and raw `SHQueryUserNotificationState`.
#[cfg(test)]
#[inline]
pub fn evaluate_toast_presentation_policy(
    is_dnd_enabled: bool,
    user_originally_disabled: bool,
    quns_state: i32,
) -> shell_ui::ToastPresentationDecision {
    ToastPresentationPolicy::from_quns(is_dnd_enabled, user_originally_disabled, quns_state)
        .evaluate()
}

fn current_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn estimate_content_size_from_rects(
    backdrop_rects_dip: &[[f32; 4]],
    hit_rects_dip: &[[f32; 4]],
    shadow_margin_dip: f32,
) -> (f32, f32) {
    let margin = shadow_margin_dip.max(0.0);
    let max_bottom = backdrop_rects_dip
        .iter()
        .chain(hit_rects_dip.iter())
        .map(|r| (r[1] - margin + r[3]).max(0.0))
        .fold(0.0_f32, f32::max);
    if max_bottom <= 0.0 {
        return (0.0, 0.0);
    }
    (
        TOAST_BANNER_WIDTH_DIP,
        max_bottom.max(TOAST_BANNER_DEFAULT_HEIGHT_DIP).ceil(),
    )
}

/// Resolved synchronous Win32 -> Rune geometry synchronization plan for the toast banner window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ToastGeometrySyncPlan {
    pub(crate) outer_rect_px: RectPx,
    pub(crate) target_dpi: u32,
    pub(crate) needs_dpi_sync: bool,
    pub(crate) needs_geometry_sync: bool,
}

impl ToastGeometrySyncPlan {
    #[inline]
    pub(crate) fn dpi_to_sync(self) -> Option<u32> {
        self.needs_dpi_sync.then_some(self.target_dpi)
    }
}

/// Computes whether and how the toast banner HWND must synchronously notify winit/Rune of DPI
/// scale and physical viewport dimensions after a placement update.
///
/// A mismatch between `rune_scale` and `placement.dpi_scale` never skips geometry sync: it arms
/// both `needs_dpi_sync` and `needs_geometry_sync` so `notify_window_geometry_sync_at` delivers
/// `WM_DPICHANGED`, reconciles exact physical bounds, and delivers `WM_SIZE` in order.
pub(crate) fn compute_toast_geometry_sync_plan(
    placement: ToastBannerPlacement,
    rune_scale: Option<f64>,
    hwnd_scale: f32,
    pending_dpi_seen: bool,
    last_synced_geometry: Option<(RectPx, u32)>,
    live_hwnd_rect_px: Option<RectPx>,
) -> Option<ToastGeometrySyncPlan> {
    let rect = placement.outer_window_rect_px;
    let width = rect.width();
    let height = rect.height();
    if width <= 0
        || height <= 0
        || width > MAX_SAFE_WINDOW_EXTENT_PX
        || height > MAX_SAFE_WINDOW_EXTENT_PX
    {
        return None;
    }
    let target_scale = if placement.dpi_scale.is_finite() {
        placement.dpi_scale.max(0.5)
    } else {
        1.0
    };
    let target_dpi = (target_scale * 96.0).round().clamp(48.0, 960.0) as u32;
    let needs_dpi_sync = pending_dpi_seen
        || rune_scale
            .map(|s| (s as f32 - target_scale).abs() > 1e-3)
            .unwrap_or_else(|| (hwnd_scale - target_scale).abs() > 1e-3);
    let geometry_changed = last_synced_geometry != Some((rect, target_dpi));
    let hwnd_drifted = live_hwnd_rect_px.is_some_and(|live| live != rect);
    let needs_geometry_sync = needs_dpi_sync || geometry_changed || hwnd_drifted;
    Some(ToastGeometrySyncPlan {
        outer_rect_px: rect,
        target_dpi,
        needs_dpi_sync,
        needs_geometry_sync,
    })
}

/// Pending DPI scale synchronization payload for the toast banner window, returned so callers
/// can trigger Win32 `WM_DPICHANGED` synthesis strictly after releasing `ToastBannerController`.
pub struct ToastPendingScaleSync {
    pub window_handle: WindowHandle,
    pub hwnd: isize,
    pub target_scale: f64,
    outer_rect_px: Option<RectPx>,
}

impl ToastPendingScaleSync {
    pub fn apply_compositor_sync(&self) {
        let dpi = (self.target_scale * 96.0).round().clamp(48.0, 960.0) as u32;
        if let Some(rect) = self.outer_rect_px
            && rect.width() > 0
            && rect.height() > 0
        {
            let _ = notify_window_geometry_sync_at(
                self.hwnd,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                Some(dpi),
            );
        } else {
            let _ = shell_compositor::sync_window_dpi_scale(self.hwnd, dpi);
        }
    }
}

/// Top-level floating desktop Toast Notification Banner window controller owned by `shell-app`.
pub struct ToastBannerController {
    banner_handle: rune::AppHandle<ToastBannerState>,
    window_handle: Option<WindowHandle>,
    surface: Option<ToastBannerSurfaceController>,
    active_monitor: Option<CursorMonitorInfo>,
    last_placement: Option<ToastBannerPlacement>,
    last_synced_geometry: Option<(RectPx, u32)>,
    last_hit_rects_dip: Vec<[f32; 4]>,
    last_backdrop_rects_dip: Vec<[f32; 4]>,
    visible_atomic: Arc<AtomicBool>,
    pending_show: bool,
    reduce_transparency: bool,
    release_on_close: bool,
}

impl ToastBannerController {
    /// Creates a new [`ToastBannerController`] bound to `banner_handle`.
    pub fn new(
        banner_handle: rune::AppHandle<ToastBannerState>,
        release_on_close: bool,
    ) -> Self {
        Self {
            banner_handle,
            window_handle: None,
            surface: None,
            active_monitor: None,
            last_placement: None,
            last_synced_geometry: None,
            last_hit_rects_dip: Vec::new(),
            last_backdrop_rects_dip: Vec::new(),
            visible_atomic: Arc::new(AtomicBool::new(false)),
            pending_show: false,
            reduce_transparency: false,
            release_on_close,
        }
    }

    #[allow(dead_code)]
    pub fn visible_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.visible_atomic)
    }

    fn set_visible_flag(&self, visible: bool) {
        self.visible_atomic.store(visible, Ordering::Release);
    }

    /// Returns a [`ToastPendingScaleSync`] when Rune's cached scale disagrees with the active
    /// monitor's `placement.dpi_scale`, so the caller can sync DPI strictly after dropping the
    /// `ToastBannerController` mutex lock.
    pub fn pending_scale_sync(&self) -> Option<ToastPendingScaleSync> {
        let wh = self.window_handle.as_ref()?;
        let hwnd = self.surface.as_ref().map(|s| s.hwnd()).filter(|&h| h != 0)?;
        let placement = self.last_placement?;
        let target_scale = f64::from(placement.dpi_scale);
        let cur_scale = wh.scale()?;
        if (cur_scale - target_scale).abs() <= 1e-3 {
            return None;
        }
        Some(ToastPendingScaleSync {
            window_handle: wh.clone(),
            hwnd,
            target_scale,
            outer_rect_px: Some(placement.outer_window_rect_px),
        })
    }

    /// Synchronizes winit/Rune's DPI scale and physical swapchain viewport immediately after the
    /// native layered toast HWND has been sized/positioned to `placement`.
    ///
    /// Because `ToastBannerSurfaceController::present_or_hide` updates the layered input mask via
    /// `UpdateLayeredWindow(Some(&size))` (which changes HWND dimensions without emitting
    /// `WM_SIZE`) before `SetWindowPos`, relying on `SetWindowPos` or `WindowHandle::resize_instant`
    /// leaves Rune's viewport stuck at the initial single-card height. Delivering a synchronous
    /// `notify_window_geometry_sync_at` guarantees DPI sync + exact rect reconciliation + `WM_SIZE`
    /// on every card-stack growth/shrink and DPI transition.
    fn sync_window_geometry(&mut self, placement: ToastBannerPlacement, pending_dpi_seen: bool) {
        let Some(hwnd) = self.surface.as_ref().map(|s| s.hwnd()).filter(|&h| h != 0) else {
            return;
        };
        let rune_scale = self.window_handle.as_ref().and_then(WindowHandle::scale);
        let hwnd_scale = get_hwnd_dpi_scale(hwnd).max(0.5);
        let live_rect = get_window_rect_px(hwnd);
        let Some(plan) = compute_toast_geometry_sync_plan(
            placement,
            rune_scale,
            hwnd_scale,
            pending_dpi_seen,
            self.last_synced_geometry,
            live_rect,
        ) else {
            return;
        };
        if !plan.needs_geometry_sync {
            return;
        }
        let rect = plan.outer_rect_px;
        match notify_window_geometry_sync_at(
            hwnd,
            rect.left,
            rect.top,
            rect.width(),
            rect.height(),
            plan.dpi_to_sync(),
        ) {
            Ok(()) => {
                self.last_synced_geometry = Some((rect, plan.target_dpi));
                if let Some(surface) = self.surface.as_ref() {
                    let _ = surface.take_pending_dpi_change();
                    let _ = surface.take_pending_geometry_change();
                }
                self.banner_handle.wake();
            }
            Err(err) => {
                shell_win32::log_warn(format!(
                    "toast_banner notify_window_geometry_sync_at failed: {err}"
                ));
            }
        }
    }

    /// Attaches styling, `WM_NCHITTEST` precision click-through, `PointerLeave` hover cleanup, and
    /// Tier 3 DirectComposition `HostBackdrop` to the newly created Rune toast banner HWND.
    pub fn attach_hwnd(
        &mut self,
        handle: &WindowHandle,
        hwnd: isize,
        runtime: &ShellRuntime,
    ) {
        self.window_handle = Some(handle.clone());
        self.last_synced_geometry = None;
        runtime.register_own_hwnd(hwnd);
        runtime.set_toast_banner_hwnd(hwnd);

        let banner_for_leave = self.banner_handle.clone();
        let event_hook: shell_compositor::DockSurfaceEventHook = Arc::new(move |ev| {
            if matches!(ev, DockSurfaceEvent::PointerLeave) {
                banner_for_leave.update(|state, _| {
                    state.clear_all_hover();
                });
            }
        });

        match ToastBannerSurfaceController::attach_with_event_hook(hwnd, Some(event_hook)) {
            Ok(surface) => {
                self.surface = Some(surface);
            }
            Err(err) => {
                shell_win32::log_warn(format!(
                    "toast_banner attach_with_event_hook failed: {err}"
                ));
                self.surface = None;
            }
        }

        self.reduce_transparency = runtime.effective_reduce_transparency();
        if !self.last_hit_rects_dip.is_empty() || !self.last_backdrop_rects_dip.is_empty() {
            self.pending_show = false;
            self.present_live();
            if self.surface.as_ref().is_some_and(|s| s.is_visible()) {
                shell_win32::log_info(format!(
                    "toast_banner presented {} card(s)",
                    self.last_backdrop_rects_dip
                        .len()
                        .max(self.last_hit_rects_dip.len())
                ));
            }
        } else if self.pending_show {
            // `submit_banner` woke this windowless surface before `update()` emitted its first
            // `on_rects_changed`; pre-size/position AND release `WM_PAINT` suppression + `SW_HIDE`
            // (keeping click-through and backdrop hidden) so Rune pumps Frame 0 and drains the
            // queued `push_with_policy` update.
            let placement = self.last_placement.unwrap_or_else(|| {
                let monitor = *self
                    .active_monitor
                    .get_or_insert_with(get_cursor_monitor_info);
                let p = compute_toast_banner_placement(
                    (TOAST_BANNER_WIDTH_DIP, TOAST_BANNER_DEFAULT_HEIGHT_DIP),
                    MENUBAR_HEIGHT_DIP,
                    TOAST_BANNER_DEFAULT_MARGIN_RIGHT_DIP,
                    TOAST_BANNER_DEFAULT_TOP_GAP_DIP,
                    TOAST_BANNER_DEFAULT_SHADOW_MARGIN_DIP,
                    monitor,
                );
                self.last_placement = Some(p);
                p
            });
            let pending_dpi_seen = if let Some(surface) = self.surface.as_mut() {
                let surface_hwnd = surface.hwnd();
                let res = {
                    let _reposition_guard = RepositionGuard::enter(surface_hwnd);
                    surface.prepare_pending_show(placement)
                };
                if let Err(err) = res {
                    shell_win32::log_warn(format!("toast_banner prepare_pending_show failed: {err}"));
                }
                let dpi_dirty = surface.take_pending_dpi_change().is_some();
                let _ = surface.take_pending_geometry_change();
                dpi_dirty
            } else {
                false
            };
            self.sync_window_geometry(placement, pending_dpi_seen);
            self.set_visible_flag(true);
        } else {
            self.hide_surface();
            if self.release_on_close {
                self.banner_handle.hide();
            }
        }
    }

    /// Tears down the compositor surface when Rune releases the windowless HWND.
    pub fn on_hwnd_released(&mut self, runtime: &ShellRuntime) {
        if let Some(surface) = self.surface.take() {
            let old_hwnd = surface.hwnd();
            drop(surface);
            if old_hwnd != 0 {
                runtime.set_toast_banner_hwnd(0);
                runtime.unregister_own_hwnd(old_hwnd);
            }
        }
        self.window_handle = None;
        self.last_synced_geometry = None;
        if !self.pending_show {
            self.last_placement = None;
            self.active_monitor = None;
            self.set_visible_flag(false);
        }
    }

    /// Frame-locked DirectComposition `HostBackdrop` sync invoked from Rune's `.on_frame_drawn`.
    pub fn on_frame_drawn(&mut self, reduce_transparency: bool) {
        self.reduce_transparency = reduce_transparency;
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let dpi_scale = self
            .last_placement
            .map(|p| p.dpi_scale)
            .unwrap_or_else(|| surface.dpi_scale());
        let _ = surface.on_frame_drawn(
            &self.last_backdrop_rects_dip,
            TOAST_BANNER_DEFAULT_CORNER_RADIUS_DIP,
            dpi_scale,
            reduce_transparency,
        );
    }

    /// Handles `ToastBannerCallbacks::on_rects_changed` emitted by `shell_ui::ToastBannerState`.
    pub fn on_rects_changed(
        &mut self,
        hit_rects_dip: &[[f32; 4]],
        backdrop_rects_dip: &[[f32; 4]],
        reduce_transparency: bool,
    ) {
        let was_empty = self.last_hit_rects_dip.is_empty() && self.last_backdrop_rects_dip.is_empty();
        self.reduce_transparency = reduce_transparency;
        self.last_hit_rects_dip = hit_rects_dip.to_vec();
        self.last_backdrop_rects_dip = backdrop_rects_dip.to_vec();

        if hit_rects_dip.is_empty() && backdrop_rects_dip.is_empty() {
            self.hide_surface();
            return;
        }
        if self.surface.is_some() {
            self.pending_show = false;
        }
        self.present_live();
        if was_empty && self.surface.as_ref().is_some_and(|s| s.is_visible()) {
            shell_win32::log_info(format!(
                "toast_banner presented {} card(s)",
                self.last_backdrop_rects_dip
                    .len()
                    .max(self.last_hit_rects_dip.len())
            ));
        }
    }

    /// Handles `ToastBannerCallbacks::on_visibility_changed` emitted by `shell_ui::ToastBannerState`.
    pub fn on_visibility_changed(&mut self, visible: bool) {
        if visible {
            self.set_visible_flag(true);
            if self.surface.is_none() {
                let monitor = *self.active_monitor.get_or_insert_with(get_cursor_monitor_info);
                let placement = compute_toast_banner_placement(
                    (TOAST_BANNER_WIDTH_DIP, TOAST_BANNER_DEFAULT_HEIGHT_DIP),
                    MENUBAR_HEIGHT_DIP,
                    TOAST_BANNER_DEFAULT_MARGIN_RIGHT_DIP,
                    TOAST_BANNER_DEFAULT_TOP_GAP_DIP,
                    TOAST_BANNER_DEFAULT_SHADOW_MARGIN_DIP,
                    monitor,
                );
                self.pending_show = true;
                self.last_placement = Some(placement);
                self.banner_handle
                    .set_position((placement.outer_window_rect_px.left, placement.outer_window_rect_px.top));
                self.banner_handle.show();
            } else {
                self.banner_handle.show();
                // Avoid calling `present_live()` while rects are still empty (before the
                // immediately following `on_rects_changed` callback), which would falsely hide.
                if !self.last_hit_rects_dip.is_empty() || !self.last_backdrop_rects_dip.is_empty() {
                    self.pending_show = false;
                    self.present_live();
                }
            }
        } else {
            self.hide_surface();
            if self.release_on_close {
                self.banner_handle.hide();
            }
        }
    }

    fn present_live(&mut self) {
        let content_size = estimate_content_size_from_rects(
            &self.last_backdrop_rects_dip,
            &self.last_hit_rects_dip,
            POPOVER_SHADOW_MARGIN_DIP,
        );
        if content_size.0 <= 0.0 || content_size.1 <= 0.0 {
            self.hide_surface();
            return;
        }

        let monitor = *self.active_monitor.get_or_insert_with(get_cursor_monitor_info);
        let placement = compute_toast_banner_placement(
            content_size,
            MENUBAR_HEIGHT_DIP,
            TOAST_BANNER_DEFAULT_MARGIN_RIGHT_DIP,
            TOAST_BANNER_DEFAULT_TOP_GAP_DIP,
            TOAST_BANNER_DEFAULT_SHADOW_MARGIN_DIP,
            monitor,
        );
        self.last_placement = Some(placement);

        if let Some(surface) = self.surface.as_mut() {
            let surface_hwnd = surface.hwnd();
            let present_res = {
                let _reposition_guard = RepositionGuard::enter(surface_hwnd);
                surface.present_or_hide(
                    placement,
                    &self.last_hit_rects_dip,
                    self.reduce_transparency,
                )
            };
            let pending_dpi_seen = surface.take_pending_dpi_change().is_some();
            let _ = surface.take_pending_geometry_change();
            let now_visible = match present_res {
                Ok(()) => Some(surface.is_visible()),
                Err(err) => {
                    shell_win32::log_warn(format!("toast_banner present_or_hide failed: {err}"));
                    None
                }
            };
            if let Some(vis) = now_visible {
                self.set_visible_flag(vis);
                if vis {
                    self.sync_window_geometry(placement, pending_dpi_seen);
                } else {
                    self.last_synced_geometry = None;
                }
            }
        } else {
            self.pending_show = true;
            self.banner_handle
                .set_position((placement.outer_window_rect_px.left, placement.outer_window_rect_px.top));
            self.banner_handle.show();
        }
    }

    fn hide_surface(&mut self) {
        self.pending_show = false;
        self.set_visible_flag(false);
        self.active_monitor = None;
        self.last_placement = None;
        self.last_synced_geometry = None;
        self.last_hit_rects_dip.clear();
        self.last_backdrop_rects_dip.clear();
        if let Some(surface) = self.surface.as_mut() {
            let _ = surface.hide();
        }
    }

    /// Returns the anchor screen coordinate `(x_px, y_px)` for tray balloon callback messages.
    pub fn balloon_anchor_px(&self) -> (i32, i32) {
        self.last_placement
            .map(|p| (p.content_rect_px.left, p.content_rect_px.top))
            .unwrap_or_else(|| {
                let mon = get_cursor_monitor_info();
                (mon.work_area_px.right - 360, mon.work_area_px.top + 40)
            })
    }

    /// Prepares controller-side placement & visibility flags before waking a windowless or live
    /// banner surface from [`Self::submit_banner`]. Returns the initial outer pixel position to
    /// pass to `banner_handle.set_position(...)` when no HWND is attached yet.
    fn prepare_wake_for_submit(&mut self) -> Option<(i32, i32)> {
        if self.surface.is_none() {
            let monitor = *self
                .active_monitor
                .get_or_insert_with(get_cursor_monitor_info);
            let placement = compute_toast_banner_placement(
                (TOAST_BANNER_WIDTH_DIP, TOAST_BANNER_DEFAULT_HEIGHT_DIP),
                MENUBAR_HEIGHT_DIP,
                TOAST_BANNER_DEFAULT_MARGIN_RIGHT_DIP,
                TOAST_BANNER_DEFAULT_TOP_GAP_DIP,
                TOAST_BANNER_DEFAULT_SHADOW_MARGIN_DIP,
                monitor,
            );
            self.pending_show = true;
            self.last_placement = Some(placement);
            self.set_visible_flag(true);
            Some((
                placement.outer_window_rect_px.left,
                placement.outer_window_rect_px.top,
            ))
        } else {
            if self.surface.as_ref().is_some_and(|s| !s.is_visible()) {
                self.pending_show = true;
            }
            self.set_visible_flag(true);
            None
        }
    }

    /// Submits an incoming notification payload under `policy` (`3.3` gating) onto the Rune UI
    /// thread without ever blocking the caller.
    ///
    /// Mirrors [`super::VolumeHudController::show`]: because the toast banner window uses
    /// `.windowless().release_gpu_when_closed()`, controller-side `set_position` + `show()` is
    /// issued immediately after queuing `banner_handle.update(...)` whenever the banner should
    /// appear so Rune creates the HWND and drains the queued `push_with_policy` update.
    pub fn submit_banner(
        controller: &Arc<Mutex<Self>>,
        runtime: &ShellRuntime,
        input: ToastBannerInput,
        policy: ToastPresentationPolicy,
        tray_balloon: Option<TrayBalloonCallbackTarget>,
    ) {
        let decision = policy.evaluate();
        let is_empty_body = input.body.trim().is_empty();
        // Fast 0-wakeup skip when suppressed and not an empty-body withdrawal signal.
        if !decision.should_show_banner() && !is_empty_body {
            return;
        }
        let should_wake = decision.should_show_banner() && !is_empty_body;

        let locale = runtime.locale();
        let dark = runtime.effective_dark_theme();
        let cfg = runtime.current_motion_config();
        let rm = runtime.effective_reduce_motion();
        let rt_flag = runtime.effective_reduce_transparency();
        let now_unix = current_unix_secs();

        let (banner_handle, anchor_px, wake_position, should_dispatch_update) = {
            let mut ctrl = controller.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.reduce_transparency = rt_flag;
            let (wake_pos, dispatch) = if should_wake {
                // Anchor fresh banner stacks on whichever monitor currently holds the mouse cursor.
                if !ctrl.visible_atomic.load(Ordering::Acquire) {
                    ctrl.active_monitor = Some(get_cursor_monitor_info());
                }
                (ctrl.prepare_wake_for_submit(), true)
            } else {
                // Empty-body withdrawal only needs an update when a surface or active stack exists.
                let active = ctrl.surface.is_some()
                    || ctrl.pending_show
                    || ctrl.visible_atomic.load(Ordering::Acquire);
                (None, active)
            };
            let anchor = ctrl.balloon_anchor_px();
            (ctrl.banner_handle.clone(), anchor, wake_pos, dispatch)
        };

        if !should_dispatch_update {
            return;
        }

        banner_handle.update(move |state, _| {
            state.set_locale(locale);
            state.set_dark(dark);
            state.set_motion_config(cfg);
            state.set_reduce_motion(rm);
            state.set_reduce_transparency(rt_flag);
            state.set_now_unix_secs(now_unix);
            let (_, outcome) = state.push_with_policy(input, policy);
            if let Some(ref target) = tray_balloon
                && matches!(
                    outcome,
                    Some(
                        ToastPushOutcome::Inserted { .. }
                            | ToastPushOutcome::UpdatedInPlace { .. }
                    )
                )
            {
                let _ = post_balloon_show(target, anchor_px);
            }
        });

        if should_wake {
            if let Some(pos) = wake_position {
                banner_handle.set_position(pos);
            }
            banner_handle.show();
        }
    }
}

/// Builds the full [`ToastBannerCallbacks`] suite connecting `ToastBannerState` clicks, dismisses,
/// expiry, geometry rects, and visibility changes to `ToastBannerController`, `ShellRuntime`, and
/// `wpn::{activate, balloon}`.
pub fn build_toast_banner_callbacks(
    runtime: Arc<ShellRuntime>,
    controller: Arc<Mutex<ToastBannerController>>,
) -> ToastBannerCallbacks {
    let rt_act = Arc::clone(&runtime);
    let ctrl_act = Arc::clone(&controller);
    let on_activate = Arc::new(move |id: u32| {
        if rt_act.try_handle_shot_toast_click(id) || rt_act.try_handle_updater_toast_click(id) {
            return;
        }
        if let Some(notif) = rt_act.lookup_wpn_notification(id) {
            if let Some(ref target) = notif.tray_balloon {
                let anchor = ctrl_act
                    .lock()
                    .map(|c| c.balloon_anchor_px())
                    .unwrap_or((0, 0));
                let _ = post_balloon_user_click(target, anchor);
            } else {
                activate_notification_async(ActivationTarget::from_notification(&notif));
            }
        }
        rt_act.dismiss_notification(id);
    });

    let rt_dis = Arc::clone(&runtime);
    let on_dismiss = Arc::new(move |id: u32| {
        if let Some(notif) = rt_dis.lookup_wpn_notification(id)
            && let Some(ref target) = notif.tray_balloon
        {
            let _ = post_balloon_event(target, NIN_BALLOONTIMEOUT, (0, 0));
        }
    });

    let rt_exp = Arc::clone(&runtime);
    let on_expired = Arc::new(move |id: u32| {
        if let Some(notif) = rt_exp.lookup_wpn_notification(id)
            && let Some(ref target) = notif.tray_balloon
        {
            let _ = post_balloon_event(target, NIN_BALLOONTIMEOUT, (0, 0));
        }
    });

    let rt_rects = Arc::clone(&runtime);
    let ctrl_rects = Arc::clone(&controller);
    let on_rects_changed = Arc::new(move |hit_rects: &[[f32; 4]], backdrop_rects: &[[f32; 4]]| {
        let rt_flag = rt_rects.effective_reduce_transparency();
        let scale_sync = if let Ok(mut ctrl) = ctrl_rects.lock() {
            ctrl.on_rects_changed(hit_rects, backdrop_rects, rt_flag);
            ctrl.pending_scale_sync()
        } else {
            None
        };
        if let Some(sync) = scale_sync {
            sync.apply_compositor_sync();
        }
    });

    let ctrl_vis = Arc::clone(&controller);
    let on_visibility_changed = Arc::new(move |visible: bool| {
        let scale_sync = if let Ok(mut ctrl) = ctrl_vis.lock() {
            ctrl.on_visibility_changed(visible);
            ctrl.pending_scale_sync()
        } else {
            None
        };
        if let Some(sync) = scale_sync {
            sync.apply_compositor_sync();
        }
    });

    ToastBannerCallbacks {
        on_activate: Some(on_activate),
        on_dismiss: Some(on_dismiss),
        on_expired: Some(on_expired),
        on_rects_changed: Some(on_rects_changed),
        on_visibility_changed: Some(on_visibility_changed),
    }
}

/// Processes a single incoming [`WpnEvent`] off the UI thread (invoked by `WpnServiceHandle`'s
/// dispatch thread):
/// 1. Hydrates `48×48` RGBA icon off the UI thread (`wpn_notification_to_system_item_on_mta`).
/// 2. Updates shell-owned Notification Center history & Dock unread red badges (0 SQLite polling).
/// 3. Refreshes Notification Center popover in-place if open.
/// 4. Evaluates 3.3 presentation gating (`QUNS 3/4` + DND + `user_originally_disabled`) and pushes
///    to `ToastBannerController` when eligible.
pub fn handle_incoming_wpn_event(
    event: WpnEvent,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    toast_banner: Option<&Arc<Mutex<ToastBannerController>>>,
    removed_from_native: bool,
) {
    match &event {
        WpnEvent::Added(notif) | WpnEvent::Updated(notif) => {
            if !runtime.settings_store.lock().unwrap_or_else(|e|e.into_inner()).settings().preferences.allows_notification(&notif.aumid,&notif.app_name) {
                return;
            }
            let sys_item = wpn_notification_to_system_item_on_mta(notif);
            let icon_rgba = sys_item
                .icon_rgba
                .as_ref()
                .and_then(|(w, h, px)| RgbaImage::new(*w, *h, px.clone()))
                .or_else(|| runtime.resolve_notification_fallback_icon(&sys_item));

            let _snap = runtime.apply_wpn_event(&event, Some(sys_item), removed_from_native);
            runtime.refresh_wpn_badges_from_db();
            refresh_notification_center_if_open(runtime, popovers);

            if let Some(ctrl) = toast_banner {
                let quns = query_user_notification_state();
                let policy = ToastPresentationPolicy::from_quns(
                    runtime.is_do_not_disturb(),
                    runtime.wpn_user_originally_disabled(),
                    quns,
                );
                let input = build_toast_banner_input(notif, icon_rgba);
                ToastBannerController::submit_banner(
                    ctrl,
                    runtime,
                    input,
                    policy,
                    notif.tray_balloon.clone(),
                );
            }
        }
        WpnEvent::Deleted(id_opt) => {
            let _snap = runtime.apply_wpn_event(&event, None, removed_from_native);
            runtime.refresh_wpn_badges_from_db();
            refresh_notification_center_if_open(runtime, popovers);

            if let Some(id) = *id_opt {
                runtime.update_toast_banner(move |state| {
                    let _ = state.dismiss_by_id(id);
                });
            }
        }
        WpnEvent::BadgeChanged => {
            runtime.refresh_wpn_badges_from_db();
        }
    }
}

/// Monotonic synthetic ID generator for tray balloon notifications (kept in the high `0x4000_0000`
/// range so synthetic balloon IDs never collide with native Windows WPN database row IDs).
static NEXT_TRAY_BALLOON_ID: AtomicU32 = AtomicU32::new(0x4000_0001);

pub fn allocate_tray_balloon_id() -> u32 {
    let raw = NEXT_TRAY_BALLOON_ID.fetch_add(1, Ordering::Relaxed);
    if raw < 0x4000_0000 {
        0x4000_0001
    } else {
        raw
    }
}

/// Converts a [`ShellTrayBalloonEvent`] received from `tray-readonly-tap` into a
/// [`TrayBalloonAction`] via `os_services::wpn::balloon::convert_tray_balloon`.
pub fn convert_shell_tray_balloon_event(
    event: &ShellTrayBalloonEvent,
    synthetic_id: u32,
) -> TrayBalloonAction {
    let balloon = TrayBalloon {
        id: synthetic_id,
        owner_hwnd: event.owner_hwnd,
        uid: event.uid,
        callback_message: event.callback_message,
        protocol_version: event.protocol_version,
        exe_name: event.exe_name.clone(),
        app_name: None,
        title: event.title.clone(),
        body: event.body.clone(),
        info_flags: event.info_flags,
        arrival_time: 0,
    };
    convert_tray_balloon(&balloon)
}

/// Handles a live `Shell_NotifyIconW(NIF_INFO)` balloon notification (or empty-body withdrawal)
/// emitted by `TrayTracker` / `tray_tap.dll`:
/// - Non-empty `body`: writes to Notification Center and submits to [`ToastBannerController`]
///   (which fires `NIN_BALLOONSHOW` on presentation, `NIN_BALLOONUSERCLICK` on click, and
///   `NIN_BALLOONTIMEOUT` on close/expiry).
/// - Empty `body`: immediately withdraws any active banner card matching `(aumid, tag)` and
///   clears matching balloon items from Notification Center.
pub fn handle_incoming_tray_balloon(
    event: ShellTrayBalloonEvent,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    toast_banner: Option<&Arc<Mutex<ToastBannerController>>>,
) {
    let synthetic_id = allocate_tray_balloon_id();
    match convert_shell_tray_balloon_event(&event, synthetic_id) {
        TrayBalloonAction::Show(notif) => {
            if !runtime.settings_store.lock().unwrap_or_else(|e| e.into_inner())
                .settings().preferences.allows_notification(&notif.aumid, &notif.app_name) {
                return;
            }
            let mut sys_item = wpn_notification_to_system_item_on_mta(&notif);
            if let Some((w, h, px)) = event.icon_rgba {
                sys_item.icon_rgba = Some((w, h, px));
            }
            let icon_rgba = sys_item
                .icon_rgba
                .as_ref()
                .and_then(|(w, h, px)| RgbaImage::new(*w, *h, px.clone()))
                .or_else(|| runtime.resolve_notification_fallback_icon(&sys_item));

            let added_ev = WpnEvent::Added((*notif).clone());
            let _snap = runtime.apply_wpn_event(&added_ev, Some(sys_item), false);
            refresh_notification_center_if_open(runtime, popovers);

            if let Some(ctrl) = toast_banner {
                let quns = query_user_notification_state();
                let policy = ToastPresentationPolicy::from_quns(
                    runtime.is_do_not_disturb(),
                    runtime.wpn_user_originally_disabled(),
                    quns,
                );
                let input = build_toast_banner_input(&notif, icon_rgba);
                ToastBannerController::submit_banner(
                    ctrl,
                    runtime,
                    input,
                    policy,
                    notif.tray_balloon.clone(),
                );
            }
        }
        TrayBalloonAction::Withdraw { aumid, tag, .. } => {
            let aumid_banner = aumid.clone();
            let tag_banner = tag.clone();
            runtime.update_toast_banner(move |state| {
                let _ = state.dismiss_by_tag(&aumid_banner, &tag_banner);
            });
            let matching_ids = runtime.find_wpn_notification_ids_by_tag(&aumid, &tag);
            for id in matching_ids {
                runtime.dismiss_notification(id);
            }
            refresh_notification_center_if_open(runtime, popovers);
        }
    }
}

#[cfg(test)]
mod tests;
