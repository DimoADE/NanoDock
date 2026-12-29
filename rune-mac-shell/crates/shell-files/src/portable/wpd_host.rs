//! Windows Portable Devices (WPD) COM backend and stdio JSON-Line isolated host loop.
//!
//! Designed to execute inside a disposable Job-Object-bound child process (`run_portable_host_stdio`)
//! so wedged vendor MTP drivers can be killed and restarted without hanging the NanoDock main UI.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;

use serde::{Deserialize, Serialize};
use windows::Win32::Devices::PortableDevices::{
    IPortableDevice, IPortableDeviceKeyCollection, IPortableDeviceManager, IPortableDeviceValues,
    PortableDevice, PortableDeviceKeyCollection, PortableDeviceManager, PortableDeviceValues,
    WPD_CLIENT_MAJOR_VERSION, WPD_CLIENT_MINOR_VERSION, WPD_CLIENT_NAME, WPD_CLIENT_REVISION,
    WPD_CONTENT_TYPE_FOLDER, WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT, WPD_OBJECT_CONTENT_TYPE,
    WPD_OBJECT_NAME, WPD_OBJECT_ORIGINAL_FILE_NAME, WPD_OBJECT_SIZE, WPD_RESOURCE_DEFAULT,
};
use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_OK};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, IStream, STGM_READ,
};
use windows::core::{PCWSTR, PWSTR};

use crate::model::{FileEntry, PortableUri, VolumeInfo, VolumeKind};

/// CLI flag used to launch NanoDock in headless isolated MTP/WPD host mode (`FS-P2-02`).
pub const FILES_PORTABLE_HOST_FLAG: &str = "--files-portable-host";

/// Metadata describing an attached MTP/PTP portable device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableDeviceInfo {
    pub device_id: String,
    pub friendly_name: String,
    pub manufacturer: String,
    pub description: String,
}

/// Metadata describing a storage, folder, or file object on a portable device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableObjectInfo {
    pub object_id: String,
    pub parent_id: String,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    pub modified_unix_secs: i64,
}

/// JSON-Line request sent from [`super::client::PortableHostClient`] to the isolated host process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PortableHostRequest {
    Ping,
    ListDevices,
    ListObjects {
        device_id: String,
        parent_object_id: String,
    },
    ReadObjectToFile {
        device_id: String,
        object_id: String,
        dest_path: PathBuf,
        #[serde(default)]
        max_bytes: Option<u64>,
    },
    Shutdown,
}

/// JSON-Line response emitted by the isolated WPD host process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PortableHostResponse {
    Pong,
    Devices { devices: Vec<PortableDeviceInfo> },
    Objects { objects: Vec<PortableObjectInfo> },
    ReadComplete { bytes_written: u64 },
    Error { message: String },
}

/// Serializes a request into a single newline-delimited JSON IPC frame.
pub fn encode_request_line(req: &PortableHostRequest) -> io::Result<String> {
    let mut line = serde_json::to_string(req).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to encode portable request: {e}"),
        )
    })?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line request frame.
pub fn decode_request_line(line: &str) -> io::Result<PortableHostRequest> {
    serde_json::from_str(line.trim()).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid portable request frame: {e}"),
        )
    })
}

/// Serializes a response into a single newline-delimited JSON IPC frame.
pub fn encode_response_line(resp: &PortableHostResponse) -> io::Result<String> {
    let mut line = serde_json::to_string(resp).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to encode portable response: {e}"),
        )
    })?;
    line.push('\n');
    Ok(line)
}

/// Deserializes a single JSON-Line response frame.
pub fn decode_response_line(line: &str) -> io::Result<PortableHostResponse> {
    serde_json::from_str(line.trim()).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid portable response frame: {e}"),
        )
    })
}

