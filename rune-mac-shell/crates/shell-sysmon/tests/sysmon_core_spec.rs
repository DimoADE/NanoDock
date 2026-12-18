use std::time::Duration;

use shell_sysmon::{
    CoreTopologyKind, CpuTopology, GovernorConfig, GovernorDecisionKind, GovernorRule,
    GovernorRuleAction, HistoryPoint, InspectorField, MAX_GOVERNOR_AUDIT_ENTRIES, ProcessPriority,
    ProcessRow, RawCoreTimes, ResourceGovernor, SampleOptions, SamplingTier, SysmonSampler,
    SystemSnapshot, TELEMETRY_HISTORY_CAPACITY, TelemetryHistory, WindowsServiceStatus,
    build_process_tree, compute_core_loads, compute_process_cpu_percent, derive_app_group_name,
    inspect_process, is_never_throttle_process, query_memory_metrics, query_startup_apps,
    query_system_services, set_process_eco_qos, set_process_priority, set_startup_app_enabled,
    start_windows_service, stop_windows_service, suspend_process, terminate_process_safe,
};

fn mock_row(pid: u32, ppid: u32, name: &str, cpu_percent: f32, created: u64) -> ProcessRow {
    ProcessRow {
        pid,
        parent_pid: ppid,
        name: name.to_string(),
        creation_time_100ns: created,
        cpu_percent,
        priority: ProcessPriority::Normal,
        ..ProcessRow::default()
    }
}

#[test]
fn core_load_diff_separates_idle_from_kernel_and_detects_single_core_peak() {
    let topology = CpuTopology {
        model_name: "Mock 4C".into(),
        logical_cores: 4,
        physical_cores: 4,
        is_hybrid: true,
        p_core_mask: 0b0011,
        e_core_mask: 0b1100,
        core_kinds: vec![
            CoreTopologyKind::Performance,
            CoreTopologyKind::Performance,
            CoreTopologyKind::Efficiency,
            CoreTopologyKind::Efficiency,
        ],
    };
    let prev = vec![
        RawCoreTimes { idle_100ns: 1000, kernel_100ns: 1000, user_100ns: 0 },
        RawCoreTimes { idle_100ns: 1000, kernel_100ns: 1000, user_100ns: 0 },
        RawCoreTimes { idle_100ns: 1000, kernel_100ns: 1000, user_100ns: 0 },
        RawCoreTimes { idle_100ns: 1000, kernel_100ns: 1000, user_100ns: 0 },
    ];
    // Core 0: 0% busy (idle=1000, kernel=1000, user=0)
    // Core 1: 100% busy (idle=0, kernel=200, user=800 -> kernel_active=20%, user=80%)
    // Core 2: 50% busy (idle=500, kernel=600, user=400 -> kernel_active=10%, user=40%)
    // Core 3: 10% busy (idle=900, kernel=950, user=50 -> kernel_active=5%, user=5%)
    let curr = vec![
        RawCoreTimes { idle_100ns: 2000, kernel_100ns: 2000, user_100ns: 0 },
        RawCoreTimes { idle_100ns: 1000, kernel_100ns: 1200, user_100ns: 800 },
        RawCoreTimes { idle_100ns: 1500, kernel_100ns: 1600, user_100ns: 400 },
        RawCoreTimes { idle_100ns: 1900, kernel_100ns: 1950, user_100ns: 50 },
    ];

    let (total, kernel, user, peak_idx, peak_pct, per_core) =
        compute_core_loads(&prev, &curr, &topology);
    assert_eq!(per_core.len(), 4);
    assert_eq!(peak_idx, 1);
    assert!((peak_pct - 100.0).abs() < 0.05);
    assert!((total - 40.0).abs() < 0.05, "total={total}");
    assert!((kernel - 8.75).abs() < 0.05, "kernel={kernel}");
    assert!((user - 31.25).abs() < 0.05, "user={user}");
    assert_eq!(per_core[1].topology, CoreTopologyKind::Performance);
    assert_eq!(per_core[2].topology, CoreTopologyKind::Efficiency);

    // Process consuming 1 full core on 4-core CPU = 25%
    let proc_pct = compute_process_cpu_percent(10_000_000, 10_000_000, 4);
    assert!((proc_pct - 25.0).abs() < 0.01);

    // Windows synthetic PID 0 ("System Idle Process") tracks free CPU cycles, not workload.
    assert!(shell_sysmon::is_synthetic_idle_process(0, "System Idle Process"));
    assert!(shell_sysmon::is_synthetic_idle_process(0, ""));
    assert!(shell_sysmon::is_synthetic_idle_process(99, "Idle"));
    assert!(!shell_sysmon::is_synthetic_idle_process(4, "System"));
    assert!(!shell_sysmon::is_synthetic_idle_process(1234, "NanoDock.exe"));
}

