//! Rich NanoMonitor-aligned hardware telemetry bridge for NanoIsland's Performance island.

use std::collections::VecDeque;

use shell_island_core::{ListeningPortEntry, SysPerfSnapshot, TopProcessEntry};
use shell_sysmon::{
    CoreTopologyKind, MemoryPressureLevel, SampleOptions, SysmonSampler, SystemSnapshot,
    TELEMETRY_HISTORY_CAPACITY,
};

use crate::state::ShellRuntime;

use super::ecosystem_bridge::build_network_proxy_summary;
use super::module_hub_media::NetworkProbeSnapshot;

/// Rolling 60-point read/write disk throughput history (MB/s) aligned with NanoMonitor.
#[derive(Default)]
pub(crate) struct PerfDiskHistory {
    read_mbps: VecDeque<f32>,
    write_mbps: VecDeque<f32>,
}

impl PerfDiskHistory {
    pub(crate) fn push(&mut self, read_bps: u64, write_bps: u64) {
        push_ring_mbps(&mut self.read_mbps, read_bps);
        push_ring_mbps(&mut self.write_mbps, write_bps);
    }

    pub(crate) fn clear(&mut self) {
        self.read_mbps.clear();
        self.write_mbps.clear();
    }

    fn read_vec(&self) -> Vec<f32> {
        self.read_mbps.iter().copied().collect()
    }

    fn write_vec(&self) -> Vec<f32> {
        self.write_mbps.iter().copied().collect()
    }
}

fn push_ring_mbps(ring: &mut VecDeque<f32>, bps: u64) {
    if ring.len() >= TELEMETRY_HISTORY_CAPACITY {
        ring.pop_front();
    }
    ring.push_back((bps as f64 / (1024.0 * 1024.0)) as f32);
}

fn count_topology_cores(topo: &shell_sysmon::CpuTopology) -> (u32, u32) {
    if topo.is_hybrid && !topo.core_kinds.is_empty() {
        let p = topo
            .core_kinds
            .iter()
            .filter(|&&k| k == CoreTopologyKind::Performance)
            .count() as u32;
        let e = topo
            .core_kinds
            .iter()
            .filter(|&&k| k == CoreTopologyKind::Efficiency)
            .count() as u32;
        (p, e)
    } else {
        (topo.logical_cores, 0)
    }
}

fn map_pressure_code(level: MemoryPressureLevel) -> u8 {
    match level {
        MemoryPressureLevel::Normal => 0,
        MemoryPressureLevel::Warning => 1,
        MemoryPressureLevel::Critical => 2,
    }
}

struct PrimaryDiskMetrics {
    drive_count: u32,
    name: String,
    active_percent: f32,
    temp_c: Option<f32>,
    wear_percent: Option<u8>,
    avg_latency_ms: f32,
}

fn extract_top_processes(
    snap: &SystemSnapshot,
    include_processes: bool,
    prev: Option<&SysPerfSnapshot>,
) -> Vec<TopProcessEntry> {
    if !include_processes {
        return prev.map(|p| p.top_processes.clone()).unwrap_or_default();
    }
    let mut top_procs = snap.processes.clone();
    top_procs.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then_with(|| b.working_set_bytes.cmp(&a.working_set_bytes))
    });
    top_procs
        .into_iter()
        .take(8)
        .map(|p| TopProcessEntry {
            pid: p.pid,
            name: p.name,
            cpu_percent: p.cpu_percent,
            memory_mb: (p.working_set_bytes / (1024 * 1024)) as u32,
        })
        .collect()
}

fn extract_listening_ports(
    snap: &SystemSnapshot,
    include_ports: bool,
    prev: Option<&SysPerfSnapshot>,
) -> Vec<ListeningPortEntry> {
    if !include_ports {
        return prev.map(|p| p.dev_ports.clone()).unwrap_or_default();
    }
    let mut list: Vec<ListeningPortEntry> = snap
        .network
        .ports
        .iter()
        .filter(|p| {
            p.local_port > 0
                && p.pid > 4
                && (p.state.eq_ignore_ascii_case("LISTEN") || p.state.is_empty())
        })
        .map(|p| ListeningPortEntry {
            protocol: p.protocol.as_str().to_owned(),
            port: p.local_port,
            pid: p.pid,
            process_name: p.process_name.clone(),
        })
        .collect();
    list.sort_by_key(|p| (p.port, p.pid));
    list.dedup_by(|a, b| a.port == b.port && a.pid == b.pid && a.protocol == b.protocol);
    list.truncate(12);
    list
}

