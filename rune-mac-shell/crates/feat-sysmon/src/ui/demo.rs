//! Realistic demo dataset for Studio specimens and offline Light / Dark / Reduce Transparency
//! snapshot verification.

use std::collections::HashSet;

use nano_i18n::UiLocale;

use super::model::{
    MonitorAccessLevel, MonitorCoreLoad, MonitorDiskHealth, MonitorGovernorAuditItem,
    MonitorGovernorRule, MonitorGovernorViewData, MonitorInspectorState, MonitorInspectorTab,
    MonitorMemoryPressure, MonitorNicItem, MonitorPortItem, MonitorPriority, MonitorProcessItem,
    MonitorServiceItem, MonitorStartupItem, MonitorSystemMetrics, ProcessViewMode,
    TakeoverBadgeStatus,
};
use super::state::NanoMonitorState;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

/// Builds a richly populated [`NanoMonitorState`] with 60-point histories, 16-core P/E topology
/// (single-core spike at 78%), 18 representative processes, 8 dev ports, and Dry-Run governor log.
pub fn demo_state(locale: UiLocale, dark: bool, reduce_transparency: bool) -> NanoMonitorState {
    let mut expanded_pids = HashSet::new();
    expanded_pids.insert(4120);
    expanded_pids.insert(5240);

    let mut expanded_groups = HashSet::new();
    expanded_groups.insert("Google Chrome".to_owned());

    NanoMonitorState {
        locale,
        dark,
        reduce_transparency,
        reduce_motion: false,
        tiled_sidebar: false,
        window_active: true,
        sample_interval_ms: 1000,
        paused: false,
        highlight_single_core_spike: true,
        confirm_before_kill: true,
        show_system_processes: true,
        show_bottom_charts: false,
        proc_view_mode: ProcessViewMode::Grouped,
        heat_shading: true,
        device_drawer_open: true,
        selected_pid: Some((4120, 1004)),
        expanded_pids,
        expanded_groups,
        metrics: demo_metrics(),
        processes: demo_processes(),
        ports: demo_ports(),
        startup_apps: demo_startup_apps(locale),
        services: demo_services(),
        governor: demo_governor(),
        inspector: demo_inspector(),
        takeover_status: TakeoverBadgeStatus::FullIfeo,
        ifeo_enabled: true,
        ctrl_shift_esc_hook_enabled: true,
        ..NanoMonitorState::default()
    }
}