#[test]
fn process_tree_handles_hierarchy_orphans_pid_reuse_and_cycles() {
    let rows = vec![
        // Normal tree: 10 -> 20 -> 30
        mock_row(10, 0, "root.exe", 1.0, 100),
        mock_row(20, 10, "child.exe", 2.0, 200),
        mock_row(30, 20, "grandchild.exe", 3.0, 300),
        // Orphan whose parent 999 does not exist
        mock_row(40, 999, "orphan.exe", 0.5, 400),
        // PID reuse: parent 50 was created AFTER child 51 -> must NOT nest under 50
        mock_row(50, 0, "reused_parent.exe", 0.1, 900),
        mock_row(51, 50, "older_child.exe", 0.2, 500),
        // Artificial 2-node cycle: 60 <-> 61 (timestamps 0 so cycle detector breaks it)
        mock_row(60, 61, "cyc_a.exe", 0.0, 0),
        mock_row(61, 60, "cyc_b.exe", 0.0, 0),
    ];

    let tree = build_process_tree(&rows);
    assert_eq!(tree.len(), rows.len(), "every row must appear exactly once");

    let n10 = tree.iter().find(|n| n.pid == 10).expect("pid 10");
    assert_eq!(n10.depth, 0);
    assert_eq!(n10.descendant_pids, vec![20, 30]);

    let n20 = tree.iter().find(|n| n.pid == 20).expect("pid 20");
    assert_eq!(n20.depth, 1);
    assert_eq!(n20.descendant_pids, vec![30]);

    let n30 = tree.iter().find(|n| n.pid == 30).expect("pid 30");
    assert_eq!(n30.depth, 2);

    let n40 = tree.iter().find(|n| n.pid == 40).expect("pid 40 orphan");
    assert_eq!(n40.depth, 0);

    let n51 = tree.iter().find(|n| n.pid == 51).expect("pid 51 pid-reuse");
    assert_eq!(n51.depth, 0);

    let n60 = tree.iter().find(|n| n.pid == 60).expect("pid 60 cycle");
    let n61 = tree.iter().find(|n| n.pid == 61).expect("pid 61 cycle");
    assert_eq!(n60.depth, 0);
    assert_eq!(n61.depth, 1);
}

