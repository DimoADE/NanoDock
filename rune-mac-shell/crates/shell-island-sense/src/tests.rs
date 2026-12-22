//! Comprehensive unit tests for `shell-island-sense`.

use std::fs;
use std::path::PathBuf;

use shell_island_core::{
    ImAppKind, IslandAction, IslandAlertKind, IslandModuleId, IslandServiceProvider,
    PrivacyIndicatorState, SenseAction, WirelessTransport,
};

use crate::im_monitor::{
    ImMonitor, ImMonitorConfig, ImWindowSample, classify_im_window,
    extract_unread_count_from_title, mask_verification_codes,
};
use crate::input_hud::{InputHudMonitor, langid_to_ime_label};
use crate::online_lyrics::{
    LyricCandidate, LyricsCache, MusicSourceHint, TrackQuery, normalize_track_text, parse_lrc,
    score_candidate,
};
use crate::privacy::{
    PrivacyMonitor, detect_screen_share_from_windows, is_consent_entry_active,
    parse_consent_subkey_process_name,
};
use crate::service::{SenseService, SenseServiceConfig};
use crate::wireless::{
    DeviceCompatRule, MAX_PINNED_WIRELESS_DEVICES, RawWirelessDevice, WirelessMonitor,
    WirelessMonitorConfig, classify_wireless_device, default_compat_rules,
};

// ---------------------------------------------------------------------------
// 1. IM Monitor: multi-instance WeChat dedup & verification-code masking
// ---------------------------------------------------------------------------

#[test]
fn wechat_multi_instance_deduplication_and_focus_clear() {
    let mut monitor = ImMonitor::new(ImMonitorConfig::default());

    let batch1 = vec![
        ImWindowSample {
            hwnd: 0x1001,
            app: ImAppKind::WeChat,
            class_name: "WeChatMainWndForPC".to_owned(),
            title: "微信 (2)".to_owned(),
            is_foreground: false,
            is_iconic: false,
        },
        ImWindowSample {
            hwnd: 0x1002,
            app: ImAppKind::WeChat,
            class_name: "mmui::MainWindow".to_owned(),
            title: "微信 (5)".to_owned(),
            is_foreground: false,
            is_iconic: true,
        },
        // Duplicate HWND in the same batch must be deduplicated cleanly.
        ImWindowSample {
            hwnd: 0x1001,
            app: ImAppKind::WeChat,
            class_name: "WeChatMainWndForPC".to_owned(),
            title: "微信 (2)".to_owned(),
            is_foreground: false,
            is_iconic: false,
        },
    ];

    let alerts = monitor.reconcile_windows(&batch1);
    assert_eq!(alerts.len(), 2);
    assert!(alerts.iter().all(|a| a.kind == IslandAlertKind::ImMessage));

    let entries = monitor.unread_entries();
    assert_eq!(entries.len(), 2);
    // Sorted by unread_count descending: 0x1002 (5) before 0x1001 (2).
    assert_eq!(entries[0].target_hwnd, 0x1002);
    assert_eq!(entries[0].unread_count, 5);
    assert_eq!(entries[1].target_hwnd, 0x1001);
    assert_eq!(entries[1].unread_count, 2);
    assert_ne!(entries[0].id, entries[1].id);
    assert_ne!(entries[0].account_label, entries[1].account_label);

    // Repeating the exact same batch produces zero duplicate alerts.
    let alerts_repeat = monitor.reconcile_windows(&batch1);
    assert!(alerts_repeat.is_empty());

    // Focusing account #2 auto-clears its unread badge while account #1 stays unread.
    let batch2 = vec![
        ImWindowSample {
            hwnd: 0x1001,
            app: ImAppKind::WeChat,
            class_name: "WeChatMainWndForPC".to_owned(),
            title: "微信 (2)".to_owned(),
            is_foreground: false,
            is_iconic: false,
        },
        ImWindowSample {
            hwnd: 0x1002,
            app: ImAppKind::WeChat,
            class_name: "mmui::MainWindow".to_owned(),
            title: "微信".to_owned(),
            is_foreground: true,
            is_iconic: false,
        },
    ];
    let _ = monitor.reconcile_windows(&batch2);
    let remaining = monitor.unread_entries();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].target_hwnd, 0x1001);
}