/// CLI entrypoint for `--files-portable-host`.
///
/// Returns `None` when [`FILES_PORTABLE_HOST_FLAG`] is not present in `args`. Otherwise runs
/// [`run_portable_host_stdio`] and returns `Some(0)` (or `Some(1)` on stdio error).
pub fn dispatch_files_portable_host_cli(args: &[String]) -> Option<i32> {
    if !args.iter().any(|arg| arg == FILES_PORTABLE_HOST_FLAG) {
        return None;
    }
    Some(if run_portable_host_stdio().is_ok() { 0 } else { 1 })
}

/// Runs the isolated WPD host JSON-Line RPC loop over process `stdin` / `stdout`.
pub fn run_portable_host_stdio() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req = match decode_request_line(trimmed) {
            Ok(req) => req,
            Err(err) => {
                let frame = encode_response_line(&PortableHostResponse::Error {
                    message: err.to_string(),
                })?;
                writer.write_all(frame.as_bytes())?;
                writer.flush()?;
                continue;
            }
        };
        let should_exit = matches!(req, PortableHostRequest::Shutdown);
        let resp = handle_host_request(req);
        let frame = encode_response_line(&resp)?;
        writer.write_all(frame.as_bytes())?;
        writer.flush()?;
        if should_exit {
            break;
        }
    }
    Ok(())
}

/// Executes a single [`PortableHostRequest`] directly against the Windows WPD COM subsystem.
#[must_use]
pub fn handle_host_request(req: PortableHostRequest) -> PortableHostResponse {
    match req {
        PortableHostRequest::Ping | PortableHostRequest::Shutdown => PortableHostResponse::Pong,
        PortableHostRequest::ListDevices => match enumerate_wpd_devices() {
            Ok(devices) => PortableHostResponse::Devices { devices },
            Err(err) => PortableHostResponse::Error {
                message: err.to_string(),
            },
        },
        PortableHostRequest::ListObjects {
            device_id,
            parent_object_id,
        } => match list_wpd_objects(&device_id, &parent_object_id) {
            Ok(objects) => PortableHostResponse::Objects { objects },
            Err(err) => PortableHostResponse::Error {
                message: err.to_string(),
            },
        },
        PortableHostRequest::ReadObjectToFile {
            device_id,
            object_id,
            dest_path,
            max_bytes,
        } => match read_wpd_object_to_file(&device_id, &object_id, &dest_path, max_bytes) {
            Ok(bytes_written) => PortableHostResponse::ReadComplete { bytes_written },
            Err(err) => PortableHostResponse::Error {
                message: err.to_string(),
            },
        },
    }
}

/// Enumerates all attached Windows Portable Devices via `IPortableDeviceManager`.
pub fn enumerate_wpd_devices() -> io::Result<Vec<PortableDeviceInfo>> {
    let _com = ComMtaGuard::enter()?;
    // SAFETY: COM is initialized on the calling thread; `PortableDeviceManager` is an in-proc COM class.
    let manager: IPortableDeviceManager =
        unsafe { CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER) }
            .map_err(win_err)?;

    let mut count = 0u32;
    // SAFETY: Passing null buffer queries the required device ID count.
    unsafe { manager.GetDevices(ptr::null_mut(), &mut count) }.map_err(win_err)?;
    if count == 0 {
        return Ok(Vec::new());
    }

    let mut raw_ids = vec![PWSTR::null(); count as usize];
    // SAFETY: `raw_ids` has capacity for `count` pointers; WPD allocates each string with `CoTaskMemAlloc`.
    unsafe { manager.GetDevices(raw_ids.as_mut_ptr(), &mut count) }.map_err(win_err)?;
    let valid_len = (count as usize).min(raw_ids.len());

    let mut devices = Vec::with_capacity(valid_len);
    for raw_id in raw_ids.into_iter().take(valid_len) {
        let Some(device_id) = take_co_pwstr(raw_id) else {
            continue;
        };
        let wide_id = to_wide(&device_id);
        let friendly_name = query_device_text(&manager, &wide_id, DeviceTextField::FriendlyName)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Portable Device".to_owned());
        let manufacturer = query_device_text(&manager, &wide_id, DeviceTextField::Manufacturer)
            .unwrap_or_default();
        let description = query_device_text(&manager, &wide_id, DeviceTextField::Description)
            .unwrap_or_default();
        devices.push(PortableDeviceInfo {
            device_id,
            friendly_name,
            manufacturer,
            description,
        });
    }
    Ok(devices)
}