#[test]
fn governor_dry_run_hysteresis_foreground_exemption_whitelist_and_restore() {
    assert!(is_never_throttle_process("audiodg.exe"));
    assert!(is_never_throttle_process(r"C:\Windows\explorer.exe"));
    assert!(is_never_throttle_process("shell-app.exe"));
    assert!(is_never_throttle_process("vgc.exe"));
    assert!(!is_never_throttle_process("heavy_worker.exe"));

    let mut gov = ResourceGovernor::new();
    let mut cfg = GovernorConfig {
        enabled: true,
        dry_run: true,
        cpu_threshold_percent: 80.0,
        hysteresis_release_percent: 50.0,
        sustained_ticks: 2,
        protect_foreground: true,
        use_eco_qos: true,
        e_core_mask: Some(0xF0),
        rules: vec![GovernorRule {
            process_name: "exempt_app.exe".into(),
            action: GovernorRuleAction::Exempt,
            affinity_mask: None,
            enabled: true,
        }],
    };

    let make_snap = |ts: u64, heavy_cpu: f32| SystemSnapshot {
        timestamp_ms: ts,
        processes: vec![
            mock_row(100, 0, "audiodg.exe", 95.0, 1),
            mock_row(200, 0, "exempt_app.exe", 95.0, 2),
            mock_row(300, 0, "heavy_worker.exe", heavy_cpu, 3),
        ],
        ..SystemSnapshot::default()
    };

    // Tick 1: below sustained_ticks (2) -> no action yet
    assert!(gov.evaluate(&make_snap(1000, 90.0), None, &cfg).is_empty());

    // Tick 2 (Dry-Run): emits DryRunWouldAct ONLY for pid 300 (whitelisted & exempt skipped)
    let d2 = gov.evaluate(&make_snap(2000, 90.0), None, &cfg);
    assert_eq!(d2.len(), 1);
    assert_eq!(d2[0].pid, 300);
    assert_eq!(d2[0].kind, GovernorDecisionKind::DryRunWouldAct);
    assert!(d2[0].dry_run);
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 0);
    assert_eq!(gov.state_snapshot(&cfg).total_dry_run_hits, 1);

    // Cool down to reset dry-run shadow, then switch to live mode
    assert!(gov.evaluate(&make_snap(3000, 10.0), None, &cfg).is_empty());
    cfg.dry_run = false;

    // Live Tick 1 -> debounce
    assert!(gov.evaluate(&make_snap(4000, 88.0), None, &cfg).is_empty());
    // Live Tick 2 -> ThrottleEcoQos
    let d_live = gov.evaluate(&make_snap(5000, 88.0), None, &cfg);
    assert_eq!(d_live.len(), 1);
    assert_eq!(d_live[0].kind, GovernorDecisionKind::ThrottleEcoQos);
    assert_eq!(d_live[0].applied_eco_qos, Some(true));
    assert_eq!(d_live[0].applied_affinity, Some(0xF0));
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 1);

    // Inside hysteresis band (65% between 50 and 80) -> stays throttled, no flap
    assert!(gov.evaluate(&make_snap(6000, 65.0), None, &cfg).is_empty());
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 1);

    // Switch pid 300 to foreground -> immediately Restore!
    let d_fg = gov.evaluate(&make_snap(7000, 85.0), Some(300), &cfg);
    assert_eq!(d_fg.len(), 1);
    assert_eq!(d_fg[0].kind, GovernorDecisionKind::Restore);
    assert_eq!(gov.state_snapshot(&cfg).active_managed_count, 0);

    // Re-throttle in background, then disable Governor -> Restore!
    assert!(gov.evaluate(&make_snap(8000, 90.0), None, &cfg).is_empty());
    let d_re = gov.evaluate(&make_snap(9000, 90.0), None, &cfg);
    assert_eq!(d_re.len(), 1);
    cfg.enabled = false;
    let d_off = gov.evaluate(&make_snap(10_000, 90.0), None, &cfg);
    assert_eq!(d_off.len(), 1);
    assert_eq!(d_off[0].kind, GovernorDecisionKind::Restore);
}

#[test]
fn governor_audit_log_evicts_at_500_entries_and_exports_json_and_text() {
    let mut gov = ResourceGovernor::new();
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: true,
        cpu_threshold_percent: 50.0,
        hysteresis_release_percent: 30.0,
        sustained_ticks: 1,
        ..GovernorConfig::default()
    };

    for i in 1..=540u32 {
        let snap = SystemSnapshot {
            timestamp_ms: u64::from(i) * 1000,
            processes: vec![mock_row(1000 + i, 0, "worker.exe", 90.0, u64::from(i))],
            ..SystemSnapshot::default()
        };
        let _ = gov.evaluate(&snap, None, &cfg);
    }

    assert_eq!(gov.audit_entries().len(), MAX_GOVERNOR_AUDIT_ENTRIES);
    assert_eq!(gov.audit_entries().front().map(|e| e.seq), Some(41));
    assert_eq!(gov.audit_entries().back().map(|e| e.seq), Some(540));

    let json = gov.export_audit_json();
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid audit json");
    assert_eq!(parsed.as_array().map(Vec::len), Some(500));

    let text = gov.export_audit_text();
    assert_eq!(text.lines().count(), 500);
    assert!(text.contains("DRY-RUN"));
}

#[test]
fn telemetry_history_ring_buffer_caps_at_60_points() {
    let mut history = TelemetryHistory::default();
    for i in 0..85 {
        history.push_sample(HistoryPoint {
            cpu_total: i as f32,
            cpu_kernel: 1.0,
            cpu_peak_core: 2.0,
            memory_percent: 50.0,
            gpu_percent: 10.0,
            disk_throughput_mbps: 5.0,
            net_rx_kbps: 100.0,
            net_tx_kbps: 50.0,
        });
    }
    assert_eq!(history.cpu_total.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.cpu_total.front().copied(), Some(25.0));
    assert_eq!(history.cpu_total.back().copied(), Some(84.0));
}

#[test]
fn control_operations_refuse_self_and_system_pids() {
    let self_pid = std::process::id();
    assert!(set_process_priority(self_pid, ProcessPriority::BelowNormal).is_err());
    assert!(set_process_eco_qos(self_pid, true).is_err());
    assert!(suspend_process(self_pid).is_err());
    assert!(terminate_process_safe(self_pid, None).is_err());
    assert!(set_process_priority(4, ProcessPriority::Normal).is_err());
    assert!(set_process_priority(0, ProcessPriority::Normal).is_err());
}

