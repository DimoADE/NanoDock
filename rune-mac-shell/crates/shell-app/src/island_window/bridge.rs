//! Cross-window GPU Liquid Bridge coordination, magnetic edge dragging, and detached module
//! detach/merge/recall operations for [`NanoIslandController`].

use std::sync::{Arc, Mutex, Weak};

use shell_compositor::RectPx;
use shell_compositor::island_surface::{
    IslandDockEdge, IslandHorizontalAlign, compute_bridge_canvas_rect_px, nearest_edge_for_point,
    rect_edge_gap_dip, snap_point_to_edge,
};
use shell_ui::island::{
    ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP, IslandDockMode, IslandDragPhase,
    IslandPhase,
};
use shell_win32::{DetachedIslandSlot, is_builtin_island_page_id};

use crate::state::ShellRuntime;

use super::config::{
    compositor_align_to_pref, compositor_edge_to_dock_mode, compute_static_bridge_envelope_px,
    prefs_to_ui_config, rect_encloses_with_pad,
};
use super::controller::NanoIslandController;
use super::detached_full_card::{
    clamp_bridge_envelope_with_pad_px, resolve_monitor_id_for_point_dip,
    upgrade_top_edge_for_menubar_fusion,
};
use super::detached_pool::{clamp_detached_slots_for_topology, full_card_detached_size_px};

/// Padding (DIP) around the union bridge canvas so EdgeNotch concave ears and drop shadows never
/// clip while bridging.
const BRIDGE_CANVAS_PAD_DIP: f32 = 36.0;
/// Resting separation gap (DIP) beyond the `80 DIP` bridge release threshold for animated detach.
const ANIMATED_DETACH_GAP_DIP: f32 = 104.0;

/// Active cross-window detached drag session tracked by [`NanoIslandController`].
#[derive(Clone, Debug)]
pub(crate) struct BridgeSession {
    pub(crate) widget_id: String,
    pub(crate) bridging: bool,
    pub(crate) last_detached_rect_px: RectPx,
    pub(crate) canvas_rect_px: Option<RectPx>,
    pub(crate) animated_handoff: bool,
    pub(crate) awaiting_detached_ready: bool,
    pub(crate) main_capsule_px: RectPx,
    /// True only when the main HWND had to be resized beyond its normal `fixed_canvas` to fit the
    /// bridge drag; when `false`, bridge entry/move/exit perform ZERO `SetWindowPos` / SwapChain rebuilds.
    pub(crate) canvas_expanded_for_bridge: bool,
    /// True after requesting bridge takeover until the main window's `.on_frame_drawn` confirms
    /// `has_bridge_drag == true`, ensuring two-phase zero-flicker cross-window handoff.
    pub(crate) pending_hide_detached: bool,
}

/// Live state tracked while the user drags the main NanoIsland capsule across screen edges.
#[derive(Clone, Copy, Debug)]
pub(super) struct MainIslandDragState {
    pub(super) grab_offset_px: (i32, i32),
    pub(super) window_size_px: (i32, i32),
    pub(super) snapped_on_edge: bool,
}

/// Outcome of a single [`NanoIslandController::begin_or_update_detached_drag`] step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BridgeDragOutcome {
    pub(crate) bridging: bool,
    pub(crate) same_monitor: bool,
    pub(crate) gap_dip: f32,
    pub(crate) canvas_rect_px: RectPx,
}

