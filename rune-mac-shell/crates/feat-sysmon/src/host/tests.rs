use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use nano_config::{NanoMonitorPreferences, ProcessRuleAction, ProcessRuleEntry};
use nano_i18n::UiLocale;
use nano_shell_api::TelemetrySnapshot;
use shell_sysmon::{
    CoreLoadSample, CoreTopologyKind, CpuMetrics, CpuTopology, DiskHealthInfo, DiskMetrics,
    GovernorAuditEntry, GovernorDecisionKind, GovernorStateSnapshot, GpuMetrics, InspectorField,
    MemoryMetrics, MemoryPressureLevel, MemoryRegionInfo, NetworkAdapterSummary, NetworkMetrics,
    PortBinding, PortProtocol, ProcessAccessLevel, ProcessInspectorData, ProcessPriority,
    ProcessRow, SamplingTier, StartupAppEntry, StartupImpact, StartupSource, SystemServiceRow,
    SystemSnapshot, TelemetryHistory, ThreadInfo, WaitChainNode, WindowsServiceStatus,
};
use shell_win32::TaskMgrTakeoverStatus;

use crate::ui::{
    AffinityPreset, InspectorAccess, MonitorAccessLevel, MonitorInspectorTab,
    MonitorMemoryPressure, MonitorPriority, MonitorTab, TakeoverBadgeStatus,
};

use super::actions::resolve_affinity_mask;
use super::bridge::HeadlessSysmonBridge;
use super::mapper::{
    map_governor_view, map_inspector_data, map_ports, map_processes, map_startup_apps,
    map_system_metrics, map_system_services, parse_monitor_tab, rule_action_to_slug,
    slug_to_rule_action, tab_from_pref_index,
};
use super::service::MonitorService;
use super::takeover::compute_takeover_badge;
use super::telemetry::{TelemetryBus, telemetry_snapshot_from_system};
use super::window::{SysmonWindowBuildOptions, build_monitor_window};

