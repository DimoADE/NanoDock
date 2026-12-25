use super::*;

fn row(pid: u32, name: &str, cpu_percent: f32, created: u64) -> ProcessRow {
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

#[test]
fn is_never_throttle_process_covers_critical_system_audio_ime_anticheat_and_paths() {
    let protected = [
        "system",
        "SYSTEM",
        "Idle",
        "System Idle Process",
        "Registry",
        "Memory Compression",
        "smss.exe",
        "CSRSS.EXE",
        "wininit.exe",
        "winlogon.exe",
        "services.exe",
        "lsass.exe",
        "dwm.exe",
        "explorer.exe",
        "svchost.exe",
        "fontdrvhost.exe",
        "sihost.exe",
        "ctfmon.exe",
        "textinputhost.exe",
        "audiodg.exe",
        "audiosrv.exe",
        "vgc.exe",
        "vgtray.exe",
        "easyanticheat.exe",
        "easyanticheat_eos.exe",
        "beservice.exe",
        "bedaisy.sys",
        "faceitclient.exe",
        "faceitservice.exe",
        "anticheat.exe",
        "shell-app.exe",
        "nanodock.exe",
        // Full paths and whitespace padding
        r"C:\Windows\System32\audiodg.exe",
        r"C:\Windows\EXPLORER.EXE",
        "  svchost.exe  ",
        "C:/Program Files/Riot Vanguard/vgc.exe",
    ];
    for name in protected {
        assert!(is_never_throttle_process(name), "must protect {name:?}");
    }

    let normal = [
        "chrome.exe",
        "rustc.exe",
        "cargo.exe",
        "worker.exe",
        r"C:\Tools\encoder.exe",
        "explorer_helper.exe",
        "nanodock_plugin.exe",
        "",
        "   ",
    ];
    for name in normal {
        assert!(!is_never_throttle_process(name), "must not protect {name:?}");
    }
}

#[test]
fn find_matching_rule_respects_enabled_flag_case_insensitivity_and_first_match() {
    let rules = vec![
        GovernorRule {
            process_name: "encoder.exe".into(),
            action: GovernorRuleAction::Idle,
            affinity_mask: Some(0x0F),
            enabled: false,
        },
        GovernorRule {
            process_name: "Encoder.EXE".into(),
            action: GovernorRuleAction::EcoQos,
            affinity_mask: Some(0xF0),
            enabled: true,
        },
        GovernorRule {
            process_name: "encoder.exe".into(),
            action: GovernorRuleAction::High,
            affinity_mask: None,
            enabled: true,
        },
    ];

    let hit = find_matching_rule(&rules, "ENCODER.exe").expect("matches enabled rule");
    assert_eq!(hit.action, GovernorRuleAction::EcoQos);
    assert_eq!(hit.affinity_mask, Some(0xF0));
    assert!(find_matching_rule(&rules, "other.exe").is_none());
    assert!(find_matching_rule(&[], "encoder.exe").is_none());
}

#[test]
fn build_rule_targets_covers_all_seven_governor_rule_actions() {
    let cases = [
        (
            GovernorRuleAction::EcoQos,
            Some(0xF0),
            (
                GovernorDecisionKind::ThrottleEcoQos,
                Some(ProcessPriority::BelowNormal),
                Some(true),
                Some(0xF0),
            ),
        ),
        (
            GovernorRuleAction::BelowNormal,
            Some(0x03),
            (
                GovernorDecisionKind::LowerPriority,
                Some(ProcessPriority::BelowNormal),
                None,
                Some(0x03),
            ),
        ),
        (
            GovernorRuleAction::Idle,
            None,
            (
                GovernorDecisionKind::LowerPriority,
                Some(ProcessPriority::Idle),
                Some(true),
                None,
            ),
        ),
        (
            GovernorRuleAction::Normal,
            None,
            (
                GovernorDecisionKind::LowerPriority,
                Some(ProcessPriority::Normal),
                Some(false),
                None,
            ),
        ),
        (
            GovernorRuleAction::High,
            Some(0x0F),
            (
                GovernorDecisionKind::LowerPriority,
                Some(ProcessPriority::High),
                Some(false),
                Some(0x0F),
            ),
        ),
        (
            GovernorRuleAction::AffinityOnly,
            Some(0xAA),
            (GovernorDecisionKind::SetAffinity, None, None, Some(0xAA)),
        ),
        (
            GovernorRuleAction::Exempt,
            Some(0xFF),
            (GovernorDecisionKind::Restore, None, None, None),
        ),
    ];

    for (action, mask, expected) in cases {
        let rule = GovernorRule {
            process_name: "target.exe".into(),
            action,
            affinity_mask: mask,
            enabled: true,
        };
        assert_eq!(build_rule_targets(&rule), expected, "action={action:?}");
    }
}

#[test]
fn dead_processes_and_pid_reuse_evict_stale_debounce_and_managed_state() {
    let mut gov = ResourceGovernor::new();
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: false,
        cpu_threshold_percent: 80.0,
        hysteresis_release_percent: 40.0,
        sustained_ticks: 2,
        protect_foreground: true,
        use_eco_qos: true,
        e_core_mask: None,
        rules: Vec::new(),
    };

    // PID 500 (gen 100) hits tick 1 and tick 2 -> enters `managed`
    let snap1 = SystemSnapshot {
        timestamp_ms: 1000,
        processes: vec![row(500, "job.exe", 90.0, 100), row(600, "short.exe", 90.0, 200)],
        ..SystemSnapshot::default()
    };
    assert!(gov.evaluate(&snap1, None, &cfg).is_empty());
    assert_eq!(gov.consecutive_hits.get(&(500, 100)), Some(&1));
    assert_eq!(gov.consecutive_hits.get(&(600, 200)), Some(&1));

    // Next tick: PID 600 exited, PID 500 still alive -> PID 600 removed, PID 500 throttled
    let snap2 = SystemSnapshot {
        timestamp_ms: 2000,
        processes: vec![row(500, "job.exe", 90.0, 100)],
        ..SystemSnapshot::default()
    };
    let d2 = gov.evaluate(&snap2, None, &cfg);
    assert_eq!(d2.len(), 1);
    assert!(!gov.consecutive_hits.contains_key(&(600, 200)));
    assert!(gov.managed.contains_key(&(500, 100)));

    // PID 500 reused with NEW creation time (gen 999) -> old gen evicted, new gen starts at tick 1
    let snap3 = SystemSnapshot {
        timestamp_ms: 3000,
        processes: vec![row(500, "job.exe", 90.0, 999)],
        ..SystemSnapshot::default()
    };
    assert!(gov.evaluate(&snap3, None, &cfg).is_empty());
    assert!(!gov.managed.contains_key(&(500, 100)));
    assert_eq!(gov.consecutive_hits.get(&(500, 999)), Some(&1));
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 0);
}

