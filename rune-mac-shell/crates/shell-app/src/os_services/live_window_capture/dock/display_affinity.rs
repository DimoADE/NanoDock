//! Virtual / remote display adapter detection for `SetWindowDisplayAffinity` safety.
//!
//! On virtual display adapters and remote-control Indirect Display Drivers (IDD) — such as
//! NetEase UU Remote (`GameViewer Virtual Display Adapter`), Sunlogin (`OrayIddDriver`),
//! ToDesk, Parsec, or `IddSampleDriver` — calling `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`
//! on a `WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED` DirectComposition window removes the entire
//! window from the remote/virtual scan-out stream, making the Dock invisible.
//!
//! Simply skipping `WDA_EXCLUDEFROMCAPTURE` while continuing full-monitor WGC capture would feed
//! the Dock back into its own glass texture (infinite mirror recursion). Instead, targets hosted
//! on a virtual display adapter automatically degrade to `effective_allow_screenshots = true`,
//! routing capture through the per-window / multi-layer GPU compositor which naturally excludes
//! the Dock's own HWND without touching display affinity.

use std::collections::HashSet;
use std::mem::size_of;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromRect,
};
use windows_core::PCWSTR;

const MAX_DISPLAY_ADAPTER_ENUM: u32 = 256;
const MAX_MONITORS_PER_ADAPTER: u32 = 16;
const VIRTUAL_ADAPTER_CACHE_TTL: Duration = Duration::from_secs(3);
const VIRTUAL_ADAPTER_CACHE_MAX_ENTRIES: usize = 16;

const VIRTUAL_ADAPTER_NAME_KEYWORDS: &[&str] = &[
    "gameviewer",
    "orayidd",
    "todesk",
    "parsec",
    "virtual display",
    "virtual monitor",
    "iddsample",
    "iddcx",
    "spacedesk",
    "deskreen",
    "sunlogin",
    "anydesk",
    "rustdesk",
    "mirage driver",
    "usb mobile monitor",
    "indirect display",
    "mttvdd",
    "sudovda",
    "amyuni",
    "luminoncore",
    "microsoft remote display",
    "rdpudd",
];

const VIRTUAL_DEVICE_ID_KEYWORDS: &[&str] = &[
    "root\\display",
    "root#display",
    "root\\idd",
    "root#idd",
    "iddcx",
    "indirectdisplay",
    "gameviewer",
    "orayidd",
    "todesk",
    "parsec",
    "spacedesk",
    "sunlogin",
    "anydesk",
    "rustdesk",
    "mttvdd",
    "sudovda",
    "luminoncore",
    "rdpudd",
];

#[derive(Debug, Clone)]
struct VirtualAdapterMatch {
    monitor_device: String,
    adapter_name: String,
    device_id: String,
}

#[derive(Clone, Copy)]
struct CachedRectAdapter {
    rect: (i32, i32, i32, i32),
    on_virtual_adapter: bool,
    checked_at: Instant,
}

static LOGGED_VIRTUAL_ADAPTERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static VIRTUAL_ADAPTER_CACHE: OnceLock<Mutex<Vec<CachedRectAdapter>>> = OnceLock::new();

/// Returns `true` when the display adapter name or hardware device ID matches a known virtual /
/// remote display adapter (IDD / mirror / remote desktop driver).
pub(super) fn is_virtual_display_adapter(adapter_name: &str, device_id: &str) -> bool {
    let name_lower = adapter_name.to_ascii_lowercase();
    if VIRTUAL_ADAPTER_NAME_KEYWORDS
        .iter()
        .any(|kw| name_lower.contains(kw))
    {
        return true;
    }
    let id_lower = device_id.to_ascii_lowercase();
    VIRTUAL_DEVICE_ID_KEYWORDS
        .iter()
        .any(|kw| id_lower.contains(kw))
}

/// Resolves the effective `allow_screenshots` policy for a capture target.
///
/// On virtual display adapters, forces `true` so capture uses per-window compositing instead of
/// `Source::Monitor` + `WDA_EXCLUDEFROMCAPTURE`. Physical displays preserve the user's setting.
pub(super) const fn resolve_effective_allow_screenshots(
    requested_allow_screenshots: bool,
    on_virtual_adapter: bool,
) -> bool {
    requested_allow_screenshots || on_virtual_adapter
}

