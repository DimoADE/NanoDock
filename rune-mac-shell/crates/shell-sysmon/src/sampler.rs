//! Pure-safe differential telemetry sampler, 60-point ring history, and cycle-safe process tree builder.

use std::collections::{HashMap, HashSet};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::model::{
    CoreLoadSample, CoreTopologyKind, CpuMetrics, CpuTopology, DiskMetrics, GpuMetrics,
    HistoryPoint, MemoryMetrics, ProcessRow, ProcessTreeNode, SampleOptions, SamplingTier,
    SystemSnapshot, TelemetryHistory, derive_app_group_name,
};
use crate::sys::{
    CpuThermalProbe, GpuDiskProbe, NetworkProbe, ProcessStaticMeta, RawCoreTimes,
    RawProcessSample, query_cpu_base_frequency_ghz, query_cpu_current_frequency_ghz,
    query_cpu_topology, query_memory_metrics, query_per_core_times, query_process_static_meta,
    query_raw_processes, query_startup_apps, query_system_context_switches, query_system_services,
    query_uptime_secs,
};

#[derive(Debug, Clone, Copy)]
struct PrevProcCounters {
    cpu_100ns: u64,
    read_bytes: u64,
    write_bytes: u64,
}

/// Stateful system monitor sampler reusing NTDLL buffers and caching per-process static metadata.
pub struct SysmonSampler {
    topology: CpuTopology,
    proc_buf: Vec<u8>,
    core_buf: Vec<u8>,
    prev_core_times: Vec<RawCoreTimes>,
    prev_proc_counters: HashMap<(u32, u64), PrevProcCounters>,
    next_proc_counters: HashMap<(u32, u64), PrevProcCounters>,
    alive_keys: HashSet<(u32, u64)>,
    static_meta_cache: HashMap<(u32, u64), ProcessStaticMeta>,
    prev_sample_instant: Option<Instant>,
    history: TelemetryHistory,
    gpu_disk_probe: GpuDiskProbe,
    net_probe: NetworkProbe,
    thermal_probe: CpuThermalProbe,
    cpu_base_freq_ghz: Option<f32>,
    prev_context_switches: Option<u32>,
}

impl Default for SysmonSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl SysmonSampler {
    /// Creates a new sampler and caches static CPU topology once.
    pub fn new() -> Self {
        let topology = query_cpu_topology();
        let mut core_buf = Vec::with_capacity(4096);
        let prev_core_times = query_per_core_times(&mut core_buf);
        Self {
            topology,
            proc_buf: Vec::with_capacity(256 * 1024),
            core_buf,
            prev_core_times,
            prev_proc_counters: HashMap::with_capacity(256),
            next_proc_counters: HashMap::with_capacity(256),
            alive_keys: HashSet::with_capacity(256),
            static_meta_cache: HashMap::with_capacity(256),
            prev_sample_instant: Some(Instant::now()),
            history: TelemetryHistory::default(),
            gpu_disk_probe: GpuDiskProbe::new(),
            net_probe: NetworkProbe::new(),
            thermal_probe: CpuThermalProbe::new(),
            cpu_base_freq_ghz: query_cpu_base_frequency_ghz(),
            prev_context_switches: query_system_context_switches(),
        }
    }

    /// Returns the cached CPU core topology.
    pub fn topology(&self) -> &CpuTopology {
        &self.topology
    }

    /// Returns the current 60-point telemetry ring history.
    pub fn history(&self) -> &TelemetryHistory {
        &self.history
    }

    /// Lightweight L0 sampling pass (global CPU, memory, GPU, network totals; zero process enumeration).
    pub fn sample_l0(&mut self) -> SystemSnapshot {
        let now = Instant::now();
        let elapsed_secs = self
            .prev_sample_instant
            .map(|prev| now.duration_since(prev).as_secs_f64())
            .unwrap_or(0.0);
        let effective_elapsed = if elapsed_secs > 15.0 { 0.0 } else { elapsed_secs };

        let cpu = self.sample_cpu_metrics(0, 0, 0, effective_elapsed, false);
        let memory = query_memory_metrics();
        let gpu = self.gpu_disk_probe.sample_gpu(false);
        let empty_names = HashMap::new();
        let network = self.net_probe.sample(false, &empty_names);
        let disk = DiskMetrics::default();

        self.prev_sample_instant = Some(now);
        self.record_history(&cpu, &memory, &gpu, &disk, &network);

        SystemSnapshot {
            timestamp_ms: unix_timestamp_ms(),
            tier: SamplingTier::L0Global,
            cpu,
            memory,
            gpu,
            disk,
            network,
            processes: Vec::new(),
            history: self.history.clone(),
            startup_apps: Vec::new(),
            services: Vec::new(),
        }
    }

