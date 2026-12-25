use shell_win32::{NanoMonitorPreferences, ProcessRuleAction, ProcessRuleEntry};

use super::*;

#[test]
fn memory_pressure_level_classifies_boundaries_and_non_finite_values() {
    let cases = [
        (-5.0, MemoryPressureLevel::Normal),
        (0.0, MemoryPressureLevel::Normal),
        (74.99, MemoryPressureLevel::Normal),
        (75.0, MemoryPressureLevel::Warning),
        (89.99, MemoryPressureLevel::Warning),
        (90.0, MemoryPressureLevel::Critical),
        (100.0, MemoryPressureLevel::Critical),
        (150.0, MemoryPressureLevel::Critical),
        (f32::NAN, MemoryPressureLevel::Normal),
        (f32::NEG_INFINITY, MemoryPressureLevel::Normal),
        (f32::INFINITY, MemoryPressureLevel::Critical),
    ];
    for (pct, expected) in cases {
        assert_eq!(
            MemoryPressureLevel::from_usage_percent(pct),
            expected,
            "pct={pct:?}"
        );
    }
}

#[test]
fn process_priority_labels_and_port_protocol_strings_cover_all_variants() {
    let prio_cases = [
        (ProcessPriority::Idle, "Idle"),
        (ProcessPriority::BelowNormal, "Below Normal"),
        (ProcessPriority::Normal, "Normal"),
        (ProcessPriority::AboveNormal, "Above Normal"),
        (ProcessPriority::High, "High"),
        (ProcessPriority::Realtime, "Realtime"),
        (ProcessPriority::Unknown, "Unknown"),
    ];
    for (prio, expected) in prio_cases {
        assert_eq!(prio.label(), expected);
    }
    assert_eq!(ProcessPriority::default(), ProcessPriority::Normal);

    let proto_cases = [
        (PortProtocol::Tcp4, "TCP"),
        (PortProtocol::Tcp6, "TCP6"),
        (PortProtocol::Udp4, "UDP"),
        (PortProtocol::Udp6, "UDP6"),
    ];
    for (proto, expected) in proto_cases {
        assert_eq!(proto.as_str(), expected);
    }
}

#[test]
fn inspector_field_default_and_as_ok_cover_all_variants() {
    let default_field: InspectorField<Vec<u32>> = InspectorField::default();
    assert_eq!(default_field, InspectorField::Unsupported(String::new()));
    assert_eq!(default_field.as_ok(), None);
    assert_eq!(InspectorField::<u32>::AccessDenied.as_ok(), None);
    assert_eq!(InspectorField::<u32>::Timeout.as_ok(), None);
    assert_eq!(InspectorField::Ok(42u32).as_ok(), Some(&42));
}

