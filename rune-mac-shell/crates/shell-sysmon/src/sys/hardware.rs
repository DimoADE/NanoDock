//! CPU P/E topology detection, per-core performance counters, frequency/thermal/context-switch
//! telemetry, and physical/commit/kernel-pool memory metrics.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::OnceLock;

use shell_win32::{get_about_pc_summary, nt_query_system_information};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx,
    MEMORYSTATUSEX, RelationProcessorCore, SYSTEM_INFO, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::core::w;
use windows_registry::LOCAL_MACHINE;

use crate::model::{CoreTopologyKind, CpuTopology, MemoryMetrics, MemoryPressureLevel};

const SYSTEM_PERFORMANCE_INFORMATION_CLASS: u32 = 2;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS: u32 = 8;
const SYSTEM_PERF_CONTEXT_SWITCHES_OFFSET: usize = 296;
const CPU_REG_SUBKEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

#[repr(C)]
#[derive(Clone, Copy)]
struct SystemProcessorPerformanceInformation {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
    _reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[derive(Debug, Clone)]
struct CpuRegistryMeta {
    processor_name: Option<String>,
    base_frequency_ghz: Option<f32>,
}

/// Raw cumulative per-logical-core CPU times in 100ns ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawCoreTimes {
    pub idle_100ns: u64,
    pub kernel_100ns: u64,
    pub user_100ns: u64,
}

static CACHED_CPU_TOPOLOGY: OnceLock<CpuTopology> = OnceLock::new();
static CACHED_CPU_REG_META: OnceLock<CpuRegistryMeta> = OnceLock::new();

/// Queries and caches static CPU core topology, including hybrid P-Core / E-Core masks.
pub fn query_cpu_topology() -> CpuTopology {
    CACHED_CPU_TOPOLOGY
        .get_or_init(detect_cpu_topology_once)
        .clone()
}

/// Returns cached nominal CPU base frequency in GHz read from HKLM CentralProcessor\0 `~MHz`.
pub fn query_cpu_base_frequency_ghz() -> Option<f32> {
    CACHED_CPU_REG_META
        .get_or_init(read_cpu_registry_meta)
        .base_frequency_ghz
}

/// Queries live average CPU frequency in GHz via `CallNtPowerInformation(ProcessorInformation)`,
/// falling back to the registry nominal base frequency when unavailable.
pub fn query_cpu_current_frequency_ghz(logical_cores: u32) -> Option<f32> {
    const STACK_MAX_CORES: usize = 64;
    let count = logical_cores.max(1) as usize;
    let mut stack_buf = [ProcessorPowerInformation::default(); STACK_MAX_CORES];
    let mut heap_buf: Vec<ProcessorPowerInformation>;
    let infos: &mut [ProcessorPowerInformation] = if count <= STACK_MAX_CORES {
        &mut stack_buf[..count]
    } else {
        heap_buf = vec![ProcessorPowerInformation::default(); count];
        &mut heap_buf[..count]
    };
    let byte_len = (count * size_of::<ProcessorPowerInformation>()) as u32;
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(infos.as_mut_ptr().cast::<c_void>()),
            byte_len,
        )
    };
    if status.0 == 0 {
        let mut sum_mhz = 0u64;
        let mut valid = 0u64;
        for item in infos.iter() {
            if item.current_mhz > 0 {
                sum_mhz = sum_mhz.saturating_add(u64::from(item.current_mhz));
                valid += 1;
            }
        }
        if valid > 0 {
            return Some((sum_mhz as f64 / valid as f64 / 1000.0) as f32);
        }
    }
    query_cpu_base_frequency_ghz()
}

/// Queries cumulative system-wide context switch count via `NtQuerySystemInformation(2)`.
pub fn query_system_context_switches() -> Option<u32> {
    thread_local! {
        static PERF_BUF: RefCell<Vec<u8>> = RefCell::new(vec![0u8; 512]);
    }
    PERF_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        if buf.len() < 512 {
            buf.resize(512, 0);
        }
        let written = nt_query_system_information(SYSTEM_PERFORMANCE_INFORMATION_CLASS, &mut buf).ok()?;
        let end = SYSTEM_PERF_CONTEXT_SWITCHES_OFFSET + size_of::<u32>();
        if written < end || buf.len() < end {
            return None;
        }
        let raw = unsafe {
            std::ptr::read_unaligned(
                buf.as_ptr()
                    .add(SYSTEM_PERF_CONTEXT_SWITCHES_OFFSET)
                    .cast::<u32>(),
            )
        };
        Some(raw)
    })
}

