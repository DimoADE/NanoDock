//! Multi-source zero-elevation hardware temperature probe:
//! 1. Persistent PDH ACPI Thermal Zone (`High Precision Temperature` + `Temperature`)
//! 2. Dynamic NVIDIA NVML GPU temperature (`nvml.dll`, unprivileged)
//! 3. Unprivileged NVMe/SATA storage temperature (`IOCTL_STORAGE_QUERY_PROPERTY`, `dwDesiredAccess = 0`)
//!
//! Each backend caches its capability on first attempt so unsupported hardware incurs zero retry
//! overhead.

use std::ffi::c_void;
use std::mem::size_of;
use std::time::{Duration, Instant};

use shell_win32::{OwnedHandle, OwnedLibrary};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_ID,
    STORAGE_PROPERTY_QUERY, STORAGE_TEMPERATURE_DATA_DESCRIPTOR, StorageAdapterTemperatureProperty,
    StorageDeviceTemperatureProperty,
};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::{HSTRING, PCWSTR, w};

const MIN_VALID_TEMP_C: f32 = 10.0;
const RELIABLE_ACPI_MIN_C: f32 = 20.0;
const MAX_VALID_TEMP_C: f32 = 125.0;
const THERMAL_MIN_INTERVAL: Duration = Duration::from_millis(900);
const MAX_STORAGE_DRIVES: u32 = 8;

/// Hardware source that produced a [`ThermalReading`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermalSource {
    Acpi,
    Gpu,
    Storage,
}

/// Sampled hardware temperature in Celsius together with its sensor source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermalReading {
    pub celsius: f32,
    pub source: ThermalSource,
}

/// Converts a raw PDH thermal zone reading (either Kelvin or 0.1 Kelvin) to Celsius,
/// rejecting bogus/uninitialized values outside `10..=125 °C`.
pub(crate) fn parse_kelvin_celsius(raw: f64) -> Option<f32> {
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let celsius = if raw > 2000.0 {
        raw / 10.0 - 273.15
    } else {
        raw - 273.15
    } as f32;
    (MIN_VALID_TEMP_C..=MAX_VALID_TEMP_C)
        .contains(&celsius)
        .then_some(celsius)
}

/// Chooses the most representative temperature across available backends.
///
/// Desktop motherboards frequently expose static placeholder ACPI zones at `290 K` (`16.85 °C`)
/// even when the machine is running warm; when ACPI reports `< 20 °C` and a real GPU or storage
/// sensor is available, prefer the live hardware sensor over the static ACPI stub.
pub(crate) fn select_primary_temperature(
    acpi: Option<f32>,
    gpu: Option<f32>,
    storage: Option<f32>,
) -> Option<ThermalReading> {
    let valid = |v: Option<f32>| v.filter(|c| (MIN_VALID_TEMP_C..=MAX_VALID_TEMP_C).contains(c));
    let acpi = valid(acpi);
    let gpu = valid(gpu);
    let storage = valid(storage);

    if let Some(c) = acpi.filter(|&c| c >= RELIABLE_ACPI_MIN_C) {
        return Some(ThermalReading {
            celsius: c,
            source: ThermalSource::Acpi,
        });
    }
    if let Some(c) = gpu {
        return Some(ThermalReading {
            celsius: c,
            source: ThermalSource::Gpu,
        });
    }
    if let Some(c) = storage {
        return Some(ThermalReading {
            celsius: c,
            source: ThermalSource::Storage,
        });
    }
    acpi.map(|c| ThermalReading {
        celsius: c,
        source: ThermalSource::Acpi,
    })
}

enum AcpiPdhState {
    Uninitialized,
    Supported {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    },
    Unsupported,
}

struct AcpiThermalBackend {
    state: AcpiPdhState,
}

// SAFETY: `AcpiThermalBackend` is exclusively owned and accessed via `&mut self`.
unsafe impl Send for AcpiThermalBackend {}

impl Drop for AcpiThermalBackend {
    fn drop(&mut self) {
        if let AcpiPdhState::Supported { query, .. } = self.state
            && !query.is_invalid()
        {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
        }
    }
}

impl AcpiThermalBackend {
    fn new() -> Self {
        Self {
            state: AcpiPdhState::Uninitialized,
        }
    }