/// Computes `(origin_x_dip, origin_y_dip, center_x_dip, center_y_dip)` cleanly in logical DIPs
/// from a physical-pixel rectangle and monitor DPI scale.
#[inline]
pub(crate) fn rect_px_origin_and_center_dip(rect_px: RectPx, dpi: f32) -> (i32, i32, i32, i32) {
    let s = if dpi.is_finite() && dpi >= 0.5 { dpi } else { 1.0 };
    let x_dip = (rect_px.left as f32 / s).round() as i32;
    let y_dip = (rect_px.top as f32 / s).round() as i32;
    let center_x_dip = x_dip + (rect_px.width() as f32 / s / 2.0).round() as i32;
    let center_y_dip = y_dip + (rect_px.height() as f32 / s / 2.0).round() as i32;
    (x_dip, y_dip, center_x_dip, center_y_dip)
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
        let (left, top) = match self.detached_pool.drag_grab_offset_px(widget_id) {
            Some((ox, oy)) => (cursor_px.0 + ox, cursor_px.1 + oy),
            None => (cursor_px.0 - w / 2, cursor_px.1 - h / 2),
        };
        let detached_rect_px = RectPx::new(left, top, left + w, top + h);
        // Preserve the stationary compact main capsule screen rect across consecutive bridge move
        // frames (while `last_window_rect_px` is temporarily replaced by the union bridge canvas).
        let main_capsule_px = self
            .bridge_session
            .as_ref()
            .filter(|s| s.canvas_rect_px.is_some() && !s.main_capsule_px.is_empty())
            .map(|s| s.main_capsule_px)
            .unwrap_or_else(|| {
                self.main_capsule_screen_rect_px(IslandPhase::Compact)
                    .unwrap_or_else(|| {
                        let fixed = self.compute_main_rect_px(runtime, IslandPhase::Compact).0;
                        self.last_window_rect_px = Some(fixed);
                        self.main_capsule_screen_rect_px(IslandPhase::Compact)
                            .unwrap_or(fixed)
                    })
            });
        let mon_bounds = self.active_monitor_bounds_px;
        let dpi = self.active_dpi_scale.max(0.5);
        let same_monitor = mon_bounds.contains(cursor_px.0, cursor_px.1);
        let gap_dip = if same_monitor {
            rect_edge_gap_dip(main_capsule_px, detached_rect_px, dpi)
        } else {
            f32::INFINITY
        };

        let was_bridging = self
            .bridge_session
            .as_ref()
            .is_some_and(|s| s.widget_id.eq_ignore_ascii_case(widget_id) && s.bridging);
        let prev_expanded = self
            .bridge_session
            .as_ref()
            .is_some_and(|s| s.canvas_expanded_for_bridge);
        let prev_pending_hide = self
            .bridge_session
            .as_ref()
            .is_some_and(|s| s.widget_id.eq_ignore_ascii_case(widget_id) && s.pending_hide_detached);
        let next_bridging = self.prefs.enable_liquid_bridge
            && same_monitor
            && if was_bridging {
                gap_dip <= ISLAND_BRIDGE_RELEASE_GAP_DIP
            } else {
                gap_dip <= ISLAND_BRIDGE_ACTIVATE_GAP_DIP
            };

        let pad_px = (BRIDGE_CANVAS_PAD_DIP * dpi).round() as i32;
        let (bridge_canvas, canvas_expanded) = if next_bridging {
            self.resolve_bridge_canvas_px(
                main_capsule_px,
                detached_rect_px,
                mon_bounds,
                pad_px,
                dpi,
            )
            .map_or((None, false), |(rect, expanded)| (Some(rect), expanded))
        } else {
            (None, false)
        };
        let active_bridging = bridge_canvas.is_some();

        let (target_canvas_px, pending_hide_detached) = if let Some(canvas_px) = bridge_canvas {
            let defer_hide = !was_bridging && !self.is_headless;
            self.activate_bridge_canvas(
                widget_id,
                canvas_px,
                main_capsule_px,
                detached_rect_px,
                gap_dip,
                dpi,
                defer_hide || prev_pending_hide,
            );
            (canvas_px, defer_hide || prev_pending_hide)
        } else {
            self.contract_bridge_if_needed(
                widget_id,
                detached_rect_px,
                was_bridging,
                prev_expanded,
                runtime,
            );
            (self.last_window_rect_px.unwrap_or(main_capsule_px), false)
        };

        self.bridge_session = Some(BridgeSession {
            widget_id: widget_id.to_owned(),
            bridging: active_bridging,
            last_detached_rect_px: detached_rect_px,
            canvas_rect_px: bridge_canvas,
            animated_handoff: false,
            awaiting_detached_ready: false,
            main_capsule_px,
            canvas_expanded_for_bridge: active_bridging && canvas_expanded,
            pending_hide_detached,
        });
        self.sync_cursor_hit_cache_active();

        BridgeDragOutcome {
            bridging: active_bridging,
            same_monitor,
            gap_dip,
            canvas_rect_px: target_canvas_px,
        }
    }

    /// Selects a flicker-free bridge canvas:
    /// 1. Reuse the active session's frozen canvas whenever it still encloses `detached_rect_px`.
    /// 2. Compute the static envelope covering the full `80 DIP` release reach; reuse `fixed`
    ///    directly only when `fixed` already encloses the entire reach so mid-drag moves never
    ///    overflow `fixed` and trigger a mid-bridge SwapChain rebuild.
    fn resolve_bridge_canvas_px(
        &self,
        main_capsule_px: RectPx,
        detached_rect_px: RectPx,
        mon_bounds: RectPx,
        pad_px: i32,
        dpi: f32,
    ) -> Option<(RectPx, bool)> {
        if let Some(sess) = &self.bridge_session
            && let Some(existing) = sess.canvas_rect_px
            && rect_encloses_with_pad(existing, main_capsule_px, mon_bounds, pad_px)
            && rect_encloses_with_pad(existing, detached_rect_px, mon_bounds, pad_px)
        {
            return Some((existing, sess.canvas_expanded_for_bridge));
        }
        compute_static_bridge_envelope_px(
            main_capsule_px,
            detached_rect_px,
            self.last_window_rect_px,
            mon_bounds,
            ISLAND_BRIDGE_RELEASE_GAP_DIP,
            BRIDGE_CANVAS_PAD_DIP,
            dpi,
        )
        .map(|raw_env| {
            let env = clamp_bridge_envelope_with_pad_px(
                raw_env,
                main_capsule_px,
                detached_rect_px,
                mon_bounds,
                pad_px,
            );
            if let Some(fixed) = self.last_window_rect_px
                && !self
                    .bridge_session
                    .as_ref()
                    .is_some_and(|s| s.canvas_expanded_for_bridge)
                && fixed.left <= env.left
                && fixed.top <= env.top
                && fixed.right >= env.right
                && fixed.bottom >= env.bottom
            {
                return (fixed, false);
            }
            let expanded = self.last_window_rect_px != Some(env);
            (env, expanded)
        })
    }

    #[inline]
    fn anchored_main_capsule_dip(main_capsule_px: RectPx, canvas_px: RectPx, dpi: f32) -> [f32; 4] {
        [
            (main_capsule_px.left - canvas_px.left) as f32 / dpi,
            (main_capsule_px.top - canvas_px.top) as f32 / dpi,
            main_capsule_px.width() as f32 / dpi,
            main_capsule_px.height() as f32 / dpi,
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn activate_bridge_canvas(
        &mut self,
        widget_id: &str,
        canvas_px: RectPx,
        main_capsule_px: RectPx,
        detached_rect_px: RectPx,
        gap_dip: f32,
        dpi: f32,
        defer_hide_until_main_frame: bool,
    ) {
        self.detached_pool
            .move_detached_window_px(widget_id, detached_rect_px);
        if !defer_hide_until_main_frame {
            self.detached_pool
                .set_window_hidden_for_bridge(widget_id, true);
        }
        // Only issue `SetWindowPos` if the canvas bounds actually changed — reusing `fixed_canvas`
        // or the frozen static envelope guarantees ZERO per-frame SwapChain rebuilds.
        if self.last_window_rect_px != Some(canvas_px) {
            self.apply_main_bounds_px(canvas_px, true);
        }
        let local_main_dip = Self::anchored_main_capsule_dip(main_capsule_px, canvas_px, dpi);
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
            h_app.update(move |st, tx| {
                st.canvas_size_dip = canvas_dip;
                if st.bridge_drag.is_none() {
                    st.begin_detach_drag_anchored(wid, local_det_dip, Some(local_main_dip));
                } else {
                    st.set_bridge_main_rect(Some(local_main_dip));
                }
                st.update_bridge_proximity(local_det_dip, gap_dip);
                tx.wake_after(std::time::Duration::ZERO);
            });
        }
    }

    fn contract_bridge_if_needed(
        &mut self,
        widget_id: &str,
        detached_rect_px: RectPx,
        was_bridging: bool,
        was_canvas_expanded: bool,
        runtime: &ShellRuntime,
    ) {
        self.detached_pool
            .move_detached_window_px(widget_id, detached_rect_px);
        self.detached_pool
            .set_window_hidden_for_bridge(widget_id, false);
        if was_bridging {
            if let Some(h_app) = &self.island_handle {
                h_app.update(|st, tx| {
                    st.cancel_bridge_visual();
                    tx.wake_after(std::time::Duration::ZERO);
                });
            }
            self.phase = IslandPhase::Compact;
            if was_canvas_expanded {
                self.reposition_main_window(runtime, true);
            }
        }
    }

    /// Launches a smooth spring-driven Liquid Bridge detachment directly from the main island's
    /// expanded card, stretching & breaking the metaball neck before spawning the standalone pill.
    pub(crate) fn request_animated_detach_from_main(
        &mut self,
        widget_id: &str,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let (fixed_rect_px, _, actually_flush) =
            self.compute_main_rect_px(runtime, IslandPhase::Compact);
        self.last_actually_flush = actually_flush;
        self.last_window_rect_px = Some(fixed_rect_px);
        self.last_compact_rect_px = Some(fixed_rect_px);
        let main_capsule_px = self
            .main_capsule_screen_rect_px(IslandPhase::Compact)
            .unwrap_or(fixed_rect_px);
        let mon = self.active_monitor_bounds_px;
        let dpi = self.active_dpi_scale.max(0.5);
        // Detached full cards are locked to scale 1.0 (460×268 DIP) for zero size mismatch
        // between the bridged canvas preview and the standalone detached HWND.
        let (det_w_px, det_h_px) = full_card_detached_size_px(dpi);
        let gap_px = (ANIMATED_DETACH_GAP_DIP * dpi).round() as i32;
        let cx = main_capsule_px.left + (main_capsule_px.width() - det_w_px) / 2;
        let cy = main_capsule_px.top + (main_capsule_px.height() - det_h_px) / 2;
        let (raw_x, raw_y) = match IslandDockMode::from_pref(self.prefs.dock_mode) {
            IslandDockMode::BottomEdge => (cx, main_capsule_px.top - gap_px - det_h_px),
            IslandDockMode::LeftVertical => (main_capsule_px.right + gap_px, cy),
            IslandDockMode::RightVertical => (main_capsule_px.left - gap_px - det_w_px, cy),
            IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => {
                (cx, main_capsule_px.bottom + gap_px)
            }
        };
        let tx = raw_x.clamp(mon.left + 8, (mon.right - det_w_px - 8).max(mon.left));
        let ty = raw_y.clamp(mon.top + 8, (mon.bottom - det_h_px - 8).max(mon.top));
        let target_rect_px = RectPx::new(tx, ty, tx + det_w_px, ty + det_h_px);

        let pad_px = (BRIDGE_CANVAS_PAD_DIP * dpi).round() as i32;
        let can_animate = self.prefs.enable_liquid_bridge
            && !self.reduce_motion
            && self.island_handle.is_some();
        let canvas_opt = if can_animate {
            if rect_encloses_with_pad(fixed_rect_px, main_capsule_px, mon, pad_px)
                && rect_encloses_with_pad(fixed_rect_px, target_rect_px, mon, pad_px)
            {
                // Reuse the existing generous fixed canvas directly — ZERO `SetWindowPos` / SwapChain rebuild.
                Some((fixed_rect_px, false))
            } else {
                compute_bridge_canvas_rect_px(main_capsule_px, target_rect_px, mon, pad_px)
                    .map(|r| (r, r != fixed_rect_px))
            }
        } else {
            None
        };

        if let Some((canvas_px, expanded)) = canvas_opt {
            if expanded {
                self.apply_main_bounds_px(canvas_px, true);
            }
            let local_main_dip = Self::anchored_main_capsule_dip(main_capsule_px, canvas_px, dpi);
            let target_local_xy = [
                (target_rect_px.left - canvas_px.left) as f32 / dpi,
                (target_rect_px.top - canvas_px.top) as f32 / dpi,
            ];
            let det_size_dip = (det_w_px as f32 / dpi, det_h_px as f32 / dpi);
            let canvas_dip = (
                canvas_px.width() as f32 / dpi,
                canvas_px.height() as f32 / dpi,
            );
            self.bridge_session = Some(BridgeSession {
                widget_id: widget_id.to_owned(),
                bridging: true,
                last_detached_rect_px: target_rect_px,
                canvas_rect_px: Some(canvas_px),
                animated_handoff: true,
                awaiting_detached_ready: false,
                main_capsule_px,
                canvas_expanded_for_bridge: expanded,
                pending_hide_detached: false,
            });
            self.phase = IslandPhase::BridgingMerge;
            self.sync_cursor_hit_cache_active();
            let wid = widget_id.to_owned();
            if let Some(h) = &self.island_handle {
                h.update(move |st, tx_wake| {
                    st.canvas_size_dip = canvas_dip;
                    st.start_animated_detach(wid, local_main_dip, target_local_xy, det_size_dip);
                    tx_wake.wake_after(std::time::Duration::ZERO);
                });
            }
        } else {
            if let Some(h) = &self.island_handle {
                h.update(|st, _| st.collapse());
            }
            self.phase = IslandPhase::Compact;
            self.detach_module_from_main(
                widget_id,
                [tx as f32 / dpi, ty as f32 / dpi],
                runtime,
                self_weak,
            );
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
            if !self.reduce_motion
                && self.prefs.enable_liquid_bridge
                && let Some(h) = &self.island_handle
            {
                if let Some(mut sess) = session {
                    sess.animated_handoff = true;
                    sess.awaiting_detached_ready = false;
                    self.bridge_session = Some(sess);
                }
                let fallback_wid = widget_id.to_owned();
                h.update(move |st, tx| {
                    if !st.start_animated_merge()
                        && let Some(cb) = st.callbacks.on_merge_module.clone()
                    {
                        cb(fallback_wid);
                    }
                    tx.wake_after(std::time::Duration::ZERO);
                });
            } else {
                self.merge_detached_module_back(widget_id, runtime);
            }
        } else {
            self.detached_pool
                .set_window_hidden_for_bridge(widget_id, false);
            let was_expanded = session
                .as_ref()
                .is_some_and(|s| s.canvas_expanded_for_bridge);
            if let Some(sess) = session {
                let dpi = self.active_dpi_scale.max(0.5);
                let (x_dip, y_dip, center_x_dip, center_y_dip) =
                    rect_px_origin_and_center_dip(sess.last_detached_rect_px, dpi);
                let monitor_id =
                    resolve_monitor_id_for_point_dip(runtime, center_x_dip, center_y_dip);
                let scale_pct = 100_u32;
                let wid = widget_id.to_owned();

                // Sync in-memory `self.prefs.detached_plugins` AND `entry.slot`.
                if let Some(existing) = self
                    .prefs
                    .detached_plugins
                    .iter_mut()
                    .find(|s| s.widget_id.eq_ignore_ascii_case(&wid))
                {
                    existing.x_dip = x_dip;
                    existing.y_dip = y_dip;
                    existing.monitor_id = monitor_id.clone();
                    existing.scale_percent = scale_pct;
                } else {
                    self.prefs.detached_plugins.push(DetachedIslandSlot {
                        widget_id: wid.clone(),
                        monitor_id: monitor_id.clone(),
                        x_dip,
                        y_dip,
                        scale_percent: scale_pct,
                        pinned: false,
                    });
                }
                self.detached_pool
                    .update_slot_position_and_monitor(&wid, x_dip, y_dip, &monitor_id);

                let _ = runtime.commit_settings(|cfg| {
                    let slots = &mut cfg.preferences.island.detached_plugins;
                    if let Some(existing) = slots
                        .iter_mut()
                        .find(|s| s.widget_id.eq_ignore_ascii_case(&wid))
                    {
                        existing.x_dip = x_dip;
                        existing.y_dip = y_dip;
                        existing.monitor_id = monitor_id.clone();
                        existing.scale_percent = scale_pct;
                    } else {
                        slots.push(DetachedIslandSlot {
                            widget_id: wid,
                            monitor_id,
                            x_dip,
                            y_dip,
                            scale_percent: scale_pct,
                            pinned: false,
                        });
                    }
                });
            }
            if let Some(h) = &self.island_handle {
                h.update(|st, tx| {
                    st.cancel_bridge_visual();
                    tx.wake_after(std::time::Duration::ZERO);
                });
            }
            if was_expanded {
                self.reposition_main_window(runtime, true);
            }
        }
        merged
    }

    /// Merges `widget_id` back into the main island, closes its detached window, persists settings,
    /// and restores the fixed main window canvas only if it had been expanded for bridging.
    pub(crate) fn merge_detached_module_back(&mut self, widget_id: &str, runtime: &ShellRuntime) {
        let was_expanded = self
            .bridge_session
            .take()
            .is_some_and(|s| s.canvas_expanded_for_bridge);
        self.detached_pool.close_slot(widget_id, runtime);
        let wid = widget_id.to_owned();
        self.prefs
            .detached_plugins
            .retain(|s| !s.widget_id.eq_ignore_ascii_case(&wid));
        let is_builtin = is_builtin_island_page_id(&wid);
        if !is_builtin
            && !self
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
            if !is_builtin
                && !island
                    .mounted_plugins
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&wid))
            {
                island.mounted_plugins.push(wid);
            }
        });
        self.phase = IslandPhase::Compact;
        if let Some(h) = &self.island_handle {
            h.update(|st, tx| {
                st.cancel_bridge_visual();
                tx.wake_after(std::time::Duration::ZERO);
            });
        }
        self.sync_widget_trees(runtime);
        if was_expanded {
            self.reposition_main_window(runtime, true);
        }
        runtime.refresh_settings_window();
    }

    /// Detaches `widget_id` from the main island into a standalone floating window at `pos_dip`.
    ///
    /// For animated live detachments, holds the separated pill visibly on the main bridge canvas
    /// (`awaiting_detached_ready == true`) until [`Self::on_detached_first_frame_ready`] confirms
    /// the standalone detached HWND has painted its first frame (zero-flicker handoff).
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
        let dpi = self.active_dpi_scale.max(0.5);
        let already_live = self
            .detached_pool
            .has_live_entry(widget_id, self.is_headless);
        let (screen_x_dip, screen_y_dip, hold_for_handoff, was_expanded) =
            match self.bridge_session.take() {
                Some(sess) if sess.animated_handoff => {
                    let coords = if let Some(canvas) = sess.canvas_rect_px {
                        (
                            canvas.left as f32 / dpi + pos_dip[0],
                            canvas.top as f32 / dpi + pos_dip[1],
                        )
                    } else {
                        (
                            sess.last_detached_rect_px.left as f32 / dpi,
                            sess.last_detached_rect_px.top as f32 / dpi,
                        )
                    };
                    let should_hold = !self.is_headless
                        && self.prefs.enable_liquid_bridge
                        && !self.reduce_motion
                        && !already_live;
                    let exp = sess.canvas_expanded_for_bridge;
                    (coords.0, coords.1, should_hold.then_some(sess), exp)
                }
                Some(sess) => (pos_dip[0], pos_dip[1], None, sess.canvas_expanded_for_bridge),
                None => (pos_dip[0], pos_dip[1], None, false),
            };
        let x_dip = screen_x_dip.round() as i32;
        let y_dip = screen_y_dip.round() as i32;
        let monitor_id = resolve_monitor_id_for_point_dip(runtime, x_dip, y_dip);
        let slot = DetachedIslandSlot {
            widget_id: widget_id.to_owned(),
            monitor_id,
            x_dip,
            y_dip,
            scale_percent: 100,
            pinned: false,
        };
        if let Some(existing) = self
            .prefs
            .detached_plugins
            .iter_mut()
            .find(|s| s.widget_id.eq_ignore_ascii_case(widget_id))
        {
            *existing = slot;
        } else {
            self.prefs.detached_plugins.push(slot);
        }
        let topo = runtime.current_monitor_topology();
        let _ = clamp_detached_slots_for_topology(&mut self.prefs, &topo);
        let detached_snapshot = self.prefs.detached_plugins.clone();
        let _ = runtime.commit_settings(|cfg| {
            cfg.preferences.island.detached_plugins = detached_snapshot;
        });
        if let Some(sess) = hold_for_handoff {
            self.bridge_session = Some(BridgeSession {
                bridging: false,
                awaiting_detached_ready: true,
                ..sess
            });
            self.sync_cursor_hit_cache_active();
            self.reconcile_detached_pool(runtime, self_weak);
            if let Some(media) = &self.last_media {
                self.detached_pool.push_media(media);
            }
            if let Some(net) = self.last_network {
                self.detached_pool.push_network(net);
            }
        } else {
            self.reconcile_detached_pool(runtime, self_weak);
            if let Some(media) = &self.last_media {
                self.detached_pool.push_media(media);
            }
            if let Some(net) = self.last_network {
                self.detached_pool.push_network(net);
            }
            self.phase = IslandPhase::Compact;
            if let Some(h) = &self.island_handle {
                let wid = widget_id.to_owned();
                h.update(move |st, tx| {
                    if !st.complete_detached_handoff(&wid) {
                        st.cancel_bridge_visual();
                    }
                    tx.wake_after(std::time::Duration::ZERO);
                });
            }
            if was_expanded {
                self.reposition_main_window(runtime, true);
            }
        }
        runtime.refresh_settings_window();
    }

    /// Completes a pending animated-detach handoff the exact frame the newly spawned detached
    /// HWND finishes painting its first frame, clearing the held pill and restoring the fixed
    /// main canvas (only when expanded) with zero flicker.
    pub(crate) fn on_detached_first_frame_ready(
        &mut self,
        widget_id: &str,
        runtime: &ShellRuntime,
    ) {
        let matches_pending = self.bridge_session.as_ref().is_some_and(|s| {
            s.awaiting_detached_ready && s.widget_id.eq_ignore_ascii_case(widget_id)
        });
        if !matches_pending {
            return;
        }
        let was_expanded = self
            .bridge_session
            .take()
            .is_some_and(|s| s.canvas_expanded_for_bridge);
        self.phase = IslandPhase::Compact;
        self.sync_cursor_hit_cache_active();
        if let Some(h) = &self.island_handle {
            let wid = widget_id.to_owned();
            h.update(move |st, tx| {
                st.complete_detached_handoff(&wid);
                tx.wake_after(std::time::Duration::ZERO);
            });
        }
        if was_expanded {
            self.reposition_main_window(runtime, true);
        }
    }

    /// Recalls all detached floating islands back into the main island and persists settings.
    pub(crate) fn recall_all_detached(&mut self, runtime: &ShellRuntime) {
        self.bridge_session = None;
        self.sync_cursor_hit_cache_active();
        self.detached_pool.close_all(runtime);
        for slot in self.prefs.detached_plugins.drain(..) {
            if !slot.widget_id.is_empty()
                && !is_builtin_island_page_id(&slot.widget_id)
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

    /// Snaps the main island to the closest monitor edge during legacy single-point drag updates.
    pub(crate) fn handle_drag_main_island(
        &mut self,
        cursor_px: (i32, i32),
        runtime: &ShellRuntime,
    ) {
        self.handle_drag_main_island_phase(IslandDragPhase::Move, cursor_px, runtime);
    }

    /// Tracks continuous main-island dragging across the screen with magnetic four-edge snapping
    /// (automatically morphing into vertical rails on left/right edges and snapping to the nearest
    /// edge on release).
    pub(crate) fn handle_drag_main_island_phase(
        &mut self,
        phase: IslandDragPhase,
        cursor_px: (i32, i32),
        runtime: &ShellRuntime,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let (mon_bounds, dpi) = self.resolve_drag_monitor_bounds(cursor_px, runtime);
        match phase {
            IslandDragPhase::Down => {
                let win = self
                    .last_window_rect_px
                    .unwrap_or_else(|| self.compute_main_rect_px(runtime, IslandPhase::Compact).0);
                self.main_drag = Some(MainIslandDragState {
                    grab_offset_px: (win.left - cursor_px.0, win.top - cursor_px.1),
                    window_size_px: (win.width().max(1), win.height().max(1)),
                    snapped_on_edge: true,
                });
                self.sync_cursor_hit_cache_active();
                if let Some(surf) = self.surface.as_ref() {
                    let _ = surf.begin_pointer_drag_capture();
                }
                if let Some(h) = &self.island_handle {
                    h.update(|st, _| st.set_main_dragging(true));
                }
            }
            IslandDragPhase::Move => {
                let was_snapped = self.main_drag.is_some_and(|d| d.snapped_on_edge);
                // Asymmetric enter/exit magnetic thresholds prevent edge-boundary jitter while
                // keeping vertical/horizontal morphing responsive near monitor borders.
                let threshold_dip = if was_snapped { 52.0 } else { 28.0 };
                let threshold_px = (threshold_dip * dpi).round() as i32;
                let menubar_h = runtime.current_layout().menubar_size_px.1 as i32;
                if let Some((raw_edge, align)) =
                    snap_point_to_edge(cursor_px, mon_bounds, threshold_px)
                {
                    let edge = upgrade_top_edge_for_menubar_fusion(
                        raw_edge, align, cursor_px, mon_bounds, menubar_h,
                    );
                    let next_mode = compositor_edge_to_dock_mode(edge);
                    let next_align = compositor_align_to_pref(align);
                    let edge_changed = !was_snapped
                        || self.prefs.dock_mode != next_mode
                        || self.prefs.horizontal_align != next_align;
                    if edge_changed {
                        // Preview snapped edge smoothly without disk I/O during Move;
                        // final persistence happens once on Up.
                        self.apply_snapped_edge(edge, align, runtime, false);
                    }
                    if let Some(d) = self.main_drag.as_mut() {
                        d.snapped_on_edge = true;
                        if let Some(win) = self.last_window_rect_px {
                            d.window_size_px = (win.width().max(1), win.height().max(1));
                        }
                    }
                } else {
                    let (w, h, ox, oy) = match self.main_drag.as_mut() {
                        Some(d) => {
                            if d.snapped_on_edge {
                                // Detaching from a snapped edge: anchor smoothly around cursor center
                                // so the capsule never jumps back to a stale grab offset.
                                d.snapped_on_edge = false;
                                d.grab_offset_px =
                                    (-d.window_size_px.0 / 2, -d.window_size_px.1 / 2);
                            }
                            (
                                d.window_size_px.0,
                                d.window_size_px.1,
                                d.grab_offset_px.0,
                                d.grab_offset_px.1,
                            )
                        }
                        None => {
                            let win = self.last_window_rect_px.unwrap_or_else(|| {
                                self.compute_main_rect_px(runtime, IslandPhase::Compact).0
                            });
                            (
                                win.width().max(1),
                                win.height().max(1),
                                -win.width() / 2,
                                -win.height() / 2,
                            )
                        }
                    };
                    let nx = (cursor_px.0 + ox)
                        .clamp(mon_bounds.left, (mon_bounds.right - w).max(mon_bounds.left));
                    let ny = (cursor_px.1 + oy)
                        .clamp(mon_bounds.top, (mon_bounds.bottom - h).max(mon_bounds.top));
                    let next_rect = RectPx::new(nx, ny, nx + w, ny + h);
                    if self.last_window_rect_px != Some(next_rect) {
                        self.apply_main_bounds_px(next_rect, true);
                    }
                }
            }
            IslandDragPhase::Up => {
                let was_snapped = self.main_drag.take().is_some_and(|d| d.snapped_on_edge);
                if let Some(surf) = self.surface.as_ref() {
                    let _ = surf.end_pointer_drag_capture();
                }
                if let Some(h) = &self.island_handle {
                    h.update(|st, _| st.set_main_dragging(false));
                }
                if !was_snapped
                    && let Some((raw_edge, align)) = nearest_edge_for_point(cursor_px, mon_bounds)
                {
                    let menubar_h = runtime.current_layout().menubar_size_px.1 as i32;
                    let edge = upgrade_top_edge_for_menubar_fusion(
                        raw_edge, align, cursor_px, mon_bounds, menubar_h,
                    );
                    self.apply_snapped_edge(edge, align, runtime, true);
                } else {
                    let final_mode = self.prefs.dock_mode;
                    let final_align = self.prefs.horizontal_align;
                    let _ = runtime.commit_settings(|cfg| {
                        cfg.preferences.island.dock_mode = final_mode;
                        cfg.preferences.island.horizontal_align = final_align;
                    });
                    self.reposition_main_window(runtime, true);
                    runtime.refresh_settings_window();
                }
            }
            IslandDragPhase::Cancel => {
                self.main_drag = None;
                self.sync_cursor_hit_cache_active();
                if let Some(surf) = self.surface.as_ref() {
                    let _ = surf.end_pointer_drag_capture();
                }
                if let Some(h) = &self.island_handle {
                    h.update(|st, _| st.set_main_dragging(false));
                }
                self.reposition_main_window(runtime, true);
            }
        }
    }

    fn resolve_drag_monitor_bounds(
        &mut self,
        cursor_px: (i32, i32),
        runtime: &ShellRuntime,
    ) -> (RectPx, f32) {
        let topo = runtime.current_monitor_topology();
        if let Some(&desc) = topo.monitor_at_point(cursor_px.0, cursor_px.1) {
            let (l, t, r, b) = desc.metrics.monitor_rect_px();
            let bounds = RectPx::new(l, t, r, b);
            let dpi = desc.metrics.scale.max(0.5);
            if self.prefs.monitor_policy == 1 {
                self.active_monitor_hmon = desc.hmonitor;
                self.active_monitor_bounds_px = bounds;
                self.active_dpi_scale = dpi;
            }
            return (bounds, dpi);
        }
        (self.active_monitor_bounds_px, self.active_dpi_scale.max(0.5))
    }

    fn apply_snapped_edge(
        &mut self,
        edge: IslandDockEdge,
        align: IslandHorizontalAlign,
        runtime: &ShellRuntime,
        persist: bool,
    ) {
        let next_mode = compositor_edge_to_dock_mode(edge);
        let next_align = compositor_align_to_pref(align);
        let changed =
            self.prefs.dock_mode != next_mode || self.prefs.horizontal_align != next_align;
        self.prefs.dock_mode = next_mode;
        self.prefs.horizontal_align = next_align;
        if changed && persist {
            let _ = runtime.commit_settings(|cfg| {
                cfg.preferences.island.dock_mode = next_mode;
                cfg.preferences.island.horizontal_align = next_align;
            });
        }
        let ui_cfg = prefs_to_ui_config(&self.prefs);
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.apply_config(ui_cfg));
        }
        self.reposition_main_window(runtime, true);
        if changed && persist {
            runtime.refresh_settings_window();
        }
    }
}