#[test]
fn mapper_projects_system_metrics_processes_ports_and_governor() {
    let mut history = TelemetryHistory::default();
    history.cpu_total.push_back(42.5);
    history.cpu_kernel.push_back(9.0);
    history.memory_percent.push_back(61.0);
    history.gpu_percent.push_back(18.0);

    let snap = SystemSnapshot {
        timestamp_ms: 3_661_000,
        tier: SamplingTier::L1Processes,
        cpu: CpuMetrics {
            total_percent: 42.5,
            kernel_percent: 9.0,
            user_percent: 33.5,
            peak_core_index: 1,
            peak_core_percent: 84.0,
            per_core: vec![
                CoreLoadSample {
                    core_index: 0,
                    usage_percent: 30.0,
                    kernel_percent: 5.0,
                    topology: CoreTopologyKind::Performance,
                },
                CoreLoadSample {
                    core_index: 1,
                    usage_percent: 84.0,
                    kernel_percent: 12.0,
                    topology: CoreTopologyKind::Efficiency,
                },
            ],
            topology: CpuTopology {
                model_name: "Hybrid CPU".into(),
                logical_cores: 2,
                physical_cores: 2,
                is_hybrid: true,
                p_core_mask: 0b01,
                e_core_mask: 0b10,
                core_kinds: vec![CoreTopologyKind::Performance, CoreTopologyKind::Efficiency],
            },
            process_count: 120,
            thread_count: 1500,
            handle_count: 42_000,
            uptime_secs: 7200,
            ..CpuMetrics::default()
        },
        memory: MemoryMetrics {
            total_bytes: 16 * 1024 * 1024 * 1024,
            used_bytes: 10 * 1024 * 1024 * 1024,
            available_bytes: 6 * 1024 * 1024 * 1024,
            cached_bytes: 2 * 1024 * 1024 * 1024,
            commit_used_bytes: 12 * 1024 * 1024 * 1024,
            commit_limit_bytes: 20 * 1024 * 1024 * 1024,
            usage_percent: 62.5,
            pressure: MemoryPressureLevel::Warning,
            ..MemoryMetrics::default()
        },
        gpu: GpuMetrics {
            adapter_name: "Test GPU".into(),
            dedicated_used_bytes: 1024,
            dedicated_budget_bytes: 4096,
            dedicated_total_bytes: 8192,
            shared_used_bytes: 0,
            usage_percent: 25.0,
            available: true,
            ..GpuMetrics::default()
        },
        disk: DiskMetrics {
            read_bytes_per_sec: 1024 * 1024,
            write_bytes_per_sec: 512 * 1024,
            active_percent: 10.0,
            drives: vec![
                DiskHealthInfo {
                    drive_index: 0,
                    model: "NVMe Test".into(),
                    temperature_celsius: Some(40),
                    health_status: "Healthy".into(),
                    available_spare_percent: Some(98),
                    media_errors: Some(0),
                    accessible: true,
                    note: None,
                    ..DiskHealthInfo::default()
                },
                DiskHealthInfo {
                    drive_index: 1,
                    model: "Hidden".into(),
                    temperature_celsius: None,
                    health_status: "Restricted".into(),
                    available_spare_percent: None,
                    media_errors: None,
                    accessible: false,
                    note: Some("Admin required".into()),
                    ..DiskHealthInfo::default()
                },
            ],
        },
        network: NetworkMetrics {
            rx_bytes_per_sec: 2048,
            tx_bytes_per_sec: 1024,
            adapters: vec![NetworkAdapterSummary {
                name: "Ethernet".into(),
                rx_bytes_per_sec: 2048,
                tx_bytes_per_sec: 1024,
                link_speed_bps: 1_000_000_000,
                is_up: true,
                ..NetworkAdapterSummary::default()
            }],
            ports: vec![PortBinding {
                protocol: PortProtocol::Tcp4,
                local_addr: "127.0.0.1".into(),
                local_port: 8080,
                remote_addr: None,
                remote_port: None,
                state: "LISTEN".into(),
                pid: 4200,
                process_name: "app.exe".into(),
            }],
        },
        processes: vec![
            ProcessRow {
                pid: 4,
                parent_pid: 0,
                name: "System".into(),
                is_protected: true,
                access_level: ProcessAccessLevel::Restricted,
                ..ProcessRow::default()
            },
            ProcessRow {
                pid: 4200,
                parent_pid: 1000,
                name: "app.exe".into(),
                exe_path: Some("C:\\Apps\\app.exe".into()),
                creation_time_100ns: 999,
                cpu_percent: 15.0,
                priority: ProcessPriority::BelowNormal,
                is_eco_qos: true,
                access_level: ProcessAccessLevel::Full,
                session_id: 1,
                ..ProcessRow::default()
            },
        ],
        startup_apps: Vec::new(),
        services: Vec::new(),
        history,
    };

    let mut read_ring = VecDeque::new();
    read_ring.push_back(1.0);
    let mut write_ring = VecDeque::new();
    write_ring.push_back(0.5);

    let metrics = map_system_metrics(&snap, false, true, &read_ring, &write_ring, None);
    assert_eq!(metrics.p_core_count, 1);
    assert_eq!(metrics.e_core_count, 1);
    assert_eq!(metrics.mem_pressure, MonitorMemoryPressure::Warning);
    assert_eq!(metrics.disk_health.len(), 1);
    assert_eq!(metrics.disk_health[0].wear_percent, Some(2));
    assert_eq!(metrics.net_adapter_summary, "Ethernet · 1.0 Gbps");

    let tel = telemetry_snapshot_from_system(&snap);
    assert!((tel.cpu_percent - 42.5).abs() < 0.01);
    assert!((tel.memory_percent - 62.5).abs() < 0.01);
    assert_eq!(tel.gpu_percent, Some(25.0));
    assert_eq!(tel.net_rx_bytes_per_sec, 2048);
    assert_eq!(tel.net_tx_bytes_per_sec, 1024);

    let mut suspended = HashSet::new();
    suspended.insert(4200);
    let procs = map_processes(&snap.processes, 4200, &suspended);
    assert!(procs[0].is_protected);
    assert_eq!(procs[0].access, MonitorAccessLevel::Restricted);
    assert!(procs[1].is_self);
    assert!(procs[1].suspended);
    assert_eq!(procs[1].priority, MonitorPriority::BelowNormal);
    assert_eq!(procs[1].icon_key.as_deref(), Some("c:\\apps\\app.exe"));

    let ports = map_ports(&snap.network.ports, &procs);
    assert_eq!(ports.len(), 1);
    assert_eq!(ports[0].creation_time_100ns, 999);
    assert!(ports[0].is_protected);

    let mut prefs = NanoMonitorPreferences {
        governor_enabled: true,
        ..NanoMonitorPreferences::default()
    };
    prefs.app_rules.push(ProcessRuleEntry {
        process_name: "app.exe".into(),
        action: ProcessRuleAction::EcoQos,
        affinity_mask: Some(0b10),
        enabled: true,
    });
    let gov_snap = GovernorStateSnapshot {
        enabled: true,
        dry_run: true,
        active_managed_count: 1,
        total_actions: 0,
        total_dry_run_hits: 2,
        recent_audit: vec![GovernorAuditEntry {
            seq: 1,
            timestamp_ms: 3_661_000,
            pid: 4200,
            process_name: "app.exe".into(),
            kind: GovernorDecisionKind::DryRunWouldAct,
            dry_run: true,
            reason: "threshold".into(),
            cpu_percent: 90.0,
            succeeded: true,
        }],
    };
    let gov_view = map_governor_view(&prefs, &gov_snap);
    assert_eq!(gov_view.rules.len(), 1);
    assert_eq!(gov_view.rules[0].action, "eco_qos");
    assert_eq!(gov_view.audit_log[0].timestamp_label, "01:01:01");
}