/// Lists direct child objects under `parent_object_id` (`"DEVICE"` for root storages) on `device_id`.
pub fn list_wpd_objects(
    device_id: &str,
    parent_object_id: &str,
) -> io::Result<Vec<PortableObjectInfo>> {
    let _com = ComMtaGuard::enter()?;
    let device = OpenedPortableDevice::open(device_id)?;
    // SAFETY: `device` is an opened `IPortableDevice`.
    let content = unsafe { device.0.Content() }.map_err(win_err)?;
    let properties = unsafe { content.Properties() }.map_err(win_err)?;

    let keys = build_object_property_keys()?;
    let parent_wide = to_wide(parent_object_id);
    // SAFETY: `parent_wide` is NUL-terminated; `None` requests unfiltered enumeration.
    let enumerator =
        unsafe { content.EnumObjects(0, PCWSTR(parent_wide.as_ptr()), None) }.map_err(win_err)?;

    let mut results = Vec::new();
    loop {
        let mut batch = [PWSTR::null(); 32];
        let mut fetched = 0u32;
        // SAFETY: `batch` receives up to 32 CoTaskMem-allocated object IDs.
        let hr = unsafe { enumerator.Next(&mut batch, &mut fetched) };
        if hr.is_err() {
            break;
        }
        let count = (fetched as usize).min(batch.len());
        for raw_obj_id in batch.iter().take(count).copied() {
            let Some(object_id) = take_co_pwstr(raw_obj_id) else {
                continue;
            };
            if let Ok(info) = query_object_info(&properties, &keys, &object_id, parent_object_id) {
                results.push(info);
            }
        }
        if count == 0 || hr != S_OK {
            break;
        }
    }
    Ok(results)
}

/// Streams the default resource bytes of `object_id` from `device_id` into `dest_path`.
pub fn read_wpd_object_to_file(
    device_id: &str,
    object_id: &str,
    dest_path: &Path,
    max_bytes: Option<u64>,
) -> io::Result<u64> {
    let _com = ComMtaGuard::enter()?;
    let device = OpenedPortableDevice::open(device_id)?;
    // SAFETY: `device` is an opened `IPortableDevice`.
    let content = unsafe { device.0.Content() }.map_err(win_err)?;
    let resources = unsafe { content.Transfer() }.map_err(win_err)?;

    let obj_wide = to_wide(object_id);
    let mut optimal_buf = 0u32;
    let mut stream_opt: Option<IStream> = None;
    // SAFETY: Requests a read-only `IStream` for `WPD_RESOURCE_DEFAULT`.
    unsafe {
        resources.GetStream(
            PCWSTR(obj_wide.as_ptr()),
            &WPD_RESOURCE_DEFAULT,
            STGM_READ.0,
            &mut optimal_buf,
            &mut stream_opt,
        )
    }
    .map_err(win_err)?;

    let stream = stream_opt.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("WPD object '{object_id}' did not expose a readable stream"),
        )
    })?;

    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut out_file = File::create(dest_path)?;
    let chunk_size = (optimal_buf as usize).clamp(16 * 1024, 512 * 1024);
    let mut buf = vec![0u8; chunk_size];
    let mut written: u64 = 0;

    loop {
        let remaining = max_bytes.map(|cap| cap.saturating_sub(written));
        if remaining == Some(0) {
            break;
        }
        let to_read = remaining
            .map_or(chunk_size, |rem| (rem as usize).min(chunk_size))
            .min(u32::MAX as usize) as u32;
        let mut bytes_read = 0u32;
        // SAFETY: `buf` is valid writable memory of at least `to_read` bytes.
        let hr = unsafe { stream.Read(buf.as_mut_ptr().cast(), to_read, Some(&mut bytes_read)) };
        if hr.is_err() {
            return Err(win_err(windows::core::Error::from(hr)));
        }
        if bytes_read == 0 {
            break;
        }
        out_file.write_all(&buf[..bytes_read as usize])?;
        written = written.saturating_add(u64::from(bytes_read));
    }
    out_file.flush()?;
    Ok(written)
}

