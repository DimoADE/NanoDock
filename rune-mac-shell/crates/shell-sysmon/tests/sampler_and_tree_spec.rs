use std::collections::HashSet;

use shell_sysmon::{
    CoreTopologyKind, CpuTopology, HistoryPoint, ProcessPriority, ProcessRow, RawCoreTimes,
    SampleOptions, SamplingTier, SysmonSampler, TELEMETRY_HISTORY_CAPACITY, TelemetryHistory,
    build_process_tree, compute_core_loads, compute_process_cpu_percent, is_synthetic_idle_process,
};

fn row(pid: u32, ppid: u32, name: &str, created: u64) -> ProcessRow {
    ProcessRow {
        pid,
        parent_pid: ppid,
        name: name.to_string(),
        creation_time_100ns: created,
        priority: ProcessPriority::Normal,
        ..ProcessRow::default()
    }
}

fn assert_tree_invariants(rows: &[ProcessRow], tree: &[shell_sysmon::ProcessTreeNode]) {
    assert_eq!(tree.len(), rows.len(), "tree node count must match input rows");
    let seen_indices: HashSet<usize> = tree.iter().map(|n| n.row_index).collect();
    assert_eq!(seen_indices.len(), rows.len(), "each row_index must appear once");
    for node in tree {
        assert_eq!(node.pid, rows[node.row_index].pid);
        assert_eq!(node.parent_pid, rows[node.row_index].parent_pid);
        // Descendants must never contain self (cycle-free guarantee).
        assert!(
            !node.descendant_pids.contains(&node.pid) || rows.iter().filter(|r| r.pid == node.pid).count() > 1,
            "node pid {} listed itself as descendant",
            node.pid
        );
    }
}

#[test]
fn compute_process_cpu_percent_table_covers_zero_guards_and_clamping() {
    let cases = [
        // Zero wall time or zero cores -> 0.0 (no division by zero / NaN)
        (10_000_000, 0, 4, 0.0),
        (10_000_000, 10_000_000, 0, 0.0),
        (0, 10_000_000, 8, 0.0),
        // Exact fractions across logical core counts
        (10_000_000, 10_000_000, 1, 100.0),
        (10_000_000, 10_000_000, 8, 12.5),
        (40_000_000, 10_000_000, 8, 50.0),
        (1_000_000, 10_000_000, 16, 0.625),
        // Over-100% spike (e.g. timer drift) clamped cleanly to 100.0
        (999_000_000, 10_000_000, 4, 100.0),
    ];
    for (proc_t, wall_t, cores, expected) in cases {
        let got = compute_process_cpu_percent(proc_t, wall_t, cores);
        assert!(got.is_finite(), "non-finite result for ({proc_t}, {wall_t}, {cores})");
        assert!(
            (got - expected).abs() < 0.01,
            "({proc_t}, {wall_t}, {cores}) => got {got}, expected {expected}"
        );
    }
}

