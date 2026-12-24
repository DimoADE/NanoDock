use crate::*;

#[test]
fn empty_json_deserializes_with_safe_backward_compatible_defaults() {
    let prefs: Preferences = serde_json::from_str("{}").expect("empty preferences json");
    // Legacy `settings.json` without `onboarding_completed` must deserialize as `true`
    // so existing installations are never re-prompted with first-run onboarding.
    assert!(prefs.onboarding_completed);
    assert!(prefs.auto_check_updates);
    assert!(!prefs.auto_install_updates);
    assert_eq!(
        prefs.nano_window_open_behavior,
        NanoWindowOpenBehavior::PreferExisting
    );
    assert!(prefs.files.enabled);
    assert!(prefs.shot.enabled);
    assert!(prefs.nano_monitor.enabled);
    assert!(prefs.search.enabled);
    assert!(!prefs.archive.enabled);
    assert!(prefs.app_manager.enabled);
    assert!(!prefs.island.enabled);

    // Fresh default installation starts with onboarding pending.
    let fresh = Preferences::default();
    assert!(!fresh.onboarding_completed);
}

#[test]
fn preferences_normalize_clamps_all_ranges_and_deduplicates_lists() {
    let mut prefs = Preferences {
        blur: 200,
        scale: 10,
        theme: 99,
        refresh_rate: 0,
        dock_source: 99,
        dock_offset: 500,
        dock_blur: 250,
        tray_height: 5,
        last_zoom: 50,
        dock_block: vec!["  Chrome.exe ".into(), "chrome.exe".into(), "   ".into()],
        notification_block: vec!["WeChat".into(), "wechat".into()],
        tray_apps: vec![" Steam ".into(), "STEAM".into()],
        skipped_update_version: "  1.2.3  ".into(),
        ..Preferences::default()
    };
    prefs.files.startup_location = 99;
    prefs.files.default_view = 99;
    prefs.files.custom_bookmarks = vec![r" C:\Work ".into(), r"c:\work".into(), "".into()];
    prefs.files.new_file_templates = vec![
        NanoFilesNewItemTemplate {
            label: "  ".into(),
            extension: "..RS".into(),
        },
        NanoFilesNewItemTemplate {
            label: "Dup".into(),
            extension: "rs".into(),
        },
        NanoFilesNewItemTemplate {
            label: "Bad".into(),
            extension: "///".into(),
        },
    ];
    prefs.shot.jpeg_quality = 10;
    prefs.shot.default_stroke_width = 1;
    prefs.shot.record_fps = 120;
    prefs.shot.file_name_template = "   ".into();
    prefs.nano_monitor.sample_interval_ms = 1234;
    prefs.nano_monitor.protect_critical_processes = false;
    prefs.nano_monitor.governor_cpu_threshold = 10;
    prefs.search.max_spotlight_results = 99;
    prefs.search.excluded_volumes = vec![" D: ".into(), "d:".into()];

    prefs.normalize();

    assert_eq!(prefs.blur, 100);
    assert_eq!(prefs.scale, 75);
    assert_eq!(prefs.theme, 2);
    assert_eq!(prefs.refresh_rate, 1);
    assert_eq!(prefs.dock_source, 2);
    assert_eq!(prefs.dock_offset, 60);
    assert_eq!(prefs.dock_blur, 100);
    assert_eq!(prefs.tray_height, 22);
    assert_eq!(prefs.last_zoom, 102);
    assert_eq!(prefs.dock_block, vec!["Chrome.exe"]);
    assert_eq!(prefs.notification_block, vec!["WeChat"]);
    assert_eq!(prefs.tray_apps, vec!["Steam"]);
    assert_eq!(prefs.skipped_update_version, "1.2.3");

    assert_eq!(prefs.files.startup_location, 0);
    assert_eq!(prefs.files.default_view, 2);
    assert_eq!(prefs.files.custom_bookmarks, vec![r"C:\Work"]);
    assert_eq!(prefs.files.new_file_templates.len(), 1);
    assert_eq!(prefs.files.new_file_templates[0].extension, "rs");
    assert_eq!(prefs.files.new_file_templates[0].label, "RS");

    assert_eq!(prefs.shot.jpeg_quality, 60);
    assert_eq!(prefs.shot.default_stroke_width, 2);
    assert_eq!(prefs.shot.record_fps, 60);
    assert_eq!(
        prefs.shot.file_name_template,
        DEFAULT_NANOSHOT_FILE_NAME_TEMPLATE
    );
    assert_eq!(prefs.nano_monitor.sample_interval_ms, 1000);
    assert!(prefs.nano_monitor.protect_critical_processes);
    assert_eq!(prefs.nano_monitor.governor_cpu_threshold, 50);
    assert_eq!(prefs.search.max_spotlight_results, 10);
    assert_eq!(prefs.search.excluded_volumes, vec!["D:"]);
}

