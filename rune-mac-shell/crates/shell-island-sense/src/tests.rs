//! Comprehensive unit tests for `shell-island-sense`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use shell_island_core::{
    ImAppKind, IslandAction, IslandAlertKind, IslandModuleId, IslandServiceProvider,
    PrivacyIndicatorState, SenseAction, WirelessTransport,
};

use crate::im_monitor::{
    ImMonitor, ImMonitorConfig, ImWindowSample, classify_hwnd_im_app, classify_im_app_id,
    classify_im_window, classify_im_window_with_exe, extract_unread_count_from_title,
    focus_im_window, mask_verification_codes,
};
use crate::im_win32::{ImWakeStrategy, choose_im_wake_strategy};
use crate::input_hud::{InputHudMonitor, langid_to_ime_label};
use crate::online_lyrics::{
    LyricCandidate, LyricDisplayWindow, LyricsCache, MusicSourceHint, TrackQuery,
    normalize_track_text, parse_lrc, score_candidate,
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
use crate::wpn_fallback::{
    WpnToastEventWake, lookup_toast_handler_primary_id, register_toast_handler_lookup,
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
        ..ImMonitorConfig::default()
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

#[test]
fn wireless_keyboard_classification_never_misidentifies_as_headset() {
    let rules = default_compat_rules();
    // 2.4G / Lightspeed / Slipstream / HyperSpeed keyboards stay `keyboard` with Receiver24Ghz.
    assert_eq!(
        classify_wireless_device("Logitech G915 LIGHTSPEED", 0, &rules),
        ("keyboard".to_owned(), WirelessTransport::Receiver24Ghz)
    );
    assert_eq!(
        classify_wireless_device("Corsair K70 Slipstream Keyboard", 0, &rules),
        ("keyboard".to_owned(), WirelessTransport::Receiver24Ghz)
    );
    assert_eq!(
        classify_wireless_device("2.4G 机械键盘", 0, &rules),
        ("keyboard".to_owned(), WirelessTransport::Receiver24Ghz)
    );
    // Common wireless keyboard brands and models.
    for name in [
        "Keychron K8 Pro",
        "Nuphy Air75 V2",
        "Lofree Flow",
        "Logi K380",
        "Apple Magic Keyboard",
        "RK Royal Kludge",
        "Akko 3068B",
        "HHKB Hybrid",
        "AULA F75",
    ] {
        let (cat, _) = classify_wireless_device(name, 0, &rules);
        assert_eq!(cat, "keyboard", "expected keyboard category for `{name}`");
    }
    // Unnamed BLE/Classic keyboard identified solely via CoD (Major 0x05, Minor 0x10 or combo 0x30).
    assert_eq!(
        classify_wireless_device("BT5.0 KB-75", (0x05 << 8) | (0x10 << 2), &rules),
        ("keyboard".to_owned(), WirelessTransport::Bluetooth)
    );
    assert_eq!(
        classify_wireless_device("Compact Combo", (0x05 << 8) | (0x30 << 2), &rules),
        ("keyboard".to_owned(), WirelessTransport::Bluetooth)
    );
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
        ..SenseServiceConfig::default()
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
        ..SenseServiceConfig::default()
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

    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::SetDevicesSubTab(1))));
    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::SetMessagesSubTab(1))));
    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::ToggleWirelessPin(
        "usb:9".to_owned()
    ))));
    assert!(!svc.handle_action(&IslandAction::Sense(SenseAction::OpenNanoMonitor)));

    let snap = svc.snapshot();
    assert_eq!(snap.active_subtab, 1);
    assert_eq!(snap.messages_subtab, 1);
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
        ..SenseServiceConfig::default()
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

// ---------------------------------------------------------------------------
// 7. Bug 5 & Bluetooth Bridging: Exe classification, Window Flash, WPN Ex,
//    External Bluetooth Sync & Immediate on_change Callback
// ---------------------------------------------------------------------------

