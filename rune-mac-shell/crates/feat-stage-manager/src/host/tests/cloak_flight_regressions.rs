//! Regression unit tests for Stage Manager Issues #13, #14, and #17.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ui::{Rect2D, SidebarEdge, StageCardInput, StageSpringPreset};
use shell_win32::{
    LayeredWindowOps, MinAnimateGuard, MinAnimateOps, MinAnimateState, SavedLayeredAttributes,
    WS_EX_LAYERED_BIT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WS_EX_APPWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

use super::super::cloak::{
    CloakMethod, FlightHandoffPolicy, WindowCloakTable, restore_styles_and_wal_with_ops,
    sanitize_captured_orig_ex_style,
};
use super::super::flight_ctrl::{
    ActiveFlightController, FlightLaunchStyle, NON_PREWARMABLE_HOLD_MAX_MS,
};
use super::super::fullscreen_guard::{
    StageMinAnimateHolder, should_hold_stage_min_animate_guard,
};

#[derive(Default)]
struct CountingLayeredOps {
    ex_styles: Mutex<HashMap<isize, isize>>,
    lwa: Mutex<HashMap<isize, SavedLayeredAttributes>>,
    set_ex_calls: Mutex<Vec<(isize, isize)>>,
    set_lwa_calls: Mutex<Vec<(isize, u8)>>,
}

impl LayeredWindowOps for CountingLayeredOps {
    fn is_window(&self, hwnd: isize) -> bool {
        self.ex_styles.lock().unwrap().contains_key(&hwnd)
    }

    fn get_ex_style(&self, hwnd: isize) -> Option<isize> {
        self.ex_styles.lock().unwrap().get(&hwnd).copied()
    }

    fn set_ex_style(&self, hwnd: isize, ex_style: isize) -> bool {
        self.set_ex_calls.lock().unwrap().push((hwnd, ex_style));
        self.ex_styles.lock().unwrap().insert(hwnd, ex_style);
        true
    }

    fn get_layered_attributes(&self, hwnd: isize) -> Option<SavedLayeredAttributes> {
        self.lwa.lock().unwrap().get(&hwnd).copied()
    }

    fn set_layered_attributes(&self, hwnd: isize, color_key: u32, alpha: u8, flags: u32) -> bool {
        self.set_lwa_calls.lock().unwrap().push((hwnd, alpha));
        self.lwa
            .lock()
            .unwrap()
            .insert(hwnd, SavedLayeredAttributes { color_key, alpha, flags });
        true
    }
}

// =========================================================================
// Issue #13: WS_EX_TOPMOST replay & uncloaked clean_orig_ex_styles guard
// =========================================================================

#[test]
fn sanitize_captured_orig_ex_style_strips_topmost_and_transparent() {
    let polluted = (WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_TRANSPARENT.0) as isize;
    let cleaned = sanitize_captured_orig_ex_style(polluted);
    assert_eq!(cleaned, WS_EX_APPWINDOW.0 as isize);
    assert_eq!(cleaned & (WS_EX_TOPMOST.0 as isize), 0);
    assert_eq!(cleaned & (WS_EX_TRANSPARENT.0 as isize), 0);
}

#[test]
fn restore_styles_and_wal_skips_uncloaked_window_and_clears_clean_style_cache() {
    const FEISHU_HWND: isize = 0x5010;
    let ops = CountingLayeredOps::default();
    let live_ex = WS_EX_APPWINDOW.0 as isize;
    ops.ex_styles.lock().unwrap().insert(FEISHU_HWND, live_ex);

    let mut table = WindowCloakTable::default();
    // Simulate a stale `clean_orig_ex_styles` cache entry (even one carrying WS_EX_TOPMOST)
    // for a window that is NOT actually present in `table.entries`.
    table.insert_test_clean_orig_style(
        FEISHU_HWND,
        (WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0) as isize,
        None,
    );
    assert!(!table.contains(FEISHU_HWND));
    assert!(table.has_clean_orig_style(FEISHU_HWND));

    let mut mutated_hwnds = Vec::new();
    let mut finished_hwnds = Vec::new();
    restore_styles_and_wal_with_ops(
        &[FEISHU_HWND],
        &mut table,
        None,
        &ops,
        |h| mutated_hwnds.push(h),
        |h| finished_hwnds.push(h),
    );

    // Uncloaked window MUST NOT receive any style writeback, SetWindowPos, or DWM/WAL mutation.
    assert!(ops.set_ex_calls.lock().unwrap().is_empty());
    assert!(ops.set_lwa_calls.lock().unwrap().is_empty());
    assert!(mutated_hwnds.is_empty());
    assert!(finished_hwnds.is_empty());
    assert_eq!(ops.ex_styles.lock().unwrap()[&FEISHU_HWND], live_ex);
    // Stale cache entry is cleared on reveal so it cannot pollute future cloak cycles.
    assert!(!table.has_clean_orig_style(FEISHU_HWND));
}

#[test]
fn restore_styles_and_wal_strips_topmost_from_layered_cloak_and_skips_style_write_for_minimized_fallback()
{
    const LAYERED_HWND: isize = 0x5020;
    const MIN_FB_HWND: isize = 0x5021;

    let ops = CountingLayeredOps::default();
    ops.ex_styles.lock().unwrap().insert(
        LAYERED_HWND,
        (WS_EX_APPWINDOW.0 | WS_EX_TRANSPARENT.0) as isize | WS_EX_LAYERED_BIT,
    );
    ops.lwa.lock().unwrap().insert(
        LAYERED_HWND,
        SavedLayeredAttributes { color_key: 0, alpha: 1, flags: 2 },
    );
    ops.ex_styles
        .lock()
        .unwrap()
        .insert(MIN_FB_HWND, WS_EX_APPWINDOW.0 as isize);

    let mut table = WindowCloakTable::default();
    table.insert_test_cloak_entry(
        LAYERED_HWND,
        CloakMethod::LayeredAlpha {
            orig_ex_style: (WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_TRANSPARENT.0) as isize,
            orig_layered: None,
        },
    );
    table.insert_test_clean_orig_style(
        LAYERED_HWND,
        (WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0) as isize,
        None,
    );
    table.insert_test_cloak_entry(
        MIN_FB_HWND,
        CloakMethod::MinimizedFallback {
            saved_normal_rect_px: Some((100, 100, 1200, 800)),
            was_maximized: false,
        },
    );
    table.insert_test_clean_orig_style(
        MIN_FB_HWND,
        (WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0) as isize,
        None,
    );

    let mut mutated_hwnds = Vec::new();
    let mut finished_hwnds = Vec::new();
    restore_styles_and_wal_with_ops(
        &[LAYERED_HWND, MIN_FB_HWND],
        &mut table,
        None,
        &ops,
        |h| mutated_hwnds.push(h),
        |h| finished_hwnds.push(h),
    );

    // LayeredAlpha window restores alpha=255 and strips WS_EX_LAYERED + WS_EX_TRANSPARENT + WS_EX_TOPMOST.
    assert_eq!(ops.lwa.lock().unwrap()[&LAYERED_HWND].alpha, 255);
    assert_eq!(
        ops.ex_styles.lock().unwrap()[&LAYERED_HWND],
        WS_EX_APPWINDOW.0 as isize
    );
    assert_eq!(mutated_hwnds, vec![LAYERED_HWND]);

    // MinimizedFallback window skips style mutation completely while still running DWM/WAL finish.
    assert!(
        ops.set_ex_calls
            .lock()
            .unwrap()
            .iter()
            .all(|&(h, _)| h != MIN_FB_HWND)
    );
    assert_eq!(finished_hwnds, vec![LAYERED_HWND, MIN_FB_HWND]);

    // Both cloak entries and clean style caches are removed after reveal.
    assert!(!table.contains(LAYERED_HWND));
    assert!(!table.contains(MIN_FB_HWND));
    assert!(!table.has_clean_orig_style(LAYERED_HWND));
    assert!(!table.has_clean_orig_style(MIN_FB_HWND));
}

// =========================================================================
// Issue #14: Stage Manager persistent MinAnimateSuppressor lifecycle
// =========================================================================

struct MockMinAnimateOps {
    current: AtomicI32,
    set_log: Mutex<Vec<(i32, u32)>>,
}

impl MockMinAnimateOps {
    fn new(initial: i32) -> Arc<Self> {
        Arc::new(Self {
            current: AtomicI32::new(initial),
            set_log: Mutex::new(Vec::new()),
        })
    }

    fn value(&self) -> i32 {
        self.current.load(Ordering::Acquire)
    }

    fn log(&self) -> Vec<(i32, u32)> {
        self.set_log.lock().unwrap().clone()
    }
}

impl MinAnimateOps for MockMinAnimateOps {
    fn get_min_animate(&self) -> Option<i32> {
        Some(self.current.load(Ordering::Acquire))
    }

    fn set_min_animate(&self, value: i32, update_flags: u32) -> bool {
        self.set_log.lock().unwrap().push((value, update_flags));
        self.current.store(value, Ordering::Release);
        true
    }
}

#[test]
fn stage_min_animate_holder_tracks_enable_disable_reduce_motion_and_drop_restore() {
    assert!(should_hold_stage_min_animate_guard(true, false));
    assert!(!should_hold_stage_min_animate_guard(true, true));
    assert!(!should_hold_stage_min_animate_guard(false, false));
    assert!(!should_hold_stage_min_animate_guard(false, true));

    let ops = MockMinAnimateOps::new(1);
    let state = MinAnimateState::new(Arc::clone(&ops));
    let mut holder: StageMinAnimateHolder<MinAnimateGuard<Arc<MockMinAnimateOps>>> =
        StageMinAnimateHolder::default();

    // Disabled initially -> no suppression, 0 SPI calls.
    assert!(!holder.sync_with(false, false, || state.acquire_with_delay(Duration::ZERO)));
    assert!(!holder.is_active());
    assert_eq!(ops.value(), 1);
    assert!(ops.log().is_empty());

    // Enable Stage Manager (normal motion) -> suppresses OS iMinAnimate (1 -> 0, flags = 0).
    assert!(holder.sync_with(true, false, || state.acquire_with_delay(Duration::ZERO)));
    assert!(holder.is_active());
    assert_eq!(state.active_count(), 1);
    assert_eq!(ops.value(), 0);
    assert_eq!(ops.log(), vec![(0, 0)]);

    // Repeated sync with same state is idempotent (0 extra acquires / SPI calls).
    assert!(!holder.sync_with(true, false, || state.acquire_with_delay(Duration::ZERO)));
    assert_eq!(state.active_count(), 1);
    assert_eq!(ops.log(), vec![(0, 0)]);

    // Turning on reduce_motion drops the guard and restores OS iMinAnimate (0 -> 1, flags = 0).
    assert!(holder.sync_with(true, true, || state.acquire_with_delay(Duration::ZERO)));
    assert!(!holder.is_active());
    assert_eq!(state.active_count(), 0);
    assert_eq!(ops.value(), 1);
    assert_eq!(ops.log(), vec![(0, 0), (1, 0)]);

    // Turning off reduce_motion re-acquires suppression (1 -> 0).
    assert!(holder.sync_with(true, false, || state.acquire_with_delay(Duration::ZERO)));
    assert!(holder.is_active());
    assert_eq!(ops.value(), 0);

    // Disabling Stage Manager releases and restores (0 -> 1).
    assert!(holder.sync_with(false, false, || state.acquire_with_delay(Duration::ZERO)));
    assert!(!holder.is_active());
    assert_eq!(ops.value(), 1);

    // Re-enable then drop the holder directly (service exit) -> RAII Drop restores OS iMinAnimate.
    assert!(holder.sync_with(true, false, || state.acquire_with_delay(Duration::ZERO)));
    assert_eq!(ops.value(), 0);
    drop(holder);
    assert_eq!(state.active_count(), 0);
    assert_eq!(ops.value(), 1);
}

#[test]
fn stage_min_animate_holder_is_noop_when_os_min_animate_already_zero() {
    let ops = MockMinAnimateOps::new(0);
    let state = MinAnimateState::new(Arc::clone(&ops));
    let mut holder: StageMinAnimateHolder<MinAnimateGuard<Arc<MockMinAnimateOps>>> =
        StageMinAnimateHolder::default();

    assert!(holder.sync_with(true, false, || state.acquire_with_delay(Duration::ZERO)));
    assert!(holder.is_active());
    assert_eq!(ops.value(), 0);
    assert!(ops.log().is_empty());

    holder.release();
    assert_eq!(ops.value(), 0);
    assert!(
        ops.log().is_empty(),
        "must never write iMinAnimate=1 when OS originally had iMinAnimate=0"
    );
}

// =========================================================================
// Issue #17: Async iconic restore & post-landing cover race
// =========================================================================

fn launch_non_prewarmable_incoming_flight(
    ctrl: &mut ActiveFlightController,
    gpu: &super::super::overlay_scene::StageGpuShared,
    hwnd: isize,
) {
    let slot = Rect2D::from_xywh(12.0, 120.0, 208.0, 140.0);
    let desk = Rect2D::from_xywh(320.0, 80.0, 1080.0, 820.0);
    let cards = [StageCardInput {
        hwnd,
        desktop_rect_dip: desk,
    }];
    let mut policies = HashMap::new();
    policies.insert(hwnd, FlightHandoffPolicy::NonPrewarmableHold180ms);
    let srvs = HashMap::new();
    ctrl.launch_group_flight(
        "MON1",
        slot,
        SidebarEdge::Left,
        0.0,
        true,
        &cards,
        &[hwnd],
        &[],
        &srvs,
        &policies,
        &gpu.fallback_card_srv,
        FlightLaunchStyle {
            spring_preset: StageSpringPreset::Apple,
            arc_amp: 1.0,
            is_single_extract: false,
        },
        false,
        None,
    );
}

fn advance_until_landed(
    ctrl: &mut ActiveFlightController,
    now: &mut Instant,
    is_iconic: impl Fn(isize) -> bool,
) -> Instant {
    for _ in 0..240 {
        *now += Duration::from_millis(8);
        let out = ctrl.tick_with(0.008, false, |_, _| false, &is_iconic, *now);
        if !out.arrived_in_by_mon.is_empty() {
            return *now;
        }
    }
    panic!("incoming flight did not land within 240 ticks");
}

#[test]
fn flight_cover_stays_held_while_iconic_even_with_stale_wgc_frames_then_releases_after_post_restore_frame()
{
    let Ok(gpu) = super::super::overlay_scene::StageGpuShared::new() else {
        return;
    };
    const HWND_APP: isize = 0x7001;
    let mut ctrl = ActiveFlightController::default();
    launch_non_prewarmable_incoming_flight(&mut ctrl, &gpu, HWND_APP);

    let iconic = Cell::new(true);
    let latest_frame_at: Cell<Option<Instant>> = Cell::new(None);
    let mut now = Instant::now();
    let landed = advance_until_landed(&mut ctrl, &mut now, |_| iconic.get());

    // Simulate process_flight_arrivals arming awaiting_restore after async SC_RESTORE.
    assert!(ctrl.mark_awaiting_restore(HWND_APP, true, true, landed, None));

    // Even if WGC delivers a stale/transitional frame while IsIconic is still true, cover MUST
    // remain held and MUST NOT emit restored_from_iconic yet.
    for step in 1..=15 {
        now += Duration::from_millis(8);
        if step == 3 {
            latest_frame_at.set(Some(now));
        }
        let out = ctrl.tick_with(
            0.008,
            false,
            |_, since| latest_frame_at.get().is_some_and(|t| t >= since),
            |_| iconic.get(),
            now,
        );
        assert!(out.restored_from_iconic.is_empty());
        assert!(
            ctrl.is_animating(),
            "cover dropped prematurely while window was still IsIconic (step={step})"
        );
    }

    // Window completes async SC_RESTORE (`IsIconic -> !IsIconic`) at `now = T_restore`.
    iconic.set(false);
    now += Duration::from_millis(8);
    let restored_at = now;
    let out = ctrl.tick_with(
        0.008,
        false,
        |_, since| latest_frame_at.get().is_some_and(|t| t >= since),
        |_| iconic.get(),
        now,
    );
    assert_eq!(out.restored_from_iconic.len(), 1);
    assert_eq!(out.restored_from_iconic[0].hwnd, HWND_APP);
    assert!(out.restored_from_iconic[0].should_activate);
    assert!(out.restored_from_iconic[0].was_minimized_fallback);
    assert!(!out.restored_from_iconic[0].timed_out);
    assert!(
        ctrl.is_animating(),
        "cover must stay held on the transition tick until a post-restore WGC frame arrives"
    );

    // Next tick: old frame timestamp was BEFORE `restored_at`, so cover MUST still hold!
    now += Duration::from_millis(8);
    let out = ctrl.tick_with(
        0.008,
        false,
        |_, since| latest_frame_at.get().is_some_and(|t| t >= since),
        |_| iconic.get(),
        now,
    );
    assert!(out.restored_from_iconic.is_empty());
    assert!(
        ctrl.is_animating(),
        "stale pre-restore frame must not satisfy post-restore fresh-frame check"
    );

    // Post-restore WGC frame arrives (`t >= restored_at`): cover now releases cleanly!
    now += Duration::from_millis(8);
    assert!(now >= restored_at);
    latest_frame_at.set(Some(now));
    let _ = ctrl.tick_with(
        0.008,
        false,
        |_, since| latest_frame_at.get().is_some_and(|t| t >= since),
        |_| iconic.get(),
        now,
    );
    assert!(
        !ctrl.is_animating(),
        "cover should release immediately once fresh WGC frame arrives after restored_at"
    );
    assert!(
        now.duration_since(landed).as_millis() < u128::from(NON_PREWARMABLE_HOLD_MAX_MS),
        "early post-restore release should happen well before safety timeout"
    );
}

#[test]
fn flight_cover_high_refresh_rate_240hz_does_not_drop_cover_early_on_12_frames() {
    let Ok(gpu) = super::super::overlay_scene::StageGpuShared::new() else {
        return;
    };
    const HWND_APP: isize = 0x7002;
    let mut ctrl = ActiveFlightController::default();
    launch_non_prewarmable_incoming_flight(&mut ctrl, &gpu, HWND_APP);

    let mut now = Instant::now();
    let landed = advance_until_landed(&mut ctrl, &mut now, |_| true);
    assert!(ctrl.mark_awaiting_restore(HWND_APP, false, true, landed, None));

    // Simulate 40 frames at 240 Hz (~4ms/frame = 160ms < 380ms): previously the fixed 12-frame
    // counter dropped the cover after only ~48ms!
    for _ in 0..40 {
        now += Duration::from_millis(4);
        let _ = ctrl.tick_with(0.004, false, |_, _| false, |_| true, now);
        assert!(
            ctrl.is_animating(),
            "240Hz ticks must not prematurely expire time-based post-landing hold"
        );
    }
    assert!(now.duration_since(landed) < Duration::from_millis(NON_PREWARMABLE_HOLD_MAX_MS));
}

#[test]
fn flight_cover_safety_timeout_releases_hung_iconic_window_and_emits_unfreeze_notification() {
    let Ok(gpu) = super::super::overlay_scene::StageGpuShared::new() else {
        return;
    };
    const HWND_HUNG: isize = 0x7003;
    let mut ctrl = ActiveFlightController::default();
    launch_non_prewarmable_incoming_flight(&mut ctrl, &gpu, HWND_HUNG);

    let mut now = Instant::now();
    let landed = advance_until_landed(&mut ctrl, &mut now, |_| true);
    assert!(ctrl.mark_awaiting_restore(HWND_HUNG, true, true, landed, None));

    let mut timeout_notice = None;
    for _ in 0..80 {
        now += Duration::from_millis(10);
        let out = ctrl.tick_with(0.010, false, |_, _| false, |_| true, now);
        if let Some(item) = out.restored_from_iconic.into_iter().next() {
            timeout_notice = Some(item);
        }
        if !ctrl.is_animating() {
            break;
        }
    }

    assert!(
        !ctrl.is_animating(),
        "hung iconic window must still release cover at safety timeout"
    );
    assert!(
        now.duration_since(landed) >= Duration::from_millis(NON_PREWARMABLE_HOLD_MAX_MS),
        "cover must not time out before NON_PREWARMABLE_HOLD_MAX_MS"
    );
    let notice = timeout_notice.expect("timeout must still emit unfreeze notification");
    assert_eq!(notice.hwnd, HWND_HUNG);
    assert!(notice.timed_out);
    assert!(
        !notice.should_activate,
        "must not try to force-activate a window that is still IsIconic at timeout"
    );
}

// =========================================================================
// Stage Manager BUG 1/2/3 regressions: maximize restore, placement coords,
// and landed full-res texture preservation
// =========================================================================

#[test]
fn maximize_detection_and_restore_policies_preserve_maximized_state_across_minimize() {
    use super::super::cloak::{detect_was_maximized_for_cloak, should_bypass_layered_cloak};
    use super::super::cloak_reveal::should_restore_via_show_maximized;
    use windows::Win32::UI::WindowsAndMessaging::{
        SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWNORMAL, WPF_RESTORETOMAXIMIZED,
    };

    // Already-minimized maximized window reports SW_SHOWMINIMIZED + WPF_RESTORETOMAXIMIZED.
    assert!(detect_was_maximized_for_cloak(
        SW_SHOWMINIMIZED.0 as u32,
        WPF_RESTORETOMAXIMIZED.0,
        false,
    ));
    assert!(detect_was_maximized_for_cloak(
        SW_SHOWMAXIMIZED.0 as u32,
        0,
        false,
    ));
    assert!(detect_was_maximized_for_cloak(
        SW_SHOWNORMAL.0 as u32,
        0,
        true,
    ));
    assert!(!detect_was_maximized_for_cloak(
        SW_SHOWMINIMIZED.0 as u32,
        0,
        false,
    ));

    // Already-iconic windows must bypass LayeredAlpha so SWP_FRAMECHANGED never races minimize.
    assert!(should_bypass_layered_cloak(true, false, false));
    assert!(!should_bypass_layered_cloak(false, false, false));

    // Non-elevated maximized windows restore explicitly via SW_SHOWMAXIMIZED; UIPI stays atomic SC_RESTORE.
    assert!(should_restore_via_show_maximized(false, true, false));
    assert!(should_restore_via_show_maximized(false, false, true));
    assert!(should_restore_via_show_maximized(false, true, true));
    assert!(!should_restore_via_show_maximized(true, true, true));
    assert!(!should_restore_via_show_maximized(false, false, false));
}

#[test]
fn workspace_normal_rect_and_dwm_frame_compensation_prevent_restore_position_drift() {
    use super::super::filter::{
        compensate_dwm_frame_for_set_window_pos, workspace_normal_rect_to_screen_px,
    };

    // Primary monitor with a 42px top MenuBar workarea inset: rcNormalPosition is in workspace coords.
    let mon = (0, 0, 2560, 1440);
    let work = (0, 42, 2560, 1440);
    let normal_workspace = (200, 100, 1400, 900);
    assert_eq!(
        workspace_normal_rect_to_screen_px(normal_workspace, mon, work),
        (200, 142, 1400, 942)
    );

    // Secondary monitor on the left with a 36px top workarea inset.
    let left_mon = (-1920, 0, 0, 1080);
    let left_work = (-1920, 36, 0, 1080);
    assert_eq!(
        workspace_normal_rect_to_screen_px((-1700, 80, -500, 800), left_mon, left_work),
        (-1700, 116, -500, 836)
    );

    // DWM invisible resize borders (7px left/right/bottom) must be restored for SetWindowPos.
    let raw_rc = (193, 142, 1407, 949);
    let ext_rc = (200, 142, 1400, 942);
    assert_eq!(
        compensate_dwm_frame_for_set_window_pos((300, 200, 1500, 1000), raw_rc, ext_rc),
        (293, 200, 1507, 1007)
    );
}

#[test]
fn landed_flight_locks_full_res_srv_and_rejects_miniature_post_restore_wgc_frames() {
    use super::super::thumb_fallback::{
        is_plausible_restored_frame_size, should_lock_landed_flight_srv,
    };

    assert!(should_lock_landed_flight_srv(true, true, true));
    assert!(!should_lock_landed_flight_srv(true, false, true));
    assert!(!should_lock_landed_flight_srv(true, true, false));
    assert!(!should_lock_landed_flight_srv(false, true, true));

    // Minimized titlebar strip (160x28) or scaled-down transitional frame (<50% window size) rejected.
    assert!(!is_plausible_restored_frame_size(160, 28, 1920, 1080));
    assert!(!is_plausible_restored_frame_size(512, 288, 1920, 1080));
    assert!(!is_plausible_restored_frame_size(1920, 400, 1920, 1080));
    // Full native restored frames pass cleanly.
    assert!(is_plausible_restored_frame_size(1920, 1080, 1920, 1080));
    assert!(is_plausible_restored_frame_size(1280, 720, 1280, 720));
    assert!(is_plausible_restored_frame_size(160, 120, 160, 120));
}

// =========================================================================
// Issue #20: Cross-thread screenshot yield exit race & narrowed fullscreen
// game classification
// =========================================================================

#[test]
fn issue20_screenshot_yield_exit_race_defers_then_restores_once_global_clears() {
    use super::super::overlay_wnd::{
        YieldExitZOrderDecision, YieldExitZOrderInput, resolve_overlay_yield_zorder_transition,
    };

    // Enter screenshot yield -> no restore, no pending flag.
    let enter = resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
        was_yielded: false,
        next_yielded: true,
        global_yielded: true,
        pending_restore: false,
        any_visible_sidebar_missing_topmost: false,
    });
    assert_eq!(
        enter,
        YieldExitZOrderDecision {
            next_pending_restore: false,
            should_restore_now: false,
        }
    );

    // Event 1 (race): `status_poller` delivers `screenshot_yielded = false` before
    // `autohide_poller` clears the global `OVERLAY_SCREENSHOT_YIELDED` flag.
    // Must preserve `pending_zorder_restore_after_yield` instead of swallowing restoration.
    let event1 = resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
        was_yielded: true,
        next_yielded: false,
        global_yielded: true,
        pending_restore: false,
        any_visible_sidebar_missing_topmost: true,
    });
    assert_eq!(
        event1,
        YieldExitZOrderDecision {
            next_pending_restore: true,
            should_restore_now: false,
        }
    );

    // Intermediate event while global yield is still active keeps the pending bit armed.
    let intermediate = resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
        was_yielded: false,
        next_yielded: false,
        global_yielded: true,
        pending_restore: event1.next_pending_restore,
        any_visible_sidebar_missing_topmost: true,
    });
    assert_eq!(
        intermediate,
        YieldExitZOrderDecision {
            next_pending_restore: true,
            should_restore_now: false,
        }
    );

    // Event 2: `autohide_poller` clears the global yield flag and posts
    // `OverlayYieldChanged { screenshot_yielded: false }`. Even though `was_yielded` is already
    // `false`, pending restoration MUST fire and clear the pending bit.
    let event2 = resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
        was_yielded: false,
        next_yielded: false,
        global_yielded: false,
        pending_restore: intermediate.next_pending_restore,
        any_visible_sidebar_missing_topmost: true,
    });
    assert_eq!(
        event2,
        YieldExitZOrderDecision {
            next_pending_restore: false,
            should_restore_now: true,
        }
    );

    // Subsequent steady-state event once topmost is healthy performs no redundant restore.
    let steady = resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
        was_yielded: false,
        next_yielded: false,
        global_yielded: false,
        pending_restore: event2.next_pending_restore,
        any_visible_sidebar_missing_topmost: false,
    });
    assert_eq!(
        steady,
        YieldExitZOrderDecision {
            next_pending_restore: false,
            should_restore_now: false,
        }
    );
}