fn demo_metrics() -> MonitorSystemMetrics {
    let cpu_history = build_wave_series(60, 26.0, 14.0, 0.24, 2.0, 92.0);
    let cpu_kernel_history = build_wave_series(60, 7.5, 4.2, 0.19, 1.0, 38.0);
    let mem_history = build_wave_series(60, 58.0, 5.5, 0.08, 45.0, 74.0);
    let gpu_history = build_wave_series(60, 21.0, 16.0, 0.28, 3.0, 82.0);
    let disk_read_history = build_wave_series(60, 18.0, 14.0, 0.34, 0.5, 95.0);
    let disk_write_history = build_wave_series(60, 9.0, 7.0, 0.27, 0.2, 55.0);
    let net_recv_history = build_wave_series(60, 14.0, 11.0, 0.31, 0.2, 85.0);
    let net_sent_history = build_wave_series(60, 3.8, 2.9, 0.22, 0.1, 28.0);

    let core_loads: [f32; 16] = [
        34.0, 28.0, 78.4, 41.0, 22.0, 31.0, 19.0, 25.0,
        14.0, 12.0, 18.0, 9.0, 16.0, 11.0, 20.0, 13.0,
    ];
    let cores: Vec<MonitorCoreLoad> = core_loads
        .iter()
        .enumerate()
        .map(|(i, &load)| MonitorCoreLoad {
            index: i as u32,
            load_percent: load,
            is_efficiency_core: i >= 8,
        })
        .collect();

    MonitorSystemMetrics {
        cpu_model: "Intel Core i7-14700K".to_owned(),
        cpu_total_percent: 31.6,
        cpu_kernel_percent: 8.4,
        cpu_temp_c: Some(61.0),
        cpu_power_w: Some(42.4),
        cpu_freq_ghz: Some(4.92),
        cpu_base_freq_ghz: Some(3.40),
        context_switches_per_sec: Some(48_200),
        peak_core_index: 2,
        peak_core_percent: 82.4,
        p_core_count: 8,
        e_core_count: 8,
        cores,
        mem_used_bytes: 18 * GIB + 640 * MIB,
        mem_total_bytes: 32 * GIB,
        mem_cached_bytes: 7 * GIB + 210 * MIB,
        mem_compressed_bytes: GIB + 410 * MIB,
        mem_committed_bytes: 21 * GIB + 900 * MIB,
        mem_commit_limit_bytes: 36 * GIB,
        mem_paged_pool_bytes: 812 * MIB,
        mem_non_paged_pool_bytes: 436 * MIB,
        mem_speed_mhz: Some(6000),
        mem_pressure: MonitorMemoryPressure::Normal,
        gpu_name: "NVIDIA GeForce RTX 5060".to_owned(),
        gpu_percent: 31.4,
        gpu_engine_3d_percent: 28.0,
        gpu_engine_video_percent: 14.2,
        gpu_engine_copy_percent: 5.8,
        gpu_temp_c: Some(52.0),
        gpu_power_w: Some(28.5),
        gpu_vram_used_bytes: 3 * GIB + 120 * MIB,
        gpu_vram_budget_bytes: 8 * GIB,
        gpu_shared_vram_used_bytes: 420 * MIB,
        gpu_shared_vram_budget_bytes: 16 * GIB,
        gpu_driver_version: "576.02".to_owned(),
        disk_read_bps: 92 * MIB + 410 * 1024,
        disk_write_bps: 26 * MIB + 820 * 1024,
        disk_health: vec![
            MonitorDiskHealth {
                device_name: "NVMe0 · Samsung 990 PRO 2TB".to_owned(),
                interface_name: "NVMe PCIe 4.0 x4".to_owned(),
                temperature_c: Some(44.0),
                wear_percent: Some(2),
                healthy: true,
                status_note: "OK".to_owned(),
                read_bps: 92 * MIB + 410 * 1024,
                write_bps: 26 * MIB + 820 * 1024,
                active_percent: 18.0,
                avg_latency_ms: 0.4,
            },
            MonitorDiskHealth {
                device_name: "NVMe1 · WD_BLACK SN850X 2TB".to_owned(),
                interface_name: "NVMe PCIe 4.0 x4".to_owned(),
                temperature_c: Some(39.0),
                wear_percent: Some(1),
                healthy: true,
                status_note: "OK".to_owned(),
                read_bps: 18 * MIB + 200 * 1024,
                write_bps: 4 * MIB + 100 * 1024,
                active_percent: 4.0,
                avg_latency_ms: 0.2,
            },
        ],
        net_recv_bps: 16 * MIB + 220 * 1024,
        net_sent_bps: 2 * MIB + 840 * 1024,
        net_adapter_summary: "Wi-Fi 6E · 2.4 Gbps".to_owned(),
        nics: vec![
            MonitorNicItem {
                name: "Wi-Fi 6E · Intel AX211".to_owned(),
                ipv4: "192.168.1.42".to_owned(),
                link_speed_label: "2.4 Gbps".to_owned(),
                rx_bps: 16 * MIB + 220 * 1024,
                tx_bps: 2 * MIB + 840 * 1024,
                total_rx_bytes: 4 * GIB + 280 * MIB,
                total_tx_bytes: 612 * MIB,
                connected: true,
            },
            MonitorNicItem {
                name: "Realtek 2.5GbE".to_owned(),
                ipv4: "—".to_owned(),
                link_speed_label: "—".to_owned(),
                rx_bps: 0,
                tx_bps: 0,
                total_rx_bytes: 0,
                total_tx_bytes: 0,
                connected: false,
            },
        ],
        total_power_w: Some(54.2),
        process_count: 246,
        thread_count: 3_418,
        handle_count: 112_840,
        uptime_secs: 2 * 86_400 + 7 * 3_600 + 42 * 60,
        is_elevated: false,
        cpu_history,
        cpu_kernel_history,
        mem_history,
        gpu_history,
        disk_read_history,
        disk_write_history,
        net_recv_history,
        net_sent_history,
    }
}

