//! Windows Uninstall registry scanner (`HKLM` 64-bit, `HKLM` WOW6432Node, and `HKCU`).
//!
//! Uses `windows_registry` exclusively (zero raw Win32 registry FFI) and parses MSI/Win32
//! metadata, uninstall command lines, and broken-installation health indicators.

use std::path::{Path, PathBuf};

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use crate::model::{AppHealthFlags, AppKind, AppRecord, AppStorageBreakdown};

const UNINSTALL_HIVES: [(&str, &Key, &str); 3] = [
    (
        "hklm64",
        LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        "hklm32",
        LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        "hkcu",
        CURRENT_USER,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
];

/// Structured breakdown of a Windows `UninstallString` / `QuietUninstallString` command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUninstallCommand {
    pub executable: String,
    pub arguments: Option<String>,
    pub is_msiexec: bool,
    pub msi_product_code: Option<String>,
}

/// Scans standard HKLM64 / HKLM32 (WOW6432Node) / HKCU Uninstall keys into [`AppRecord`] entries.
pub fn scan_registry_apps() -> Vec<AppRecord> {
    let mut records = Vec::new();
    for &(hive_tag, hive, subkey_path) in &UNINSTALL_HIVES {
        let Ok(parent) = hive.open(subkey_path) else {
            continue;
        };
        let Ok(subkeys) = parent.keys() else {
            continue;
        };
        let hive_prefix = if hive_tag == "hkcu" { "HKCU" } else { "HKLM" };
        for sub_name in subkeys {
            let Ok(entry_key) = parent.open(&sub_name) else {
                continue;
            };
            if let Some(rec) =
                parse_registry_entry(hive_tag, hive_prefix, subkey_path, &sub_name, &entry_key)
            {
                records.push(rec);
            }
        }
    }
    records
}

fn parse_registry_entry(
    hive_tag: &str,
    hive_prefix: &str,
    subkey_path: &str,
    sub_name: &str,
    key: &Key,
) -> Option<AppRecord> {
    let name = read_trimmed_string(key, "DisplayName")?;
    let publisher = read_trimmed_string(key, "Publisher").unwrap_or_default();
    let version = read_trimmed_string(key, "DisplayVersion").unwrap_or_default();
    let uninstall_command = read_trimmed_string(key, "UninstallString");
    let quiet_uninstall_command = read_trimmed_string(key, "QuietUninstallString");
    let install_date = read_trimmed_string(key, "InstallDate").map(|d| normalize_install_date(&d));
    let estimated_kb = key.get_u32("EstimatedSize").ok().unwrap_or(0);
    let system_component = is_registry_system_component(key, &uninstall_command, &quiet_uninstall_command);
    let windows_installer = key.get_u32("WindowsInstaller").ok() == Some(1);

    let parsed_uninstall = uninstall_command
        .as_deref()
        .and_then(parse_uninstall_command_line);
    let display_icon_path = read_trimmed_string(key, "DisplayIcon")
        .as_deref()
        .and_then(parse_display_icon_path);
    let raw_install_dir = read_trimmed_string(key, "InstallLocation")
        .as_deref()
        .and_then(clean_directory_path);
    let executable_path = infer_executable_path(display_icon_path.as_deref(), parsed_uninstall.as_ref());
    let install_dir = raw_install_dir
        .clone()
        .or_else(|| infer_install_dir(executable_path.as_deref(), parsed_uninstall.as_ref()));

    let broken = is_install_broken_with_exists(
        raw_install_dir.as_deref().or(install_dir.as_deref()),
        executable_path.as_deref(),
        parsed_uninstall.as_ref(),
        |p| p.exists(),
    );

    let is_msi = windows_installer
        || parsed_uninstall.as_ref().is_some_and(|p| p.is_msiexec)
        || is_guid_braced(sub_name);
    let kind = if broken {
        AppKind::Broken
    } else if is_msi {
        AppKind::Msi
    } else {
        AppKind::Win32Registry
    };

    Some(AppRecord {
        id: format!("reg:{hive_tag}:{}", sub_name.to_ascii_lowercase()),
        name,
        publisher,
        version,
        kind,
        registry_key_path: Some(format!(r"{hive_prefix}\{subkey_path}\{sub_name}")),
        package_full_name: None,
        package_family_name: None,
        install_dir,
        executable_path,
        display_icon_path,
        uninstall_command,
        quiet_uninstall_command,
        install_date,
        is_system_component: system_component,
        storage: AppStorageBreakdown {
            program_bytes: u64::from(estimated_kb).saturating_mul(1024),
            user_data_bytes: 0,
            cache_bytes: 0,
        },
        data_paths: Vec::new(),
        migrated_to: None,
        health: AppHealthFlags {
            broken_install: broken,
            ..AppHealthFlags::default()
        },
    })
}

