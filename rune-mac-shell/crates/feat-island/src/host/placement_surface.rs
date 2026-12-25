//! Win32 surface attachment, OLE drag-and-drop registration, display/OLED/screenshot-yield
//! handlers, and show/hide operations for [`NanoIslandController`].

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rune::WindowHandle;
use shell_compositor::island_surface::IslandSurfaceController;
use shell_win32::{
    DropTargetEvent, DropTargetHandler, DropZoneEffect, OleDropTargetGuard, log_warn,
};

use crate::ui::{IslandPhase, IslandStyleMode};

use super::bridge_api::IslandHostBridge;
use super::config::island_backdrop_style;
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

    /// Installs or revokes the Windows OLE `IDropTarget` (`OleDropTargetGuard`) on the main
    /// NanoIsland HWND, falling back to `WM_DROPFILES` if OLE registration fails.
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
    pub(crate) fn on_hwnd_released(&mut self, host: &dyn IslandHostBridge) {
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
    pub(crate) fn on_cursor_monitor_changed(&mut self, host: &dyn IslandHostBridge) {
        if !self.prefs.enabled
            || self.prefs.monitor_policy != 1
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
            || !self.should_be_visible()
        {
            return;
        }
        if let Some(desc) = self.resolve_target_monitor(host)
            && desc.hmonitor != self.active_monitor_hmon
        {
            self.reposition_main_window(host, true);
        }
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
    ) {
        if !self.prefs.enabled {
            return;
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
        if self.should_be_visible() {
            self.reposition_main_window(host.as_ref(), true);
        }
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