const THERMAL_PDH_MIN_INTERVAL: std::time::Duration = std::time::Duration::from_millis(900);

/// Capability-cached PDH thermal zone probe (`\Thermal Zone Information(*)\Temperature`).
/// Permanently caches unsupported systems on first failure to guarantee zero retry overhead.
pub struct CpuThermalProbe {
    state: ThermalProbeState,
    last_collect: Option<std::time::Instant>,
    cached_celsius: Option<f32>,
}

enum ThermalProbeState {
    Uninitialized,
    Supported {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    },
    Unsupported,
}

// SAFETY: `CpuThermalProbe` is owned exclusively by a single `SysmonSampler` and only accessed
// through `&mut self`; PDH query handles are process-global opaque handles safe to move across threads.
unsafe impl Send for CpuThermalProbe {}

impl Default for CpuThermalProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CpuThermalProbe {
    fn drop(&mut self) {
        if let ThermalProbeState::Supported { query, .. } = self.state
            && !query.is_invalid()
        {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
        }
    }
}

impl CpuThermalProbe {
    pub fn new() -> Self {
        Self {
            state: ThermalProbeState::Uninitialized,
            last_collect: None,
            cached_celsius: None,
        }
    }

    /// Samples the hottest valid ACPI thermal zone in Celsius (`15.0..=115.0`).
    pub fn sample_celsius(&mut self) -> Option<f32> {
        if matches!(self.state, ThermalProbeState::Uninitialized) {
            self.state = init_thermal_pdh_query();
        }
        let ThermalProbeState::Supported { query, counter } = self.state else {
            return None;
        };
        let now = std::time::Instant::now();
        if self
            .last_collect
            .is_some_and(|prev| now.duration_since(prev) < THERMAL_PDH_MIN_INTERVAL)
        {
            return self.cached_celsius;
        }
        self.last_collect = Some(now);
        if unsafe { PdhCollectQueryData(query) } == ERROR_SUCCESS.0 {
            self.cached_celsius = read_thermal_counter_celsius(counter);
        }
        self.cached_celsius
    }
}

fn init_thermal_pdh_query() -> ThermalProbeState {
    let mut query = PDH_HQUERY::default();
    if unsafe { PdhOpenQueryW(None, 0, &mut query) } != ERROR_SUCCESS.0 {
        return ThermalProbeState::Unsupported;
    }
    let mut counter = PDH_HCOUNTER::default();
    let add_status = unsafe {
        PdhAddEnglishCounterW(
            query,
            w!(r"\Thermal Zone Information(*)\Temperature"),
            0,
            &mut counter,
        )
    };
    if add_status != ERROR_SUCCESS.0 || unsafe { PdhCollectQueryData(query) } != ERROR_SUCCESS.0 {
        unsafe {
            let _ = PdhCloseQuery(query);
        }
        return ThermalProbeState::Unsupported;
    }
    ThermalProbeState::Supported { query, counter }
}

fn read_thermal_counter_celsius(counter: PDH_HCOUNTER) -> Option<f32> {
    let mut buf_size = 0u32;
    let mut item_count = 0u32;
    let first = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            None,
        )
    };
    if first != PDH_MORE_DATA || buf_size == 0 {
        return None;
    }
    let mut raw = vec![0u8; buf_size as usize + 128];
    let mut actual_size = raw.len() as u32;
    let second = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut actual_size,
            &mut item_count,
            Some(raw.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>()),
        )
    };
    if second != ERROR_SUCCESS.0 || item_count == 0 {
        return None;
    }
    let items = unsafe {
        std::slice::from_raw_parts(
            raw.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            item_count as usize,
        )
    };
    let mut hottest: Option<f32> = None;
    for item in items {
        if item.FmtValue.CStatus != 0 {
            continue;
        }
        let kelvin = unsafe { item.FmtValue.Anonymous.doubleValue };
        if let Some(c) = kelvin_to_valid_celsius(kelvin) {
            hottest = Some(hottest.map_or(c, |prev| prev.max(c)));
        }
    }
    hottest
}

pub(crate) fn kelvin_to_valid_celsius(raw: f64) -> Option<f32> {
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let celsius = if raw > 2000.0 {
        raw / 10.0 - 273.15
    } else {
        raw - 273.15
    } as f32;
    (15.0..=115.0).contains(&celsius).then_some(celsius)
}

