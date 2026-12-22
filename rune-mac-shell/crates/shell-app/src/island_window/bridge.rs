//! Cross-window GPU Liquid Bridge coordination, magnetic edge dragging, and detached module
//! detach/merge/recall operations for [`NanoIslandController`].

use std::sync::{Arc, Mutex, Weak};

use shell_compositor::RectPx;
use shell_compositor::island_surface::{
    compute_bridge_canvas_rect_px, rect_edge_gap_dip, snap_point_to_edge,
};
use shell_ui::island::{
    ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP, IslandPhase,
};
use shell_win32::DetachedIslandSlot;

use crate::state::ShellRuntime;

use super::config::{compositor_align_to_pref, compositor_edge_to_dock_mode, prefs_to_ui_config};
use super::controller::NanoIslandController;
use super::detached_pool::clamp_detached_slots_for_topology;

/// Padding (DIP) around the tight union bridge canvas to hold liquid metaball shadow bloom.
const BRIDGE_CANVAS_PAD_DIP: f32 = 24.0;

/// Active cross-window detached drag session tracked by [`NanoIslandController`].
#[derive(Clone, Debug)]
pub(crate) struct BridgeSession {
    pub(crate) widget_id: String,
    pub(crate) bridging: bool,
    pub(crate) last_detached_rect_px: RectPx,
}

/// Outcome of a single [`NanoIslandController::begin_or_update_detached_drag`] step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BridgeDragOutcome {
    pub(crate) bridging: bool,
    pub(crate) same_monitor: bool,
    pub(crate) gap_dip: f32,
    pub(crate) canvas_rect_px: RectPx,
}

impl NanoIslandController {
    /// Coordinates cross-window detached drag proximity & GPU Liquid Bridge activation with strict
    /// `64 DIP` activate / `80 DIP` release hysteresis, same-monitor mixed-DPI guard, and immediate
    /// main-window contraction back to compact bounds when pulled apart (freeing bridge VRAM).
    pub(crate) fn begin_or_update_detached_drag(
        &mut self,
        widget_id: &str,
        cursor_px: (i32, i32),
        detached_size_px: (i32, i32),
        runtime: &ShellRuntime,
    ) -> BridgeDragOutcome {
        let w = detached_size_px.0.max(1);
        let h = detached_size_px.1.max(1);
        let detached_rect_px = RectPx::new(
            cursor_px.0 - w / 2,
            cursor_px.1 - h / 2,
            cursor_px.0 - w / 2 + w,
            cursor_px.1 - h / 2 + h,
        );
        let main_rect_px = self
            .last_compact_rect_px
            .or(self.last_window_rect_px)
            .unwrap_or_else(|| self.compute_main_rect_px(runtime, IslandPhase::Compact).0);
        let mon_bounds = self.active_monitor_bounds_px;
        let dpi = self.active_dpi_scale.max(0.5);
        let same_monitor = mon_bounds.contains(cursor_px.0, cursor_px.1);
        let gap_dip = if same_monitor {
            rect_edge_gap_dip(main_rect_px, detached_rect_px, dpi)
        } else {
            f32::INFINITY
        };

        let was_bridging = self
            .bridge_session
            .as_ref()
            .is_some_and(|s| s.widget_id.eq_ignore_ascii_case(widget_id) && s.bridging);
        let next_bridging = self.prefs.enable_liquid_bridge
            && same_monitor
            && if was_bridging {
                gap_dip <= ISLAND_BRIDGE_RELEASE_GAP_DIP
            } else {
                gap_dip <= ISLAND_BRIDGE_ACTIVATE_GAP_DIP
            };

        let pad_px = (BRIDGE_CANVAS_PAD_DIP * dpi).round() as i32;
        let bridge_canvas = if next_bridging {
            compute_bridge_canvas_rect_px(main_rect_px, detached_rect_px, mon_bounds, pad_px)
        } else {
            None
        };
        let active_bridging = bridge_canvas.is_some();

        let target_canvas_px = if let Some(canvas_px) = bridge_canvas {
            self.activate_bridge_canvas(widget_id, canvas_px, detached_rect_px, gap_dip, dpi);
            canvas_px
        } else {
            self.contract_bridge_if_needed(
                widget_id,
                detached_rect_px,
                main_rect_px,
                was_bridging,
                gap_dip,
                dpi,
            );
            main_rect_px
        };

        self.bridge_session = Some(BridgeSession {
            widget_id: widget_id.to_owned(),
            bridging: active_bridging,
            last_detached_rect_px: detached_rect_px,
        });

        BridgeDragOutcome {
            bridging: active_bridging,
            same_monitor,
            gap_dip,
            canvas_rect_px: target_canvas_px,
        }
    }

