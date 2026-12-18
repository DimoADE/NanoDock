//! Cached DXGI hardware GPU memory probing, PDH multi-engine GPU utilization, and
//! capability-cached read-only NVMe/SMART disk health.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::time::{Duration, Instant};

use shell_win32::{OwnedHandle, utf16_slice_to_string};
use windows::Win32::Foundation::{ERROR_SUCCESS, GENERIC_READ};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
    DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3,
    IDXGIDevice, IDXGIFactory1,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_QUERY, STORAGE_TEMPERATURE_DATA_DESCRIPTOR, StorageDeviceProperty,
    StorageDeviceTemperatureProperty,
};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::{HSTRING, Interface, w};

use crate::model::{DiskHealthInfo, GpuMetrics};
use crate::sys::thermal::NvmlThermalProbe;

const MAX_PHYSICAL_DRIVES: u32 = 8;
const NVME_HEALTH_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const GPU_PDH_MIN_INTERVAL: Duration = Duration::from_millis(900);

struct CachedGpuAdapter {
    adapter: IDXGIAdapter3,
    name: String,
    dedicated_total_bytes: u64,
    shared_vram_budget_bytes: u64,
    driver_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DriveProbeCapability {
    Unknown,
    Supported,
    DeniedOrUnsupported,
}

enum GpuPdhState {
    Uninitialized,
    Supported {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    },
    Unsupported,
}

struct GpuEnginePdhProbe {
    state: GpuPdhState,
    last_collect: Option<Instant>,
    raw_buf: Vec<u8>,
    cached: GpuEngineSample,
}

// SAFETY: `GpuEnginePdhProbe` is exclusively owned by `GpuDiskProbe` and accessed via `&mut self`.
unsafe impl Send for GpuEnginePdhProbe {}

impl Drop for GpuEnginePdhProbe {
    fn drop(&mut self) {
        if let GpuPdhState::Supported { query, .. } = self.state
            && !query.is_invalid()
        {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
        }
    }
}

#[derive(Clone, Default)]
struct GpuEngineSample {
    engine_3d_percent: f32,
    engine_video_percent: f32,
    engine_copy_percent: f32,
    per_pid: HashMap<u32, (f32, &'static str)>,
}

impl GpuEnginePdhProbe {
    fn new() -> Self {
        Self {
            state: GpuPdhState::Uninitialized,
            last_collect: None,
            raw_buf: Vec::new(),
            cached: GpuEngineSample::default(),
        }
    }

    fn sample(&mut self) -> &GpuEngineSample {
        if matches!(self.state, GpuPdhState::Uninitialized) {
            self.state = init_gpu_engine_pdh();
        }
        let GpuPdhState::Supported { query, counter } = self.state else {
            return &self.cached;
        };
        let now = Instant::now();
        if self
            .last_collect
            .is_some_and(|prev| now.duration_since(prev) < GPU_PDH_MIN_INTERVAL)
        {
            return &self.cached;
        }
        self.last_collect = Some(now);
        if unsafe { PdhCollectQueryData(query) } == ERROR_SUCCESS.0 {
            read_gpu_engine_counter(counter, &mut self.raw_buf, &mut self.cached);
        }
        &self.cached
    }

    fn cached_per_pid(&self) -> &HashMap<u32, (f32, &'static str)> {
        &self.cached.per_pid
    }
}

/// Persistent GPU & physical disk probe with one-shot capability caching (zero retry spam).
pub struct GpuDiskProbe {
    gpu_initialized: bool,
    gpu_adapter: Option<CachedGpuAdapter>,
    gpu_engine_probe: GpuEnginePdhProbe,
    gpu_thermal_probe: NvmlThermalProbe,
    drive_caps: [DriveProbeCapability; MAX_PHYSICAL_DRIVES as usize],
    cached_drives: Vec<DiskHealthInfo>,
    last_drive_refresh: Option<Instant>,
}

impl Default for GpuDiskProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuDiskProbe {
    pub fn new() -> Self {
        Self {
            gpu_initialized: false,
            gpu_adapter: None,
            gpu_engine_probe: GpuEnginePdhProbe::new(),
            gpu_thermal_probe: NvmlThermalProbe::new(),
            drive_caps: [DriveProbeCapability::Unknown; MAX_PHYSICAL_DRIVES as usize],
            cached_drives: Vec::new(),
            last_drive_refresh: None,
        }
    }

