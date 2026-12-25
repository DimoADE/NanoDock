//! Pure low-allocation mappers projecting `shell-sysmon` telemetry, inspector, and Resource
//! Governor models into pure-UI `feat_sysmon::ui` structures.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use nano_config::{NanoMonitorPreferences, ProcessRuleAction};
use nano_i18n::UiLocale;
use shell_sysmon::{
    CoreTopologyKind, DiskHealthInfo, GovernorAuditEntry, GovernorDecisionKind,
    GovernorStateSnapshot, InspectorField, MemoryPressureLevel, NetworkAdapterSummary,
    PortBinding, ProcessAccessLevel, ProcessInspectorData, ProcessPriority, ProcessRow,
    StartupAppEntry, StartupImpact, StartupSource, SystemServiceRow, SystemSnapshot,
    WindowsServiceStatus, derive_app_group_name,
};
use shell_win32::is_protected_system_process;

use crate::ui::{
    InspectorAccess, MonitorAccessLevel, MonitorCoreLoad, MonitorDiskHealth,
    MonitorGovernorAuditItem, MonitorGovernorRule, MonitorGovernorViewData, MonitorInspectorState,
    MonitorInspectorTab, MonitorMemoryPressure, MonitorNicItem, MonitorPortItem, MonitorPriority,
    MonitorProcessItem, MonitorServiceItem, MonitorStartupItem, MonitorSystemMetrics, MonitorTab,
    format_bytes,
};

use super::bridge::SysmonPowerSample;

/// Converts persisted `NanoMonitorPreferences::default_tab` (`0..=10`) to a [`MonitorTab`].
#[inline]
pub fn tab_from_pref_index(idx: u32) -> MonitorTab {
    MonitorTab::from_index(idx as usize).unwrap_or(MonitorTab::Overview)
}

/// Parses an optional tab name or numeric index (`"overview"`, `"processes"`, `"cpu"`, ...,
/// or `"0".."10"`) into a [`MonitorTab`].
pub fn parse_monitor_tab(raw: &str) -> Option<MonitorTab> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(idx) = trimmed.parse::<usize>() {
        return MonitorTab::from_index(idx);
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "overview" | "dashboard" => Some(MonitorTab::Overview),
        "processes" | "process" | "all" => Some(MonitorTab::Processes),
        "cpu" => Some(MonitorTab::Cpu),
        "memory" | "mem" | "ram" => Some(MonitorTab::Memory),
        "gpu" => Some(MonitorTab::Gpu),
        "disk" | "storage" | "nvme" => Some(MonitorTab::Disk),
        "network" | "net" => Some(MonitorTab::Network),
        "startup" => Some(MonitorTab::Startup),
        "services" | "service" => Some(MonitorTab::Services),
        "ports" | "port" => Some(MonitorTab::Ports),
        "governor" => Some(MonitorTab::Governor),
        _ => None,
    }
}

/// Converts a [`ProcessRuleAction`] into the canonical slug used by `feat_sysmon::ui`.
#[inline]
pub const fn rule_action_to_slug(action: ProcessRuleAction) -> &'static str {
    match action {
        ProcessRuleAction::EcoQos => "eco_qos",
        ProcessRuleAction::BelowNormal => "below_normal",
        ProcessRuleAction::Idle => "idle",
        ProcessRuleAction::Normal => "normal",
        ProcessRuleAction::High => "high",
        ProcessRuleAction::AffinityOnly => "affinity_only",
        ProcessRuleAction::Exempt => "exempt",
    }
}

/// Parses a UI rule action slug back into a persisted [`ProcessRuleAction`].
pub fn slug_to_rule_action(slug: &str) -> ProcessRuleAction {
    let trimmed = slug.trim();
    if trimmed.eq_ignore_ascii_case("below_normal") {
        ProcessRuleAction::BelowNormal
    } else if trimmed.eq_ignore_ascii_case("idle") {
        ProcessRuleAction::Idle
    } else if trimmed.eq_ignore_ascii_case("normal") {
        ProcessRuleAction::Normal
    } else if trimmed.eq_ignore_ascii_case("high") {
        ProcessRuleAction::High
    } else if trimmed.eq_ignore_ascii_case("affinity_only") {
        ProcessRuleAction::AffinityOnly
    } else if trimmed.eq_ignore_ascii_case("exempt") {
        ProcessRuleAction::Exempt
    } else {
        ProcessRuleAction::EcoQos
    }
}