    fn activate_bridge_canvas(
        &mut self,
        widget_id: &str,
        canvas_px: RectPx,
        detached_rect_px: RectPx,
        gap_dip: f32,
        dpi: f32,
    ) {
        self.detached_pool.set_window_hidden_for_bridge(widget_id, true);
        self.apply_main_bounds_px(canvas_px, true);
        let local_det_dip = [
            (detached_rect_px.left - canvas_px.left) as f32 / dpi,
            (detached_rect_px.top - canvas_px.top) as f32 / dpi,
            detached_rect_px.width() as f32 / dpi,
            detached_rect_px.height() as f32 / dpi,
        ];
        let canvas_dip = (
            canvas_px.width() as f32 / dpi,
            canvas_px.height() as f32 / dpi,
        );
        let wid = widget_id.to_owned();
        if let Some(h_app) = &self.island_handle {
            h_app.update(move |st, _| {
                st.canvas_size_dip = canvas_dip;
                if st.bridge_drag.is_none() {
                    st.begin_detach_drag(wid, local_det_dip);
                }
                st.update_bridge_proximity(local_det_dip, gap_dip);
            });
        }
    }

    fn contract_bridge_if_needed(
        &mut self,
        widget_id: &str,
        detached_rect_px: RectPx,
        main_rect_px: RectPx,
        was_bridging: bool,
        gap_dip: f32,
        dpi: f32,
    ) {
        self.detached_pool
            .move_detached_window_px(widget_id, detached_rect_px);
        self.detached_pool
            .set_window_hidden_for_bridge(widget_id, false);
        if was_bridging {
            self.apply_main_bounds_px(main_rect_px, true);
            let main_dip = (
                main_rect_px.width() as f32 / dpi,
                main_rect_px.height() as f32 / dpi,
            );
            if let Some(h_app) = &self.island_handle {
                h_app.update(move |st, _| {
                    st.canvas_size_dip = main_dip;
                    st.update_bridge_proximity([0.0; 4], gap_dip);
                });
            }
        }
    }

    /// Completes an active detached drag. Returns `true` when merged back into the main island.
    pub(crate) fn finish_detached_drag(
        &mut self,
        widget_id: &str,
        runtime: &ShellRuntime,
    ) -> bool {
        let session = self.bridge_session.take();
        let merged = session
            .as_ref()
            .is_some_and(|s| s.widget_id.eq_ignore_ascii_case(widget_id) && s.bridging);

        if merged {
            self.merge_detached_module_back(widget_id, runtime);
        } else {
            self.detached_pool
                .set_window_hidden_for_bridge(widget_id, false);
            if let Some(sess) = session {
                let dpi = self.active_dpi_scale.max(0.5);
                let x_dip = (sess.last_detached_rect_px.left as f32 / dpi).round() as i32;
                let y_dip = (sess.last_detached_rect_px.top as f32 / dpi).round() as i32;
                let scale_pct = self.effective_scale_percent();
                let wid = widget_id.to_owned();
                let _ = runtime.commit_settings(|cfg| {
                    let slots = &mut cfg.preferences.island.detached_plugins;
                    if let Some(existing) = slots
                        .iter_mut()
                        .find(|s| s.widget_id.eq_ignore_ascii_case(&wid))
                    {
                        existing.x_dip = x_dip;
                        existing.y_dip = y_dip;
                    } else {
                        slots.push(DetachedIslandSlot {
                            widget_id: wid,
                            monitor_id: "PRIMARY".to_owned(),
                            x_dip,
                            y_dip,
                            scale_percent: scale_pct,
                            pinned: false,
                        });
                    }
                });
            }
            if let Some(h) = &self.island_handle {
                h.update(|st, _| {
                    let _ = st.finish_detach_drag();
                });
            }
            self.reposition_main_window(runtime, true);
        }
        merged
    }