fn read_cpu_registry_meta() -> CpuRegistryMeta {
    let Ok(key) = LOCAL_MACHINE.open(CPU_REG_SUBKEY) else {
        return CpuRegistryMeta {
            processor_name: None,
            base_frequency_ghz: None,
        };
    };
    let processor_name = key
        .get_string("ProcessorNameString")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let base_frequency_ghz = key
        .get_u32("~MHz")
        .ok()
        .filter(|&mhz| mhz > 0)
        .map(|mhz| mhz as f32 / 1000.0);
    CpuRegistryMeta {
        processor_name,
        base_frequency_ghz,
    }
}

fn detect_cpu_topology_once() -> CpuTopology {
    let mut sys_info = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut sys_info) };
    let logical_cores = sys_info.dwNumberOfProcessors.max(1);
    let summary_name = get_about_pc_summary().cpu_name;
    let model_name = if summary_name.trim().is_empty() {
        CACHED_CPU_REG_META
            .get_or_init(read_cpu_registry_meta)
            .processor_name
            .clone()
            .unwrap_or_else(|| "Unknown CPU".to_string())
    } else {
        summary_name
    };

    let mut eff_by_logical = vec![0u8; logical_cores as usize];
    let physical_cores = parse_core_efficiency_classes(&mut eff_by_logical);
    build_topology_from_efficiency_classes(
        model_name,
        logical_cores,
        physical_cores.max(1),
        &eff_by_logical,
    )
}

fn parse_core_efficiency_classes(eff_by_logical: &mut [u8]) -> u32 {
    let mut needed: u32 = 0;
    let _ = unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut needed)
    };
    if needed == 0 {
        return eff_by_logical.len() as u32;
    }

    let mut raw = vec![0u8; needed as usize];
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(raw.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()),
            &mut needed,
        )
    };
    if ok.is_err() {
        return eff_by_logical.len() as u32;
    }

    let mut offset = 0usize;
    let mut physical_cores = 0u32;
    let limit = (needed as usize).min(raw.len());
    while offset + 8 <= limit {
        let info = unsafe {
            &*raw
                .as_ptr()
                .add(offset)
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()
        };
        let entry_size = info.Size as usize;
        if entry_size == 0 || offset + entry_size > limit {
            break;
        }
        if info.Relationship == RelationProcessorCore {
            physical_cores += 1;
            let proc_rel = unsafe { &info.Anonymous.Processor };
            let eff = proc_rel.EfficiencyClass;
            let mask = proc_rel.GroupMask[0].Mask;
            let group_offset = usize::from(proc_rel.GroupMask[0].Group) * 64;
            for bit in 0..usize::BITS as usize {
                if (mask & (1usize << bit)) != 0 {
                    let idx = group_offset + bit;
                    if let Some(slot) = eff_by_logical.get_mut(idx) {
                        *slot = eff;
                    }
                }
            }
        }
        offset += entry_size;
    }
    physical_cores
}

pub(crate) fn build_topology_from_efficiency_classes(
    model_name: String,
    logical_cores: u32,
    physical_cores: u32,
    eff_classes: &[u8],
) -> CpuTopology {
    let min_eff = eff_classes.iter().copied().min().unwrap_or(0);
    let max_eff = eff_classes.iter().copied().max().unwrap_or(0);
    let is_hybrid = max_eff > min_eff;

    let mut p_mask = 0u64;
    let mut e_mask = 0u64;
    let mut kinds = Vec::with_capacity(logical_cores as usize);

    for i in 0..logical_cores as usize {
        let eff = eff_classes.get(i).copied().unwrap_or(max_eff);
        let kind = if !is_hybrid {
            CoreTopologyKind::Standard
        } else if eff == max_eff {
            CoreTopologyKind::Performance
        } else {
            CoreTopologyKind::Efficiency
        };
        if i < 64 {
            match kind {
                CoreTopologyKind::Performance | CoreTopologyKind::Standard => p_mask |= 1u64 << i,
                CoreTopologyKind::Efficiency => e_mask |= 1u64 << i,
            }
        }
        kinds.push(kind);
    }

    CpuTopology {
        model_name,
        logical_cores,
        physical_cores,
        is_hybrid,
        p_core_mask: p_mask,
        e_core_mask: e_mask,
        core_kinds: kinds,
    }
}