fn format_gpu_vram(snap: &SystemSnapshot) -> (u64, String) {
    let gpu_budget = if snap.gpu.dedicated_budget_bytes > 0 {
        snap.gpu.dedicated_budget_bytes
    } else {
        snap.gpu.dedicated_total_bytes
    };
    let vram_text = if gpu_budget > 0 {
        let used = snap.gpu.dedicated_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let total = gpu_budget as f64 / (1024.0 * 1024.0 * 1024.0);
        format!("{used:.1}/{total:.1} GB")
    } else {
        "--".to_owned()
    };
    (gpu_budget, vram_text)
}

fn extract_primary_disk_metrics(snap: &SystemSnapshot) -> PrimaryDiskMetrics {
    let accessible_drives: Vec<&shell_sysmon::DiskHealthInfo> =
        snap.disk.drives.iter().filter(|d| d.accessible).collect();
    let drive_count = accessible_drives.len() as u32;
    if let Some(first) = accessible_drives.first() {
        let name = if first.model.is_empty() {
            format!("NVMe{}", first.drive_index)
        } else {
            format!("NVMe{} · {}", first.drive_index, first.model)
        };
        PrimaryDiskMetrics {
            drive_count,
            name,
            active_percent: first.active_percent,
            temp_c: first.temperature_celsius.map(|t| t as f32),
            wear_percent: first.available_spare_percent.map(|s| 100u8.saturating_sub(s)),
            avg_latency_ms: first.avg_latency_ms,
        }
    } else {
        PrimaryDiskMetrics {
            drive_count,
            name: String::new(),
            active_percent: snap.disk.active_percent,
            temp_c: None,
            wear_percent: None,
            avg_latency_ms: 0.0,
        }
    }
}