    /// Returns the most recent per-PID `(gpu_percent, engine_label)` map populated by `sample_gpu`.
    pub fn last_process_gpu_usage(&self) -> &HashMap<u32, (f32, &'static str)> {
        self.gpu_engine_probe.cached_per_pid()
    }

    /// Samples live GPU VRAM usage/budget via the cached `IDXGIAdapter3` handle.
    /// When `include_per_pid` is `true` (L1 tier), also collects PDH `\GPU Engine(*)` counters;
    /// L0 (`include_per_pid == false`) skips the expensive wildcard PDH enumeration.
    pub fn sample_gpu(&mut self, include_per_pid: bool) -> GpuMetrics {
        if !self.gpu_initialized {
            self.gpu_initialized = true;
            self.gpu_adapter = init_primary_dxgi_adapter();
        }
        let Some(ref cached) = self.gpu_adapter else {
            self.gpu_engine_probe.cached.per_pid.clear();
            return GpuMetrics::default();
        };

        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut non_local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let local_ok = unsafe {
            cached
                .adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
        }
        .is_ok();
        let _ = unsafe {
            cached
                .adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut non_local)
        };

        let (engine_3d, engine_video, engine_copy) = if include_per_pid {
            let engines = self.gpu_engine_probe.sample();
            (
                engines.engine_3d_percent,
                engines.engine_video_percent,
                engines.engine_copy_percent,
            )
        } else {
            (0.0, 0.0, 0.0)
        };

        let shared_budget = if non_local.Budget > 0 {
            non_local.Budget
        } else {
            cached.shared_vram_budget_bytes
        };
        let vram_pct = if local_ok {
            let denom = local.Budget.max(cached.dedicated_total_bytes);
            if denom > 0 {
                ((local.CurrentUsage as f64 / denom as f64) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            }
        } else {
            0.0
        };
        let peak_engine = engine_3d.max(engine_video).max(engine_copy);
        let usage_percent = if peak_engine > 0.0 {
            peak_engine.clamp(0.0, 100.0)
        } else {
            vram_pct
        };

        let temperature_celsius = self.gpu_thermal_probe.sample_celsius();

        GpuMetrics {
            adapter_name: cached.name.clone(),
            dedicated_used_bytes: if local_ok { local.CurrentUsage } else { 0 },
            dedicated_budget_bytes: if local_ok { local.Budget } else { 0 },
            dedicated_total_bytes: cached.dedicated_total_bytes,
            shared_used_bytes: non_local.CurrentUsage,
            usage_percent,
            available: true,
            engine_3d_percent: engine_3d,
            engine_video_percent: engine_video,
            engine_copy_percent: engine_copy,
            temperature_celsius,
            power_watts: None,
            shared_vram_used_bytes: non_local.CurrentUsage,
            shared_vram_budget_bytes: shared_budget,
            driver_version: cached.driver_version.clone(),
        }
    }

