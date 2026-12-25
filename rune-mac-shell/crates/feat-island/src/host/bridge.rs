//! Cross-window GPU Liquid Bridge coordination and detached module detach/merge/recall
//! operations for [`NanoIslandController`].

use std::sync::{Arc, Mutex, Weak};

use nano_config::{DetachedIslandSlot, is_builtin_island_page_id};
use shell_compositor::RectPx;
use shell_compositor::island_surface::{compute_bridge_canvas_rect_px, rect_edge_gap_dip};

use crate::ui::{
    ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP, IslandDockMode, IslandPhase,
};

use super::bridge_api::IslandHostBridge;
use super::config::{compute_static_bridge_envelope_px, rect_encloses_with_pad};
use super::controller::NanoIslandController;
use super::detached_full_card::{
    clamp_bridge_envelope_with_pad_px, resolve_monitor_id_for_point_dip,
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
    let s = if dpi.is_finite() && dpi >= 0.5 {
        dpi
    } else {
        1.0
    };
    let x_dip = (rect_px.left as f32 / s).round() as i32;
    let y_dip = (rect_px.top as f32 / s).round() as i32;
    let center_x_dip = x_dip + (rect_px.width() as f32 / s / 2.0).round() as i32;
    let center_y_dip = y_dip + (rect_px.height() as f32 / s / 2.0).round() as i32;
    (x_dip, y_dip, center_x_dip, center_y_dip)
}