#[test]
fn issue20_yield_zorder_transition_self_heals_missing_topmost_and_resets_on_reentry() {
    use super::super::overlay_wnd::{
        YieldExitZOrderDecision, YieldExitZOrderInput, resolve_overlay_yield_zorder_transition,
    };

    // Unyielded visible sidebar whose `WS_EX_TOPMOST` was stripped externally self-heals.
    assert_eq!(
        resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
            was_yielded: false,
            next_yielded: false,
            global_yielded: false,
            pending_restore: false,
            any_visible_sidebar_missing_topmost: true,
        }),
        YieldExitZOrderDecision {
            next_pending_restore: false,
            should_restore_now: true,
        }
    );

    // Re-entering screenshot yield while a deferred restore is pending cleanly resets the flag.
    assert_eq!(
        resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
            was_yielded: false,
            next_yielded: true,
            global_yielded: true,
            pending_restore: true,
            any_visible_sidebar_missing_topmost: true,
        }),
        YieldExitZOrderDecision {
            next_pending_restore: false,
            should_restore_now: false,
        }
    );

    // Normal uncontested exit (global already cleared) restores immediately.
    assert_eq!(
        resolve_overlay_yield_zorder_transition(YieldExitZOrderInput {
            was_yielded: true,
            next_yielded: false,
            global_yielded: false,
            pending_restore: false,
            any_visible_sidebar_missing_topmost: false,
        }),
        YieldExitZOrderDecision {
            next_pending_restore: false,
            should_restore_now: true,
        }
    );
}