fn read_trimmed_string(key: &Key, value_name: &str) -> Option<String> {
    let raw = key.get_string(value_name).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_registry_system_component(
    key: &Key,
    uninstall_cmd: &Option<String>,
    quiet_cmd: &Option<String>,
) -> bool {
    if key.get_u32("SystemComponent").ok() == Some(1) {
        return true;
    }
    if read_trimmed_string(key, "ParentKeyName").is_some() {
        return true;
    }
    if let Some(rel) = read_trimmed_string(key, "ReleaseType") {
        let lower = rel.to_ascii_lowercase();
        if lower.contains("update") || lower.contains("hotfix") || lower.contains("service pack") {
            return true;
        }
    }
    uninstall_cmd.is_none() && quiet_cmd.is_none()
}

/// Parses a Windows `UninstallString` / `QuietUninstallString` into executable, arguments, and MSI info.
pub fn parse_uninstall_command_line(raw: &str) -> Option<ParsedUninstallCommand> {
    let expanded = expand_common_env_vars(raw.trim());
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (executable, arguments) = split_command_executable(trimmed)?;
    let exe_lower = executable.to_ascii_lowercase();
    let is_msiexec = exe_lower == "msiexec"
        || exe_lower == "msiexec.exe"
        || exe_lower.ends_with(r"\msiexec.exe")
        || exe_lower.ends_with("/msiexec.exe");
    let msi_product_code = if is_msiexec {
        arguments.as_deref().and_then(extract_guid_braced)
    } else {
        None
    };
    Some(ParsedUninstallCommand {
        executable,
        arguments,
        is_msiexec,
        msi_product_code,
    })
}

fn split_command_executable(trimmed: &str) -> Option<(String, Option<String>)> {
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let exe = rest.get(..end)?.trim().to_owned();
        let args = rest
            .get(end + 1..)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        return (!exe.is_empty()).then_some((exe, args));
    }
    let lower = trimmed.to_ascii_lowercase();
    for ext in [".exe", ".msi", ".bat", ".cmd", ".com"] {
        if let Some(pos) = lower.find(ext) {
            let end = pos + ext.len();
            if let Some(exe_slice) = trimmed.get(..end) {
                let next_ok = trimmed
                    .as_bytes()
                    .get(end)
                    .is_none_or(|b| b.is_ascii_whitespace());
                if next_ok {
                    let exe = exe_slice.trim().to_owned();
                    let args = trimmed
                        .get(end..)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    if !exe.is_empty() {
                        return Some((exe, args));
                    }
                }
            }
        }
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let exe = parts.next()?.trim().to_owned();
    let args = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    (!exe.is_empty()).then_some((exe, args))
}

/// Pure broken-install evaluator with injectable existence probe for deterministic unit testing.
pub(crate) fn is_install_broken_with_exists<F>(
    install_dir: Option<&Path>,
    executable_path: Option<&Path>,
    parsed_uninstall: Option<&ParsedUninstallCommand>,
    exists: F,
) -> bool
where
    F: Fn(&Path) -> bool,
{
    let dir_exists = install_dir.map(&exists);
    let exe_exists = executable_path.map(&exists);

    if matches!(dir_exists, Some(false)) && !matches!(exe_exists, Some(true)) {
        return true;
    }
    if matches!(exe_exists, Some(false)) && dir_exists.is_none() {
        return true;
    }
    if dir_exists.is_none()
        && exe_exists.is_none()
        && let Some(cmd) = parsed_uninstall
        && !cmd.is_msiexec
    {
        let p = Path::new(&cmd.executable);
        if p.is_absolute() && !exists(p) {
            return true;
        }
    }
    false
}

pub(crate) fn parse_display_icon_path(raw: &str) -> Option<PathBuf> {
    let expanded = expand_common_env_vars(raw.trim());
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path_str = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").trim()
    } else {
        match trimmed.rfind(',') {
            Some(idx)
                if trimmed
                    .get(idx + 1..)
                    .is_some_and(|s| s.trim().trim_start_matches('-').bytes().all(|b| b.is_ascii_digit())) =>
            {
                trimmed.get(..idx).unwrap_or(trimmed).trim()
            }
            _ => trimmed,
        }
    };
    let cleaned = path_str.trim_matches('"').trim();
    (!cleaned.is_empty()).then(|| PathBuf::from(cleaned))
}

