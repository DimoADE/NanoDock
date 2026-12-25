//! Pure UI data models and host action messages for NanoMonitor v2 (zero Win32 dependencies).

/// Primary 11-tab navigation model in the NanoMonitor v2 sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MonitorTab {
    #[default]
    Overview,
    Processes,
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
    Startup,
    Services,
    Ports,
    Governor,
}

impl MonitorTab {
    /// All 11 sidebar tabs in display order.
    pub const ALL: [Self; 11] = [
        Self::Overview,
        Self::Processes,
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Disk,
        Self::Network,
        Self::Startup,
        Self::Services,
        Self::Ports,
        Self::Governor,
    ];

    /// Stable zero-based tab index (`0..=10`).
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::Overview => 0,
            Self::Processes => 1,
            Self::Cpu => 2,
            Self::Memory => 3,
            Self::Gpu => 4,
            Self::Disk => 5,
            Self::Network => 6,
            Self::Startup => 7,
            Self::Services => 8,
            Self::Ports => 9,
            Self::Governor => 10,
        }
    }

    /// Converts a zero-based index back into a [`MonitorTab`].
    #[inline]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Overview),
            1 => Some(Self::Processes),
            2 => Some(Self::Cpu),
            3 => Some(Self::Memory),
            4 => Some(Self::Gpu),
            5 => Some(Self::Disk),
            6 => Some(Self::Network),
            7 => Some(Self::Startup),
            8 => Some(Self::Services),
            9 => Some(Self::Ports),
            10 => Some(Self::Governor),
            _ => None,
        }
    }

    /// Returns `true` for the 5 dedicated hardware device tabs (`Cpu`..`Network`)
    /// that show a collapsible right-hand telemetry drawer.
    #[inline]
    pub const fn is_device_tab(self) -> bool {
        matches!(
            self,
            Self::Cpu | Self::Memory | Self::Gpu | Self::Disk | Self::Network
        )
    }

    /// Returns `true` for `Processes` and the 5 hardware device tabs.
    #[inline]
    pub const fn is_process_like_tab(self) -> bool {
        matches!(self, Self::Processes) || self.is_device_tab()
    }

    /// Backwards-compatible alias for [`Self::is_device_tab`].
    #[inline]
    pub const fn is_resource_tab(self) -> bool {
        self.is_device_tab()
    }

    /// Default sort column when switching to this tab.
    #[inline]
    pub const fn default_sort_column(self) -> MonitorSortColumn {
        match self {
            Self::Overview | Self::Processes | Self::Cpu => MonitorSortColumn::Cpu,
            Self::Memory => MonitorSortColumn::Memory,
            Self::Gpu => MonitorSortColumn::Gpu,
            Self::Disk => MonitorSortColumn::DiskIo,
            Self::Network => MonitorSortColumn::NetworkIo,
            Self::Startup | Self::Services | Self::Ports | Self::Governor => {
                MonitorSortColumn::Cpu
            }
        }
    }

    /// Localized display label for this sidebar tab.
    #[inline]
    pub const fn label(self) -> super::strings::MonitorLabel {
        use super::strings::MonitorLabel;
        match self {
            Self::Overview => MonitorLabel::TabOverview,
            Self::Processes => MonitorLabel::TabProcesses,
            Self::Cpu => MonitorLabel::TabCpu,
            Self::Memory => MonitorLabel::TabMemory,
            Self::Gpu => MonitorLabel::TabGpu,
            Self::Disk => MonitorLabel::TabDisk,
            Self::Network => MonitorLabel::TabNetwork,
            Self::Startup => MonitorLabel::TabStartup,
            Self::Services => MonitorLabel::TabServices,
            Self::Ports => MonitorLabel::TabPorts,
            Self::Governor => MonitorLabel::TabGovernor,
        }
    }
}

/// Process list presentation mode on the `Processes` tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProcessViewMode {
    /// Collapse multi-process apps into expandable application group rows.
    #[default]
    Grouped,
    /// Flat virtualized list sorted by active column.
    Flat,
    /// Parent-child hierarchical process outline tree.
    Tree,
}

/// Quick filter chips above the `Processes` table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProcessFilterChip {
    #[default]
    All,
    AppsOnly,
    Heavy,
    EcoMode,
}