#[test]
fn issue20_fullscreen_game_probe_excludes_non_whitelist_borderless_apps_but_keeps_real_games() {
    use super::super::filter::{FullscreenGameProbe, is_fullscreen_game_or_exclusive_probe};
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW;

    // Non-whitelist borderless / WS_POPUP fullscreen desktop apps must NOT be misclassified
    // as fullscreen games so Stage Manager keeps the 14px edge WakeStrip available.
    for (class_name, exe_file_name) in [
        ("WailsWebviewWindow", Some("Magpie.exe")),
        ("Notepad++", Some("notepad++.exe")),
        ("org.wezfurlong.wezterm", Some("wezterm-gui.exe")),
        ("WezTerm", Some("wezterm-gui.exe")),
        ("CustomBorderlessFullscreenWindow", Some("custom_editor.exe")),
        ("Qt662QWindowIcon", Some("vlc.exe")),
        ("Chrome_WidgetWin_1", Some("chrome.exe")),
    ] {
        assert!(
            !is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
                covers_monitor: true,
                is_d3d_exclusive_fullscreen: false,
                class_name,
                exe_file_name,
                ex_style: 0,
            }),
            "desktop app ({class_name}, {exe_file_name:?}) must not be classified as fullscreen game"
        );
    }

    // Real game-engine window classes still classify as fullscreen games even when anti-cheat
    // hides the executable path.
    for game_class in [
        "UnityWndClass",
        "UnrealWindow",
        "SDL_app",
        "GLFW30",
        "Valve001",
        "Godot_Engine",
        "Respawn001",
        "W2ViewportClass",
        "LWJGL",
    ] {
        assert!(
            is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
                covers_monitor: true,
                is_d3d_exclusive_fullscreen: false,
                class_name: game_class,
                exe_file_name: None,
                ex_style: 0,
            }),
            "game engine class {game_class} must classify as fullscreen game"
        );
    }

    // Known game executables classify as fullscreen games regardless of custom window class.
    for game_exe in [
        "VALORANT-Win64-Shipping.exe",
        "cs2.exe",
        "GenshinImpact.exe",
        "Cyberpunk2077.exe",
    ] {
        assert!(
            is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
                covers_monitor: true,
                is_d3d_exclusive_fullscreen: false,
                class_name: "CustomGameViewportClass",
                exe_file_name: Some(game_exe),
                ex_style: 0,
            }),
            "game exe {game_exe} must classify as fullscreen game"
        );
    }

    // Exclusive D3D fullscreen (`QUNS_RUNNING_D3D_FULL_SCREEN`) always classifies as fullscreen game.
    assert!(is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
        covers_monitor: true,
        is_d3d_exclusive_fullscreen: true,
        class_name: "CustomDX12Window",
        exe_file_name: Some("unlisted_game.exe"),
        ex_style: 0,
    }));

    // Non-covering windows, protected system classes, and tool/transparent overlays never match.
    assert!(!is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
        covers_monitor: false,
        is_d3d_exclusive_fullscreen: true,
        class_name: "UnrealWindow",
        exe_file_name: Some("cs2.exe"),
        ex_style: 0,
    }));
    assert!(!is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
        covers_monitor: true,
        is_d3d_exclusive_fullscreen: true,
        class_name: "Progman",
        exe_file_name: Some("explorer.exe"),
        ex_style: 0,
    }));
    assert!(!is_fullscreen_game_or_exclusive_probe(&FullscreenGameProbe {
        covers_monitor: true,
        is_d3d_exclusive_fullscreen: false,
        class_name: "UnityWndClass",
        exe_file_name: Some("cs2.exe"),
        ex_style: WS_EX_TOOLWINDOW.0,
    }));
}