#[test]
fn im_exe_classification_and_broadened_app_id_matching() {
    // WeChat 4.x (Weixin.exe) and QQ NT (QQ.exe / TIM.exe) custom-titled windows.
    assert_eq!(
        classify_im_window_with_exe("Qt51514QWindowIcon", "微信", "Weixin.exe"),
        Some(ImAppKind::WeChat)
    );
    assert_eq!(
        classify_im_window_with_exe("Qt51514QWindowIcon", "产品讨论群", "C:\\Program Files\\Tencent\\Weixin\\Weixin.exe"),
        Some(ImAppKind::WeChat)
    );
    assert_eq!(
        classify_im_window_with_exe("Chrome_WidgetWin_1", "研发群聊", "QQ.exe"),
        Some(ImAppKind::Qq)
    );
    assert_eq!(
        classify_im_window_with_exe("TXGuiFoundation", "同事A", "TIM.exe"),
        Some(ImAppKind::Qq)
    );
    assert_eq!(
        classify_im_window_with_exe("Chrome_WidgetWin_1", "Workspace", "Lark.exe"),
        Some(ImAppKind::Feishu)
    );
    assert_eq!(
        classify_im_window_with_exe("Chrome_WidgetWin_1", "考勤审批", "DingTalk.exe"),
        Some(ImAppKind::DingTalk)
    );
    assert_eq!(
        classify_im_window_with_exe("Chrome_WidgetWin_1", "内部群", "WXWork.exe"),
        Some(ImAppKind::WeCom)
    );

    // Filter out helper/login/tray/tooltip/toast/splash and empty-title windows.
    assert_eq!(
        classify_im_window_with_exe("Qt51514QWindowIcon", "", "Weixin.exe"),
        None
    );
    assert_eq!(
        classify_im_window_with_exe("WeChatLoginWndForPC", "微信", "Weixin.exe"),
        None
    );
    assert_eq!(
        classify_im_window_with_exe("TrayIconMessageWindow", "QQ", "QQ.exe"),
        None
    );
    assert_eq!(
        classify_im_window_with_exe("Qt5Tooltip", "提示", "Weixin.exe"),
        None
    );
    assert_eq!(
        classify_im_window_with_exe("ToastNotifyWnd", "新消息", "QQ.exe"),
        None
    );
    assert_eq!(
        classify_im_window_with_exe("SplashScreenWnd", "启动中", "Feishu.exe"),
        None
    );
    // QQMusic shares Tencent's TXGuiFoundation window class and must NEVER be classified as QQ.
    assert_eq!(
        classify_im_window_with_exe("TXGuiFoundation", "QQ音乐", "QQMusic.exe"),
        None
    );
    assert_eq!(
        classify_im_window_with_exe("TXGuiFoundation", "周杰伦 - 晴天", "QQMusic.exe"),
        None
    );
    assert_eq!(
        classify_im_window_with_exe("TXGuiFoundation", "QQ", "QQ.exe"),
        Some(ImAppKind::Qq)
    );

    // Broadened classify_im_app_id matching without false positives.
    assert_eq!(classify_im_app_id("Weixin.exe", ""), Some(ImAppKind::WeChat));
    assert_eq!(classify_im_app_id("opaque-aumid-123", "微信"), Some(ImAppKind::WeChat));
    assert_eq!(classify_im_app_id("opaque-aumid-456", "企业微信"), Some(ImAppKind::WeCom));
    assert_eq!(classify_im_app_id("QQ.exe", "好友"), Some(ImAppKind::Qq));
    assert_eq!(classify_im_app_id("TIM.exe", ""), Some(ImAppKind::Qq));
    assert_eq!(classify_im_app_id("opaque-aumid-789", "腾讯QQ"), Some(ImAppKind::Qq));
    assert_eq!(classify_im_app_id("com.larksuite.lark", ""), Some(ImAppKind::Feishu));
    assert_eq!(classify_im_app_id("DingTalk.exe", ""), Some(ImAppKind::DingTalk));
    assert_eq!(classify_im_app_id("WXWork.exe", ""), Some(ImAppKind::WeCom));

    // Must not falsely match non-IM apps or substrings.
    assert_eq!(classify_im_app_id("com.example.fooqqbar", "Hello"), None);
    assert_eq!(classify_im_app_id("Tencent.QQMusic", "QQ音乐"), None);
    assert_eq!(classify_im_app_id("chrome.exe", "微信 - Google Chrome"), None);
}