    fn sample(&mut self) -> Option<f32> {
        if matches!(self.state, AcpiPdhState::Uninitialized) {
            self.state = init_acpi_pdh();
        }
        let AcpiPdhState::Supported { query, counter } = self.state else {
            return None;
        };
        if unsafe { PdhCollectQueryData(query) } != ERROR_SUCCESS.0 {
            return None;
        }
        read_pdh_thermal_max(counter)
    }
}

fn init_acpi_pdh() -> AcpiPdhState {
    let paths: [PCWSTR; 2] = [
        w!(r"\Thermal Zone Information(*)\High Precision Temperature"),
        w!(r"\Thermal Zone Information(*)\Temperature"),
    ];
    for path in paths {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(None, 0, &mut query) } != ERROR_SUCCESS.0 {
            return AcpiPdhState::Unsupported;
        }
        let mut counter = PDH_HCOUNTER::default();
        let added = unsafe { PdhAddEnglishCounterW(query, path, 0, &mut counter) };
        if added == ERROR_SUCCESS.0
            && unsafe { PdhCollectQueryData(query) } == ERROR_SUCCESS.0
            && read_pdh_thermal_max(counter).is_some()
        {
            return AcpiPdhState::Supported { query, counter };
        }
        unsafe {
            let _ = PdhCloseQuery(query);
        }
    }
    AcpiPdhState::Unsupported
}