#[test]
fn alt_tab_external_foreground_defers_iconic_restore_only_for_activated_window() {
    use super::super::cloak::should_defer_external_iconic_restore;

    const APP_B: isize = 0x8201;
    const APP_B_COMPANION: isize = 0x8202;

    // External Alt+Tab activated APP_B while it is still IsIconic -> defer restore so Stage
    // Manager does not race Windows' queued SC_RESTORE and unmaximize APP_B.
    assert!(should_defer_external_iconic_restore(
        APP_B,
        Some(APP_B),
        true
    ));
    // Companion window in the same stage group was NOT restored by Alt+Tab -> restore normally.
    assert!(!should_defer_external_iconic_restore(
        APP_B_COMPANION,
        Some(APP_B),
        true
    ));
    // Already non-iconic (e.g. LayeredAlpha or OS restore already finished) -> no deferral needed.
    assert!(!should_defer_external_iconic_restore(
        APP_B,
        Some(APP_B),
        false
    ));
    // Sidebar / Dock initiated switch (`external_activated_hwnd == None`) -> restore immediately.
    assert!(!should_defer_external_iconic_restore(APP_B, None, true));
}

#[test]
fn detect_was_maximized_ignores_stale_restore_to_max_flag_on_live_normal_or_f11_window() {
    use super::super::cloak::detect_was_maximized_for_cloak;
    use windows::Win32::UI::WindowsAndMessaging::{
        SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWNORMAL, WPF_RESTORETOMAXIMIZED,
    };

    // Live normal or borderless/F11 fullscreen window (`SW_SHOWNORMAL`, `!is_zoomed`) carrying a
    // stale `WPF_RESTORETOMAXIMIZED` bit must NOT be misclassified as maximized.
    assert!(!detect_was_maximized_for_cloak(
        SW_SHOWNORMAL.0 as u32,
        WPF_RESTORETOMAXIMIZED.0,
        false,
    ));
    // Minimized window with `WPF_RESTORETOMAXIMIZED` and live maximized windows still match.
    assert!(detect_was_maximized_for_cloak(
        SW_SHOWMINIMIZED.0 as u32,
        WPF_RESTORETOMAXIMIZED.0,
        false,
    ));
    assert!(detect_was_maximized_for_cloak(
        SW_SHOWMAXIMIZED.0 as u32,
        0,
        false,
    ));
    assert!(detect_was_maximized_for_cloak(
        SW_SHOWNORMAL.0 as u32,
        0,
        true,
    ));
}