#[test]
fn im_window_flash_and_notification_ex_work_for_wechat4_and_qqnt() {
    use std::time::{Duration, Instant};

    let mut monitor = ImMonitor::new(ImMonitorConfig::default());
    let t0 = Instant::now();

    // Silent startup seeding with opaque AUMID + app_name sets unread without emitting alert.
    let seeded = monitor.ingest_notification_ex(
        "{6D809377-6AF0-444B-8957-A3773F02200E}\\opaque",
        "微信",
        "李四",
        "在吗",
        false,
    );
    assert!(seeded.is_none());
    assert_eq!(monitor.unread_entries().len(), 1);
    assert_eq!(monitor.unread_entries()[0].app, ImAppKind::WeChat);
    assert_eq!(monitor.unread_entries()[0].unread_count, 1);

    // Taskbar flash from Weixin.exe (no `(N)` in title) creates HWND-backed entry & alert,
    // labeled cleanly as "微信" (never "微信 #1") when only one WeChat instance exists.
    let flash1 = monitor
        .ingest_window_flash_at(0x3001, "Weixin.exe", "微信", 25384, t0)
        .expect("Weixin.exe flash should produce IM alert");
    assert_eq!(flash1.kind, IslandAlertKind::ImMessage);
    assert_eq!(flash1.title, "微信");
    assert_eq!(flash1.action_label.as_deref(), Some("切到窗口"));
    assert_eq!(
        flash1.action_payload.as_deref(),
        Some(&format!("focus_im:{}", 0x3001usize)[..])
    );

    // Continuous `FLASHW_TIMERNOFG` blink pulses every 500ms for 6 seconds (12 pulses) must
    // coalesce into the same flash session without incrementing unread or emitting repeat toasts.
    for tick in 1..=12u64 {
        let pulse_at = t0 + Duration::from_millis(tick * 500);
        assert!(
            monitor
                .ingest_window_flash_at(0x3001, "Weixin.exe", "微信", 25384, pulse_at)
                .is_none(),
            "continuous blink pulse #{tick} must be coalesced"
        );
    }

    // A genuinely separate flash arriving after a quiet gap >= FLASH_BURST_QUIET_GAP increments.
    let flash2 = monitor
        .ingest_window_flash_at(
            0x3001,
            "Weixin.exe",
            "微信",
            25384,
            t0 + Duration::from_secs(20),
        )
        .expect("second flash after quiet gap should increment unread");
    assert!(flash2.body.contains("2 条未读消息"));

    // Subsequent window poll with WeChat still background (title still "微信") keeps unread = 2.
    let poll_alerts = monitor.reconcile_windows_with_pids(&[(
        25384,
        ImWindowSample {
            hwnd: 0x3001,
            app: ImAppKind::WeChat,
            class_name: "Qt51514QWindowIcon".to_owned(),
            title: "微信".to_owned(),
            is_foreground: false,
            is_iconic: false,
        },
    )]);
    assert!(poll_alerts.is_empty());
    let wechat_win = monitor
        .unread_entries()
        .into_iter()
        .find(|e| e.target_hwnd == 0x3001)
        .expect("flash-backed WeChat entry should persist across polls");
    assert_eq!(wechat_win.unread_count, 2);
    assert_eq!(wechat_win.account_label, "微信");

    // Focusing the window clears BOTH the window-backed entry AND any standalone `wechat:notif`,
    // and flashing while foreground is ignored.
    let _ = monitor.reconcile_windows_with_pids(&[(
        25384,
        ImWindowSample {
            hwnd: 0x3001,
            app: ImAppKind::WeChat,
            class_name: "Qt51514QWindowIcon".to_owned(),
            title: "微信".to_owned(),
            is_foreground: true,
            is_iconic: false,
        },
    )]);
    assert!(
        monitor.unread_entries().is_empty(),
        "focusing WeChat must clear both window and wechat:notif entries"
    );
    assert!(
        monitor
            .ingest_window_flash_at(
                0x3001,
                "Weixin.exe",
                "微信",
                25384,
                t0 + Duration::from_secs(30),
            )
            .is_none()
    );

    // Non-IM flash is ignored.
    assert!(monitor.ingest_window_flash(0x9999, "notepad.exe", "notes.txt").is_none());
}

