use shell_sysmon::{
    GovernorAuditEntry, GovernorConfig, GovernorDecision, GovernorDecisionKind, GovernorRule,
    GovernorRuleAction, GovernorStateSnapshot, ProcessPriority, ProcessRow, ResourceGovernor,
    SystemSnapshot, is_never_throttle_process,
};

fn make_row(pid: u32, name: &str, cpu_percent: f32, created: u64) -> ProcessRow {
    ProcessRow {
        pid,
        parent_pid: 0,
        name: name.to_string(),
        creation_time_100ns: created,
        cpu_percent,
        priority: ProcessPriority::Normal,
        ..ProcessRow::default()
    }
}

fn snap(ts: u64, processes: Vec<ProcessRow>) -> SystemSnapshot {
    SystemSnapshot {
        timestamp_ms: ts,
        processes,
        ..SystemSnapshot::default()
    }
}

#[test]
fn governor_debounce_resets_on_dip_and_normalizes_zero_sustained_ticks() {
    let mut gov = ResourceGovernor::new();
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: false,
        cpu_threshold_percent: 80.0,
        hysteresis_release_percent: 50.0,
        sustained_ticks: 3,
        protect_foreground: true,
        use_eco_qos: true,
        e_core_mask: None,
        rules: Vec::new(),
    };

    // Two ticks above threshold -> still debouncing (2 < 3)
    assert!(gov.evaluate(&snap(1000, vec![make_row(1001, "render.exe", 85.0, 1)]), None, &cfg).is_empty());
    assert!(gov.evaluate(&snap(2000, vec![make_row(1001, "render.exe", 80.0, 1)]), None, &cfg).is_empty());

    // Dip into hysteresis band (65% between 50 and 80) resets consecutive hit counter
    assert!(gov.evaluate(&snap(3000, vec![make_row(1001, "render.exe", 65.0, 1)]), None, &cfg).is_empty());

    // Must now sustain 3 fresh consecutive ticks before throttling
    assert!(gov.evaluate(&snap(4000, vec![make_row(1001, "render.exe", 90.0, 1)]), None, &cfg).is_empty());
    assert!(gov.evaluate(&snap(5000, vec![make_row(1001, "render.exe", 90.0, 1)]), None, &cfg).is_empty());
    let d6 = gov.evaluate(&snap(6000, vec![make_row(1001, "render.exe", 90.0, 1)]), None, &cfg);
    assert_eq!(d6.len(), 1);
    assert_eq!(d6[0].kind, GovernorDecisionKind::ThrottleEcoQos);

    // Exact hysteresis release boundary (50.0 <= 50.0) restores the process
    let d7 = gov.evaluate(&snap(7000, vec![make_row(1001, "render.exe", 50.0, 1)]), None, &cfg);
    assert_eq!(d7.len(), 1);
    assert_eq!(d7[0].kind, GovernorDecisionKind::Restore);
    assert!(d7[0].reason.contains("cooled"));

    // sustained_ticks == 0 is normalized to 1 (triggers immediately on first hot tick)
    let mut instant_cfg = cfg;
    instant_cfg.sustained_ticks = 0;
    let d8 = gov.evaluate(&snap(8000, vec![make_row(1002, "burst.exe", 80.0, 2)]), None, &instant_cfg);
    assert_eq!(d8.len(), 1);
    assert_eq!(d8[0].pid, 1002);
}

#[test]
fn governor_lower_priority_mode_and_foreground_protection_toggle() {
    let mut gov = ResourceGovernor::new();
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: false,
        cpu_threshold_percent: 70.0,
        hysteresis_release_percent: 40.0,
        sustained_ticks: 1,
        protect_foreground: false, // foreground throttling explicitly allowed
        use_eco_qos: false,        // priority-only mode (no EcoQoS)
        e_core_mask: Some(0x0F),
        rules: Vec::new(),
    };

    let d1 = gov.evaluate(
        &snap(1000, vec![make_row(2000, "game_builder.exe", 92.0, 10)]),
        Some(2000),
        &cfg,
    );
    assert_eq!(d1.len(), 1);
    assert_eq!(d1[0].kind, GovernorDecisionKind::LowerPriority);
    assert_eq!(d1[0].applied_priority, Some(ProcessPriority::BelowNormal));
    assert_eq!(d1[0].applied_eco_qos, None);
    assert_eq!(d1[0].applied_affinity, Some(0x0F));

    // Re-enabling foreground protection restores the foreground process immediately.
    let mut fg_cfg = cfg;
    fg_cfg.protect_foreground = true;
    let d2 = gov.evaluate(
        &snap(2000, vec![make_row(2000, "game_builder.exe", 95.0, 10)]),
        Some(2000),
        &fg_cfg,
    );
    assert_eq!(d2.len(), 1);
    assert_eq!(d2[0].kind, GovernorDecisionKind::Restore);
    assert_eq!(d2[0].reason, "foreground active");
}

