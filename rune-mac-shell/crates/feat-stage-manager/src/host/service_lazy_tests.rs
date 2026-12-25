use super::*;
use windows::Win32::System::Threading::WaitForSingleObject;

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let dl = Instant::now() + timeout;
    while Instant::now() < dl {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    pred()
}

#[test]
fn disabled_start_spawns_zero_workers_and_preserves_dormant_state() {
    let cfg = StageManagerConfig { enabled: false, ..Default::default() };
    let bridge: Arc<dyn StageManagerHostBridge> =
        Arc::new(DefaultStageManagerHostBridge::new(vec![0x101, 0], None, None));
    let svc = StageManagerService::start_with_test_runner(cfg, Some(bridge), None)
        .expect("dormant start");
    let h = svc.handle();

    assert!(!svc.is_worker_active());
    assert!(!h.is_enabled());
    assert_eq!(h.runtime.lock().unwrap().generation, 0);

    h.register_own_hwnd(0x102);
    h.unregister_own_hwnd(0x101);
    h.set_shell_overlay_anchors(vec![0x201, 0x202, 0x201, 0], 0x202);
    h.set_desktop_widgets_hwnds(vec![0x301, 0x302]);
    h.set_overlay_yield_state(true, Some(0x401), vec![(0, 0, 1920, 1080)]);
    h.set_reduce_motion_override(true);
    h.notify_display_changed();
    h.notify_theme_changed();
    h.on_dock_app_click("MON1", "app", false);
    h.eject_or_stash_active_app("MON1", "app");
    h.update_config(StageManagerConfig {
        enabled: false,
        show_recent_apps_sidebar: false,
        ..Default::default()
    });

    assert!(!svc.is_worker_active());
    assert_eq!(h.runtime.lock().unwrap().generation, 0);
    assert!(h.own_hwnds.lock().unwrap().contains(&0x102));
    assert!(!h.own_hwnds.lock().unwrap().contains(&0x101));
    assert_eq!(h.shell_anchors().as_slice(), &[0x201, 0x202]);
    assert_eq!(h.popover_hwnd(), 0x202);
    assert_eq!(h.desktop_widgets_hwnds.load().as_slice(), &[0x301, 0x302]);
    assert_eq!(
        h.overlay_yield_snapshot(),
        OverlayYieldSnapshot {
            screenshot_yielded: true,
            non_topmost_target_hwnd: Some(0x401),
            fullscreen_monitor_rects: vec![(0, 0, 1920, 1080)],
        }
    );
    assert!(h.reduce_motion_override());
    assert!(!h.current_config().show_recent_apps_sidebar);
}