#[test]
fn single_wechat_account_never_shows_account_slot_or_duplicates_across_hwnds() {
    use std::time::{Duration, Instant};

    let mut monitor = ImMonitor::new(ImMonitorConfig::default());
    let t0 = Instant::now();

    // 1. Multiple windows of the SAME WeChat PID (main + helper/popout) collapse into ONE entry.
    let _ = monitor.reconcile_windows_with_pids(&[
        (
            25384,
            ImWindowSample {
                hwnd: 0x1C0862,
                app: ImAppKind::WeChat,
                class_name: "Qt51514QWindowIcon".to_owned(),
                title: "微信".to_owned(),
                is_foreground: false,
                is_iconic: true,
            },
        ),
        (
            25384,
            ImWindowSample {
                hwnd: 0x640742,
                app: ImAppKind::WeChat,
                class_name: "Qt51514QWindowIcon".to_owned(),
                title: "Weixin".to_owned(),
                is_foreground: false,
                is_iconic: false,
            },
        ),
    ]);
    assert_eq!(monitor.tracked_windows().len(), 1);
    assert_eq!(monitor.tracked_windows()[0].account_label, "微信");

    // 2. Flash on main HWND + flash on sibling HWND of same PID stay on the single account.
    let alert = monitor
        .ingest_window_flash_at(0x1C0862, "Weixin.exe", "微信", 25384, t0)
        .expect("initial WeChat flash alerts once");
    assert_eq!(alert.title, "微信");
    assert!(
        monitor
            .ingest_window_flash_at(
                0x640742,
                "Weixin.exe",
                "Weixin",
                25384,
                t0 + Duration::from_millis(600),
            )
            .is_none(),
        "sibling HWND flash of same PID must coalesce into the same single account"
    );
    assert_eq!(monitor.unread_entries().len(), 1);
    assert_eq!(monitor.unread_entries()[0].unread_count, 1);

    // 3. Closing to tray (HWND switches to tray host under same PID) migrates without `#2`.
    let _ = monitor.reconcile_windows_with_pids(&[(
        25384,
        ImWindowSample {
            hwnd: 0x3A07F6,
            app: ImAppKind::WeChat,
            class_name: "Qt51514WxTrayIconMessageWindowClass".to_owned(),
            title: "微信".to_owned(),
            is_foreground: false,
            is_iconic: true,
        },
    )]);
    assert_eq!(monitor.unread_entries().len(), 1);
    assert_eq!(monitor.unread_entries()[0].account_label, "微信");
    assert_eq!(monitor.unread_entries()[0].target_hwnd, 0x3A07F6);

    // 4. Reopening WeChat into a fresh HWND under same PID keeps label "微信" and clears on focus.
    let _ = monitor.reconcile_windows_with_pids(&[(
        25384,
        ImWindowSample {
            hwnd: 0x2D0999,
            app: ImAppKind::WeChat,
            class_name: "Qt51514QWindowIcon".to_owned(),
            title: "微信".to_owned(),
            is_foreground: true,
            is_iconic: false,
        },
    )]);
    assert!(monitor.unread_entries().is_empty());
    assert_eq!(monitor.tracked_windows().len(), 1);
    assert_eq!(monitor.tracked_windows()[0].account_label, "微信");

    // 5. Only when two DISTINCT WeChat PIDs run concurrently do `#1`/`#2` labels appear, and
    //    closing the second instance strips `#1` back to plain "微信".
    let _ = monitor.reconcile_windows_with_pids(&[
        (
            25384,
            ImWindowSample {
                hwnd: 0x2D0999,
                app: ImAppKind::WeChat,
                class_name: "Qt51514QWindowIcon".to_owned(),
                title: "微信".to_owned(),
                is_foreground: false,
                is_iconic: false,
            },
        ),
        (
            99999,
            ImWindowSample {
                hwnd: 0x555500,
                app: ImAppKind::WeChat,
                class_name: "Qt51514QWindowIcon".to_owned(),
                title: "微信".to_owned(),
                is_foreground: false,
                is_iconic: false,
            },
        ),
    ]);
    let two_labels: Vec<String> = monitor
        .tracked_windows()
        .into_iter()
        .map(|w| w.account_label)
        .collect();
    assert!(two_labels.contains(&"微信 #1".to_owned()));
    assert!(two_labels.contains(&"微信 #2".to_owned()));

    let _ = monitor.reconcile_windows_with_pids(&[(
        25384,
        ImWindowSample {
            hwnd: 0x2D0999,
            app: ImAppKind::WeChat,
            class_name: "Qt51514QWindowIcon".to_owned(),
            title: "微信".to_owned(),
            is_foreground: false,
            is_iconic: false,
        },
    )]);
    assert_eq!(monitor.tracked_windows().len(), 1);
    assert_eq!(monitor.tracked_windows()[0].account_label, "微信");
}