/// Maps UI [`MonitorPriority`] into `shell-sysmon` [`ProcessPriority`].
#[inline]
pub const fn monitor_priority_to_sysmon(priority: MonitorPriority) -> ProcessPriority {
    match priority {
        MonitorPriority::Idle => ProcessPriority::Idle,
        MonitorPriority::BelowNormal => ProcessPriority::BelowNormal,
        MonitorPriority::Normal => ProcessPriority::Normal,
        MonitorPriority::AboveNormal => ProcessPriority::AboveNormal,
        MonitorPriority::High => ProcessPriority::High,
    }
}

/// Maps a [`SystemSnapshot`], separate read/write disk history rings, and optional hardware
/// [`SysmonPowerSample`] into [`MonitorSystemMetrics`].
pub fn map_system_metrics(
    snapshot: &SystemSnapshot,
    is_elevated: bool,
    show_nvme_health: bool,
    disk_read_history: &VecDeque<f32>,
    disk_write_history: &VecDeque<f32>,
    power_sample: Option<SysmonPowerSample>,
) -> MonitorSystemMetrics {
    let (p_core_count, e_core_count) = count_topology_cores(&snapshot.cpu.topology);
    let cores = snapshot
        .cpu
        .per_core
        .iter()
        .map(|c| MonitorCoreLoad {
            index: c.core_index,
            load_percent: c.usage_percent,
            is_efficiency_core: c.topology == CoreTopologyKind::Efficiency,
        })
        .collect();
    let gpu_budget = if snapshot.gpu.dedicated_budget_bytes > 0 {
        snapshot.gpu.dedicated_budget_bytes
    } else {
        snapshot.gpu.dedicated_total_bytes
    };
    let disk_health = if show_nvme_health {
        map_disk_health_rows(&snapshot.disk.drives)
    } else {
        Vec::new()
    };
    let nics = map_nic_items(&snapshot.network.adapters);
    let cpu_power_w = snapshot
        .cpu
        .power_watts
        .or_else(|| power_sample.and_then(|p| p.cpu_w).map(|w| w as f32));
    let gpu_power_w = snapshot
        .gpu
        .power_watts
        .or_else(|| power_sample.and_then(|p| p.gpu_w).map(|w| w as f32));
    let total_power_w = power_sample
        .filter(|p| p.total_measured || p.total_w > 0.0)
        .map(|p| p.total_w as f32);

    MonitorSystemMetrics {
        cpu_model: snapshot.cpu.topology.model_name.clone(),
        cpu_total_percent: snapshot.cpu.total_percent,
        cpu_kernel_percent: snapshot.cpu.kernel_percent,
        cpu_temp_c: snapshot.cpu.temperature_celsius,
        cpu_power_w,
        cpu_freq_ghz: snapshot.cpu.frequency_ghz,
        cpu_base_freq_ghz: snapshot.cpu.base_frequency_ghz,
        context_switches_per_sec: snapshot.cpu.context_switches_per_sec,
        peak_core_index: snapshot.cpu.peak_core_index,
        peak_core_percent: snapshot.cpu.peak_core_percent,
        p_core_count,
        e_core_count,
        cores,
        mem_used_bytes: snapshot.memory.used_bytes,
        mem_total_bytes: snapshot.memory.total_bytes,
        mem_cached_bytes: snapshot.memory.cached_bytes,
        mem_compressed_bytes: snapshot.memory.compressed_bytes,
        mem_committed_bytes: snapshot.memory.commit_used_bytes,
        mem_commit_limit_bytes: snapshot.memory.commit_limit_bytes,
        mem_paged_pool_bytes: snapshot.memory.paged_pool_bytes,
        mem_non_paged_pool_bytes: snapshot.memory.non_paged_pool_bytes,
        mem_speed_mhz: snapshot.memory.speed_mhz,
        mem_pressure: map_memory_pressure(snapshot.memory.pressure),
        gpu_name: snapshot.gpu.adapter_name.clone(),
        gpu_percent: snapshot.gpu.usage_percent,
        gpu_engine_3d_percent: snapshot.gpu.engine_3d_percent,
        gpu_engine_video_percent: snapshot.gpu.engine_video_percent,
        gpu_engine_copy_percent: snapshot.gpu.engine_copy_percent,
        gpu_temp_c: snapshot.gpu.temperature_celsius,
        gpu_power_w,
        gpu_vram_used_bytes: snapshot.gpu.dedicated_used_bytes,
        gpu_vram_budget_bytes: gpu_budget,
        gpu_shared_vram_used_bytes: snapshot
            .gpu
            .shared_vram_used_bytes
            .max(snapshot.gpu.shared_used_bytes),
        gpu_shared_vram_budget_bytes: snapshot.gpu.shared_vram_budget_bytes,
        gpu_driver_version: snapshot.gpu.driver_version.clone(),
        disk_read_bps: snapshot.disk.read_bytes_per_sec,
        disk_write_bps: snapshot.disk.write_bytes_per_sec,
        disk_health,
        net_recv_bps: snapshot.network.rx_bytes_per_sec,
        net_sent_bps: snapshot.network.tx_bytes_per_sec,
        net_adapter_summary: summarize_network_adapters(&snapshot.network.adapters),
        nics,
        total_power_w,
        process_count: snapshot.cpu.process_count,
        thread_count: snapshot.cpu.thread_count,
        handle_count: snapshot.cpu.handle_count,
        uptime_secs: snapshot.cpu.uptime_secs,
        is_elevated,
        cpu_history: snapshot.history.cpu_total.iter().copied().collect(),
        cpu_kernel_history: snapshot.history.cpu_kernel.iter().copied().collect(),
        mem_history: snapshot.history.memory_percent.iter().copied().collect(),
        gpu_history: snapshot.history.gpu_percent.iter().copied().collect(),
        disk_read_history: disk_read_history.iter().copied().collect(),
        disk_write_history: disk_write_history.iter().copied().collect(),
        net_recv_history: snapshot.history.net_rx_kbps.iter().copied().collect(),
        net_sent_history: snapshot.history.net_tx_kbps.iter().copied().collect(),
    }
}