/// Status badge for Argus-style Task Manager takeover (IFEO + Ctrl+Shift+Esc hook).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TakeoverBadgeStatus {
    FullIfeo,
    HotkeyOnly,
    #[default]
    Inactive,
    TakenByOther(String),
}

/// Sortable columns in the process list / outline view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MonitorSortColumn {
    Name,
    Pid,
    #[default]
    Cpu,
    Memory,
    Gpu,
    DiskIo,
    NetworkIo,
    Threads,
    Status,
}

impl MonitorSortColumn {
    /// Column identifier string used by `MacTable` / `MacOutlineView`.
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Pid => "pid",
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Gpu => "gpu",
            Self::DiskIo => "disk_io",
            Self::NetworkIo => "network_io",
            Self::Threads => "threads",
            Self::Status => "status",
        }
    }

    /// Parses a `MacTable` column identifier back into a [`MonitorSortColumn`].
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "name" => Some(Self::Name),
            "pid" => Some(Self::Pid),
            "cpu" => Some(Self::Cpu),
            "memory" | "working_set" | "commit" => Some(Self::Memory),
            "gpu" | "vram" => Some(Self::Gpu),
            "disk_io" | "disk_read" | "disk_write" => Some(Self::DiskIo),
            "network_io" | "net_recv" | "net_sent" => Some(Self::NetworkIo),
            "threads" => Some(Self::Threads),
            "status" => Some(Self::Status),
            _ => None,
        }
    }
}

/// Sort ordering direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortDir {
    Asc,
    #[default]
    Desc,
}

impl SortDir {
    /// Toggles ascending / descending direction.
    #[inline]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

/// Effective query/control access level for a process under current privileges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MonitorAccessLevel {
    #[default]
    Full,
    Limited,
    Restricted,
}

/// Process scheduling priority class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MonitorPriority {
    Idle,
    BelowNormal,
    #[default]
    Normal,
    AboveNormal,
    High,
}

/// Quick CPU affinity presets for heterogeneous (P-Core / E-Core) or uniform topologies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AffinityPreset {
    #[default]
    All,
    PerformanceCores,
    EfficiencyCores,
}

/// Single process row view model projected from `shell-sysmon`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorProcessItem {
    pub pid: u32,
    pub parent_pid: u32,
    pub creation_time_100ns: u64,
    pub name: String,
    pub app_group: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub user_name: Option<String>,
    pub session_id: u32,
    pub cpu_percent: f32,
    pub memory_working_set_bytes: u64,
    pub memory_private_bytes: u64,
    pub gpu_percent: f32,
    pub gpu_vram_bytes: u64,
    pub gpu_engine: String,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub io_priority: String,
    pub net_recv_bps: u64,
    pub net_sent_bps: u64,
    pub threads: u32,
    pub handles: u32,
    pub eco_qos: bool,
    pub elevated: bool,
    pub suspended: bool,
    pub is_system: bool,
    pub is_protected: bool,
    pub is_self: bool,
    pub access: MonitorAccessLevel,
    pub priority: MonitorPriority,
    pub affinity_mask: Option<u64>,
    pub icon_key: Option<String>,
}

/// Per-logical-core utilization entry for P/E topology bars and per-core grids.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MonitorCoreLoad {
    pub index: u32,
    pub load_percent: f32,
    pub is_efficiency_core: bool,
}

/// Global memory pressure classification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MonitorMemoryPressure {
    #[default]
    Normal,
    Warning,
    Critical,
}

/// Read-only disk health, NVMe SMART, and per-drive throughput summary row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorDiskHealth {
    pub device_name: String,
    pub interface_name: String,
    pub temperature_c: Option<f32>,
    pub wear_percent: Option<u8>,
    pub healthy: bool,
    pub status_note: String,
    pub read_bps: u64,
    pub write_bps: u64,
    pub active_percent: f32,
    pub avg_latency_ms: f32,
}

/// Alias for [`MonitorDiskHealth`] representing a single monitored storage device.
pub type MonitorDiskItem = MonitorDiskHealth;