fn build_wave_series(
    len: usize,
    base: f32,
    amp: f32,
    freq: f32,
    min_v: f32,
    max_v: f32,
) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let t = i as f32;
            let wave = (t * freq).sin() * amp * 0.65 + (t * freq * 0.43 + 1.1).cos() * amp * 0.35;
            (base + wave).clamp(min_v, max_v)
        })
        .collect()
}

struct DemoProcSeed<'a> {
    pid: u32,
    ppid: u32,
    name: &'a str,
    cpu: f32,
    mem_mb: u64,
    gpu: f32,
    disk_r_kb: u64,
    disk_w_kb: u64,
    net_r_kb: u64,
    net_s_kb: u64,
    threads: u32,
    handles: u32,
    eco: bool,
    suspended: bool,
    is_sys: bool,
    protected: bool,
    is_self: bool,
    access: MonitorAccessLevel,
}

fn demo_app_group(name: &str, is_sys: bool) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("chrome") {
        "Google Chrome".to_owned()
    } else if lower == "code.exe" || lower == "rust-analyzer.exe" || lower == "node.exe" {
        "Visual Studio Code".to_owned()
    } else if lower == "shell-app.exe" {
        "NanoDock".to_owned()
    } else if is_sys {
        "Windows".to_owned()
    } else {
        name.trim_end_matches(".exe").to_owned()
    }
}

fn seed_to_item(seed: DemoProcSeed<'_>, idx: usize) -> MonitorProcessItem {
    let ws = seed.mem_mb * MIB;
    let priv_b = (ws as f64 * 0.84) as u64;
    let vram_b = if seed.gpu > 0.1 {
        ((seed.gpu as f64) * 96.0 * MIB as f64) as u64
    } else {
        0
    };
    let gpu_engine = if seed.gpu >= 5.0 {
        "3D + Video"
    } else if seed.gpu > 0.1 {
        "3D"
    } else {
        "—"
    };
    let io_priority = if seed.eco {
        "Low"
    } else if seed.disk_r_kb > 4000 {
        "High"
    } else {
        "Normal"
    };
    MonitorProcessItem {
        pid: seed.pid,
        parent_pid: seed.ppid,
        creation_time_100ns: 1000 + idx as u64,
        name: seed.name.to_owned(),
        app_group: demo_app_group(seed.name, seed.is_sys),
        exe_path: (!seed.is_sys).then(|| format!("C:\\Program Files\\{}\\{}", seed.name, seed.name)),
        command_line: (!seed.is_sys).then(|| format!("\"{}\" --active", seed.name)),
        user_name: Some(if seed.is_sys { "SYSTEM" } else { "NanoUser" }.to_owned()),
        session_id: if seed.is_sys { 0 } else { 1 },
        cpu_percent: seed.cpu,
        memory_working_set_bytes: ws,
        memory_private_bytes: priv_b,
        gpu_percent: seed.gpu,
        gpu_vram_bytes: vram_b,
        gpu_engine: gpu_engine.to_owned(),
        disk_read_bps: seed.disk_r_kb * 1024,
        disk_write_bps: seed.disk_w_kb * 1024,
        io_priority: io_priority.to_owned(),
        net_recv_bps: seed.net_r_kb * 1024,
        net_sent_bps: seed.net_s_kb * 1024,
        threads: seed.threads,
        handles: seed.handles,
        eco_qos: seed.eco,
        elevated: seed.is_sys,
        suspended: seed.suspended,
        is_system: seed.is_sys,
        is_protected: seed.protected,
        is_self: seed.is_self,
        access: seed.access,
        priority: if seed.eco {
            MonitorPriority::BelowNormal
        } else {
            MonitorPriority::Normal
        },
        affinity_mask: None,
        icon_key: None,
    }
}

