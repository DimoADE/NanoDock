//! Native Win32 PnP removable hardware enumeration & safe ejection (`CM_Request_Device_EjectW`),
//! plus tray-icon identification for Windows "Safely Remove Hardware and Eject Media" (`hotplug.dll`).

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVCAP_DOCKDEVICE, CM_DEVCAP_EJECTSUPPORTED, CM_DEVCAP_REMOVABLE,
    CM_DEVCAP_SURPRISEREMOVALOK, CM_DEVNODE_STATUS_FLAGS, CM_DRP_CAPABILITIES, CM_DRP_CLASS,
    CM_DRP_DEVICEDESC, CM_DRP_FRIENDLYNAME, CM_GETIDLIST_FILTER_PRESENT,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_Get_DevNode_Registry_PropertyW,
    CM_Get_DevNode_Status, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_PROB,
    CM_Request_Device_EjectW, CR_REMOVE_VETOED, CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    DN_STARTED, HDEVINFO, PNP_VETO_TYPE, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    GetLogicalDriveStringsW, GetVolumeInformationW, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    GUID_DEVINTERFACE_CDROM, GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER,
    STORAGE_DEVICE_NUMBER,
};
use windows_core::{GUID, HSTRING, PCWSTR};

use crate::controls::shell_execute_with_result;
use crate::raii::OwnedHandle;
use crate::tray::TrayIconEntry;

/// Windows Explorer "Safely Remove Hardware and Eject Media" (`hotplug.dll`) tray icon GUID.
const SAFELY_REMOVE_TRAY_GUID: &str = "7820ae78-23e3-4229-82c1-e41cb67d5b9c";

const DRIVE_REMOVABLE_TYPE: u32 = 2;
const DRIVE_FIXED_TYPE: u32 = 3;
const DRIVE_CDROM_TYPE: u32 = 5;

/// Semantic hardware category for an ejectable removable device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovableDeviceKind {
    UsbDrive,
    OpticalDrive,
    ExternalDisk,
    UsbDevice,
}

/// One mounted Windows logical volume belonging to a removable PnP device (e.g. `D: USBCrossShare`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovableVolumeInfo {
    /// Drive letter with colon (e.g. `"D:"`).
    pub drive_letter: String,
    /// Root path suitable for opening in Explorer / NanoFiles (e.g. `"D:\\"`).
    pub root_path: String,
    /// Volume label when present (e.g. `"USBCrossShare"`).
    pub label: String,
    /// `true` when Windows reports `DRIVE_CDROM`.
    pub is_optical: bool,
}

/// One top-level safely ejectable PnP hardware device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovableDeviceInfo {
    /// Stable Windows PnP device instance ID passed to `CM_Locate_DevNodeW` / `CM_Request_Device_EjectW`.
    pub device_instance_id: String,
    /// Human-readable device name (`FriendlyName` or `DeviceDesc`).
    pub name: String,
    /// Hardware category used for iconography.
    pub kind: RemovableDeviceKind,
    /// Mounted logical drive letters hosted under this hardware node.
    pub volumes: Vec<RemovableVolumeInfo>,
}

/// Result of attempting safe kernel ejection via `CM_Request_Device_EjectW`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EjectDeviceOutcome {
    /// Kernel safely prepared the device for removal.
    Ejected,
    /// Windows or a running application vetoed removal (e.g. open file handles).
    Vetoed { reason: String },
}

struct OwnedDevInfo(HDEVINFO);

impl Drop for OwnedDevInfo {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
}

/// Returns `true` when `entry` is Windows' built-in "Safely Remove Hardware and Eject Media"
/// (`hotplug.dll`) system tray icon.
pub fn is_safely_remove_hardware_tray_entry(entry: &TrayIconEntry) -> bool {
    if let Some(guid) = entry.guid.as_deref() {
        let norm = guid.trim().trim_matches(['{', '}']).to_ascii_lowercase();
        if norm == SAFELY_REMOVE_TRAY_GUID {
            return true;
        }
    }
    let tip = entry.tooltip.to_lowercase();
    tip.contains("安全删除硬件")
        || tip.contains("安全地移除")
        || tip.contains("safely remove hardware")
        || tip.contains("eject media")
}