#[test]
fn fast_alt_tab_return_after_outgoing_guard_is_not_swallowed_by_950ms_start_guard() {
    use crate::ui::{
        STAGE_FLIGHT_INTERRUPT_GUARD_MS, STAGE_FLIGHT_START_GUARD_MS, StageEffect,
        StageManagerConfig, StageManagerEngine, StageWindowRecord,
    };

    let mut eng = StageManagerEngine::new(StageManagerConfig {
        enabled: true,
        group_same_app_windows_together: false,
        ..Default::default()
    });
    let r = Rect2D::from_xywh(0.0, 0.0, 1920.0, 1080.0);
    let mk = |hwnd: isize, key: &str| StageWindowRecord {
        hwnd,
        owner_pid: hwnd as u32,
        monitor_device: "MON1".into(),
        app_key: key.into(),
        desktop_rect_dip: r,
        dpi_scale: 1.0,
        is_minimized: false,
        owned_popups: Vec::new(),
        pre_drag_rect_dip: None,
        origin_stage_id: None,
    };
    eng.upsert_window(mk(10, "app_a"));
    eng.upsert_window(mk(20, "app_b"));
    eng.on_flight_landing("MON1", &[20], 100);

    // Alt+Tab from B (20) to A (10) at t = 1000: outgoing B gets only the 220ms interrupt guard.
    let to_a = eng.on_external_foreground_with_cloak_hint(10, 1_000, true);
    assert!(to_a.iter().any(|e| matches!(
        e,
        StageEffect::BeginFlightTransition { outgoing_hwnds, .. } if outgoing_hwnds == &vec![20]
    )));
    eng.mark_transition_started("MON1", 1_000);
    eng.mark_self_mutation_for(&[20], 1_000, STAGE_FLIGHT_INTERRUPT_GUARD_MS);

    // Quick Alt+Tab back to B at t = 1300 (well below 950ms start guard) must succeed cleanly.
    const { assert!(300 < STAGE_FLIGHT_START_GUARD_MS) };
    let back_to_b = eng.on_external_foreground_with_cloak_hint(20, 1_300, true);
    assert!(back_to_b.iter().any(|e| matches!(
        e,
        StageEffect::ShowWindowGroup { hwnds, focus_hwnd: Some(20), .. } if hwnds == &vec![20]
    )));
}