/// Samples a NanoMonitor-aligned [`SysPerfSnapshot`] from `shell-sysmon` plus network/TUN
/// summary, cached RTT/GeoIP telemetry, and battery/power meter fusion from `ShellRuntime`.
///
/// When `include_processes` and `include_hardware_probes` are both `false` (used while NanoIsland
/// is collapsed in `Compact` mode), skips expensive process/GPU/NVMe/temperature probes and
/// preserves previous detailed fields from `prev` so expanding never flashes empty data.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_sys_perf_snapshot(
    sampler: &mut SysmonSampler,
    disk_history: &mut PerfDiskHistory,
    active_subtab: u8,
    include_processes: bool,
    include_ports: bool,
    include_hardware_probes: bool,
    prev: Option<&SysPerfSnapshot>,
    runtime: Option<&ShellRuntime>,
    network_probe: &NetworkProbeSnapshot,
) -> SysPerfSnapshot {
    let snap: SystemSnapshot = sampler.sample_l1(SampleOptions {
        include_processes,
        include_static_meta: false,
        include_ports,
        include_gpu_disk: include_hardware_probes,
        include_nvme_health: include_hardware_probes,
        include_cmdline: false,
        include_startup: false,
        include_services: false,
        include_cpu_temp: include_hardware_probes,
    });

    if include_hardware_probes {
        disk_history.push(snap.disk.read_bytes_per_sec, snap.disk.write_bytes_per_sec);
    }

    let top_processes = extract_top_processes(&snap, include_processes, prev);
    let ports = extract_listening_ports(&snap, include_ports, prev);
    let proxy = build_network_proxy_summary(&snap, runtime, network_probe);
    let mem_used_gb = snap.memory.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let mem_total_gb = snap.memory.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let (gpu_budget, vram_text) = format_gpu_vram(&snap);
    let disk_r = snap.disk.read_bytes_per_sec as f64 / (1024.0 * 1024.0);
    let disk_w = snap.disk.write_bytes_per_sec as f64 / (1024.0 * 1024.0);

    let (cpu_p_cores, cpu_e_cores) = count_topology_cores(&snap.cpu.topology);
    let power_sample = runtime.and_then(ShellRuntime::last_battery_sample);
    let cpu_power_w = snap
        .cpu
        .power_watts
        .or_else(|| power_sample.and_then(|p| p.cpu_w).map(|w| w as f32));
    let gpu_power_w = snap
        .gpu
        .power_watts
        .or_else(|| power_sample.and_then(|p| p.gpu_w).map(|w| w as f32));
    let primary_disk = extract_primary_disk_metrics(&snap);

    SysPerfSnapshot {
        active_subtab,
        cpu_percent: snap.cpu.total_percent,
        gpu_percent: snap.gpu.usage_percent,
        gpu_vram_text: vram_text,
        memory_percent: snap.memory.usage_percent,
        memory_text: format!("{mem_used_gb:.1}/{mem_total_gb:.1} GB"),
        disk_percent: snap.disk.active_percent,
        disk_io_text: format!("R {disk_r:.1} / W {disk_w:.1} MB/s"),
        down_kbps: (snap.network.rx_bytes_per_sec as f64 / 1024.0) as f32,
        up_kbps: (snap.network.tx_bytes_per_sec as f64 / 1024.0) as f32,
        top_processes,
        dev_ports: ports,
        proxy,
        cpu_model: snap.cpu.topology.model_name.clone(),
        cpu_kernel_percent: snap.cpu.kernel_percent,
        cpu_freq_ghz: snap.cpu.frequency_ghz,
        cpu_temp_c: snap.cpu.temperature_celsius,
        cpu_power_w,
        cpu_p_cores,
        cpu_e_cores,
        cpu_logical_cores: snap.cpu.topology.logical_cores,
        cpu_peak_core_index: snap.cpu.peak_core_index,
        cpu_peak_core_percent: snap.cpu.peak_core_percent,
        cpu_history: snap.history.cpu_total.iter().copied().collect(),
        cpu_kernel_history: snap.history.cpu_kernel.iter().copied().collect(),
        mem_used_bytes: snap.memory.used_bytes,
        mem_total_bytes: snap.memory.total_bytes,
        mem_cached_bytes: snap.memory.cached_bytes,
        mem_compressed_bytes: snap.memory.compressed_bytes,
        mem_committed_bytes: snap.memory.commit_used_bytes,
        mem_commit_limit_bytes: snap.memory.commit_limit_bytes,
        mem_speed_mhz: snap.memory.speed_mhz,
        mem_pressure: map_pressure_code(snap.memory.pressure),
        mem_history: snap.history.memory_percent.iter().copied().collect(),
        gpu_name: snap.gpu.adapter_name.clone(),
        gpu_engine_3d_percent: snap.gpu.engine_3d_percent,
        gpu_engine_video_percent: snap.gpu.engine_video_percent,
        gpu_engine_copy_percent: snap.gpu.engine_copy_percent,
        gpu_temp_c: snap.gpu.temperature_celsius,
        gpu_power_w,
        gpu_vram_used_bytes: snap.gpu.dedicated_used_bytes,
        gpu_vram_budget_bytes: gpu_budget,
        gpu_shared_vram_used_bytes: snap
            .gpu
            .shared_vram_used_bytes
            .max(snap.gpu.shared_used_bytes),
        gpu_history: snap.history.gpu_percent.iter().copied().collect(),
        disk_read_bps: snap.disk.read_bytes_per_sec,
        disk_write_bps: snap.disk.write_bytes_per_sec,
        disk_drive_count: primary_disk.drive_count,
        disk_primary_name: primary_disk.name,
        disk_primary_active_percent: primary_disk.active_percent,
        disk_primary_temp_c: primary_disk.temp_c,
        disk_primary_wear_percent: primary_disk.wear_percent,
        disk_primary_avg_latency_ms: primary_disk.avg_latency_ms,
        disk_read_history: disk_history.read_vec(),
        disk_write_history: disk_history.write_vec(),
    }
}
