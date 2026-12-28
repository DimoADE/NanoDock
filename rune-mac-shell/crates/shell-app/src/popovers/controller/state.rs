//! `PopoverController` struct definition, constructors, and read-only geometry/status queries.

use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use rune::WindowHandle;
use shell_compositor::{
    HostBackdropController, MenuSurfaceSubclass, OutsideClickDismissGuard, PopoverAnchor,
    PopoverDismissTarget, RectPx, hide_overlay_window,
};
use shell_ui::{
    MenuBarTriggerKind, MenuItemHit, MenuSubmenuSide, POPOVER_SHADOW_MARGIN_DIP, PopoverContent,
    compute_menu_submenu_layout_dip, compute_popover_size_dip, hit_test_menu_item_at,
    hit_test_menu_with_submenu_at,
};
use shell_win32::MonitorMetrics;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongW, IsWindow, SetForegroundWindow, SetWindowLongW, WS_EX_NOACTIVATE,
};

use crate::state::ShellRuntime;

use super::super::volume_hud::VolumeHudController;
use super::monitor_context::PopoverMonitorContext;
use super::source::ActivePopoverSource;

pub(super) struct ReleasedHwndResources {
    pub(super) _mist: Option<super::mist::CenterMist>,
    pub(super) _dismiss_guard: Option<OutsideClickDismissGuard>,
    pub(super) _backdrop: Option<HostBackdropController>,
    pub(super) _surface_subclass: Option<Arc<Mutex<MenuSurfaceSubclass>>>,
}

pub(super) struct PopoverClosePlan {
    pub(super) old_mist: Option<super::mist::CenterMist>,
    pub(super) old_guard: Option<OutsideClickDismissGuard>,
    pub(super) hwnd_to_unfocus: isize,
    pub(super) was_open: bool,
    pub(super) was_widget_drag_source: bool,
    pub(super) surface_subclass: Option<Arc<Mutex<MenuSurfaceSubclass>>>,
    pub(super) hide_hwnd: isize,
    pub(super) backdrop: Option<HostBackdropController>,
    pub(super) release_on_close: bool,
    pub(super) defer_gpu_release: bool,
    pub(super) hard_hide: bool,
    pub(super) push_state_update: bool,
}

pub(super) fn set_hwnd_keyboard_focusable(hwnd: isize, focusable: bool) {
    if hwnd == 0 {
        return;
    }
    let hwnd_win = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if !IsWindow(Some(hwnd_win)).as_bool() {
            return;
        }
        let ex = GetWindowLongW(hwnd_win, GWL_EXSTYLE);
        let next_ex = if focusable {
            ex & !(WS_EX_NOACTIVATE.0 as i32)
        } else {
            ex | (WS_EX_NOACTIVATE.0 as i32)
        };
        if next_ex != ex {
            let _ = SetWindowLongW(hwnd_win, GWL_EXSTYLE, next_ex);
        }
        if focusable {
            let _ = SetForegroundWindow(hwnd_win);
            let _ = SetFocus(Some(hwnd_win));
        }
    }
}

