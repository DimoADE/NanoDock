//! `shell-sysmon`: NanoMonitor core system telemetry, differential process sampler,
//! on-demand deep inspector, safe process control, and pure-safe user-mode Resource Governor.
#![cfg_attr(not(test), warn(clippy::too_many_lines))]

pub mod governor;
pub mod model;
pub mod sampler;
pub mod sys;

pub use governor::{MAX_GOVERNOR_AUDIT_ENTRIES, ResourceGovernor, is_never_throttle_process};
pub use model::{
    CoreLoadSample, CoreTopologyKind, CpuMetrics, CpuTopology, DiskHealthInfo, DiskMetrics,
    GovernorAuditEntry, GovernorConfig, GovernorDecision, GovernorDecisionKind, GovernorRule,
    GovernorRuleAction, GovernorStateSnapshot, GpuMetrics, HandleInfo, HistoryPoint, InspectorField,
    MemoryMetrics, MemoryPressureLevel, MemoryRegionInfo, ModuleInfo, NetworkAdapterSummary,
    NetworkMetrics, PortBinding, PortProtocol, ProcessAccessLevel, ProcessInspectorData,
    ProcessPriority, ProcessRow, ProcessTreeNode, SampleOptions, SamplingTier, ServiceInfo,
    StartupAppEntry, StartupImpact, StartupSource, SystemServiceRow, SystemSnapshot,
    TELEMETRY_HISTORY_CAPACITY, TelemetryHistory, ThreadInfo, WaitChainNode, WindowsServiceStatus,
    derive_app_group_name,
};
pub use sampler::{
    SysmonSampler, build_process_tree, compute_core_loads, compute_process_cpu_percent,
    is_synthetic_idle_process,
};
pub use sys::{
    ControlError, ControlResult, NvmlThermalProbe, RawCoreTimes, SystemThermalProbe,
    ThermalReading, ThermalSource, close_process_windows, empty_target_working_set,
    inspect_process, query_cpu_topology, query_memory_metrics, query_port_bindings,
    query_startup_apps, query_system_services, resume_process, set_process_affinity,
    set_process_eco_qos, set_process_priority, set_startup_app_enabled, start_windows_service,
    stop_windows_service, suspend_process, terminate_process_safe, terminate_tree_safe,
};
