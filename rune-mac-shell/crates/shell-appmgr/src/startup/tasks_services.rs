//! Logon-triggered scheduled task & third-party auto-start Windows service discovery and safe control.
//!
//! Strictly excludes Windows built-in / critical services and `\Microsoft\Windows\*` tasks so
//! system stability is never compromised.

use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_registry::LOCAL_MACHINE;

use crate::inventory::registry::{expand_common_env_vars, parse_uninstall_command_line};
use crate::model::{
    AppMgrError, AppMgrResult, AppRecord, StartupEntry, StartupEntryScope, StartupEntrySource,
};
use crate::startup::matching::{
    associate_startup_entry_to_app, is_protected_service_name_or_path, is_protected_service_or_task,
    is_protected_task_path, is_windows_system_path,
};
use crate::startup::registry_run::{
    collect_registry_and_folder_startup_entries, set_registry_or_folder_startup_enabled,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SERVICES_REG_ROOT: &str = r"SYSTEM\CurrentControlSet\Services";
const TASK_CACHE_TASKS_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tasks";

/// Enumerates all startup entries across Registry Run/RunOnce, Startup Folders, logon-triggered
/// third-party Scheduled Tasks, and third-party auto-start Windows Services, associating each
/// entry with its owning [`AppRecord`] when possible.
pub fn list_all_startup_entries(apps: &[AppRecord]) -> Vec<StartupEntry> {
    let mut entries = collect_registry_and_folder_startup_entries();
    let mut seen_ids: HashSet<String> = entries
        .iter()
        .map(|e| e.id.to_ascii_lowercase())
        .collect();

    for task in collect_logon_scheduled_tasks() {
        if seen_ids.insert(task.id.to_ascii_lowercase()) {
            entries.push(task);
        }
    }
    for svc in collect_third_party_startup_services() {
        if seen_ids.insert(svc.id.to_ascii_lowercase()) {
            entries.push(svc);
        }
    }

    for entry in &mut entries {
        if entry.app_id.is_none() {
            entry.app_id = associate_startup_entry_to_app(entry, apps);
        }
        if entry.publisher.is_empty()
            && let Some(ref id) = entry.app_id
            && let Some(app) = apps.iter().find(|a| a.id == *id)
        {
            entry.publisher = app.publisher.clone();
        }
    }

    entries.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    entries
}

/// Enables or disables a [`StartupEntry`] safely.
///
/// - Rejects protected Windows system services/tasks with [`AppMgrError::ProtectedTarget`].
/// - User-scoped Registry Run / Startup Folder items execute directly without elevation.
/// - Machine-scoped items, Scheduled Tasks, and Services return
///   [`AppMgrError::ElevationRequired`] unless the current process is elevated.
pub fn set_startup_entry_enabled(entry: &StartupEntry, enabled: bool) -> AppMgrResult<()> {
    if is_protected_service_or_task(entry) {
        return Err(AppMgrError::ProtectedTarget(format!(
            "cannot modify protected Windows system startup item '{}'",
            entry.name
        )));
    }

    match entry.source {
        StartupEntrySource::RegistryRun | StartupEntrySource::StartupFolder => {
            set_registry_or_folder_startup_enabled(entry, enabled)
        }
        StartupEntrySource::ScheduledTask => set_scheduled_task_enabled(entry, enabled),
        StartupEntrySource::WindowsService => set_third_party_service_enabled(entry, enabled),
    }
}

fn collect_logon_scheduled_tasks() -> Vec<StartupEntry> {
    let Ok(tasks_key) = LOCAL_MACHINE.open(TASK_CACHE_TASKS_SUBKEY) else {
        return Vec::new();
    };
    let Ok(guids) = tasks_key.keys() else {
        return Vec::new();
    };
    let tasks_dir = system_tasks_xml_root();
    let elevated = shell_win32::is_current_process_elevated();
    let mut out = Vec::new();

    for guid in guids {
        let Ok(item_key) = tasks_key.open(&guid) else {
            continue;
        };
        let Ok(task_path) = item_key.get_string("Path") else {
            continue;
        };
        let task_path = task_path.trim().to_owned();
        if task_path.is_empty() || is_protected_task_path(&task_path) {
            continue;
        }
        let xml_path = tasks_dir.join(task_path.trim_start_matches(['\\', '/']));
        let Ok(xml_text) = read_task_xml_lossy(&xml_path) else {
            continue;
        };
        let Some(parsed) = parse_task_xml(&xml_text) else {
            continue;
        };
        if !parsed.has_logon_or_boot_trigger {
            continue;
        }
        let exe_path = parsed.command.as_deref().map(PathBuf::from);
        if exe_path.as_deref().is_some_and(is_windows_system_path) {
            continue;
        }
        let display_name = task_path
            .rsplit('\\')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&task_path)
            .to_owned();
        let command_full = match (&parsed.command, &parsed.arguments) {
            (Some(c), Some(a)) if !a.is_empty() => format!("\"{c}\" {a}"),
            (Some(c), _) => c.clone(),
            _ => String::new(),
        };
        let backing = format!("task:{task_path}");
        out.push(StartupEntry {
            id: backing.clone(),
            app_id: None,
            name: display_name,
            publisher: parsed.author.unwrap_or_default(),
            command: command_full,
            executable_path: exe_path,
            source: StartupEntrySource::ScheduledTask,
            scope: StartupEntryScope::Machine,
            enabled: parsed.enabled,
            impact_label: "Medium".to_owned(),
            backing_location: backing,
            requires_elevation: !elevated,
        });
    }
    out
}

