use super::*;

fn contains_cjk_or_fullwidth(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF
        )
    })
}

fn contains_simplified_only_hanzi(text: &str) -> bool {
    const SIMPLIFIED_ONLY: &[char] = &[
        '蓝', '备', '对', '码', '开', '统', '设', '败', '无', '发', '断', '连', '线', '离',
        '显', '变', '请', '组', '选', '邮', '账', '号', '历', '编', '译', '错', '误', '预',
        '检', '远', '脚', '录', '创', '装', '删', '关', '闭', '启', '暂', '贴', '图', '读',
        '网', '络', '项', '执', '绪', '储', '触', '额', '热', '载', '击', '诊', '资', '复',
        '写', '识', '键', '顶', '简', '体', '国', '该', '为', '传', '异', '态', '仅', '进',
        '点', '并', '经', '从', '后', '动', '这', '个', '还', '没', '现',
    ];
    text.chars().any(|c| SIMPLIFIED_ONLY.contains(&c))
}

fn all_sample_user_errors() -> Vec<AppUserError> {
    vec![
        AppUserError::BluetoothNoAdapter,
        AppUserError::BluetoothRadioAccessDenied("DeniedByUser".into()),
        AppUserError::BluetoothToggleFailed("E_FAIL".into()),
        AppUserError::BluetoothPaired,
        AppUserError::BluetoothAlreadyPaired,
        AppUserError::BluetoothPairingRejected,
        AppUserError::BluetoothPinRequiredOpenSettings,
        AppUserError::BluetoothPairingFailedCode(7),
        AppUserError::BluetoothPinCodeCheck("123456".into()),
        AppUserError::BluetoothPairingStartFailed("Timeout".into()),
        AppUserError::BluetoothDeviceFindFailed("NotFound".into()),
        AppUserError::BluetoothUnpairFailed("AccessDenied".into()),
        AppUserError::BluetoothUnpairStatusFailed(3),
        AppUserError::BluetoothAudioConnectUnsupported,
        AppUserError::BluetoothAudioDisconnectUnsupported,
        AppUserError::WidgetDesktopLayoutChanged,
        AppUserError::WidgetMonitorDisconnected,
        AppUserError::WidgetNotificationLayoutChanged,
        AppUserError::WidgetAlreadyRemoved,
        AppUserError::WidgetDesktopSpaceInsufficient,
        AppUserError::IslandMailAccountSaved,
        AppUserError::IslandMailAccountRemoved,
        AppUserError::IslandMailSyncTriggered,
        AppUserError::IslandCalendarAccountSaved,
        AppUserError::IslandCalendarAccountRemoved,
        AppUserError::IslandCalendarSyncTriggered,
        AppUserError::IslandAiAccountSaved,
        AppUserError::IslandAiAccountRemoved,
        AppUserError::IslandAiSyncTriggered,
        AppUserError::WorkshopCompileError {
            line: 12,
            col: 4,
            message: "unexpected token".into(),
        },
        AppUserError::WorkshopPreflightFailed,
        AppUserError::WorkshopPreflightFailedAt {
            line: 3,
            col: 9,
            message: "missing manifest".into(),
        },
        AppUserError::WorkshopRemoteCompileFailed,
        AppUserError::WorkshopRemoteCompileFailedAt {
            line: 8,
            col: 2,
            message: "syntax error".into(),
        },
        AppUserError::WorkshopCatalogItemNotFound("demo_clock".into()),
        AppUserError::WorkshopCatalogMissingScriptUrl("demo_clock".into()),
        AppUserError::WorkshopRuntimeClosed,
        AppUserError::WorkshopControllerUninitialized,
        AppUserError::WorkshopStarterCreated("my_counter".into()),
        AppUserError::WorkshopInstalled("weather_pro".into()),
        AppUserError::WorkshopDeleted("weather_pro".into()),
        AppUserError::WorkshopScriptNotFound("C:/widgets/demo.rn".into()),
        AppUserError::WorkshopOpenedForEdit("my_counter".into()),
        AppUserError::WorkshopScriptsFolderOpened,
        AppUserError::WorkshopCatalogSynced,
        AppUserError::WorkshopLocalScriptsRefreshed,
        AppUserError::WorkshopDevModeEnabled,
        AppUserError::WorkshopDevModeDisabled,
        AppUserError::IslandFilePathEmpty,
        AppUserError::IslandFileOpened,
        AppUserError::IslandFileOpenFailed("permission denied".into()),
        AppUserError::IslandRevealedInNanoFiles,
        AppUserError::IslandRevealedInExplorer,
        AppUserError::IslandFileRevealFailed("not found".into()),
        AppUserError::IslandShelfFilesMissingForArchive,
        AppUserError::IslandArchivePreparing {
            count: 3,
            format_badge: "ZIP".into(),
        },
        AppUserError::IslandArchiveProgressItems {
            completed: 2,
            total: 5,
        },
        AppUserError::IslandArchiveStartThreadFailed("os error".into()),
        AppUserError::IslandArchivePackingBackground("bundle.zip".into()),
        AppUserError::IslandShelfEmptyNothingToSync,
        AppUserError::IslandShelfSyncedWithClipboard(4),
        AppUserError::IslandShelfOpenedNanoFiles(4),
        AppUserError::IslandShelfCopiedToClipboard(4),
        AppUserError::IslandShelfSyncFailed,
        AppUserError::IslandOcrNoTextFound,
        AppUserError::IslandOcrExtractedChars(42),
        AppUserError::IslandOcrUnavailable("engine disabled".into()),
        AppUserError::IslandPinImagePrepFailed("clipboard busy".into()),
        AppUserError::IslandPinImageSuccess,
        AppUserError::IslandPinImageCopiedFallback,
        AppUserError::IslandImagePathEmpty,
        AppUserError::IslandImageReadFailed("corrupt png".into()),
        AppUserError::IslandNetworkOffline,
        AppUserError::IslandNetworkDirect,
        AppUserError::IslandNetworkSystemProxy,
    ]
}