fn log_virtual_adapter_fallback_once(matched: &VirtualAdapterMatch) {
    let key = format!(
        "{}|{}|{}",
        matched.monitor_device, matched.adapter_name, matched.device_id
    );
    let seen = LOGGED_VIRTUAL_ADAPTERS.get_or_init(|| Mutex::new(HashSet::new()));
    let should_log = seen
        .lock()
        .map(|mut set| set.insert(key))
        .unwrap_or(false);
    if should_log {
        shell_win32::log_warn(format!(
            "[Glass] virtual display adapter detected on {} (adapter='{}', id='{}'); \
             skipping WDA_EXCLUDEFROMCAPTURE and degrading to per-window backdrop capture \
             so Dock remains visible on virtual/remote displays",
            matched.monitor_device, matched.adapter_name, matched.device_id
        ));
    }
}

fn query_monitor_virtual_adapter_info(
    pos: (i32, i32),
    size: (i32, i32),
) -> Option<VirtualAdapterMatch> {
    let bounds = RECT {
        left: pos.0,
        top: pos.1,
        right: pos.0.saturating_add(size.0.max(1)),
        bottom: pos.1.saturating_add(size.1.max(1)),
    };
    let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>()) }
        .as_bool()
    {
        return None;
    }
    let monitor_device = shell_win32::utf16_slice_to_string(&info.szDevice);
    if monitor_device.is_empty() {
        return None;
    }

    // Enumerate display adapters (`lpDevice = NULL`) and match `DeviceName == szDevice` to read
    // the adapter driver's `DeviceString` (e.g. `GameViewer Virtual Display Adapter`) and
    // `DeviceID` (e.g. `ROOT\DISPLAY\...`). Passing `szDevice` directly only queries the monitor
    // node, which often reports `Generic PnP Monitor`.
    for idx in 0..MAX_DISPLAY_ADAPTER_ENUM {
        let mut dd = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0) }.as_bool() {
            break;
        }
        let dev_name = shell_win32::utf16_slice_to_string(&dd.DeviceName);
        if !dev_name.eq_ignore_ascii_case(&monitor_device) {
            continue;
        }
        let adapter_name = shell_win32::utf16_slice_to_string(&dd.DeviceString);
        let device_id = shell_win32::utf16_slice_to_string(&dd.DeviceID);
        if is_virtual_display_adapter(&adapter_name, &device_id) {
            return Some(VirtualAdapterMatch {
                monitor_device,
                adapter_name,
                device_id,
            });
        }
        break;
    }

    // Supplemental monitor-level query for drivers that expose virtual metadata on the monitor
    // node attached to `szDevice`.
    let dev_ptr = PCWSTR(info.szDevice.as_ptr());
    for idx in 0..MAX_MONITORS_PER_ADAPTER {
        let mut mon_dd = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(dev_ptr, idx, &mut mon_dd, 0) }.as_bool() {
            break;
        }
        let mon_name = shell_win32::utf16_slice_to_string(&mon_dd.DeviceString);
        let mon_id = shell_win32::utf16_slice_to_string(&mon_dd.DeviceID);
        if is_virtual_display_adapter(&mon_name, &mon_id) {
            return Some(VirtualAdapterMatch {
                monitor_device,
                adapter_name: mon_name,
                device_id: mon_id,
            });
        }
    }

    None
}

fn update_rect_cache(rect: (i32, i32, i32, i32), on_virtual_adapter: bool, now: Instant) {
    let cache = VIRTUAL_ADAPTER_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut entries) = cache.lock() {
        if let Some(existing) = entries.iter_mut().find(|e| e.rect == rect) {
            existing.on_virtual_adapter = on_virtual_adapter;
            existing.checked_at = now;
        } else {
            if entries.len() >= VIRTUAL_ADAPTER_CACHE_MAX_ENTRIES {
                entries.remove(0);
            }
            entries.push(CachedRectAdapter {
                rect,
                on_virtual_adapter,
                checked_at: now,
            });
        }
    }
}

/// Queries Win32 directly for whether the monitor containing `(pos, size)` is backed by a virtual
/// / remote display adapter, updating the shared rect cache and logging a throttled warning once
/// per adapter when a virtual display is detected.
pub(super) fn monitor_uses_virtual_display_adapter_for_rect(
    pos: (i32, i32),
    size: (i32, i32),
) -> bool {
    let is_virtual = if let Some(info) = query_monitor_virtual_adapter_info(pos, size) {
        log_virtual_adapter_fallback_once(&info);
        true
    } else {
        false
    };
    update_rect_cache((pos.0, pos.1, size.0, size.1), is_virtual, Instant::now());
    is_virtual
}