    /// Probes read-only NVMe/SMART physical drive health at most once every 30s,
    /// caching permission-denied or unsupported drives so unprivileged users incur zero retries.
    pub fn sample_disk_health(&mut self, force: bool) -> Vec<DiskHealthInfo> {
        let now = Instant::now();
        if !force
            && self
                .last_drive_refresh
                .is_some_and(|prev| now.duration_since(prev) < NVME_HEALTH_REFRESH_INTERVAL)
        {
            return self.cached_drives.clone();
        }
        self.last_drive_refresh = Some(now);

        let mut results = Vec::new();
        for idx in 0..MAX_PHYSICAL_DRIVES {
            let slot = idx as usize;
            if self.drive_caps[slot] == DriveProbeCapability::DeniedOrUnsupported {
                continue;
            }
            match probe_physical_drive(idx) {
                DriveProbeResult::Ok(info) => {
                    self.drive_caps[slot] = DriveProbeCapability::Supported;
                    results.push(info);
                }
                DriveProbeResult::AccessDenied(info) => {
                    self.drive_caps[slot] = DriveProbeCapability::DeniedOrUnsupported;
                    results.push(info);
                }
                DriveProbeResult::Absent => {
                    self.drive_caps[slot] = DriveProbeCapability::DeniedOrUnsupported;
                }
            }
        }
        self.cached_drives = results;
        self.cached_drives.clone()
    }
}

fn init_gpu_engine_pdh() -> GpuPdhState {
    let mut query = PDH_HQUERY::default();
    if unsafe { PdhOpenQueryW(None, 0, &mut query) } != ERROR_SUCCESS.0 {
        return GpuPdhState::Unsupported;
    }
    let mut counter = PDH_HCOUNTER::default();
    let add_status = unsafe {
        PdhAddEnglishCounterW(
            query,
            w!(r"\GPU Engine(*)\Utilization Percentage"),
            0,
            &mut counter,
        )
    };
    if add_status != ERROR_SUCCESS.0 || unsafe { PdhCollectQueryData(query) } != ERROR_SUCCESS.0 {
        unsafe {
            let _ = PdhCloseQuery(query);
        }
        return GpuPdhState::Unsupported;
    }
    GpuPdhState::Supported { query, counter }
}

fn read_gpu_engine_counter(
    counter: PDH_HCOUNTER,
    raw: &mut Vec<u8>,
    out: &mut GpuEngineSample,
) {
    out.engine_3d_percent = 0.0;
    out.engine_video_percent = 0.0;
    out.engine_copy_percent = 0.0;
    out.per_pid.clear();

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
        return;
    }
    let needed = buf_size as usize + 256;
    if raw.len() < needed {
        raw.resize(needed, 0);
    }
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
        return;
    }
    let items = unsafe {
        std::slice::from_raw_parts(
            raw.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            item_count as usize,
        )
    };
    aggregate_gpu_engine_items(items, out);
}

fn aggregate_gpu_engine_items(
    items: &[PDH_FMT_COUNTERVALUE_ITEM_W],
    sample: &mut GpuEngineSample,
) {
    for item in items {
        if item.FmtValue.CStatus != 0 {
            continue;
        }
        let val = unsafe { item.FmtValue.Anonymous.doubleValue } as f32;
        if !val.is_finite() || val <= 0.0 {
            continue;
        }
        let wide = unsafe { wide_nul_slice(item.szName.0) };
        let engine_label: &'static str = if utf16_contains_ascii_icase(wide, b"engtype_3d") {
            sample.engine_3d_percent += val;
            "3D"
        } else if utf16_contains_ascii_icase(wide, b"engtype_video") {
            sample.engine_video_percent += val;
            "Video"
        } else if utf16_contains_ascii_icase(wide, b"engtype_copy") {
            sample.engine_copy_percent += val;
            "Copy"
        } else {
            ""
        };
        if let Some(pid) = parse_pdh_gpu_pid_utf16(wide) {
            let entry = sample.per_pid.entry(pid).or_insert((0.0, ""));
            entry.0 = (entry.0 + val).clamp(0.0, 100.0);
            if !engine_label.is_empty() && entry.1.is_empty() {
                entry.1 = engine_label;
            }
        }
    }
    sample.engine_3d_percent = sample.engine_3d_percent.clamp(0.0, 100.0);
    sample.engine_video_percent = sample.engine_video_percent.clamp(0.0, 100.0);
    sample.engine_copy_percent = sample.engine_copy_percent.clamp(0.0, 100.0);
}

#[inline]
unsafe fn wide_nul_slice<'a>(ptr: *const u16) -> &'a [u16] {
    if ptr.is_null() {
        return &[];
    }
    let mut len = 0usize;
    while len < 1024 {
        if unsafe { *ptr.add(len) } == 0 {
            break;
        }
        len += 1;
    }
    unsafe { std::slice::from_raw_parts(ptr, len) }
}