#[test]
fn im_window_classification_and_unread_title_parsing() {
    assert_eq!(
        classify_im_window("WeChatMainWndForPC", "微信 (3)"),
        Some(ImAppKind::WeChat)
    );
    assert_eq!(
        classify_im_window("WeWorkWindow", "企业微信"),
        Some(ImAppKind::WeCom)
    );
    assert_eq!(
        classify_im_window("TXGuiFoundation", "QQ (12)"),
        Some(ImAppKind::Qq)
    );
    assert_eq!(
        classify_im_window("Chrome_WidgetWin_1", "飞书 - 工作台"),
        Some(ImAppKind::Feishu)
    );
    assert_eq!(
        classify_im_window("StandardFrame_DingTalk", "钉钉（99+）"),
        Some(ImAppKind::DingTalk)
    );
    // Browser tabs mentioning IM names must not be misclassified.
    assert_eq!(
        classify_im_window("Chrome_WidgetWin_1", "飞书文档 - Google Chrome"),
        None
    );

    assert_eq!(extract_unread_count_from_title("微信 (3)"), 3);
    assert_eq!(extract_unread_count_from_title("钉钉（99+）"), 99);
    assert_eq!(extract_unread_count_from_title("[12] 飞书"), 12);
    assert_eq!(extract_unread_count_from_title("微信"), 0);
}

#[test]
fn im_notification_hides_body_by_default_and_masks_otp_when_preview_enabled() {
    // Default config: show_preview = false -> never exposes chat body.
    let mut hidden = ImMonitor::new(ImMonitorConfig::default());
    let alert = hidden
        .ingest_notification(
            "Tencent.WeChat",
            "张三",
            "你的登录验证码是 482910，5分钟内有效",
        )
        .expect("should classify WeChat notification");
    assert_eq!(alert.kind, IslandAlertKind::ImMessage);
    assert!(!alert.body.contains("482910"));
    assert_eq!(alert.body, "收到新消息");
    assert_eq!(hidden.unread_entries()[0].preview_text, None);

    // Explicitly enabling preview masks 4–8 digit verification codes while preserving text.
    let mut preview = ImMonitor::new(ImMonitorConfig {
        enabled: true,
        show_preview: true,
        auto_clear_on_focus: true,
    });
    let alert_preview = preview
        .ingest_notification(
            "com.bytedance.feishu",
            "飞书通知",
            "安全验证码 482910，请勿转发（房间号 12）",
        )
        .expect("should classify Feishu notification");
    assert!(!alert_preview.body.contains("482910"));
    assert!(alert_preview.body.contains("******"));
    assert!(alert_preview.body.contains("12"));

    assert_eq!(
        mask_verification_codes("Code: 903128 / PIN 1234 / order A123456B / phone 13800138000"),
        "Code: ****** / PIN **** / order A123456B / phone 13800138000"
    );
}

// ---------------------------------------------------------------------------
// 2. Privacy Monitor: ConsentStore key parsing, screen share & edge alerts
// ---------------------------------------------------------------------------

#[test]
fn privacy_consent_store_path_and_active_flag_parsing() {
    assert_eq!(
        parse_consent_subkey_process_name(r"C:#Program Files#Zoom#bin#Zoom.exe", true),
        Some("Zoom.exe".to_owned())
    );
    assert_eq!(
        parse_consent_subkey_process_name(
            r"D:#Apps#WeChat#WeChat.exe",
            true
        ),
        Some("WeChat.exe".to_owned())
    );
    assert_eq!(
        parse_consent_subkey_process_name("Microsoft.WindowsCamera_8wekyb3d8bbwe", false),
        Some("WindowsCamera".to_owned())
    );
    assert_eq!(parse_consent_subkey_process_name("   ", true), None);

    assert!(is_consent_entry_active(133_500_000_000_000_000, 0));
    assert!(!is_consent_entry_active(0, 0));
    assert!(!is_consent_entry_active(
        133_500_000_000_000_000,
        133_500_000_000_010_000
    ));
}

