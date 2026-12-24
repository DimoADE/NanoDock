use crate::island::*;
use crate::preferences::Preferences;

#[test]
fn defaults_and_legacy_json_without_v2_fields_are_100pct_compatible() {
    let def = NanoIslandPreferences::default();
    assert!(!def.enabled && !def.oled_pixel_shift && !def.exclude_from_capture);
    assert_eq!(
        (
            def.style_mode,
            def.color_scheme,
            def.shape_style,
            def.dock_mode,
            def.horizontal_align
        ),
        (1, 2, 1, 0, 0)
    );
    assert_eq!(
        (def.scale_percent, def.monitor_policy, def.expand_trigger),
        (100, 0, 0)
    );
    assert_eq!(
        (def.hover_expand_delay_ms, def.auto_hide_delay_secs),
        (220, 5)
    );
    assert!(
        def.enable_calendar
            && def.enable_todos
            && def.enable_health
            && def.enable_shelf
            && def.enable_clipboard
    );
    assert!(
        def.enable_ai_quota
            && def.enable_ai_agents
            && def.enable_network
            && def.enable_privacy
            && def.mail_otp_enabled
    );
    assert_eq!((def.page_order.len(), def.resident_order.len()), (14, 10));
    assert_eq!(
        (
            def.media_source_mode,
            def.media_lyric_font_size,
            def.media_lyric_offset_ms
        ),
        (0, 12, 0)
    );
    assert!(def.mounted_plugins.is_empty() && def.detached_plugins.is_empty());

    let empty_json: NanoIslandPreferences = serde_json::from_str("{}").expect("empty json");
    assert_eq!(empty_json, def);
    let legacy_prefs: Preferences =
        serde_json::from_str(r#"{"scale":125,"theme":1}"#).expect("legacy prefs without island");
    assert_eq!(legacy_prefs.island, def);

    let mut legacy_v1: NanoIslandPreferences = serde_json::from_str(
        r#"{"enabled":true,"style_mode":2,"dock_mode":1,"scale_percent":130,"mounted_plugins":["desk_hub","focus_pomodoro"],"page_order":["__media__","__daily__","__shelf_clip__","__ai__","__devices__","__messages__"]}"#,
    )
    .expect("legacy v1/v2 json");
    legacy_v1.normalize();
    assert_eq!(legacy_v1.scale_percent, 100);
    assert_eq!(
        legacy_v1.dock_mode, 0,
        "legacy TopFloating (1) must normalize to Top (0)"
    );
    assert_eq!(
        legacy_v1.mounted_plugins,
        vec!["focus_pomodoro"],
        "desk_hub must be stripped"
    );
    assert!(legacy_v1.page_order.contains(&"__calendar__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__todos__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__health__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__shelf__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__clipboard__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__ai_quota__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__ai_agents__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__network__".to_owned()));
    assert!(legacy_v1.page_order.contains(&"__privacy__".to_owned()));
}

#[test]
fn serde_round_trip_preserves_custom_v1_and_v2_preferences() {
    let prefs = NanoIslandPreferences {
        enabled: true,
        style_mode: 2,
        color_scheme: 1,
        shape_style: 0,
        dock_mode: 3,
        horizontal_align: 2,
        scale_percent: 100,
        monitor_policy: 1,
        expand_trigger: 1,
        hover_expand_delay_ms: 450,
        auto_hide: true,
        auto_hide_delay_secs: 12,
        hide_in_fullscreen: false,
        hide_when_maximized: true,
        enable_liquid_bridge: false,
        show_media_lyrics: false,
        show_network_speed: false,
        show_system_hud: false,
        mounted_plugins: vec!["focus_pomodoro".into()],
        detached_plugins: vec![DetachedIslandSlot {
            widget_id: "weather_air".into(),
            monitor_id: "DISPLAY2".into(),
            x_dip: -400,
            y_dip: 80,
            scale_percent: 100,
            pinned: true,
        }],
        oled_pixel_shift: true,
        exclude_from_capture: true,
        show_resident_clock: false,
        show_resident_lunar: true,
        show_resident_weather: false,
        enable_shelf: false,
        enable_clipboard: true,
        enable_mail: false,
        enable_calendar: true,
        enable_todos: false,
        enable_health: true,
        enable_ai_quota: false,
        enable_ai_agents: true,
        enable_performance: true,
        enable_devices: false,
        enable_network: true,
        enable_messages: false,
        enable_privacy: true,
        page_order: vec!["__ai_quota__".into(), "__mail__".into()],
        resident_order: vec!["clock".into(), "privacy".into()],
        media_source_mode: 2,
        media_lyric_font_size: 15,
        media_lyric_offset_ms: -400,
        media_online_lyrics: false,
        mail_otp_enabled: false,
        mail_otp_auto_hide_secs: 300,
        mail_otp_only_notify: true,
        mail_sync_to_server: true,
        daily_remind_before_mins: 30,
        health_water_goal_ml: 2500,
        health_water_cup_ml: 300,
        health_sedentary_mins: 60,
        health_eye_care_mins: 25,
        im_show_preview: true,
        im_enable_wechat: true,
        im_enable_qq: false,
        im_enable_wecom: true,
        im_enable_feishu: false,
        im_enable_dingtalk: true,
        wireless_low_battery_threshold: 35,
        ..NanoIslandPreferences::default()
    };
    let encoded = serde_json::to_string(&prefs).expect("serialize");
    let decoded: NanoIslandPreferences = serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(decoded, prefs);
}

#[test]
fn normalize_clamps_ranges_dedups_orders_and_restores_empty_fallbacks() {
    let mut mounted: Vec<String> = (0..20).map(|i| format!("  plugin_{i}  ")).collect();
    mounted.insert(0, "  desk_hub ".into());
    mounted.insert(2, "PLUGIN_0".into());

    let mut detached: Vec<DetachedIslandSlot> = (0..10)
        .map(|i| DetachedIslandSlot {
            widget_id: format!("  widget_{i} "),
            monitor_id: " DISPLAY1 ".into(),
            x_dip: 100,
            y_dip: 100,
            scale_percent: if i == 0 { 20 } else { 250 },
            pinned: i % 2 == 0,
        })
        .collect();
    detached.insert(0, DetachedIslandSlot::default());
    detached.insert(
        2,
        DetachedIslandSlot {
            widget_id: "WIDGET_0".into(),
            ..Default::default()
        },
    );

    let mut prefs = NanoIslandPreferences {
        style_mode: 99,
        color_scheme: 99,
        shape_style: 99,
        dock_mode: 9,
        horizontal_align: 9,
        scale_percent: 40,
        monitor_policy: 9,
        expand_trigger: 9,
        hover_expand_delay_ms: 10,
        auto_hide_delay_secs: 0,
        mounted_plugins: mounted,
        detached_plugins: detached,
        page_order: vec![
            " ".into(),
            " __ai__ ".into(),
            "__AI__".into(),
            "__mail__".into(),
        ],
        resident_order: vec![
            "  ".into(),
            " clock ".into(),
            "CLOCK".into(),
            "focus".into(),
        ],
        media_source_mode: 99,
        media_lyric_font_size: 40,
        media_lyric_offset_ms: -99999,
        health_water_goal_ml: 10,
        health_water_cup_ml: 9999,
        mail_otp_auto_hide_secs: 45,
        daily_remind_before_mins: 10,
        wireless_low_battery_threshold: 1,
        ..NanoIslandPreferences::default()
    };
    prefs.normalize();

    assert_eq!(
        (
            prefs.style_mode,
            prefs.color_scheme,
            prefs.shape_style,
            prefs.dock_mode,
            prefs.horizontal_align
        ),
        (1, 2, 1, 4, 2)
    );
    assert_eq!(
        (prefs.scale_percent, prefs.monitor_policy, prefs.expand_trigger),
        (100, 1, 1)
    );
    assert_eq!(
        (prefs.mounted_plugins.len(), prefs.detached_plugins.len()),
        (MAX_ISLAND_MOUNTED_PLUGINS, MAX_ISLAND_DETACHED_PLUGINS)
    );
    assert!(!prefs.mounted_plugins.iter().any(|id| id == "desk_hub"));
    assert_eq!(prefs.page_order.len(), DEFAULT_ISLAND_PAGE_ORDER.len());
    assert_eq!(
        &prefs.page_order[..3],
        &["__ai_quota__", "__ai_agents__", "__mail__"]
    );
    for &builtin in DEFAULT_ISLAND_PAGE_ORDER {
        assert!(
            prefs.page_order.iter().any(|id| id == builtin),
            "missing builtin {builtin}"
        );
    }
    assert_eq!(prefs.resident_order, vec!["clock", "focus"]);
    assert_eq!(
        (
            prefs.media_source_mode,
            prefs.media_lyric_font_size,
            prefs.media_lyric_offset_ms
        ),
        (
            MAX_MEDIA_SOURCE_MODE,
            MAX_MEDIA_LYRIC_FONT_SIZE,
            MIN_MEDIA_LYRIC_OFFSET_MS
        )
    );
    assert_eq!((prefs.health_water_goal_ml, prefs.health_water_cup_ml), (500, 1000));
    assert_eq!(
        (
            prefs.mail_otp_auto_hide_secs,
            prefs.daily_remind_before_mins,
            prefs.wireless_low_battery_threshold
        ),
        (60, 15, 5)
    );

    prefs.page_order = vec!["   ".into()];
    prefs.resident_order.clear();
    prefs.normalize();
    assert_eq!(
        (prefs.page_order.len(), prefs.resident_order.len()),
        (
            DEFAULT_ISLAND_PAGE_ORDER.len(),
            DEFAULT_ISLAND_RESIDENT_ORDER.len()
        )
    );
}

#[test]
fn clamp_detached_slots_handles_in_bounds_and_disconnected_monitors() {
    let primary_only = vec![("DISPLAY1".to_owned(), [0, 0, 1920, 1080])];
    let mut prefs = NanoIslandPreferences {
        detached_plugins: vec![
            DetachedIslandSlot {
                widget_id: "in_bounds".into(),
                monitor_id: "DISPLAY1".into(),
                x_dip: 120,
                y_dip: 90,
                scale_percent: 100,
                pinned: true,
            },
            DetachedIslandSlot {
                widget_id: "disconnected".into(),
                monitor_id: "DISPLAY2".into(),
                x_dip: 2400,
                y_dip: -50,
                scale_percent: 100,
                pinned: false,
            },
            DetachedIslandSlot {
                widget_id: "clipped".into(),
                monitor_id: "DISPLAY1".into(),
                x_dip: 1850,
                y_dip: 1050,
                scale_percent: 100,
                pinned: false,
            },
        ],
        ..NanoIslandPreferences::default()
    };
    assert!(!prefs.clamp_detached_slots_to_work_areas(&[], 240, 80));
    assert!(prefs.clamp_detached_slots_to_work_areas(&primary_only, 240, 80));
    assert_eq!(
        (prefs.detached_plugins[0].x_dip, prefs.detached_plugins[0].y_dip),
        (120, 90)
    );
    assert_eq!(prefs.detached_plugins[1].monitor_id, "DISPLAY1");
    assert_eq!(
        (prefs.detached_plugins[1].x_dip, prefs.detached_plugins[1].y_dip),
        (1920 - 16 - 240, 16)
    );
    assert_eq!(
        (prefs.detached_plugins[2].x_dip, prefs.detached_plugins[2].y_dip),
        (1920 - 16 - 240, 1080 - 16 - 80)
    );
    assert!(!prefs.clamp_detached_slots_to_work_areas(&primary_only, 240, 80));
}

#[test]
fn legacy_json_with_enabled_catalog_cards_is_ignored_cleanly() {
    let legacy_json = r#"{
        "enabled": true,
        "enabled_catalog_cards": ["basic.music", "ai.quota", "mail.otp"],
        "enable_mail": false
    }"#;
    let mut prefs: NanoIslandPreferences =
        serde_json::from_str(legacy_json).expect("legacy enabled_catalog_cards must be ignored");
    prefs.normalize();
    assert!(prefs.enabled);
    assert!(!prefs.enable_mail);
    assert_eq!(prefs.page_order.len(), DEFAULT_ISLAND_PAGE_ORDER.len());
}