/// Projects `shell-sysmon` [`ProcessRow`] entries into pure UI [`MonitorProcessItem`] rows.
pub fn map_processes(
    rows: &[ProcessRow],
    self_pid: u32,
    suspended_pids: &HashSet<u32>,
) -> Vec<MonitorProcessItem> {
    let has_suspended = !suspended_pids.is_empty();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let is_protected = row.is_protected
            || row.pid <= 4
            || is_protected_system_process(row.exe_path.as_deref().map(Path::new));
        let is_self = row.pid == self_pid;
        let is_system = row.pid <= 4 || row.session_id == 0 || is_protected;
        let icon_key = row
            .exe_path
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(str::to_ascii_lowercase);
        let app_group = if row.app_group_name.is_empty() {
            derive_app_group_name(&row.name, row.exe_path.as_deref())
        } else {
            row.app_group_name.clone()
        };
        out.push(MonitorProcessItem {
            pid: row.pid,
            parent_pid: row.parent_pid,
            creation_time_100ns: row.creation_time_100ns,
            name: row.name.clone(),
            app_group,
            exe_path: row.exe_path.clone(),
            command_line: row.command_line.clone(),
            user_name: None,
            session_id: row.session_id,
            cpu_percent: row.cpu_percent,
            memory_working_set_bytes: row.working_set_bytes,
            memory_private_bytes: row.private_bytes,
            gpu_percent: row.gpu_percent,
            gpu_vram_bytes: row.gpu_vram_bytes,
            gpu_engine: row.gpu_engine.clone(),
            disk_read_bps: row.io_read_bytes_per_sec,
            disk_write_bps: row.io_write_bytes_per_sec,
            io_priority: row.io_priority.clone(),
            net_recv_bps: row.net_recv_bps,
            net_sent_bps: row.net_sent_bps,
            threads: row.thread_count,
            handles: row.handle_count,
            eco_qos: row.is_eco_qos,
            elevated: row.is_elevated.unwrap_or(false),
            suspended: has_suspended && suspended_pids.contains(&row.pid),
            is_system,
            is_protected,
            is_self,
            access: map_access_level(row.access_level),
            priority: map_priority(row.priority),
            affinity_mask: None,
            icon_key,
        });
    }
    out
}