#[test]
fn privacy_screen_share_detection_and_edge_triggered_warnings() {
    let windows = vec![
        ("Notepad".to_owned(), "notes.txt - Notepad".to_owned()),
        ("ZPFloatVideoWndClass".to_owned(), "You are screen sharing".to_owned()),
    ];
    assert_eq!(
        detect_screen_share_from_windows(&windows),
        Some("Zoom".to_owned())
    );

    let meeting_windows = vec![(
        "Chrome_WidgetWin_1".to_owned(),
        "飞书 - 正在共享屏幕".to_owned(),
    )];
    assert_eq!(
        detect_screen_share_from_windows(&meeting_windows),
        Some("飞书会议".to_owned())
    );

    let mut monitor = PrivacyMonitor::new(true);
    let active_cam_mic = PrivacyIndicatorState {
        camera_active: true,
        camera_process: Some("Zoom.exe".to_owned()),
        mic_active: true,
        mic_process: Some("Zoom.exe".to_owned()),
        screen_share_active: false,
        screen_share_process: None,
    };

    // First activation emits PrivacyWarning alerts for both camera and mic.
    let first_alerts = monitor.reconcile(active_cam_mic.clone());
    assert_eq!(first_alerts.len(), 2);
    assert!(first_alerts.iter().all(|a| a.kind == IslandAlertKind::PrivacyWarning));
    assert!(first_alerts.iter().any(|a| a.action_payload.as_deref() == Some("mute_mic")));

    // Staying active emits zero duplicate alerts.
    let second_alerts = monitor.reconcile(active_cam_mic);
    assert!(second_alerts.is_empty());

    // Turning off and turning back on triggers again.
    let _ = monitor.reconcile(PrivacyIndicatorState::default());
    let third_alerts = monitor.reconcile(PrivacyIndicatorState {
        screen_share_active: true,
        screen_share_process: Some("OBS Studio".to_owned()),
        ..Default::default()
    });
    assert_eq!(third_alerts.len(), 1);
    assert_eq!(third_alerts[0].kind, IslandAlertKind::PrivacyWarning);
    assert!(third_alerts[0].body.contains("OBS Studio"));
}

// ---------------------------------------------------------------------------
// 3. Wireless Monitor: classification, max-2 pinning & low battery alerts
// ---------------------------------------------------------------------------

#[test]
fn wireless_classification_and_pluggable_rules() {
    let mut rules = default_compat_rules();
    assert_eq!(
        classify_wireless_device("AirPods Pro", 0, &rules),
        ("headset".to_owned(), WirelessTransport::Bluetooth)
    );
    assert_eq!(
        classify_wireless_device("Logitech G PRO X LIGHTSPEED", 0, &rules),
        ("mouse".to_owned(), WirelessTransport::Receiver24Ghz)
    );
    assert_eq!(
        classify_wireless_device("Keychron K3 Pro Keyboard", 0, &rules),
        ("keyboard".to_owned(), WirelessTransport::Bluetooth)
    );
    assert_eq!(
        classify_wireless_device("Xbox Wireless Controller", 0, &rules),
        ("gamepad".to_owned(), WirelessTransport::Bluetooth)
    );

    // Custom pluggable rule overrides built-in fallback.
    rules.insert(
        0,
        DeviceCompatRule::new("vgn dragonfly", "mouse", WirelessTransport::Receiver24Ghz),
    );
    assert_eq!(
        classify_wireless_device("VGN Dragonfly F1 Pro", 0, &rules),
        ("mouse".to_owned(), WirelessTransport::Receiver24Ghz)
    );
}