#[test]
fn sense_service_on_change_and_external_bluetooth_sync_prune_stale_devices() {
    let cfg = SenseServiceConfig {
        enable_im_monitor: true,
        im_show_preview: false,
        enable_privacy_monitor: false,
        enable_wireless_monitor: true,
        wireless_low_battery_threshold: 20,
        enable_input_hud: false,
        enable_online_lyrics: false,
        poll_interval_ms: 500,
        lyrics_cache_dir: None,
        ..SenseServiceConfig::default()
    };
    let svc = Arc::new(SenseService::new(cfg));
    let changes = Arc::new(AtomicUsize::new(0));
    let changes_cb = Arc::clone(&changes);
    let svc_cb = Arc::clone(&svc);
    svc.set_on_change(move || {
        // Must not deadlock when reading snapshot inside on_change callback.
        let _ = svc_cb.snapshot();
        changes_cb.fetch_add(1, Ordering::SeqCst);
    });

    // Explicit 2.4GHz dongle registered via ingest_wireless_device.
    svc.ingest_wireless_device(RawWirelessDevice {
        device_id: "usb:dongle-1".to_owned(),
        name: "G PRO X LIGHTSPEED".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(80),
        transport_hint: Some(WirelessTransport::Receiver24Ghz),
    });
    assert_eq!(changes.load(Ordering::SeqCst), 1);

    // Sync two WinRT Bluetooth devices alongside the 2.4GHz dongle.
    let bt_a = RawWirelessDevice {
        device_id: "Bluetooth#Bluetooth11:22:33:44:55:66-aa:bb:cc:dd:ee:01".to_owned(),
        name: "AirPods Pro".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(72),
        transport_hint: Some(WirelessTransport::Bluetooth),
    };
    let bt_b = RawWirelessDevice {
        device_id: "Bluetooth#Bluetooth11:22:33:44:55:66-aa:bb:cc:dd:ee:02".to_owned(),
        name: "Keychron K3 Pro".to_owned(),
        class_of_device: 0,
        connected: true,
        battery_percent: Some(15),
        transport_hint: Some(WirelessTransport::Bluetooth),
    };
    svc.sync_external_wireless_devices(vec![bt_a.clone(), bt_b]);
    assert_eq!(changes.load(Ordering::SeqCst), 2);
    assert_eq!(svc.snapshot().wireless_devices.len(), 3);

    // Syncing identical devices produces no spurious on_change notification.
    let _ = svc.take_alerts();
    svc.sync_external_wireless_devices(vec![bt_a.clone()]);
    // bt_b was pruned -> device list changed -> fires on_change; usb:dongle-1 stays intact!
    assert_eq!(changes.load(Ordering::SeqCst), 3);
    let snap = svc.snapshot();
    assert_eq!(snap.wireless_devices.len(), 2);
    assert!(snap.wireless_devices.iter().any(|d| d.device_id == "usb:dongle-1"));
    assert!(snap.wireless_devices.iter().any(|d| d.name == "AirPods Pro"));

    // Identical re-sync does not fire on_change.
    svc.sync_external_wireless_devices(vec![bt_a.clone()]);
    assert_eq!(changes.load(Ordering::SeqCst), 3);

    // Win32 BT discovery with same MAC does not duplicate the synced WinRT BT entry.
    let mut wm = WirelessMonitor::new(WirelessMonitorConfig::default());
    let _ = wm.reconcile_discovered_bluetooth(vec![RawWirelessDevice {
        device_id: "bt:AA:BB:CC:DD:EE:01".to_owned(),
        name: "AirPods Pro".to_owned(),
        class_of_device: 0x000404,
        connected: true,
        battery_percent: None,
        transport_hint: None,
    }]);
    let _ = wm.sync_external_bluetooth_devices(vec![bt_a]);
    assert_eq!(wm.devices().len(), 1);
    assert_eq!(wm.devices()[0].battery_percent, Some(72));

    // IM window flash and silent notification_ex both fire on_change.
    assert!(svc.ingest_im_window_flash(0x4001, "QQ.exe", "项目群"));
    assert_eq!(changes.load(Ordering::SeqCst), 4);
    svc.ingest_im_notification_ex("opaque-guid", "微信", "王五", "你好", false);
    assert_eq!(changes.load(Ordering::SeqCst), 5);
    assert_eq!(svc.snapshot().im_unreads.len(), 2);
    // Only the flash emitted an alert banner (the seeded WPN notification had emit_alert=false).
    assert_eq!(svc.take_alerts().len(), 1);
}

// ---------------------------------------------------------------------------
// 8. Stage 1-A: Per-client IM switches, ClearAllImUnreads, Safe Wake Routing,
//    HWND Classification, WPN Fallback/EventWake, and Multi-line Lyric Window
// ---------------------------------------------------------------------------

