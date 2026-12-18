//! Windows startup application enumeration and Task-Manager-compatible enable/disable toggle.
//!
//! Reads `HKCU`/`HKLM` `Run` keys, their matching `Explorer\StartupApproved\Run` binary state,
//! and the user Startup folder (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};

use crate::model::{StartupAppEntry, StartupImpact, StartupSource};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_FOLDER_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";

const ID_PREFIX_HKCU: &str = "hkcu:";
const ID_PREFIX_HKLM: &str = "hklm:";
const ID_PREFIX_FOLDER: &str = "folder:";

/// Enumerates startup applications across HKCU Run, HKLM Run, and the user Startup folder.
/// Gracefully skips unreadable hives/folders without panicking.
pub fn query_startup_apps() -> Vec<StartupAppEntry> {
    let mut entries = Vec::new();
    collect_registry_run_entries(
        CURRENT_USER,
        StartupSource::CurrentUserRun,
        ID_PREFIX_HKCU,
        true,
        &mut entries,
    );
    let hklm_writable = LOCAL_MACHINE
        .options()
        .read()
        .write()
        .open(APPROVED_RUN_SUBKEY)
        .is_ok();
    collect_registry_run_entries(
        LOCAL_MACHINE,
        StartupSource::LocalMachineRun,
        ID_PREFIX_HKLM,
        hklm_writable,
        &mut entries,
    );
    collect_startup_folder_entries(&mut entries);

    entries.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    entries
}

/// Enables or disables a startup entry via Windows `Explorer\StartupApproved` 12-byte values
/// (fully interoperable with Windows Task Manager).
pub fn set_startup_app_enabled(entry_id: &str, enabled: bool) -> Result<(), String> {
    let payload = build_startup_approved_bytes(enabled);
    if let Some(name) = entry_id.strip_prefix(ID_PREFIX_HKCU) {
        return write_approved_value(CURRENT_USER, APPROVED_RUN_SUBKEY, name, &payload, false);
    }
    if let Some(name) = entry_id.strip_prefix(ID_PREFIX_FOLDER) {
        return write_approved_value(CURRENT_USER, APPROVED_FOLDER_SUBKEY, name, &payload, false);
    }
    if let Some(name) = entry_id.strip_prefix(ID_PREFIX_HKLM) {
        return write_approved_value(LOCAL_MACHINE, APPROVED_RUN_SUBKEY, name, &payload, true);
    }
    Err(format!("无效的启动项标识: {entry_id}"))
}

fn write_approved_value(
    hive: &Key,
    subkey: &str,
    value_name: &str,
    payload: &[u8; 12],
    is_hklm: bool,
) -> Result<(), String> {
    if value_name.trim().is_empty() {
        return Err("启动项名称不能为空".to_string());
    }
    let key = hive.create(subkey).map_err(|err| {
        if is_hklm || err.code() == ERROR_ACCESS_DENIED.to_hresult() {
            "需要管理员权限修改系统级启动项".to_string()
        } else {
            format!("无法打开启动审批注册表键: {err}")
        }
    })?;
    key.set_bytes(value_name, Type::Bytes, payload)
        .map_err(|err| {
            if is_hklm || err.code() == ERROR_ACCESS_DENIED.to_hresult() {
                "需要管理员权限修改系统级启动项".to_string()
            } else {
                format!("写入启动项状态失败: {err}")
            }
        })
}

fn collect_registry_run_entries(
    hive: &Key,
    source: StartupSource,
    id_prefix: &str,
    can_toggle: bool,
    out: &mut Vec<StartupAppEntry>,
) {
    let Ok(run_key) = hive.open(RUN_SUBKEY) else {
        return;
    };
    let approved_map = read_approved_map(hive, APPROVED_RUN_SUBKEY);
    let Ok(values) = run_key.values() else {
        return;
    };
    for (name, _) in values {
        if name.trim().is_empty() {
            continue;
        }
        let Ok(command) = run_key.get_string(&name) else {
            continue;
        };
        let command = command.trim().to_string();
        if command.is_empty() {
            continue;
        }
        let exe_path = extract_exe_path_from_command(&command);
        let publisher = infer_publisher(&name, exe_path.as_deref());
        let enabled = approved_map
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or(true);
        out.push(StartupAppEntry {
            id: format!("{id_prefix}{name}"),
            name,
            publisher,
            command,
            exe_path,
            source,
            impact: StartupImpact::Unknown,
            enabled,
            can_toggle,
        });
    }
}

fn collect_startup_folder_entries(out: &mut Vec<StartupAppEntry>) {
    let Some(dir) = user_startup_folder_path() else {
        return;
    };
    let Ok(read_dir) = std::fs::read_dir(&dir) else {
        return;
    };
    let approved_map = read_approved_map(CURRENT_USER, APPROVED_FOLDER_SUBKEY);

    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_startup_folder_file(&path) {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let display_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name)
            .to_string();
        let full_path = path.to_string_lossy().into_owned();
        let publisher = infer_publisher(&display_name, Some(&full_path));
        let enabled = approved_map
            .get(&file_name.to_ascii_lowercase())
            .copied()
            .unwrap_or(true);
        out.push(StartupAppEntry {
            id: format!("{ID_PREFIX_FOLDER}{file_name}"),
            name: display_name,
            publisher,
            command: full_path.clone(),
            exe_path: Some(full_path),
            source: StartupSource::StartupFolder,
            impact: StartupImpact::Unknown,
            enabled,
            can_toggle: true,
        });
    }
}