#[test]
fn wireless_pinning_enforces_max_two_and_triggers_low_battery_alert() {
    let mut monitor = WirelessMonitor::new(WirelessMonitorConfig {
        enabled: true,
        low_battery_threshold: 20,
    });

    let batch = vec![
        RawWirelessDevice {
            device_id: "bt:1".to_owned(),
            name: "AirPods Pro".to_owned(),
            class_of_device: 0,
            connected: true,
            battery_percent: Some(15),
            transport_hint: None,
        },
        RawWirelessDevice {
            device_id: "usb:2".to_owned(),
            name: "G502 LIGHTSPEED".to_owned(),
            class_of_device: 0,
            connected: true,
            battery_percent: Some(85),
            transport_hint: None,
        },
        RawWirelessDevice {
            device_id: "bt:3".to_owned(),
            name: "Keychron Q1 Pro".to_owned(),
            class_of_device: 0,
            connected: true,
            battery_percent: Some(20),
            transport_hint: None,
        },
    ];

    // Both 15% and 20% (<= 20%) trigger low-battery alerts once.
    let alerts = monitor.reconcile_devices(&batch);
    assert_eq!(alerts.len(), 2);
    assert!(alerts.iter().any(|a| a.title.contains("AirPods Pro")));
    assert!(alerts.iter().any(|a| a.title.contains("Keychron Q1 Pro")));

    // Repeating same battery state does not spam alerts.
    assert!(monitor.reconcile_devices(&batch).is_empty());

    // Pinning 3 devices caps strictly at MAX_PINNED_WIRELESS_DEVICES (2).
    assert!(monitor.toggle_pin("bt:1"));
    assert!(monitor.toggle_pin("usb:2"));
    assert!(!monitor.toggle_pin("bt:3"));
    assert_eq!(monitor.pinned_count(), MAX_PINNED_WIRELESS_DEVICES);
    assert_eq!(
        monitor
            .devices()
            .iter()
            .filter(|d| d.pin_on_resident_bar)
            .count(),
        2
    );

    // Unpinning one frees a slot for the 3rd device.
    assert!(monitor.toggle_pin("bt:1"));
    assert!(monitor.toggle_pin("bt:3"));
    assert_eq!(monitor.pinned_count(), 2);

    // Recharging above threshold + hysteresis (20 + 5 = 25) resets alert latch.
    assert!(monitor.update_battery("bt:1", Some(40)).is_empty());
    let re_alert = monitor.update_battery("bt:1", Some(18));
    assert_eq!(re_alert.len(), 1);
    assert!(re_alert[0].body.contains("18%"));
}

// ---------------------------------------------------------------------------
// 4. Input HUD: CapsLock & IME change transitions
// ---------------------------------------------------------------------------

#[test]
fn input_hud_baseline_and_transition_alerts() {
    assert_eq!(langid_to_ime_label(0x0804), "中");
    assert_eq!(langid_to_ime_label(0x0409), "EN");
    assert_eq!(langid_to_ime_label(0x0411), "あ");
    assert_eq!(langid_to_ime_label(0x0412), "한");

    let mut hud = InputHudMonitor::new(true);
    // First observation sets baseline with zero startup alerts.
    assert!(hud.reconcile(false, "EN").is_empty());
    assert!(!hud.caps_lock_on());
    assert_eq!(hud.ime_label(), "EN");

    let alerts = hud.reconcile(true, "中");
    assert_eq!(alerts.len(), 2);
    assert!(alerts.iter().all(|a| a.kind == IslandAlertKind::InputHud));
    assert!(hud.caps_lock_on());
    assert_eq!(hud.ime_label(), "中");
}

// ---------------------------------------------------------------------------
// 5. Online Lyrics: multi-timestamp LRC, binary search, scoring & LRU/disk cache
// ---------------------------------------------------------------------------

#[test]
fn lrc_multi_timestamp_parsing_offset_and_binary_search() {
    let raw = "\u{feff}[ti:晴天]\n[ar:周杰伦]\n[offset:500]\n\
               [00:10.00][01:02.250]刮风这天 我试过握着你手\n\
               [00:25.5]但偏偏 雨渐渐\n\
               [00:40.00]\n";
    let parsed = parse_lrc(raw);
    assert_eq!(parsed.title.as_deref(), Some("晴天"));
    assert_eq!(parsed.artist.as_deref(), Some("周杰伦"));
    assert_eq!(parsed.offset_ms, 500);
    assert_eq!(parsed.lines.len(), 4);

    // Offset +500ms shifts [00:10.00] -> 10_500, [00:25.5] -> 26_000, [01:02.250] -> 62_750.
    assert_eq!(parsed.line_at(10_499), None);
    assert_eq!(
        parsed.current_text_at(10_500),
        Some("刮风这天 我试过握着你手")
    );
    assert_eq!(parsed.current_text_at(26_000), Some("但偏偏 雨渐渐"));
    // Empty instrumental marker line returns None for current_text_at.
    assert_eq!(parsed.current_text_at(40_500), None);
    assert_eq!(
        parsed.current_text_at(62_750),
        Some("刮风这天 我试过握着你手")
    );
}

