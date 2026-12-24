use crate::*;

#[test]
fn window_fan_hover_dwell_seam_grace_suppression_cancellation_and_cards() {
    let entries = vec![
        make_multi_window_entry("app.single", "SingleApp", true, 1),
        make_multi_window_entry("app.code", "VS Code", true, 10),
    ];
    let pins = vec![
        make_pin("app.single", "SingleApp"),
        make_pin("app.code", "VS Code"),
    ];
    let fx = build_p2_runtime("window_fan", pins, entries.clone());

    // 1. A single window previews too. The launcher never does.
    let (_, single) = build_window_fan_content("app.single", UiLocale::EnUs, &fx.runtime).unwrap();
    assert_eq!(single.len(), 1);
    assert!(build_window_fan_content(APPS_LAUNCHER_APP_ID, UiLocale::EnUs, &fx.runtime).is_none());

    let (fan_content, targets) =
        build_window_fan_content("app.code", UiLocale::ZhCn, &fx.runtime).expect("WindowFan built");
    assert_eq!(targets.len(), WINDOW_FAN_MAX_CARDS);
    match fan_content {
        PopoverContent::WindowFan {
            app_id,
            windows,
            locale,
            ..
        } => {
            assert_eq!(app_id, "app.code");
            assert_eq!(locale, UiLocale::ZhCn);
            assert_eq!(windows.len(), WINDOW_FAN_MAX_CARDS);
            assert!(windows.iter().all(|w| w.thumbnail.is_none()));
        }
        other => panic!("expected PopoverContent::WindowFan, got {other:?}"),
    }

    let (fan_tw, _) =
        build_window_fan_content("app.code", UiLocale::ZhTw, &fx.runtime).expect("WindowFan zh-tw");
    assert!(matches!(
        fan_tw,
        PopoverContent::WindowFan {
            locale: UiLocale::ZhTw,
            ..
        }
    ));

    let (fan_hk, _) =
        build_window_fan_content("app.code", UiLocale::ZhHk, &fx.runtime).expect("WindowFan zh-hk");
    assert!(matches!(
        fan_hk,
        PopoverContent::WindowFan {
            locale: UiLocale::ZhHk,
            ..
        }
    ));

    // Parse fallback Window Fan selection action IDs cleanly.
    let parsed = parse_window_fan_action("window_fan:select:5001:1").expect("parsed");
    assert_eq!(parsed.hwnd, 5001);
    assert!(parsed.is_minimized);

    // 2. An icon without live windows never opens a preview.
    let single_slot = WindowFanHoveredSlot {
        monitor_hmonitor: 0,
        app_id: "app.single".to_string(),
        window_count: 0,
        anchor_x_dip: 100.0,
    };
    for t in [0, 400, 1000] {
        assert_eq!(
            fx.runtime.tick_window_fan(WindowFanTickInput {
                now_ms: t,
                dwell_ms: 400,
                hovered_slot: Some(single_slot.clone()),
                cursor_in_fan_card: false,
                suppressed_by_ui: false,
            }),
            WindowFanAction::None
        );
    }

    // 3. Multi-window icon opens strictly after `400 ms` dwell, at most once per visit.
    let multi_slot = WindowFanHoveredSlot {
        monitor_hmonitor: 0,
        app_id: "app.code".to_string(),
        window_count: 10,
        anchor_x_dip: 240.0,
    };
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1000,
            dwell_ms: 400,
            hovered_slot: Some(multi_slot.clone()),
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::None
    );
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1399,
            dwell_ms: 400,
            hovered_slot: Some(multi_slot.clone()),
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::None
    );
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1400,
            dwell_ms: 400,
            hovered_slot: Some(multi_slot.clone()),
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::Open {
            monitor_hmonitor: 0,
            app_id: "app.code".to_string(),
            anchor_x_dip: 240.0,
        }
    );
    fx.runtime.mark_window_fan_opened(0, "app.code".to_string());

    // 4. `150 ms` seam-crossing grace: moving into the gap stays open < 150 ms, stays alive on
    //    card entry, and closes at >= 150 ms outside both slot and card.
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1500,
            dwell_ms: 400,
            hovered_slot: None,
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::None
    );
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1500 + WINDOW_FAN_SEAM_GRACE_MS - 10,
            dwell_ms: 400,
            hovered_slot: None,
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::None
    );
    // Entering card cancels seam-leave timer!
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1700,
            dwell_ms: 400,
            hovered_slot: None,
            cursor_in_fan_card: true,
            suppressed_by_ui: false,
        }),
        WindowFanAction::None
    );
    // Leaving card and staying outside >= 150 ms closes!
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1800,
            dwell_ms: 400,
            hovered_slot: None,
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::None
    );
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 1800 + WINDOW_FAN_SEAM_GRACE_MS,
            dwell_ms: 400,
            hovered_slot: None,
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::Close
    );

    // 5. Monotonic `fan_request_id` cancellation + visit suppression after click/dismiss.
    let r1 = fx.runtime.next_fan_request_id();
    let r2 = fx.runtime.next_fan_request_id();
    assert!(r2 > r1);
    fx.runtime.dismiss_window_fan_visit();
    assert!(fx.runtime.current_fan_request_id() > r2);

    // Re-entering and dismissing while staying on the slot suppresses reopen until leaving.
    let _ = fx.runtime.tick_window_fan(WindowFanTickInput {
        now_ms: 2100,
        dwell_ms: 400,
        hovered_slot: Some(multi_slot.clone()),
        cursor_in_fan_card: false,
        suppressed_by_ui: false,
    });
    fx.runtime.dismiss_window_fan_visit();
    assert_eq!(
        fx.runtime.tick_window_fan(WindowFanTickInput {
            now_ms: 3000,
            dwell_ms: 400,
            hovered_slot: Some(multi_slot),
            cursor_in_fan_card: false,
            suppressed_by_ui: false,
        }),
        WindowFanAction::None,
        "dismissed Window Fan must not reopen while pointer remains on the same slot"
    );

    // 6. `build_dock_items_for_entries` forwards window counts so hovering a multi-window Dock
    //    icon suppresses the Dock hover tooltip immediately (no double popup before/during fan).
    let dock_items = fx.runtime.build_dock_items_for_entries(&entries);
    assert_eq!(dock_items[0].window_count, 1);
    assert_eq!(dock_items[1].window_count, 10);
    let mut dock_state = DockState::new(
        dock_items,
        DockCallbacks::default(),
        (900.0, DOCK_WINDOW_HEIGHT_DIP),
    );
    let bounds = dock_state.current_resting_bounds();
    dock_state.set_hover_window_x(Some(bounds.x + 28.0));
    assert_eq!(dock_state.hovered_index, Some(0));
    assert!(dock_state.is_tooltip_visible());
    dock_state.set_hover_window_x(Some(bounds.x + 86.0));
    assert_eq!(dock_state.hovered_index, Some(1));
    assert!(!dock_state.is_tooltip_visible());
}