#[test]
fn mapper_handles_inspector_degradation_and_rule_slugs() {
    let data = ProcessInspectorData {
        pid: 1234,
        creation_time_100ns: 77,
        name: "demo.exe".into(),
        exe_path: Some("C:\\demo.exe".into()),
        command_line: None,
        access_level: ProcessAccessLevel::Limited,
        elapsed_ms: 120,
        threads: InspectorField::Ok(vec![ThreadInfo {
            tid: 9,
            base_priority: 8,
            delta_priority: 0,
            state: "Running".into(),
            wait_reason: String::new(),
        }]),
        modules: InspectorField::AccessDenied,
        handles: InspectorField::Timeout,
        memory_regions: InspectorField::Ok(vec![MemoryRegionInfo {
            base_address: 0x1000,
            region_size: 2 * 1024 * 1024,
            state: "Commit".into(),
            protect: "RW-".into(),
            region_type: "Private".into(),
        }]),
        services: InspectorField::Ok(Vec::new()),
        wait_chain: InspectorField::Ok(vec![WaitChainNode {
            object_type: "Thread".into(),
            object_status: "Blocked".into(),
            pid: 1234,
            tid: 9,
            wait_time_ms: 50,
            context_switches: 2,
            object_name: String::new(),
        }]),
        is_deadlocked: true,
    };

    let mapped = map_inspector_data(&data, MonitorInspectorTab::WaitChains, UiLocale::EnUs);
    assert!(mapped.open);
    assert!(!mapped.loading);
    assert_eq!(mapped.tab, MonitorInspectorTab::WaitChains);
    assert_eq!(mapped.access, InspectorAccess::Restricted);
    assert!(mapped.section_error.is_some());
    assert!(mapped.memory_regions_summary.contains("2.0 MB"));
    assert!(mapped.wait_chains[0].2);

    for action in [
        ProcessRuleAction::EcoQos,
        ProcessRuleAction::BelowNormal,
        ProcessRuleAction::Idle,
        ProcessRuleAction::Normal,
        ProcessRuleAction::High,
        ProcessRuleAction::AffinityOnly,
        ProcessRuleAction::Exempt,
    ] {
        assert_eq!(slug_to_rule_action(rule_action_to_slug(action)), action);
    }
    assert_eq!(tab_from_pref_index(0), MonitorTab::Overview);
    assert_eq!(tab_from_pref_index(9), MonitorTab::Ports);
    assert_eq!(tab_from_pref_index(99), MonitorTab::Overview);
    assert_eq!(parse_monitor_tab("processes"), Some(MonitorTab::Processes));
    assert_eq!(parse_monitor_tab("ram"), Some(MonitorTab::Memory));
    assert_eq!(parse_monitor_tab("10"), Some(MonitorTab::Governor));
    assert_eq!(parse_monitor_tab("unknown"), None);
}

#[test]
fn affinity_preset_and_dormant_service_lifecycle_work_cleanly() {
    let topo = CpuTopology {
        logical_cores: 16,
        physical_cores: 12,
        is_hybrid: true,
        p_core_mask: 0x00FF,
        e_core_mask: 0xFF00,
        ..CpuTopology::default()
    };
    assert_eq!(resolve_affinity_mask(&topo, AffinityPreset::All), 0xFFFF);
    assert_eq!(
        resolve_affinity_mask(&topo, AffinityPreset::PerformanceCores),
        0x00FF
    );
    assert_eq!(
        resolve_affinity_mask(&topo, AffinityPreset::EfficiencyCores),
        0xFF00
    );

    let svc = MonitorService::new(NanoMonitorPreferences::default(), true, true);
    assert!(svc.take_open_on_start());
    assert!(!svc.take_open_on_start());
    assert!(!svc.is_window_open());
    svc.set_window_open(true);
    assert!(svc.is_window_open());
    svc.set_window_open(false);
    assert!(!svc.is_window_open());
    svc.shutdown();
}