#[test]
fn live_sampler_and_deep_inspector_smoke_test() {
    let mut sampler = SysmonSampler::new();
    let snap_l0 = sampler.sample_l0();
    assert_eq!(snap_l0.tier, SamplingTier::L0Global);
    assert!(snap_l0.cpu.topology.logical_cores >= 1);
    assert!(snap_l0.memory.total_bytes > 0);
    assert!(snap_l0.processes.is_empty());

    let opts = SampleOptions {
        include_processes: true,
        include_static_meta: true,
        include_ports: true,
        include_gpu_disk: true,
        include_nvme_health: true,
        include_cmdline: false,
        ..SampleOptions::default()
    };
    let _first = sampler.sample_l1(opts);
    std::thread::sleep(Duration::from_millis(80));
    let snap = sampler.sample_l1(opts);

    assert_eq!(snap.tier, SamplingTier::L1Processes);
    assert!(snap.processes.len() > 5, "expected live OS processes");
    assert_eq!(
        snap.cpu.per_core.len(),
        snap.cpu.topology.logical_cores as usize
    );
    assert!(snap.cpu.total_percent.is_finite());
    assert!(snap.memory.used_bytes <= snap.memory.total_bytes);
    assert!(snap.history.cpu_total.len() >= 3);

    let self_pid = std::process::id();
    let self_row = snap
        .processes
        .iter()
        .find(|p| p.pid == self_pid)
        .expect("current test process present in L1 snapshot");
    assert!(self_row.working_set_bytes > 0);
    assert!(self_row.exe_path.is_some());

    let tree = build_process_tree(&snap.processes);
    assert_eq!(tree.len(), snap.processes.len());

    let inspector = inspect_process(self_pid, self_row.creation_time_100ns, 800);
    assert_eq!(inspector.pid, self_pid);
    assert!(matches!(inspector.threads, InspectorField::Ok(ref t) if !t.is_empty()));
    assert!(matches!(inspector.modules, InspectorField::Ok(ref m) if !m.is_empty()));
    assert!(matches!(inspector.memory_regions, InspectorField::Ok(ref r) if !r.is_empty()));
}

#[test]
fn repeated_sampling_and_inspection_has_no_handle_leak_and_fast_500_proc_budget() {
    use std::time::Instant;

    let mut sampler = SysmonSampler::new();
    let opts = SampleOptions {
        include_processes: true,
        include_static_meta: true,
        include_ports: false,
        include_gpu_disk: true,
        include_nvme_health: false,
        include_cmdline: false,
        ..SampleOptions::default()
    };
    // Warm up once so caches and reusable buffers reach steady state.
    let warm = sampler.sample_l1(opts);
    let self_pid = std::process::id();
    let self_ct = warm
        .processes
        .iter()
        .find(|p| p.pid == self_pid)
        .map(|p| p.creation_time_100ns)
        .unwrap_or(0);
    let _ = inspect_process(self_pid, self_ct, 800);

    let handles_before = shell_win32::get_process_handle_count();
    let start = Instant::now();
    for _ in 0..30 {
        let _ = sampler.sample_l1(opts);
    }
    let sample_elapsed = start.elapsed();
    for _ in 0..8 {
        let _ = inspect_process(self_pid, self_ct, 800);
    }
    let handles_after = shell_win32::get_process_handle_count();
    let delta = handles_after.saturating_sub(handles_before);
    assert!(
        delta < 48,
        "handle count grew excessively across 30 L1 ticks + 8 inspections: before={handles_before}, after={handles_after}"
    );
    // Steady-state L1 sample should stay lightweight (well below 100ms per sample even under load).
    assert!(
        sample_elapsed.as_millis() < 3_000,
        "30 L1 samples took {} ms",
        sample_elapsed.as_millis()
    );

    // Verify 500-process tree + Governor evaluation runs in a few milliseconds.
    let rows_500: Vec<ProcessRow> = (1..=500u32)
        .map(|i| mock_row(1000 + i, if i > 1 { 1000 + (i / 3).max(1) } else { 0 }, "worker.exe", (i % 100) as f32, u64::from(i)))
        .collect();
    let t_algo = Instant::now();
    let tree = build_process_tree(&rows_500);
    assert_eq!(tree.len(), 500);
    let mut gov = ResourceGovernor::new();
    let cfg = GovernorConfig {
        enabled: true,
        dry_run: true,
        sustained_ticks: 1,
        ..GovernorConfig::default()
    };
    let snap = SystemSnapshot {
        timestamp_ms: 1_000,
        processes: rows_500,
        ..SystemSnapshot::default()
    };
    let _ = gov.evaluate(&snap, Some(1001), &cfg);
    assert!(
        t_algo.elapsed().as_millis() < 200,
        "500-process tree + governor evaluation took {} ms",
        t_algo.elapsed().as_millis()
    );
}

