//! Lock-free geometric hit-test cache & cursor poller interaction handler for
//! [`NanoIslandController`].
//!
//! Keeps 50 Hz mouse motion away from NanoIsland completely off the main UI thread:
//! `LiveIslandHooks::on_cursor_poller_tick` evaluates [`IslandCursorHitCache`] lock-free on the
//! `autohide_poller` thread and only schedules UI-thread work when inside/outside state flips or
//! an outside click collapses an Expanded card.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use shell_compositor::RectPx;
use shell_ui::island::IslandPhase;

use crate::state::ShellRuntime;

use super::controller::NanoIslandController;
use super::placement::IslandFrameSnapshot;

/// Lock-free geometric snapshot cached for the `autohide_poller` thread so mouse motion away
/// from NanoIsland never wakes the main UI thread or acquires `Mutex<NanoIslandController>`.
#[derive(Clone, Debug, Default)]
pub(crate) struct IslandCursorHitCache {
    pub(crate) active: bool,
    pub(crate) phase: IslandPhase,
    pub(crate) dpi_scale: f32,
    pub(crate) compact_rect_px: Option<RectPx>,
    pub(crate) expanded_rect_px: Option<RectPx>,
    pub(crate) live_rect_px: Option<RectPx>,
    pub(crate) wake_zone_px: Option<RectPx>,
    pub(crate) im_wing_px: Option<RectPx>,
    pub(crate) alert_px: Option<RectPx>,
}

/// Fast-path evaluation outcome computed on the `autohide_poller` thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CursorFastEval {
    Ignore,
    Inside(bool),
    OutsideClick,
}

impl IslandCursorHitCache {
    pub(crate) fn evaluate(
        &self,
        cursor_px: Option<(i32, i32)>,
        mouse_pressed_edge: bool,
    ) -> CursorFastEval {
        if !self.active {
            return CursorFastEval::Ignore;
        }
        let dpi = self.dpi_scale.max(0.5);
        match self.phase {
            IslandPhase::HiddenEdge => {
                let Some(wake) = self.wake_zone_px else {
                    return CursorFastEval::Ignore;
                };
                let inside = cursor_px.is_some_and(|(cx, cy)| wake.contains(cx, cy));
                CursorFastEval::Inside(inside)
            }
            IslandPhase::Expanded => {
                let cap_rect = match (self.live_rect_px, self.expanded_rect_px) {
                    (Some(a), Some(b)) => RectPx::new(
                        a.left.min(b.left),
                        a.top.min(b.top),
                        a.right.max(b.right),
                        a.bottom.max(b.bottom),
                    ),
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => return CursorFastEval::Ignore,
                };
                if mouse_pressed_edge
                    && cursor_px.is_some_and(|(cx, cy)| {
                        !cap_rect.contains(cx, cy)
                            && !self.im_wing_px.is_some_and(|w| w.contains(cx, cy))
                            && !self.alert_px.is_some_and(|a| a.contains(cx, cy))
                    })
                {
                    return CursorFastEval::OutsideClick;
                }
                let tol = (8.0 * dpi).round() as i32;
                let inside = cursor_px.is_some_and(|(cx, cy)| {
                    point_inside_capsule_or_aux_px(
                        cap_rect,
                        self.im_wing_px,
                        self.alert_px,
                        cx,
                        cy,
                        tol,
                    )
                });
                CursorFastEval::Inside(inside)
            }
            IslandPhase::Compact => {
                let Some(cap_rect) = self.compact_rect_px.or(self.live_rect_px) else {
                    return CursorFastEval::Ignore;
                };
                let inside = cursor_px.is_some_and(|(cx, cy)| {
                    point_inside_capsule_or_aux_px(cap_rect, self.im_wing_px, None, cx, cy, 0)
                        || self.wake_zone_px.is_some_and(|w| w.contains(cx, cy))
                });
                CursorFastEval::Inside(inside)
            }
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge => CursorFastEval::Ignore,
        }
    }
}