#[test]
fn locale_parsing_roundtrip_and_formatters_work_for_all_four_locales() {
    for &loc in UiLocale::ALL {
        assert_eq!(UiLocale::from_u8(loc.to_u8()), loc);
        assert_eq!(UiLocale::from_code(loc.code()), Some(loc));
        assert!(!loc.native_name().is_empty());
        assert!(!loc.short_label().is_empty());
        assert!(!loc.cc_segment_key().is_empty());
        assert!(!loc.menu_action_suffix().is_empty());
        assert!(!loc.strings().menubar_shell_menu.is_empty());
    }

    assert_eq!(UiLocale::ZhCn.toggle(), UiLocale::ZhTw);
    assert_eq!(UiLocale::ZhTw.toggle(), UiLocale::ZhHk);
    assert_eq!(UiLocale::ZhHk.toggle(), UiLocale::EnUs);
    assert_eq!(UiLocale::EnUs.toggle(), UiLocale::ZhCn);

    assert_eq!(UiLocale::from_code("zh-CN"), Some(UiLocale::ZhCn));
    assert_eq!(UiLocale::from_code("zh-TW"), Some(UiLocale::ZhTw));
    assert_eq!(UiLocale::from_code("zh-Hant"), Some(UiLocale::ZhTw));
    assert_eq!(UiLocale::from_code("zh-HK"), Some(UiLocale::ZhHk));
    assert_eq!(UiLocale::from_code("zh-Hant-MO"), Some(UiLocale::ZhHk));
    assert_eq!(UiLocale::from_code("en-US"), Some(UiLocale::EnUs));
    assert_eq!(UiLocale::from_code(""), None);
    assert_eq!(
        UiLocale::negotiate_bcp47_list(&["ja-JP", "zh-HK", "en-US"]),
        Some(UiLocale::ZhHk)
    );

    assert_eq!(
        format_localized_clock(UiLocale::ZhCn, 11, 26, 4, 10, 31),
        "11月26日 周四 10:31"
    );
    assert_eq!(
        format_localized_clock(UiLocale::ZhTw, 11, 26, 4, 10, 31),
        "11月26日 週四 10:31"
    );
    assert_eq!(
        format_localized_clock(UiLocale::ZhHk, 11, 26, 4, 10, 31),
        "11月26日 週四 10:31"
    );
    assert_eq!(
        format_localized_clock(UiLocale::EnUs, 11, 26, 4, 10, 31),
        "Thu Nov 26  10:31"
    );

    assert_eq!(format_duration(UiLocale::EnUs, 3660), "1h 1m");
    assert_eq!(format_duration(UiLocale::ZhHk, 3600), "1 小時");
    assert_eq!(format_relative_file_time(UiLocale::ZhCn, 950, 1000), "刚刚");
    assert_eq!(format_relative_file_time(UiLocale::EnUs, 950, 1000), "Just now");
    assert_eq!(
        format_wifi_join_error(UiLocale::ZhTw, "Office", "bad", true),
        "無法加入「Office」，密碼可能不正確"
    );
    assert_eq!(
        format_menubar_network_tooltip(
            UiLocale::EnUs,
            false,
            None,
            false,
            true,
            false,
            false,
            None
        ),
        "Network: Not Connected (Wi-Fi Off)"
    );
}