    /// Resets differential baselines after a dormant/sleep gap so the first resumed frame does
    /// not average CPU usage across the dormant period.
    pub fn reset_baselines(&mut self) {
        self.prev_proc_counters.clear();
        self.prev_core_times = query_per_core_times(&mut self.core_buf);
        self.prev_context_switches = query_system_context_switches();
        self.prev_sample_instant = Some(Instant::now());
    }

    /// Full L1 sampling pass with differential process rows, hardware counters, and optional tabs.
    pub fn sample_l1(&mut self, opts: SampleOptions) -> SystemSnapshot {
        self.sample_l1_with_network(opts, true)
    }

    /// Set `include_network` to false for Governor passes that need neither traffic nor ports.
    pub fn sample_l1_with_network(
        &mut self,
        opts: SampleOptions,
        include_network: bool,
    ) -> SystemSnapshot {
        let now = Instant::now();
        let elapsed_secs = self
            .prev_sample_instant
            .map(|prev| now.duration_since(prev).as_secs_f64())
            .unwrap_or(0.0);
        let stale_gap = elapsed_secs > 15.0;
        let effective_elapsed = if stale_gap { 0.0 } else { elapsed_secs };
        let delta_wall_100ns = (effective_elapsed * 10_000_000.0).max(0.0) as u64;

        let gpu = if opts.include_gpu_disk {
            self.gpu_disk_probe.sample_gpu(opts.include_processes)
        } else {
            GpuMetrics::default()
        };
        let (mut processes, totals) = if opts.include_processes {
            self.collect_process_rows(
                delta_wall_100ns,
                effective_elapsed,
                opts.include_static_meta,
                opts.include_cmdline,
            )
        } else {
            (Vec::new(), ProcessAggregateTotals::default())
        };
        if opts.include_gpu_disk {
            let gpu_by_pid = self.gpu_disk_probe.last_process_gpu_usage();
            for row in &mut processes {
                if let Some(&(pct, engine)) = gpu_by_pid.get(&row.pid) {
                    row.gpu_percent = pct;
                    if !engine.is_empty() {
                        row.gpu_engine = engine.to_string();
                    }
                }
            }
        }

        let cpu = self.sample_cpu_metrics(
            totals.process_count,
            totals.thread_count,
            totals.handle_count,
            effective_elapsed,
            opts.include_cpu_temp,
        );
        let mut memory = query_memory_metrics();
        if let Some(comp) = processes
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case("Memory Compression"))
        {
            memory.compressed_bytes = comp.working_set_bytes;
        }
        let drives = if opts.include_nvme_health {
            self.gpu_disk_probe.sample_disk_health(false)
        } else {
            Vec::new()
        };
        let disk = DiskMetrics {
            read_bytes_per_sec: totals.disk_read_bps,
            write_bytes_per_sec: totals.disk_write_bps,
            active_percent: estimate_disk_active_percent(totals.disk_read_bps, totals.disk_write_bps),
            drives,
        };
        let network = if include_network {
            let pid_names = if opts.include_ports {
                processes.iter().map(|p| (p.pid, p.name.clone())).collect()
            } else {
                HashMap::new()
            };
            self.net_probe.sample(opts.include_ports, &pid_names)
        } else {
            crate::model::NetworkMetrics::default()
        };
        let startup_apps = if opts.include_startup {
            query_startup_apps()
        } else {
            Vec::new()
        };
        let services = if opts.include_services {
            query_system_services()
        } else {
            Vec::new()
        };

        self.prev_sample_instant = Some(now);
        if !stale_gap {
            self.record_history(&cpu, &memory, &gpu, &disk, &network);
        }

