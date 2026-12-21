//! Interop helpers on [`StageManagerHandle`] and [`OrchestratorState`] for:
//! 1. Protecting shell trigger bars (MenuBar / Dock) and the active Popover from premature
//!    dismissal on raw `ExternalPointerDown` events.
//! 2. Synchronously handshaking external shell folder opens (`OwnAppJoinActiveStage`) so an
//!    in-process NanoFiles window opened from a third-party app joins the active desktop stage
//!    alongside that app instead of being cloaked into the sidebar or evicting the caller.

use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindow, IsWindowVisible};

use super::bus::BusEvent;
use super::filter::{SingleProbe, probe_single_window};
use super::service::{OrchestratorState, StageManagerHandle, snapshot_own_hwnds};
use super::service_events::{apply_effects, register_record_bookkeeping};

const JOIN_ACTIVE_STAGE_TTL: Duration = Duration::from_secs(2);

impl StageManagerHandle {
    /// Records visible shell overlay HWNDs (MenuBars, Dock, Popover) whose own pointer handlers
    /// and `OutsideClickDismissGuard` manage popover toggling/switching, so `ExternalPointerDown`
    /// never races ahead of them and causes a close-then-reopen flash.
    pub fn set_popover_dismiss_exempt_hwnds(&self, hwnds: Vec<isize>) {
        let mut dedup = Vec::with_capacity(hwnds.len());
        for h in hwnds {
            if h != 0 && !dedup.contains(&h) {
                dedup.push(h);
            }
        }
        self.popover_exempt_hwnds.store(Arc::new(dedup));
    }

    #[inline]
    pub(super) fn popover_exempt_hwnds(&self) -> Arc<Vec<isize>> {
        self.popover_exempt_hwnds.load_full()
    }

    /// Synchronously marks `hwnd` as joining the current active desktop stage and posts
    /// [`BusEvent::OwnAppJoinActiveStage`] to `T4`.
    ///
    /// Recording the intent before posting eliminates any ordering race where Win32's
    /// `EVENT_OBJECT_SHOW` or `EVENT_SYSTEM_FOREGROUND` reaches `T4` ahead of the bus event.
    pub fn notify_own_app_join_active_stage(&self, hwnd: isize) {
        if hwnd == 0 || !self.is_enabled() {
            return;
        }
        let now = Instant::now();
        if let Ok(mut pending) = self.pending_join_active_stage.lock() {
            pending.retain(|_, dl| *dl > now);
            pending.insert(hwnd, now + JOIN_ACTIVE_STAGE_TTL);
        }
        self.post_if_active(BusEvent::OwnAppJoinActiveStage(hwnd));
    }

    /// Looks up `(monitor, app_key)` in the published background sidebar set by case-insensitive
    /// candidate key (used when `WindowTracker` drops a DWM-cloaked window from `entry.windows`).
    pub fn find_background_sidebar_entry_by_keys(
        &self,
        candidates: &[String],
    ) -> Option<(String, String)> {
        let guard = self.sidebar_app_keys.load();
        for cand in candidates {
            let trimmed = cand.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((mon, key)) = guard
                .iter()
                .find(|(_, k)| k.eq_ignore_ascii_case(trimmed))
            {
                return Some((mon.clone(), key.clone()));
            }
        }
        None
    }

    /// Returns `true` when `hwnd` currently has an unexpired join-active-stage reservation.
    pub(super) fn is_pending_join_active_stage(&self, hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        let now = Instant::now();
        self.pending_join_active_stage
            .lock()
            .ok()
            .is_some_and(|mut pending| {
                pending.retain(|_, dl| *dl > now);
                pending.contains_key(&hwnd)
            })
    }

    /// Notifies `T4` that an active/foreground window changed geometry or maximized/fullscreen
    /// state (e.g. clicking Maximize, `Win+Up`, or `F11`) so sidebar occlusion updates promptly.
    pub fn notify_active_window_geometry_changed(&self) {
        if self.is_enabled() {
            self.post_if_active(BusEvent::ActiveWindowGeometryChanged);
        }
    }

    /// Consumes an unexpired join-active-stage reservation for `hwnd`.
    pub(super) fn take_pending_join_active_stage(&self, hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        let now = Instant::now();
        self.pending_join_active_stage
            .lock()
            .ok()
            .is_some_and(|mut pending| {
                pending.retain(|_, dl| *dl > now);
                pending.remove(&hwnd).is_some()
            })
    }
}

/// Pure rectangle containment helper (`left <= x <= right && top <= y <= bottom`) for tests and
/// live Win32 hit-testing.
#[inline]
pub(super) fn point_in_any_rect_px(rects: &[(i32, i32, i32, i32)], pt: (i32, i32)) -> bool {
    rects
        .iter()
        .any(|&(l, t, r, b)| pt.0 >= l && pt.0 <= r && pt.1 >= t && pt.1 <= b)
}

fn point_in_visible_window_rect(hwnd: isize, pt: (i32, i32)) -> bool {
    if hwnd == 0 {
        return false;
    }
    let h = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(h)).as_bool() } || !unsafe { IsWindowVisible(h).as_bool() } {
        return false;
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(h, &mut rc) }.is_err() {
        return false;
    }
    point_in_any_rect_px(&[(rc.left, rc.top, rc.right, rc.bottom)], pt)
}

/// Returns `true` when `pt` falls inside the live Popover or any registered shell trigger bar
/// (primary/secondary MenuBar, Dock) that handles its own popover click/toggle logic.
pub(super) fn point_in_popover_or_exempt_window(st: &OrchestratorState, pt: (i32, i32)) -> bool {
    if point_in_visible_window_rect(st.handle.popover_hwnd(), pt) {
        return true;
    }
    let exempt = st.handle.popover_exempt_hwnds();
    exempt
        .iter()
        .any(|&h| point_in_visible_window_rect(h, pt))
}

/// Admits or pulls `hwnd` directly into the monitor's current `active_stage` alongside existing
/// desktop windows (e.g. third-party app A + NanoFiles), without cloaking `hwnd` or evicting A.
pub(super) fn handle_own_app_join_active_stage(st: &mut OrchestratorState, hwnd: isize) {
    if !st.engine.config.enabled || st.screenshot_yielded || hwnd == 0 {
        return;
    }
    let own = snapshot_own_hwnds(st);
    let cloaked_set: std::collections::HashSet<isize> =
        st.cloaks.cloaked_hwnds().into_iter().collect();
    // Only consume the pending join reservation once the window is live & visible enough to probe;
    // if Rune's `attach_hwnd` fired just before `handle.show()`, keep the reservation armed so the
    // follow-up `WinShow` / `WinForeground` completes the join cleanly.
    if let SingleProbe::Record(rec) =
        probe_single_window(HWND(hwnd as *mut c_void), &own, &cloaked_set)
    {
        let _ = st.handle.take_pending_join_active_stage(hwnd);
        let mon = rec.monitor_device.clone();
        register_record_bookkeeping(st, &rec);
        let eff = st.engine.upsert_window_joining_active_stage(rec);
        apply_effects(st, eff);
        st.mark_monitor_dirty(&mon);
    }
}