    /// Merges `widget_id` back into the main island, closes its detached window, persists settings,
    /// and contracts the main window back to tight compact bounds.
    pub(crate) fn merge_detached_module_back(&mut self, widget_id: &str, runtime: &ShellRuntime) {
        self.detached_pool.close_slot(widget_id, runtime);
        let wid = widget_id.to_owned();
        self.prefs
            .detached_plugins
            .retain(|s| !s.widget_id.eq_ignore_ascii_case(&wid));
        if !self
            .prefs
            .mounted_plugins
            .iter()
            .any(|id| id.eq_ignore_ascii_case(&wid))
        {
            self.prefs.mounted_plugins.push(wid.clone());
        }
        let _ = runtime.commit_settings(|cfg| {
            let island = &mut cfg.preferences.island;
            island
                .detached_plugins
                .retain(|s| !s.widget_id.eq_ignore_ascii_case(&wid));
            if !island
                .mounted_plugins
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&wid))
            {
                island.mounted_plugins.push(wid);
            }
        });
        if let Some(h) = &self.island_handle {
            h.update(|st, _| {
                let _ = st.finish_detach_drag();
            });
        }
        self.sync_widget_trees(runtime);
        self.reposition_main_window(runtime, true);
        runtime.refresh_settings_window();
    }

    /// Detaches `widget_id` from the main island into a standalone floating window at `pos_dip`.
    pub(crate) fn detach_module_from_main(
        &mut self,
        widget_id: &str,
        pos_dip: [f32; 2],
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let slot = DetachedIslandSlot {
            widget_id: widget_id.to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: pos_dip[0].round() as i32,
            y_dip: pos_dip[1].round() as i32,
            scale_percent: self.effective_scale_percent(),
            pinned: false,
        };
        if !self
            .prefs
            .detached_plugins
            .iter()
            .any(|s| s.widget_id.eq_ignore_ascii_case(widget_id))
        {
            self.prefs.detached_plugins.push(slot);
        }
        let topo = runtime.current_monitor_topology();
        let _ = clamp_detached_slots_for_topology(&mut self.prefs, &topo);
        let detached_snapshot = self.prefs.detached_plugins.clone();
        let _ = runtime.commit_settings(|cfg| {
            cfg.preferences.island.detached_plugins = detached_snapshot;
        });
        self.detached_pool.reconcile_slots(
            &self.prefs.detached_plugins,
            self.current_appearance(),
            self.is_headless,
            runtime,
            self_weak,
        );
        self.reposition_main_window(runtime, true);
        runtime.refresh_settings_window();
    }

    /// Recalls all detached floating islands back into the main island and persists settings.
    pub(crate) fn recall_all_detached(&mut self, runtime: &ShellRuntime) {
        self.bridge_session = None;
        self.detached_pool.close_all(runtime);
        for slot in self.prefs.detached_plugins.drain(..) {
            if !slot.widget_id.is_empty()
                && !self
                    .prefs
                    .mounted_plugins
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&slot.widget_id))
            {
                self.prefs.mounted_plugins.push(slot.widget_id);
            }
        }
        let mounted = self.prefs.mounted_plugins.clone();
        let _ = runtime.commit_settings(|cfg| {
            cfg.preferences.island.detached_plugins.clear();
            cfg.preferences.island.mounted_plugins = mounted;
        });
        if self.prefs.enabled {
            self.sync_widget_trees(runtime);
            self.reposition_main_window(runtime, true);
        }
        runtime.refresh_settings_window();
    }

    /// Snaps the main island to the closest monitor edge during magnetic drag repositioning.
    pub(crate) fn handle_drag_main_island(
        &mut self,
        cursor_px: (i32, i32),
        runtime: &ShellRuntime,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let threshold_px = (64.0 * self.active_dpi_scale.max(0.5)).round() as i32;
        let Some((edge, align)) =
            snap_point_to_edge(cursor_px, self.active_monitor_bounds_px, threshold_px)
        else {
            return;
        };
        let next_mode = compositor_edge_to_dock_mode(edge);
        let next_align = compositor_align_to_pref(align);
        if self.prefs.dock_mode == next_mode && self.prefs.horizontal_align == next_align {
            return;
        }
        self.prefs.dock_mode = next_mode;
        self.prefs.horizontal_align = next_align;
        let _ = runtime.commit_settings(|cfg| {
            cfg.preferences.island.dock_mode = next_mode;
            cfg.preferences.island.horizontal_align = next_align;
        });
        let ui_cfg = prefs_to_ui_config(&self.prefs);
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.config = ui_cfg);
        }
        self.reposition_main_window(runtime, true);
        runtime.refresh_settings_window();
    }
}