        SystemSnapshot {
            timestamp_ms: unix_timestamp_ms(),
            tier: SamplingTier::L1Processes,
            cpu,
            memory,
            gpu,
            disk,
            network,
            processes,
            history: self.history.clone(),
            startup_apps,
            services,
        }
    }

    fn sample_cpu_metrics(
        &mut self,
        process_count: u32,
        thread_count: u32,
        handle_count: u32,
        elapsed_secs: f64,
        include_cpu_temp: bool,
    ) -> CpuMetrics {
        let curr_cores = query_per_core_times(&mut self.core_buf);
        let (total, kernel, user, peak_idx, peak_pct, per_core) =
            compute_core_loads(&self.prev_core_times, &curr_cores, &self.topology);
        if !curr_cores.is_empty() {
            self.prev_core_times = curr_cores;
        }
        let context_switches_per_sec = self.sample_context_switches_per_sec(elapsed_secs);
        let base_frequency_ghz = self.cpu_base_freq_ghz;
        let frequency_ghz = query_cpu_current_frequency_ghz(self.topology.logical_cores);
        let temperature_celsius = if include_cpu_temp {
            self.thermal_probe.sample_celsius()
        } else {
            None
        };
        CpuMetrics {
            total_percent: total,
            kernel_percent: kernel,
            user_percent: user,
            peak_core_index: peak_idx,
            peak_core_percent: peak_pct,
            per_core,
            topology: self.topology.clone(),
            process_count,
            thread_count,
            handle_count,
            uptime_secs: query_uptime_secs(),
            temperature_celsius,
            power_watts: None,
            frequency_ghz,
            base_frequency_ghz,
            context_switches_per_sec,
        }
    }

    fn sample_context_switches_per_sec(&mut self, elapsed_secs: f64) -> Option<u64> {
        let curr = query_system_context_switches()?;
        let rate = if elapsed_secs > 0.05 {
            self.prev_context_switches
                .map(|prev| (f64::from(curr.wrapping_sub(prev)) / elapsed_secs) as u64)
        } else {
            None
        };
        self.prev_context_switches = Some(curr);
        rate
    }

    fn collect_process_rows(
        &mut self,
        delta_wall_100ns: u64,
        elapsed_secs: f64,
        include_static_meta: bool,
        include_cmdline: bool,
    ) -> (Vec<ProcessRow>, ProcessAggregateTotals) {
        let raw_rows = match query_raw_processes(&mut self.proc_buf) {
            Ok(list) => list,
            Err(_) => return (Vec::new(), ProcessAggregateTotals::default()),
        };

        let logical_cores = self.topology.logical_cores.max(1);
        let single_core_spike_threshold = 85.0 / (logical_cores as f32);
        self.alive_keys.clear();
        self.next_proc_counters.clear();
        let mut totals = ProcessAggregateTotals::default();
        let mut rows = Vec::with_capacity(raw_rows.len());

        for raw in raw_rows {
            // Windows PID 0 ("System Idle Process") is a synthetic kernel accounting placeholder
            // whose kernel time tracks free/idle CPU cycles (`100% - total_cpu`), not an active
            // workload process. Exclude it from process rows and counts like Task Manager.
            if is_synthetic_idle_process(raw.pid, &raw.name) {
                continue;
            }
            totals.process_count = totals.process_count.saturating_add(1);
            totals.thread_count = totals.thread_count.saturating_add(raw.thread_count);
            totals.handle_count = totals.handle_count.saturating_add(raw.handle_count);

            let key = (raw.pid, raw.creation_time_100ns);
            self.alive_keys.insert(key);
            let curr_cpu = raw.kernel_time_100ns.saturating_add(raw.user_time_100ns);
            let (cpu_pct, read_bps, write_bps) = compute_proc_deltas(
                self.prev_proc_counters.get(&key).copied(),
                curr_cpu,
                raw.read_transfer_bytes,
                raw.write_transfer_bytes,
                delta_wall_100ns,
                elapsed_secs,
                logical_cores,
            );
            self.next_proc_counters.insert(
                key,
                PrevProcCounters {
                    cpu_100ns: curr_cpu,
                    read_bytes: raw.read_transfer_bytes,
                    write_bytes: raw.write_transfer_bytes,
                },
            );
            totals.disk_read_bps = totals.disk_read_bps.saturating_add(read_bps);
            totals.disk_write_bps = totals.disk_write_bps.saturating_add(write_bps);

            let meta = if include_static_meta {
                self.resolve_cached_meta(key, &raw, include_cmdline)
            } else {
                self.static_meta_cache
                    .get(&key)
                    .cloned()
                    .unwrap_or_default()
            };
            rows.push(build_process_row(
                raw,
                meta,
                cpu_pct,
                cpu_pct >= single_core_spike_threshold && cpu_pct >= 1.0,
                read_bps,
                write_bps,
            ));
        }

        std::mem::swap(&mut self.prev_proc_counters, &mut self.next_proc_counters);
        let alive = &self.alive_keys;
        self.static_meta_cache.retain(|k, _| alive.contains(k));
        (rows, totals)
    }

    fn resolve_cached_meta(
        &mut self,
        key: (u32, u64),
        raw: &RawProcessSample,
        include_cmdline: bool,
    ) -> ProcessStaticMeta {
        let needs_fetch = match self.static_meta_cache.get(&key) {
            None => true,
            Some(cached) => {
                include_cmdline
                    && !cached.cmdline_queried
                    && !cached.is_protected
                    && cached.access_level != crate::model::ProcessAccessLevel::Restricted
            }
        };
        if needs_fetch {
            let fetched = query_process_static_meta(raw.pid, &raw.name, include_cmdline);
            self.static_meta_cache.insert(key, fetched.clone());
            fetched
        } else {
            self.static_meta_cache
                .get(&key)
                .cloned()
                .unwrap_or_default()
        }
    }

    fn record_history(
        &mut self,
        cpu: &CpuMetrics,
        memory: &MemoryMetrics,
        gpu: &GpuMetrics,
        disk: &DiskMetrics,
        network: &crate::model::NetworkMetrics,
    ) {
        let disk_mbps = ((disk.read_bytes_per_sec.saturating_add(disk.write_bytes_per_sec)) as f64
            / (1024.0 * 1024.0)) as f32;
        let net_rx_kbps = (network.rx_bytes_per_sec as f64 / 1024.0) as f32;
        let net_tx_kbps = (network.tx_bytes_per_sec as f64 / 1024.0) as f32;
        self.history.push_sample(HistoryPoint {
            cpu_total: cpu.total_percent,
            cpu_kernel: cpu.kernel_percent,
            cpu_peak_core: cpu.peak_core_percent,
            memory_percent: memory.usage_percent,
            gpu_percent: gpu.usage_percent,
            disk_throughput_mbps: disk_mbps,
            net_rx_kbps,
            net_tx_kbps,
        });
    }
}