#[inline]
pub(super) fn point_inside_capsule_or_aux_px(
    cap_rect: RectPx,
    im_wing_px: Option<RectPx>,
    alert_px: Option<RectPx>,
    cx: i32,
    cy: i32,
    tol_px: i32,
) -> bool {
    let pad_rect = |r: RectPx, p: i32| {
        RectPx::new(
            r.left.saturating_sub(p),
            r.top.saturating_sub(p),
            r.right.saturating_add(p),
            r.bottom.saturating_add(p),
        )
    };
    if pad_rect(cap_rect, tol_px).contains(cx, cy) {
        return true;
    }
    let aux_contains = |aux: RectPx| -> bool {
        if pad_rect(aux, tol_px).contains(cx, cy) {
            return true;
        }
        let bridge = if aux.left >= cap_rect.right {
            RectPx::new(
                cap_rect.right,
                aux.top.saturating_sub(tol_px),
                aux.left,
                aux.bottom.saturating_add(tol_px),
            )
        } else if aux.right <= cap_rect.left {
            RectPx::new(
                aux.right,
                aux.top.saturating_sub(tol_px),
                cap_rect.left,
                aux.bottom.saturating_add(tol_px),
            )
        } else if aux.top >= cap_rect.bottom {
            RectPx::new(
                aux.left.saturating_sub(tol_px),
                cap_rect.bottom,
                aux.right.saturating_add(tol_px),
                aux.top,
            )
        } else if aux.bottom <= cap_rect.top {
            RectPx::new(
                aux.left.saturating_sub(tol_px),
                aux.bottom,
                aux.right.saturating_add(tol_px),
                cap_rect.top,
            )
        } else {
            return false;
        };
        bridge.contains(cx, cy)
    };
    im_wing_px.is_some_and(aux_contains) || alert_px.is_some_and(aux_contains)
}

impl NanoIslandController {
    /// Returns the lock-free cursor hit geometry cache + last-inside atomic read by
    /// `LiveIslandHooks::on_cursor_poller_tick` on the `autohide_poller` thread.
    pub(crate) fn cursor_hit_cache_handles(
        &self,
    ) -> (Arc<RwLock<IslandCursorHitCache>>, Arc<AtomicU8>) {
        (
            Arc::clone(&self.cursor_hit_cache),
            Arc::clone(&self.shared_polled_inside),
        )
    }

