//! Non-activating, click-through overlay controller for the 4-sector radial quick menu.

use std::collections::HashMap;

use rune::{AppHandle, Pixels, WindowHandle};
use shell_compositor::{
    BackdropStyle, HostBackdropController, MonitorBoundsPx, RectPx, configure_hud_overlay_window,
    expand_card_rect_with_shadow_margin_px, get_hwnd_dpi_scale, get_monitor_info_for_point_px,
    hide_volume_hud_window, show_volume_hud_window, show_volume_hud_window_with_margin,
    sync_window_click_through_ex_style,
};
use shell_ui::{
    RADIAL_DIAMETER_DIP, RADIAL_OUTER_RADIUS_DIP, RADIAL_SHADOW_MARGIN_DIP, RadialMenuState,
    hit_test_radial_sector,
};

use crate::state::ShellRuntime;

use super::launch::{build_radial_slots, execute_radial_action, radial_custom_local_dir};

/// Computes the physical screen rect of the `256×256` radial disk centered on `(cursor_x, cursor_y)`
/// and clamped within the cursor's monitor bounds. Returns `(disk_rect_px, disk_center_px)`.
pub(crate) fn compute_radial_disk_rect_px(
    cursor_px: (i32, i32),
    monitor_bounds: MonitorBoundsPx,
    scale: f32,
) -> (RectPx, (i32, i32)) {
    let scale = scale.max(0.5);
    let diameter_px = (RADIAL_DIAMETER_DIP * scale).round().max(1.0) as i32;
    let margin_px = (12.0 * scale).round() as i32;

    let min_left = monitor_bounds.left + margin_px;
    let max_left = (monitor_bounds.right - margin_px - diameter_px).max(min_left);
    let min_top = monitor_bounds.top + margin_px;
    let max_top = (monitor_bounds.bottom - margin_px - diameter_px).max(min_top);

    let left = (cursor_px.0 - diameter_px / 2).clamp(min_left, max_left);
    let top = (cursor_px.1 - diameter_px / 2).clamp(min_top, max_top);
    let disk_rect = RectPx::new(left, top, left + diameter_px, top + diameter_px);
    let center = (left + diameter_px / 2, top + diameter_px / 2);
    (disk_rect, center)
}

/// Active hold-to-open radial menu tracking metadata.
#[derive(Debug, Clone, Copy)]
struct ActiveSession {
    disk_rect_px: RectPx,
    center_px: (i32, i32),
    scale: f32,
    active_sector: Option<usize>,
}

/// Host controller owning the windowless radial quick-menu surface, DComp circular HostBackdrop,
/// and active hold-and-release selection state.
pub struct RadialMenuController {
    handle: AppHandle<RadialMenuState>,
    window_handle: Option<WindowHandle>,
    hwnd: isize,
    backdrop: Option<HostBackdropController>,
    visible: bool,
    pending_show: bool,
    release_on_close: bool,
    session: Option<ActiveSession>,
    selected_slot_ids: [Option<String>; 4],
    icon_cache: HashMap<String, Option<Pixels>>,
}

impl RadialMenuController {
    pub fn new(handle: AppHandle<RadialMenuState>, release_on_close: bool) -> Self {
        Self {
            handle,
            window_handle: None,
            hwnd: 0,
            backdrop: None,
            visible: false,
            pending_show: false,
            release_on_close,
            session: None,
            selected_slot_ids: [None, None, None, None],
            icon_cache: HashMap::new(),
        }
    }

