use super::*;

#[test]
fn motion_config_load_persist_and_seq_tracker_behave_cleanly() {
    let tmp = std::env::temp_dir().join("rune_mac_shell_motion_cfg_test.json");
    let _ = fs::remove_file(&tmp);

    let (def, _) = load_or_init_motion_config_at(Some(&tmp), true);
    assert_eq!(def, MotionConfig::default());
    assert!(tmp.exists());

    let mut custom = def;
    custom.measured.dock_autohide_delay_ms = 0;
    custom.reduce_motion_override = Some(true);
    let mtime = persist_motion_config_at(Some(&tmp), &custom);
    assert!(mtime.is_some());

    let (reloaded, _) = load_or_init_motion_config_at(Some(&tmp), false);
    assert_eq!(reloaded.measured.dock_autohide_delay_ms, 0);
    assert!(reloaded.resolve_effective_reduce_motion(false));
    let _ = fs::remove_file(&tmp);

    let mut tracker = DockWindowSeqTracker::default();
    let make_snap = |fg_hwnd: isize, min2: bool| DockSnapshot {
        apps: vec![DockAppEntry {
            app_id: "code".into(),
            title: "Code".into(),
            exe_path: None,
            launch_path: None,
            is_pinned: true,
            is_running: true,
            is_active: fg_hwnd != 0,
            hwnds: vec![101, 102],
            windows: vec![
                shell_win32::DockWindowItem {
                    hwnd: 101,
                    title: "W1".into(),
                    is_active: fg_hwnd == 101,
                    is_minimized: false,
                },
                shell_win32::DockWindowItem {
                    hwnd: 102,
                    title: "W2".into(),
                    is_active: fg_hwnd == 102,
                    is_minimized: min2,
                },
            ],
            is_flashing: false,
            unread_count: 0,
            first_seen_seq: 0,
        }],
        foreground: shell_win32::ForegroundInfo {
            hwnd: fg_hwnd,
            process_name: "Code.exe".into(),
            app_name: "Code".into(),
            window_title: "W1".into(),
        },
        revision: 1,
    };
    tracker.observe_snapshot(&make_snap(101, false));
    tracker.observe_snapshot(&make_snap(102, false));
    assert!(tracker.active_seq_for(102) > tracker.active_seq_for(101));
    tracker.observe_snapshot(&make_snap(101, true));
    assert!(tracker.minimized_seq_for(102) > 0);
}