/// Zero-allocation ASCII case-insensitive substring check over a UTF-16 slice.
/// `needle` must be lowercase ASCII.
#[inline]
fn utf16_contains_ascii_icase(haystack: &[u16], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.len() < needle.len() {
        return false;
    }
    let first = needle[0];
    let limit = haystack.len() - needle.len();
    for i in 0..=limit {
        let cu = haystack[i];
        if cu < 128 && (cu as u8).to_ascii_lowercase() == first {
            let mut matched = true;
            for j in 1..needle.len() {
                let c = haystack[i + j];
                if c >= 128 || (c as u8).to_ascii_lowercase() != needle[j] {
                    matched = false;
                    break;
                }
            }
            if matched {
                return true;
            }
        }
    }
    false
}

/// Zero-allocation parser extracting `<pid>` from `"pid_<digits>_..."` directly on UTF-16.
#[inline]
fn parse_pdh_gpu_pid_utf16(slice: &[u16]) -> Option<u32> {
    if slice.len() < 5 {
        return None;
    }
    const PREFIX: [u8; 4] = *b"pid_";
    for (idx, &expected) in PREFIX.iter().enumerate() {
        let cu = slice[idx];
        if cu >= 128 || (cu as u8).to_ascii_lowercase() != expected {
            return None;
        }
    }
    let mut acc: u32 = 0;
    let mut saw_digit = false;
    for &cu in &slice[4..] {
        if cu == u16::from(b'_') {
            break;
        }
        if !(u16::from(b'0')..=u16::from(b'9')).contains(&cu) {
            return None;
        }
        let digit = (cu - u16::from(b'0')) as u32;
        acc = acc.checked_mul(10)?.checked_add(digit)?;
        saw_digit = true;
    }
    saw_digit.then_some(acc)
}

fn init_primary_dxgi_adapter() -> Option<CachedGpuAdapter> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut fallback: Option<CachedGpuAdapter> = None;
    let mut idx = 0u32;

    while let Ok(adapter1) = unsafe { factory.EnumAdapters1(idx) } {
        idx += 1;
        let Ok(desc) = (unsafe { adapter1.GetDesc1() }) else {
            continue;
        };
        let driver_version = unsafe { adapter1.CheckInterfaceSupport(&IDXGIDevice::IID) }
            .ok()
            .map(format_dxgi_umd_version)
            .unwrap_or_default();
        let Ok(adapter3) = adapter1.cast::<IDXGIAdapter3>() else {
            continue;
        };
        let name = utf16_slice_to_string(&desc.Description).trim().to_string();
        let entry = CachedGpuAdapter {
            adapter: adapter3,
            name: if name.is_empty() {
                "Unknown GPU".to_string()
            } else {
                name
            },
            dedicated_total_bytes: desc.DedicatedVideoMemory as u64,
            shared_vram_budget_bytes: desc.SharedSystemMemory as u64,
            driver_version,
        };
        let is_software = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
        if !is_software {
            return Some(entry);
        }
        if fallback.is_none() {
            fallback = Some(entry);
        }
    }
    fallback
}

fn format_dxgi_umd_version(raw: i64) -> String {
    let v = raw as u64;
    if v == 0 {
        return String::new();
    }
    let major = (v >> 48) & 0xFFFF;
    let minor = (v >> 32) & 0xFFFF;
    let build = (v >> 16) & 0xFFFF;
    let rev = v & 0xFFFF;
    format!("{major}.{minor}.{build}.{rev}")
}

enum DriveProbeResult {
    Ok(DiskHealthInfo),
    AccessDenied(DiskHealthInfo),
    Absent,
}