fn demo_processes() -> Vec<MonitorProcessItem> {
    let full = MonitorAccessLevel::Full;
    let lim = MonitorAccessLevel::Limited;
    let res = MonitorAccessLevel::Restricted;
    let seeds = [
        DemoProcSeed { pid: 4, ppid: 0, name: "System", cpu: 1.8, mem_mb: 148, gpu: 0.0, disk_r_kb: 920, disk_w_kb: 1450, net_r_kb: 0, net_s_kb: 0, threads: 224, handles: 5820, eco: false, suspended: false, is_sys: true, protected: true, is_self: false, access: res },
        DemoProcSeed { pid: 812, ppid: 4, name: "csrss.exe", cpu: 0.6, mem_mb: 44, gpu: 0.2, disk_r_kb: 12, disk_w_kb: 8, net_r_kb: 0, net_s_kb: 0, threads: 18, handles: 910, eco: false, suspended: false, is_sys: true, protected: true, is_self: false, access: res },
        DemoProcSeed { pid: 1420, ppid: 812, name: "dwm.exe", cpu: 3.1, mem_mb: 312, gpu: 7.4, disk_r_kb: 24, disk_w_kb: 16, net_r_kb: 0, net_s_kb: 0, threads: 28, handles: 1420, eco: false, suspended: false, is_sys: true, protected: true, is_self: false, access: lim },
        DemoProcSeed { pid: 2210, ppid: 1420, name: "shell-app.exe", cpu: 2.4, mem_mb: 228, gpu: 4.1, disk_r_kb: 88, disk_w_kb: 42, net_r_kb: 12, net_s_kb: 8, threads: 34, handles: 1180, eco: false, suspended: false, is_sys: false, protected: false, is_self: true, access: full },
        DemoProcSeed { pid: 4120, ppid: 2210, name: "Code.exe", cpu: 11.4, mem_mb: 1420, gpu: 3.2, disk_r_kb: 4200, disk_w_kb: 1820, net_r_kb: 640, net_s_kb: 220, threads: 68, handles: 2840, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 4188, ppid: 4120, name: "rust-analyzer.exe", cpu: 18.6, mem_mb: 2380, gpu: 0.0, disk_r_kb: 9800, disk_w_kb: 1120, net_r_kb: 0, net_s_kb: 0, threads: 24, handles: 740, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 4215, ppid: 4120, name: "node.exe", cpu: 4.2, mem_mb: 486, gpu: 0.0, disk_r_kb: 1240, disk_w_kb: 620, net_r_kb: 1850, net_s_kb: 440, threads: 17, handles: 512, eco: true, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 4290, ppid: 4120, name: "cargo.exe", cpu: 6.5, mem_mb: 318, gpu: 0.0, disk_r_kb: 5400, disk_w_kb: 3200, net_r_kb: 920, net_s_kb: 140, threads: 16, handles: 430, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 5240, ppid: 1420, name: "chrome.exe", cpu: 8.9, mem_mb: 1940, gpu: 6.8, disk_r_kb: 1450, disk_w_kb: 980, net_r_kb: 8420, net_s_kb: 1120, threads: 54, handles: 3120, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 5294, ppid: 5240, name: "chrome.exe (Renderer)", cpu: 5.3, mem_mb: 890, gpu: 2.1, disk_r_kb: 180, disk_w_kb: 95, net_r_kb: 3120, net_s_kb: 310, threads: 21, handles: 690, eco: true, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 5318, ppid: 5240, name: "chrome.exe (GPU)", cpu: 2.7, mem_mb: 612, gpu: 5.4, disk_r_kb: 64, disk_w_kb: 40, net_r_kb: 0, net_s_kb: 0, threads: 19, handles: 880, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 6102, ppid: 1420, name: "Figma.exe", cpu: 3.4, mem_mb: 1120, gpu: 4.6, disk_r_kb: 410, disk_w_kb: 240, net_r_kb: 960, net_s_kb: 410, threads: 36, handles: 1290, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 6420, ppid: 1420, name: "postgres.exe", cpu: 1.9, mem_mb: 412, gpu: 0.0, disk_r_kb: 1620, disk_w_kb: 1280, net_r_kb: 380, net_s_kb: 290, threads: 14, handles: 610, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 6510, ppid: 1420, name: "redis-server.exe", cpu: 0.8, mem_mb: 128, gpu: 0.0, disk_r_kb: 95, disk_w_kb: 180, net_r_kb: 210, net_s_kb: 185, threads: 6, handles: 240, eco: true, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 7104, ppid: 1420, name: "WindowsTerminal.exe", cpu: 0.9, mem_mb: 196, gpu: 0.8, disk_r_kb: 45, disk_w_kb: 22, net_r_kb: 0, net_s_kb: 0, threads: 19, handles: 720, eco: false, suspended: false, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 7420, ppid: 1420, name: "SearchIndexer.exe", cpu: 2.1, mem_mb: 264, gpu: 0.0, disk_r_kb: 2480, disk_w_kb: 410, net_r_kb: 0, net_s_kb: 0, threads: 22, handles: 1140, eco: true, suspended: false, is_sys: true, protected: false, is_self: false, access: lim },
        DemoProcSeed { pid: 7850, ppid: 1420, name: "BlenderRender.exe", cpu: 0.0, mem_mb: 780, gpu: 0.0, disk_r_kb: 0, disk_w_kb: 0, net_r_kb: 0, net_s_kb: 0, threads: 32, handles: 510, eco: false, suspended: true, is_sys: false, protected: false, is_self: false, access: full },
        DemoProcSeed { pid: 8120, ppid: 4, name: "MsMpEng.exe", cpu: 1.5, mem_mb: 342, gpu: 0.0, disk_r_kb: 1120, disk_w_kb: 140, net_r_kb: 64, net_s_kb: 18, threads: 41, handles: 1960, eco: false, suspended: false, is_sys: true, protected: true, is_self: false, access: res },
    ];
    seeds
        .into_iter()
        .enumerate()
        .map(|(i, s)| seed_to_item(s, i))
        .collect()
}

