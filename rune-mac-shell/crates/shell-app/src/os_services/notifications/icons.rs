//! Multi-tier straight-alpha `48×48` RGBA icon extraction and cache (`appLogoOverride` ->
//! WinRT `AppDisplayInfo::GetLogo` -> `shell:AppsFolder\<AUMID>` / `.exe`).
//!
//! # COM Apartment Discipline
//! - Pure cache lookups, direct image-file decoding (`load_image_icon_from_path_no_shell_fallback`),
//!   and WinRT `AppDisplayInfo::GetLogo` execute on the caller's MTA thread.
//! - All STA-only Shell COM extraction (`extract_icon_from_path` -> `IShellItemImageFactory` /
//!   `IShellLinkW` / `SHGetFileInfoW`) is strictly routed onto a dedicated STA worker thread
//!   (`notif-icon-sta`) with bounded timeout so MTA pool threads never trigger `RPC_E_CHANGED_MODE`
//!   or stall `NOTIFICATIONS_BUSY` on cross-apartment marshaling.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, UNIX_EPOCH};

use crossbeam_channel::{Sender, bounded};
use shell_win32::{extract_icon_from_path, load_image_icon_from_path_no_shell_fallback};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

use super::super::app_discovery::extract_app_display_logo_straight_rgba_on_mta;
use super::super::raii_handles::is_process_shutting_down;
use super::types::NOTIFICATION_ICON_PX;

type NotificationIconPixels = (u32, u32, Vec<u8>);
type NotificationIconCacheMap = HashMap<String, NotificationIconPixels>;

const STA_ICON_QUEUE_CAPACITY: usize = 64;
const STA_ICON_EXTRACT_TIMEOUT: Duration = Duration::from_secs(2);

static ICON_CACHE: OnceLock<Mutex<NotificationIconCacheMap>> = OnceLock::new();
static STA_ICON_WORKER: OnceLock<Option<Sender<StaIconRequest>>> = OnceLock::new();

struct StaComGuard {
    should_uninit: bool,
}

impl StaComGuard {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self {
            should_uninit: hr.is_ok(),
        }
    }
}

impl Drop for StaComGuard {
    fn drop(&mut self) {
        if self.should_uninit && !is_process_shutting_down() {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct StaIconRequest {
    logo_shell_path: Option<PathBuf>,
    secondary_shell_path: Option<PathBuf>,
    app_id: String,
    parent_id: Option<String>,
    is_win_sec: bool,
    reply: mpsc::SyncSender<Option<NotificationIconPixels>>,
}

fn sta_icon_worker_tx() -> Option<&'static Sender<StaIconRequest>> {
    STA_ICON_WORKER
        .get_or_init(|| {
            let (tx, rx) = bounded::<StaIconRequest>(STA_ICON_QUEUE_CAPACITY);
            let spawned = std::thread::Builder::new()
                .name("notif-icon-sta".to_string())
                .spawn(move || {
                    let _sta = StaComGuard::enter();
                    while let Ok(req) = rx.recv() {
                        let resolved = resolve_shell_icon_on_sta(&req);
                        let _ = req.reply.try_send(resolved);
                    }
                });
            spawned.ok().map(|_| tx)
        })
        .as_ref()
}

fn icon_cache() -> &'static Mutex<NotificationIconCacheMap> {
    ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_lookup_icon(key: &str) -> Option<NotificationIconPixels> {
    icon_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .cloned()
}

fn cache_store_icon(key: String, val: NotificationIconPixels) {
    let mut map = icon_cache().lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= 128 && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, val);
}

fn file_fingerprint(path: &str) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    Some((meta.len(), mtime_ms))
}

fn load_direct_image_file_straight_rgba(path: &str) -> Option<NotificationIconPixels> {
    let p = Path::new(path);
    if !p.is_file() {
        return None;
    }
    let icon = load_image_icon_from_path_no_shell_fallback(p, NOTIFICATION_ICON_PX).ok()?;
    let straight = icon.to_straight_rgba();
    Some((icon.width, icon.height, straight))
}

/// Only allow Shell icon extraction for explicit executable/shortcut/ICO files; NEVER fall back
/// to Shell `SIIGBF_ICONONLY` on extensionless/temporary/image avatar files (which returns the
/// blank white document placeholder icon).
fn shell_extractable_file_path(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if !p.is_file() {
        return None;
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "exe" | "dll" | "lnk" | "ico").then(|| p.to_path_buf())
}