/// Opens Windows "Devices and Printers" (`control.exe /name Microsoft.DevicesAndPrinters`),
/// falling back to Settings -> Bluetooth & devices (`ms-settings:connecteddevices`).
pub fn open_devices_and_printers() -> bool {
    if shell_execute_with_result(
        None,
        "control.exe",
        Some("/name Microsoft.DevicesAndPrinters"),
    )
    .is_ok()
    {
        return true;
    }
    shell_execute_with_result(None, "ms-settings:connecteddevices", None).is_ok()
}

/// Returns `true` when a started PnP devnode's capability flags match Windows `hotplug.dll`
/// eligibility (`(REMOVABLE && !SURPRISEREMOVALOK && !DOCKDEVICE) || EJECTSUPPORTED`).
#[inline]
pub(crate) fn is_hotplug_eligible_capabilities(caps: u32) -> bool {
    let removable_non_surprise = (caps & CM_DEVCAP_REMOVABLE.0) != 0
        && (caps & CM_DEVCAP_SURPRISEREMOVALOK.0) == 0
        && (caps & CM_DEVCAP_DOCKDEVICE.0) == 0;
    let eject_supported = (caps & CM_DEVCAP_EJECTSUPPORTED.0) != 0;
    removable_non_surprise || eject_supported
}

pub(crate) fn classify_device_kind(
    class_name: &str,
    name: &str,
    volumes: &[RemovableVolumeInfo],
) -> RemovableDeviceKind {
    let class_lower = class_name.to_ascii_lowercase();
    let name_lower = name.to_ascii_lowercase();
    if class_lower == "cdrom"
        || name_lower.contains("cdrom")
        || name_lower.contains("cd-rom")
        || name_lower.contains("dvd")
        || volumes.iter().any(|v| v.is_optical)
    {
        RemovableDeviceKind::OpticalDrive
    } else if !volumes.is_empty() {
        if name_lower.contains("ssd")
            || name_lower.contains("nvme")
            || name_lower.contains("hdd")
            || name_lower.contains("disk")
        {
            RemovableDeviceKind::ExternalDisk
        } else {
            RemovableDeviceKind::UsbDrive
        }
    } else if class_lower == "diskdrive" || class_lower == "wpd" {
        RemovableDeviceKind::UsbDrive
    } else {
        RemovableDeviceKind::UsbDevice
    }
}

