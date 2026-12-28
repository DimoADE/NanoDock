//! Continuous-occlusion surface parking (`2x2 px` SwapChain shrinkage after 20s) and
//! instant 1-frame wake tracking for multi-monitor desktop widget surfaces.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shell_compositor::{DesktopWidgetsSurfaceWakeHandle, RectPx};

use crate::ui::DesktopWidgetsState;

use super::bridge::WidgetsHostBridge;
use super::controller::DesktopWidgetsController;

/// Continuous occlusion duration required before shrinking an occluded monitor's desktop-widget
/// SwapChain to a `2x2 px` parked anchor while keeping the HWND visible for un-occlusion probes.
pub const WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS: u64 = 20_000;

/// Per-monitor continuous occlusion timer tracking which occluded widget surfaces are parked.
#[derive(Default, Debug, Clone)]
pub struct OcclusionParkTracker {
    occluded_since: HashMap<isize, Instant>,
    parked_monitors: HashSet<isize>,
}

impl OcclusionParkTracker {
    /// Creates an empty tracker with no occluded or parked monitors.
    pub fn new() -> Self {
        Self::default()
    }

    /// Advances occlusion timers against `occluded_monitors` at `now`.
    /// Returns `true` when the parked monitor set changed (newly parked or immediately woken).
    pub fn update(&mut self, occluded_monitors: &HashSet<isize>, now: Instant) -> bool {
        !self.update_with_diff(occluded_monitors, now).is_empty()
    }

    pub(crate) fn update_with_diff(
        &mut self,
        occluded_monitors: &HashSet<isize>,
        now: Instant,
    ) -> Vec<isize> {
        let mut changed = Vec::new();
        self.occluded_since
            .retain(|mon, _| occluded_monitors.contains(mon));
        self.parked_monitors.retain(|mon| {
            let keep = occluded_monitors.contains(mon);
            if !keep {
                changed.push(*mon);
            }
            keep
        });

        let delay = Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS);
        for &mon in occluded_monitors {
            let since = *self.occluded_since.entry(mon).or_insert(now);
            if now.saturating_duration_since(since) >= delay && self.parked_monitors.insert(mon) {
                changed.push(mon);
            }
        }
        changed.sort_unstable();
        changed
    }

    /// Clears occlusion timer and parked state for `monitor_id`. Returns `true` if it was parked.
    pub fn clear_monitor(&mut self, monitor_id: isize) -> bool {
        self.occluded_since.remove(&monitor_id);
        self.parked_monitors.remove(&monitor_id)
    }

    /// Clears all occlusion timers and parked states. Returns `true` if any monitor was parked.
    pub fn clear_all(&mut self) -> bool {
        self.occluded_since.clear();
        let had_parked = !self.parked_monitors.is_empty();
        self.parked_monitors.clear();
        had_parked
    }

    pub(crate) fn remap_monitor(&mut self, old_id: isize, new_id: isize) {
        if let Some(since) = self.occluded_since.remove(&old_id) {
            self.occluded_since.insert(new_id, since);
        }
        if self.parked_monitors.remove(&old_id) {
            self.parked_monitors.insert(new_id);
        }
    }

    /// Returns `true` when `monitor_id`'s desktop widget surface is currently parked at `2x2 px`.
    #[inline]
    pub fn is_parked(&self, monitor_id: isize) -> bool {
        self.parked_monitors.contains(&monitor_id)
    }
}

/// Computes a `2x2` physical-pixel park rectangle centered inside `tight_rect_px`
/// (`[left, top, right, bottom]`), clamped inside the tight card AABB so Z-order/occlusion probes
/// track the exact card region without ever leaving the monitor.
#[inline]
pub fn parked_rect_px_for_tight_rect(tight_rect_px: [i32; 4]) -> [i32; 4] {
    let [l, t, r, b] = tight_rect_px;
    let w = (r as i64 - l as i64).max(2);
    let h = (b as i64 - t as i64).max(2);
    let pl = (l as i64 + (w - 2) / 2) as i32;
    let pt = (t as i64 + (h - 2) / 2) as i32;
    [pl, pt, pl.saturating_add(2), pt.saturating_add(2)]
}

#[inline]
pub(crate) fn parked_rect_px(tight: RectPx) -> RectPx {
    let [l, t, r, b] = parked_rect_px_for_tight_rect([tight.left, tight.top, tight.right, tight.bottom]);
    RectPx::new(l, t, r, b)
}

#[inline]
pub(crate) fn is_parked_canvas_dip(canvas_size_dip: [f32; 2], dpi_scale: f32) -> bool {
    let scale = dpi_scale.max(0.5);
    let max_dip = (2.5 / scale).max(1.1);
    canvas_size_dip[0] <= max_dip && canvas_size_dip[1] <= max_dip
}