#[test]
fn compute_core_loads_table_covers_idle_full_kernel_user_and_hybrid_cores() {
    let topo = CpuTopology {
        model_name: "Hybrid 2P+2E".into(),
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

    // Case 1: All cores 100% idle
    let prev = vec![RawCoreTimes { idle_100ns: 100, kernel_100ns: 100, user_100ns: 0 }; 4];
    let curr_idle = vec![RawCoreTimes { idle_100ns: 1100, kernel_100ns: 1100, user_100ns: 0 }; 4];
    let (tot, k, u, peak_i, peak_p, cores) = compute_core_loads(&prev, &curr_idle, &topo);
    assert_eq!((tot, k, u, peak_i, peak_p), (0.0, 0.0, 0.0, 0, 0.0));
    assert_eq!(cores.len(), 4);

    // Case 2: All cores 100% kernel-only busy
    let curr_kern = vec![RawCoreTimes { idle_100ns: 100, kernel_100ns: 1100, user_100ns: 0 }; 4];
    let (tot, k, u, _, peak_p, _) = compute_core_loads(&prev, &curr_kern, &topo);
    assert!((tot - 100.0).abs() < 0.01);
    assert!((k - 100.0).abs() < 0.01);
    assert!((u - 0.0).abs() < 0.01);
    assert!((peak_p - 100.0).abs() < 0.01);

    // Case 3: Only E-core #3 is 100% user busy, others idle -> total=25%, user=25%, peak=core 3
    let mut curr_e3 = curr_idle.clone();
    curr_e3[3] = RawCoreTimes { idle_100ns: 100, kernel_100ns: 100, user_100ns: 1000 };
    let (tot, k, u, peak_i, peak_p, cores) = compute_core_loads(&prev, &curr_e3, &topo);
    assert!((tot - 25.0).abs() < 0.05);
    assert!((k - 0.0).abs() < 0.01);
    assert!((u - 25.0).abs() < 0.05);
    assert_eq!(peak_i, 3);
    assert!((peak_p - 100.0).abs() < 0.05);
    assert_eq!(cores[3].topology, CoreTopologyKind::Efficiency);
}

#[test]
fn is_synthetic_idle_process_table() {
    for (pid, name, expected) in [
        (0, "System Idle Process", true),
        (0, "anything.exe", true),
        (123, "system idle process", true),
        (456, "IDLE", true),
        (4, "System", false),
        (500, "idle_worker.exe", false),
        (1000, "", false),
    ] {
        assert_eq!(is_synthetic_idle_process(pid, name), expected, "({pid}, {name:?})");
    }
}

#[test]
fn process_tree_handles_empty_deep_chains_fanout_cycles_duplicates_and_pid_reuse() {
    // 1. Empty input
    assert!(build_process_tree(&[]).is_empty());

    // 2. Deep 20-level chain (1 -> 2 -> ... -> 20)
    let deep_rows: Vec<ProcessRow> = (1..=20u32)
        .map(|i| row(i, if i == 1 { 0 } else { i - 1 }, "chain.exe", u64::from(i) * 10))
        .collect();
    let deep_tree = build_process_tree(&deep_rows);
    assert_tree_invariants(&deep_rows, &deep_tree);
    assert_eq!(deep_tree[0].depth, 0);
    assert_eq!(deep_tree[0].descendant_pids.len(), 19);
    assert_eq!(deep_tree.last().unwrap().depth, 19);
    assert!(deep_tree.last().unwrap().descendant_pids.is_empty());

    // 3. Wide fan-out: 1 root + 40 direct children
    let mut fanout = vec![row(100, 0, "supervisor.exe", 10)];
    for i in 1..=40u32 {
        fanout.push(row(100 + i, 100, "worker.exe", 20 + u64::from(i)));
    }
    let fanout_tree = build_process_tree(&fanout);
    assert_tree_invariants(&fanout, &fanout_tree);
    assert_eq!(fanout_tree[0].child_indices.len(), 40);
    assert_eq!(fanout_tree[0].descendant_pids.len(), 40);

    // 4. Complex mixed anomalies: self-parent, 3-cycle, rho-cycle, duplicate PID, PID reuse
    let tricky = vec![
        row(10, 10, "self_parent.exe", 100),        // self-loop ignored -> root
        row(20, 22, "tri_a.exe", 0),                // 3-node cycle: 20 -> 22 -> 21 -> 20
        row(21, 20, "tri_b.exe", 0),
        row(22, 21, "tri_c.exe", 0),
        row(30, 20, "tail_into_cycle.exe", 0),      // attached to cycle member 20
        row(40, 0, "newer_reused_parent.exe", 999), // created AFTER child 41
        row(41, 40, "older_child.exe", 100),        // must detach as root
        row(50, 0, "same_ts_parent.exe", 500),      // equal timestamp is allowed
        row(51, 50, "same_ts_child.exe", 500),
        row(60, 0, "dup_first.exe", 100),
        row(60, 0, "dup_second.exe", 200),
    ];
    let tricky_tree = build_process_tree(&tricky);
    assert_tree_invariants(&tricky, &tricky_tree);

    assert_eq!(tricky_tree.iter().find(|n| n.pid == 10).unwrap().depth, 0);
    assert_eq!(tricky_tree.iter().find(|n| n.pid == 41).unwrap().depth, 0);
    assert_eq!(tricky_tree.iter().find(|n| n.pid == 51).unwrap().depth, 1);
    // Tail node 30 remains attached below node 20
    let n20 = tricky_tree.iter().find(|n| n.pid == 20).unwrap();
    assert!(n20.descendant_pids.contains(&30));
}

#[test]
fn telemetry_history_evicts_fifo_across_all_channels_and_cleans_non_finite() {
    let mut history = TelemetryHistory::default();
    for i in 0..(TELEMETRY_HISTORY_CAPACITY + 25) {
        let v = i as f32;
        history.push_sample(HistoryPoint {
            cpu_total: v,
            cpu_kernel: if i == 70 { f32::NAN } else { v * 0.5 },
            cpu_peak_core: if i == 71 { f32::INFINITY } else { v },
            memory_percent: 50.0,
            gpu_percent: v * 0.25,
            disk_throughput_mbps: v * 2.0,
            net_rx_kbps: if i == 72 { f32::NEG_INFINITY } else { v * 10.0 },
            net_tx_kbps: v * 5.0,
        });
    }

    assert_eq!(history.cpu_total.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.cpu_kernel.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.cpu_peak_core.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.memory_percent.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.gpu_percent.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.disk_throughput_mbps.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.net_rx_kbps.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(history.net_tx_kbps.len(), TELEMETRY_HISTORY_CAPACITY);

    assert_eq!(history.cpu_total.front().copied(), Some(25.0));
    assert_eq!(history.cpu_total.back().copied(), Some(84.0));
    assert!(history.cpu_kernel.iter().all(|v| v.is_finite()));
    assert!(history.cpu_peak_core.iter().all(|v| v.is_finite()));
    assert!(history.net_rx_kbps.iter().all(|v| v.is_finite()));
    // Index 70 - 25 = 45 in retained window was NaN -> sanitized to 0.0
    assert_eq!(history.cpu_kernel[45], 0.0);
    assert_eq!(history.cpu_peak_core[46], 0.0);
    assert_eq!(history.net_rx_kbps[47], 0.0);
}

#[test]
fn sampler_tier_switches_option_toggles_and_reset_baselines_without_sleep() {
    let mut sampler = SysmonSampler::new();
    assert!(sampler.topology().logical_cores >= 1);

    // L0 global pass: no processes, no services, no startup apps, pushes 1 history point
    let l0 = sampler.sample_l0();
    assert_eq!(l0.tier, SamplingTier::L0Global);
    assert!(l0.processes.is_empty());
    assert!(l0.startup_apps.is_empty());
    assert!(l0.services.is_empty());
    assert_eq!(sampler.history().cpu_total.len(), 1);

    // L1 pass with network disabled and gpu/disk disabled (Governor lightweight path)
    let gov_opts = SampleOptions {
        include_processes: true,
        include_static_meta: false,
        include_ports: false,
        include_gpu_disk: false,
        include_nvme_health: false,
        include_cmdline: false,
        include_startup: false,
        include_services: false,
        include_cpu_temp: false,
    };
    let l1_gov = sampler.sample_l1_with_network(gov_opts, false);
    assert_eq!(l1_gov.tier, SamplingTier::L1Processes);
    assert!(!l1_gov.processes.is_empty());
    assert!(!l1_gov.gpu.available);
    assert!(l1_gov.network.adapters.is_empty());
    assert!(l1_gov.network.ports.is_empty());
    assert!(
        l1_gov
            .processes
            .iter()
            .all(|p| !is_synthetic_idle_process(p.pid, &p.name)),
        "synthetic idle process PID 0 must be excluded from snapshot rows"
    );

    // Reset baselines after simulated sleep/dormant gap -> next L1 pass stays finite and safe
    sampler.reset_baselines();
    let l1_after_reset = sampler.sample_l1_with_network(
        SampleOptions {
            include_processes: false,
            include_gpu_disk: false,
            ..SampleOptions::default()
        },
        false,
    );
    assert!(l1_after_reset.processes.is_empty());
    assert!(l1_after_reset.cpu.total_percent.is_finite());
    assert!(l1_after_reset.cpu.total_percent >= 0.0 && l1_after_reset.cpu.total_percent <= 100.0);
    assert_eq!(sampler.history().cpu_total.len(), 3);
}