#[test]
fn app_user_errors_cover_all_four_locales_without_simplified_leakage() {
    let samples = all_sample_user_errors();
    assert_eq!(samples.len(), 75);

    for err in &samples {
        let zh_cn = err.localize(UiLocale::ZhCn);
        let zh_tw = err.localize(UiLocale::ZhTw);
        let zh_hk = err.localize(UiLocale::ZhHk);
        let en_us = err.localize(UiLocale::EnUs);

        assert!(!zh_cn.trim().is_empty(), "empty ZhCn for {err:?}");
        assert!(!zh_tw.trim().is_empty(), "empty ZhTw for {err:?}");
        assert!(!zh_hk.trim().is_empty(), "empty ZhHk for {err:?}");
        assert!(!en_us.trim().is_empty(), "empty EnUs for {err:?}");

        assert!(
            !contains_cjk_or_fullwidth(&en_us),
            "EnUs leaked CJK/fullwidth characters for {err:?}: `{en_us}`"
        );
        assert!(
            !contains_simplified_only_hanzi(&zh_tw),
            "ZhTw leaked Simplified Hanzi for {err:?}: `{zh_tw}`"
        );
        assert!(
            !contains_simplified_only_hanzi(&zh_hk),
            "ZhHk leaked Simplified Hanzi for {err:?}: `{zh_hk}`"
        );
        assert_ne!(
            zh_cn, en_us,
            "ZhCn and EnUs must differ for {err:?}: `{zh_cn}`"
        );
        assert_eq!(err.to_string(), en_us);
    }

    // Spot-check Traditional regional terminology distinctions (TW vs HK) and CN vs EN.
    assert_eq!(
        AppUserError::BluetoothNoAdapter.localize(UiLocale::ZhCn),
        "未找到蓝牙硬件适配器"
    );
    assert_eq!(
        AppUserError::BluetoothNoAdapter.localize(UiLocale::ZhTw),
        "找不到藍牙硬體介面卡"
    );
    assert_eq!(
        AppUserError::BluetoothNoAdapter.localize(UiLocale::ZhHk),
        "找不到藍牙硬件適配器"
    );
    assert_eq!(
        AppUserError::IslandMailAccountSaved.localize(UiLocale::ZhTw),
        "電子郵件帳號已儲存並開始同步"
    );
    assert_eq!(
        AppUserError::IslandMailAccountSaved.localize(UiLocale::ZhHk),
        "電郵帳戶已儲存並開始同步"
    );
    assert_eq!(
        AppUserError::WorkshopPreflightFailed.localize(UiLocale::ZhTw),
        "指令碼預檢失敗"
    );
    assert_eq!(
        AppUserError::WorkshopPreflightFailed.localize(UiLocale::ZhHk),
        "腳本預檢失敗"
    );
}
