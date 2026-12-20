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

