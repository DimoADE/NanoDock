//! Portable / unregistered application discovery from user program folders and shortcuts.
//!
//! Scans `%LOCALAPPDATA%\Programs` and resolves `.lnk` shortcuts on the user Desktop and Start
//! Menu via `shell_win32::resolve_shortcut_target_path`. Duplicates already covered by Registry,
//! MSI, or AppX sources are merged away later by `inventory::dedup`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::model::{AppHealthFlags, AppKind, AppRecord, AppStorageBreakdown};

const SKIP_EXE_NAMES: [&str; 16] = [
    "uninstall.exe",
    "uninst.exe",
    "unins000.exe",
    "unins001.exe",
    "update.exe",
    "updater.exe",
    "setup.exe",
    "install.exe",
    "installer.exe",
    "squirrel.exe",
    "crashpad_handler.exe",
    "elevation_service.exe",
    "notification_helper.exe",
    "vc_redist.x64.exe",
    "vc_redist.x86.exe",
    "createdump.exe",
];

/// Scans common user portable directories and shortcuts for unregistered applications.
pub fn scan_portable_apps() -> Vec<AppRecord> {
    let mut out = Vec::new();
    let mut seen_exe = HashSet::new();

    if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
        let programs_dir = PathBuf::from(local_appdata).join("Programs");
        scan_portable_dir(&programs_dir, 2, &mut seen_exe, &mut out);
    }

    for shortcut_root in user_shortcut_roots() {
        scan_shortcut_dir(&shortcut_root, 2, &mut seen_exe, &mut out);
    }

    out
}

/// Scans `dir` up to `max_depth` levels deep for portable `.exe` executables.
pub(crate) fn scan_portable_dir(
    dir: &Path,
    max_depth: usize,
    seen_exe: &mut HashSet<String>,
    out: &mut Vec<AppRecord>,
) {
    if !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if max_depth > 0 {
                subdirs.push(path);
            }
            continue;
        }
        if is_candidate_portable_exe(&path)
            && let Some(rec) = build_portable_record(&path, None, seen_exe)
        {
            out.push(rec);
        }
    }
    for sub in subdirs {
        scan_portable_dir(&sub, max_depth - 1, seen_exe, out);
    }
}

fn scan_shortcut_dir(
    dir: &Path,
    max_depth: usize,
    seen_exe: &mut HashSet<String>,
    out: &mut Vec<AppRecord>,
) {
    if !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if max_depth > 0 {
                scan_shortcut_dir(&path, max_depth - 1, seen_exe, out);
            }
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !is_lnk {
            continue;
        }
        let shortcut_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && !is_uninstall_shortcut_name(s));
        let Some(display_name) = shortcut_name else {
            continue;
        };
        let Some(target) = shell_win32::resolve_shortcut_target_path(&path) else {
            continue;
        };
        if is_candidate_portable_exe(&target)
            && !is_windows_system_exe(&target)
            && let Some(rec) = build_portable_record(&target, Some(display_name), seen_exe)
        {
            out.push(rec);
        }
    }
}

fn build_portable_record(
    exe_path: &Path,
    override_name: Option<&str>,
    seen_exe: &mut HashSet<String>,
) -> Option<AppRecord> {
    let key = exe_path.to_string_lossy().to_ascii_lowercase();
    if !seen_exe.insert(key.clone()) {
        return None;
    }
    let install_dir = exe_path.parent().map(Path::to_path_buf);
    let name = override_name
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| friendly_name_from_exe_path(exe_path));
    if name.trim().is_empty() {
        return None;
    }
    let exe_bytes = std::fs::metadata(exe_path).map(|m| m.len()).unwrap_or(0);
    Some(AppRecord {
        id: format!("portable:{}", stable_path_id(&key)),
        name,
        publisher: String::new(),
        version: String::new(),
        kind: AppKind::Portable,
        registry_key_path: None,
        package_full_name: None,
        package_family_name: None,
        install_dir,
        executable_path: Some(exe_path.to_path_buf()),
        display_icon_path: Some(exe_path.to_path_buf()),
        uninstall_command: None,
        quiet_uninstall_command: None,
        install_date: None,
        is_system_component: false,
        storage: AppStorageBreakdown {
            program_bytes: exe_bytes,
            user_data_bytes: 0,
            cache_bytes: 0,
        },
        data_paths: Vec::new(),
        migrated_to: None,
        health: AppHealthFlags::default(),
    })
}

fn user_shortcut_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        roots.push(PathBuf::from(profile).join("Desktop"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    roots
}

fn is_candidate_portable_exe(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return false;
    }
    if SKIP_EXE_NAMES.contains(&lower.as_str())
        || lower.starts_with("unins")
        || lower.contains("uninstall")
        || lower.contains("crashreporter")
        || lower.contains("helper")
    {
        return false;
    }
    true
}

fn is_uninstall_shortcut_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("uninstall")
        || lower.contains("卸载")
        || lower.contains("readme")
        || lower.contains("help")
        || lower.contains("website")
}

fn is_windows_system_exe(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    lower.starts_with(r"c:\windows\") || lower.contains(r"\windows\system32\")
}

fn friendly_name_from_exe_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .trim();
    if stem.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(stem.len());
    let mut cap_next = true;
    for ch in stem.chars() {
        if ch == '_' || ch == '-' {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            cap_next = true;
        } else if cap_next {
            for upper in ch.to_uppercase() {
                out.push(upper);
            }
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn stable_path_id(lower_path: &str) -> String {
    // Deterministic FNV-1a 64-bit hash to avoid giant raw paths in AppId.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in lower_path.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}
