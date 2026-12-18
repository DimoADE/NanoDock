//! Isolated Win32/NTDLL/DXGI/IP-Helper boundary for `shell-sysmon`.
//!
//! All `unsafe` FFI interactions are strictly confined to submodules under `sys/`.

pub mod control;
pub mod gpu_disk;
pub mod hardware;
pub mod inspect;
pub mod network;
pub mod process_query;
pub mod services;
pub mod startup;
pub mod thermal;

pub use control::{
    ControlError, ControlResult, close_process_windows, empty_target_working_set, resume_process,
    set_process_affinity, set_process_eco_qos, set_process_priority, suspend_process,
    terminate_process_safe, terminate_tree_safe,
};
pub use gpu_disk::GpuDiskProbe;
pub use hardware::{
    CpuThermalProbe, RawCoreTimes, query_cpu_base_frequency_ghz, query_cpu_current_frequency_ghz,
    query_cpu_topology, query_memory_metrics, query_per_core_times, query_system_context_switches,
    query_uptime_secs,
};
pub use inspect::inspect_process;
pub use network::{NetworkProbe, query_port_bindings};
pub use process_query::{
    ProcessStaticMeta, RawProcessSample, query_process_static_meta, query_raw_processes,
};
pub use services::{query_system_services, start_windows_service, stop_windows_service};
pub use startup::{query_startup_apps, set_startup_app_enabled};
pub use thermal::{NvmlThermalProbe, SystemThermalProbe, ThermalReading, ThermalSource};