#[test]
fn im_per_client_switches_filter_windows_notifications_flashes_and_clear_all() {
    let mut cfg = SenseServiceConfig {
        enable_im_monitor: true,
        enable_privacy_monitor: false,
        enable_wireless_monitor: false,
        enable_input_hud: false,
        enable_online_lyrics: false,
        im_enable_wechat: true,
        im_enable_qq: false,
        im_enable_wecom: true,
        im_enable_feishu: false,
        im_enable_dingtalk: true,
        ..SenseServiceConfig::default()
    };
    let svc = SenseService::new(cfg.clone());

    // QQ and Feishu are disabled -> notifications and flashes are dropped.
    svc.ingest_im_notification("QQ.exe", "好友", "你好");
    svc.ingest_im_notification("com.bytedance.feishu", "飞书", "会议提醒");
    assert!(!svc.ingest_im_window_flash(0x5001, "QQ.exe", "QQ"));
    assert!(!svc.ingest_im_window_flash(0x5002, "Feishu.exe", "飞书"));
    assert!(svc.snapshot().im_unreads.is_empty());

    // WeChat, WeCom, and DingTalk are enabled -> recorded cleanly.
    assert!(svc.ingest_im_window_flash(0x5003, "Weixin.exe", "微信"));
    svc.ingest_im_notification("WXWork.exe", "企微", "审批通过");
    svc.ingest_im_notification("DingTalk.exe", "钉钉", "日程");
    assert_eq!(svc.snapshot().im_unreads.len(), 3);

    // Turning WeCom off prunes its existing unread entry immediately.
    cfg.im_enable_wecom = false;
    svc.update_config(cfg);
    let after_prune = svc.snapshot().im_unreads;
    assert_eq!(after_prune.len(), 2);
    assert!(after_prune.iter().all(|e| e.app != ImAppKind::WeCom));

    // ClearAllImUnreads empties all remaining unreads in one action.
    assert!(svc.handle_action(&IslandAction::Sense(SenseAction::ClearAllImUnreads)));
    assert!(svc.snapshot().im_unreads.is_empty());
}

#[test]
fn im_notification_preview_combines_sender_and_body_with_otp_masking() {
    let cfg = SenseServiceConfig {
        enable_im_monitor: true,
        im_show_preview: true,
        enable_privacy_monitor: false,
        enable_wireless_monitor: false,
        enable_input_hud: false,
        enable_online_lyrics: false,
        ..SenseServiceConfig::default()
    };
    let svc = SenseService::new(cfg);
    svc.ingest_im_notification_ex("QQ.exe", "QQ", "产品群", "新版本验证码 482910 已发布", true);
    let entries = svc.snapshot().im_unreads;
    assert_eq!(entries.len(), 1);
    let preview = entries[0].preview_text.as_deref().unwrap_or("");
    assert!(preview.contains("产品群："), "expected sender prefix in preview, got: {preview}");
    assert!(!preview.contains("482910"), "OTP must remain masked: {preview}");
    assert!(preview.contains("******"), "masked asterisks expected: {preview}");
}

#[test]
fn im_wake_strategy_protects_wechat4_feishu_and_qq_in_tray() {
    // WeChat 4.x hidden in tray MUST NOT use SW_SHOW (anti-white-screen).
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::WeChat), "Qt51514QWindowIcon", false, false),
        ImWakeStrategy::WeChat4HiddenSafe
    );
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::WeChat), "Qt51514QWindowIcon", true, true),
        ImWakeStrategy::FocusOrRestore
    );
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::WeChat), "WeChatMainWndForPC", false, false),
        ImWakeStrategy::ShowAndFocus
    );

    // Feishu hidden in tray MUST relaunch single-instance Feishu.exe (anti-skeleton-freeze).
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::Feishu), "Chrome_WidgetWin_1", false, false),
        ImWakeStrategy::FeishuRelaunch
    );
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::Feishu), "Chrome_WidgetWin_1", true, true),
        ImWakeStrategy::FocusOrRestore
    );

    // QQ tray host or hidden QQ window routes to QQ tray activation.
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::Qq), "Electron_NotifyIconHostWindow", false, false),
        ImWakeStrategy::QqTrayActivate
    );
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::Qq), "Chrome_WidgetWin_1", false, false),
        ImWakeStrategy::QqTrayActivate
    );
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::Qq), "Chrome_WidgetWin_1", true, false),
        ImWakeStrategy::FocusOrRestore
    );

    // WeCom / DingTalk hidden windows keep ShowAndFocus.
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::WeCom), "WeWorkWindow", false, false),
        ImWakeStrategy::ShowAndFocus
    );
    assert_eq!(
        choose_im_wake_strategy(Some(ImAppKind::DingTalk), "StandardFrame_DingTalk", false, false),
        ImWakeStrategy::ShowAndFocus
    );
}