fn utf16_nul_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn query_storage_device_number(path: &str) -> Option<(u32, u32)> {
    let hpath = HSTRING::from(path);
    let raw = unsafe {
        CreateFileW(
            &hpath,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .ok()?;
    let handle = OwnedHandle::from_raw(raw)?;
    let mut sdn: STORAGE_DEVICE_NUMBER = unsafe { zeroed() };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            None,
            0,
            Some((&mut sdn as *mut STORAGE_DEVICE_NUMBER).cast::<c_void>()),
            size_of::<STORAGE_DEVICE_NUMBER>() as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() || returned < size_of::<STORAGE_DEVICE_NUMBER>() as u32 {
        return None;
    }
    Some((sdn.DeviceType, sdn.DeviceNumber))
}

fn collect_mounted_volumes_by_storage_key() -> HashMap<(u32, u32), Vec<RemovableVolumeInfo>> {
    let mut out: HashMap<(u32, u32), Vec<RemovableVolumeInfo>> = HashMap::new();
    let mut buf = [0u16; 256];
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 || len > buf.len() {
        return out;
    }
    for slice in buf[..len].split(|&c| c == 0) {
        if slice.len() < 2 {
            continue;
        }
        let root_path = String::from_utf16_lossy(slice);
        let root_h = HSTRING::from(&root_path);
        let drive_type = unsafe { GetDriveTypeW(&root_h) };
        if !matches!(
            drive_type,
            DRIVE_REMOVABLE_TYPE | DRIVE_FIXED_TYPE | DRIVE_CDROM_TYPE
        ) {
            continue;
        }
        let drive_letter = root_path.trim_end_matches('\\').to_string();
        let dev_path = format!(r"\\.\{drive_letter}");
        let Some(key) = query_storage_device_number(&dev_path) else {
            continue;
        };
        let mut label_buf = [0u16; 128];
        let label = if unsafe {
            GetVolumeInformationW(&root_h, Some(&mut label_buf), None, None, None, None)
        }
        .is_ok()
        {
            utf16_nul_to_string(&label_buf)
        } else {
            String::new()
        };
        out.entry(key).or_default().push(RemovableVolumeInfo {
            drive_letter,
            root_path,
            label,
            is_optical: drive_type == DRIVE_CDROM_TYPE,
        });
    }
    out
}

fn map_interface_devinsts(
    class_guid: &GUID,
    volumes_by_key: &HashMap<(u32, u32), Vec<RemovableVolumeInfo>>,
    out: &mut HashMap<u32, Vec<RemovableVolumeInfo>>,
) {
    let Ok(raw_info) = (unsafe {
        SetupDiGetClassDevsW(
            Some(class_guid),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return;
    };
    let dev_info = OwnedDevInfo(raw_info);
    let mut index = 0u32;
    loop {
        let mut iface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInterfaces(dev_info.0, None, class_guid, index, &mut iface) }
            .is_err()
        {
            break;
        }
        index += 1;
        let mut needed = 0u32;
        let _ = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                dev_info.0,
                &iface,
                None,
                0,
                Some(&mut needed),
                None,
            )
        };
        if needed < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 || needed > 8192 {
            continue;
        }
        let mut detail_buf = vec![0u8; needed as usize];
        let detail_ptr = detail_buf
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        unsafe {
            (*detail_ptr).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        let mut dev_data = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                dev_info.0,
                &iface,
                Some(detail_ptr),
                needed,
                None,
                Some(&mut dev_data),
            )
        }
        .is_err()
        {
            continue;
        }
        let path_w = unsafe {
            let start = std::ptr::addr_of!((*detail_ptr).DevicePath).cast::<u16>();
            let byte_off = start as usize - detail_buf.as_ptr() as usize;
            let max_units = (detail_buf.len().saturating_sub(byte_off)) / 2;
            std::slice::from_raw_parts(start, max_units)
        };
        let path = utf16_nul_to_string(path_w);
        if let Some(key) = query_storage_device_number(&path)
            && let Some(vols) = volumes_by_key.get(&key)
        {
            out.entry(dev_data.DevInst)
                .or_default()
                .extend(vols.iter().cloned());
        }
    }
}

fn read_devnode_u32(dev_inst: u32, property: u32) -> Option<u32> {
    let mut val = 0u32;
    let mut len = size_of::<u32>() as u32;
    let cr = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            dev_inst,
            property,
            None,
            Some((&mut val as *mut u32).cast::<c_void>()),
            &mut len,
            0,
        )
    };
    (cr == CR_SUCCESS).then_some(val)
}

fn read_devnode_string(dev_inst: u32, property: u32) -> Option<String> {
    let mut buf = [0u16; 260];
    let mut len = (buf.len() * 2) as u32;
    let cr = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            dev_inst,
            property,
            None,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            &mut len,
            0,
        )
    };
    if cr != CR_SUCCESS || len < 2 {
        return None;
    }
    let units = (len as usize / 2).min(buf.len());
    let text = utf16_nul_to_string(&buf[..units]);
    (!text.is_empty()).then_some(text)
}

fn is_devinst_ancestor(candidate_ancestor: u32, mut node: u32) -> bool {
    for _ in 0..10 {
        if node == candidate_ancestor {
            return true;
        }
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS || parent == 0 {
            break;
        }
        node = parent;
    }
    false
}