fn read_pdh_thermal_max(counter: PDH_HCOUNTER) -> Option<f32> {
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
    if first != PDH_MORE_DATA || buf_size == 0 || buf_size > 1_048_576 {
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
    let max_items = actual_size as usize / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let count = (item_count as usize).min(max_items);
    let items = unsafe {
        std::slice::from_raw_parts(
            raw.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            count,
        )
    };
    let mut hottest: Option<f32> = None;
    for item in items {
        if item.FmtValue.CStatus > 1 {
            continue;
        }
        let kelvin = unsafe { item.FmtValue.Anonymous.doubleValue };
        if let Some(c) = parse_kelvin_celsius(kelvin) {
            hottest = Some(hottest.map_or(c, |prev| prev.max(c)));
        }
    }
    hottest
}

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
type NvmlDeviceGetCountFn = unsafe extern "C" fn(*mut u32) -> i32;
type NvmlDeviceGetHandleFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlDeviceGetTempFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

const NVML_TEMPERATURE_GPU: u32 = 0;

struct NvmlRuntime {
    _lib: OwnedLibrary,
    shutdown: NvmlShutdownFn,
    get_temp: NvmlDeviceGetTempFn,
    devices: Vec<*mut c_void>,
}

// SAFETY: NVML device handles are opaque driver tokens safe to query from one owning thread.
unsafe impl Send for NvmlRuntime {}

impl Drop for NvmlRuntime {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}

enum NvmlState {
    Uninitialized,
    Supported(NvmlRuntime),
    Unsupported,
}

/// Persistent unprivileged NVIDIA NVML GPU temperature probe (`nvml.dll`).
pub struct NvmlThermalProbe {
    state: NvmlState,
}

impl Default for NvmlThermalProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl NvmlThermalProbe {
    pub fn new() -> Self {
        Self {
            state: NvmlState::Uninitialized,
        }
    }

    pub fn sample_celsius(&mut self) -> Option<f32> {
        if matches!(self.state, NvmlState::Uninitialized) {
            self.state = init_nvml_runtime();
        }
        let NvmlState::Supported(ref nvml) = self.state else {
            return None;
        };
        let mut hottest: Option<f32> = None;
        for &dev in &nvml.devices {
            let mut temp = 0u32;
            let rc = unsafe { (nvml.get_temp)(dev, NVML_TEMPERATURE_GPU, &mut temp) };
            if rc == 0 {
                let c = temp as f32;
                if (MIN_VALID_TEMP_C..=MAX_VALID_TEMP_C).contains(&c) {
                    hottest = Some(hottest.map_or(c, |prev| prev.max(c)));
                }
            }
        }
        hottest
    }
}

fn load_nvml_library() -> Option<OwnedLibrary> {
    if let Some(lib) = OwnedLibrary::load("nvml.dll") {
        return Some(lib);
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let candidate = std::path::PathBuf::from(program_files)
            .join("NVIDIA Corporation")
            .join("NVSMI")
            .join("nvml.dll");
        if let Some(path) = candidate.to_str()
            && let Some(lib) = OwnedLibrary::load(path)
        {
            return Some(lib);
        }
    }
    None
}

fn init_nvml_runtime() -> NvmlState {
    let Some(lib) = load_nvml_library() else {
        return NvmlState::Unsupported;
    };
    let Some(init_ptr) = lib
        .proc_address(c"nvmlInit_v2")
        .or_else(|| lib.proc_address(c"nvmlInit"))
    else {
        return NvmlState::Unsupported;
    };
    let Some(shutdown_ptr) = lib.proc_address(c"nvmlShutdown") else {
        return NvmlState::Unsupported;
    };
    let Some(count_ptr) = lib
        .proc_address(c"nvmlDeviceGetCount_v2")
        .or_else(|| lib.proc_address(c"nvmlDeviceGetCount"))
    else {
        return NvmlState::Unsupported;
    };
    let Some(handle_ptr) = lib
        .proc_address(c"nvmlDeviceGetHandleByIndex_v2")
        .or_else(|| lib.proc_address(c"nvmlDeviceGetHandleByIndex"))
    else {
        return NvmlState::Unsupported;
    };
    let Some(temp_ptr) = lib.proc_address(c"nvmlDeviceGetTemperature") else {
        return NvmlState::Unsupported;
    };

    // SAFETY: Exported NVML C ABI signatures match NVIDIA NVML headers.
    let init_fn: NvmlInitFn = unsafe { std::mem::transmute(init_ptr) };
    let shutdown: NvmlShutdownFn = unsafe { std::mem::transmute(shutdown_ptr) };
    let get_count: NvmlDeviceGetCountFn = unsafe { std::mem::transmute(count_ptr) };
    let get_handle: NvmlDeviceGetHandleFn = unsafe { std::mem::transmute(handle_ptr) };
    let get_temp: NvmlDeviceGetTempFn = unsafe { std::mem::transmute(temp_ptr) };

    if unsafe { init_fn() } != 0 {
        return NvmlState::Unsupported;
    }
    let mut count = 0u32;
    if unsafe { get_count(&mut count) } != 0 || count == 0 {
        unsafe {
            let _ = shutdown();
        }
        return NvmlState::Unsupported;
    }
    let mut devices = Vec::with_capacity(count.min(8) as usize);
    for idx in 0..count.min(8) {
        let mut dev = std::ptr::null_mut();
        if unsafe { get_handle(idx, &mut dev) } == 0 && !dev.is_null() {
            devices.push(dev);
        }
    }
    if devices.is_empty() {
        unsafe {
            let _ = shutdown();
        }
        return NvmlState::Unsupported;
    }
    NvmlState::Supported(NvmlRuntime {
        _lib: lib,
        shutdown,
        get_temp,
        devices,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DriveTempCap {
    Unknown,
    DeviceProp,
    AdapterProp,
    Unsupported,
}

struct StorageThermalBackend {
    caps: [DriveTempCap; MAX_STORAGE_DRIVES as usize],
}

impl StorageThermalBackend {
    fn new() -> Self {
        Self {
            caps: [DriveTempCap::Unknown; MAX_STORAGE_DRIVES as usize],
        }
    }

    fn sample(&mut self) -> Option<f32> {
        let mut hottest: Option<f32> = None;
        for idx in 0..MAX_STORAGE_DRIVES {
            let slot = idx as usize;
            let cap = self.caps[slot];
            if cap == DriveTempCap::Unsupported {
                continue;
            }
            let Some(handle) = open_physical_drive_metadata(idx) else {
                self.caps[slot] = DriveTempCap::Unsupported;
                continue;
            };
            let sampled = match cap {
                DriveTempCap::DeviceProp => {
                    query_storage_temp_prop(&handle, StorageDeviceTemperatureProperty)
                }
                DriveTempCap::AdapterProp => {
                    query_storage_temp_prop(&handle, StorageAdapterTemperatureProperty)
                }
                DriveTempCap::Unknown => {
                    if let Some(c) =
                        query_storage_temp_prop(&handle, StorageDeviceTemperatureProperty)
                    {
                        self.caps[slot] = DriveTempCap::DeviceProp;
                        Some(c)
                    } else if let Some(c) =
                        query_storage_temp_prop(&handle, StorageAdapterTemperatureProperty)
                    {
                        self.caps[slot] = DriveTempCap::AdapterProp;
                        Some(c)
                    } else {
                        self.caps[slot] = DriveTempCap::Unsupported;
                        None
                    }
                }
                DriveTempCap::Unsupported => None,
            };
            if let Some(c) = sampled {
                hottest = Some(hottest.map_or(c, |prev| prev.max(c)));
            }
        }
        hottest
    }
}

fn open_physical_drive_metadata(drive_index: u32) -> Option<OwnedHandle> {
    let path = HSTRING::from(format!(r"\\.\PhysicalDrive{drive_index}"));
    // `dwDesiredAccess = 0` requests metadata-only access so standard non-elevated users can
    // still query storage temperature properties without Administrator privileges.
    let raw = unsafe {
        CreateFileW(
            &path,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .ok()?;
    OwnedHandle::from_raw(raw)
}

fn query_storage_temp_prop(handle: &OwnedHandle, prop: STORAGE_PROPERTY_ID) -> Option<f32> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: prop,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut out = [0u8; 512];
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
    let temp = f32::from(desc.TemperatureInfo[0].Temperature);
    (MIN_VALID_TEMP_C..=MAX_VALID_TEMP_C)
        .contains(&temp)
        .then_some(temp)
}

/// Multi-source capability-cached hardware temperature sampler suitable for both MenuBar capsules
/// and NanoMonitor telemetry.
pub struct SystemThermalProbe {
    acpi: AcpiThermalBackend,
    nvml: NvmlThermalProbe,
    storage: StorageThermalBackend,
    last_sample: Option<Instant>,
    cached: Option<ThermalReading>,
}

impl Default for SystemThermalProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemThermalProbe {
    pub fn new() -> Self {
        Self {
            acpi: AcpiThermalBackend::new(),
            nvml: NvmlThermalProbe::new(),
            storage: StorageThermalBackend::new(),
            last_sample: None,
            cached: None,
        }
    }

    /// Samples the best available system temperature, rate-limited to avoid redundant driver calls.
    pub fn sample(&mut self) -> Option<ThermalReading> {
        let now = Instant::now();
        if self
            .last_sample
            .is_some_and(|prev| now.duration_since(prev) < THERMAL_MIN_INTERVAL)
        {
            return self.cached;
        }
        self.last_sample = Some(now);
        let acpi = self.acpi.sample();
        // Skip GPU and storage queries only when ACPI already gives a high-confidence reading.
        let (gpu, storage) = if acpi.is_some_and(|c| c >= RELIABLE_ACPI_MIN_C) {
            (None, None)
        } else {
            let gpu = self.nvml.sample_celsius();
            let storage = if gpu.is_some() {
                None
            } else {
                self.storage.sample()
            };
            (gpu, storage)
        };
        self.cached = select_primary_temperature(acpi, gpu, storage);
        self.cached
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kelvin_and_tenth_kelvin_and_filters_invalid_values() {
        let c = parse_kelvin_celsius(318.15).expect("45C");
        assert!((c - 45.0).abs() < 0.05);
        let c10 = parse_kelvin_celsius(3231.5).expect("50C in 0.1K");
        assert!((c10 - 50.0).abs() < 0.05);
        assert_eq!(parse_kelvin_celsius(0.0), None);
        assert_eq!(parse_kelvin_celsius(273.15), None);
        assert_eq!(parse_kelvin_celsius(500.0), None);
    }

    #[test]
    fn prefers_live_gpu_or_storage_over_static_low_acpi_stub() {
        // Desktop boards often expose static 290K (16.85C) ACPI stub while GPU is 50C.
        let r = select_primary_temperature(Some(16.85), Some(50.0), Some(38.0)).unwrap();
        assert_eq!(r.source, ThermalSource::Gpu);
        assert_eq!(r.celsius, 50.0);

        // When ACPI is real (>= 20C), prefer ACPI.
        let r2 = select_primary_temperature(Some(54.0), Some(48.0), None).unwrap();
        assert_eq!(r2.source, ThermalSource::Acpi);
        assert_eq!(r2.celsius, 54.0);

        // Fallback to storage when neither ACPI nor GPU is available.
        let r3 = select_primary_temperature(None, None, Some(39.0)).unwrap();
        assert_eq!(r3.source, ThermalSource::Storage);
        assert_eq!(r3.celsius, 39.0);

        // Fallback to low-range ACPI when no other sensor exists.
        let r4 = select_primary_temperature(Some(16.85), None, None).unwrap();
        assert_eq!(r4.source, ThermalSource::Acpi);
    }

    #[test]
    fn live_system_thermal_probe_never_panics() {
        let mut probe = SystemThermalProbe::new();
        if let Some(reading) = probe.sample() {
            assert!((MIN_VALID_TEMP_C..=MAX_VALID_TEMP_C).contains(&reading.celsius));
        }
    }
}
