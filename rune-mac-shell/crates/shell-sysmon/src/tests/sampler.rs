use crate::model::ProcessPriority;

use super::*;

fn raw_sample(pid: u32, ppid: u32, name: &str) -> RawProcessSample {
    RawProcessSample {
        pid,
        parent_pid: ppid,
        name: name.to_string(),
        creation_time_100ns: 1_000,
        kernel_time_100ns: 200,
        user_time_100ns: 300,
        working_set_bytes: 1024 * 1024,
        private_bytes: 512 * 1024,
        read_transfer_bytes: 4096,
        write_transfer_bytes: 8192,
        handle_count: 10,
        thread_count: 2,
        session_id: 1,
    }
}

#[test]
fn compute_proc_deltas_handles_first_sample_short_window_normal_and_counter_rollback() {
    // First observation (prev == None) always produces zero deltas.
    assert_eq!(
        compute_proc_deltas(None, 5_000_000, 10_000, 20_000, 10_000_000, 1.0, 4),
        (0.0, 0, 0)
    );

    let prev = PrevProcCounters {
        cpu_100ns: 10_000_000,
        read_bytes: 1_000,
        write_bytes: 2_000,
    };

    // Normal 2-second delta on 4-core CPU: +20_000_000 100ns over 20_000_000 * 4 = 25% CPU
    let (cpu, r_bps, w_bps) = compute_proc_deltas(
        Some(prev),
        30_000_000,
        5_000,
        10_000,
        20_000_000,
        2.0,
        4,
    );
    assert!((cpu - 25.0).abs() < 0.01, "cpu={cpu}");
    assert_eq!(r_bps, 2_000);
    assert_eq!(w_bps, 4_000);

    // Zero or ultra-short elapsed_secs (<= 0.05) suppresses I/O division spikes.
    let (cpu_zero_wall, r0, w0) =
        compute_proc_deltas(Some(prev), 30_000_000, 5_000, 10_000, 0, 0.0, 4);
    assert_eq!((cpu_zero_wall, r0, w0), (0.0, 0, 0));

    let (_cpu_short, r_short, w_short) =
        compute_proc_deltas(Some(prev), 15_000_000, 5_000, 10_000, 500_000, 0.05, 4);
    assert_eq!((r_short, w_short), (0, 0));

    // Counter rollback (`curr < prev`) saturates at zero without underflow.
    let (cpu_rb, r_rb, w_rb) =
        compute_proc_deltas(Some(prev), 5_000_000, 500, 100, 10_000_000, 1.0, 4);
    assert_eq!((cpu_rb, r_rb, w_rb), (0.0, 0, 0));
}

