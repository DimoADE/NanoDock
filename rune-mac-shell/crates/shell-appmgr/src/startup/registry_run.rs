//! Registry `Run` / `RunOnce` and Startup Folder entry discovery & reversible toggling.
//!
//! Delegates standard HKCU/HKLM `Run` and user Startup folder enumeration to
//! `shell_sysmon::query_startup_apps()`, augments with `RunOnce`, `WOW6432Node\Run`, and
//! common Startup folder entries, and reads/writes `Explorer\StartupApproved` via
//! `windows_registry`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use shell_sysmon::{StartupAppEntry, StartupImpact, StartupSource};
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};

use crate::model::{
    AppMgrError, AppMgrResult, StartupEntry, StartupEntryScope, StartupEntrySource,
};
use crate::startup::approval::{
    current_windows_filetime_u64, decode_startup_approved_enabled, encode_startup_approved_bytes,
};

const RUN_ONCE_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_WOW64_SUBKEY: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE_WOW64_SUBKEY: &str =
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce";

const APPROVED_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_RUN32_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const APPROVED_FOLDER_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";

/// Aggregates Registry `Run` / `RunOnce` (HKCU & HKLM, 64-bit & WOW6432Node) and User/Common
/// Startup folder entries into canonical [`StartupEntry`] records.
pub fn collect_registry_and_folder_startup_entries() -> Vec<StartupEntry> {
    let mut entries = Vec::new();
    let mut seen_ids = HashSet::new();

    for sysmon_entry in shell_sysmon::query_startup_apps() {
        let converted = convert_sysmon_startup_entry(sysmon_entry);
        if seen_ids.insert(converted.id.to_ascii_lowercase()) {
            entries.push(converted);
        }
    }

    collect_extra_registry_key(
        CURRENT_USER,
        RUN_ONCE_SUBKEY,
        APPROVED_RUN_SUBKEY,
        "hkcu:runonce:",
        StartupEntryScope::User,
        false,
        &mut seen_ids,
        &mut entries,
    );
    collect_extra_registry_key(
        LOCAL_MACHINE,
        RUN_ONCE_SUBKEY,
        APPROVED_RUN_SUBKEY,
        "hklm:runonce:",
        StartupEntryScope::Machine,
        true,
        &mut seen_ids,
        &mut entries,
    );
    collect_extra_registry_key(
        LOCAL_MACHINE,
        RUN_WOW64_SUBKEY,
        APPROVED_RUN32_SUBKEY,
        "hklm:run32:",
        StartupEntryScope::Machine,
        true,
        &mut seen_ids,
        &mut entries,
    );
    collect_extra_registry_key(
        LOCAL_MACHINE,
        RUN_ONCE_WOW64_SUBKEY,
        APPROVED_RUN32_SUBKEY,
        "hklm:runonce32:",
        StartupEntryScope::Machine,
        true,
        &mut seen_ids,
        &mut entries,
    );
    collect_common_startup_folder(&mut seen_ids, &mut entries);

    entries
}