fn probe_physical_drive(drive_index: u32) -> DriveProbeResult {
    let path = HSTRING::from(format!(r"\\.\PhysicalDrive{drive_index}"));
    let raw = unsafe {
        CreateFileW(
            &path,
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    let handle = match raw {
        Ok(h) => match OwnedHandle::from_raw(h) {
            Some(owned) => owned,
            None => return DriveProbeResult::Absent,
        },
        Err(err) => {
            let code = err.code().0 as u32 & 0xFFFF;
            if code == 5 {
                return DriveProbeResult::AccessDenied(DiskHealthInfo {
                    drive_index,
                    model: format!("PhysicalDrive{drive_index}"),
                    health_status: "Restricted".to_string(),
                    accessible: false,
                    note: Some("Administrator privileges required for SMART/NVMe health".into()),
                    ..DiskHealthInfo::default()
                });
            }
            return DriveProbeResult::Absent;
        }
    };

    let (model_opt, interface_name) = query_storage_descriptor(&handle);
    let model = model_opt.unwrap_or_else(|| format!("PhysicalDrive{drive_index}"));
    let temp = query_storage_temperature(&handle);
    let health_status = match temp {
        Some(t) if t >= 75 => "Warning".to_string(),
        Some(_) => "Healthy".to_string(),
        None => "OK".to_string(),
    };

    DriveProbeResult::Ok(DiskHealthInfo {
        drive_index,
        model,
        temperature_celsius: temp,
        health_status,
        accessible: true,
        interface_name,
        ..DiskHealthInfo::default()
    })
}

fn query_storage_descriptor(handle: &OwnedHandle) -> (Option<String>, String) {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut out = vec![0u8; 1024];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&query as *const STORAGE_PROPERTY_QUERY).cast::<c_void>()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(out.as_mut_ptr().cast::<c_void>()),
            out.len() as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() || (returned as usize) < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return (None, String::new());
    }
    let desc = unsafe { std::ptr::read_unaligned(out.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>()) };
    let interface_name = bus_type_label(desc.BusType.0).to_string();
    let offset = desc.ProductIdOffset as usize;
    let model = if offset > 0 && offset < out.len() {
        let tail = &out[offset..];
        let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
        let name = String::from_utf8_lossy(&tail[..end]).trim().to_string();
        (!name.is_empty()).then_some(name)
    } else {
        None
    };
    (model, interface_name)
}

fn bus_type_label(bus_code: i32) -> &'static str {
    // Standard Windows `STORAGE_BUS_TYPE` enum values (winioctl.h).
    match bus_code {
        1 | 10 => "SCSI/SAS",
        7 => "USB",
        8 => "RAID",
        11 => "SATA",
        17 => "NVMe",
        _ => "",
    }
}

fn query_storage_temperature(handle: &OwnedHandle) -> Option<i32> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceTemperatureProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut out = vec![0u8; 512];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&query as *const STORAGE_PROPERTY_QUERY).cast::<c_void>()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(out.as_mut_ptr().cast::<c_void>()),
            out.len() as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() || (returned as usize) < size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() {
        return None;
    }
    let desc = unsafe {
        std::ptr::read_unaligned(out.as_ptr().cast::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>())
    };
    if desc.InfoCount == 0 {
        return None;
    }
    let temp = i32::from(desc.TemperatureInfo[0].Temperature);
    ((-40..=150).contains(&temp)).then_some(temp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_gpu_engine_parsers_match_ascii_case_insensitively() {
        let s: Vec<u16> = "PID_12345_luid_0x00000000_0x0001_phys_0_eng_0_engtype_3D"
            .encode_utf16()
            .collect();
        assert_eq!(parse_pdh_gpu_pid_utf16(&s), Some(12345));
        assert!(utf16_contains_ascii_icase(&s, b"engtype_3d"));
        assert!(!utf16_contains_ascii_icase(&s, b"engtype_video"));

        let v: Vec<u16> = "pid_42_engtype_VideoDecode".encode_utf16().collect();
        assert_eq!(parse_pdh_gpu_pid_utf16(&v), Some(42));
        assert!(utf16_contains_ascii_icase(&v, b"engtype_video"));

        let bad: Vec<u16> = "other_99_engtype_copy".encode_utf16().collect();
        assert_eq!(parse_pdh_gpu_pid_utf16(&bad), None);
        assert!(utf16_contains_ascii_icase(&bad, b"engtype_copy"));
    }
}
