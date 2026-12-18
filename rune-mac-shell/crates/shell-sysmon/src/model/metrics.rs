//! Hardware, network, port, history, and system snapshot telemetry types.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::management::{StartupAppEntry, SystemServiceRow};
use super::process::ProcessRow;

/// Fixed ring-buffer length for 60-second sparkline telemetry histories.
pub const TELEMETRY_HISTORY_CAPACITY: usize = 60;

/// On-demand telemetry sampling tier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SamplingTier {
    /// Lightweight global counters (CPU, memory, GPU, network totals).
    #[default]
    L0Global,
    /// Full process differential snapshot + hardware + optional ports/disk health.
    L1Processes,
    /// Deep single-process inspector (threads, handles, modules, memory, services, WCT).
    L2Inspector,
}

/// Feature toggles for an L1 sampling pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleOptions {
    pub include_processes: bool,
    pub include_static_meta: bool,
    pub include_ports: bool,
    pub include_gpu_disk: bool,
    pub include_nvme_health: bool,
    pub include_cmdline: bool,
    pub include_startup: bool,
    pub include_services: bool,
    pub include_cpu_temp: bool,
}

impl Default for SampleOptions {
    fn default() -> Self {
        Self {
            include_processes: true,
            include_static_meta: true,
            include_ports: false,
            include_gpu_disk: true,
            include_nvme_health: false,
            include_cmdline: false,
            include_startup: false,
            include_services: false,
            include_cpu_temp: false,
        }
    }
}

/// Core classification for hybrid P/E CPUs versus homogeneous CPUs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoreTopologyKind {
    Performance,
    Efficiency,
    #[default]
    Standard,
}

/// Static CPU core topology detected once at startup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuTopology {
    pub model_name: String,
    pub logical_cores: u32,
    pub physical_cores: u32,
    pub is_hybrid: bool,
    pub p_core_mask: u64,
    pub e_core_mask: u64,
    pub core_kinds: Vec<CoreTopologyKind>,
}

/// Per-logical-core utilization sample.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CoreLoadSample {
    pub core_index: u32,
    pub usage_percent: f32,
    pub kernel_percent: f32,
    pub topology: CoreTopologyKind,
}

/// Aggregate and per-core CPU utilization metrics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuMetrics {
    pub total_percent: f32,
    pub kernel_percent: f32,
    pub user_percent: f32,
    pub peak_core_index: u32,
    pub peak_core_percent: f32,
    pub per_core: Vec<CoreLoadSample>,
    pub topology: CpuTopology,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub uptime_secs: u64,
    pub temperature_celsius: Option<f32>,
    pub power_watts: Option<f32>,
    pub frequency_ghz: Option<f32>,
    pub base_frequency_ghz: Option<f32>,
    pub context_switches_per_sec: Option<u64>,
}

/// Qualitative memory pressure classification.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryPressureLevel {
    #[default]
    Normal,
    Warning,
    Critical,
}

impl MemoryPressureLevel {
    #[inline]
    pub fn from_usage_percent(pct: f32) -> Self {
        if pct >= 90.0 {
            Self::Critical
        } else if pct >= 75.0 {
            Self::Warning
        } else {
            Self::Normal
        }
    }
}

/// Physical and commit memory counters.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryMetrics {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub cached_bytes: u64,
    pub commit_used_bytes: u64,
    pub commit_limit_bytes: u64,
    pub usage_percent: f32,
    pub pressure: MemoryPressureLevel,
    pub compressed_bytes: u64,
    pub paged_pool_bytes: u64,
    pub non_paged_pool_bytes: u64,
    pub speed_mhz: Option<u32>,
}

/// Primary DXGI hardware GPU adapter metrics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuMetrics {
    pub adapter_name: String,
    pub dedicated_used_bytes: u64,
    pub dedicated_budget_bytes: u64,
    pub dedicated_total_bytes: u64,
    pub shared_used_bytes: u64,
    pub usage_percent: f32,
    pub available: bool,
    pub engine_3d_percent: f32,
    pub engine_video_percent: f32,
    pub engine_copy_percent: f32,
    pub temperature_celsius: Option<f32>,
    pub power_watts: Option<f32>,
    pub shared_vram_used_bytes: u64,
    pub shared_vram_budget_bytes: u64,
    pub driver_version: String,
}