fn extract_shell_path_icon_on_sta(path: &Path) -> Option<NotificationIconPixels> {
    let icon = extract_icon_from_path(path, NOTIFICATION_ICON_PX).ok()?;
    let straight = icon.to_straight_rgba();
    Some((icon.width, icon.height, straight))
}

fn extract_shell_aumid_icon_on_sta(aumid: &str) -> Option<NotificationIconPixels> {
    let clean = aumid.trim();
    if clean.is_empty() {
        return None;
    }
    // 1. Direct filesystem `.exe` path (if primary_id is a path)
    if (clean.contains('\\') || clean.contains('/'))
        && Path::new(clean).is_file()
        && let Some(hit) = extract_shell_path_icon_on_sta(Path::new(clean))
    {
        return Some(hit);
    }
    // 2. Shell `shell:AppsFolder\<AUMID>` extraction (works for UWP, MSIX, and Electron/Win32 AUMIDs)
    let virtual_path = PathBuf::from(format!(r"shell:AppsFolder\{clean}"));
    extract_shell_path_icon_on_sta(&virtual_path)
}

fn is_windows_security_identifier(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    lower.contains("sechealthui")
        || lower.contains("securityhealth")
        || lower.contains("windowsdefender")
        || lower.contains("windows.defender")
        || lower.contains("securityandmaintenance")
        || lower.contains("windows security")
        || id.contains("安全中心")
}

/// Extracts the real Windows Security shield icon from the local OS (`Microsoft.SecHealthUI`
/// UWP/MSIX package on Windows 11, legacy `Microsoft.Windows.SecHealthUI`, or
/// `%SystemRoot%\System32\SecurityHealthSystray.exe`) so Windows Security notifications render
/// their authentic icon instead of a single-letter `"S"` fallback badge.
fn extract_windows_security_icon_on_sta() -> Option<NotificationIconPixels> {
    const AUMID_CANDIDATES: &[&str] = &[
        "Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI",
        "Microsoft.Windows.SecHealthUI_cw5n1h2txyewy!SecHealthUI",
    ];
    for aumid in AUMID_CANDIDATES {
        let virtual_path = PathBuf::from(format!(r"shell:AppsFolder\{aumid}"));
        if let Some(hit) = extract_shell_path_icon_on_sta(&virtual_path) {
            return Some(hit);
        }
    }
    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    for exe in ["SecurityHealthSystray.exe", "SecurityHealthUI.exe"] {
        let path = sys_root.join("System32").join(exe);
        if path.is_file()
            && let Some(hit) = extract_shell_path_icon_on_sta(&path)
        {
            return Some(hit);
        }
    }
    None
}

fn resolve_shell_icon_on_sta(req: &StaIconRequest) -> Option<NotificationIconPixels> {
    req.logo_shell_path
        .as_deref()
        .and_then(extract_shell_path_icon_on_sta)
        .or_else(|| {
            req.secondary_shell_path
                .as_deref()
                .and_then(extract_shell_path_icon_on_sta)
        })
        .or_else(|| extract_shell_aumid_icon_on_sta(&req.app_id))
        .or_else(|| {
            req.parent_id
                .as_deref()
                .and_then(extract_shell_aumid_icon_on_sta)
        })
        .or_else(|| req.is_win_sec.then(extract_windows_security_icon_on_sta).flatten())
}

fn dispatch_shell_icon_to_sta(
    logo_override_path: Option<&str>,
    secondary_icon_path: Option<&str>,
    app_id: &str,
    parent_id: Option<&str>,
    is_win_sec: bool,
    timeout: Duration,
) -> Option<NotificationIconPixels> {
    if timeout.is_zero() || is_process_shutting_down() {
        return None;
    }
    let logo_shell_path = logo_override_path.and_then(shell_extractable_file_path);
    let secondary_shell_path = secondary_icon_path
        .filter(|sec| Some(*sec) != logo_override_path)
        .and_then(shell_extractable_file_path);
    let clean_app_id = app_id.trim();
    let clean_parent_id = parent_id.map(str::trim).filter(|s| !s.is_empty());
    if logo_shell_path.is_none()
        && secondary_shell_path.is_none()
        && clean_app_id.is_empty()
        && clean_parent_id.is_none()
        && !is_win_sec
    {
        return None;
    }

    let tx = sta_icon_worker_tx()?;
    let (reply_tx, reply_rx) = mpsc::sync_channel::<Option<NotificationIconPixels>>(1);
    let req = StaIconRequest {
        logo_shell_path,
        secondary_shell_path,
        app_id: clean_app_id.to_string(),
        parent_id: clean_parent_id.map(str::to_string),
        is_win_sec,
        reply: reply_tx,
    };
    if tx.try_send(req).is_err() {
        return None;
    }
    reply_rx
        .recv_timeout(timeout.min(STA_ICON_EXTRACT_TIMEOUT))
        .ok()
        .flatten()
}

