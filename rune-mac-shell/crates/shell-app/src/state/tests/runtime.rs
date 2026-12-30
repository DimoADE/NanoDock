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
fn batch_minimizing_multi_window_app_restores_primary_main_window_instead_of_last_secondary() {
    let mut tracker = DockWindowSeqTracker::default();
    let make_multi = |fg_hwnd: isize, min_flags: [bool; 3]| DockSnapshot {
        apps: vec![DockAppEntry {
            app_id: "wechat".into(),
            title: "WeChat".into(),
            exe_path: None,
            launch_path: None,
            is_pinned: true,
            is_running: true,
            is_active: fg_hwnd != 0,
            hwnds: vec![201, 202, 203],
            windows: vec![
                shell_win32::DockWindowItem {
                    hwnd: 201,
                    title: "Main Window".into(),
                    is_active: fg_hwnd == 201,
                    is_minimized: min_flags[0],
                },
                shell_win32::DockWindowItem {
                    hwnd: 202,
                    title: "Image Viewer".into(),
                    is_active: fg_hwnd == 202,
                    is_minimized: min_flags[1],
                },
                shell_win32::DockWindowItem {
                    hwnd: 203,
                    title: "Mini Program".into(),
                    is_active: fg_hwnd == 203,
                    is_minimized: min_flags[2],
                },
            ],
            is_flashing: false,
            unread_count: 0,
            first_seen_seq: 0,
        }],
        foreground: shell_win32::ForegroundInfo {
            hwnd: fg_hwnd,
            process_name: "Weixin.exe".into(),
            app_name: "WeChat".into(),
            window_title: "Main Window".into(),
        },
        revision: 1,
    };

    // Main window (201) is foreground while secondary windows (202, 203) are open behind it.
    tracker.observe_snapshot(&make_multi(201, [false, false, false]));
    // All 3 windows minimize in the same snapshot -> main window (201) must win highest minimized_seq.
    tracker.observe_snapshot(&make_multi(0, [true, true, true]));
    assert!(
        tracker.minimized_seq_for(201) > tracker.minimized_seq_for(202)
            && tracker.minimized_seq_for(201) > tracker.minimized_seq_for(203),
        "same-frame batch minimize must rank primary window highest: {:?}",
        (
            tracker.minimized_seq_for(201),
            tracker.minimized_seq_for(202),
            tracker.minimized_seq_for(203)
        )
    );

    // Explicit Dock batch-minimize recording must also survive split/out-of-order snapshot arrivals.
    tracker.observe_snapshot(&make_multi(201, [false, false, false]));
    tracker.record_dock_minimized_primary(201, &[203, 202, 201]);
    tracker.observe_snapshot(&make_multi(0, [true, false, false]));
    tracker.observe_snapshot(&make_multi(0, [true, true, true]));
    assert!(
        tracker.minimized_seq_for(201) > tracker.minimized_seq_for(202)
            && tracker.minimized_seq_for(201) > tracker.minimized_seq_for(203)
    );

    let click_input = shell_win32::DockClickInput {
        app_id: "wechat".into(),
        exe_path: None,
        launch_path: None,
        is_running: true,
        is_foreground_app: false,
        windows: [201, 202, 203]
            .into_iter()
            .map(|hwnd| shell_win32::DockWindowInfo {
                hwnd,
                is_minimized: true,
                is_hidden: false,
                last_active_seq: tracker.active_seq_for(hwnd),
                last_minimized_seq: tracker.minimized_seq_for(hwnd),
            })
            .collect(),
        previous_app_windows: Vec::new(),
        other_apps_windows: Vec::new(),
        modifiers: shell_win32::DockModifiers::default(),
        launch_anim_enabled: false,
    };
    assert_eq!(
        shell_win32::decide_dock_click(&click_input),
        shell_win32::DockClickAction::RestoreMostRecentlyMinimized { hwnd: 201 }
    );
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
    *runtime.stores.settings_store.lock().unwrap() = ShellSettingsStore::load_or_default_at(bad_dir.clone());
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

    let archive_shutdowns = Arc::new(AtomicUsize::new(0));
    let as_cnt = Arc::clone(&archive_shutdowns);
    let _archive_shutdown_guard =
        crate::features::archive_bridge::test_hooks::install_test_shutdown_hook(Arc::new(
            move || {
                as_cnt.fetch_add(1, Ordering::AcqRel);
            },
        ));
    let appmgr_shutdowns = Arc::new(AtomicUsize::new(0));
    let am_cnt = Arc::clone(&appmgr_shutdowns);
    let _appmgr_shutdown_guard =
        crate::features::appmgr_bridge::test_hooks::install_test_shutdown_hook(Arc::new(
            move || {
                am_cnt.fetch_add(1, Ordering::AcqRel);
            },
        ));

    runtime
        .workarea_state
        .enforce_menubar_workarea
        .store(true, Ordering::SeqCst);

    let rt = Arc::new(runtime);
    rt.request_user_quit();
    assert!(rt.shell_quitting.load(Ordering::Acquire));
    assert!(!rt.workarea_state.enforce_menubar_workarea.load(Ordering::Acquire));
    assert_eq!(archive_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(appmgr_shutdowns.load(Ordering::Acquire), 1);
    assert_eq!(primary_wakes.load(Ordering::Acquire), 1);
    assert_eq!(dock_wakes.load(Ordering::Acquire), 1);

    // Calling quit_shell a second time must not re-run teardown callbacks, while still nudging
    // the Rune event loop exit path.
    rt.quit_shell();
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

#[test]
fn runtime_command_bus_drains_broadcasts_and_shuts_down_features() {
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    use nano_shell_api::{
        AppCommand, CommandHandled, FeatureId, FeatureRuntimeCtx, ShellFeature, WindowSurfaceKind,
    };

    struct ProbeFeature {
        handled: Arc<AtomicUsize>,
        settings_updates: Arc<AtomicUsize>,
        shut_down: Arc<AtomicBool>,
    }

    impl ShellFeature for ProbeFeature {
        fn id(&self) -> FeatureId {
            FeatureId::new("test.runtime.probe")
        }

        fn init(
            &self,
            _ctx: &nano_shell_api::FeatureInitCtx,
        ) -> Result<(), nano_shell_api::FeatureError> {
            Ok(())
        }

        fn handle_command(&self, _cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
            self.handled.fetch_add(1, Ordering::SeqCst);
            CommandHandled::Handled
        }

        fn on_settings_changed(&self, _settings: &Arc<nano_config::ShellSettings>) {
            self.settings_updates.fetch_add(1, Ordering::SeqCst);
        }

        fn shutdown(&self) {
            self.shut_down.store(true, Ordering::SeqCst);
        }
    }

    let (rt, _, _, _, cleanup) = make_test_headless_runtime("command_bus");
    let handled = Arc::new(AtomicUsize::new(0));
    let settings_updates = Arc::new(AtomicUsize::new(0));
    let shut_down = Arc::new(AtomicBool::new(false));
    rt.feature_registry()
        .register_feature(Arc::new(ProbeFeature {
            handled: Arc::clone(&handled),
            settings_updates: Arc::clone(&settings_updates),
            shut_down: Arc::clone(&shut_down),
        }))
        .expect("register probe feature");

    rt.command_sender()
        .try_send(AppCommand::OpenWindow(WindowSurfaceKind::Settings {
            page: Some("general".to_string()),
        }))
        .expect("enqueue command");
    let report = rt.drain_app_commands(16);
    assert_eq!(report.processed, 1);
    assert_eq!(report.handled, 1);
    assert_eq!(handled.load(Ordering::SeqCst), 1);

    let _ = rt
        .commit_settings(|cfg| {
            cfg.dock_auto_hide = !cfg.dock_auto_hide;
        })
        .expect("commit settings");
    assert_eq!(settings_updates.load(Ordering::SeqCst), 1);

    rt.shutdown_feature_registry();
    assert!(shut_down.load(Ordering::SeqCst));

    for p in cleanup {
        let _ = fs::remove_file(p);
    }
}