/// Toggles a Registry Run/RunOnce or Startup Folder entry using Task-Manager-compatible
/// `StartupApproved` 12-byte values.
///
/// User-scoped items delegate directly to `shell_sysmon::set_startup_app_enabled` or
/// `CURRENT_USER` registry writes; machine-scoped items return
/// [`AppMgrError::ElevationRequired`] when the current process is not elevated.
pub fn set_registry_or_folder_startup_enabled(
    entry: &StartupEntry,
    enabled: bool,
) -> AppMgrResult<()> {
    let loc = entry.backing_location.as_str();
    if let Some(name) = loc.strip_prefix("hkcu:run:") {
        return shell_sysmon::set_startup_app_enabled(&format!("hkcu:{name}"), enabled)
            .map_err(map_sysmon_startup_err);
    }
    if let Some(name) = loc.strip_prefix("hkcu:folder:") {
        return shell_sysmon::set_startup_app_enabled(&format!("folder:{name}"), enabled)
            .map_err(map_sysmon_startup_err);
    }
    if let Some(name) = loc.strip_prefix("hkcu:runonce:") {
        return write_approved_flag(CURRENT_USER, APPROVED_RUN_SUBKEY, name, enabled, false);
    }

    if !shell_win32::is_current_process_elevated() {
        return Err(AppMgrError::ElevationRequired(format!(
            "modifying machine startup entry '{}' requires administrator elevation",
            entry.name
        )));
    }

    if let Some(name) = loc.strip_prefix("hklm:run:") {
        return shell_sysmon::set_startup_app_enabled(&format!("hklm:{name}"), enabled)
            .map_err(map_sysmon_startup_err);
    }
    if let Some(name) = loc.strip_prefix("hklm:runonce:") {
        return write_approved_flag(LOCAL_MACHINE, APPROVED_RUN_SUBKEY, name, enabled, true);
    }
    if let Some(name) = loc
        .strip_prefix("hklm:run32:")
        .or_else(|| loc.strip_prefix("hklm:runonce32:"))
    {
        return write_approved_flag(LOCAL_MACHINE, APPROVED_RUN32_SUBKEY, name, enabled, true);
    }
    if let Some(name) = loc.strip_prefix("hklm:folder:") {
        return write_approved_flag(LOCAL_MACHINE, APPROVED_FOLDER_SUBKEY, name, enabled, true);
    }

    Err(AppMgrError::InvalidInput(format!(
        "unrecognized startup backing location: {loc}"
    )))
}

fn convert_sysmon_startup_entry(src: StartupAppEntry) -> StartupEntry {
    let (source, scope, backing_location, requires_elevation) = match src.source {
        StartupSource::CurrentUserRun => {
            let val_name = src.id.strip_prefix("hkcu:").unwrap_or(&src.name);
            (
                StartupEntrySource::RegistryRun,
                StartupEntryScope::User,
                format!("hkcu:run:{val_name}"),
                false,
            )
        }
        StartupSource::LocalMachineRun => {
            let val_name = src.id.strip_prefix("hklm:").unwrap_or(&src.name);
            (
                StartupEntrySource::RegistryRun,
                StartupEntryScope::Machine,
                format!("hklm:run:{val_name}"),
                !src.can_toggle,
            )
        }
        StartupSource::StartupFolder => {
            let file_name = src.id.strip_prefix("folder:").unwrap_or(&src.name);
            (
                StartupEntrySource::StartupFolder,
                StartupEntryScope::User,
                format!("hkcu:folder:{file_name}"),
                false,
            )
        }
    };

    let executable_path = resolve_startup_executable(src.exe_path.as_deref(), &src.command);
    StartupEntry {
        id: backing_location.clone(),
        app_id: None,
        name: src.name,
        publisher: src.publisher,
        command: src.command,
        executable_path,
        source,
        scope,
        enabled: src.enabled,
        impact_label: format_impact_label(src.impact),
        backing_location,
        requires_elevation,
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_extra_registry_key(
    hive: &Key,
    subkey: &str,
    approved_subkey: &str,
    id_prefix: &str,
    scope: StartupEntryScope,
    is_machine: bool,
    seen_ids: &mut HashSet<String>,
    out: &mut Vec<StartupEntry>,
) {
    let Ok(run_key) = hive.open(subkey) else {
        return;
    };
    let Ok(values) = run_key.values() else {
        return;
    };
    let approved_map = read_approved_states(hive, approved_subkey);
    let elevated = shell_win32::is_current_process_elevated();

    for (name, _) in values {
        if name.trim().is_empty() {
            continue;
        }
        let Ok(command) = run_key.get_string(&name) else {
            continue;
        };
        let command = command.trim().to_owned();
        if command.is_empty() {
            continue;
        }
        let backing = format!("{id_prefix}{name}");
        if !seen_ids.insert(backing.to_ascii_lowercase()) {
            continue;
        }
        let enabled = approved_map
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or(true);
        let executable_path = resolve_startup_executable(None, &command);
        out.push(StartupEntry {
            id: backing.clone(),
            app_id: None,
            name,
            publisher: String::new(),
            command,
            executable_path,
            source: StartupEntrySource::RegistryRun,
            scope,
            enabled,
            impact_label: "Unknown".to_owned(),
            backing_location: backing,
            requires_elevation: is_machine && !elevated,
        });
    }
}

fn collect_common_startup_folder(seen_ids: &mut HashSet<String>, out: &mut Vec<StartupEntry>) {
    let Some(program_data) = std::env::var_os("ProgramData") else {
        return;
    };
    let dir = PathBuf::from(program_data)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup");
    let Ok(read_dir) = std::fs::read_dir(&dir) else {
        return;
    };
    let approved_map = read_approved_states(LOCAL_MACHINE, APPROVED_FOLDER_SUBKEY);
    let elevated = shell_win32::is_current_process_elevated();

    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_supported_startup_file(&path) {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let backing = format!("hklm:folder:{file_name}");
        if !seen_ids.insert(backing.to_ascii_lowercase()) {
            continue;
        }
        let display_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name)
            .to_owned();
        let command = path.to_string_lossy().into_owned();
        let enabled = approved_map
            .get(&file_name.to_ascii_lowercase())
            .copied()
            .unwrap_or(true);
        let executable_path = shell_win32::resolve_shortcut_target_path(&path).or(Some(path));
        out.push(StartupEntry {
            id: backing.clone(),
            app_id: None,
            name: display_name,
            publisher: String::new(),
            command,
            executable_path,
            source: StartupEntrySource::StartupFolder,
            scope: StartupEntryScope::Machine,
            enabled,
            impact_label: "Unknown".to_owned(),
            backing_location: backing,
            requires_elevation: !elevated,
        });
    }
}

fn read_approved_states(hive: &Key, subkey: &str) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let Ok(key) = hive.open(subkey) else {
        return map;
    };
    let Ok(values) = key.values() else {
        return map;
    };
    for (name, val) in values {
        if val.ty() == Type::Bytes {
            map.insert(
                name.to_ascii_lowercase(),
                decode_startup_approved_enabled(&val),
            );
        }
    }
    map
}

