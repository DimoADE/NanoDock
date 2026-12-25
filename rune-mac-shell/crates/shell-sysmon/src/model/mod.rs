//! Pure data models for NanoMonitor telemetry, processes, deep inspector, and Resource Governor.

pub mod governor;
pub mod inspector;
pub mod management;
pub mod metrics;
pub mod process;

pub use governor::{
    GovernorAuditEntry, GovernorConfig, GovernorDecision, GovernorDecisionKind, GovernorRule,
    GovernorRuleAction, GovernorStateSnapshot,
};
pub use inspector::{
    HandleInfo, InspectorField, MemoryRegionInfo, ModuleInfo, ProcessInspectorData, ServiceInfo,
    ThreadInfo, WaitChainNode,
};
pub use management::{
    StartupAppEntry, StartupImpact, StartupSource, SystemServiceRow, WindowsServiceStatus,
};
pub use metrics::{
    CoreLoadSample, CoreTopologyKind, CpuMetrics, CpuTopology, DiskHealthInfo, DiskMetrics,
    GpuMetrics, HistoryPoint, MemoryMetrics, MemoryPressureLevel, NetworkAdapterSummary,
    NetworkMetrics, PortBinding, PortProtocol, SampleOptions, SamplingTier, SystemSnapshot,
    TELEMETRY_HISTORY_CAPACITY, TelemetryHistory,
};
pub use process::{
    ProcessAccessLevel, ProcessPriority, ProcessRow, ProcessTreeNode, derive_app_group_name,
};

#[cfg(test)]
#[path = "tests/model.rs"]
mod tests;
