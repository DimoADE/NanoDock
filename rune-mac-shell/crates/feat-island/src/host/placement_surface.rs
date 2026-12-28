//! Win32 surface attachment, OLE drag-and-drop registration, display/OLED/screenshot-yield
//! handlers, and show/hide operations for [`NanoIslandController`].

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rune::WindowHandle;
use shell_compositor::island_surface::IslandSurfaceController;
use shell_win32::log_warn;

use crate::ui::{IslandPhase, IslandStyleMode};

use super::bridge_api::IslandHostBridge;
use super::config::{
    island_backdrop_style, should_edge_hide_island_for_ecology, should_suppress_island_for_ecology,
};
use super::controller::NanoIslandController;
use super::detached_pool::clamp_detached_slots_for_topology;
use super::placement::{MainWindowOp, register_live_hwnd, unregister_live_hwnd};

impl NanoIslandController {
    /// Attaches [`IslandSurfaceController`] on the newly created Rune windowless HWND.
    pub(crate) fn attach_hwnd(
        &mut self,
        handle: &WindowHandle,
        hwnd: isize,
        host: &Arc<dyn IslandHostBridge>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            self.pending_show = false;
            return MainWindowOp::Hide;
        }
        self.window_handle = Some(handle.clone());
        host.set_island_hwnd(hwnd);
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
                let host_cancel = Arc::clone(host);
                let ctrl_cancel = Weak::clone(self_weak);
                surf.set_drag_cancel_hook(Some(Arc::new(move |_reason| {
                    if let Some(ctrl_arc) = ctrl_cancel.upgrade() {
                        let host_ui = Arc::clone(&host_cancel);
                        host_cancel.run_on_ui_thread(Box::new(move || {
                            if let Ok(mut ctrl) = ctrl_arc.lock() {
                                ctrl.abort_active_bridge_and_drag(host_ui.as_ref());
                            }
                        }));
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
            self.reposition_main_window(host.as_ref(), true);
            MainWindowOp::None
        } else {
            self.hide_main_surface(false)
        }
    }

    /// Cleans up [`IslandSurfaceController`] and unregisters own HWND when Rune releases it.
    pub(crate) fn on_hwnd_released(&mut self, host: &dyn IslandHostBridge) {
        if let Some(capture) = self.capture.as_mut() {
            capture.stop();
        }
        self.ole_drop_target = None;
        if let Some(surface) = self.surface.take() {
            let old_hwnd = surface.hwnd();
            drop(surface);
            if old_hwnd != 0 {
                unregister_live_hwnd(&self.live_hwnds, old_hwnd);
                host.set_island_hwnd(0);
                host.unregister_own_hwnd(old_hwnd);
            }
        }
        self.window_handle = None;
        self.clear_compact_idle_state();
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
            host.sync_menubar_avoidance(None);
        }
    }

    /// Resolves the active `HMONITOR` used for per-monitor ecology checks, seeding
    /// `active_monitor_hmon` when uninitialized or when the target monitor switched.
    pub(super) fn resolve_ecology_target_monitor(&mut self, host: &dyn IslandHostBridge) -> isize {
        if let Some(desc) = self.resolve_target_monitor(host)
            && desc.hmonitor != 0
        {
            if self.active_monitor_hmon == 0
                || self.prefs.monitor_policy == 0
                || self.prefs.monitor_policy == 1
            {
                self.active_monitor_hmon = desc.hmonitor;
            }
            return desc.hmonitor;
        }
        self.active_monitor_hmon
    }

    /// Re-evaluates per-monitor fullscreen edge-hide and app-shielding suppression against the
    /// currently cached ecology snapshot for the active target monitor.
    pub(super) fn apply_ecology_for_active_monitor(
        &mut self,
        host: &dyn IslandHostBridge,
        monitor_changed: bool,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            return MainWindowOp::None;
        }
        let prev_monitor = self.active_monitor_hmon;
        let target_monitor = self.resolve_ecology_target_monitor(host);
        let moved = monitor_changed || (prev_monitor != 0 && prev_monitor != target_monitor);
        let quns = if self.is_headless { 5 } else { host.query_user_notification_state() };
        let fs_active =
            should_edge_hide_island_for_ecology(target_monitor, &self.last_ecology, quns);
        if fs_active != self.ecology_fullscreen_active {
            self.ecology_fullscreen_active = fs_active;
            if !fs_active
                && self.phase == IslandPhase::HiddenEdge
                && self.prefs.display_mode() == nano_config::IslandDisplayMode::HideInFullscreen
            {
                self.phase = IslandPhase::Compact;
                self.set_polled_cursor_inside(None);
            }
            if let Some(h) = &self.island_handle {
                h.update(move |st, tx| {
                    if st.set_ecology_fullscreen_active(fs_active) {
                        tx.wake_after(Duration::ZERO);
                    }
                });
            }
        }
        let suppressed = should_suppress_island_for_ecology(
            &self.prefs,
            target_monitor,
            &self.last_ecology,
            quns,
        );
        if suppressed == self.ecology_suppressed {
            if moved && self.should_be_visible() {
                self.clear_compact_idle_state();
                return self.ensure_main_window_shown(host);
            }
            return MainWindowOp::None;
        }
        self.ecology_suppressed = suppressed;
        self.sync_shared_hud_visibility();
        if suppressed {
            self.abort_active_bridge_and_drag(host);
            self.detached_pool.set_suppressed(true);
            host.sync_menubar_avoidance(None);
            self.hide_main_surface(false)
        } else {
            self.detached_pool.set_suppressed(false);
            if self.should_be_visible() {
                self.clear_compact_idle_state();
                self.ensure_main_window_shown(host)
            } else {
                MainWindowOp::None
            }
        }
    }

    /// Repositions the main island onto the cursor's current monitor when Follow-Cursor policy is
    /// on, re-evaluating per-monitor fullscreen/shield suppression so moving off a fullscreen
    /// display restores the island immediately on the non-fullscreen display.
    pub(crate) fn on_cursor_monitor_changed(&mut self, host: &dyn IslandHostBridge) -> MainWindowOp {
        if !self.prefs.enabled
            || self.prefs.monitor_policy != 1
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
            || self.user_toggled_hidden
        {
            return MainWindowOp::None;
        }
        if let Some(desc) = self.resolve_target_monitor(host)
            && desc.hmonitor != self.active_monitor_hmon
        {
            self.active_monitor_hmon = desc.hmonitor;
            return self.apply_ecology_for_active_monitor(host, true);
        }
        MainWindowOp::None
    }

    /// Advances compact-mode OLED burn-in mitigation pixel shifting on the 1-minute timer tick.
    pub(crate) fn on_oled_shift_tick(&mut self, host: &dyn IslandHostBridge) {
        if !self.prefs.enabled
            || !self.prefs.oled_pixel_shift
            || self.phase != IslandPhase::Compact
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
            || !self.should_be_visible()
        {
            return;
        }
        self.reposition_main_window(host, true);
    }

    /// Applies screenshot yield (`yield_below_screenshot` / `ensure_topmost`) across main &
    /// detached island surfaces.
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
        host: &Arc<dyn IslandHostBridge>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            return MainWindowOp::None;
        }
        self.abort_active_bridge_and_drag(host.as_ref());
        let topo = host.current_monitor_topology();
        if clamp_detached_slots_for_topology(&mut self.prefs, &topo) {
            let clamped = self.prefs.detached_plugins.clone();
            let _ = host.commit_island_preferences(Box::new(move |island| {
                island.detached_plugins = clamped;
            }));
        }
        self.reconcile_detached_pool(host, self_weak);
        self.apply_ecology_for_active_monitor(host.as_ref(), true)
    }

    pub(super) fn ensure_main_window_shown(&mut self, host: &dyn IslandHostBridge) -> MainWindowOp {
        if !self.prefs.enabled {
            return MainWindowOp::None;
        }
        if self.surface.is_none() {
            let (rect_px, safe_width_dip, actually_flush) =
                self.compute_main_rect_px(host, self.phase);
            self.last_actually_flush = actually_flush;
            self.last_safe_width_dip = safe_width_dip;
            self.last_window_rect_px = Some(rect_px);
            self.pending_show = true;
            return MainWindowOp::ShowAt(rect_px.left, rect_px.top);
        }
        self.reposition_main_window(host, true);
        MainWindowOp::Show
    }

    pub(super) fn hide_main_surface(&mut self, release_gpu: bool) -> MainWindowOp {
        if let Some(capture) = self.capture.as_mut() {
            capture.stop();
        }
        self.pending_show = false;
        self.clear_compact_idle_state();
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

    use shell_compositor::RectPx;

    use super::*;
    use crate::host::bridge::BridgeSession;
    use crate::host::bridge_api::MockIslandHostBridge;
    use crate::host::placement::IslandFrameSnapshot;

    #[test]
    fn sync_frame_backdrop_handoff_timeout_restores_cursor_hit_cache_active_and_polled_inside() {
        let host = MockIslandHostBridge::new();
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
            can_shrink_compact: true,
            compact_size_dip: (260.0, 44.0),
            text_input_focused: false,
        };
        ctrl.sync_frame_backdrop(&snap, &host);

        assert!(ctrl.bridge_session.is_none());
        assert_eq!(ctrl.phase, IslandPhase::Compact);
        assert_eq!(ctrl.last_polled_cursor_inside, None);
        assert_eq!(polled_atom.load(Ordering::Acquire), 0);
        let cache = cache_handle.read().unwrap();
        assert!(cache.active);
        assert_eq!(cache.phase, IslandPhase::Compact);
    }
}