    #[inline]
    pub(super) fn set_polled_cursor_inside(&mut self, next: Option<bool>) {
        self.last_polled_cursor_inside = next;
        let code = match next {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        self.shared_polled_inside.store(code, Ordering::Release);
    }

    /// Updates only the lightweight frame-driven fields of [`IslandCursorHitCache`] without
    /// cloning `IslandHubSnapshot` or querying Win32 monitor topology.
    pub(super) fn sync_cursor_hit_cache_frame(&self, snap: &IslandFrameSnapshot) {
        let mut cache = self
            .cursor_hit_cache
            .write()
            .unwrap_or_else(|e| e.into_inner());
        cache.active = self.should_be_visible()
            && self.bridge_session.is_none()
            && self.main_drag.is_none();
        cache.phase = self.phase;
        cache.dpi_scale = self.active_dpi_scale.max(0.5);
        cache.live_rect_px = self.live_capsule_screen_rect_px();
        if snap.phase == IslandPhase::Compact && !snap.animating_bounds {
            cache.compact_rect_px = self.client_dip_rect_to_screen_px(snap.capsule_rect_dip);
        }
        cache.im_wing_px = self.im_wing_screen_rect_px();
        cache.alert_px = self.alert_screen_rect_px();
    }

    /// Refreshes the full [`IslandCursorHitCache`] (compact/expanded footprints + wake zone)
    /// whenever window placement, phase, or preferences change.
    pub(super) fn refresh_cursor_hit_cache(&mut self, runtime: &ShellRuntime) {
        let active = self.should_be_visible()
            && self.bridge_session.is_none()
            && self.main_drag.is_none();
        if !active {
            let mut cache = self
                .cursor_hit_cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            cache.active = false;
            return;
        }
        let wake = self.compute_wake_zone_screen_rect_px(runtime);
        self.cached_wake_zone_px = Some(wake);
        let compact_px = self.main_capsule_screen_rect_px(IslandPhase::Compact);
        let expanded_px = self.main_capsule_screen_rect_px(IslandPhase::Expanded);
        let live_px = self.live_capsule_screen_rect_px();
        let im_wing_px = self.im_wing_screen_rect_px();
        let alert_px = self.alert_screen_rect_px();
        let mut cache = self
            .cursor_hit_cache
            .write()
            .unwrap_or_else(|e| e.into_inner());
        cache.active = true;
        cache.phase = self.phase;
        cache.dpi_scale = self.active_dpi_scale.max(0.5);
        cache.compact_rect_px = compact_px;
        cache.expanded_rect_px = expanded_px;
        cache.live_rect_px = live_px;
        cache.wake_zone_px = Some(wake);
        cache.im_wing_px = im_wing_px;
        cache.alert_px = alert_px;
    }

    /// Lightweight update of the `active` / `phase` flags in [`IslandCursorHitCache`] when
    /// entering/leaving drag, bridge, or hidden states without touching monitor topology.
    pub(super) fn sync_cursor_hit_cache_active(&self) {
        let active = self.should_be_visible()
            && self.bridge_session.is_none()
            && self.main_drag.is_none();
        let mut cache = self
            .cursor_hit_cache
            .write()
            .unwrap_or_else(|e| e.into_inner());
        cache.active = active;
        cache.phase = self.phase;
    }

    /// Processes coalesced cursor & mouse-press ticks from the global `autohide_poller`:
    /// - `HiddenEdge`: wakes cleanly when the cursor enters the generous edge wake hot-zone.
    /// - `Expanded`: collapses immediately on outside click, and drives Daozai's 120ms hover-leave
    ///   watchdog via `sync_external_cursor_presence` ONLY on inside/outside edge transitions.
    /// - `Compact`: reliably drives hover entry even if MenuBar briefly raced Z-order.
    pub(crate) fn on_cursor_poller_tick(
        &mut self,
        cursor_px: Option<(i32, i32)>,
        mouse_pressed_edge: bool,
        now_ms: u64,
        runtime: &ShellRuntime,
    ) {
        if !self.prefs.enabled
            || !self.should_be_visible()
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
        {
            return;
        }
        let dpi = self.active_dpi_scale.max(0.5);
        let now_secs = now_ms as f64 / 1000.0;
        match self.phase {
            IslandPhase::HiddenEdge => {
                let wake_zone = self
                    .cached_wake_zone_px
                    .unwrap_or_else(|| self.compute_wake_zone_screen_rect_px(runtime));
                let inside_wake = cursor_px.is_some_and(|(cx, cy)| wake_zone.contains(cx, cy));
                if self.last_polled_cursor_inside == Some(inside_wake) {
                    return;
                }
                self.set_polled_cursor_inside(Some(inside_wake));
                if inside_wake {
                    if !self.screenshot_yielded
                        && let Some(surf) = self.surface.as_ref()
                    {
                        let _ = surf.ensure_topmost();
                    }
                    if let Some(h) = &self.island_handle {
                        h.update(|st, tx| {
                            if st.wake_from_edge_proximity() {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                }
            }
            IslandPhase::Expanded => {
                let cap_rect = match (
                    self.live_capsule_screen_rect_px(),
                    self.main_capsule_screen_rect_px(IslandPhase::Expanded),
                ) {
                    (Some(a), Some(b)) => RectPx::new(
                        a.left.min(b.left),
                        a.top.min(b.top),
                        a.right.max(b.right),
                        a.bottom.max(b.bottom),
                    ),
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => return,
                };
                if mouse_pressed_edge
                    && cursor_px.is_some_and(|(cx, cy)| {
                        !cap_rect.contains(cx, cy)
                            && !self
                                .im_wing_screen_rect_px()
                                .is_some_and(|w| w.contains(cx, cy))
                            && !self
                                .alert_screen_rect_px()
                                .is_some_and(|a| a.contains(cx, cy))
                    })
                {
                    self.set_polled_cursor_inside(Some(false));
                    if let Some(h) = &self.island_handle {
                        h.update(|st, tx| {
                            if st.collapse_from_external_focus_loss() {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                    return;
                }
                let tol = (8.0 * dpi).round() as i32;
                let inside_with_tol = cursor_px.is_some_and(|(cx, cy)| {
                    self.cursor_inside_island_or_im_wing_px(cap_rect, cx, cy, tol, true)
                });
                if self.last_polled_cursor_inside != Some(inside_with_tol) {
                    self.set_polled_cursor_inside(Some(inside_with_tol));
                    if let Some(h) = &self.island_handle {
                        h.update(move |st, tx| {
                            if st.sync_external_cursor_presence(inside_with_tol, now_secs) {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                }
            }
            IslandPhase::Compact => {
                // Use the settled Compact capsule footprint rather than the live shrinking
                // Expanded rect so a cursor outside the compact pill cannot falsely re-enter
                // mid-collapse and bounce the card back open.
                let Some(cap_rect) = self
                    .main_capsule_screen_rect_px(IslandPhase::Compact)
                    .or_else(|| self.live_capsule_screen_rect_px())
                else {
                    return;
                };
                let wake_zone = self
                    .cached_wake_zone_px
                    .unwrap_or_else(|| self.compute_wake_zone_screen_rect_px(runtime));
                let inside = cursor_px.is_some_and(|(cx, cy)| {
                    self.cursor_inside_island_or_im_wing_px(cap_rect, cx, cy, 0, false)
                        || wake_zone.contains(cx, cy)
                });
                if self.last_polled_cursor_inside != Some(inside) {
                    self.set_polled_cursor_inside(Some(inside));
                    if inside
                        && !self.screenshot_yielded
                        && let Some(surf) = self.surface.as_ref()
                    {
                        let _ = surf.ensure_topmost();
                    }
                    if let Some(h) = &self.island_handle {
                        h.update(move |st, tx| {
                            if st.sync_external_cursor_presence(inside, now_secs) {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                }
            }
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge => {}
        }
    }
}