    #[allow(dead_code)]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn attach_hwnd(&mut self, handle: &WindowHandle, hwnd: isize, runtime: &ShellRuntime) {
        self.window_handle = Some(handle.clone());
        self.hwnd = hwnd;
        runtime.register_own_hwnd(hwnd);
        if let Err(err) = configure_hud_overlay_window(hwnd) {
            eprintln!("[shell-app] RadialMenu configure_hud_overlay_window failed: {err}");
        }
        match HostBackdropController::attach_with_style(hwnd, BackdropStyle::popover()) {
            Ok(mut controller) => {
                let _ = controller.hide();
                self.backdrop = Some(controller);
            }
            Err(err) => eprintln!("[shell-app] RadialMenu HostBackdropController failed: {err}"),
        }
        if self.pending_show && self.visible {
            self.pending_show = false;
            self.present_live(runtime.effective_reduce_transparency());
        } else {
            self.pending_show = false;
            self.visible = false;
            let _ = hide_volume_hud_window(hwnd, self.backdrop.as_mut());
            if self.release_on_close {
                self.handle.hide();
            }
        }
    }

    pub fn on_hwnd_released(&mut self, runtime: &ShellRuntime) {
        let old_hwnd = self.hwnd;
        self.backdrop = None;
        self.hwnd = 0;
        self.window_handle = None;
        self.visible = false;
        self.pending_show = false;
        if old_hwnd != 0 {
            runtime.unregister_own_hwnd(old_hwnd);
        }
    }

    /// Opens the radial menu centered at `cursor_px` and prepares sector hit-testing.
    pub fn open_at_cursor(&mut self, cursor_px: (i32, i32), runtime: &ShellRuntime) {
        let monitor = get_monitor_info_for_point_px(cursor_px);
        let scale = monitor.dpi_scale.max(0.5);
        let (disk_rect_px, center_px) =
            compute_radial_disk_rect_px(cursor_px, monitor.monitor_bounds_px, scale);

        let radial_cfg = runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .shortcuts
            .radial
            .clone();
        let locale = runtime.locale();
        let slots = build_radial_slots(&radial_cfg, locale, &mut self.icon_cache);
        self.selected_slot_ids = std::array::from_fn(|i| slots[i].as_ref().map(|s| s.id.clone()));

        let dark = runtime.effective_dark_theme();
        let rt_flag = runtime.effective_reduce_transparency();
        self.visible = true;
        self.session = Some(ActiveSession {
            disk_rect_px,
            center_px,
            scale,
            active_sector: None,
        });

        self.handle.update(move |state, _| {
            state.visible = true;
            state.dark = dark;
            state.reduce_transparency = rt_flag;
            state.locale = locale;
            state.active_sector = None;
            state.slots = slots;
        });

        let (outer_px, _) =
            expand_card_rect_with_shadow_margin_px(disk_rect_px, RADIAL_SHADOW_MARGIN_DIP, scale);
        if self.hwnd == 0 {
            if !self.release_on_close {
                return;
            }
            self.pending_show = true;
            self.handle.set_position((outer_px.left, outer_px.top));
            self.handle.show();
            return;
        }
        self.handle.show();
        self.present_live(rt_flag);
    }

    /// Updates the hovered sector based on live physical cursor coordinates `(cx, cy)`.
    pub fn update_cursor_px(&mut self, cursor_px: (i32, i32)) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let dx_dip = (cursor_px.0 - session.center_px.0) as f32 / session.scale;
        let dy_dip = (cursor_px.1 - session.center_px.1) as f32 / session.scale;
        let next = hit_test_radial_sector(dx_dip, dy_dip);
        if next != session.active_sector {
            session.active_sector = next;
            self.handle.update(move |state, _| {
                state.active_sector = next;
            });
        }
    }

    /// Closes the radial menu and launches the active sector's action if `commit` is `true`.
    pub fn finish(&mut self, commit: bool, runtime: &ShellRuntime) {
        let selected_action = if commit {
            self.session
                .and_then(|s| s.active_sector)
                .and_then(|idx| self.selected_slot_ids.get(idx).and_then(Clone::clone))
        } else {
            None
        };
        self.hide_surface();
        if let Some(action_id) = selected_action {
            if action_id == shell_win32::RADIAL_BUILTIN_EXPLORER
                && runtime.should_route_radial_explorer_to_files()
            {
                runtime.open_files(None);
                return;
            }
            if action_id == shell_win32::RADIAL_BUILTIN_SEARCH {
                runtime.open_search_window(None);
                return;
            }
            let (radial_cfg, intercept_taskmgr) = {
                let store = runtime
                    .stores.settings_store
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let prefs = &store.settings().preferences;
                let intercept =
                    prefs.nano_monitor.enabled && prefs.nano_monitor.intercept_radial_taskmgr;
                (prefs.shortcuts.radial.clone(), intercept)
            };
            if action_id == shell_win32::RADIAL_BUILTIN_TASKMGR && intercept_taskmgr {
                runtime.open_monitor_window(None);
                return;
            }
            if action_id == shell_win32::RADIAL_BUILTIN_ARCHIVE {
                if runtime.archive_preferences().enabled {
                    runtime.open_archive_hub();
                }
                return;
            }
            if action_id == shell_win32::RADIAL_BUILTIN_APPMGR {
                if runtime.appmgr_preferences().enabled {
                    runtime.open_app_manager_window(None, false);
                }
                return;
            }
            if runtime.files_preferences().enabled
                && let Some(dir) = radial_custom_local_dir(&action_id, &radial_cfg)
            {
                runtime.open_files(Some(dir));
                return;
            }
            execute_radial_action(action_id, radial_cfg);
        }
    }

    pub fn sync_reduce_transparency_backdrop(&mut self, reduce_transparency: bool) {
        if self.visible && self.hwnd != 0 {
            self.handle.update(move |state, _| {
                state.reduce_transparency = reduce_transparency;
            });
            self.present_live(reduce_transparency);
        }
    }

    fn hide_surface(&mut self) {
        if !self.visible && !self.pending_show {
            self.session = None;
            return;
        }
        self.visible = false;
        self.pending_show = false;
        self.session = None;
        if self.hwnd != 0 {
            let _ = hide_volume_hud_window(self.hwnd, self.backdrop.as_mut());
        }
        self.handle.update(|state, _| {
            state.visible = false;
            state.active_sector = None;
        });
        if self.release_on_close {
            self.handle.hide();
        }
    }

    fn present_live(&mut self, reduce_transparency: bool) {
        let Some(session) = self.session else {
            return;
        };
        if self.hwnd == 0 {
            return;
        }
        let scale = get_hwnd_dpi_scale(self.hwnd).max(0.5);
        let (outer_px, inner_client) = expand_card_rect_with_shadow_margin_px(
            session.disk_rect_px,
            RADIAL_SHADOW_MARGIN_DIP,
            scale,
        );
        let _ = sync_window_click_through_ex_style(self.hwnd, true);
        if let Some(wh) = &self.window_handle {
            let w_dip = (outer_px.width() as f32) / scale;
            let h_dip = (outer_px.height() as f32) / scale;
            wh.resize_instant((w_dip, h_dip));
            wh.set_position((outer_px.left, outer_px.top));
        }
        let mut hidden_backdrop = None;
        let active_backdrop = if reduce_transparency {
            if let Some(bd) = self.backdrop.as_mut() {
                let _ = bd.hide();
            }
            &mut hidden_backdrop
        } else {
            &mut self.backdrop
        };
        let show_res = if self.release_on_close {
            let card_offset_dip = (
                (inner_client.left as f32) / scale,
                (inner_client.top as f32) / scale,
            );
            show_volume_hud_window_with_margin(
                self.hwnd,
                active_backdrop,
                outer_px,
                card_offset_dip,
                (RADIAL_DIAMETER_DIP, RADIAL_DIAMETER_DIP),
                RADIAL_OUTER_RADIUS_DIP,
                scale,
            )
        } else {
            show_volume_hud_window(
                self.hwnd,
                session.disk_rect_px,
                RADIAL_OUTER_RADIUS_DIP,
                scale,
                active_backdrop.as_mut(),
            )
        };
        if let Err(err) = show_res {
            eprintln!("[shell-app] RadialMenu show failed: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_rect_clamps_within_monitor_bounds() {
        let bounds = MonitorBoundsPx {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let (rect, center) = compute_radial_disk_rect_px((5, 5), bounds, 1.0);
        assert!(rect.left >= 12);
        assert!(rect.top >= 12);
        assert_eq!(rect.width(), RADIAL_DIAMETER_DIP as i32);
        assert_eq!(center, (rect.left + rect.width() / 2, rect.top + rect.height() / 2));
    }
}
