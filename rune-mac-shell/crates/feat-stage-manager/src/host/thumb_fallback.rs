//! One-shot WGC + GDI fallback thumbnail capture and async DWM thumbnail backfill for
//! already-minimized Stage Manager sidebar windows.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shell_win32::{WindowBgraSnapshot, capture_window_bgra_with_max_width};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow};

use crate::ui::STAGE_GROUP_MAX_VISIBLE_CARDS;

use super::bridge::StageManagerHostBridge;
use super::bus::{BusEvent, LockFreeShellBus};
use super::fullscreen_guard::is_monitor_fullscreen;
use super::overlay_scene::StageGpuShared;
use super::service::OrchestratorState;
use super::wgc_capture::{STAGE_FULL_RES_MAX_EDGE_PX, is_valid_non_black_capture};
use super::wgc_session::capture_single_bgra_frame_with_device;

const MAX_CONCURRENT_BACKFILL_TASKS: usize = 2;
const BACKFILL_RETRY_COOLDOWN: Duration = Duration::from_secs(10);

/// Pure guard locking a landed incoming flight card to its pre-captured `1:1` `full_res_tex`
/// during the brief post-landing handoff hold so newly restarted WGC streams never flash a
/// transitional or lower-resolution frame right before the cover releases.
#[inline]
pub const fn should_lock_landed_flight_srv(
    is_incoming: bool,
    finished_committed: bool,
    has_full_res: bool,
) -> bool {
    is_incoming && finished_committed && has_full_res
}

/// Pure size gate rejecting miniature/transitional WGC frames emitted right after `SC_RESTORE`
/// (e.g. `160x28` minimized titlebar strips or scaled-down compositor surfaces) so they neither
/// overwrite cached `1:1` `full_res_tex` nor drop the landing cover prematurely.
#[inline]
pub fn is_plausible_restored_frame_size(
    frame_w: u32,
    frame_h: u32,
    win_w: u32,
    win_h: u32,
) -> bool {
    if frame_w < 64 || frame_h < 64 {
        return false;
    }
    if win_w >= 240 && frame_w.saturating_mul(2) < win_w {
        return false;
    }
    if win_h >= 180 && frame_h.saturating_mul(2) < win_h {
        return false;
    }
    true
}

/// Validates that an acquired WGC frame right after `SC_RESTORE` has plausible visible dimensions
/// matching the live window rather than a miniature minimized transition strip.
pub(super) fn verify_restored_wgc_frame_size(
    hwnd: isize,
    frame: &super::wgc_session::AcquiredWgcFrame,
) -> bool {
    let (cw, ch) = frame.content_size();
    let vis_rc = super::filter::query_extended_or_window_rect(HWND(hwnd as *mut c_void));
    let win_w = vis_rc.right.saturating_sub(vis_rc.left).max(0) as u32;
    let win_h = vis_rc.bottom.saturating_sub(vis_rc.top).max(0) as u32;
    let (_, _, vw, vh) = frame.visible_crop_for_hwnd(hwnd).unwrap_or((0, 0, cw, ch));
    is_plausible_restored_frame_size(vw, vh, win_w, win_h)
}

/// Collects cached-thumbnail HWNDs on a fullscreen monitor so `sync_wgc_tiers` keeps them in
/// `Frozen` tier (closing live WGC streams while retaining `full_res_tex` & `tex_512`).
pub(super) fn collect_fullscreen_preserved_wgc_hwnds(
    st: &OrchestratorState,
    monitor: &str,
    out: &mut Vec<isize>,
) {
    let Some(ws) = st.engine.workspaces.get(monitor) else {
        return;
    };
    if let Some(active_id) = ws.active_stage
        && let Some(g) = ws.groups.get(&active_id)
    {
        out.extend(g.windows.iter().copied().filter(|&h| st.wgc.has_valid_thumbnail(h)));
    }
    for sid in ws.visible_sidebar_ids() {
        if let Some(g) = ws.groups.get(&sid) {
            out.extend(
                g.windows
                    .iter()
                    .rev()
                    .take(STAGE_GROUP_MAX_VISIBLE_CARDS)
                    .copied()
                    .filter(|&h| st.wgc.has_valid_thumbnail(h)),
            );
        }
    }
}

fn valid_capture(snap: WindowBgraSnapshot) -> Option<WindowBgraSnapshot> {
    if snap.width > 0
        && snap.height > 0
        && snap.bgra.len()
            >= (snap.width as usize)
                .saturating_mul(snap.height as usize)
                .saturating_mul(4)
        && is_valid_non_black_capture(&snap.bgra, snap.width, snap.height)
    {
        Some(snap)
    } else {
        None
    }
}