#[test]
fn derive_app_group_name_groups_common_multi_process_apps_and_formats_fallbacks() {
    assert_eq!(derive_app_group_name("chrome.exe", None), "Google Chrome");
    assert_eq!(
        derive_app_group_name("msedge.exe", None),
        "Microsoft Edge"
    );
    assert_eq!(
        derive_app_group_name("Code.exe", None),
        "Visual Studio Code"
    );
    assert_eq!(
        derive_app_group_name("rust-analyzer.exe", None),
        "Visual Studio Code"
    );
    assert_eq!(
        derive_app_group_name(
            "rg.exe",
            Some(r"C:\Users\dev\AppData\Local\Programs\Microsoft VS Code\resources\app\rg.exe")
        ),
        "Visual Studio Code"
    );
    assert_eq!(derive_app_group_name("firefox.exe", None), "Firefox");
    assert_eq!(derive_app_group_name("shell-app.exe", None), "NanoDock");
    assert_eq!(
        derive_app_group_name("my_custom-tool.exe", None),
        "My Custom Tool"
    );
    assert_eq!(derive_app_group_name("中文字", None), "中文字");
    assert_eq!(derive_app_group_name("应用.exe", None), "应用");
}

#[test]
fn startup_apps_enumeration_and_invalid_toggle_smoke_test() {
    let entries = query_startup_apps();
    for entry in &entries {
        assert!(!entry.id.is_empty());
        assert!(!entry.name.is_empty());
        assert!(!entry.command.is_empty());
    }
    assert!(set_startup_app_enabled("unknown:foo", true).is_err());
    assert!(set_startup_app_enabled("hkcu:", true).is_err());
}

#[test]
fn windows_services_enumeration_and_validation_smoke_test() {
    let services = query_system_services();
    assert!(
        services.len() > 10,
        "expected live Windows services from SCM, got {}",
        services.len()
    );
    assert!(
        services
            .iter()
            .any(|s| s.status == WindowsServiceStatus::Running),
        "expected at least one running Windows service"
    );
    for svc in &services {
        assert!(!svc.name.is_empty());
        assert!(!svc.start_type.is_empty());
    }
    assert!(start_windows_service("").is_err());
    assert!(stop_windows_service("   ").is_err());
}

#[test]
fn v2_hardware_telemetry_and_on_demand_tab_toggles_work_end_to_end() {
    let mem = query_memory_metrics();
    assert!(mem.total_bytes > 0);
    assert!(mem.paged_pool_bytes > 0);
    assert!(mem.non_paged_pool_bytes > 0);

    let mut sampler = SysmonSampler::new();
    let default_opts = SampleOptions::default();
    assert!(!default_opts.include_startup);
    assert!(!default_opts.include_services);
    assert!(!default_opts.include_cpu_temp);

    let snap_default = sampler.sample_l1(default_opts);
    assert!(snap_default.startup_apps.is_empty());
    assert!(snap_default.services.is_empty());
    assert_eq!(snap_default.cpu.temperature_celsius, None);
    assert!(snap_default.cpu.base_frequency_ghz.is_some_and(|f| f > 0.5));
    assert!(snap_default.cpu.frequency_ghz.is_some_and(|f| f > 0.1));
    assert!(
        snap_default
            .processes
            .iter()
            .all(|p| !p.app_group_name.is_empty())
    );

    std::thread::sleep(Duration::from_millis(80));
    let full_opts = SampleOptions {
        include_startup: true,
        include_services: true,
        include_cpu_temp: true,
        ..SampleOptions::default()
    };
    let snap_full = sampler.sample_l1(full_opts);
    assert!(snap_full.services.len() > 10);
    assert!(snap_full.cpu.context_switches_per_sec.is_some());
    if let Some(temp) = snap_full.cpu.temperature_celsius {
        assert!((15.0..=115.0).contains(&temp), "unexpected temp: {temp}");
    }
}