#[test]
fn lyrics_normalization_variant_scoring_and_lru_disk_cache() {
    assert_eq!(
        normalize_track_text("Blinding Lights (Official Audio) [HQ] feat. Someone"),
        "blinding lights"
    );
    assert_eq!(
        MusicSourceHint::from_player_id("NetEase.CloudMusic"),
        MusicSourceHint::NetEase
    );
    assert_eq!(
        MusicSourceHint::from_player_id("QishuiMusic.exe"),
        MusicSourceHint::SodaMusic
    );

    let studio_query = TrackQuery {
        title: "七里香 (Official Video)".to_owned(),
        artist: "周杰伦".to_owned(),
        duration_ms: Some(299_000),
        source_hint: MusicSourceHint::NetEase,
    };
    let studio_cand = LyricCandidate {
        title: "七里香".to_owned(),
        artist: "周杰伦".to_owned(),
        duration_ms: Some(299_500),
        lrc_raw: "[00:01.00]窗外的麻雀".to_owned(),
        translation_lrc: None,
        source: "netease",
    };
    let live_remix_cand = LyricCandidate {
        title: "七里香 (Live Remix)".to_owned(),
        artist: "周杰伦".to_owned(),
        duration_ms: Some(325_000),
        lrc_raw: "[00:01.00]窗外的麻雀".to_owned(),
        translation_lrc: None,
        source: "kugou",
    };
    assert!(
        score_candidate(&studio_query, &studio_cand)
            > score_candidate(&studio_query, &live_remix_cand)
    );

    // Verify LRU eviction + disk persistence round-trip.
    let tmp_dir: PathBuf = std::env::temp_dir().join(format!(
        "nanodock-sense-lyrics-test-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp_dir);
    {
        let mut cache = LyricsCache::new(2, Some(tmp_dir.clone()));
        let lrc_a = "[00:01.00]Line A";
        let lrc_b = "[00:01.00]Line B";
        let lrc_c = "[00:01.00]Line C";
        cache.insert("a".to_owned(), Some(lrc_a), parse_lrc(lrc_a));
        cache.insert("b".to_owned(), Some(lrc_b), parse_lrc(lrc_b));
        // Touch "a" so "b" becomes LRU.
        assert!(cache.lookup("a").is_some());
        cache.insert("c".to_owned(), Some(lrc_c), parse_lrc(lrc_c));
        assert_eq!(cache.len(), 2);
    }
    // New cold cache reloads "b" transparently from disk.
    let mut cold_cache = LyricsCache::new(2, Some(tmp_dir.clone()));
    let reloaded = cold_cache.lookup("b").expect("should reload from disk");
    assert_eq!(reloaded.current_text_at(1_000), Some("Line B"));
    let _ = fs::remove_dir_all(&tmp_dir);
}

// ---------------------------------------------------------------------------
// 6. SenseService: module switches, zero-poll disabled mode & action routing
// ---------------------------------------------------------------------------

#[test]
fn sense_service_respects_module_switches_and_routes_actions() {
    let disabled_cfg = SenseServiceConfig {
        enable_im_monitor: false,
        im_show_preview: false,
        enable_privacy_monitor: false,
        enable_wireless_monitor: false,
        wireless_low_battery_threshold: 20,
        enable_input_hud: false,
        enable_online_lyrics: false,
        poll_interval_ms: 500,
        lyrics_cache_dir: None,
    };
    let svc = SenseService::new(disabled_cfg);
    assert_eq!(svc.module_id(), IslandModuleId::Devices);

    // Disabled modules perform zero polling and ignore external ingestion.
    svc.poll_once();
    svc.ingest_im_notification("Tencent.WeChat", "测试", "验证码 123456");
    svc.ingest_wireless_device(RawWirelessDevice {
        device_id: "usb:9".to_owned(),
        name: "Logi Bolt Mouse".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(10),
        transport_hint: None,
    });
    assert!(svc.take_alerts().is_empty());
    assert!(svc.snapshot().im_unreads.is_empty());
    assert!(svc.snapshot().wireless_devices.is_empty());
    assert!(svc.request_online_lyrics(TrackQuery::new("Test", "Artist")).is_none());

    // Enable IM + Wireless and verify actions + alert priority ordering.
    svc.update_config(SenseServiceConfig {
        enable_im_monitor: true,
        im_show_preview: false,
        enable_privacy_monitor: false,
        enable_wireless_monitor: true,
        wireless_low_battery_threshold: 20,
        enable_input_hud: false,
        enable_online_lyrics: false,
        poll_interval_ms: 500,
        lyrics_cache_dir: None,
    });
    svc.ingest_wireless_device(RawWirelessDevice {
        device_id: "usb:9".to_owned(),
        name: "Logi Bolt Mouse".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(10),
        transport_hint: None,
    });
    svc.ingest_im_notification("Tencent.WeChat", "微信", "你好");

    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::SetDevicesSubTab(2))));
    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::ToggleWirelessPin(
        "usb:9".to_owned()
    ))));
    assert!(!svc.handle_action(&IslandAction::Sense(SenseAction::OpenNanoMonitor)));

    let snap = svc.snapshot();
    assert_eq!(snap.active_subtab, 2);
    assert_eq!(snap.im_unreads.len(), 1);
    assert_eq!(snap.wireless_devices.len(), 1);
    assert!(snap.wireless_devices[0].pin_on_resident_bar);
    assert!(snap.wireless_devices[0].low_battery);

    let alerts = svc.take_alerts();
    assert_eq!(alerts.len(), 2);
    // ImMessage (priority 50) sorts ahead of Info low-battery alert (priority 10).
    assert_eq!(alerts[0].kind, IslandAlertKind::ImMessage);
    assert_eq!(alerts[1].kind, IslandAlertKind::Info);

    // Clear unread removes the IM entry.
    let im_id = snap.im_unreads[0].id.clone();
    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::ClearImUnread(im_id))));
    assert!(svc.snapshot().im_unreads.is_empty());
}