/// Evaluates whether the current `on_frame_drawn` canvas is a `2x2` parked surface.
/// If a parked surface wakes up with `!occluded && !fullscreen_suspended` (e.g. immediately when a
/// fullscreen app exits before the next telemetry poll), triggers a non-blocking 1-frame unpark.
pub(crate) fn handle_frame_drawn_park_state(
    rt: &rune::Runtime<DesktopWidgetsState>,
    controller: &Arc<Mutex<DesktopWidgetsController>>,
    wake: &DesktopWidgetsSurfaceWakeHandle,
    dpi_scale: f32,
) -> bool {
    if !is_parked_canvas_dip(rt.state.effective_canvas_size_dip(), dpi_scale) {
        return false;
    }
    if rt.state.occluded || wake.is_fullscreen_suspended() {
        return true;
    }
    if !rt.state.cards.is_empty()
        && let Ok(mut ctrl) = controller.try_lock()
    {
        ctrl.unpark_visible_surface_by_hwnd(wake.hwnd());
    }
    true
}

impl DesktopWidgetsController {
    /// Propagates desktop-widgets occlusion (buried below foreground windows / hidden) into every
    /// mounted `DesktopWidgetsState` so continuous sweep-hand clocks and skeleton shimmer drop to
    /// 0 fps while occluded.
    pub fn sync_occlusion_from_bridge(bridge: &dyn WidgetsHostBridge) {
        let _ = Self::collect_and_sync_occlusion_from_bridge(bridge);
    }

    /// Polls every mounted desktop widget surface for occlusion (fullscreen suspension or buried
    /// below desktop wallpaper), updates each UI state (`0 fps` when occluded), and returns the
    /// raw surface keys currently occluded for worker VM hibernation and 20s surface parking.
    ///
    /// Note: The HWND itself is intentionally kept visible (`IsWindowVisible == true`) even when
    /// parked at `2x2 px` so `is_desktop_widgets_buried_or_hidden` continues to detect un-occlusion
    /// cleanly without deadlocking.
    pub(crate) fn collect_and_sync_occlusion_from_bridge(
        bridge: &dyn WidgetsHostBridge,
    ) -> HashSet<isize> {
        let mut occluded_keys = HashSet::new();
        for (key, wake, handle) in bridge.desktop_widgets_surfaces_snapshot() {
            let hwnd = wake.hwnd();
            let fs_suspended = wake.is_fullscreen_suspended();
            let buried = hwnd != 0 && shell_compositor::is_desktop_widgets_buried_or_hidden(hwnd);
            let ui_occluded = fs_suspended || buried;
            if let Some(handle) = handle {
                handle.update(move |st, tx| {
                    if st.set_occluded(ui_occluded) {
                        tx.wake_after(Duration::ZERO);
                    }
                });
            }
            if fs_suspended || (wake.is_expected_visible() && buried) {
                occluded_keys.insert(key);
            }
        }
        occluded_keys
    }

    /// Updates `self.occluded_monitors` from raw surface snapshot keys (`0` -> primary monitor).
    /// Returns `true` when the occluded monitor set changed.
    pub(crate) fn update_occluded_monitors_from_surface_keys(
        &mut self,
        raw_occluded_keys: &HashSet<isize>,
    ) -> bool {
        let next: HashSet<isize> = raw_occluded_keys
            .iter()
            .map(|&key| {
                if key == 0 {
                    self.primary_monitor_id
                } else {
                    key
                }
            })
            .collect();
        if next == self.occluded_monitors {
            return false;
        }
        self.occluded_monitors = next;
        true
    }

    /// Advances continuous-occlusion surface parking timers at `now` and syncs any monitors whose
    /// parked state transitioned (shrinking to `2x2` after 20s or restoring tight AABB in 1 frame).
    pub(crate) fn sync_occlusion_park_at(&mut self, now: Instant) -> bool {
        let effective: HashSet<isize> = if self.virtual_desktop_mode {
            HashSet::new()
        } else {
            self.occluded_monitors
                .iter()
                .copied()
                .filter(|&mon| {
                    self.active_drag_monitor_id != Some(mon)
                        && !self.settling_drag_monitors.contains(&mon)
                        && self.active_preview_monitor_id != Some(mon)
                })
                .collect()
        };
        let changed = self.occlusion_park.update_with_diff(&effective, now);
        for &mon_id in &changed {
            self.sync_single_monitor_surface(mon_id);
        }
        !changed.is_empty()
    }

    /// Advances continuous-occlusion surface parking timers using `Instant::now()`.
    pub(crate) fn sync_occlusion_park_now(&mut self) -> bool {
        self.sync_occlusion_park_at(Instant::now())
    }