fn write_approved_flag(
    hive: &Key,
    subkey: &str,
    value_name: &str,
    enabled: bool,
    is_machine: bool,
) -> AppMgrResult<()> {
    if value_name.trim().is_empty() {
        return Err(AppMgrError::InvalidInput(
            "startup value name cannot be empty".to_owned(),
        ));
    }
    let filetime = if enabled {
        0
    } else {
        current_windows_filetime_u64()
    };
    let payload = encode_startup_approved_bytes(enabled, filetime);
    let key = hive.create(subkey).map_err(|err| {
        if is_machine || err.code() == ERROR_ACCESS_DENIED.to_hresult() {
            AppMgrError::ElevationRequired(err.to_string())
        } else {
            AppMgrError::Io(format!("failed to open StartupApproved key: {err}"))
        }
    })?;
    key.set_bytes(value_name, Type::Bytes, &payload)
        .map_err(|err| {
            if is_machine || err.code() == ERROR_ACCESS_DENIED.to_hresult() {
                AppMgrError::ElevationRequired(err.to_string())
            } else {
                AppMgrError::Io(format!("failed to write StartupApproved value: {err}"))
            }
        })
}

fn map_sysmon_startup_err(msg: String) -> AppMgrError {
    if msg.contains("管理员") || msg.to_ascii_lowercase().contains("access") {
        AppMgrError::ElevationRequired(msg)
    } else {
        AppMgrError::Io(msg)
    }
}

fn resolve_startup_executable(exe_hint: Option<&str>, command: &str) -> Option<PathBuf> {
    if let Some(raw) = exe_hint {
        let path = PathBuf::from(raw);
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            return shell_win32::resolve_shortcut_target_path(&path).or(Some(path));
        }
        return Some(path);
    }
    crate::inventory::registry::parse_uninstall_command_line(command)
        .map(|parsed| PathBuf::from(parsed.executable))
}

fn is_supported_startup_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("lnk")
                || ext.eq_ignore_ascii_case("exe")
                || ext.eq_ignore_ascii_case("bat")
                || ext.eq_ignore_ascii_case("cmd")
        })
}

fn format_impact_label(impact: StartupImpact) -> String {
    match impact {
        StartupImpact::Low => "Low".to_owned(),
        StartupImpact::Medium => "Medium".to_owned(),
        StartupImpact::High => "High".to_owned(),
        StartupImpact::Unknown => "Unknown".to_owned(),
    }
}