#[test]
fn classify_hwnd_and_wechat4_hidden_focus_never_shows_hidden_qt_window() {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindowVisible, RegisterClassW,
        WINDOW_EX_STYLE, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    assert_eq!(classify_hwnd_im_app(0), None);
    assert!(!focus_im_window(0));

    unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    unsafe {
        let hinst = GetModuleHandleW(None).unwrap().into();
        let class = w!("Qt51514QWindowIcon");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: class,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("微信"),
            WS_OVERLAPPEDWINDOW,
            -10_000,
            -10_000,
            600,
            500,
            None,
            None,
            Some(hinst),
            None,
        )
        .expect("create synthetic hidden WeChat 4.x window");

        let raw = hwnd.0 as isize;
        let classified = classify_hwnd_im_app(raw);
        assert_eq!(classified.map(|(k, _)| k), Some(ImAppKind::WeChat));

        // Hidden Qt*QWindowIcon MUST NOT be force-shown with SW_SHOW (anti-white-screen) and
        // multi-instance IM clients (WeChat/QQ) MUST NOT relaunch via executable spawn.
        assert!(!focus_im_window(raw));
        assert!(!IsWindowVisible(hwnd).as_bool());
        assert!(crate::im_win32::is_relaunch_forbidden_multi_instance_im(
            ImAppKind::WeChat
        ));
        assert!(crate::im_win32::is_relaunch_forbidden_multi_instance_im(
            ImAppKind::Qq
        ));
        assert!(!crate::im_win32::is_relaunch_forbidden_multi_instance_im(
            ImAppKind::Feishu
        ));

        let _ = DestroyWindow(hwnd);
    }
}

#[test]
fn wpn_fallback_lookup_hook_and_event_wake_degrade_safely() {
    use std::time::Duration;

    fn mock_lookup(id: u32, arrival_time: i64) -> Option<String> {
        match (id, arrival_time) {
            (10, 133_500_000_000_000_000) => Some("QQ".to_owned()),
            (11, 133_500_000_000_000_001) => Some("Tencent.Weixin".to_owned()),
            _ => None,
        }
    }

    register_toast_handler_lookup(Some(mock_lookup));
    assert_eq!(
        lookup_toast_handler_primary_id(10, 133_500_000_000_000_000).as_deref(),
        Some("QQ")
    );
    assert_eq!(
        lookup_toast_handler_primary_id(10, 133_500_000_000_000_999),
        None
    );
    assert_eq!(lookup_toast_handler_primary_id(0, 100), None);
    register_toast_handler_lookup(None);

    // Degraded wake never panics and returns false cleanly.
    let dormant = WpnToastEventWake::degraded();
    assert!(!dormant.is_active());
    assert!(!dormant.take_signaled());
    assert!(!dormant.wait_timeout(Duration::from_millis(1)));

    // Live EventLog wake initializes or degrades safely without panicking.
    let live = WpnToastEventWake::new();
    let _ = live.take_signaled();
    let _ = live.wait_timeout(Duration::from_millis(1));
    live.signal_wake();
    let _ = live.take_signaled();
}