impl NanoIslandController {
    /// Coordinates cross-window detached drag proximity & GPU Liquid Bridge activation with strict
    /// `64 DIP` activate / `80 DIP` release hysteresis, same-monitor mixed-DPI guard, and immediate
    /// main-window contraction back to compact bounds when pulled apart.
    pub(crate) fn begin_or_update_detached_drag(
        &mut self,
        widget_id: &str,
        cursor_px: (i32, i32),
        detached_size_px: (i32, i32),
        host: &dyn IslandHostBridge,
    ) -> BridgeDragOutcome {
        let w = detached_size_px.0.max(1);
        let h = detached_size_px.1.max(1);
        let (left, top) = match self.detached_pool.drag_grab_offset_px(widget_id) {
            Some((ox, oy)) => (cursor_px.0 + ox, cursor_px.1 + oy),
            None => (cursor_px.0 - w / 2, cursor_px.1 - h / 2),
        };
        let detached_rect_px = RectPx::new(left, top, left + w, top + h);
        let main_capsule_px = self
            .bridge_session
            .as_ref()
            .filter(|s| s.canvas_rect_px.is_some() && !s.main_capsule_px.is_empty())
            .map(|s| s.main_capsule_px)
            .unwrap_or_else(|| {
                self.main_capsule_screen_rect_px(IslandPhase::Compact)
                    .unwrap_or_else(|| {
                        let fixed = self.compute_main_rect_px(host, IslandPhase::Compact).0;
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
        let prev_pending_hide = self.bridge_session.as_ref().is_some_and(|s| {
            s.widget_id.eq_ignore_ascii_case(widget_id) && s.pending_hide_detached
        });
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
                host,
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
        host: &dyn IslandHostBridge,
    ) {
        self.detached_pool
            .move_detached_window_px(widget_id, detached_rect_px);
        self.detached_pool
            .set_window_hidden_for_bridge(widget_id, false);
        if was_bridging {
            if let Some(h) = &self.island_handle {
                h.update(|st, tx| {
                    st.cancel_bridge_visual();
                    tx.wake_after(std::time::Duration::ZERO);
                });
            }
            self.phase = IslandPhase::Compact;
            if was_canvas_expanded {
                self.reposition_main_window(host, true);
            }
        }
    }

    /// Launches a smooth spring-driven Liquid Bridge detachment directly from the main island.
    pub(crate) fn request_animated_detach_from_main(
        &mut self,
        widget_id: &str,
        host: &Arc<dyn IslandHostBridge>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let (fixed_rect_px, _, actually_flush) =
            self.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);
        self.last_actually_flush = actually_flush;
        self.last_window_rect_px = Some(fixed_rect_px);
        self.last_compact_rect_px = Some(fixed_rect_px);
        let main_capsule_px = self
            .main_capsule_screen_rect_px(IslandPhase::Compact)
            .unwrap_or(fixed_rect_px);
        let mon = self.active_monitor_bounds_px;
        let dpi = self.active_dpi_scale.max(0.5);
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
                host,
                self_weak,
            );
        }
    }

    /// Completes an active detached drag. Returns `true` when merged back into the main island.
    pub(crate) fn finish_detached_drag(
        &mut self,
        widget_id: &str,
        host: &dyn IslandHostBridge,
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
                self.merge_detached_module_back(widget_id, host);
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
                let monitor_id = resolve_monitor_id_for_point_dip(host, center_x_dip, center_y_dip);
                let scale_pct = 100_u32;
                let wid = widget_id.to_owned();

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

                let _ = host.commit_island_preferences(Box::new(move |island| {
                    let slots = &mut island.detached_plugins;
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
                }));
            }
            if let Some(h) = &self.island_handle {
                h.update(|st, tx| {
                    st.cancel_bridge_visual();
                    tx.wake_after(std::time::Duration::ZERO);
                });
            }
            if was_expanded {
                self.reposition_main_window(host, true);
            }
        }
        merged
    }

    /// Merges `widget_id` back into the main island, closes its detached window, and persists.
    pub(crate) fn merge_detached_module_back(
        &mut self,
        widget_id: &str,
        host: &dyn IslandHostBridge,
    ) {
        let was_expanded = self
            .bridge_session
            .take()
            .is_some_and(|s| s.canvas_expanded_for_bridge);
        self.detached_pool.close_slot(widget_id, host);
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
        let _ = host.commit_island_preferences(Box::new(move |island| {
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
        }));
        self.phase = IslandPhase::Compact;
        if let Some(h) = &self.island_handle {
            h.update(|st, tx| {
                st.cancel_bridge_visual();
                tx.wake_after(std::time::Duration::ZERO);
            });
        }
        self.sync_widget_trees(host);
        if was_expanded {
            self.reposition_main_window(host, true);
        }
        host.refresh_settings_window();
    }

    /// Detaches `widget_id` from the main island into a standalone floating window at `pos_dip`.
    pub(crate) fn detach_module_from_main(
        &mut self,
        widget_id: &str,
        pos_dip: [f32; 2],
        host: &Arc<dyn IslandHostBridge>,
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
        let monitor_id = resolve_monitor_id_for_point_dip(host.as_ref(), x_dip, y_dip);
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
        let topo = host.current_monitor_topology();
        let _ = clamp_detached_slots_for_topology(&mut self.prefs, &topo);
        let detached_snapshot = self.prefs.detached_plugins.clone();
        let _ = host.commit_island_preferences(Box::new(move |island| {
            island.detached_plugins = detached_snapshot;
        }));
        if let Some(sess) = hold_for_handoff {
            self.bridge_session = Some(BridgeSession {
                bridging: false,
                awaiting_detached_ready: true,
                ..sess
            });
            self.sync_cursor_hit_cache_active();
            self.reconcile_detached_pool(host, self_weak);
            if let Some(media) = &self.last_media {
                self.detached_pool.push_media(media);
            }
            if let Some(net) = self.last_network {
                self.detached_pool.push_network(net);
            }
        } else {
            self.reconcile_detached_pool(host, self_weak);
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
                self.reposition_main_window(host.as_ref(), true);
            }
        }
        host.refresh_settings_window();
    }

    /// Completes a pending animated-detach handoff the exact frame the newly spawned detached
    /// HWND finishes painting its first frame.
    pub(crate) fn on_detached_first_frame_ready(
        &mut self,
        widget_id: &str,
        host: &dyn IslandHostBridge,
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
            self.reposition_main_window(host, true);
        }
    }

    /// Recalls all detached floating islands back into the main island and persists settings.
    pub(crate) fn recall_all_detached(&mut self, host: &dyn IslandHostBridge) {
        self.bridge_session = None;
        self.sync_cursor_hit_cache_active();
        self.detached_pool.close_all(host);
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
        let _ = host.commit_island_preferences(Box::new(move |island| {
            island.detached_plugins.clear();
            island.mounted_plugins = mounted;
        }));
        if self.prefs.enabled {
            self.sync_widget_trees(host);
            self.reposition_main_window(host, true);
        }
        host.refresh_settings_window();
    }
}