#[test]
fn rule_driven_process_stays_managed_when_cpu_cools_but_restores_on_disable_or_exempt() {
    let mut gov = ResourceGovernor::new();
    let mut cfg = GovernorConfig {
        enabled: true,
        dry_run: false,
        cpu_threshold_percent: 80.0,
        hysteresis_release_percent: 50.0,
        sustained_ticks: 3,
        protect_foreground: true,
        use_eco_qos: true,
        e_core_mask: None,
        rules: vec![GovernorRule {
            process_name: "indexer.exe".into(),
            action: GovernorRuleAction::BelowNormal,
            affinity_mask: Some(0x0C),
            enabled: true,
        }],
    };

    let make = |ts: u64, cpu: f32| SystemSnapshot {
        timestamp_ms: ts,
        processes: vec![row(777, "INDEXER.EXE", cpu, 55)],
        ..SystemSnapshot::default()
    };

    // Explicit rule applies immediately on tick 1 even at low CPU.
    let d1 = gov.evaluate(&make(1000, 5.0), None, &cfg);
    assert_eq!(d1.len(), 1);
    assert_eq!(d1[0].kind, GovernorDecisionKind::LowerPriority);
    assert_eq!(d1[0].applied_priority, Some(ProcessPriority::BelowNormal));
    assert_eq!(d1[0].applied_affinity, Some(0x0C));
    assert!(gov.managed.get(&(777, 55)).is_some_and(|r| r.rule_driven));

    // Subsequent low-CPU tick does NOT re-emit or prematurely restore.
    assert!(gov.evaluate(&make(2000, 1.0), None, &cfg).is_empty());
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 1);

    // Changing rule to Exempt immediately restores original priority & EcoQoS.
    cfg.rules[0].action = GovernorRuleAction::Exempt;
    let d_ex = gov.evaluate(&make(3000, 1.0), None, &cfg);
    assert_eq!(d_ex.len(), 1);
    assert_eq!(d_ex[0].kind, GovernorDecisionKind::Restore);
    assert_eq!(d_ex[0].applied_priority, Some(ProcessPriority::Normal));
    assert_eq!(d_ex[0].applied_eco_qos, Some(false));
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 0);
}

#[test]
fn apply_decisions_skips_dry_run_entries_with_zero_os_side_effects() {
    let mut gov = ResourceGovernor::new();
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: true,
        sustained_ticks: 1,
        cpu_threshold_percent: 50.0,
        ..GovernorConfig::default()
    };
    let snap = SystemSnapshot {
        timestamp_ms: 1000,
        processes: vec![row(std::process::id(), "self_sim.exe", 99.0, 1)],
        ..SystemSnapshot::default()
    };
    let decisions = gov.evaluate(&snap, None, &cfg);
    assert_eq!(decisions.len(), 1);
    assert!(decisions[0].dry_run);
    assert_eq!(gov.apply_decisions(&decisions), 0);

    gov.clear_audit_log();
    assert!(gov.audit_entries().is_empty());
    assert_eq!(gov.export_audit_json(), "[]");
    assert!(gov.export_audit_text().is_empty());
}
