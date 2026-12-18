//! Protection guards and app-ownership matching for Windows startup entries.

use std::path::Path;

use crate::inventory::dedup::normalize_app_key;
use crate::inventory::registry::is_generic_root_dir;
use crate::model::{AppId, AppRecord, StartupEntry, StartupEntrySource};

const PROTECTED_SERVICE_NAMES: [&str; 38] = [
    "audiosrv",
    "audioendpointbuilder",
    "bfe",
    "bits",
    "brokerinfrastructure",
    "coremessagingregistrar",
    "cryptsvc",
    "dcomlaunch",
    "dhcp",
    "dnscache",
    "dps",
    "eventlog",
    "eventsystem",
    "gpsvc",
    "lanmanserver",
    "lanmanworkstation",
    "lsm",
    "mpssvc",
    "netlogon",
    "netprofm",
    "nsi",
    "plugplay",
    "power",
    "profsvc",
    "rpcepmap",
    "rpcss",
    "samss",
    "schedule",
    "securityhealthservice",
    "sens",
    "spooler",
    "staterepository",
    "sysmain",
    "systemeventsbroker",
    "themes",
    "trustedinstaller",
    "windefend",
    "wuauserv",
];

/// Returns `true` if `entry` targets a critical Windows system service or built-in system task.
pub fn is_protected_service_or_task(entry: &StartupEntry) -> bool {
    match entry.source {
        StartupEntrySource::WindowsService => {
            let svc_name = entry
                .backing_location
                .strip_prefix("service:")
                .unwrap_or(&entry.name);
            is_protected_service_name_or_path(svc_name, entry.executable_path.as_deref())
        }
        StartupEntrySource::ScheduledTask => {
            let task_path = entry
                .backing_location
                .strip_prefix("task:")
                .unwrap_or(&entry.name);
            is_protected_task_path(task_path)
                || entry
                    .executable_path
                    .as_deref()
                    .is_some_and(is_windows_system_path)
        }
        StartupEntrySource::RegistryRun | StartupEntrySource::StartupFolder => entry
            .executable_path
            .as_deref()
            .is_some_and(|p| shell_win32::is_protected_system_process(Some(p))),
    }
}

/// Associates a [`StartupEntry`] with its owning [`AppRecord`] by matching executable path,
/// installation directory prefix, or normalized name.
pub fn associate_startup_entry_to_app(entry: &StartupEntry, apps: &[AppRecord]) -> Option<AppId> {
    let entry_exe = entry.executable_path.as_deref().map(normalize_path_lower);
    let entry_name = normalize_app_key(&entry.name);

    let mut best: Option<(u32, &AppId)> = None;
    for app in apps {
        let mut score = 0u32;
        if let Some(ref exe_norm) = entry_exe {
            if let Some(app_exe) = app.executable_path.as_deref().map(normalize_path_lower)
                && app_exe == *exe_norm
            {
                score = score.max(100);
            }
            if let Some(app_dir) = app.install_dir.as_deref()
                && !is_generic_root_dir(app_dir)
            {
                let dir_norm = normalize_path_lower(app_dir);
                if !dir_norm.is_empty()
                    && (exe_norm == &dir_norm || exe_norm.starts_with(&format!("{dir_norm}\\")))
                {
                    score = score.max(85);
                }
            }
            if let Some(ref pkg) = app.package_family_name
                && exe_norm.contains(&pkg.to_ascii_lowercase())
            {
                score = score.max(80);
            }
        }
        if score < 80 && !entry_name.is_empty() {
            let app_name = normalize_app_key(&app.name);
            if !app_name.is_empty() && app_name == entry_name {
                score = score.max(70);
            } else if app_name.len() >= 5
                && entry_name.len() >= 5
                && entry_name.contains(&app_name)
            {
                score = score.max(45);
            }
        }
        if score >= 45 && best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, &app.id));
        }
    }
    best.map(|(_, id)| id.clone())
}

pub(crate) fn is_protected_service_name_or_path(
    service_name: &str,
    exe_path: Option<&Path>,
) -> bool {
    let lower = service_name.trim().to_ascii_lowercase();
    if lower.is_empty()
        || PROTECTED_SERVICE_NAMES
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&lower))
    {
        return true;
    }
    if lower.starts_with("windows") || lower.starts_with("msdtc") || lower.starts_with("winrm") {
        return true;
    }
    if let Some(path) = exe_path {
        if is_windows_system_path(path) {
            return true;
        }
        let s = path.to_string_lossy().to_ascii_lowercase();
        if s.contains("svchost.exe") || s.contains("services.exe") || s.contains("lsass.exe") {
            return true;
        }
    }
    false
}

pub(crate) fn is_protected_task_path(task_path: &str) -> bool {
    let norm = task_path.trim().replace('/', "\\").to_ascii_lowercase();
    norm.starts_with(r"\microsoft\windows\")
        || norm.starts_with(r"microsoft\windows\")
        || norm.starts_with(r"\microsoft\office\")
        || norm.starts_with(r"\microsoft\visual")
        || norm.starts_with(r"\microsoft\xbl")
        || norm == r"\microsoft"
}

pub(crate) fn is_windows_system_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().trim().to_ascii_lowercase();
    lower.starts_with(r"c:\windows\")
        || lower.starts_with(r"%systemroot%\")
        || lower.starts_with(r"%windir%\")
        || lower.starts_with(r"\systemroot\")
        || lower.contains(r"\windows\system32\")
        || lower.contains(r"\windows\syswow64\")
}

fn normalize_path_lower(path: &Path) -> String {
    path.to_string_lossy()
        .trim()
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_ascii_lowercase()
}