#[test]
fn wireless_reconcile_discovered_bluetooth_merges_external_and_refresh_action_is_async() {
    let mut monitor = WirelessMonitor::new(WirelessMonitorConfig {
        enabled: true,
        low_battery_threshold: 20,
    });
    let _ = monitor.ingest_external_device(RawWirelessDevice {
        device_id: "usb:dongle-1".to_owned(),
        name: "G PRO X LIGHTSPEED".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(65),
        transport_hint: None,
    });

    // Discovered BT batch merges alongside existing external 2.4GHz device without dropping it.
    let alerts = monitor.reconcile_discovered_bluetooth(vec![RawWirelessDevice {
        device_id: "bt:AA:BB:CC:DD:EE:FF".to_owned(),
        name: "AirPods Pro".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(15),
        transport_hint: None,
    }]);
    assert_eq!(alerts.len(), 1);
    assert!(alerts[0].title.contains("AirPods Pro"));
    assert_eq!(monitor.devices().len(), 2);
    assert!(
        monitor
            .devices()
            .iter()
            .any(|d| d.device_id == "usb:dongle-1")
    );
    assert!(
        monitor
            .devices()
            .iter()
            .any(|d| d.device_id == "bt:AA:BB:CC:DD:EE:FF" && d.low_battery)
    );

    // RefreshWireless on SenseService marks refresh pending & wakes worker without synchronous BT poll.
    let cfg = SenseServiceConfig {
        enable_im_monitor: false,
        im_show_preview: false,
        enable_privacy_monitor: false,
        enable_wireless_monitor: true,
        wireless_low_battery_threshold: 20,
        enable_input_hud: false,
        enable_online_lyrics: false,
        poll_interval_ms: 500,
        lyrics_cache_dir: None,
    };
    let svc = SenseService::new(cfg);
    svc.ingest_wireless_device(RawWirelessDevice {
        device_id: "usb:dongle-1".to_owned(),
        name: "G PRO X LIGHTSPEED".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(75),
        transport_hint: None,
    });
    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::RefreshWireless)));
    // Snapshot remains immediately accessible and retains external device.
    assert!(
        svc.snapshot()
            .wireless_devices
            .iter()
            .any(|d| d.device_id == "usb:dongle-1")
    );
}