#[test]
fn v2_startup_services_and_takeover_badge_mappers_work() {
    let startups = map_startup_apps(
        &[StartupAppEntry {
            id: "hkcu:NanoDock".into(),
            name: "NanoDock".into(),
            publisher: "NanoDock".into(),
            command: r#""C:\NanoDock\shell-app.exe""#.into(),
            exe_path: None,
            source: StartupSource::CurrentUserRun,
            impact: StartupImpact::Low,
            enabled: true,
            can_toggle: true,
        }],
        UiLocale::ZhCn,
    );
    assert_eq!(startups.len(), 1);
    assert_eq!(startups[0].source_label, "HKCU Run");
    assert_eq!(startups[0].impact_level, 0);

    let services = map_system_services(&[SystemServiceRow {
        name: "Spooler".into(),
        display_name: "Print Spooler".into(),
        status: WindowsServiceStatus::Running,
        pid: 1420,
        start_type: "Auto".into(),
        can_control: true,
    }]);
    assert_eq!(services.len(), 1);
    assert_eq!(services[0].status, "running");

    assert_eq!(
        compute_takeover_badge(&TaskMgrTakeoverStatus::ActiveOurs, false),
        TakeoverBadgeStatus::FullIfeo
    );
    assert_eq!(
        compute_takeover_badge(&TaskMgrTakeoverStatus::Inactive, true),
        TakeoverBadgeStatus::HotkeyOnly
    );
    assert_eq!(
        compute_takeover_badge(&TaskMgrTakeoverStatus::Inactive, false),
        TakeoverBadgeStatus::Inactive
    );
    assert_eq!(
        compute_takeover_badge(
            &TaskMgrTakeoverStatus::TakenByOther("procexp.exe".into()),
            true
        ),
        TakeoverBadgeStatus::TakenByOther("procexp.exe".into())
    );
}

#[test]
fn telemetry_bus_and_headless_host_handle_publish_and_shutdown_cleanly() {
    let bus = TelemetryBus::new();
    assert!(!bus.latest().is_populated());
    assert_eq!(bus.revision(), 0);

    let seen_rev = Arc::new(AtomicU64::new(0));
    let seen_clone = Arc::clone(&seen_rev);
    bus.subscribe(Arc::new(move |snap| {
        seen_clone.store(snap.revision, Ordering::Release);
    }));

    let published = bus.publish(TelemetrySnapshot {
        cpu_percent: 33.0,
        memory_percent: 55.0,
        ..TelemetrySnapshot::default()
    });
    assert_eq!(published.revision, 1);
    assert_eq!(bus.revision(), 1);
    assert_eq!(seen_rev.load(Ordering::Acquire), 1);
    assert!(bus.latest().is_populated());

    let (_spec, host) = build_monitor_window(
        Arc::new(HeadlessSysmonBridge),
        SysmonWindowBuildOptions {
            visible: false,
            open_on_start: false,
        },
    );
    let snap = host.publish_telemetry(TelemetrySnapshot {
        cpu_percent: 48.0,
        memory_percent: 64.0,
        ..TelemetrySnapshot::default()
    });
    assert_eq!(snap.revision, 1);
    assert_eq!(host.latest_telemetry().cpu_percent, 48.0);
    host.shutdown();
}

#[test]
fn shutdown_clears_static_focus_bridge_slot() {
    use super::bridge::SysmonHostBridge;
    use super::window::{has_focus_bridge, install_test_focus_bridge};

    let bridge: Arc<dyn SysmonHostBridge> = Arc::new(HeadlessSysmonBridge);
    let weak = Arc::downgrade(&bridge);
    let (_spec, host) = build_monitor_window(
        Arc::clone(&bridge),
        SysmonWindowBuildOptions {
            visible: false,
            open_on_start: false,
        },
    );
    install_test_focus_bridge(Arc::clone(&bridge));
    assert!(has_focus_bridge());
    drop(bridge);

    host.shutdown();
    assert!(
        !has_focus_bridge(),
        "SysmonHostHandle::shutdown must clear static FOCUS_BRIDGE"
    );
    drop(_spec);
    drop(host);
    assert!(
        weak.upgrade().is_none(),
        "SysmonHostBridge must be released once host shuts down and drops"
    );
}