#[test]
fn shell_settings_schema_v5_v6_v7_v8_migrations_and_roundtrip() {
    // Legacy v5 JSON with original control_tiles order, source=2, sync_desktop=true,
    // and intercept_win_e=false must migrate cleanly without OS dependencies.
    let legacy = r#"{
        "schema_version": 5,
        "language": "  ",
        "dock_position": "RIGHT",
        "dock_icon_size_dip": 999,
        "dock_magnify_percent": 50,
        "downloads_folder": "   ",
        "control_tiles": ["connectivity", "toggles", "night_light", "display", "sound", "media"],
        "excluded_processes": ["  Foo.exe ", "foo.exe", ""],
        "preferences": {
            "source": 2,
            "sync_desktop": true,
            "dock_source": 0,
            "files": { "enabled": true, "intercept_win_e": false }
        }
    }"#;

    let decoded = decode_settings_json(legacy).expect("decode legacy v5 json");
    assert_eq!(decoded.language, "en-US");
    assert_eq!(decoded.dock_position, DockEdge::Right);
    assert_eq!(decoded.dock_icon_size_dip, MAX_DOCK_ICON_SIZE_DIP);
    assert_eq!(decoded.dock_magnify_percent, MIN_DOCK_MAGNIFY_PERCENT);
    assert_eq!(decoded.downloads_folder, None);
    assert_eq!(decoded.control_tiles, default_control_tiles());
    assert_eq!(decoded.excluded_processes, vec!["Foo.exe"]);
    assert_eq!(decoded.preferences.source, 1);
    assert_eq!(decoded.preferences.dock_source, 1);
    assert!(decoded.preferences.files.intercept_win_e);

    let encoded = encode_settings_json(&decoded);
    let roundtrip = decode_settings_json(&encoded).expect("roundtrip decode");
    assert_eq!(roundtrip.schema_version, SHELL_SETTINGS_SCHEMA_VERSION);
    assert_eq!(roundtrip.dock_position, DockEdge::Right);
    assert_eq!(roundtrip.preferences, decoded.preferences);
}

#[test]
fn notification_filter_and_shot_effective_record_dir_helpers() {
    let prefs = Preferences {
        drive_alert: false,
        bluetooth_alert: false,
        notification_block: vec!["Discord.exe".into()],
        ..Preferences::default()
    };
    assert!(!prefs.allows_notification("Windows.AutoPlay", "AutoPlay"));
    assert!(!prefs.allows_notification("System.Bluetooth.Device", "BT"));
    assert!(!prefs.allows_notification("com.squirrel.Discord", "Discord"));
    assert!(prefs.allows_notification("WeChat", "WeChat"));

    let mut shot = NanoShotPreferences::default();
    assert_eq!(shot.effective_record_save_dir(), None);
    shot.save_directory = r"  D:\Shots  ".into();
    assert_eq!(shot.effective_record_save_dir(), Some(r"D:\Shots"));
    shot.record_save_directory = r"  E:\Videos  ".into();
    assert_eq!(shot.effective_record_save_dir(), Some(r"E:\Videos"));
}