/// Maps TCP/UDP [`PortBinding`] entries into UI [`MonitorPortItem`] rows enriched with
/// creation-time and protection flags from the current process list.
pub fn map_ports(
    ports: &[PortBinding],
    processes: &[MonitorProcessItem],
) -> Vec<MonitorPortItem> {
    if ports.is_empty() {
        return Vec::new();
    }
    let mut proc_meta: HashMap<u32, (u64, bool)> = HashMap::with_capacity(processes.len());
    for p in processes {
        proc_meta.insert(p.pid, (p.creation_time_100ns, p.is_protected || p.is_self));
    }
    let mut out = Vec::with_capacity(ports.len());
    for port in ports {
        let (creation_time_100ns, is_protected) = proc_meta
            .get(&port.pid)
            .copied()
            .unwrap_or((0, port.pid <= 4));
        out.push(MonitorPortItem {
            protocol: port.protocol.as_str().to_owned(),
            local_addr: port.local_addr.clone(),
            local_port: port.local_port,
            remote_addr: port.remote_addr.clone().unwrap_or_else(|| "*".to_owned()),
            remote_port: port.remote_port.unwrap_or(0),
            state: port.state.clone(),
            pid: port.pid,
            process_name: port.process_name.clone(),
            creation_time_100ns,
            is_protected,
        });
    }
    out
}

/// Projects persisted [`NanoMonitorPreferences`] and runtime [`GovernorStateSnapshot`] into
/// [`MonitorGovernorViewData`].
pub fn map_governor_view(
    prefs: &NanoMonitorPreferences,
    gov_snap: &GovernorStateSnapshot,
) -> MonitorGovernorViewData {
    let mut rules = Vec::with_capacity(prefs.app_rules.len());
    for r in &prefs.app_rules {
        rules.push(MonitorGovernorRule {
            process_name: r.process_name.clone(),
            action: rule_action_to_slug(r.action).to_owned(),
            affinity_mask: r.affinity_mask,
            enabled: r.enabled,
        });
    }
    let mut audit_log = Vec::with_capacity(gov_snap.recent_audit.len().min(120));
    for entry in gov_snap.recent_audit.iter().rev().take(120) {
        audit_log.push(map_audit_entry(entry));
    }
    MonitorGovernorViewData {
        enabled: prefs.governor_enabled,
        dry_run: prefs.governor_dry_run,
        cpu_threshold: prefs.governor_cpu_threshold,
        protect_foreground: prefs.governor_protect_foreground,
        use_eco_qos: prefs.governor_use_eco_qos,
        managed_count: gov_snap.active_managed_count,
        rules,
        audit_log,
    }
}