#[test]
fn minimized_tiles_follow_each_window_and_leave_the_app_group_intact() {
    let mut entries = vec![make_multi_window_entry("editor", "Editor", false, 4)];
    let fx = build_p2_runtime("split_windows", vec![], entries.clone());
    let runtime = &fx.runtime;
    assert_eq!(runtime.compose_dock_entries_with_recents(&entries).0, entries);
    {
        let mut store = runtime.stores.settings_store.lock().unwrap();
        let mut settings = store.settings().clone();
        settings.dock_separate_minimized = true;
        settings.dock_preview_size = 2;
        store.update(settings).unwrap();
    }
    let (split, _) = runtime.compose_dock_entries_with_recents(&entries);
    assert_eq!(split.len(), 3);
    assert_eq!(split[0], entries[0]);
    assert_eq!(split[1].hwnds, [5001]);
    assert_eq!(split[2].hwnds, [5003]);
    assert_eq!(runtime.current_dock_layout_config(&split).pinned_count, 1);
    *runtime.dock_entries.write().unwrap() = split;
    let (content, targets) =
        build_window_fan_content("rune:minimized:5003", UiLocale::EnUs, runtime).unwrap();
    assert_eq!(targets, [(5003, true)]);
    let PopoverContent::WindowFan { windows, .. } = content else { unreachable!() };
    assert_eq!(windows[0].preview_size, 2);
    let tiles = runtime.build_dock_items_for_entries(&runtime.dock_entries.read().unwrap());
    assert_eq!(tiles[2].icon.size(), (0, 0));
    runtime.remember_window_preview(5003, 4, 6, vec![180; 4 * 6 * 4]);
    assert_eq!(tiles[2].icon.size(), (4, 6));
    assert_eq!(tiles[1].icon.size(), (0, 0));
    let (content, targets) =
        build_window_fan_content("rune:minimized:5003", UiLocale::EnUs, runtime).unwrap();
    assert!(targets.is_empty());
    let PopoverContent::WindowFan { windows, .. } = content else { unreachable!() };
    let preview = windows[0].thumbnail.as_ref().unwrap();
    assert_eq!((preview.width, preview.height), (4, 6));
    entries[0].windows[1].is_minimized = false;
    let (remaining, _) = runtime.compose_dock_entries_with_recents(&entries);
    assert_eq!(remaining.len(), 2);
    assert_eq!(remaining[1].hwnds, [5003]);
}