pub(super) fn resolve_notification_icon_on_mta_with_sta_budget(
    icon_key: &str,
    logo_override_path: Option<&str>,
    secondary_icon_path: Option<&str>,
    winrt_display_info: Option<&windows::ApplicationModel::AppDisplayInfo>,
    app_id: &str,
    parent_id: Option<&str>,
    sta_budget: Duration,
) -> Option<NotificationIconPixels> {
    let effective_cache_key = match logo_override_path.and_then(file_fingerprint) {
        Some((len, mtime_ms)) => format!("{icon_key}#{len}:{mtime_ms}"),
        None => icon_key.to_string(),
    };
    if let Some(cached) = cache_lookup_icon(&effective_cache_key) {
        return Some(cached);
    }

    let is_win_sec = is_windows_security_identifier(app_id)
        || parent_id.is_some_and(is_windows_security_identifier)
        || is_windows_security_identifier(icon_key);

    // 1. MTA-safe fast paths: direct image decoding & WinRT AppDisplayInfo::GetLogo.
    let resolved = logo_override_path
        .and_then(load_direct_image_file_straight_rgba)
        .or_else(|| {
            secondary_icon_path
                .filter(|sec| Some(*sec) != logo_override_path)
                .and_then(load_direct_image_file_straight_rgba)
        })
        .or_else(|| {
            winrt_display_info
                .and_then(|d| extract_app_display_logo_straight_rgba_on_mta(d, NOTIFICATION_ICON_PX))
        })
        // 2. STA-only Shell COM fallback (`extract_icon_from_path` / `shell:AppsFolder\<AUMID>`),
        //    strictly routed off MTA pool threads onto `notif-icon-sta` with bounded timeout.
        .or_else(|| {
            dispatch_shell_icon_to_sta(
                logo_override_path,
                secondary_icon_path,
                app_id,
                parent_id,
                is_win_sec,
                sta_budget,
            )
        });

    // Cache positive hits only so transiently unreadable/empty avatar files can resolve on retry.
    if let Some(ref hit) = resolved {
        cache_store_icon(effective_cache_key, hit.clone());
    }
    resolved
}

pub(super) fn resolve_notification_icon_on_mta(
    icon_key: &str,
    logo_override_path: Option<&str>,
    secondary_icon_path: Option<&str>,
    winrt_display_info: Option<&windows::ApplicationModel::AppDisplayInfo>,
    app_id: &str,
    parent_id: Option<&str>,
) -> Option<NotificationIconPixels> {
    resolve_notification_icon_on_mta_with_sta_budget(
        icon_key,
        logo_override_path,
        secondary_icon_path,
        winrt_display_info,
        app_id,
        parent_id,
        STA_ICON_EXTRACT_TIMEOUT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_security_identifier_matches_modern_and_legacy_toast_aumids() {
        assert!(is_windows_security_identifier("Windows.SystemToast.SecurityAndMaintenance"));
        assert!(is_windows_security_identifier("Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI"));
        assert!(is_windows_security_identifier("Microsoft.Windows.SecHealthUI_cw5n1h2txyewy!SecHealthUI"));
        assert!(is_windows_security_identifier("Windows.Defender.SecurityCenter"));
        assert!(is_windows_security_identifier("SecurityHealth"));
        assert!(is_windows_security_identifier("Windows 安全中心"));
        assert!(!is_windows_security_identifier("NanoDock.Bluetooth"));
        assert!(!is_windows_security_identifier("com.tencent.xin"));
    }

    #[test]
    fn windows_security_notification_resolves_real_non_empty_icon_on_windows() {
        let icon = resolve_notification_icon_on_mta(
            "windows.systemtoast.securityandmaintenance",
            None,
            None,
            None,
            "Windows.SystemToast.SecurityAndMaintenance",
            None,
        )
        .expect("Windows Security real shield icon should resolve on Windows");
        assert_eq!(icon.0, NOTIFICATION_ICON_PX);
        assert_eq!(icon.1, NOTIFICATION_ICON_PX);
        assert!(
            icon.2.as_chunks::<4>().0.iter().any(|px| px[3] > 16),
            "Windows Security icon should have visible non-transparent pixels"
        );
    }
}