/// Maps an L2 [`ProcessInspectorData`] snapshot into [`MonitorInspectorState`], preserving the
/// currently selected [`MonitorInspectorTab`].
pub fn map_inspector_data(
    data: &ProcessInspectorData,
    active_tab: MonitorInspectorTab,
    locale: UiLocale,
) -> MonitorInspectorState {
    let threads = map_inspector_threads(&data.threads);
    let handles = map_inspector_handles(&data.handles);
    let modules = map_inspector_modules(&data.modules);
    let memory_regions_summary = summarize_memory_regions(&data.memory_regions);
    let services = map_inspector_services(&data.services);
    let wait_chains = map_inspector_wait_chains(&data.wait_chain, data.is_deadlocked);

    let any_denied = matches!(data.threads, InspectorField::AccessDenied)
        || matches!(data.modules, InspectorField::AccessDenied)
        || matches!(data.handles, InspectorField::AccessDenied)
        || matches!(data.services, InspectorField::AccessDenied)
        || matches!(data.wait_chain, InspectorField::AccessDenied)
        || matches!(data.memory_regions, InspectorField::AccessDenied);
    let any_timeout = matches!(data.threads, InspectorField::Timeout)
        || matches!(data.modules, InspectorField::Timeout)
        || matches!(data.handles, InspectorField::Timeout)
        || matches!(data.memory_regions, InspectorField::Timeout)
        || matches!(data.services, InspectorField::Timeout)
        || matches!(data.wait_chain, InspectorField::Timeout);
    let missing_meta = data.access_level == ProcessAccessLevel::Restricted
        && data.exe_path.is_none()
        && !matches!(data.threads, InspectorField::Timeout);

    MonitorInspectorState {
        open: true,
        loading: false,
        tab: active_tab,
        pid: data.pid,
        creation_time_100ns: data.creation_time_100ns,
        process_name: data.name.clone(),
        exe_path: data.exe_path.clone(),
        command_line: data.command_line.clone(),
        access: if any_denied || missing_meta {
            InspectorAccess::Restricted
        } else {
            InspectorAccess::Normal
        },
        pending_request: None,
        threads,
        handles,
        modules,
        memory_regions_summary,
        services,
        wait_chains,
        section_error: any_timeout.then(|| match locale {
            UiLocale::EnUs => {
                "Some diagnostic sections timed out within the 800 ms budget.".to_owned()
            }
            UiLocale::ZhTw | UiLocale::ZhHk => {
                "部分診斷項目在 800 ms 逾時預算內未完成。".to_owned()
            }
            UiLocale::ZhCn => "部分诊断项目在 800 ms 超时预算内未完成。".to_owned(),
        }),
        panel_pos: None,
        drag_origin: None,
    }
}

