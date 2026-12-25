use super::*;

#[test]
fn build_topology_classifies_hybrid_homogeneous_and_high_core_count_cpus() {
    let hybrid = build_topology_from_efficiency_classes(
        "Test Hybrid CPU".into(),
        8,
        6,
        &[1, 1, 1, 1, 0, 0, 0, 0],
    );
    assert!(hybrid.is_hybrid);
    assert_eq!(hybrid.p_core_mask, 0b0000_1111);
    assert_eq!(hybrid.e_core_mask, 0b1111_0000);
    assert_eq!(hybrid.core_kinds.len(), 8);
    assert_eq!(hybrid.core_kinds[0], CoreTopologyKind::Performance);
    assert_eq!(hybrid.core_kinds[3], CoreTopologyKind::Performance);
    assert_eq!(hybrid.core_kinds[4], CoreTopologyKind::Efficiency);
    assert_eq!(hybrid.core_kinds[7], CoreTopologyKind::Efficiency);

    let homo = build_topology_from_efficiency_classes(
        "Homogeneous 4C".into(),
        4,
        4,
        &[0, 0, 0, 0],
    );
    assert!(!homo.is_hybrid);
    assert_eq!(homo.p_core_mask, 0b1111);
    assert_eq!(homo.e_core_mask, 0);
    assert!(homo.core_kinds.iter().all(|&k| k == CoreTopologyKind::Standard));

    // >64 logical cores must not panic on bit-shift overflow and must preserve all core_kinds.
    let mut eff_72 = vec![1u8; 64];
    eff_72.extend(std::iter::repeat_n(0u8, 8));
    let many = build_topology_from_efficiency_classes("ManyCore 72T".into(), 72, 36, &eff_72);
    assert!(many.is_hybrid);
    assert_eq!(many.p_core_mask, u64::MAX);
    assert_eq!(many.e_core_mask, 0);
    assert_eq!(many.core_kinds.len(), 72);
    assert_eq!(many.core_kinds[71], CoreTopologyKind::Efficiency);

    // Empty efficiency slice falls back cleanly to Standard.
    let empty_eff = build_topology_from_efficiency_classes("Fallback 2C".into(), 2, 2, &[]);
    assert!(!empty_eff.is_hybrid);
    assert_eq!(empty_eff.p_core_mask, 0b11);
    assert_eq!(empty_eff.core_kinds, vec![CoreTopologyKind::Standard; 2]);
}

#[test]
fn kelvin_to_valid_celsius_enforces_15_to_115_range_and_rejects_anomalies() {
    let valid = [
        (288.15, 15.0),
        (318.15, 45.0),
        (388.15, 115.0),
        (2881.5, 15.0),
        (3231.5, 50.0),
        (3881.5, 115.0),
    ];
    for (raw, expected) in valid {
        let c = kelvin_to_valid_celsius(raw).unwrap_or_else(|| panic!("expected Some for {raw}"));
        assert!((c - expected).abs() < 0.05, "raw={raw} got={c}");
    }

    for bad in [
        0.0,
        -50.0,
        273.15,
        287.5,  // 14.35 C < 15.0
        388.5,  // 115.35 C > 115.0
        500.0,
        2875.0, // 14.35 C in 0.1K
        3885.0, // 115.35 C in 0.1K
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert_eq!(kelvin_to_valid_celsius(bad), None, "bad={bad:?}");
    }
}

#[test]
fn live_hardware_queries_satisfy_read_only_invariants() {
    let topo = query_cpu_topology();
    assert!(topo.logical_cores >= 1);
    assert!(topo.physical_cores >= 1);
    assert_eq!(topo.core_kinds.len(), topo.logical_cores as usize);

    let mut buf = Vec::new();
    let cores = query_per_core_times(&mut buf);
    assert_eq!(cores.len(), topo.logical_cores as usize);

    let mem = query_memory_metrics();
    assert!(mem.total_bytes > 0);
    assert!(mem.used_bytes <= mem.total_bytes);
    assert!(mem.available_bytes <= mem.total_bytes);
    assert!((0.0..=100.0).contains(&mem.usage_percent));
    assert!(mem.paged_pool_bytes > 0);
    assert!(mem.non_paged_pool_bytes > 0);

    assert!(query_uptime_secs() > 0);
    assert!(query_cpu_base_frequency_ghz().is_some_and(|f| f > 0.5 && f < 10.0));
    assert!(query_cpu_current_frequency_ghz(topo.logical_cores).is_some_and(|f| f > 0.1));
    assert!(query_system_context_switches().is_some());
}