#[test]
fn p2_01_and_p2_04_settings_commit_keeps_runtime_and_disk_consistent_on_failure() {
    let (mut runtime, _, _, _, cleanup) = make_test_headless_runtime("p2_01_p2_04_commit");

    // 1. Successful persisted commit updates store and disk atomically.
    let initial_recents = runtime.show_recents_enabled();
    let commit = runtime
        .commit_settings_persisted(|cfg| {
            cfg.show_recents = !initial_recents;
        })
        .expect("persisted settings commit should succeed");
    assert!(commit.changed);
    assert_eq!(commit.saved.show_recents, !initial_recents);
    assert_eq!(runtime.settings_snapshot().show_recents, !initial_recents);

    // 2. Replace backing store with an unwritable path (a directory) and switch to live persistence
    //    mode: failed persistence must leave both store and runtime atomics unchanged.
    let bad_dir = std::env::temp_dir().join(format!(
        "nanodock_p2_04_unwritable_settings_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&bad_dir);
    fs::create_dir_all(&bad_dir).expect("create blocking directory at settings path");
    *runtime.settings_store.lock().unwrap() = ShellSettingsStore::load_or_default_at(bad_dir.clone());
    runtime.is_headless = false;

    let before_recents = runtime.show_recents_enabled();
    let before_autohide = runtime.dock_auto_hide_enabled.load(Ordering::Acquire);
    let before_store_recents = runtime.settings_snapshot().show_recents;
    let before_store_autohide = runtime.settings_snapshot().dock_auto_hide;

    runtime.set_show_recents(!before_recents);
    assert_eq!(
        runtime.show_recents_enabled(),
        before_recents,
        "failed persistence must not mutate runtime show_recents"
    );
    assert_eq!(
        runtime.settings_snapshot().show_recents,
        before_store_recents,
        "failed persistence must not mutate settings_store"
    );

    let after_toggle = runtime.toggle_dock_auto_hide();
    assert_eq!(
        after_toggle, before_autohide,
        "failed persistence must return unchanged dock_auto_hide state"
    );
    assert_eq!(
        runtime.dock_auto_hide_enabled.load(Ordering::Acquire),
        before_autohide
    );
    assert_eq!(runtime.settings_snapshot().dock_auto_hide, before_store_autohide);

    let _ = fs::remove_dir_all(&bad_dir);
    for p in cleanup {
        let _ = fs::remove_file(p);
    }
}

#[test]
fn quit_shell_is_idempotent_wakes_both_primary_surfaces_and_guards_confirm_reentrancy() {
    use std::sync::atomic::AtomicUsize;

    use crate::state::runtime::quit_confirm_prompt_for_locale;

    assert_eq!(quit_confirm_prompt_for_locale(UiLocale::ZhCn), "确认退出 NanoDock？");
    assert_eq!(quit_confirm_prompt_for_locale(UiLocale::ZhTw), "確認結束 NanoDock？");
    assert_eq!(quit_confirm_prompt_for_locale(UiLocale::ZhHk), "確認結束 NanoDock？");
    assert_eq!(quit_confirm_prompt_for_locale(UiLocale::EnUs), "Quit NanoDock?");

    let (runtime, primary_wakes, _, _, cleanup) = make_test_headless_runtime("quit_idempotent");
    let dock_wakes = Arc::new(AtomicUsize::new(0));
    let dw = Arc::clone(&dock_wakes);
    runtime.set_dock_wake(Arc::new(move || {
        dw.fetch_add(1, Ordering::AcqRel);
    }));

    let monitor_shutdowns = Arc::new(AtomicUsize::new(0));
    let ms = Arc::clone(&monitor_shutdowns);
    let _ = runtime.monitor_shutdown_cb.set(Arc::new(move || {
        ms.fetch_add(1, Ordering::AcqRel);
    }));
    let archive_shutdowns = Arc::new(AtomicUsize::new(0));
    let as_cnt = Arc::clone(&archive_shutdowns);
    let _ = runtime.archive_shutdown_cb.set(Arc::new(move || {
        as_cnt.fetch_add(1, Ordering::AcqRel);
    }));
    let appmgr_shutdowns = Arc::new(AtomicUsize::new(0));
    let am_cnt = Arc::clone(&appmgr_shutdowns);
    let _ = runtime.appmgr_shutdown_cb.set(Arc::new(move || {
        am_cnt.fetch_add(1, Ordering::AcqRel);
    }));

    runtime
        .workarea_state
        .enforce_menubar_workarea
        .store(true, Ordering::SeqCst);

    let rt = Arc::new(runtime);
    rt.request_user_quit();
    assert!(rt.shell_quitting.load(Ordering::Acquire));
    assert!(!rt.workarea_state.enforce_menubar_workarea.load(Ordering::Acquire));
    assert_eq!(monitor_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(archive_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(appmgr_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(primary_wakes.load(Ordering::Acquire), 1);
    assert_eq!(dock_wakes.load(Ordering::Acquire), 1);

    // Calling quit_shell a second time must not re-run teardown callbacks, while still nudging
    // the Rune event loop exit path.
    rt.quit_shell();
    assert_eq!(monitor_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(archive_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(appmgr_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(primary_wakes.load(Ordering::Acquire), 2);
    assert_eq!(dock_wakes.load(Ordering::Acquire), 2);

    for p in cleanup {
        let _ = fs::remove_file(p);
    }

    // When `protect_exit` is enabled in live mode and a confirmation dialog is already open,
    // a duplicate `request_user_quit` must return immediately without opening a second dialog
    // or mutating `shell_quitting`.
    let (mut live_rt, _, _, _, live_cleanup) = make_test_headless_runtime("quit_confirm_guard");
    live_rt.is_headless = false;
    live_rt
        .core_flags
        .quit_confirm_open
        .store(true, Ordering::SeqCst);
    let live_rt = Arc::new(live_rt);
    live_rt.request_user_quit();
    assert!(!live_rt.shell_quitting.load(Ordering::Acquire));
    assert!(live_rt.core_flags.quit_confirm_open.load(Ordering::Acquire));

    for p in live_cleanup {
        let _ = fs::remove_file(p);
    }
}