#[test]
fn governor_config_from_preferences_clamps_thresholds_filters_zero_mask_and_maps_all_actions() {
    let all_actions = [
        (ProcessRuleAction::EcoQos, GovernorRuleAction::EcoQos),
        (ProcessRuleAction::BelowNormal, GovernorRuleAction::BelowNormal),
        (ProcessRuleAction::Idle, GovernorRuleAction::Idle),
        (ProcessRuleAction::Normal, GovernorRuleAction::Normal),
        (ProcessRuleAction::High, GovernorRuleAction::High),
        (ProcessRuleAction::AffinityOnly, GovernorRuleAction::AffinityOnly),
        (ProcessRuleAction::Exempt, GovernorRuleAction::Exempt),
    ];

    let mut prefs = NanoMonitorPreferences {
        governor_enabled: true,
        governor_dry_run: false,
        governor_cpu_threshold: 10, // below min 50 -> clamped to 50
        governor_protect_foreground: false,
        governor_use_eco_qos: false,
        app_rules: all_actions
            .iter()
            .enumerate()
            .map(|(idx, &(act, _))| ProcessRuleEntry {
                process_name: format!("app_{idx}.exe"),
                action: act,
                affinity_mask: Some(1u64 << idx),
                enabled: idx % 2 == 0,
            })
            .collect(),
        ..NanoMonitorPreferences::default()
    };

    // Zero affinity mask is stripped to None
    let low_cfg = GovernorConfig::from_preferences(&prefs, Some(0));
    assert!(low_cfg.enabled);
    assert!(!low_cfg.dry_run);
    assert_eq!(low_cfg.cpu_threshold_percent, 50.0);
    assert_eq!(low_cfg.hysteresis_release_percent, 30.0);
    assert_eq!(low_cfg.sustained_ticks, 3);
    assert!(!low_cfg.protect_foreground);
    assert!(!low_cfg.use_eco_qos);
    assert_eq!(low_cfg.e_core_mask, None);
    assert_eq!(low_cfg.rules.len(), all_actions.len());
    for (idx, &(_, expected_action)) in all_actions.iter().enumerate() {
        assert_eq!(low_cfg.rules[idx].action, expected_action);
        assert_eq!(low_cfg.rules[idx].affinity_mask, Some(1u64 << idx));
        assert_eq!(low_cfg.rules[idx].enabled, idx % 2 == 0);
    }

    // Threshold above 98 clamps to 98, release = 78, non-zero mask preserved
    prefs.governor_cpu_threshold = 250;
    let high_cfg = GovernorConfig::from_preferences(&prefs, Some(0xF0));
    assert_eq!(high_cfg.cpu_threshold_percent, 98.0);
    assert_eq!(high_cfg.hysteresis_release_percent, 78.0);
    assert_eq!(high_cfg.e_core_mask, Some(0xF0));
}

#[test]
fn derive_app_group_name_covers_known_exes_paths_separators_and_unicode() {
    let cases = [
        ("chrome_proxy.exe", None, "Google Chrome"),
        ("crashpad_handler.exe", None, "Google Chrome"),
        ("msedgewebview2.exe", None, "Microsoft Edge"),
        ("Code - Insiders.exe", None, "Visual Studio Code"),
        ("rust-analyzer-proc-macro-srv.exe", None, "Visual Studio Code"),
        ("plugin-container.exe", None, "Firefox"),
        ("nanodock.exe", None, "NanoDock"),
        ("explorer.exe", None, "Windows Explorer"),
        ("svchost.exe", None, "Windows Services"),
        ("WindowsTerminal.exe", None, "Windows Terminal"),
        ("openconsole.exe", None, "Windows Terminal"),
        ("discord.exe", None, "Discord"),
        ("slack.exe", None, "Slack"),
        ("WeChatAppEx.exe", None, "WeChat"),
        ("QQMusic.exe", None, "QQ"),
        ("steamwebhelper.exe", None, "Steam"),
        ("spotify.exe", None, "Spotify"),
        ("com.docker.backend.exe", None, "Docker Desktop"),
        ("pwsh.exe", None, "PowerShell"),
        ("cmd.exe", None, "Command Prompt"),
        ("clippy-driver.exe", None, "Rust Toolchain"),
        ("MSBuild.exe", None, "Visual Studio"),
        ("notion.exe", None, "Notion"),
        ("obsidian.exe", None, "Obsidian"),
        ("telegram.exe", None, "Telegram"),
        // Path-based grouping (backslash and forward slash)
        ("helper.exe", Some(r"C:\Program Files\Google\Chrome\helper.exe"), "Google Chrome"),
        ("helper.exe", Some("C:/Program Files/Microsoft/Edge/helper.exe"), "Microsoft Edge"),
        ("helper.exe", Some(r"C:\Program Files\Mozilla Firefox\helper.exe"), "Firefox"),
        ("helper.exe", Some(r"C:\Users\u\AppData\Local\Discord\app\helper.exe"), "Discord"),
        ("helper.exe", Some("C:/Users/u/AppData/Local/Slack/helper.exe"), "Slack"),
        ("helper.exe", Some(r"D:\Games\Steam\bin\helper.exe"), "Steam"),
        // Full path passed as exe_name strips directory prefix
        (r"C:\Tools\my--double__sep.exe", None, "My Double Sep"),
        // Edge cases: empty, ".exe" only, multibyte UTF-8
        ("", None, ""),
        (".exe", None, ".exe"),
        ("测试_工具-v2.EXE", None, "测试 工具 V2"),
    ];

    for (name, path, expected) in cases {
        assert_eq!(
            derive_app_group_name(name, path),
            expected,
            "name={name:?} path={path:?}"
        );
    }
}