pub(super) fn execute_close_plan_unlocked(
    mut plan: PopoverClosePlan,
    popovers: Option<&Arc<Mutex<PopoverController>>>,
    inline_backdrop: Option<&mut Option<HostBackdropController>>,
    runtime: &ShellRuntime,
) {
    #[cfg(feature = "feat-widgets")]
    if plan.was_widget_drag_source
        && let Some(ctrl_arc) = crate::features::widgets_bridge::resolve_widgets_controller()
        && let Ok(mut ctrl) = ctrl_arc.lock()
    {
        ctrl.set_active_external_preview(None, None);
    }
    #[cfg(not(feature = "feat-widgets"))]
    let _ = plan.was_widget_drag_source;

    // Drop `CenterMist` (`DestroyWindow`) and `OutsideClickDismissGuard` (hook detach wait)
    // strictly outside `Mutex<PopoverController>`.
    drop(plan.old_mist.take());
    drop(plan.old_guard.take());
    set_hwnd_keyboard_focusable(plan.hwnd_to_unfocus, false);

    if plan.was_open {
        if let Some(ref sub_arc) = plan.surface_subclass
            && let Ok(sub) = sub_arc.lock()
        {
            sub.end_drag_capture();
            sub.set_interactive_client_rect(None);
        }
        if plan.hide_hwnd != 0
            && let Err(err) = hide_overlay_window(plan.hide_hwnd, plan.backdrop.as_mut())
        {
            eprintln!("[shell-app] Popover hide_overlay_window failed: {err}");
        }
        if let Some(bd) = plan.backdrop.take() {
            if let Some(slot) = inline_backdrop {
                *slot = Some(bd);
            } else if let Some(pop_arc) = popovers {
                let stale = {
                    if let Ok(mut ctrl) = pop_arc.lock()
                        && ctrl.hwnd == plan.hide_hwnd
                        && ctrl.backdrop.is_none()
                    {
                        ctrl.backdrop = Some(bd);
                        None
                    } else {
                        Some(bd)
                    }
                };
                drop(stale);
            }
        }
        if !plan.release_on_close || !(plan.defer_gpu_release && plan.hide_hwnd != 0) {
            runtime.windows.popover_handle.hide();
        }
        if plan.push_state_update {
            if plan.hard_hide {
                runtime.windows.popover_handle.update(|state, tx| {
                    state.hard_hide();
                    tx.instant();
                });
            } else {
                runtime.windows.popover_handle.update(|state, _| {
                    state.close();
                });
            }
        }
    }
    runtime.broadcast_to_all_menubars_if(|state| {
        let mut changed = false;
        if state.active_trigger.is_some() {
            state.active_trigger = None;
            changed = true;
        }
        if state.tray_collection_open {
            state.tray_collection_open = false;
            changed = true;
        }
        changed
    });
}

pub(super) fn sync_control_center_slider_cache(
    ctrl: &PopoverController,
    source: &ActivePopoverSource,
    runtime: &ShellRuntime,
) {
    if matches!(
        source,
        ActivePopoverSource::MenuBar(MenuBarTriggerKind::ControlCenter)
    ) {
        *ctrl
            .slider_rect_win_dip
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        let slider_cache = Arc::clone(&ctrl.slider_rect_win_dip);
        runtime.windows.popover_handle.update(move |st, _| {
            if let Some(r) = st.volume_slider_rect_in_window_dip() {
                *slider_cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            }
        });
        if let Some(ref sub_arc) = ctrl.surface_subclass
            && let Ok(sub) = sub_arc.lock()
        {
            let _ = sub.post_state_updated();
        }
    } else {
        *ctrl
            .slider_rect_win_dip
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }
}

pub(super) struct PendingPopoverShow {
    pub(super) source: ActivePopoverSource,
    pub(super) anchor: PopoverAnchor,
    pub(super) monitor_ctx: Option<PopoverMonitorContext>,
    pub(super) size_dip: (f32, f32),
    pub(super) corner_radius_dip: f32,
    pub(super) submenu_side: MenuSubmenuSide,
    pub(super) needs_dismiss_guard: bool,
    pub(super) dismiss_generation: u64,
}

pub(super) type SliderRectDipSlot = Arc<Mutex<Option<(f32, f32, f32, f32)>>>;
pub(super) type OutsideDismissSyncSlot = Arc<Mutex<Option<(MenuBarTriggerKind, Instant)>>>;