/// Network adapter summary row for the right-hand Network drawer and Overview card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorNicItem {
    pub name: String,
    pub ipv4: String,
    pub link_speed_label: String,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub connected: bool,
}

/// Startup application entry for the `Startup` management tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorStartupItem {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub command: String,
    pub source_label: String,
    pub impact_label: String,
    /// Boot impact severity (`0 = Low`, `1 = Mid`, `2 = High`).
    pub impact_level: u8,
    pub enabled: bool,
    pub can_toggle: bool,
}

/// Windows system service entry for the `Services` management tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorServiceItem {
    pub name: String,
    pub display_name: String,
    /// Lifecycle status slug (`"running"`, `"stopped"`, or `"pending"`).
    pub status: String,
    pub pid: u32,
    pub start_type: String,
    pub can_control: bool,
}

/// Global telemetry snapshot and 60-point sparkline series.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorSystemMetrics {
    pub cpu_model: String,
    pub cpu_total_percent: f32,
    pub cpu_kernel_percent: f32,
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub cpu_freq_ghz: Option<f32>,
    pub cpu_base_freq_ghz: Option<f32>,
    pub context_switches_per_sec: Option<u64>,
    pub peak_core_index: u32,
    pub peak_core_percent: f32,
    pub p_core_count: u32,
    pub e_core_count: u32,
    pub cores: Vec<MonitorCoreLoad>,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub mem_cached_bytes: u64,
    pub mem_compressed_bytes: u64,
    pub mem_committed_bytes: u64,
    pub mem_commit_limit_bytes: u64,
    pub mem_paged_pool_bytes: u64,
    pub mem_non_paged_pool_bytes: u64,
    pub mem_speed_mhz: Option<u32>,
    pub mem_pressure: MonitorMemoryPressure,
    pub gpu_name: String,
    pub gpu_percent: f32,
    pub gpu_engine_3d_percent: f32,
    pub gpu_engine_video_percent: f32,
    pub gpu_engine_copy_percent: f32,
    pub gpu_temp_c: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_vram_used_bytes: u64,
    pub gpu_vram_budget_bytes: u64,
    pub gpu_shared_vram_used_bytes: u64,
    pub gpu_shared_vram_budget_bytes: u64,
    pub gpu_driver_version: String,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub disk_health: Vec<MonitorDiskHealth>,
    pub net_recv_bps: u64,
    pub net_sent_bps: u64,
    pub net_adapter_summary: String,
    pub nics: Vec<MonitorNicItem>,
    pub total_power_w: Option<f32>,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub uptime_secs: u64,
    pub is_elevated: bool,
    pub cpu_history: Vec<f32>,
    pub cpu_kernel_history: Vec<f32>,
    pub mem_history: Vec<f32>,
    pub gpu_history: Vec<f32>,
    pub disk_read_history: Vec<f32>,
    pub disk_write_history: Vec<f32>,
    pub net_recv_history: Vec<f32>,
    pub net_sent_history: Vec<f32>,
}

/// Active TCP/UDP listening or connected port row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorPortItem {
    pub protocol: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: String,
    pub pid: u32,
    pub process_name: String,
    pub creation_time_100ns: u64,
    pub is_protected: bool,
}

/// Saved per-process resource governor rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorGovernorRule {
    pub process_name: String,
    pub action: String,
    pub affinity_mask: Option<u64>,
    pub enabled: bool,
}

/// Single in-memory governor evaluation / execution audit record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorGovernorAuditItem {
    pub timestamp_label: String,
    pub pid: u32,
    pub process_name: String,
    pub action_label: String,
    pub reason: String,
    pub dry_run: bool,
}

/// View projection of the Resource Governor subsystem.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorGovernorViewData {
    pub enabled: bool,
    pub dry_run: bool,
    pub cpu_threshold: u32,
    pub protect_foreground: bool,
    pub use_eco_qos: bool,
    pub managed_count: usize,
    pub rules: Vec<MonitorGovernorRule>,
    pub audit_log: Vec<MonitorGovernorAuditItem>,
}

/// Six tabs inside the deep process inspector utility panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MonitorInspectorTab {
    #[default]
    Overview,
    Threads,
    Handles,
    Modules,
    WaitChains,
    Rules,
}