fn collect_third_party_startup_services() -> Vec<StartupEntry> {
    let services = shell_sysmon::query_system_services();
    let elevated = shell_win32::is_current_process_elevated();
    let mut out = Vec::new();

    for svc in services {
        if svc.start_type != "自动" && svc.start_type != "已禁用" {
            continue;
        }
        if is_protected_service_name_or_path(&svc.name, None) {
            continue;
        }
        let reg_path = format!(r"{SERVICES_REG_ROOT}\{}", svc.name);
        let Ok(key) = LOCAL_MACHINE.open(&reg_path) else {
            continue;
        };
        let Ok(raw_image) = key.get_string("ImagePath") else {
            continue;
        };
        let image_expanded = expand_common_env_vars(raw_image.trim());
        let exe_path = parse_uninstall_command_line(&image_expanded)
            .map(|parsed| PathBuf::from(parsed.executable));
        if is_protected_service_name_or_path(&svc.name, exe_path.as_deref()) {
            continue;
        }
        let Some(ref exe) = exe_path else {
            continue;
        };
        if !exe.is_absolute() {
            continue;
        }
        let enabled = svc.start_type == "自动";
        let backing = format!("service:{}", svc.name);
        out.push(StartupEntry {
            id: backing.clone(),
            app_id: None,
            name: if svc.display_name.trim().is_empty() {
                svc.name.clone()
            } else {
                svc.display_name
            },
            publisher: String::new(),
            command: image_expanded,
            executable_path: exe_path,
            source: StartupEntrySource::WindowsService,
            scope: StartupEntryScope::Machine,
            enabled,
            impact_label: "Medium".to_owned(),
            backing_location: backing,
            requires_elevation: !elevated,
        });
    }
    out
}

fn set_scheduled_task_enabled(entry: &StartupEntry, enabled: bool) -> AppMgrResult<()> {
    if !shell_win32::is_current_process_elevated() {
        return Err(AppMgrError::ElevationRequired(format!(
            "modifying scheduled task '{}' requires administrator elevation",
            entry.name
        )));
    }
    let task_name = entry
        .backing_location
        .strip_prefix("task:")
        .unwrap_or(&entry.name)
        .trim();
    if task_name.is_empty() {
        return Err(AppMgrError::InvalidInput("empty scheduled task name".to_owned()));
    }
    let flag = if enabled { "/ENABLE" } else { "/DISABLE" };
    let output = Command::new("schtasks.exe")
        .args(["/Change", "/TN", task_name, flag])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(AppMgrError::CommandFailed(format!(
            "schtasks failed for '{task_name}': {stderr}"
        )))
    }
}

fn set_third_party_service_enabled(entry: &StartupEntry, enabled: bool) -> AppMgrResult<()> {
    if !shell_win32::is_current_process_elevated() {
        return Err(AppMgrError::ElevationRequired(format!(
            "modifying service '{}' requires administrator elevation",
            entry.name
        )));
    }
    let svc_name = entry
        .backing_location
        .strip_prefix("service:")
        .unwrap_or(&entry.name)
        .trim();
    if svc_name.is_empty() {
        return Err(AppMgrError::InvalidInput("empty service name".to_owned()));
    }
    let reg_path = format!(r"{SERVICES_REG_ROOT}\{svc_name}");
    let key = LOCAL_MACHINE
        .options()
        .read()
        .write()
        .open(&reg_path)
        .map_err(|err| {
            if err.code() == ERROR_ACCESS_DENIED.to_hresult() {
                AppMgrError::ElevationRequired(err.to_string())
            } else {
                AppMgrError::Io(format!("failed to open service registry key: {err}"))
            }
        })?;
    let start_value: u32 = if enabled { 2 } else { 4 };
    key.set_u32("Start", start_value).map_err(|err| {
        if err.code() == ERROR_ACCESS_DENIED.to_hresult() {
            AppMgrError::ElevationRequired(err.to_string())
        } else {
            AppMgrError::Io(format!("failed to update service Start value: {err}"))
        }
    })?;
    if !enabled {
        let _ = shell_sysmon::stop_windows_service(svc_name);
    }
    Ok(())
}

#[derive(Debug, Default)]
pub(crate) struct ParsedTaskXml {
    pub has_logon_or_boot_trigger: bool,
    pub enabled: bool,
    pub command: Option<String>,
    pub arguments: Option<String>,
    pub author: Option<String>,
}

pub(crate) fn parse_task_xml(xml: &str) -> Option<ParsedTaskXml> {
    let has_logon_or_boot_trigger =
        xml.contains("<LogonTrigger") || xml.contains("<BootTrigger");
    let command = extract_tag_value(xml, "Command").map(|c| expand_common_env_vars(&c));
    let arguments = extract_tag_value(xml, "Arguments");
    let author = extract_tag_value(xml, "Author");
    let enabled = extract_tag_value(xml, "Settings")
        .and_then(|s| extract_tag_value(&s, "Enabled"))
        .is_none_or(|v| !v.eq_ignore_ascii_case("false"));
    Some(ParsedTaskXml {
        has_logon_or_boot_trigger,
        enabled,
        command,
        arguments,
        author,
    })
}

fn extract_tag_value(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let rest = xml.get(start..)?;
    let end = rest.find(&close)?;
    let val = rest.get(..end)?.trim();
    (!val.is_empty()).then(|| val.to_owned())
}

fn read_task_xml_lossy(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        return Ok(String::from_utf16_lossy(&u16s));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn system_tasks_xml_root() -> PathBuf {
    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    sys_root.join("System32").join("Tasks")
}