/// Read-only NVMe / S.M.A.R.T. physical drive health probe result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskHealthInfo {
    pub drive_index: u32,
    pub model: String,
    pub temperature_celsius: Option<i32>,
    pub health_status: String,
    pub available_spare_percent: Option<u8>,
    pub media_errors: Option<u64>,
    pub accessible: bool,
    pub note: Option<String>,
    pub interface_name: String,
    pub read_bytes_per_sec: u64,
    pub write_bytes_per_sec: u64,
    pub active_percent: f32,
    pub avg_latency_ms: f32,
}

/// System-wide disk I/O throughput and optional NVMe/SMART health summaries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskMetrics {
    pub read_bytes_per_sec: u64,
    pub write_bytes_per_sec: u64,
    pub active_percent: f32,
    pub drives: Vec<DiskHealthInfo>,
}

/// Transport protocol & address family for a port binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PortProtocol {
    Tcp4,
    Tcp6,
    Udp4,
    Udp6,
}

impl PortProtocol {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tcp4 => "TCP",
            Self::Tcp6 => "TCP6",
            Self::Udp4 => "UDP",
            Self::Udp6 => "UDP6",
        }
    }
}

/// Live TCP/UDP socket binding associated with a process PID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortBinding {
    pub protocol: PortProtocol,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: Option<String>,
    pub remote_port: Option<u16>,
    pub state: String,
    pub pid: u32,
    pub process_name: String,
}

/// Summary for a single physical network adapter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkAdapterSummary {
    pub name: String,
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
    pub link_speed_bps: u64,
    pub is_up: bool,
    pub ipv4: String,
    pub link_speed_mbps: u64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub is_connected: bool,
}

/// Aggregate network throughput, adapter summaries, and optional TCP/UDP port table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkMetrics {
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
    pub adapters: Vec<NetworkAdapterSummary>,
    pub ports: Vec<PortBinding>,
}

/// Single point pushed into [`TelemetryHistory`] on each sampling tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryPoint {
    pub cpu_total: f32,
    pub cpu_kernel: f32,
    pub cpu_peak_core: f32,
    pub memory_percent: f32,
    pub gpu_percent: f32,
    pub disk_throughput_mbps: f32,
    pub net_rx_kbps: f32,
    pub net_tx_kbps: f32,
}

/// Fixed-capacity 60-point ring buffers for sparklines and charts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TelemetryHistory {
    pub cpu_total: VecDeque<f32>,
    pub cpu_kernel: VecDeque<f32>,
    pub cpu_peak_core: VecDeque<f32>,
    pub memory_percent: VecDeque<f32>,
    pub gpu_percent: VecDeque<f32>,
    pub disk_throughput_mbps: VecDeque<f32>,
    pub net_rx_kbps: VecDeque<f32>,
    pub net_tx_kbps: VecDeque<f32>,
}

impl TelemetryHistory {
    pub fn push_sample(&mut self, point: HistoryPoint) {
        push_ring(&mut self.cpu_total, point.cpu_total);
        push_ring(&mut self.cpu_kernel, point.cpu_kernel);
        push_ring(&mut self.cpu_peak_core, point.cpu_peak_core);
        push_ring(&mut self.memory_percent, point.memory_percent);
        push_ring(&mut self.gpu_percent, point.gpu_percent);
        push_ring(&mut self.disk_throughput_mbps, point.disk_throughput_mbps);
        push_ring(&mut self.net_rx_kbps, point.net_rx_kbps);
        push_ring(&mut self.net_tx_kbps, point.net_tx_kbps);
    }
}

#[inline]
fn push_ring(ring: &mut VecDeque<f32>, value: f32) {
    if ring.len() >= TELEMETRY_HISTORY_CAPACITY {
        ring.pop_front();
    }
    ring.push_back(if value.is_finite() { value } else { 0.0 });
}

/// Complete immutable system telemetry snapshot produced by [`crate::sampler::SysmonSampler`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub timestamp_ms: u64,
    pub tier: SamplingTier,
    pub cpu: CpuMetrics,
    pub memory: MemoryMetrics,
    pub gpu: GpuMetrics,
    pub disk: DiskMetrics,
    pub network: NetworkMetrics,
    pub processes: Vec<ProcessRow>,
    pub history: TelemetryHistory,
    pub startup_apps: Vec<StartupAppEntry>,
    pub services: Vec<SystemServiceRow>,
}
