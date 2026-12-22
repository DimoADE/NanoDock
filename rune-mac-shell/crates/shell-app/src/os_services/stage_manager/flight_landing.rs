//! Post-flight landing reveal, async iconic restore completion, and work-area/focus handoff
//! split from [`super::service_events`].

use std::collections::HashSet;
use std::ffi::c_void;
use std::time::Instant;

use shell_win32::MinAnimateSuppressor;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsZoomed, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
};

use super::bus::rect_phys_to_dip;
use super::cloak::{
    force_activate_stage_leader, reveal_incoming_group_atomically,
    should_apply_landing_workarea_clamp,
};
use super::flight_ctrl::{FlightTickOutput, RestoredIncomingWindow, resolve_landing_zorder_and_focus};
use super::service::{OrchestratorState, now_epoch_ms};
use super::service_events::cloak_and_freeze_if_minimized;
use super::topology::clamp_window_rect_to_monitor_work_area;

pub(super) fn process_flight_arrivals(
    st: &mut OrchestratorState,
    tick_out: FlightTickOutput,
    now: Instant,
) {
    let FlightTickOutput {
        arrived_in_by_mon,
        restored_from_iconic,
        arrived_out,
        monitors_with_arrived_out,
    } = tick_out;
    let now_ms = now_epoch_ms();

    for (mon, in_hwnds) in arrived_in_by_mon {
        // Defensive guard against mid-flight interruption: only reveal arrived windows that still
        // belong to `ws.active_stage` (any superseded window stays cloaked cleanly).
        let still_active_in: Vec<isize> = st
            .engine
            .workspaces
            .get(&mon)
            .and_then(|ws| ws.active_stage.and_then(|aid| ws.groups.get(&aid)))
            .map(|g| {
                in_hwnds
                    .into_iter()
                    .filter(|&h| g.contains_hwnd(h))
                    .collect()
            })
            .unwrap_or_default();
        if !still_active_in.is_empty() {
            let (ordered_hwnds, focus) =
                resolve_landing_zorder_and_focus(&st.engine, &mon, &still_active_in);
            let min_fallback_set: HashSet<isize> = ordered_hwnds
                .iter()
                .copied()
                .filter(|&h| st.cloaks.is_minimized_fallback(h))
                .collect();
            st.engine.on_flight_landing(&mon, &ordered_hwnds, now_ms);
            reveal_incoming_group_atomically(
                &ordered_hwnds,
                focus,
                &mut st.cloaks,
                st.wal.as_ref(),
            );
            for &h in &ordered_hwnds {
                let hwnd = HWND(h as *mut c_void);
                let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
                let was_min_fallback = min_fallback_set.contains(&h);
                if is_iconic
                    && st.flights.mark_awaiting_restore(
                        h,
                        focus == Some(h),
                        was_min_fallback,
                        now,
                        Some(MinAnimateSuppressor::acquire()),
                    )
                {
                    // Async `SC_RESTORE` / `SW_SHOWMAXIMIZED` is still in flight on the target
                    // window thread: keep the 1:1 landed cover up and keep WGC frozen until
                    // `tick_with` observes `!IsIconic(h)` so pre-restore frames never drop cover.
                    continue;
                }
                st.flights.mark_restored_immediately(h, now);
                apply_landing_workarea_clamp_for_hwnd(st, &mon, h, was_min_fallback);
                st.wgc.unfreeze_thumbnail(h);
            }
            st.mark_monitor_dirty(&mon);
        }
    }

    for item in restored_from_iconic {
        handle_restored_incoming_window(st, item);
    }

    for h in arrived_out {
        if !st.engine.is_hwnd_in_active_stage(h) {
            let _ = cloak_and_freeze_if_minimized(st, h);
        }
        if let Some(mon) = st.engine.windows.get(&h).map(|r| r.monitor_device.clone()) {
            st.mark_monitor_dirty(&mon);
        }
    }
    for mon in monitors_with_arrived_out {
        st.mark_monitor_dirty(&mon);
    }

    let active_mons: Vec<String> = st.engine.workspaces.keys().cloned().collect();
    for mon in active_mons {
        if let Some(ws) = st.engine.workspaces.get_mut(&mon)
            && ws.transition_in_progress
            && !st.flights.is_animating_monitor(&mon)
        {
            ws.transition_in_progress = false;
            ws.transition_started_ms = 0;
        }
    }
}

fn handle_restored_incoming_window(st: &mut OrchestratorState, item: RestoredIncomingWindow) {
    // Always unfreeze WGC (even on safety timeout) so the thumbnail slot is never left stranded.
    st.wgc.unfreeze_thumbnail(item.hwnd);
    if !item.timed_out && st.engine.is_hwnd_in_active_stage(item.hwnd) {
        apply_landing_workarea_clamp_for_hwnd(
            st,
            &item.monitor,
            item.hwnd,
            item.was_minimized_fallback,
        );
        if item.should_activate {
            // `force_activate_stage_leader` intentionally returned early while `IsIconic` was
            // true at landing; now that `!IsIconic` is confirmed, finish activating the leader.
            force_activate_stage_leader(item.hwnd);
        }
    }
    st.mark_monitor_dirty(&item.monitor);
}

fn apply_landing_workarea_clamp_for_hwnd(
    st: &mut OrchestratorState,
    monitor: &str,
    raw_hwnd: isize,
    was_minimized_fallback: bool,
) {
    let Some(work_rect_phys) = st
        .topo
        .iter()
        .find(|t| t.device == monitor)
        .map(|t| t.work_rect_phys)
    else {
        return;
    };
    let Some(rec) = st.engine.windows.get_mut(&raw_hwnd) else {
        return;
    };
    let hwnd = HWND(raw_hwnd as *mut c_void);
    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let is_zoomed = unsafe { IsZoomed(hwnd).as_bool() };
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
        let cur_px = (rc.left, rc.top, rc.right, rc.bottom);
        if should_apply_landing_workarea_clamp(
            was_minimized_fallback,
            is_iconic,
            is_zoomed,
            cur_px,
        ) && let Some(fix_px) = clamp_window_rect_to_monitor_work_area(
            cur_px,
            st.saved_desk_rect_px.get(&raw_hwnd).copied(),
            work_rect_phys,
        ) {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    fix_px.0,
                    fix_px.1,
                    (fix_px.2 - fix_px.0).max(120),
                    (fix_px.3 - fix_px.1).max(80),
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            st.saved_desk_rect_px.insert(raw_hwnd, fix_px);
            rec.desktop_rect_dip = rect_phys_to_dip(
                fix_px.0,
                fix_px.1,
                fix_px.2,
                fix_px.3,
                rec.dpi_scale,
            );
        }
    }
}