fn clean_directory_path(raw: &str) -> Option<PathBuf> {
    let expanded = expand_common_env_vars(raw.trim());
    let cleaned = expanded
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .trim();
    if cleaned.len() <= 3 {
        return None;
    }
    Some(PathBuf::from(cleaned))
}

fn infer_executable_path(
    display_icon: Option<&Path>,
    parsed_uninstall: Option<&ParsedUninstallCommand>,
) -> Option<PathBuf> {
    if let Some(icon) = display_icon
        && icon
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Some(icon.to_path_buf());
    }
    if let Some(cmd) = parsed_uninstall
        && !cmd.is_msiexec
    {
        let p = Path::new(&cmd.executable);
        let name_lower = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let is_uninstaller = name_lower.starts_with("unins")
            || name_lower.contains("uninstall")
            || name_lower == "update.exe"
            || name_lower == "rundll32.exe";
        if p.is_absolute() && !is_uninstaller && name_lower.ends_with(".exe") {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn infer_install_dir(
    exe_path: Option<&Path>,
    parsed_uninstall: Option<&ParsedUninstallCommand>,
) -> Option<PathBuf> {
    if let Some(exe) = exe_path
        && let Some(parent) = exe.parent()
        && !is_generic_root_dir(parent)
    {
        return Some(parent.to_path_buf());
    }
    if let Some(cmd) = parsed_uninstall
        && !cmd.is_msiexec
    {
        let p = Path::new(&cmd.executable);
        if p.is_absolute()
            && let Some(parent) = p.parent()
            && !is_generic_root_dir(parent)
        {
            return Some(parent.to_path_buf());
        }
    }
    None
}

pub(crate) fn is_generic_root_dir(dir: &Path) -> bool {
    let lower = dir
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    if lower.len() <= 3 {
        return true;
    }
    matches!(
        lower.as_str(),
        r"c:\windows"
            | r"c:\windows\system32"
            | r"c:\windows\syswow64"
            | r"c:\program files"
            | r"c:\program files (x86)"
            | r"c:\programdata"
    ) || lower.ends_with(r"\appdata\local\programs")
        || lower.ends_with(r"\appdata\local")
        || lower.ends_with(r"\appdata\roaming")
}

pub(crate) fn expand_common_env_vars(raw: &str) -> String {
    if !raw.contains('%') {
        return raw.to_owned();
    }
    let mut out = raw.to_owned();
    for var in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "SystemRoot",
        "WINDIR",
        "USERPROFILE",
    ] {
        let token = format!("%{var}%");
        let Some(pos) = find_ascii_case_insensitive(&out, &token) else {
            continue;
        };
        if let Ok(val) = std::env::var(var) {
            out.replace_range(pos..pos + token.len(), &val);
        }
    }
    out
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let needle_bytes = needle.as_bytes();
    if needle_bytes.is_empty() || needle_bytes.len() > haystack.len() {
        return None;
    }
    let hay_bytes = haystack.as_bytes();
    let first = needle_bytes[0].to_ascii_lowercase();
    let last_start = hay_bytes.len() - needle_bytes.len();
    for start in 0..=last_start {
        if hay_bytes[start].to_ascii_lowercase() != first {
            continue;
        }
        let candidate = &hay_bytes[start..start + needle_bytes.len()];
        if candidate
            .iter()
            .zip(needle_bytes)
            .all(|(h, n)| h.eq_ignore_ascii_case(n))
        {
            // Preserve UTF-8 char boundaries when replacing the matched ASCII token.
            if haystack.is_char_boundary(start) && haystack.is_char_boundary(start + needle.len()) {
                return Some(start);
            }
            return None;
        }
    }
    None
}

fn normalize_install_date(raw: &str) -> String {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.len() == 8 {
        digits
    } else {
        raw.trim().to_owned()
    }
}

fn is_guid_braced(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 38 && b.first() == Some(&b'{') && b.last() == Some(&b'}')
}

fn extract_guid_braced(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let rest = text.get(start..)?;
    let end = rest.find('}')?;
    let candidate = rest.get(..=end)?;
    is_guid_braced(candidate).then(|| candidate.to_owned())
}