fn demo_ports() -> Vec<MonitorPortItem> {
    vec![
        MonitorPortItem { protocol: "TCP".into(), local_addr: "127.0.0.1".into(), local_port: 3000, remote_addr: "0.0.0.0".into(), remote_port: 0, state: "LISTEN".into(), pid: 4215, process_name: "node.exe".into(), creation_time_100ns: 1006, is_protected: false },
        MonitorPortItem { protocol: "TCP".into(), local_addr: "127.0.0.1".into(), local_port: 5173, remote_addr: "0.0.0.0".into(), remote_port: 0, state: "LISTEN".into(), pid: 4215, process_name: "node.exe".into(), creation_time_100ns: 1006, is_protected: false },
        MonitorPortItem { protocol: "TCP".into(), local_addr: "0.0.0.0".into(), local_port: 8080, remote_addr: "0.0.0.0".into(), remote_port: 0, state: "LISTEN".into(), pid: 4290, process_name: "cargo.exe".into(), creation_time_100ns: 1007, is_protected: false },
        MonitorPortItem { protocol: "TCP".into(), local_addr: "127.0.0.1".into(), local_port: 5432, remote_addr: "0.0.0.0".into(), remote_port: 0, state: "LISTEN".into(), pid: 6420, process_name: "postgres.exe".into(), creation_time_100ns: 1012, is_protected: false },
        MonitorPortItem { protocol: "TCP".into(), local_addr: "127.0.0.1".into(), local_port: 6379, remote_addr: "0.0.0.0".into(), remote_port: 0, state: "LISTEN".into(), pid: 6510, process_name: "redis-server.exe".into(), creation_time_100ns: 1013, is_protected: false },
        MonitorPortItem { protocol: "TCP6".into(), local_addr: "::1".into(), local_port: 9229, remote_addr: "::".into(), remote_port: 0, state: "LISTEN".into(), pid: 4120, process_name: "Code.exe".into(), creation_time_100ns: 1004, is_protected: false },
        MonitorPortItem { protocol: "TCP".into(), local_addr: "192.168.1.42".into(), local_port: 54812, remote_addr: "140.82.114.4".into(), remote_port: 443, state: "ESTABLISHED".into(), pid: 5240, process_name: "chrome.exe".into(), creation_time_100ns: 1008, is_protected: false },
        MonitorPortItem { protocol: "UDP".into(), local_addr: "0.0.0.0".into(), local_port: 5353, remote_addr: "*".into(), remote_port: 0, state: "BOUND".into(), pid: 5240, process_name: "chrome.exe".into(), creation_time_100ns: 1008, is_protected: false },
    ]
}