/// Converts enumerated [`PortableDeviceInfo`] records into sidebar [`VolumeInfo`] items.
#[must_use]
pub fn portable_devices_to_volumes(devices: &[PortableDeviceInfo]) -> Vec<VolumeInfo> {
    devices
        .iter()
        .enumerate()
        .map(|(idx, dev)| {
            let uri = PortableUri::device_root(&dev.device_id, &dev.friendly_name);
            VolumeInfo {
                id: format!("mtp-{idx}-{}", dev.friendly_name),
                label: dev.friendly_name.clone(),
                path: PathBuf::from(uri.display_uri()),
                kind: VolumeKind::PortableDevice,
                total_bytes: 0,
                free_bytes: 0,
            }
        })
        .collect()
}

/// Converts [`PortableObjectInfo`] records into [`FileEntry`] rows for directory views.
#[must_use]
pub fn portable_objects_to_entries(
    parent_uri: &PortableUri,
    objects: &[PortableObjectInfo],
) -> Vec<FileEntry> {
    objects
        .iter()
        .map(|obj| {
            let child_display = if parent_uri.display_path == "/" {
                format!("/{}", obj.name)
            } else {
                format!("{}/{}", parent_uri.display_path.trim_end_matches('/'), obj.name)
            };
            let child_uri = PortableUri {
                device_id: parent_uri.device_id.clone(),
                device_name: parent_uri.device_name.clone(),
                object_id: obj.object_id.clone(),
                display_path: child_display,
            };
            let mut entry = FileEntry::new(
                PathBuf::from(child_uri.display_uri()),
                obj.name.clone(),
                obj.is_dir,
                false,
                obj.size_bytes,
                obj.modified_unix_secs,
                obj.modified_unix_secs,
                obj.name.starts_with('.'),
                false,
                false,
            );
            entry.id = obj.object_id.clone();
            entry
        })
        .collect()
}

enum DeviceTextField {
    FriendlyName,
    Manufacturer,
    Description,
}

fn query_device_text(
    manager: &IPortableDeviceManager,
    wide_id: &[u16],
    field: DeviceTextField,
) -> Option<String> {
    let mut len = 0u32;
    let first = unsafe {
        match field {
            DeviceTextField::FriendlyName => {
                manager.GetDeviceFriendlyName(PCWSTR(wide_id.as_ptr()), PWSTR::null(), &mut len)
            }
            DeviceTextField::Manufacturer => {
                manager.GetDeviceManufacturer(PCWSTR(wide_id.as_ptr()), PWSTR::null(), &mut len)
            }
            DeviceTextField::Description => {
                manager.GetDeviceDescription(PCWSTR(wide_id.as_ptr()), PWSTR::null(), &mut len)
            }
        }
    };
    if first.is_err() || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let second = unsafe {
        match field {
            DeviceTextField::FriendlyName => manager.GetDeviceFriendlyName(
                PCWSTR(wide_id.as_ptr()),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            ),
            DeviceTextField::Manufacturer => manager.GetDeviceManufacturer(
                PCWSTR(wide_id.as_ptr()),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            ),
            DeviceTextField::Description => manager.GetDeviceDescription(
                PCWSTR(wide_id.as_ptr()),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            ),
        }
    };
    if second.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(OsString::from_wide(&buf[..end]).to_string_lossy().into_owned())
}