fn user_startup_folder_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup"),
    )
}

fn is_startup_folder_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("lnk")
                || ext.eq_ignore_ascii_case("exe")
                || ext.eq_ignore_ascii_case("bat")
                || ext.eq_ignore_ascii_case("cmd")
        })
}

fn read_approved_map(hive: &Key, subkey: &str) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let Ok(key) = hive.open(subkey) else {
        return map;
    };
    let Ok(values) = key.values() else {
        return map;
    };
    for (name, val) in values {
        if val.ty() == Type::Bytes
            && let Some(enabled) = parse_startup_approved_enabled(&val)
        {
            map.insert(name.to_ascii_lowercase(), enabled);
        }
    }
    map
}

/// Parses Windows `StartupApproved` binary payload: even first byte (`0x02`, `0x06`, ...) means
/// enabled; odd first byte (`0x03`, `0x07`, ...) means disabled.
pub(crate) fn parse_startup_approved_enabled(bytes: &[u8]) -> Option<bool> {
    let first = *bytes.first()?;
    Some((first & 0x01) == 0)
}

/// Builds the standard 12-byte `StartupApproved` value (`0x02` enabled, `0x03` disabled).
pub(crate) fn build_startup_approved_bytes(enabled: bool) -> [u8; 12] {
    let mut buf = [0u8; 12];
    buf[0] = if enabled { 0x02 } else { 0x03 };
    buf
}

/// Extracts the executable path portion from a Windows Run command string.
pub(crate) fn extract_exe_path_from_command(command: &str) -> Option<String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let candidate = rest[..end].trim();
        return (!candidate.is_empty()).then(|| candidate.to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    for ext in [".exe", ".bat", ".cmd", ".lnk", ".msc", ".com"] {
        if let Some(pos) = lower.find(ext) {
            let end = pos + ext.len();
            if trimmed.is_char_boundary(end) {
                let candidate = trimmed[..end].trim();
                if !candidate.is_empty() {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    trimmed
        .split_whitespace()
        .next()
        .map(ToOwned::to_owned)
}

fn infer_publisher(name: &str, exe_path: Option<&str>) -> String {
    let haystack = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        exe_path.unwrap_or_default().to_ascii_lowercase()
    );
    if haystack.contains("microsoft") || haystack.contains("onedrive") || haystack.contains("edge")
    {
        "Microsoft Corporation".to_string()
    } else if haystack.contains("google") || haystack.contains("chrome") {
        "Google LLC".to_string()
    } else if haystack.contains("nanodock") || haystack.contains("shell-app") {
        "NanoDock".to_string()
    } else if haystack.contains("steam") || haystack.contains("valve") {
        "Valve Corporation".to_string()
    } else if haystack.contains("discord") {
        "Discord Inc.".to_string()
    } else if haystack.contains("wechat") || haystack.contains("tencent") {
        "Tencent".to_string()
    } else if haystack.contains("nvidia") {
        "NVIDIA Corporation".to_string()
    } else if haystack.contains("intel") {
        "Intel Corporation".to_string()
    } else if haystack.contains("amd") || haystack.contains("radeon") {
        "AMD".to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_approved_binary_encoding_and_decoding_match_windows_spec() {
        assert_eq!(parse_startup_approved_enabled(&[]), None);
        assert_eq!(parse_startup_approved_enabled(&[0x02, 0, 0, 0]), Some(true));
        assert_eq!(parse_startup_approved_enabled(&[0x06, 0, 0, 0]), Some(true));
        assert_eq!(parse_startup_approved_enabled(&[0x03, 0, 0, 0]), Some(false));
        assert_eq!(parse_startup_approved_enabled(&[0x07, 0, 0, 0]), Some(false));

        let on = build_startup_approved_bytes(true);
        let off = build_startup_approved_bytes(false);
        assert_eq!(on[0], 0x02);
        assert_eq!(off[0], 0x03);
        assert_eq!(parse_startup_approved_enabled(&on), Some(true));
        assert_eq!(parse_startup_approved_enabled(&off), Some(false));
    }

    #[test]
    fn extract_exe_path_handles_quoted_and_unquoted_commands() {
        assert_eq!(
            extract_exe_path_from_command(r#""C:\Program Files\My App\app.exe" --minimized"#),
            Some(r"C:\Program Files\My App\app.exe".to_string())
        );
        assert_eq!(
            extract_exe_path_from_command(r"C:\Tools\helper.exe /background"),
            Some(r"C:\Tools\helper.exe".to_string())
        );
        assert_eq!(extract_exe_path_from_command("   "), None);
    }
}