fn demo_governor() -> MonitorGovernorViewData {
    MonitorGovernorViewData {
        enabled: true,
        dry_run: true,
        cpu_threshold: 80,
        protect_foreground: true,
        use_eco_qos: true,
        managed_count: 3,
        rules: vec![
            MonitorGovernorRule {
                process_name: "SearchIndexer.exe".into(),
                action: "eco_qos".into(),
                affinity_mask: Some(0xFF00),
                enabled: true,
            },
            MonitorGovernorRule {
                process_name: "chrome.exe".into(),
                action: "below_normal".into(),
                affinity_mask: None,
                enabled: true,
            },
            MonitorGovernorRule {
                process_name: "Code.exe".into(),
                action: "exempt".into(),
                affinity_mask: None,
                enabled: true,
            },
        ],
        audit_log: vec![
            MonitorGovernorAuditItem {
                timestamp_label: "14:22:08".into(),
                pid: 4188,
                process_name: "rust-analyzer.exe".into(),
                action_label: "EcoQoS".into(),
                reason: "CPU > 80% (6s sustained, background)".into(),
                dry_run: true,
            },
            MonitorGovernorAuditItem {
                timestamp_label: "14:21:41".into(),
                pid: 7420,
                process_name: "SearchIndexer.exe".into(),
                action_label: "EcoQoS + E-Cores".into(),
                reason: "Matched saved process rule".into(),
                dry_run: true,
            },
            MonitorGovernorAuditItem {
                timestamp_label: "14:19:12".into(),
                pid: 4120,
                process_name: "Code.exe".into(),
                action_label: "Exempt".into(),
                reason: "Foreground window shield active".into(),
                dry_run: true,
            },
        ],
    }
}