/// Captures a single visible window frame before cloaking, preferring hardware WGC (which reads
/// DWM's composited surface for Electron/Chromium/Qt/WinUI/DirectX windows without blank GDI
/// frames) and falling back to `PrintWindow` when WGC cannot acquire a frame in time.
pub(super) fn capture_one_shot_bgra(
    gpu: &StageGpuShared,
    hwnd: isize,
    max_edge_px: u32,
) -> Option<WindowBgraSnapshot> {
    if hwnd == 0 {
        return None;
    }
    if let Some(snap) =
        capture_single_bgra_frame_with_device(hwnd, Some(&gpu.device), Duration::from_millis(120))
            .and_then(valid_capture)
    {
        return Some(snap);
    }
    capture_window_bgra_with_max_width(hwnd, max_edge_px).and_then(valid_capture)
}

struct InFlightGuard {
    set: Arc<Mutex<HashSet<isize>>>,
    hwnd: isize,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.set.lock() {
            guard.remove(&self.hwnd);
        }
    }
}

/// Non-blocking DWM thumbnail backfill scheduler for sidebar windows that were already minimized
/// before Stage Manager captured their first live frame.
pub(super) struct MinimizedThumbBackfill {
    in_flight: Arc<Mutex<HashSet<isize>>>,
    last_attempt: HashMap<isize, Instant>,
}

impl Default for MinimizedThumbBackfill {
    fn default() -> Self {
        Self {
            in_flight: Arc::new(Mutex::new(HashSet::new())),
            last_attempt: HashMap::new(),
        }
    }
}

impl MinimizedThumbBackfill {
    pub(super) fn remove_window(&mut self, hwnd: isize) {
        self.last_attempt.remove(&hwnd);
        if let Ok(mut guard) = self.in_flight.lock() {
            guard.remove(&hwnd);
        }
    }

    pub(super) fn clear(&mut self) {
        self.last_attempt.clear();
        if let Ok(mut guard) = self.in_flight.lock() {
            guard.clear();
        }
    }

    pub(super) fn schedule_missing(
        &mut self,
        hwnds: &[isize],
        bus: &Arc<LockFreeShellBus>,
        bridge: Option<&Arc<dyn StageManagerHostBridge>>,
        now: Instant,
    ) {
        let Some(bridge) = bridge else {
            return;
        };
        for &hwnd in hwnds {
            if hwnd == 0 {
                continue;
            }
            if self
                .last_attempt
                .get(&hwnd)
                .is_some_and(|&t| now.saturating_duration_since(t) < BACKFILL_RETRY_COOLDOWN)
            {
                continue;
            }
            {
                let mut guard = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
                if guard.len() >= MAX_CONCURRENT_BACKFILL_TASKS {
                    break;
                }
                if !guard.insert(hwnd) {
                    continue;
                }
            }
            self.last_attempt.insert(hwnd, now);

            let in_flight = Arc::clone(&self.in_flight);
            let bus_tx = Arc::clone(bus);
            let bridge_bg = Arc::clone(bridge);
            bridge.submit_background_mta(Box::new(move || {
                let _guard = InFlightGuard { set: in_flight, hwnd };
                let Some((width, height, mut pixels)) = bridge_bg
                    .capture_minimized_dwm_thumbnail_rgba(
                        hwnd,
                        STAGE_FULL_RES_MAX_EDGE_PX,
                        STAGE_FULL_RES_MAX_EDGE_PX,
                        Duration::from_millis(320),
                    )
                else {
                    return;
                };
                // Convert RGBA8 from DWM thumbnail readback to BGRA8 expected by Stage D3D11 pool.
                for px in pixels.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                }
                if is_valid_non_black_capture(&pixels, width, height) {
                    bus_tx.post(BusEvent::PreMinimizeSnapshot {
                        hwnd,
                        bgra: pixels,
                        width,
                        height,
                    });
                }
            }));
        }
    }
}

/// Scans visible sidebar groups for already-minimized windows that lack a cached thumbnail and
/// schedules bounded background DWM thumbnail capture so cards display real previews instead of
/// falling back permanently to icon-only glass.
pub(super) fn schedule_missing_sidebar_thumbnails(st: &mut OrchestratorState, now: Instant) {
    if !st.engine.config.enabled || !st.engine.config.show_thumbnails {
        return;
    }
    let mut missing = Vec::new();
    for m in &st.topo {
        if is_monitor_fullscreen(st, m) {
            continue;
        }
        let Some(ws) = st.engine.workspaces.get(&m.device) else {
            continue;
        };
        for sid in ws.visible_sidebar_ids() {
            let Some(g) = ws.groups.get(&sid) else {
                continue;
            };
            for &h in g.windows.iter().rev().take(STAGE_GROUP_MAX_VISIBLE_CARDS) {
                if st.wgc.has_full_res_thumbnail(h) {
                    continue;
                }
                let raw = HWND(h as *mut c_void);
                if unsafe { IsWindow(Some(raw)).as_bool() && IsIconic(raw).as_bool() } {
                    missing.push(h);
                }
            }
        }
    }
    if !missing.is_empty() {
        st.thumb_backfill
            .schedule_missing(&missing, &st.bus, st.handle.bridge.as_ref(), now);
    }
}