#[test]
fn lazy_start_via_hotkey_and_config_inherits_dormant_state_and_reclaims_on_disable() {
    let starts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(None::<(bool, OverlayYieldSnapshot, Vec<isize>, Vec<isize>, bool)>));
    let starts_cb = Arc::clone(&starts);
    let seen_cb = Arc::clone(&seen);
    let runner: TestWorkerRunnerFn = Arc::new(move |h, bus| {
        starts_cb.fetch_add(1, Ordering::AcqRel);
        let own = h.own_hwnds.lock().unwrap().contains(&0x501);
        *seen_cb.lock().unwrap() = Some((
            h.reduce_motion_override() && bus.is_reduce_motion_override(),
            h.overlay_yield_snapshot(),
            h.shell_anchors().as_ref().clone(),
            h.desktop_widgets_hwnds.load().as_ref().clone(),
            own && bus.is_screenshot_yielded() && bus.is_stage_enabled(),
        ));
        while !bus.is_shutdown() {
            unsafe {
                let _ = WaitForSingleObject(bus.wake_handle(), 50);
            }
        }
    });

    let bridge: Arc<dyn StageManagerHostBridge> =
        Arc::new(DefaultStageManagerHostBridge::new(vec![0x501], None, None));
    let svc = StageManagerService::start_with_test_runner(
        StageManagerConfig { enabled: false, ..Default::default() },
        Some(bridge),
        Some(runner),
    )
    .expect("start");
    let h = svc.handle();
    assert!(!svc.is_worker_active());
    assert_eq!(starts.load(Ordering::Acquire), 0);

    h.set_shell_overlay_anchors(vec![0x601, 0x602], 0x602);
    h.set_desktop_widgets_hwnds(vec![0x701]);
    h.set_overlay_yield_state(true, Some(0x801), vec![(0, 0, 2560, 1440)]);
    h.set_reduce_motion_override(true);

    // Hotkey toggle while dormant must flip config to enabled and lazily start T4.
    h.notify_hotkey_toggle();
    assert!(h.is_enabled());
    assert!(wait_until(Duration::from_secs(2), || starts.load(Ordering::Acquire) == 1));
    assert!(svc.is_worker_active());
    let snap = seen.lock().unwrap().clone().expect("worker observed state");
    assert_eq!(
        snap,
        (
            true,
            OverlayYieldSnapshot {
                screenshot_yielded: true,
                non_topmost_target_hwnd: Some(0x801),
                fullscreen_monitor_rects: vec![(0, 0, 2560, 1440)],
            },
            vec![0x601, 0x602],
            vec![0x701],
            true,
        )
    );

    // Hotkey toggle while active must disable and reclaim worker completely.
    h.notify_hotkey_toggle();
    assert!(!h.is_enabled());
    assert!(wait_until(Duration::from_secs(2), || !svc.is_worker_active()));

    // Re-enable via update_config, then disable via toggle_enabled.
    h.update_config(StageManagerConfig { enabled: true, ..Default::default() });
    assert!(wait_until(Duration::from_secs(2), || starts.load(Ordering::Acquire) == 2));
    let after = h.toggle_enabled();
    assert!(!after.enabled);
    assert!(wait_until(Duration::from_secs(2), || !svc.is_worker_active()));
}

#[test]
fn rapid_toggle_generation_handoff_never_overlaps_or_blocks_caller() {
    let concurrent = Arc::new(AtomicUsize::new(0));
    let max_concurrent = Arc::new(AtomicUsize::new(0));
    let entered = Arc::new(AtomicUsize::new(0));
    let c_cb = Arc::clone(&concurrent);
    let m_cb = Arc::clone(&max_concurrent);
    let e_cb = Arc::clone(&entered);

    let runner: TestWorkerRunnerFn = Arc::new(move |_h, bus| {
        let cur = c_cb.fetch_add(1, Ordering::AcqRel) + 1;
        m_cb.fetch_max(cur, Ordering::AcqRel);
        e_cb.fetch_add(1, Ordering::AcqRel);
        thread::sleep(Duration::from_millis(4));
        while !bus.is_shutdown() {
            unsafe {
                let _ = WaitForSingleObject(bus.wake_handle(), 20);
            }
        }
        thread::sleep(Duration::from_millis(2));
        c_cb.fetch_sub(1, Ordering::AcqRel);
    });

    let svc = StageManagerService::start_with_test_runner(
        StageManagerConfig { enabled: false, ..Default::default() },
        None,
        Some(runner),
    )
    .expect("start");
    let h = svc.handle();

    // 25 rapid toggles end in enabled=true; caller must never block on join().
    let t0 = Instant::now();
    for _ in 0..25 {
        let _ = h.toggle_enabled();
    }
    assert!(t0.elapsed() < Duration::from_millis(500));
    assert!(h.is_enabled());
    assert!(wait_until(Duration::from_secs(3), || {
        entered.load(Ordering::Acquire) >= 1 && concurrent.load(Ordering::Acquire) == 1
    }));
    assert_eq!(max_concurrent.load(Ordering::Acquire), 1);

    // Final disable reclaims all workers; Drop joins cleanly with zero overlap.
    let _ = h.toggle_enabled();
    assert!(wait_until(Duration::from_secs(3), || !svc.is_worker_active()));
    drop(svc);
    assert_eq!(concurrent.load(Ordering::Acquire), 0);
    assert_eq!(max_concurrent.load(Ordering::Acquire), 1);
}