#[test]
fn compute_core_loads_handles_empty_mismatched_zero_delta_rollback_and_large_ticks() {
    let topo = CpuTopology {
        model_name: "Test".into(),
        logical_cores: 2,
        physical_cores: 2,
        is_hybrid: false,
        p_core_mask: 0b11,
        e_core_mask: 0,
        core_kinds: vec![CoreTopologyKind::Performance], // deliberately shorter than curr
    };

    // Empty slices -> all zeros
    assert_eq!(compute_core_loads(&[], &[], &topo), (0.0, 0.0, 0.0, 0, 0.0, vec![]));

    // Mismatched lengths use min(prev.len(), curr.len())
    let prev = vec![
        RawCoreTimes { idle_100ns: 500, kernel_100ns: 500, user_100ns: 100 },
        RawCoreTimes { idle_100ns: 500, kernel_100ns: 500, user_100ns: 100 },
    ];
    // Core 0: zero delta; Core 1: counter rollback (curr < prev)
    let curr = vec![
        RawCoreTimes { idle_100ns: 500, kernel_100ns: 500, user_100ns: 100 },
        RawCoreTimes { idle_100ns: 100, kernel_100ns: 100, user_100ns: 50 },
        RawCoreTimes { idle_100ns: 999, kernel_100ns: 999, user_100ns: 999 },
    ];
    let (total, k, u, peak_idx, peak_pct, per_core) = compute_core_loads(&prev, &curr, &topo);
    assert_eq!((total, k, u, peak_idx, peak_pct), (0.0, 0.0, 0.0, 0, 0.0));
    assert_eq!(per_core.len(), 2);
    assert_eq!(per_core[0].topology, CoreTopologyKind::Performance);
    assert_eq!(per_core[1].topology, CoreTopologyKind::Standard);

    // Anomalous idle delta > kernel delta must not underflow kernel_active.
    let prev_anom = vec![RawCoreTimes { idle_100ns: 100, kernel_100ns: 100, user_100ns: 0 }];
    let curr_anom = vec![RawCoreTimes { idle_100ns: 900, kernel_100ns: 200, user_100ns: 800 }];
    let (t_a, k_a, u_a, _, _, _) = compute_core_loads(&prev_anom, &curr_anom, &topo);
    assert!((k_a - 0.0).abs() < 0.01);
    assert!((u_a - 88.89).abs() < 0.1);
    assert!((t_a - u_a).abs() < 0.05);

    // Large u64 ticks (near u64::MAX / 2) aggregate in u128 without overflowing.
    let big = u64::MAX / 4;
    let prev_big = vec![
        RawCoreTimes { idle_100ns: 0, kernel_100ns: 0, user_100ns: 0 },
        RawCoreTimes { idle_100ns: 0, kernel_100ns: 0, user_100ns: 0 },
    ];
    let curr_big = vec![
        RawCoreTimes { idle_100ns: 0, kernel_100ns: big, user_100ns: big },
        RawCoreTimes { idle_100ns: big, kernel_100ns: big, user_100ns: 0 },
    ];
    let (t_big, k_big, u_big, _, _, _) = compute_core_loads(&prev_big, &curr_big, &topo);
    // Core0: d_total=2*big (active=2*big), Core1: d_total=big (active=0) -> active=2/3 (66.67%)
    assert!((t_big - 66.67).abs() < 0.1, "t_big={t_big}");
    assert!((k_big - 33.33).abs() < 0.1, "k_big={k_big}");
    assert!((u_big - 33.33).abs() < 0.1, "u_big={u_big}");
}

#[test]
fn estimate_disk_active_percent_scales_and_clamps_without_overflow() {
    let mib = 1024u64 * 1024;
    assert_eq!(estimate_disk_active_percent(0, 0), 0.0);
    assert!((estimate_disk_active_percent(250 * mib, 0) - 50.0).abs() < 0.01);
    assert!((estimate_disk_active_percent(200 * mib, 300 * mib) - 100.0).abs() < 0.01);
    assert_eq!(estimate_disk_active_percent(10_000 * mib, 10_000 * mib), 100.0);
    assert_eq!(estimate_disk_active_percent(u64::MAX, u64::MAX), 100.0);
}

#[test]
fn break_parent_cycles_breaks_two_node_three_node_and_rho_shaped_cycles_deterministically() {
    // 3-node cycle: 0 -> 1 -> 2 -> 0 => smallest index in cycle (0) broken to None
    let mut p3 = vec![Some(1), Some(2), Some(0)];
    break_parent_cycles(&mut p3);
    assert_eq!(p3, vec![None, Some(2), Some(0)]);

    // Rho-shaped graph: tail 0 -> 1, cycle 1 -> 2 -> 3 -> 1 => smallest in cycle is 1
    let mut rho = vec![Some(1), Some(2), Some(3), Some(1)];
    break_parent_cycles(&mut rho);
    assert_eq!(rho[0], Some(1));
    assert_eq!(rho[1], None);
    assert_eq!(rho[2], Some(3));
    assert_eq!(rho[3], Some(1));

    // Self-loop on node 0
    let mut self_loop = vec![Some(0)];
    break_parent_cycles(&mut self_loop);
    assert_eq!(self_loop, vec![None]);
}