#[test]
fn telemetry_history_sanitizes_non_finite_values_across_all_eight_channels() {
    let mut history = TelemetryHistory::default();
    history.push_sample(HistoryPoint {
        cpu_total: f32::NAN,
        cpu_kernel: f32::INFINITY,
        cpu_peak_core: f32::NEG_INFINITY,
        memory_percent: 55.5,
        gpu_percent: f32::NAN,
        disk_throughput_mbps: f32::INFINITY,
        net_rx_kbps: f32::NEG_INFINITY,
        net_tx_kbps: 12.25,
    });

    assert_eq!(history.cpu_total.back().copied(), Some(0.0));
    assert_eq!(history.cpu_kernel.back().copied(), Some(0.0));
    assert_eq!(history.cpu_peak_core.back().copied(), Some(0.0));
    assert_eq!(history.memory_percent.back().copied(), Some(55.5));
    assert_eq!(history.gpu_percent.back().copied(), Some(0.0));
    assert_eq!(history.disk_throughput_mbps.back().copied(), Some(0.0));
    assert_eq!(history.net_rx_kbps.back().copied(), Some(0.0));
    assert_eq!(history.net_tx_kbps.back().copied(), Some(12.25));
}

#[test]
fn core_models_roundtrip_via_serde_json_without_loss() {
    let snapshot = SystemSnapshot {
        timestamp_ms: 1_700_000_000_000,
        tier: SamplingTier::L1Processes,
        processes: vec![ProcessRow {
            pid: 1024,
            parent_pid: 4,
            name: "app.exe".into(),
            priority: ProcessPriority::AboveNormal,
            access_level: ProcessAccessLevel::Full,
            ..ProcessRow::default()
        }],
        startup_apps: vec![StartupAppEntry {
            id: "hkcu:Demo".into(),
            name: "Demo".into(),
            source: StartupSource::CurrentUserRun,
            impact: StartupImpact::Low,
            enabled: true,
            can_toggle: true,
            ..StartupAppEntry::default()
        }],
        services: vec![SystemServiceRow {
            name: "DemoSvc".into(),
            display_name: "Demo Service".into(),
            status: WindowsServiceStatus::Running,
            pid: 1024,
            start_type: "自动".into(),
            can_control: true,
        }],
        ..SystemSnapshot::default()
    };

    let json = serde_json::to_string(&snapshot).expect("serialize SystemSnapshot");
    let decoded: SystemSnapshot = serde_json::from_str(&json).expect("deserialize SystemSnapshot");
    assert_eq!(decoded, snapshot);

    let inspector = ProcessInspectorData {
        pid: 1024,
        name: "app.exe".into(),
        threads: InspectorField::Ok(vec![ThreadInfo {
            tid: 1,
            base_priority: 8,
            delta_priority: 0,
            state: "Active".into(),
            wait_reason: String::new(),
        }]),
        modules: InspectorField::AccessDenied,
        handles: InspectorField::Timeout,
        services: InspectorField::Unsupported("N/A".into()),
        ..ProcessInspectorData::default()
    };
    let ijson = serde_json::to_string(&inspector).expect("serialize ProcessInspectorData");
    let idecoded: ProcessInspectorData =
        serde_json::from_str(&ijson).expect("deserialize ProcessInspectorData");
    assert_eq!(idecoded, inspector);
}