/// Live Win32 compositor and dismiss-guard controller for the shared `PopoverWindow`.
///
/// In live mode (`release_on_close = true`), `PopoverWindow` uses Rune's
/// `.windowless().release_gpu_when_closed()` so zero SwapChain/Renderer/HostBackdrop memory is
/// held while hidden; opening recreates the HWND lazily and closing releases GPU surfaces immediately.
pub struct PopoverController {
    pub(super) window_handle: Option<WindowHandle>,
    pub(super) hwnd: isize,
    pub(super) dpi_scale: f32,
    pub(super) surface_subclass: Option<Arc<Mutex<MenuSurfaceSubclass>>>,
    pub(super) backdrop: Option<HostBackdropController>,
    pub(super) backdrop_attach_failed: bool,
    pub(super) mist: Option<super::mist::CenterMist>,
    pub(super) pending_mist_reveal: bool,
    pub(crate) capture: Option<crate::os_services::live_window_capture::dock::worker::BackdropCapture>,
    pub(crate) lens_backdrop_tint: Option<macos_optical::LensBackdropTint>,
    pub(super) allow_screenshots: bool,
    pub(super) dismiss_guard: Option<OutsideClickDismissGuard>,
    pub(super) volume_hud: Option<Weak<Mutex<VolumeHudController>>>,
    pub(super) slider_rect_win_dip: SliderRectDipSlot,
    pub(crate) active_source: Option<ActivePopoverSource>,
    pub(crate) active_content: Option<PopoverContent>,
    pub(super) active_card_rect_px: Option<RectPx>,
    pub(super) active_outer_rect_px: Option<RectPx>,
    pub(super) active_open_submenu: Option<usize>,
    pub(super) active_submenu_side: MenuSubmenuSide,
    pub(super) active_parent_card_rect_px: Option<RectPx>,
    pub(super) active_submenu_card_rect_px: Option<RectPx>,
    pub(super) active_dismiss_target: Option<PopoverDismissTarget>,
    pub(super) last_anchor: Option<PopoverAnchor>,
    pub(super) last_monitor_ctx: Option<PopoverMonitorContext>,
    pub(super) dismiss_generation: u64,
    pub(super) tooltip_generation: u64,
    pub(super) consumed_toggle: bool,
    pub(crate) last_hover_switch_at: Option<Instant>,
    pub(super) deferred_release_at: Option<Instant>,
    pub(super) release_on_close: bool,
    pub(super) pending_show: Option<PendingPopoverShow>,
    pub(super) launcher_hotkey_label: String,
    pub(super) pause_dismiss_guard_override: bool,
    pub(super) last_outside_menubar_dismiss: Option<(MenuBarTriggerKind, Instant)>,
    pub(super) outside_dismiss_sync: OutsideDismissSyncSlot,
}

impl PopoverController {
    /// WGC imports the entire client texture. Keep the transparent gutter inside
    /// the monitor's 6 DIP minimum inset, including fractional DPI rounding.
    pub(super) fn shadow_margin(&self, content: &PopoverContent) -> f32 {
        if !self.release_on_close {
            0.0
        } else if shell_ui::popover::has_center_mist(content) {
            4.0
        } else {
            POPOVER_SHADOW_MARGIN_DIP
        }
    }

    pub(super) fn active_shadow_margin(&self) -> f32 {
        self.active_content.as_ref().map_or(0.0, |content| self.shadow_margin(content))
    }

    pub fn new(launcher_hotkey_label: String, release_on_close: bool) -> Self {
        Self {
            window_handle: None,
            hwnd: 0,
            dpi_scale: 1.0,
            surface_subclass: None,
            backdrop: None,
            backdrop_attach_failed: false,
            capture: None,
            lens_backdrop_tint: None,
            allow_screenshots: true,
            mist: None,
            pending_mist_reveal: false,
            dismiss_guard: None,
            volume_hud: None,
            slider_rect_win_dip: Arc::new(Mutex::new(None)),
            active_source: None,
            active_content: None,
            active_card_rect_px: None,
            active_outer_rect_px: None,
            active_open_submenu: None,
            active_submenu_side: MenuSubmenuSide::Right,
            active_parent_card_rect_px: None,
            active_submenu_card_rect_px: None,
            active_dismiss_target: None,
            last_anchor: None,
            last_monitor_ctx: None,
            dismiss_generation: 0,
            tooltip_generation: 0,
            consumed_toggle: false,
            last_hover_switch_at: None,
            deferred_release_at: None,
            release_on_close,
            pending_show: None,
            launcher_hotkey_label,
            pause_dismiss_guard_override: false,
            last_outside_menubar_dismiss: None,
            outside_dismiss_sync: Arc::new(Mutex::new(None)),
        }
    }

