//! Dynamic pool of standalone detached floating NanoIsland windows (`rune::open_window`),
//! monitor-topology work-area clamping, bridge visibility handoff, and recall-all teardown.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use rune::{App, AppHandle, AppSpec, WindowHandle, WindowSpec};
use shell_compositor::island_surface::IslandSurfaceController;
use shell_compositor::{BackdropRegion, RectPx};
use shell_ui::UiLocale;
use shell_ui::island::{
    DetachedIslandCallbacks, DetachedIslandState, ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP,
    IslandStyleMode, detached_island_window_view,
};
use shell_widget_ir::WidgetSize;
use shell_win32::{
    DetachedIslandSlot, MonitorTopology, NanoIslandPreferences, get_cursor_pos_px, log_warn,
};

use crate::app::bootstrap::{extract_win32_hwnd, shell_overlay_window_options};
use crate::state::ShellRuntime;

use super::config::{island_backdrop_style, should_enable_island_backdrop};
use super::controller::NanoIslandController;
use super::data_bridge::{dispatch_island_widget_action, plugin_metadata};

/// Appearance snapshot propagated to detached floating island windows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DetachedAppearance {
    pub(crate) style_mode: IslandStyleMode,
    pub(crate) locale: UiLocale,
    pub(crate) dark_mode: bool,
    pub(crate) reduce_transparency: bool,
    pub(crate) reduce_motion: bool,
    pub(crate) blur_percent: u32,
}

pub(crate) struct DetachedWindowEntry {
    pub(crate) slot: DetachedIslandSlot,
    pub(crate) app_handle: Option<AppHandle<DetachedIslandState>>,
    pub(crate) window_handle: Option<WindowHandle>,
    pub(crate) surface: Arc<Mutex<Option<IslandSurfaceController>>>,
    pub(crate) hwnd: Arc<std::sync::atomic::AtomicIsize>,
    pub(crate) hidden_for_bridge: bool,
    pub(crate) dpi_scale: f32,
    pub(crate) last_rect_px: RectPx,
}