#[derive(Default)]
struct ProcessAggregateTotals {
    process_count: u32,
    thread_count: u32,
    handle_count: u32,
    disk_read_bps: u64,
    disk_write_bps: u64,
}

fn compute_proc_deltas(
    prev: Option<PrevProcCounters>,
    curr_cpu: u64,
    curr_read: u64,
    curr_write: u64,
    delta_wall_100ns: u64,
    elapsed_secs: f64,
    logical_cores: u32,
) -> (f32, u64, u64) {
    let Some(prev) = prev else {
        return (0.0, 0, 0);
    };
    let cpu_pct = compute_process_cpu_percent(
        curr_cpu.saturating_sub(prev.cpu_100ns),
        delta_wall_100ns,
        logical_cores,
    );
    let (read_bps, write_bps) = if elapsed_secs > 0.05 {
        let r = (curr_read.saturating_sub(prev.read_bytes) as f64 / elapsed_secs) as u64;
        let w = (curr_write.saturating_sub(prev.write_bytes) as f64 / elapsed_secs) as u64;
        (r, w)
    } else {
        (0, 0)
    };
    (cpu_pct, read_bps, write_bps)
}

fn build_process_row(
    raw: RawProcessSample,
    meta: ProcessStaticMeta,
    cpu_percent: f32,
    cpu_single_core_spike: bool,
    io_read_bytes_per_sec: u64,
    io_write_bytes_per_sec: u64,
) -> ProcessRow {
    let app_group_name = if meta.app_group_name.is_empty() {
        derive_app_group_name(&raw.name, meta.exe_path.as_deref())
    } else {
        meta.app_group_name
    };
    ProcessRow {
        pid: raw.pid,
        parent_pid: raw.parent_pid,
        name: raw.name,
        exe_path: meta.exe_path,
        command_line: meta.command_line,
        creation_time_100ns: raw.creation_time_100ns,
        cpu_percent,
        cpu_single_core_spike,
        working_set_bytes: raw.working_set_bytes,
        private_bytes: raw.private_bytes,
        io_read_bytes_per_sec,
        io_write_bytes_per_sec,
        io_read_total_bytes: raw.read_transfer_bytes,
        io_write_total_bytes: raw.write_transfer_bytes,
        thread_count: raw.thread_count,
        handle_count: raw.handle_count,
        session_id: raw.session_id,
        priority: meta.priority,
        is_eco_qos: meta.is_eco_qos,
        is_elevated: meta.is_elevated,
        is_protected: meta.is_protected,
        access_level: meta.access_level,
        governor_badge: None,
        gpu_percent: 0.0,
        gpu_vram_bytes: 0,
        gpu_engine: String::new(),
        net_recv_bps: 0,
        net_sent_bps: 0,
        io_priority: String::new(),
        app_group_name,
    }
}