    /// Updates whether floating Liquid Glass popovers allow OS screenshots (matching the Dock
    /// capture setting) and immediately re-synchronizes any currently open floating panel.
    pub(crate) fn set_allow_screenshots(&mut self, allow: bool, reduce_transparency: bool, runtime: Option<&crate::state::ShellRuntime>) {
        if self.allow_screenshots != allow {
            self.allow_screenshots = allow;
            if self.hwnd != 0
                && self.active_source.is_some()
                && !self.sync_floating_backdrop(reduce_transparency, runtime)
                && let Some(rt) = runtime
            {
                self.sync_reduce_transparency_backdrop(reduce_transparency, rt);
            }
        }
    }

    /// Links the `VolumeHudController` so opening Control Center immediately hides any visible
    /// Volume HUD without leaving an empty glass box.
    pub fn set_volume_hud(&mut self, volume_hud: Weak<Mutex<VolumeHudController>>) {
        self.volume_hud = Some(volume_hud);
    }

    /// Returns the active card's physical screen rectangle (excluding the `20 DIP` shadow margin).
    #[allow(dead_code)]
    pub fn active_card_rect_px(&self) -> Option<RectPx> {
        self.active_card_rect_px
    }

    /// Returns all active popover card physical screen rectangles (parent + any open cascading
    /// submenu card, excluding shadow margins).
    pub fn active_card_rects_px(&self) -> Vec<RectPx> {
        let mut rects = Vec::with_capacity(2);
        if let Some(parent) = self.active_parent_card_rect_px.or(self.active_card_rect_px) {
            rects.push(parent);
        }
        if let Some(submenu) = self.active_submenu_card_rect_px {
            rects.push(submenu);
        }
        rects
    }

    /// Returns the currently displayed [`PopoverContent`], if any.
    #[allow(dead_code)]
    pub fn active_content(&self) -> Option<&PopoverContent> {
        self.active_content.as_ref()
    }

    /// Returns `true` when `(win_x_dip, win_y_dip)` in Popover-window DIPs falls inside the visible
    /// inner card bounds (excluding any transparent `20 DIP` shadow margin and air gap).
    pub fn is_window_point_in_card_dip(&self, win_x_dip: f32, win_y_dip: f32) -> bool {
        let Some(ref content) = self.active_content else {
            return false;
        };
        if !win_x_dip.is_finite() || !win_y_dip.is_finite() {
            return false;
        }
        let m = self.active_shadow_margin();
        let lx = win_x_dip - m;
        let ly = win_y_dip - m;
        let contains_rect = |r: [f32; 4]| {
            lx >= r[0] && lx <= r[0] + r[2] && ly >= r[1] && ly <= r[1] + r[3]
        };
        if let Some(layout) = compute_menu_submenu_layout_dip(
            content,
            self.active_open_submenu,
            self.active_submenu_side,
        ) {
            return contains_rect(layout.parent_rect)
                || layout.submenu_rect.is_some_and(contains_rect)
                || layout.bridge_rect.is_some_and(contains_rect);
        }
        let (cw, ch) = compute_popover_size_dip(content);
        lx >= 0.0 && lx <= cw && ly >= 0.0 && ly <= ch
    }

    /// Hit-tests the currently displayed menu at Popover-window DIP coordinates `(x_dip, y_dip)`,
    /// including any open cascading submenu card.
    pub fn hit_test_active_menu(&self, x_dip: f32, y_dip: f32, alt_held: bool) -> Option<MenuItemHit> {
        let m = self.active_shadow_margin();
        let lx = x_dip - m;
        let ly = y_dip - m;
        self.active_content.as_ref().and_then(|c| match c {
            PopoverContent::Menu { .. } => hit_test_menu_with_submenu_at(
                c,
                self.active_open_submenu,
                self.active_submenu_side,
                lx,
                ly,
                alt_held,
            ),
            _ => hit_test_menu_item_at(c, lx, ly, alt_held),
        })
    }