#[test]
fn governor_skips_protected_flag_system_pids_and_whitelist_even_with_explicit_rules() {
    let mut gov = ResourceGovernor::new();
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: false,
        cpu_threshold_percent: 50.0,
        hysteresis_release_percent: 25.0,
        sustained_ticks: 1,
        protect_foreground: false,
        use_eco_qos: true,
        e_core_mask: None,
        rules: vec![
            GovernorRule {
                process_name: "audiodg.exe".into(),
                action: GovernorRuleAction::Idle,
                affinity_mask: None,
                enabled: true,
            },
            GovernorRule {
                process_name: "ppl_service.exe".into(),
                action: GovernorRuleAction::EcoQos,
                affinity_mask: None,
                enabled: true,
            },
            GovernorRule {
                process_name: "System".into(),
                action: GovernorRuleAction::Idle,
                affinity_mask: None,
                enabled: true,
            },
        ],
    };

    let mut protected_row = make_row(3003, "ppl_service.exe", 99.0, 3);
    protected_row.is_protected = true;

    let decisions = gov.evaluate(
        &snap(
            1000,
            vec![
                make_row(0, "System Idle Process", 99.0, 0),
                make_row(4, "System", 99.0, 1),
                make_row(3002, "AUDIODG.EXE", 99.0, 2),
                protected_row,
            ],
        ),
        None,
        &cfg,
    );
    assert!(decisions.is_empty());
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 0);
    assert!(is_never_throttle_process("audiodg.exe"));
}

#[test]
fn governor_restores_original_priority_and_eco_qos_and_maps_unknown_to_normal() {
    let mut gov = ResourceGovernor::new();
    let mut cfg = GovernorConfig {
        enabled: true,
        dry_run: false,
        cpu_threshold_percent: 75.0,
        hysteresis_release_percent: 40.0,
        sustained_ticks: 1,
        protect_foreground: true,
        use_eco_qos: true,
        e_core_mask: None,
        rules: Vec::new(),
    };

    let mut high_proc = make_row(4001, "compiler.exe", 95.0, 11);
    high_proc.priority = ProcessPriority::AboveNormal;
    high_proc.is_eco_qos = true;

    let mut unknown_proc = make_row(4002, "mystery.exe", 95.0, 12);
    unknown_proc.priority = ProcessPriority::Unknown;
    unknown_proc.is_eco_qos = false;

    let d1 = gov.evaluate(&snap(1000, vec![high_proc.clone(), unknown_proc.clone()]), None, &cfg);
    assert_eq!(d1.len(), 2);
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 2);

    // Disable governor -> both restored with exact original attributes (Unknown -> Normal)
    cfg.enabled = false;
    let d2 = gov.evaluate(&snap(2000, vec![high_proc, unknown_proc]), None, &cfg);
    assert_eq!(d2.len(), 2);

    let r_high = d2.iter().find(|d| d.pid == 4001).expect("restore 4001");
    assert_eq!(r_high.kind, GovernorDecisionKind::Restore);
    assert_eq!(r_high.applied_priority, Some(ProcessPriority::AboveNormal));
    assert_eq!(r_high.applied_eco_qos, Some(true));

    let r_unk = d2.iter().find(|d| d.pid == 4002).expect("restore 4002");
    assert_eq!(r_unk.kind, GovernorDecisionKind::Restore);
    assert_eq!(r_unk.applied_priority, Some(ProcessPriority::Normal));
    assert_eq!(r_unk.applied_eco_qos, Some(false));
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 0);
}

#[test]
fn governor_evaluates_all_explicit_rule_actions_end_to_end() {
    let cases = [
        (
            GovernorRuleAction::EcoQos,
            Some(0xF0),
            GovernorDecisionKind::ThrottleEcoQos,
            Some(ProcessPriority::BelowNormal),
            Some(true),
        ),
        (
            GovernorRuleAction::BelowNormal,
            None,
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::BelowNormal),
            None,
        ),
        (
            GovernorRuleAction::Idle,
            Some(0x0C),
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::Idle),
            Some(true),
        ),
        (
            GovernorRuleAction::Normal,
            None,
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::Normal),
            Some(false),
        ),
        (
            GovernorRuleAction::High,
            Some(0x03),
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::High),
            Some(false),
        ),
        (
            GovernorRuleAction::AffinityOnly,
            Some(0x55),
            GovernorDecisionKind::SetAffinity,
            None,
            None,
        ),
    ];

    for (idx, (action, mask, expected_kind, expected_prio, expected_eco)) in
        cases.into_iter().enumerate()
    {
        let mut gov = ResourceGovernor::new();
        let cfg = GovernorConfig {
            enabled: true,
            dry_run: false,
            cpu_threshold_percent: 99.0,
            hysteresis_release_percent: 10.0,
            sustained_ticks: 5,
            protect_foreground: true,
            use_eco_qos: true,
            e_core_mask: None,
            rules: vec![GovernorRule {
                process_name: "target_app.exe".into(),
                action,
                affinity_mask: mask,
                enabled: true,
            }],
        };

        let decisions = gov.evaluate(
            &snap(1000, vec![make_row(5000 + idx as u32, "TARGET_APP.EXE", 3.0, 100)]),
            None,
            &cfg,
        );
        assert_eq!(decisions.len(), 1, "action={action:?}");
        assert_eq!(decisions[0].kind, expected_kind, "action={action:?}");
        assert_eq!(decisions[0].applied_priority, expected_prio, "action={action:?}");
        assert_eq!(decisions[0].applied_eco_qos, expected_eco, "action={action:?}");
        assert_eq!(decisions[0].applied_affinity, mask, "action={action:?}");
    }
}