fn estimate_disk_active_percent(read_bps: u64, write_bps: u64) -> f32 {
    let total_mbps = (read_bps.saturating_add(write_bps)) as f64 / (1024.0 * 1024.0);
    ((total_mbps / 500.0) * 100.0).clamp(0.0, 100.0) as f32
}

fn unix_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Pure function computing aggregate CPU%, kernel%, user%, peak logical core, and per-core samples.
///
/// Note: Windows `KernelTime` includes `IdleTime`, so active kernel ticks equal `d_kernel - d_idle`.
pub fn compute_core_loads(
    prev: &[RawCoreTimes],
    curr: &[RawCoreTimes],
    topology: &CpuTopology,
) -> (f32, f32, f32, u32, f32, Vec<CoreLoadSample>) {
    let count = prev.len().min(curr.len());
    if count == 0 {
        return (0.0, 0.0, 0.0, 0, 0.0, Vec::new());
    }

    let mut per_core = Vec::with_capacity(count);
    let mut sum_total = 0u128;
    let mut sum_kernel_active = 0u128;
    let mut sum_user = 0u128;
    let mut peak_idx = 0u32;
    let mut peak_pct = -1.0f32;

    for i in 0..count {
        let d_idle = curr[i].idle_100ns.saturating_sub(prev[i].idle_100ns);
        let d_kernel = curr[i].kernel_100ns.saturating_sub(prev[i].kernel_100ns);
        let d_user = curr[i].user_100ns.saturating_sub(prev[i].user_100ns);
        let d_total = d_kernel.saturating_add(d_user);
        let d_kernel_active = d_kernel.saturating_sub(d_idle);
        let d_active = d_kernel_active.saturating_add(d_user);

        let (usage_pct, kernel_pct) = if d_total > 0 {
            let u = ((d_active as f64 / d_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
            let k = ((d_kernel_active as f64 / d_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
            (u, k)
        } else {
            (0.0, 0.0)
        };

        if usage_pct > peak_pct {
            peak_pct = usage_pct;
            peak_idx = i as u32;
        }
        sum_total += u128::from(d_total);
        sum_kernel_active += u128::from(d_kernel_active);
        sum_user += u128::from(d_user);

        let kind = topology
            .core_kinds
            .get(i)
            .copied()
            .unwrap_or(CoreTopologyKind::Standard);
        per_core.push(CoreLoadSample {
            core_index: i as u32,
            usage_percent: usage_pct,
            kernel_percent: kernel_pct,
            topology: kind,
        });
    }

    let (total_pct, kernel_pct, user_pct) = if sum_total > 0 {
        let k = ((sum_kernel_active as f64 / sum_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        let u = ((sum_user as f64 / sum_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        let t = (k + u).clamp(0.0, 100.0);
        (t, k, u)
    } else {
        (0.0, 0.0, 0.0)
    };

    (
        total_pct,
        kernel_pct,
        user_pct,
        peak_idx,
        peak_pct.max(0.0),
        per_core,
    )
}

/// Returns `true` for the synthetic Windows kernel idle accounting placeholder (`PID 0` /
/// `"System Idle Process"`), whose accumulated kernel time represents free CPU capacity rather
/// than an active process load.
#[inline]
pub fn is_synthetic_idle_process(pid: u32, name: &str) -> bool {
    pid == 0
        || name.eq_ignore_ascii_case("System Idle Process")
        || name.eq_ignore_ascii_case("Idle")
}

/// Pure function computing single-process normalized CPU% (0.0..=100.0 across all logical cores).
#[inline]
pub fn compute_process_cpu_percent(
    delta_proc_100ns: u64,
    delta_wall_100ns: u64,
    logical_cores: u32,
) -> f32 {
    if delta_wall_100ns == 0 || logical_cores == 0 {
        return 0.0;
    }
    let denom = (delta_wall_100ns as f64) * f64::from(logical_cores);
    ((delta_proc_100ns as f64 / denom) * 100.0).clamp(0.0, 100.0) as f32
}

/// Builds a cycle-safe, orphan-safe flattened process tree from flat [`ProcessRow`] entries.
///
/// Guarantees every input row appears exactly once in the output even under PID reuse cycles
/// or missing parent PIDs, and pre-computes `descendant_pids` for tree termination.
pub fn build_process_tree(rows: &[ProcessRow]) -> Vec<ProcessTreeNode> {
    let n = rows.len();
    if n == 0 {
        return Vec::new();
    }

    let mut pid_to_idx: HashMap<u32, usize> = HashMap::with_capacity(n);
    for (idx, row) in rows.iter().enumerate() {
        pid_to_idx.entry(row.pid).or_insert(idx);
    }

    let mut parent_idx: Vec<Option<usize>> = vec![None; n];
    for (idx, row) in rows.iter().enumerate() {
        if row.parent_pid == 0 || row.parent_pid == row.pid {
            continue;
        }
        if let Some(&p_idx) = pid_to_idx.get(&row.parent_pid) {
            let parent = &rows[p_idx];
            // Reject parent links invalidated by PID reuse (parent created strictly after child).
            let reused = parent.creation_time_100ns > 0
                && row.creation_time_100ns > 0
                && parent.creation_time_100ns > row.creation_time_100ns;
            if !reused && p_idx != idx {
                parent_idx[idx] = Some(p_idx);
            }
        }
    }

    break_parent_cycles(&mut parent_idx);

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut roots: Vec<usize> = Vec::new();
    for (idx, p) in parent_idx.iter().enumerate() {
        match p {
            Some(p_idx) => children[*p_idx].push(idx),
            None => roots.push(idx),
        }
    }

    let mut out = Vec::with_capacity(n);
    let mut visited = vec![false; n];
    for root in roots {
        flatten_subtree(root, 0, rows, &children, &mut visited, &mut out);
    }
    // Defensive fallback in case any unvisited node remained.
    for idx in 0..n {
        if !visited[idx] {
            flatten_subtree(idx, 0, rows, &children, &mut visited, &mut out);
        }
    }
    out
}

fn break_parent_cycles(parent_idx: &mut [Option<usize>]) {
    let n = parent_idx.len();
    // 0 = unvisited, 1 = visiting, 2 = verified acyclic
    let mut state = vec![0u8; n];
    for start in 0..n {
        if state[start] != 0 {
            continue;
        }
        let mut path = Vec::new();
        let mut curr = Some(start);
        while let Some(node) = curr {
            if state[node] == 2 {
                break;
            }
            if state[node] == 1 {
                // Break cycle at the smallest index inside the cycle for determinism.
                if let Some(pos) = path.iter().position(|&x| x == node)
                    && let Some(&break_node) = path[pos..].iter().min()
                {
                    parent_idx[break_node] = None;
                }
                break;
            }
            state[node] = 1;
            path.push(node);
            curr = parent_idx[node];
        }
        for node in path {
            state[node] = 2;
        }
    }
}

fn flatten_subtree(
    idx: usize,
    depth: u16,
    rows: &[ProcessRow],
    children: &[Vec<usize>],
    visited: &mut [bool],
    out: &mut Vec<ProcessTreeNode>,
) -> Vec<u32> {
    if visited[idx] {
        return Vec::new();
    }
    visited[idx] = true;
    let out_pos = out.len();
    out.push(ProcessTreeNode {
        pid: rows[idx].pid,
        parent_pid: rows[idx].parent_pid,
        depth,
        row_index: idx,
        child_indices: children[idx].clone(),
        descendant_pids: Vec::new(),
    });

    let mut descendants = Vec::new();
    for &child in &children[idx] {
        if visited[child] {
            continue;
        }
        descendants.push(rows[child].pid);
        let sub = flatten_subtree(
            child,
            depth.saturating_add(1),
            rows,
            children,
            visited,
            out,
        );
        descendants.extend(sub);
    }
    out[out_pos].descendant_pids = descendants.clone();
    descendants
}

#[cfg(test)]
#[path = "tests/sampler.rs"]
mod tests;