    /// Clones the Rune `WindowHandle` and raw HWND for UI-thread scale resynchronization.
    pub(crate) fn window_handle_and_hwnd(&self) -> (Option<WindowHandle>, isize) {
        (self.window_handle.clone(), self.hwnd)
    }

    /// Returns `true` while any popover is currently visible.
    #[allow(dead_code)]
    pub fn is_open(&self) -> bool {
        self.active_source.is_some()
    }

    /// Returns `true` if the most recent trigger interaction toggled an open popover closed.
    #[allow(dead_code)]
    pub fn is_toggle_consumed(&self) -> bool {
        self.consumed_toggle
    }

    /// Returns `true` while the Control Center popover is open (enables live GSMTC media polling
    /// and suppresses Volume HUD).
    #[allow(dead_code)]
    pub fn is_control_center_open(&self) -> bool {
        matches!(
            self.active_source,
            Some(ActivePopoverSource::MenuBar(MenuBarTriggerKind::ControlCenter))
        )
    }

    /// Returns `true` while the standalone MenuBar Network Switcher popover is open.
    #[allow(dead_code)]
    pub fn is_network_menu_open(&self) -> bool {
        matches!(
            self.active_source,
            Some(ActivePopoverSource::MenuBar(MenuBarTriggerKind::Network))
        )
    }

    /// Returns `true` while any Dock-anchored popover (app context menu, Window Fan, Downloads
    /// Stack, Settings, or Recycle Bin) is open.
    #[allow(dead_code)]
    pub fn is_dock_popover_open(&self) -> bool {
        self.active_source
            .as_ref()
            .is_some_and(ActivePopoverSource::is_dock_popover)
    }

    /// Returns `true` while a hover-dwell [`ActivePopoverSource::DockWindowFan`] flyout is visible.
    #[allow(dead_code)]
    pub fn is_window_fan_open(&self) -> bool {
        self.active_source
            .as_ref()
            .is_some_and(ActivePopoverSource::is_window_fan)
    }

    /// Returns `true` while the MenuBar `[ ⊞ ]` [`ActivePopoverSource::TrayOverflow`] row is visible.
    pub fn is_tray_overflow_open(&self) -> bool {
        self.active_source
            .as_ref()
            .is_some_and(ActivePopoverSource::is_tray_overflow)
    }

    /// Returns `true` when any popover other than a lightweight tooltip or `TrayOverflow` itself
    /// is open (so hovering `[ ⊞ ]` never overrides open menus, Control Center, or Dock popovers).
    pub fn is_blocking_tray_overflow(&self) -> bool {
        self.active_source
            .as_ref()
            .is_some_and(|s| !s.is_tooltip() && !s.is_tray_overflow())
    }

    /// Returns `true` when any non-Window-Fan, non-tooltip popover (context menu, Control Center,
    /// Downloads Stack, etc.) is currently open.
    #[allow(dead_code)]
    pub fn is_non_fan_popover_open(&self) -> bool {
        self.active_source
            .as_ref()
            .is_some_and(|s| !s.is_window_fan() && !s.is_tooltip())
    }

    /// Returns the monitor metrics associated with the currently open popover, if any.
    pub fn active_monitor_metrics(&self) -> Option<MonitorMetrics> {
        self.last_monitor_ctx.map(|c| c.monitor)
    }

    #[inline]
    pub(crate) fn last_anchor(&self) -> Option<PopoverAnchor> {
        self.last_anchor
    }

    #[inline]
    pub(crate) fn last_monitor_ctx(&self) -> Option<PopoverMonitorContext> {
        self.last_monitor_ctx
    }

    /// Returns the `HMONITOR` handle associated with the currently open popover, if any.
    pub fn active_monitor_id(&self) -> Option<isize> {
        self.last_monitor_ctx
            .map(|c| c.monitor_id)
            .filter(|&id| id != 0)
    }