/// Queries cumulative per-logical-core CPU times via `NtQuerySystemInformation(8)`.
pub fn query_per_core_times(buf: &mut Vec<u8>) -> Vec<RawCoreTimes> {
    let elem_size = size_of::<SystemProcessorPerformanceInformation>();
    let logical_cores = CACHED_CPU_TOPOLOGY
        .get_or_init(detect_cpu_topology_once)
        .logical_cores
        .max(1) as usize;
    let expected_bytes = logical_cores.saturating_mul(elem_size);
    if buf.len() != expected_bytes {
        buf.resize(expected_bytes, 0);
    }
    let Ok(written) =
        nt_query_system_information(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS, buf)
    else {
        return Vec::new();
    };
    let count = written.min(buf.len()) / elem_size;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let item = unsafe {
            std::ptr::read_unaligned(
                buf.as_ptr()
                    .add(i * elem_size)
                    .cast::<SystemProcessorPerformanceInformation>(),
            )
        };
        out.push(RawCoreTimes {
            idle_100ns: item.idle_time.max(0) as u64,
            kernel_100ns: item.kernel_time.max(0) as u64,
            user_100ns: item.user_time.max(0) as u64,
        });
    }
    out
}

/// Queries physical memory usage, system cache, kernel pools, commit charge, and pressure level.
pub fn query_memory_metrics() -> MemoryMetrics {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_err() {
        return MemoryMetrics::default();
    }

    let total_bytes = mem.ullTotalPhys;
    let available_bytes = mem.ullAvailPhys.min(total_bytes);
    let used_bytes = total_bytes.saturating_sub(available_bytes);
    let usage_percent = if total_bytes > 0 {
        ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    };

    let mut perf = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    let (cached_bytes, commit_used_bytes, commit_limit_bytes, paged_pool_bytes, non_paged_pool_bytes) =
        if unsafe { GetPerformanceInfo(&mut perf, perf.cb) }.is_ok() {
            let page = perf.PageSize as u64;
            (
                (perf.SystemCache as u64).saturating_mul(page),
                (perf.CommitTotal as u64).saturating_mul(page),
                (perf.CommitLimit as u64).saturating_mul(page),
                (perf.KernelPaged as u64).saturating_mul(page),
                (perf.KernelNonpaged as u64).saturating_mul(page),
            )
        } else {
            let commit_limit = mem.ullTotalPageFile;
            let commit_used = commit_limit.saturating_sub(mem.ullAvailPageFile);
            (0, commit_used, commit_limit, 0, 0)
        };

    MemoryMetrics {
        total_bytes,
        used_bytes,
        available_bytes,
        cached_bytes,
        commit_used_bytes,
        commit_limit_bytes,
        usage_percent,
        pressure: MemoryPressureLevel::from_usage_percent(usage_percent),
        compressed_bytes: 0,
        paged_pool_bytes,
        non_paged_pool_bytes,
        speed_mhz: None,
    }
}

/// Returns system uptime in whole seconds via `GetTickCount64`.
#[inline]
pub fn query_uptime_secs() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_topology_classifies_p_and_e_cores() {
        let topo = build_topology_from_efficiency_classes(
            "Test Hybrid CPU".into(),
            8,
            6,
            &[1, 1, 1, 1, 0, 0, 0, 0],
        );
        assert!(topo.is_hybrid);
        assert_eq!(topo.p_core_mask, 0b0000_1111);
        assert_eq!(topo.e_core_mask, 0b1111_0000);
        assert_eq!(topo.core_kinds[0], CoreTopologyKind::Performance);
        assert_eq!(topo.core_kinds[4], CoreTopologyKind::Efficiency);
    }

    #[test]
    fn kelvin_conversion_filters_out_of_range_values() {
        let c = kelvin_to_valid_celsius(318.15).expect("45C valid");
        assert!((c - 45.0).abs() < 0.05);
        let c_tenth = kelvin_to_valid_celsius(3231.5).expect("50C in 0.1K valid");
        assert!((c_tenth - 50.0).abs() < 0.05);
        assert_eq!(kelvin_to_valid_celsius(0.0), None);
        assert_eq!(kelvin_to_valid_celsius(273.15), None);
        assert_eq!(kelvin_to_valid_celsius(500.0), None);
    }

    #[test]
    fn live_hardware_queries_succeed() {
        let topo = query_cpu_topology();
        assert!(topo.logical_cores >= 1);
        let mut buf = Vec::new();
        let cores = query_per_core_times(&mut buf);
        assert_eq!(cores.len(), topo.logical_cores as usize);
        let mem = query_memory_metrics();
        assert!(mem.total_bytes > 0);
        assert!(mem.paged_pool_bytes > 0);
        assert!(mem.non_paged_pool_bytes > 0);
        assert!(query_uptime_secs() > 0);
        assert!(query_cpu_base_frequency_ghz().is_some_and(|f| f > 0.5 && f < 10.0));
        assert!(query_cpu_current_frequency_ghz(topo.logical_cores).is_some_and(|f| f > 0.1));
        assert!(query_system_context_switches().is_some());
    }
}