#[test]
fn governor_disable_does_not_emit_restore_for_dry_run_shadows() {
    let mut gov = ResourceGovernor::new();
    let mut cfg = GovernorConfig {
        enabled: true,
        dry_run: true,
        cpu_threshold_percent: 60.0,
        hysteresis_release_percent: 30.0,
        sustained_ticks: 1,
        ..GovernorConfig::default()
    };

    let d1 = gov.evaluate(&snap(1000, vec![make_row(6001, "shadow.exe", 90.0, 1)]), None, &cfg);
    assert_eq!(d1.len(), 1);
    assert_eq!(d1[0].kind, GovernorDecisionKind::DryRunWouldAct);
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 0);
    assert_eq!(gov.state_snapshot(&cfg).total_dry_run_hits, 1);

    cfg.enabled = false;
    let d2 = gov.evaluate(&snap(2000, vec![make_row(6001, "shadow.exe", 90.0, 1)]), None, &cfg);
    assert!(d2.is_empty(), "dry-run shadow must not emit a live Restore decision");
    assert_eq!(gov.state_snapshot(&cfg).total_actions, 0);
}

#[test]
fn governor_config_and_audit_models_roundtrip_and_reject_corrupt_json() {
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: false,
        cpu_threshold_percent: 82.5,
        hysteresis_release_percent: 55.0,
        sustained_ticks: 4,
        protect_foreground: true,
        use_eco_qos: true,
        e_core_mask: Some(0xF0),
        rules: vec![GovernorRule {
            process_name: "ffmpeg.exe".into(),
            action: GovernorRuleAction::EcoQos,
            affinity_mask: Some(0xF0),
            enabled: true,
        }],
    };
    let json = serde_json::to_string(&cfg).expect("serialize GovernorConfig");
    let decoded: GovernorConfig = serde_json::from_str(&json).expect("deserialize GovernorConfig");
    assert_eq!(decoded, cfg);

    let decision = GovernorDecision {
        pid: 9001,
        creation_time_100ns: 777,
        process_name: "ffmpeg.exe".into(),
        kind: GovernorDecisionKind::ThrottleEcoQos,
        reason: "sustained".into(),
        cpu_percent: 91.2,
        dry_run: false,
        applied_priority: Some(ProcessPriority::BelowNormal),
        applied_eco_qos: Some(true),
        applied_affinity: Some(0xF0),
    };
    let d_json = serde_json::to_string(&decision).expect("serialize GovernorDecision");
    let d_dec: GovernorDecision = serde_json::from_str(&d_json).expect("deserialize GovernorDecision");
    assert_eq!(d_dec, decision);

    let state = GovernorStateSnapshot {
        enabled: true,
        dry_run: false,
        active_managed_count: 1,
        total_actions: 3,
        total_dry_run_hits: 2,
        recent_audit: vec![GovernorAuditEntry {
            seq: 1,
            timestamp_ms: 123_456,
            pid: 9001,
            process_name: "ffmpeg.exe".into(),
            kind: GovernorDecisionKind::ThrottleEcoQos,
            dry_run: false,
            reason: "sustained".into(),
            cpu_percent: 91.2,
            succeeded: true,
        }],
    };
    let s_json = serde_json::to_string(&state).expect("serialize GovernorStateSnapshot");
    let s_dec: GovernorStateSnapshot =
        serde_json::from_str(&s_json).expect("deserialize GovernorStateSnapshot");
    assert_eq!(s_dec, state);

    // Invalid action enum variant or truncated payload must fail cleanly without panicking.
    assert!(serde_json::from_str::<GovernorRule>(
        r#"{"process_name":"a.exe","action":"NonExistentAction","affinity_mask":null,"enabled":true}"#
    )
    .is_err());
    assert!(serde_json::from_str::<GovernorConfig>("{invalid").is_err());
}