fn has_eligible_ancestor(dev_inst: u32, eligible_set: &HashSet<u32>) -> bool {
    let mut node = dev_inst;
    for _ in 0..10 {
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS || parent == 0 {
            break;
        }
        if eligible_set.contains(&parent) {
            return true;
        }
        node = parent;
    }
    false
}

/// Enumerates all currently connected Windows PnP devices eligible for "Safely Remove Hardware",
/// along with any mounted logical drive letters hosted under each device.
///
/// Intended to run on a background worker thread (`submit_mta`), never on the UI thread.
pub fn enumerate_removable_devices() -> Vec<RemovableDeviceInfo> {
    let mut list_len = 0u32;
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut list_len, PCWSTR::null(), CM_GETIDLIST_FILTER_PRESENT) }
        != CR_SUCCESS
        || list_len <= 1
    {
        return Vec::new();
    }
    let mut id_buf = vec![0u16; list_len as usize];
    if unsafe { CM_Get_Device_ID_ListW(PCWSTR::null(), &mut id_buf, CM_GETIDLIST_FILTER_PRESENT) }
        != CR_SUCCESS
    {
        return Vec::new();
    }

    let mut eligible_nodes: Vec<(u32, String)> = Vec::new();
    let mut eligible_set: HashSet<u32> = HashSet::new();
    for raw_id in id_buf.split(|&c| c == 0) {
        if raw_id.is_empty() {
            continue;
        }
        let id = String::from_utf16_lossy(raw_id);
        let id_h = HSTRING::from(&id);
        let mut dev_inst = 0u32;
        if unsafe { CM_Locate_DevNodeW(&mut dev_inst, &id_h, CM_LOCATE_DEVNODE_NORMAL) }
            != CR_SUCCESS
        {
            continue;
        }
        let mut status = CM_DEVNODE_STATUS_FLAGS::default();
        let mut problem = CM_PROB::default();
        if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, dev_inst, 0) } != CR_SUCCESS {
            continue;
        }
        if (status.0 & DN_STARTED.0) == 0 || problem.0 != 0 {
            continue;
        }
        let caps = read_devnode_u32(dev_inst, CM_DRP_CAPABILITIES).unwrap_or(0);
        if is_hotplug_eligible_capabilities(caps) && eligible_set.insert(dev_inst) {
            eligible_nodes.push((dev_inst, id));
        }
    }

    if eligible_nodes.is_empty() {
        return Vec::new();
    }

    let volumes_by_key = collect_mounted_volumes_by_storage_key();
    let mut volumes_by_devinst: HashMap<u32, Vec<RemovableVolumeInfo>> = HashMap::new();
    if !volumes_by_key.is_empty() {
        map_interface_devinsts(&GUID_DEVINTERFACE_DISK, &volumes_by_key, &mut volumes_by_devinst);
        map_interface_devinsts(&GUID_DEVINTERFACE_CDROM, &volumes_by_key, &mut volumes_by_devinst);
    }

    let mut devices = Vec::new();
    for (dev_inst, instance_id) in eligible_nodes {
        // Only surface top-level removable nodes (children roll up under their parent, just like `hotplug.dll`).
        if has_eligible_ancestor(dev_inst, &eligible_set) {
            continue;
        }
        let name = read_devnode_string(dev_inst, CM_DRP_FRIENDLYNAME)
            .or_else(|| read_devnode_string(dev_inst, CM_DRP_DEVICEDESC))
            .unwrap_or_else(|| instance_id.clone());
        let class_name = read_devnode_string(dev_inst, CM_DRP_CLASS).unwrap_or_default();

        let mut volumes: Vec<RemovableVolumeInfo> = Vec::new();
        let mut seen_letters: HashSet<String> = HashSet::new();
        for (&vol_dev, vol_list) in &volumes_by_devinst {
            if is_devinst_ancestor(dev_inst, vol_dev) {
                for v in vol_list {
                    if seen_letters.insert(v.drive_letter.clone()) {
                        volumes.push(v.clone());
                    }
                }
            }
        }
        volumes.sort_by(|a, b| a.drive_letter.cmp(&b.drive_letter));
        let kind = classify_device_kind(&class_name, &name, &volumes);
        devices.push(RemovableDeviceInfo {
            device_instance_id: instance_id,
            name,
            kind,
            volumes,
        });
    }

    devices.sort_by(|a, b| {
        b.volumes
            .is_empty()
            .cmp(&a.volumes.is_empty())
            .reverse()
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    devices
}

/// Safely ejects the PnP hardware node identified by `device_instance_id` via
/// `CM_Request_Device_EjectW`.
pub fn eject_removable_device(device_instance_id: &str) -> Result<EjectDeviceOutcome, String> {
    let trimmed = device_instance_id.trim();
    if trimmed.is_empty() {
        return Err("empty device instance id".into());
    }
    let id_h = HSTRING::from(trimmed);
    let mut dev_inst = 0u32;
    let loc = unsafe { CM_Locate_DevNodeW(&mut dev_inst, &id_h, CM_LOCATE_DEVNODE_NORMAL) };
    if loc != CR_SUCCESS {
        return Err(format!("CM_Locate_DevNodeW failed: 0x{:08x}", loc.0));
    }
    let mut veto_type = PNP_VETO_TYPE::default();
    let mut veto_buf = [0u16; 260];
    let cr = unsafe {
        CM_Request_Device_EjectW(dev_inst, Some(&mut veto_type), Some(&mut veto_buf), 0)
    };
    if cr == CR_SUCCESS {
        Ok(EjectDeviceOutcome::Ejected)
    } else if cr == CR_REMOVE_VETOED {
        let veto = utf16_nul_to_string(&veto_buf);
        Ok(EjectDeviceOutcome::Vetoed { reason: veto })
    } else {
        Err(format!("CM_Request_Device_EjectW failed: 0x{:08x}", cr.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_entry_matches_safely_remove_guid_and_localized_tooltips() {
        let by_guid = TrayIconEntry {
            guid: Some("{7820AE78-23E3-4229-82C1-E41CB67D5B9C}".into()),
            ..TrayIconEntry::default()
        };
        assert!(is_safely_remove_hardware_tray_entry(&by_guid));

        let by_zh = TrayIconEntry {
            tooltip: "安全删除硬件并弹出媒体".into(),
            ..TrayIconEntry::default()
        };
        assert!(is_safely_remove_hardware_tray_entry(&by_zh));

        let by_en = TrayIconEntry {
            tooltip: "Safely Remove Hardware and Eject Media".into(),
            ..TrayIconEntry::default()
        };
        assert!(is_safely_remove_hardware_tray_entry(&by_en));

        let unrelated = TrayIconEntry {
            tooltip: "Steam".into(),
            exe_name: "steam.exe".into(),
            ..TrayIconEntry::default()
        };
        assert!(!is_safely_remove_hardware_tray_entry(&unrelated));
    }

    #[test]
    fn hotplug_capability_and_kind_classification_match_windows_rules() {
        assert!(is_hotplug_eligible_capabilities(CM_DEVCAP_REMOVABLE.0));
        assert!(!is_hotplug_eligible_capabilities(
            CM_DEVCAP_REMOVABLE.0 | CM_DEVCAP_SURPRISEREMOVALOK.0
        ));
        assert!(is_hotplug_eligible_capabilities(CM_DEVCAP_EJECTSUPPORTED.0));
        assert!(!is_hotplug_eligible_capabilities(
            CM_DEVCAP_REMOVABLE.0 | CM_DEVCAP_DOCKDEVICE.0
        ));

        let cd_vol = RemovableVolumeInfo {
            drive_letter: "D:".into(),
            root_path: r"D:\".into(),
            label: "USBCrossShare".into(),
            is_optical: true,
        };
        assert_eq!(
            classify_device_kind("CDROM", "KMFU CDROM", &[cd_vol]),
            RemovableDeviceKind::OpticalDrive
        );
        assert_eq!(
            classify_device_kind("Net", "AIC 8800D80", &[]),
            RemovableDeviceKind::UsbDevice
        );
    }
}