fn build_object_property_keys() -> io::Result<IPortableDeviceKeyCollection> {
    // SAFETY: COM is initialized on this thread.
    let keys: IPortableDeviceKeyCollection =
        unsafe { CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER) }
            .map_err(win_err)?;
    unsafe {
        keys.Add(&WPD_OBJECT_NAME).map_err(win_err)?;
        keys.Add(&WPD_OBJECT_ORIGINAL_FILE_NAME).map_err(win_err)?;
        keys.Add(&WPD_OBJECT_CONTENT_TYPE).map_err(win_err)?;
        keys.Add(&WPD_OBJECT_SIZE).map_err(win_err)?;
    }
    Ok(keys)
}

fn query_object_info(
    properties: &windows::Win32::Devices::PortableDevices::IPortableDeviceProperties,
    keys: &IPortableDeviceKeyCollection,
    object_id: &str,
    parent_id: &str,
) -> io::Result<PortableObjectInfo> {
    let obj_wide = to_wide(object_id);
    // SAFETY: `obj_wide` is NUL-terminated and `keys` is a valid `IPortableDeviceKeyCollection`.
    let values = unsafe { properties.GetValues(PCWSTR(obj_wide.as_ptr()), keys) }.map_err(win_err)?;

    let orig_name = unsafe { values.GetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME) }
        .ok()
        .and_then(take_co_pwstr)
        .filter(|s| !s.is_empty());
    let disp_name = unsafe { values.GetStringValue(&WPD_OBJECT_NAME) }
        .ok()
        .and_then(take_co_pwstr)
        .filter(|s| !s.is_empty());
    let name = orig_name
        .or(disp_name)
        .unwrap_or_else(|| object_id.to_owned());

    let content_type = unsafe { values.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE) }.ok();
    let is_dir = matches!(
        content_type,
        Some(guid) if guid == WPD_CONTENT_TYPE_FOLDER || guid == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT
    );
    let size_bytes = if is_dir {
        None
    } else {
        unsafe { values.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE) }.ok()
    };

    Ok(PortableObjectInfo {
        object_id: object_id.to_owned(),
        parent_id: parent_id.to_owned(),
        name,
        is_dir,
        size_bytes,
        modified_unix_secs: 0,
    })
}

struct OpenedPortableDevice(IPortableDevice);

impl OpenedPortableDevice {
    fn open(device_id: &str) -> io::Result<Self> {
        let client_info: IPortableDeviceValues =
            unsafe { CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER) }
                .map_err(win_err)?;
        let app_name = to_wide("NanoFiles");
        unsafe {
            client_info
                .SetStringValue(&WPD_CLIENT_NAME, PCWSTR(app_name.as_ptr()))
                .map_err(win_err)?;
            client_info
                .SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1)
                .map_err(win_err)?;
            client_info
                .SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 0)
                .map_err(win_err)?;
            client_info
                .SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0)
                .map_err(win_err)?;
        }

        let device: IPortableDevice =
            unsafe { CoCreateInstance(&PortableDevice, None, CLSCTX_INPROC_SERVER) }
                .map_err(win_err)?;
        let wide_id = to_wide(device_id);
        unsafe { device.Open(PCWSTR(wide_id.as_ptr()), &client_info) }.map_err(win_err)?;
        Ok(Self(device))
    }
}

impl Drop for OpenedPortableDevice {
    fn drop(&mut self) {
        // SAFETY: Best-effort WPD session close on drop.
        unsafe {
            let _ = self.0.Close();
        }
    }
}

struct ComMtaGuard {
    should_uninit: bool,
}

impl ComMtaGuard {
    fn enter() -> io::Result<Self> {
        // SAFETY: Initializes COM MTA for the current worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(win_err(windows::core::Error::from(hr)))
        }
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Matches the successful `CoInitializeEx` call on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn take_co_pwstr(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `ptr` was allocated by COM/WPD via `CoTaskMemAlloc` and is NUL-terminated.
    let text = unsafe {
        let wide = ptr.as_wide();
        let s = OsString::from_wide(wide).to_string_lossy().into_owned();
        CoTaskMemFree(Some(ptr.0.cast()));
        s
    };
    Some(text)
}

fn to_wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn win_err(err: windows::core::Error) -> io::Error {
    io::Error::other(format!("WPD COM error: {err}"))
}