    /// Closes the popover only when it is currently displaying a [`ActivePopoverSource::DockWindowFan`].
    #[allow(dead_code)]
    pub fn close_window_fan_only(&mut self, runtime: &crate::state::ShellRuntime) {
        if self.is_window_fan_open() {
            self.close(runtime);
        }
    }

    /// Closes the popover only when it is currently displaying [`ActivePopoverSource::TrayOverflow`].
    pub fn close_tray_overflow_only(&mut self, runtime: &crate::state::ShellRuntime) {
        if self.is_tray_overflow_open() {
            self.close(runtime);
        }
    }

    /// Returns the active MenuBar trigger kind if a MenuBar dropdown / Control Center / About PC
    /// popover is currently open (returns `None` for Dock popovers and tray tooltips).
    pub fn active_menubar_trigger(&self) -> Option<MenuBarTriggerKind> {
        self.active_source
            .as_ref()
            .and_then(ActivePopoverSource::menubar_trigger_kind)
    }

    pub fn launcher_hotkey_label(&self) -> &str {
        &self.launcher_hotkey_label
    }

    /// Temporarily forces `OutsideClickDismissGuard` paused (e.g. during cross-window widget
    /// drag-out or while a native modal folder picker dialog is open).
    pub fn set_dismiss_guard_override(&mut self, paused: bool, runtime: &crate::state::ShellRuntime) {
        self.pause_dismiss_guard_override = paused;
        self.sync_dismiss_guard_paused(runtime);
    }

    /// Records that `OutsideClickDismissGuard` just dismissed an open MenuBar popover via a
    /// mouse click so a racing `WM_LBUTTONDOWN` on the same MenuBar trigger milliseconds later
    /// does not immediately re-open it.
    pub(crate) fn record_outside_menubar_dismiss(&mut self, kind: MenuBarTriggerKind) {
        let now = Instant::now();
        self.last_outside_menubar_dismiss = Some((kind, now));
        *self
            .outside_dismiss_sync
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((kind, now));
    }

    /// Consumes a recent (`<= 260 ms`) outside-click dismiss for `kind` (checking both the
    /// UI-thread slot and the synchronous hook-thread slot), returning `true` when an arriving
    /// `WM_LBUTTONDOWN` on the same MenuBar trigger belongs to that closing click.
    pub(crate) fn take_recent_outside_dismiss_for(&mut self, kind: MenuBarTriggerKind) -> bool {
        const OUTSIDE_DISMISS_REOPEN_GUARD_MS: u128 = 260;
        let ui_match = self.last_outside_menubar_dismiss.take().is_some_and(
            |(prev_kind, at)| prev_kind == kind && at.elapsed().as_millis() <= OUTSIDE_DISMISS_REOPEN_GUARD_MS,
        );
        let sync_match = {
            let mut slot = self
                .outside_dismiss_sync
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let matched = slot.is_some_and(|(prev_kind, at)| {
                prev_kind == kind && at.elapsed().as_millis() <= OUTSIDE_DISMISS_REOPEN_GUARD_MS
            });
            if matched || ui_match {
                *slot = None;
            }
            matched
        };
        ui_match || sync_match
    }

    /// Returns a cloned handle to the hook-thread outside-dismiss synchronization slot.
    pub(crate) fn outside_dismiss_sync_slot(&self) -> OutsideDismissSyncSlot {
        Arc::clone(&self.outside_dismiss_sync)
    }

    /// Returns whether a floating-panel `CenterMist` is currently deferred until Frame 0 presents.
    #[cfg(test)]
    pub(crate) fn has_pending_mist_reveal(&self) -> bool {
        self.pending_mist_reveal
    }

    #[cfg(test)]
    pub(crate) fn set_pending_mist_reveal_for_test(&mut self, pending: bool) {
        self.pending_mist_reveal = pending;
    }

    /// Returns `true` when physical screen coordinate `(sx, sy)` falls inside any open popover card.
    pub fn is_screen_point_inside_card(&self, sx: i32, sy: i32) -> bool {
        self.active_card_rects_px()
            .iter()
            .any(|r| sx >= r.left && sx < r.right && sy >= r.top && sy < r.bottom)
    }
}