#[test]
fn closed_to_tray_app_retains_thumbnail_in_minimized_strip_and_window_fan() {
    use std::path::PathBuf;
    use shell_win32::{DockAppEntry, DockWindowItem, TrayIconEntry};

    let open_entry = DockAppEntry {
        app_id: "wechat".into(),
        title: "WeChat".into(),
        exe_path: Some(PathBuf::from(r"C:\Apps\WeChat\WeChat.exe")),
        launch_path: Some(PathBuf::from(r"C:\Apps\WeChat\WeChat.exe")),
        hwnds: vec![7701],
        windows: vec![DockWindowItem {
            hwnd: 7701,
            title: "WeChat - Chat".into(),
            is_minimized: false,
            is_active: true,
        }],
        is_pinned: true,
        is_running: true,
        is_active: true,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 1,
    };
    let fx = build_p2_runtime("closed_tray_preview", vec![], vec![open_entry.clone()]);
    let runtime = &fx.runtime;
    {
        let mut store = runtime.stores.settings_store.lock().unwrap();
        let mut settings = store.settings().clone();
        settings.dock_separate_minimized = true;
        store.update(settings).unwrap();
    }

    // 1. Capture thumbnail while window is open & visible.
    runtime.remember_window_preview(7701, 4, 6, vec![210; 4 * 6 * 4]);

    // 2. User closes WeChat window -> 0 taskbar windows, but tray icon remains alive.
    let closed_entry = DockAppEntry {
        hwnds: vec![],
        windows: vec![],
        is_running: false,
        is_active: false,
        ..open_entry.clone()
    };
    *runtime.tray_entries.write().unwrap() = vec![TrayIconEntry {
        id: "tray:wechat".into(),
        hwnd: 9901,
        uid: 1,
        exe_name: "WeChat.exe".into(),
        tooltip: "WeChat".into(),
        is_visible: true,
        ..TrayIconEntry::default()
    }];

    // Minimized strip must surface `rune:minimized:bg:wechat` with the preserved thumbnail.
    let (composed, _) = runtime.compose_dock_entries_with_recents(std::slice::from_ref(&closed_entry));
    assert_eq!(composed.len(), 2);
    assert_eq!(composed[1].app_id, "rune:minimized:bg:wechat");
    *runtime.dock_entries.write().unwrap() = composed.clone();
    let ui_items = runtime.build_dock_items_for_entries(&composed);
    assert_eq!(ui_items[1].icon.size(), (4, 6));

    // Window Fan hover preview on BOTH the Dock app icon and the minimized tile returns the cached thumbnail.
    for target_id in ["wechat", "rune:minimized:bg:wechat"] {
        let (content, targets) =
            build_window_fan_content(target_id, UiLocale::ZhCn, runtime).unwrap();
        assert!(targets.is_empty());
        let PopoverContent::WindowFan { windows, .. } = content else {
            unreachable!()
        };
        assert_eq!(windows.len(), 1);
        assert!(windows[0].is_minimized);
        let thumb = windows[0].thumbnail.as_ref().expect("preserved closed-window thumbnail");
        assert_eq!((thumb.width, thumb.height), (4, 6));
    }

    // 3. Once the app genuinely exits (tray icon gone), minimized tile & Window Fan disappear cleanly.
    runtime.tray_entries.write().unwrap().clear();
    let (after_exit, _) = runtime.compose_dock_entries_with_recents(&[closed_entry]);
    assert_eq!(after_exit.len(), 1);
    *runtime.dock_entries.write().unwrap() = after_exit.clone();
    let _ = runtime.build_dock_items_for_entries(&after_exit);
    assert!(build_window_fan_content("wechat", UiLocale::ZhCn, runtime).is_none());
}