impl MonitorInspectorTab {
    /// All 6 inspector tabs in display order.
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Threads,
        Self::Handles,
        Self::Modules,
        Self::WaitChains,
        Self::Rules,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdminAuthorization {
    pub enabled: bool,
    pub pending: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorAccess {
    #[default]
    Normal,
    Restricted,
    Authorizing,
    Cancelled,
    Failed,
    Elevated,
    Protected,
    Authorized,
    AuthorizationUnavailable,
    TargetChanged,
}

impl InspectorAccess {
    pub(super) fn can_authorize(self) -> bool {
        matches!(self, Self::Restricted | Self::Cancelled | Self::Failed | Self::AuthorizationUnavailable)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InspectorRequest {
    pub id: u64,
    pub pid: u32,
    pub creation_time_100ns: u64,
    pub elevated: bool,
}

/// Deep process inspector panel state and L2 telemetry snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorInspectorState {
    pub open: bool,
    pub loading: bool,
    pub tab: MonitorInspectorTab,
    pub pid: u32,
    pub creation_time_100ns: u64,
    pub process_name: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub access: InspectorAccess,
    pub pending_request: Option<InspectorRequest>,
    pub threads: Vec<(u32, i32, String)>,
    pub handles: Vec<(String, String)>,
    pub modules: Vec<(String, String, u64)>,
    pub memory_regions_summary: String,
    pub services: Vec<(String, String)>,
    pub wait_chains: Vec<(u32, String, bool)>,
    pub section_error: Option<String>,
    /// User-dragged `[x, y]` position inside the content overlay plane (`None` = default anchor).
    pub panel_pos: Option<[f32; 2]>,
    /// Panel `[x, y]` captured on drag start for delta accumulation.
    pub drag_origin: Option<[f32; 2]>,
}

/// Destructive action confirmation dialog state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorConfirmDialog {
    pub pid: u32,
    pub creation_time_100ns: u64,
    pub process_name: String,
    pub kill_tree: bool,
    pub child_count: usize,
}

/// Right-click context menu anchor & target process snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorContextMenuState {
    pub pid: u32,
    pub creation_time_100ns: u64,
    pub process_name: String,
    pub x_dip: f32,
    pub y_dip: f32,
    pub is_protected: bool,
    pub is_self: bool,
    pub eco_qos: bool,
    pub suspended: bool,
    pub has_exe_path: bool,
}

/// Actions emitted from NanoMonitor UI to the `shell-app` host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MonitorAction {
    SelectTab(MonitorTab),
    SetSampleIntervalMs(u32),
    SetTreeMode(bool),
    SetProcessViewMode(ProcessViewMode),
    SetHeatShading(bool),
    SetDeviceDrawerOpen(bool),
    SetShowSystemProcesses(bool),
    SetShowBottomCharts(bool),
    InspectProcess(InspectorRequest),
    CloseInspector,
    GracefulClose {
        pid: u32,
    },
    ForceQuitProcess {
        pid: u32,
        creation_time_100ns: u64,
    },
    ForceQuitProcessTree {
        root_pid: u32,
        creation_time_100ns: u64,
    },
    ToggleEcoQos {
        pid: u32,
        enabled: bool,
    },
    SetPriority {
        pid: u32,
        priority: MonitorPriority,
    },
    SetAffinityPreset {
        pid: u32,
        preset: AffinityPreset,
    },
    ToggleSuspend {
        pid: u32,
        suspend: bool,
    },
    EmptyWorkingSet {
        pid: u32,
    },
    RevealExecutable {
        exe_path: String,
    },
    ToggleStartupApp {
        id: String,
        enabled: bool,
    },
    StartService {
        name: String,
    },
    StopService {
        name: String,
    },
    SetIfeoTakeover(bool),
    SetAdminAuthorization(bool),
    SetCtrlShiftEscHook(bool),
    RestoreNativeTaskMgr,
    LaunchNativeTaskMgrBypass,
    AddOrUpdateRule(MonitorGovernorRule),
    RemoveRule(String),
    ToggleGovernorEnabled(bool),
    ToggleGovernorDryRun(bool),
    ExportGovernorAudit,
    OpenSettings,
    RequestRefresh,
}