    pub(crate) fn unpark_visible_surface_by_hwnd(&mut self, hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        let mon_id = if self.surface_wake.hwnd() == hwnd {
            Some(self.primary_monitor_id)
        } else {
            self.secondary_surfaces
                .iter()
                .find(|(_, sec)| sec.surface_wake.hwnd() == hwnd)
                .map(|(&id, _)| id)
        };
        if let Some(mon_id) = mon_id
            && self.occlusion_park.clear_monitor(mon_id)
        {
            self.occluded_monitors.remove(&mon_id);
            self.sync_single_monitor_surface(mon_id);
            self.sync_active_worker_instances(self.last_nc_open_for_worker);
        }
    }

    /// Directly marks `monitor_id` occluded or visible and syncs active worker instances when changed.
    #[cfg(test)]
    pub(crate) fn set_monitor_occluded(
        &mut self,
        monitor_id: isize,
        occluded: bool,
        nc_open: bool,
    ) -> bool {
        let changed = if occluded {
            self.occluded_monitors.insert(monitor_id)
        } else {
            self.occluded_monitors.remove(&monitor_id)
        };
        if changed {
            self.sync_active_worker_instances(nc_open);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occlusion_park_waits_full_20s_and_wakes_immediately_on_reveal() {
        let mut tracker = OcclusionParkTracker::new();
        let t0 = Instant::now();
        let occ = HashSet::from([0x1001_isize]);

        assert!(!tracker.update(&occ, t0));
        assert!(!tracker.is_parked(0x1001));

        // 19,999 ms -> still unparked.
        assert!(!tracker.update(
            &occ,
            t0 + Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS - 1),
        ));
        assert!(!tracker.is_parked(0x1001));

        // 20,000 ms -> transitions to parked.
        assert!(tracker.update(
            &occ,
            t0 + Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS),
        ));
        assert!(tracker.is_parked(0x1001));

        // Subsequent occluded ticks are idempotent (no redundant surface sync).
        assert!(!tracker.update(
            &occ,
            t0 + Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS + 5_000),
        ));
        assert!(tracker.is_parked(0x1001));

        // First non-occluded tick -> unparks immediately (0 ms lag).
        let empty = HashSet::new();
        assert!(tracker.update(
            &empty,
            t0 + Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS + 5_000),
        ));
        assert!(!tracker.is_parked(0x1001));
    }

    #[test]
    fn occlusion_park_tracks_monitors_independently() {
        let mut tracker = OcclusionParkTracker::new();
        let t0 = Instant::now();

        assert!(!tracker.update(&HashSet::from([0x1001]), t0));
        // Monitor B becomes occluded 10s later.
        assert!(!tracker.update(
            &HashSet::from([0x1001, 0x2002]),
            t0 + Duration::from_secs(10),
        ));
        // At +25s, Monitor A is parked while Monitor B (15s occluded) stays unparked.
        assert!(tracker.update(
            &HashSet::from([0x1001, 0x2002]),
            t0 + Duration::from_secs(25),
        ));
        assert!(tracker.is_parked(0x1001));
        assert!(!tracker.is_parked(0x2002));

        // Monitor B becomes visible before hitting 20s -> Monitor A stays parked.
        assert!(!tracker.update(&HashSet::from([0x1001]), t0 + Duration::from_secs(26)));
        assert!(tracker.is_parked(0x1001));
        assert!(!tracker.is_parked(0x2002));

        // Clearing Monitor A explicitly wakes it and resets its occlusion timer.
        assert!(tracker.clear_monitor(0x1001));
        assert!(!tracker.is_parked(0x1001));
        assert!(!tracker.update(&HashSet::from([0x1001]), t0 + Duration::from_secs(27)));
        assert!(!tracker.is_parked(0x1001));
    }

    #[test]
    fn parked_rect_centers_2x2_inside_tight_aabb() {
        // Positive primary monitor tight AABB (560..804, 260..504) -> width 244, height 244.
        let r = parked_rect_px_for_tight_rect([560, 260, 804, 504]);
        assert_eq!(r[2] - r[0], 2);
        assert_eq!(r[3] - r[1], 2);
        assert_eq!(r, [681, 381, 683, 383]);
        assert!(r[0] >= 560 && r[2] <= 804 && r[1] >= 260 && r[3] <= 504);

        // Negative secondary monitor coordinates.
        let neg = parked_rect_px_for_tight_rect([-1920, -400, -1000, 200]);
        assert_eq!(neg[2] - neg[0], 2);
        assert_eq!(neg[3] - neg[1], 2);
        assert_eq!(neg, [-1461, -101, -1459, -99]);
        assert!(neg[0] >= -1920 && neg[2] <= -1000 && neg[1] >= -400 && neg[3] <= 200);

        // Already 2x2 tight rect stays clamped in place.
        assert_eq!(parked_rect_px_for_tight_rect([100, 200, 102, 202]), [100, 200, 102, 202]);
    }
}