impl DetachedWindowEntry {
    fn current_hwnd(&self) -> isize {
        self.hwnd.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Manages all currently detached standalone floating NanoIsland windows.
#[derive(Default)]
pub(crate) struct DetachedIslandPool {
    entries: HashMap<String, DetachedWindowEntry>,
}

/// Converts a live [`MonitorTopology`] into `(monitor_id, work_area_dip)` pairs for clamping.
pub(crate) fn topology_work_areas_dip(topology: &MonitorTopology) -> Vec<(String, [i32; 4])> {
    topology
        .monitors()
        .iter()
        .enumerate()
        .map(|(idx, desc)| {
            let scale = desc.metrics.scale.max(0.5);
            let id = if desc.is_primary {
                "PRIMARY".to_owned()
            } else {
                format!("DISPLAY_{}_{}", idx + 1, desc.hmonitor)
            };
            let (l, t, r, b) = desc.work_rect_px();
            let rect_dip = [
                (l as f32 / scale).round() as i32,
                (t as f32 / scale).round() as i32,
                (r as f32 / scale).round() as i32,
                (b as f32 / scale).round() as i32,
            ];
            (id, rect_dip)
        })
        .collect()
}

/// Clamps all persisted detached slots into visible monitor work areas and returns `true` if any
/// slot moved or changed monitor assignment.
pub(crate) fn clamp_detached_slots_for_topology(
    prefs: &mut NanoIslandPreferences,
    topology: &MonitorTopology,
) -> bool {
    let areas = topology_work_areas_dip(topology);
    let scale = prefs.scale_percent.clamp(80, 140) as f32 / 100.0;
    let slot_w = (ISLAND_DETACHED_W_DIP * scale).round() as i32;
    let slot_h = (ISLAND_DETACHED_H_DIP * scale).round() as i32;
    prefs.clamp_detached_slots_to_work_areas(&areas, slot_w, slot_h)
}

fn slot_rect_px(slot: &DetachedIslandSlot, dpi_scale: f32) -> RectPx {
    let s = dpi_scale.max(0.5);
    let ui_scale = slot.scale_percent.clamp(80, 140) as f32 / 100.0;
    let w_px = (ISLAND_DETACHED_W_DIP * ui_scale * s).round().max(1.0) as i32;
    let h_px = (ISLAND_DETACHED_H_DIP * ui_scale * s).round().max(1.0) as i32;
    let x_px = (slot.x_dip as f32 * s).round() as i32;
    let y_px = (slot.y_dip as f32 * s).round() as i32;
    RectPx::new(x_px, y_px, x_px + w_px, y_px + h_px)
}

impl DetachedIslandPool {
    /// Returns the number of active detached entries in the pool.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns all currently attached Win32 HWNDs across detached floating windows.
    pub(crate) fn all_hwnds(&self) -> Vec<isize> {
        self.entries
            .values()
            .filter_map(|e| {
                let h = e.current_hwnd();
                (h != 0).then_some(h)
            })
            .collect()
    }

    /// Reconciles live detached windows against `slots` (opening missing windows in live mode,
    /// updating existing ones, and closing removed ones).
    pub(crate) fn reconcile_slots(
        &mut self,
        slots: &[DetachedIslandSlot],
        appearance: DetachedAppearance,
        is_headless: bool,
        runtime: &Arc<ShellRuntime>,
        controller_weak: &Weak<Mutex<NanoIslandController>>,
    ) {
        let wanted: Vec<String> = slots
            .iter()
            .map(|s| s.widget_id.to_ascii_lowercase())
            .collect();
        let stale: Vec<String> = self
            .entries
            .keys()
            .filter(|k| !wanted.contains(k))
            .cloned()
            .collect();
        for key in stale {
            self.close_slot_key(&key, runtime);
        }

        let primary_scale = (runtime.current_layout().scale as f32).max(0.5);
        for slot in slots {
            let key = slot.widget_id.to_ascii_lowercase();
            let rect_px = slot_rect_px(slot, primary_scale);
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.slot = slot.clone();
                entry.dpi_scale = primary_scale;
                entry.last_rect_px = rect_px;
                Self::push_state_update(entry, appearance, runtime);
                if !entry.hidden_for_bridge
                    && let Ok(surf_guard) = entry.surface.lock()
                    && let Some(surf) = surf_guard.as_ref()
                {
                    let _ = surf.set_bounds_px(rect_px, true);
                }
                continue;
            }
            let entry = self.spawn_detached_entry(
                slot,
                rect_px,
                primary_scale,
                appearance,
                is_headless,
                runtime,
                controller_weak,
            );
            self.entries.insert(key, entry);
        }
    }

    fn push_state_update(
        entry: &DetachedWindowEntry,
        appearance: DetachedAppearance,
        runtime: &ShellRuntime,
    ) {
        let Some(handle) = &entry.app_handle else {
            return;
        };
        let (title, summary, accent_rgb) = plugin_metadata(&entry.slot.widget_id, appearance.locale);
        let tree = crate::widgets::resolve_widgets_controller(runtime).and_then(|ctrl_arc| {
            ctrl_arc
                .try_lock()
                .ok()
                .and_then(|c| {
                    c.resolve_island_plugin_tree(
                        &entry.slot.widget_id,
                        WidgetSize::IslandDetached,
                        appearance.locale,
                    )
                })
        });
        let scale_percent = entry.slot.scale_percent;
        let pinned = entry.slot.pinned;
        handle.update(move |st, _| {
            st.title = title;
            st.summary = summary;
            st.accent_rgb = accent_rgb;
            st.style_mode = appearance.style_mode;
            st.locale = appearance.locale;
            st.dark_mode = appearance.dark_mode;
            st.reduce_transparency = appearance.reduce_transparency;
            st.reduce_motion = appearance.reduce_motion;
            st.scale_percent = scale_percent;
            st.pinned = pinned;
            st.tree = tree;
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_detached_entry(
        &self,
        slot: &DetachedIslandSlot,
        rect_px: RectPx,
        dpi_scale: f32,
        appearance: DetachedAppearance,
        is_headless: bool,
        runtime: &Arc<ShellRuntime>,
        controller_weak: &Weak<Mutex<NanoIslandController>>,
    ) -> DetachedWindowEntry {
        let surface_slot: Arc<Mutex<Option<IslandSurfaceController>>> = Arc::new(Mutex::new(None));
        let hwnd_atom = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        if is_headless {
            return DetachedWindowEntry {
                slot: slot.clone(),
                app_handle: None,
                window_handle: None,
                surface: surface_slot,
                hwnd: hwnd_atom,
                hidden_for_bridge: false,
                dpi_scale,
                last_rect_px: rect_px,
            };
        }

        let (title, summary, accent_rgb) = plugin_metadata(&slot.widget_id, appearance.locale);
        let mut initial = DetachedIslandState::new(slot.widget_id.clone(), title);
        initial.summary = summary;
        initial.accent_rgb = accent_rgb;
        initial.style_mode = appearance.style_mode;
        initial.locale = appearance.locale;
        initial.dark_mode = appearance.dark_mode;
        initial.reduce_transparency = appearance.reduce_transparency;
        initial.reduce_motion = appearance.reduce_motion;
        initial.pinned = slot.pinned;
        initial.scale_percent = slot.scale_percent;
        initial.callbacks = build_detached_callbacks(runtime, controller_weak);

        let size_dip = initial.size_dip();
        let spec = AppSpec::new(
            "Rune NanoIsland Detached",
            size_dip,
            move || DetachedIslandState::new("", ""),
            detached_island_window_view,
        );
        let surf_on_win = Arc::clone(&surface_slot);
        let hwnd_on_win = Arc::clone(&hwnd_atom);
        let rt_on_win = Arc::downgrade(runtime);
        let style_on_win = island_backdrop_style(appearance.blur_percent, appearance.style_mode);
        let bd_enabled = should_enable_island_backdrop(
            appearance.style_mode,
            appearance.reduce_transparency,
        );
        let surf_drawn = Arc::clone(&surface_slot);
        let surf_rel = Arc::clone(&surface_slot);
        let hwnd_rel = Arc::clone(&hwnd_atom);
        let rt_rel = Arc::downgrade(runtime);

        let app = App::new(spec)
            .compositor(macos_optical::OpticalCompositor::new())
            .frame_latency(1)
            .init(move || initial)
            .on_window(move |wh| {
                if let Some(hwnd) = extract_win32_hwnd(wh) {
                    hwnd_on_win.store(hwnd, std::sync::atomic::Ordering::Release);
                    if let Some(rt) = rt_on_win.upgrade() {
                        rt.register_own_hwnd(hwnd);
                    }
                    match IslandSurfaceController::attach(hwnd, style_on_win) {
                        Ok(mut surf) => {
                            surf.set_dpi_scale(dpi_scale);
                            let full_hit = RectPx::new(0, 0, rect_px.width(), rect_px.height());
                            surf.update_hit_regions(vec![full_hit]);
                            let _ = surf.set_bounds_px(rect_px, true);
                            let reg = BackdropRegion::new(0.0, 0.0, size_dip.0, size_dip.1, 20.0);
                            let _ = surf.sync_backdrop_regions(&[reg], style_on_win, bd_enabled);
                            if let Ok(mut g) = surf_on_win.lock() {
                                *g = Some(surf);
                            }
                        }
                        Err(err) => {
                            log_warn(format!("detached island attach failed: {err}"));
                        }
                    }
                }
            })
            .on_frame_drawn(move |rt_frame| {
                let st = &rt_frame.state;
                let (w, h) = st.size_dip();
                let enable_bd =
                    should_enable_island_backdrop(st.style_mode, st.reduce_transparency);
                let style = island_backdrop_style(appearance.blur_percent, st.style_mode);
                if let Ok(mut g) = surf_drawn.try_lock()
                    && let Some(surf) = g.as_mut()
                {
                    let reg = BackdropRegion::new(0.0, 0.0, w, h, 20.0);
                    let _ = surf.sync_backdrop_regions(&[reg], style, enable_bd);
                }
            })
            .on_window_released(move |_| {
                let old = hwnd_rel.swap(0, std::sync::atomic::Ordering::AcqRel);
                if let Ok(mut g) = surf_rel.lock() {
                    g.take();
                }
                if old != 0
                    && let Some(rt) = rt_rel.upgrade()
                {
                    rt.unregister_own_hwnd(old);
                }
            });
        let app_handle = app.handle();
        let win_key = format!("nano-island-detached-{}", slot.widget_id);
        let opts = shell_overlay_window_options(
            (rect_px.left, rect_px.top),
            Some((rect_px.width().max(1) as u32, rect_px.height().max(1) as u32)),
            true,
            true,
        );
        let win_spec = WindowSpec::from_app(win_key, app).options(opts);
        let window_handle = Some(rune::open_window(win_spec));
        DetachedWindowEntry {
            slot: slot.clone(),
            app_handle: Some(app_handle),
            window_handle,
            surface: surface_slot,
            hwnd: hwnd_atom,
            hidden_for_bridge: false,
            dpi_scale,
            last_rect_px: rect_px,
        }
    }

    /// Hides or restores a detached floating window during cross-window Liquid Bridge takeover.
    pub(crate) fn set_window_hidden_for_bridge(&mut self, widget_id: &str, hidden: bool) {
        let key = widget_id.to_ascii_lowercase();
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        if entry.hidden_for_bridge == hidden {
            return;
        }
        entry.hidden_for_bridge = hidden;
        if let Ok(mut g) = entry.surface.lock()
            && let Some(surf) = g.as_mut()
        {
            if hidden {
                let _ = surf.hide();
            } else {
                let _ = surf.set_bounds_px(entry.last_rect_px, true);
            }
        }
    }

    /// Moves a detached window to `rect_px` in physical screen coordinates.
    pub(crate) fn move_detached_window_px(&mut self, widget_id: &str, rect_px: RectPx) {
        let key = widget_id.to_ascii_lowercase();
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        entry.last_rect_px = rect_px;
        let s = entry.dpi_scale.max(0.5);
        entry.slot.x_dip = (rect_px.left as f32 / s).round() as i32;
        entry.slot.y_dip = (rect_px.top as f32 / s).round() as i32;
        if !entry.hidden_for_bridge
            && let Ok(g) = entry.surface.lock()
            && let Some(surf) = g.as_ref()
        {
            let _ = surf.set_bounds_px(rect_px, true);
        }
    }

    /// Applies fullscreen or ecology visibility suppression across all detached floating windows.
    pub(crate) fn set_suppressed(&mut self, suppressed: bool) {
        for entry in self.entries.values_mut() {
            if entry.hidden_for_bridge {
                continue;
            }
            if let Ok(mut g) = entry.surface.lock()
                && let Some(surf) = g.as_mut()
            {
                if suppressed {
                    let _ = surf.hide();
                } else {
                    let _ = surf.set_bounds_px(entry.last_rect_px, true);
                }
            }
        }
    }

    /// Yields or restores topmost Z-order across all detached floating windows during screenshots.
    pub(crate) fn apply_screenshot_yield(&self, yielded: bool, target: Option<isize>) {
        for entry in self.entries.values() {
            if let Ok(g) = entry.surface.lock()
                && let Some(surf) = g.as_ref()
                && surf.is_visible()
            {
                if yielded {
                    let _ = surf.yield_below_screenshot(target);
                } else {
                    let _ = surf.ensure_topmost();
                }
            }
        }
    }

    /// Closes a single detached floating window by `widget_id`.
    pub(crate) fn close_slot(&mut self, widget_id: &str, runtime: &ShellRuntime) {
        self.close_slot_key(&widget_id.to_ascii_lowercase(), runtime);
    }

    fn close_slot_key(&mut self, key: &str, runtime: &ShellRuntime) {
        if let Some(mut entry) = self.entries.remove(key) {
            if let Ok(mut g) = entry.surface.lock()
                && let Some(mut surf) = g.take()
            {
                let _ = surf.hide();
            }
            let hwnd = entry.hwnd.swap(0, std::sync::atomic::Ordering::AcqRel);
            if hwnd != 0 {
                runtime.unregister_own_hwnd(hwnd);
            }
            if let Some(wh) = entry.window_handle.take() {
                wh.close();
            }
        }
    }

    /// Closes every detached floating window cleanly.
    pub(crate) fn close_all(&mut self, runtime: &ShellRuntime) {
        let keys: Vec<String> = self.entries.keys().cloned().collect();
        for key in keys {
            self.close_slot_key(&key, runtime);
        }
    }
}

fn build_detached_callbacks(
    runtime: &Arc<ShellRuntime>,
    controller_weak: &Weak<Mutex<NanoIslandController>>,
) -> DetachedIslandCallbacks {
    let rt_merge = Arc::downgrade(runtime);
    let ctrl_merge = Weak::clone(controller_weak);
    let on_merge_back = Arc::new(move |widget_id: String| {
        if let (Some(rt), Some(ctrl_arc)) = (rt_merge.upgrade(), ctrl_merge.upgrade())
            && let Ok(mut ctrl) = ctrl_arc.lock()
        {
            ctrl.merge_detached_module_back(&widget_id, &rt);
        }
    });

    let rt_pin = Arc::downgrade(runtime);
    let on_toggle_pin = Arc::new(move |widget_id: String, pinned: bool| {
        if let Some(rt) = rt_pin.upgrade() {
            let _ = rt.commit_settings(|cfg| {
                if let Some(slot) = cfg
                    .preferences
                    .island
                    .detached_plugins
                    .iter_mut()
                    .find(|s| s.widget_id.eq_ignore_ascii_case(&widget_id))
                {
                    slot.pinned = pinned;
                }
            });
        }
    });

    let rt_drag = Arc::downgrade(runtime);
    let ctrl_drag = Weak::clone(controller_weak);
    let on_drag_delta = Arc::new(move |widget_id: String, _delta: [f32; 2]| {
        let Some(cursor_px) = get_cursor_pos_px() else {
            return;
        };
        if let (Some(rt), Some(ctrl_arc)) = (rt_drag.upgrade(), ctrl_drag.upgrade())
            && let Ok(mut ctrl) = ctrl_arc.lock()
        {
            if !shell_compositor::is_left_mouse_button_down() {
                let _ = ctrl.finish_detached_drag(&widget_id, &rt);
            } else {
                let size_px = ctrl.detached_size_px();
                ctrl.begin_or_update_detached_drag(&widget_id, cursor_px, size_px, &rt);
            }
        }
    });

    let rt_act = Arc::downgrade(runtime);
    let on_widget_action = Arc::new(move |token| {
        if let Some(rt) = rt_act.upgrade() {
            dispatch_island_widget_action(token, &rt);
        }
    });

    DetachedIslandCallbacks {
        on_merge_back: Some(on_merge_back),
        on_toggle_pin: Some(on_toggle_pin),
        on_drag_delta: Some(on_drag_delta),
        on_widget_action: Some(on_widget_action),
    }
}