#[test]
fn query_lyric_window_slices_prev_curr_next_with_offset_and_negative_cache_retry() {
    let svc = SenseService::new(SenseServiceConfig {
        enable_im_monitor: false,
        enable_privacy_monitor: false,
        enable_wireless_monitor: false,
        enable_input_hud: false,
        enable_online_lyrics: false,
        ..SenseServiceConfig::default()
    });

    let lrc = "[00:10.00]第一句歌词\n[00:20.00]第二句歌词\n[00:25.00]\n[00:30.00]第三句歌词\n";
    let query = TrackQuery::new("晴天", "周杰伦");
    svc.lyrics_engine()
        .put_cached(&query, Some(lrc), parse_lrc(lrc));

    // Before first line (intro): prev/current empty, next shows upcoming lines.
    let intro = svc.query_lyric_window("周杰伦", "晴天", 269, 4_000, 0, false);
    assert_eq!(
        intro,
        LyricDisplayWindow {
            prev_line: String::new(),
            current_line: String::new(),
            next_line: "第一句歌词".to_owned(),
            prev_lines: Vec::new(),
            next_lines: vec![
                "第一句歌词".to_owned(),
                "第二句歌词".to_owned(),
                "第三句歌词".to_owned(),
            ],
            has_lyrics: true,
            loading: false,
            error: None,
        }
    );

    // 6-line lyric file verifies symmetric 5-line window (2 prev + current + 2 next).
    let lrc6 = "[00:05.00]第1句\n[00:10.00]第2句\n[00:15.00]第3句\n[00:20.00]第4句\n[00:25.00]第5句\n[00:30.00]第6句\n";
    let parsed6 = parse_lrc(lrc6);
    let mid6 = parsed6.display_window_at(16_000, 0);
    assert_eq!(mid6.prev_lines, vec!["第1句", "第2句"]);
    assert_eq!(mid6.current_line, "第3句");
    assert_eq!(mid6.next_lines, vec!["第4句", "第5句"]);
    assert_eq!(mid6.prev_line, "第2句");
    assert_eq!(mid6.next_line, "第4句");
    let start6 = parsed6.display_window_at(6_000, 0);
    assert!(start6.prev_lines.is_empty());
    assert_eq!(start6.current_line, "第1句");
    assert_eq!(start6.next_lines, vec!["第2句", "第3句", "第4句", "第5句"]);

    // Middle line with +500ms offset advances [00:20.00] to trigger at 19_500ms.
    let shifted = svc.query_lyric_window("周杰伦", "晴天", 269, 19_500, 500, false);
    assert_eq!(shifted.prev_line, "第一句歌词");
    assert_eq!(shifted.current_line, "第二句歌词");
    assert_eq!(shifted.next_line, "第三句歌词");
    assert!(shifted.has_lyrics);
    assert!(!shifted.loading);

    // Negative offset (-1000ms) delays back to line 1 at 20_500ms.
    let delayed = svc.query_lyric_window("周杰伦", "晴天", 269, 20_500, -1_000, false);
    assert_eq!(delayed.current_line, "第一句歌词");
    assert_eq!(delayed.next_line, "第二句歌词");

    // Instrumental break skips empty line when finding prev/next.
    let gap = svc.query_lyric_window("周杰伦", "晴天", 269, 26_000, 0, false);
    assert_eq!(gap.prev_line, "第二句歌词");
    assert_eq!(gap.current_line, "");
    assert_eq!(gap.next_line, "第三句歌词");
    assert!(gap.has_lyrics);

    // Uncached track with allow_online == false returns has_lyrics: false and NEVER uses title!
    let missing = svc.query_lyric_window("Unknown", "Some Song Title", 180, 15_000, 0, false);
    assert!(!missing.has_lyrics);
    assert!(!missing.loading);
    assert!(missing.current_line.is_empty());
    assert!(!missing.current_line.contains("Some Song Title"));

    // Negative cache returns has_lyrics: false with stored error, and retry clears negative cache.
    let neg_query = TrackQuery::new("NoLyricsSong", "NoArtist");
    svc.lyrics_engine()
        .record_negative_cache(&neg_query, Some("未找到在线歌词".to_owned()));
    let neg_win = svc
        .lyrics_engine()
        .query_lyric_window("NoArtist", "NoLyricsSong", 200, 10_000, 0, true);
    assert!(!neg_win.has_lyrics);
    assert!(!neg_win.loading);
    assert_eq!(neg_win.error.as_deref(), Some("未找到在线歌词"));

    // retry_online_lyrics clears the negative cache entry (with online disabled in test so zero
    // network calls occur).
    svc.retry_online_lyrics("NoArtist", "NoLyricsSong", 200);
    assert!(!svc.lyrics_engine().clear_negative_cache(&neg_query));
}

#[test]
fn online_lyrics_in_flight_guard_cleans_up_on_completion_and_panic() {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use crate::online_lyrics::InFlightGuard;

    let in_flight = Arc::new(Mutex::new(HashSet::<String>::new()));

    {
        let _guard = InFlightGuard::acquire(&in_flight, "artist|song".to_owned())
            .expect("first acquire must succeed");
        assert!(
            InFlightGuard::acquire(&in_flight, "artist|song".to_owned()).is_none(),
            "duplicate acquire while in-flight must be deduplicated"
        );
        assert!(in_flight.lock().unwrap().contains("artist|song"));
    }
    assert!(
        !in_flight.lock().unwrap().contains("artist|song"),
        "guard must remove key after normal completion"
    );

    let in_flight_panic = Arc::clone(&in_flight);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _guard = InFlightGuard::acquire(&in_flight_panic, "artist|panic".to_owned())
            .expect("panic acquire");
        assert!(in_flight_panic.lock().unwrap().contains("artist|panic"));
        panic!("simulated fetch panic");
    }));
    assert!(res.is_err());
    assert!(
        !in_flight.lock().unwrap().contains("artist|panic"),
        "RAII InFlightGuard must remove key on panic unwind"
    );
}