fn map_inspector_threads(
    field: &InspectorField<Vec<shell_sysmon::ThreadInfo>>,
) -> Vec<(u32, i32, String)> {
    field
        .as_ok()
        .map(|list| {
            list.iter()
                .map(|t| {
                    let st = if t.wait_reason.is_empty() {
                        t.state.clone()
                    } else {
                        format!("{} ({})", t.state, t.wait_reason)
                    };
                    (t.tid, t.base_priority, st)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn map_inspector_handles(
    field: &InspectorField<Vec<shell_sysmon::HandleInfo>>,
) -> Vec<(String, String)> {
    field
        .as_ok()
        .map(|list| {
            list.iter()
                .map(|h| {
                    let name = if h.object_name.is_empty() {
                        format!("0x{:X}", h.handle_value)
                    } else {
                        h.object_name.clone()
                    };
                    (h.type_name.clone(), name)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn map_inspector_modules(
    field: &InspectorField<Vec<shell_sysmon::ModuleInfo>>,
) -> Vec<(String, String, u64)> {
    field
        .as_ok()
        .map(|list| {
            list.iter()
                .map(|m| (m.name.clone(), m.path.clone(), m.size_bytes))
                .collect()
        })
        .unwrap_or_default()
}

fn map_inspector_services(
    field: &InspectorField<Vec<shell_sysmon::ServiceInfo>>,
) -> Vec<(String, String)> {
    field
        .as_ok()
        .map(|list| {
            list.iter()
                .map(|svc| {
                    let label = if svc.display_name.is_empty() {
                        svc.name.clone()
                    } else {
                        svc.display_name.clone()
                    };
                    (label, svc.state.clone())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn map_inspector_wait_chains(
    field: &InspectorField<Vec<shell_sysmon::WaitChainNode>>,
    is_deadlocked: bool,
) -> Vec<(u32, String, bool)> {
    field
        .as_ok()
        .map(|list| {
            list.iter()
                .map(|n| {
                    let desc = if n.object_name.is_empty() {
                        format!("{} · {}", n.object_type, n.object_status)
                    } else {
                        format!("{} · {} · {}", n.object_type, n.object_status, n.object_name)
                    };
                    (n.tid, desc, is_deadlocked)
                })
                .collect()
        })
        .unwrap_or_default()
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

fn map_memory_pressure(p: MemoryPressureLevel) -> MonitorMemoryPressure {
    match p {
        MemoryPressureLevel::Normal => MonitorMemoryPressure::Normal,
        MemoryPressureLevel::Warning => MonitorMemoryPressure::Warning,
        MemoryPressureLevel::Critical => MonitorMemoryPressure::Critical,
    }
}

fn map_access_level(a: ProcessAccessLevel) -> MonitorAccessLevel {
    match a {
        ProcessAccessLevel::Full => MonitorAccessLevel::Full,
        ProcessAccessLevel::Limited => MonitorAccessLevel::Limited,
        ProcessAccessLevel::Restricted => MonitorAccessLevel::Restricted,
    }
}

fn map_priority(p: ProcessPriority) -> MonitorPriority {
    match p {
        ProcessPriority::Idle => MonitorPriority::Idle,
        ProcessPriority::BelowNormal => MonitorPriority::BelowNormal,
        ProcessPriority::Normal | ProcessPriority::Unknown => MonitorPriority::Normal,
        ProcessPriority::AboveNormal => MonitorPriority::AboveNormal,
        ProcessPriority::High | ProcessPriority::Realtime => MonitorPriority::High,
    }
}

fn map_disk_health_rows(drives: &[DiskHealthInfo]) -> Vec<MonitorDiskHealth> {
    let mut out = Vec::with_capacity(drives.len());
    for d in drives.iter().filter(|d| d.accessible) {
        let device_name = if d.model.is_empty() {
            format!("NVMe{}", d.drive_index)
        } else {
            format!("NVMe{} · {}", d.drive_index, d.model)
        };
        let healthy = d.health_status.eq_ignore_ascii_case("healthy")
            || d.health_status.eq_ignore_ascii_case("ok")
            || d.media_errors.unwrap_or(0) == 0;
        out.push(MonitorDiskHealth {
            device_name,
            interface_name: d.interface_name.clone(),
            temperature_c: d.temperature_celsius.map(|t| t as f32),
            wear_percent: d.available_spare_percent.map(|s| 100u8.saturating_sub(s)),
            healthy,
            status_note: d.note.clone().unwrap_or_else(|| d.health_status.clone()),
            read_bps: d.read_bytes_per_sec,
            write_bps: d.write_bytes_per_sec,
            active_percent: d.active_percent,
            avg_latency_ms: d.avg_latency_ms,
        });
    }
    out
}

fn summarize_network_adapters(adapters: &[NetworkAdapterSummary]) -> String {
    let Some(primary) = adapters
        .iter()
        .find(|a| a.is_up && (a.rx_bytes_per_sec > 0 || a.tx_bytes_per_sec > 0))
        .or_else(|| adapters.iter().find(|a| a.is_up))
        .or_else(|| adapters.first())
    else {
        return String::new();
    };
    if primary.link_speed_bps >= 1_000_000_000 {
        let gbps = primary.link_speed_bps as f64 / 1_000_000_000.0;
        format!("{} · {:.1} Gbps", primary.name, gbps)
    } else if primary.link_speed_bps >= 1_000_000 {
        let mbps = primary.link_speed_bps / 1_000_000;
        format!("{} · {mbps} Mbps", primary.name)
    } else {
        primary.name.clone()
    }
}

fn summarize_memory_regions(field: &InspectorField<Vec<shell_sysmon::MemoryRegionInfo>>) -> String {
    let Some(regions) = field.as_ok() else {
        return String::new();
    };
    let mut priv_bytes = 0u64;
    let mut mapped_bytes = 0u64;
    let mut image_bytes = 0u64;
    for r in regions {
        match r.region_type.as_str() {
            "Private" => priv_bytes = priv_bytes.saturating_add(r.region_size),
            "Mapped" => mapped_bytes = mapped_bytes.saturating_add(r.region_size),
            "Image" => image_bytes = image_bytes.saturating_add(r.region_size),
            _ => {}
        }
    }
    format!(
        "Private {} · Mapped {} · Image {}",
        format_bytes(priv_bytes),
        format_bytes(mapped_bytes),
        format_bytes(image_bytes)
    )
}

fn map_audit_entry(entry: &GovernorAuditEntry) -> MonitorGovernorAuditItem {
    let secs = (entry.timestamp_ms / 1000) % 86_400;
    let hh = secs / 3600;
    let mm = (secs % 3600) / 60;
    let ss = secs % 60;
    let action_label = match entry.kind {
        GovernorDecisionKind::ThrottleEcoQos => "EcoQoS",
        GovernorDecisionKind::LowerPriority => "BelowNormal",
        GovernorDecisionKind::SetAffinity => "Affinity",
        GovernorDecisionKind::Restore => "Restore",
        GovernorDecisionKind::DryRunWouldAct => "Dry-Run",
    };
    MonitorGovernorAuditItem {
        timestamp_label: format!("{hh:02}:{mm:02}:{ss:02}"),
        pid: entry.pid,
        process_name: entry.process_name.clone(),
        action_label: action_label.to_owned(),
        reason: entry.reason.clone(),
        dry_run: entry.dry_run,
    }
}

/// Projects Windows startup entries into pure UI [`MonitorStartupItem`] rows.
pub fn map_startup_apps(entries: &[StartupAppEntry], locale: UiLocale) -> Vec<MonitorStartupItem> {
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let source_label = match e.source {
            StartupSource::CurrentUserRun => "HKCU Run",
            StartupSource::LocalMachineRun => "HKLM Run",
            StartupSource::StartupFolder => match locale {
                UiLocale::EnUs => "Startup Folder",
                UiLocale::ZhTw | UiLocale::ZhHk => "啟動資料夾",
                UiLocale::ZhCn => "启动文件夹",
            },
        };
        let (impact_label, impact_level) = match e.impact {
            StartupImpact::High => (
                match locale {
                    UiLocale::EnUs => "High",
                    UiLocale::ZhTw | UiLocale::ZhHk => "高",
                    UiLocale::ZhCn => "高",
                },
                2,
            ),
            StartupImpact::Medium => (
                match locale {
                    UiLocale::EnUs => "Medium",
                    UiLocale::ZhTw | UiLocale::ZhHk => "中",
                    UiLocale::ZhCn => "中",
                },
                1,
            ),
            StartupImpact::Low | StartupImpact::Unknown => (
                match locale {
                    UiLocale::EnUs => "Low",
                    UiLocale::ZhTw | UiLocale::ZhHk => "低",
                    UiLocale::ZhCn => "低",
                },
                0,
            ),
        };
        out.push(MonitorStartupItem {
            id: e.id.clone(),
            name: e.name.clone(),
            publisher: e.publisher.clone(),
            command: e.command.clone(),
            source_label: source_label.to_owned(),
            impact_label: impact_label.to_owned(),
            impact_level,
            enabled: e.enabled,
            can_toggle: e.can_toggle,
        });
    }
    out
}

/// Projects Windows SCM services into pure UI [`MonitorServiceItem`] rows.
pub fn map_system_services(rows: &[SystemServiceRow]) -> Vec<MonitorServiceItem> {
    let mut out = Vec::with_capacity(rows.len());
    for svc in rows {
        let status = match svc.status {
            WindowsServiceStatus::Running => "running",
            WindowsServiceStatus::Stopped => "stopped",
            WindowsServiceStatus::Starting
            | WindowsServiceStatus::Stopping
            | WindowsServiceStatus::Paused
            | WindowsServiceStatus::Unknown => "pending",
        };
        out.push(MonitorServiceItem {
            name: svc.name.clone(),
            display_name: svc.display_name.clone(),
            status: status.to_owned(),
            pid: svc.pid,
            start_type: svc.start_type.clone(),
            can_control: svc.can_control,
        });
    }
    out
}

fn map_nic_items(adapters: &[NetworkAdapterSummary]) -> Vec<MonitorNicItem> {
    let mut out = Vec::with_capacity(adapters.len());
    for a in adapters {
        let link_speed_label = if a.link_speed_bps >= 1_000_000_000 {
            format!("{:.1} Gbps", a.link_speed_bps as f64 / 1_000_000_000.0)
        } else if a.link_speed_mbps > 0 {
            format!("{} Mbps", a.link_speed_mbps)
        } else if a.link_speed_bps >= 1_000_000 {
            format!("{} Mbps", a.link_speed_bps / 1_000_000)
        } else {
            String::new()
        };
        out.push(MonitorNicItem {
            name: a.name.clone(),
            ipv4: a.ipv4.clone(),
            link_speed_label,
            rx_bps: a.rx_bytes_per_sec,
            tx_bps: a.tx_bytes_per_sec,
            total_rx_bytes: a.total_rx_bytes,
            total_tx_bytes: a.total_tx_bytes,
            connected: a.is_up || a.is_connected,
        });
    }
    out
}