fn demo_inspector() -> MonitorInspectorState {
    MonitorInspectorState {
        open: false,
        loading: false,
        tab: MonitorInspectorTab::Overview,
        pid: 4120,
        creation_time_100ns: 1004,
        process_name: "Code.exe".into(),
        exe_path: Some("C:\\Program Files\\Microsoft VS Code\\Code.exe".into()),
        command_line: Some("\"Code.exe\" --folder-uri file:///workspace/NanoDock".into()),
        access: super::InspectorAccess::Restricted,
        pending_request: None,
        threads: vec![
            (12044, 8, "Running".into()),
            (12088, 8, "Wait:UserRequest".into()),
            (12116, 6, "Wait:EventPairLow".into()),
        ],
        handles: vec![
            ("File".into(), "\\Device\\HarddiskVolume3\\workspace\\NanoDock".into()),
            ("Mutant".into(), "\\Sessions\\1\\BaseNamedObjects\\VSCodeMutex".into()),
            ("Key".into(), "HKCU\\Software\\Microsoft\\VSCode".into()),
        ],
        modules: vec![
            ("Code.exe".into(), "C:\\Program Files\\Microsoft VS Code\\Code.exe".into(), 148 * MIB),
            ("ntdll.dll".into(), "C:\\Windows\\System32\\ntdll.dll".into(), 2 * MIB),
            ("d3d12.dll".into(), "C:\\Windows\\System32\\d3d12.dll".into(), 240 * 1024),
        ],
        memory_regions_summary: "Private 1.18 GB · Mapped 212 MB · Image 194 MB".into(),
        services: vec![("Winmgmt".into(), "Running".into())],
        wait_chains: vec![(12044, "Ready on CPU #2 (No blocking cycle)".into(), false)],
        section_error: None,
        panel_pos: None,
        drag_origin: None,
    }
}

fn demo_startup_apps(locale: UiLocale) -> Vec<MonitorStartupItem> {
    let (low, mid, high) = match locale {
        UiLocale::EnUs => ("Low", "Medium", "High"),
        UiLocale::ZhCn | UiLocale::ZhTw | UiLocale::ZhHk => ("低", "中", "高"),
    };
    vec![
        MonitorStartupItem {
            id: "hkcu:NanoDock".into(),
            name: "NanoDock Shell".into(),
            publisher: "NanoDock".into(),
            command: "shell-app.exe".into(),
            source_label: "HKCU Run".into(),
            impact_label: low.into(),
            impact_level: 0,
            enabled: true,
            can_toggle: true,
        },
        MonitorStartupItem {
            id: "hkcu:DockerDesktop".into(),
            name: "Docker Desktop".into(),
            publisher: "Docker Inc.".into(),
            command: "Docker Desktop.exe".into(),
            source_label: "HKCU Run".into(),
            impact_label: high.into(),
            impact_level: 2,
            enabled: false,
            can_toggle: true,
        },
        MonitorStartupItem {
            id: "hkcu:WeChat".into(),
            name: "WeChat".into(),
            publisher: "Tencent".into(),
            command: "WeChat.exe".into(),
            source_label: "HKCU Run".into(),
            impact_label: mid.into(),
            impact_level: 1,
            enabled: true,
            can_toggle: true,
        },
        MonitorStartupItem {
            id: "hklm:NvOverlay".into(),
            name: "NVIDIA App Overlay".into(),
            publisher: "NVIDIA Corp.".into(),
            command: "NVIDIA Overlay.exe".into(),
            source_label: "HKLM Run".into(),
            impact_label: mid.into(),
            impact_level: 1,
            enabled: true,
            can_toggle: false,
        },
    ]
}

fn demo_services() -> Vec<MonitorServiceItem> {
    vec![
        MonitorServiceItem {
            name: "WSearch".into(),
            display_name: "Windows Search".into(),
            status: "running".into(),
            pid: 7420,
            start_type: "Auto".into(),
            can_control: true,
        },
        MonitorServiceItem {
            name: "postgresql-16".into(),
            display_name: "PostgreSQL Database Server".into(),
            status: "running".into(),
            pid: 6420,
            start_type: "Auto".into(),
            can_control: true,
        },
        MonitorServiceItem {
            name: "Audiosrv".into(),
            display_name: "Windows Audio".into(),
            status: "running".into(),
            pid: 1744,
            start_type: "Auto".into(),
            can_control: true,
        },
        MonitorServiceItem {
            name: "Spooler".into(),
            display_name: "Print Spooler".into(),
            status: "stopped".into(),
            pid: 0,
            start_type: "Manual".into(),
            can_control: true,
        },
    ]
}