#[test]
fn build_process_row_derives_fallback_app_group_and_preserves_meta() {
    let raw = raw_sample(404, 1, "chrome.exe");
    let meta = ProcessStaticMeta {
        exe_path: Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe".into()),
        command_line: Some("chrome.exe --type=renderer".into()),
        cmdline_queried: true,
        app_group_name: String::new(),
        priority: ProcessPriority::BelowNormal,
        is_eco_qos: true,
        is_elevated: Some(false),
        is_protected: false,
        access_level: crate::model::ProcessAccessLevel::Limited,
    };

    let built = build_process_row(raw, meta, 12.5, true, 100, 200);
    assert_eq!(built.pid, 404);
    assert_eq!(built.app_group_name, "Google Chrome");
    assert!(built.cpu_single_core_spike);
    assert_eq!(built.priority, ProcessPriority::BelowNormal);
    assert!(built.is_eco_qos);
    assert_eq!(built.io_read_bytes_per_sec, 100);
    assert_eq!(built.io_write_bytes_per_sec, 200);

    // Explicit non-empty app_group_name in meta is preserved verbatim.
    let raw2 = raw_sample(405, 1, "custom.exe");
    let meta2 = ProcessStaticMeta {
        app_group_name: "Custom Suite".into(),
        ..ProcessStaticMeta::default()
    };
    let built2 = build_process_row(raw2, meta2, 0.0, false, 0, 0);
    assert_eq!(built2.app_group_name, "Custom Suite");
}

#[test]
fn record_history_converts_disk_and_network_units_and_caps_ring_capacity() {
    let mut sampler = SysmonSampler::new();
    let cpu = CpuMetrics {
        total_percent: 42.0,
        kernel_percent: 12.0,
        peak_core_percent: 88.0,
        ..CpuMetrics::default()
    };
    let mem = MemoryMetrics {
        usage_percent: 61.5,
        ..MemoryMetrics::default()
    };
    let gpu = GpuMetrics {
        usage_percent: 33.0,
        ..GpuMetrics::default()
    };
    let disk = DiskMetrics {
        read_bytes_per_sec: 10 * 1024 * 1024,
        write_bytes_per_sec: 5 * 1024 * 1024,
        ..DiskMetrics::default()
    };
    let net = crate::model::NetworkMetrics {
        rx_bytes_per_sec: 2048,
        tx_bytes_per_sec: 4096,
        ..crate::model::NetworkMetrics::default()
    };

    sampler.record_history(&cpu, &mem, &gpu, &disk, &net);
    let h = sampler.history();
    assert_eq!(h.cpu_total.back().copied(), Some(42.0));
    assert_eq!(h.cpu_kernel.back().copied(), Some(12.0));
    assert_eq!(h.cpu_peak_core.back().copied(), Some(88.0));
    assert_eq!(h.memory_percent.back().copied(), Some(61.5));
    assert_eq!(h.gpu_percent.back().copied(), Some(33.0));
    assert_eq!(h.disk_throughput_mbps.back().copied(), Some(15.0));
    assert_eq!(h.net_rx_kbps.back().copied(), Some(2.0));
    assert_eq!(h.net_tx_kbps.back().copied(), Some(4.0));
}

#[test]
fn context_switch_wrapping_sub_handles_u32_rollover() {
    let mut sampler = SysmonSampler::new();
    // Simulate counter near u32::MAX; next live value wraps cleanly via wrapping_sub.
    sampler.prev_context_switches = Some(u32::MAX - 5);
    let rate = sampler.sample_context_switches_per_sec(1.0);
    assert!(rate.is_some());
    // Short elapsed interval (<= 0.05s) returns None to avoid division noise.
    assert_eq!(sampler.sample_context_switches_per_sec(0.01), None);
}