/// Cached variant for high-frequency UI syncs (e.g. hover magnification lens updates) so
/// `BackdropCapture::sync_with_lens` stays synchronized with the worker's virtual-adapter decision
/// without enumerating Win32 display devices on every frame.
pub(super) fn monitor_uses_virtual_display_adapter_cached(
    pos: (i32, i32),
    size: (i32, i32),
) -> bool {
    let key = (pos.0, pos.1, size.0, size.1);
    let cache = VIRTUAL_ADAPTER_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(entries) = cache.lock()
        && let Some(entry) = entries.iter().find(|e| e.rect == key)
        && entry.checked_at.elapsed() < VIRTUAL_ADAPTER_CACHE_TTL
    {
        return entry.on_virtual_adapter;
    }
    monitor_uses_virtual_display_adapter_for_rect(pos, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_remote_and_virtual_display_adapters_case_insensitively() {
        let virtual_cases = [
            ("GameViewer Virtual Display Adapter", "PCI\\VEN_0000"),
            ("gameviewer display", ""),
            ("OrayIddDriver Device", "ROOT\\DISPLAY\\0000"),
            ("ToDesk Virtual Display Adapter", ""),
            ("Parsec Virtual Display Adapter", "ROOT\\DISPLAY\\0001"),
            ("Virtual Display Driver", ""),
            ("IddSampleDriver Device", "ROOT\\IDD\\0000"),
            ("spacedesk Graphics Adapter", ""),
            ("Deskreen Virtual Display", ""),
            ("Sunlogin Virtual Monitor", ""),
            ("AnyDesk Indirect Display", ""),
            ("RustDesk Virtual Display", ""),
            ("DemoForge Mirage Driver", ""),
            ("Amyuni USB Mobile Monitor Virtual Display", ""),
            ("MttVDD", ""),
            ("SudoVDA", ""),
            ("LuminonCore IDDCX Adapter", ""),
            ("Microsoft Remote Display Adapter", ""),
            ("RDPUDD Chained DD", ""),
            ("Generic PnP Monitor", "ROOT\\DISPLAY\\0002"),
            ("Generic PnP Monitor", "ROOT\\IDDCX\\0000"),
            ("Unknown Adapter", "PCI\\VEN_0000&GameViewer"),
            ("Unknown Adapter", "ROOT#DISPLAY#0001"),
        ];
        for (adapter, device_id) in virtual_cases {
            assert!(
                is_virtual_display_adapter(adapter, device_id),
                "expected virtual adapter match for adapter='{adapter}', id='{device_id}'"
            );
        }
    }

    #[test]
    fn preserves_physical_gpu_adapters_and_basic_display() {
        let physical_cases = [
            (
                "NVIDIA GeForce RTX 4090",
                "PCI\\VEN_10DE&DEV_2684&SUBSYS_167A10DE&REV_A1",
            ),
            (
                "NVIDIA Quadro RTX 4000",
                "PCI\\VEN_10DE&DEV_1EB1&SUBSYS_12A010DE&REV_A1",
            ),
            (
                "Intel(R) UHD Graphics 770",
                "PCI\\VEN_8086&DEV_4680&SUBSYS_86941043&REV_0C",
            ),
            (
                "Intel(R) Iris(R) Xe Graphics",
                "PCI\\VEN_8086&DEV_9A49&SUBSYS_09911028&REV_01",
            ),
            (
                "Intel(R) Arc(TM) A770 Graphics",
                "PCI\\VEN_8086&DEV_56A0&SUBSYS_10208086&REV_08",
            ),
            (
                "AMD Radeon RX 7900 XTX",
                "PCI\\VEN_1002&DEV_744C&SUBSYS_0E3A1002&REV_C8",
            ),
            (
                "AMD Radeon(TM) Graphics",
                "PCI\\VEN_1002&DEV_1638&SUBSYS_10021002&REV_C6",
            ),
            ("Microsoft Basic Display Adapter", "ROOT\\BASICDISPLAY"),
            ("Generic PnP Monitor", "MONITOR\\DELA1B2\\{00000000}\\0001"),
            ("", ""),
        ];
        for (adapter, device_id) in physical_cases {
            assert!(
                !is_virtual_display_adapter(adapter, device_id),
                "unexpected virtual match for physical adapter='{adapter}', id='{device_id}'"
            );
        }
    }

    #[test]
    fn resolve_effective_allow_screenshots_forces_true_only_on_virtual_adapters() {
        assert!(!resolve_effective_allow_screenshots(false, false));
        assert!(resolve_effective_allow_screenshots(false, true));
        assert!(resolve_effective_allow_screenshots(true, false));
        assert!(resolve_effective_allow_screenshots(true, true));
    }
}
