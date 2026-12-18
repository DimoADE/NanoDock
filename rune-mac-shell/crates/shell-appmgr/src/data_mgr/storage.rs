//! Cycle-safe directory size measurement and three-tier application storage breakdown.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::data_mgr::cache::discover_cache_subdirs;
use crate::data_mgr::reparse::read_directory_junction;
use crate::model::{AppDataPath, AppDataPathKind, AppRecord, AppStorageBreakdown};

const DEFAULT_MAX_DEPTH: usize = 32;

/// Generic/system folder names that must not be heuristically matched as an app's AppData folder.
const GENERIC_FOLDER_NAMES: &[&str] = &[
    "microsoft",
    "windows",
    "common",
    "temp",
    "tmp",
    "cache",
    "packages",
    "programs",
    "application data",
    "local",
    "roaming",
];

/// Returns `true` if `path` exists and is an NTFS reparse point (Junction/Symlink) or symlink.
pub fn is_directory_junction_or_reparse(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Measures the total byte size of a file or directory tree without recursing into NTFS reparse
/// points / symlinks or exceeding `max_depth`.
pub fn measure_dir_size_safe(path: &Path, max_depth: usize) -> u64 {
    let Ok(root_meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if is_directory_junction_or_reparse(path) || root_meta.file_type().is_symlink() {
        return 0;
    }
    if root_meta.is_file() {
        return root_meta.len();
    }
    if !root_meta.is_dir() {
        return 0;
    }

    let mut total = 0u64;
    let mut stack: Vec<(PathBuf, usize)> = vec![(path.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };

        for entry in entries.flatten() {
            let entry_path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&entry_path) else {
                continue;
            };
            if is_directory_junction_or_reparse(&entry_path) || meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() && depth < max_depth {
                stack.push((entry_path, depth + 1));
            }
        }
    }

    total
}

/// Computes the three-tier storage breakdown (`program_bytes`, `user_data_bytes`, `cache_bytes`)
/// and discovers associated filesystem paths for an application.
pub fn analyze_app_storage(app: &AppRecord) -> (AppStorageBreakdown, Vec<AppDataPath>) {
    let mut breakdown = AppStorageBreakdown::default();
    let mut discovered: Vec<AppDataPath> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. Installation directory (preserve registry EstimatedSize when install_dir is absent).
    if let Some(install_dir) = app.install_dir.as_deref()
        && install_dir.exists()
        && mark_seen(&mut seen, install_dir)
    {
        let mut entry =
            inspect_path_entry("Install Directory", install_dir, AppDataPathKind::InstallDir);
        if entry.size_bytes == 0 && app.storage.program_bytes > 0 {
            entry.size_bytes = app.storage.program_bytes;
        }
        breakdown.program_bytes = breakdown.program_bytes.saturating_add(entry.size_bytes);
        discovered.push(entry);
    } else if app.storage.program_bytes > 0 {
        breakdown.program_bytes = app.storage.program_bytes;
    }

    // 2. Pre-populated data paths on `AppRecord` plus heuristic AppData/LocalAppData discovery.
    let mut candidate_user_dirs: Vec<(String, PathBuf, AppDataPathKind)> = app
        .data_paths
        .iter()
        .map(|p| (p.label.clone(), p.path.clone(), p.kind))
        .collect();

    for (label, path) in discover_standard_user_data_dirs(app) {
        candidate_user_dirs.push((label, path, AppDataPathKind::UserData));
    }

    for (label, path, kind) in candidate_user_dirs {
        if !path.exists() || !mark_seen(&mut seen, &path) {
            continue;
        }
        process_data_path_candidate(
            &label,
            &path,
            kind,
            &mut breakdown,
            &mut discovered,
            &mut seen,
        );
    }

    (breakdown, discovered)
}

fn process_data_path_candidate(
    label: &str,
    path: &Path,
    kind: AppDataPathKind,
    breakdown: &mut AppStorageBreakdown,
    discovered: &mut Vec<AppDataPath>,
    seen: &mut HashSet<String>,
) {
    let mut entry = inspect_path_entry(label, path, kind);

    match kind {
        AppDataPathKind::InstallDir => {
            breakdown.program_bytes = breakdown.program_bytes.saturating_add(entry.size_bytes);
            discovered.push(entry);
        }
        AppDataPathKind::Cache | AppDataPathKind::Logs => {
            breakdown.cache_bytes = breakdown.cache_bytes.saturating_add(entry.size_bytes);
            discovered.push(entry);
        }
        AppDataPathKind::UserData | AppDataPathKind::Migrated => {
            let scan_root = entry.junction_target.as_deref().unwrap_or(path);
            let mut sub_cache_total = 0u64;
            let mut cache_entries = Vec::new();

            for (sub_path, sub_kind) in discover_cache_subdirs(scan_root) {
                if !mark_seen(seen, &sub_path) {
                    continue;
                }
                let sub_label = sub_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Cache")
                    .to_string();
                let sub_size = measure_dir_size_safe(&sub_path, DEFAULT_MAX_DEPTH);
                sub_cache_total = sub_cache_total.saturating_add(sub_size);
                cache_entries.push(AppDataPath {
                    label: sub_label,
                    path: sub_path,
                    kind: sub_kind,
                    size_bytes: sub_size,
                    is_junction: false,
                    junction_target: None,
                });
            }

            let net_user_data = entry.size_bytes.saturating_sub(sub_cache_total);
            entry.size_bytes = net_user_data;
            breakdown.user_data_bytes = breakdown.user_data_bytes.saturating_add(net_user_data);
            breakdown.cache_bytes = breakdown.cache_bytes.saturating_add(sub_cache_total);
            discovered.push(entry);
            discovered.extend(cache_entries);
        }
    }
}

fn inspect_path_entry(label: &str, path: &Path, default_kind: AppDataPathKind) -> AppDataPath {
    let is_junction = is_directory_junction_or_reparse(path);
    let junction_target = if is_junction {
        read_directory_junction(path).ok().flatten()
    } else {
        None
    };

    let size_bytes = match junction_target.as_deref() {
        Some(target) => measure_dir_size_safe(target, DEFAULT_MAX_DEPTH),
        None if is_junction => 0,
        None => measure_dir_size_safe(path, DEFAULT_MAX_DEPTH),
    };

    let kind = if is_junction && junction_target.is_some() {
        AppDataPathKind::Migrated
    } else {
        default_kind
    };

    AppDataPath {
        label: label.to_string(),
        path: path.to_path_buf(),
        kind,
        size_bytes,
        is_junction,
        junction_target,
    }
}

fn discover_standard_user_data_dirs(app: &AppRecord) -> Vec<(String, PathBuf)> {
    let mut dirs = Vec::new();
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming_app_data = std::env::var_os("APPDATA").map(PathBuf::from);
    let user_profile = std::env::var_os("USERPROFILE").map(PathBuf::from);

    // UWP/MSIX package local state (`%LOCALAPPDATA%\Packages\<PackageFamilyName>`).
    if let (Some(local), Some(pfn)) = (local_app_data.as_deref(), app.package_family_name.as_deref())
        && is_safe_folder_token(pfn)
    {
        let pkg_dir = local.join("Packages").join(pfn);
        if pkg_dir.is_dir() {
            dirs.push(("Package Data".into(), pkg_dir));
        }
    }

    // Well-known high-footprint Windows apps whose AppData/Documents folder names differ from
    // their registry DisplayName (Edge, Chrome, VSCode, Cursor, QQ, WeChat, WPS, etc.).
    push_well_known_app_data_dirs(
        app,
        local_app_data.as_deref(),
        roaming_app_data.as_deref(),
        user_profile.as_deref(),
        &mut dirs,
    );

    let name_candidates = build_app_folder_candidates(app);
    let pub_candidates = build_publisher_candidates(&app.publisher);

    for name in &name_candidates {
        if let Some(local) = local_app_data.as_deref() {
            push_if_dir(&mut dirs, "Local AppData", local.join(name));
            for pub_name in &pub_candidates {
                push_if_dir(&mut dirs, "Local AppData", local.join(pub_name).join(name));
            }
        }
        if let Some(roaming) = roaming_app_data.as_deref() {
            push_if_dir(&mut dirs, "Roaming AppData", roaming.join(name));
            for pub_name in &pub_candidates {
                push_if_dir(&mut dirs, "Roaming AppData", roaming.join(pub_name).join(name));
            }
        }
    }

    dirs
}

fn push_well_known_app_data_dirs(
    app: &AppRecord,
    local: Option<&Path>,
    roaming: Option<&Path>,
    profile: Option<&Path>,
    dirs: &mut Vec<(String, PathBuf)>,
) {
    let lower_name = app.name.to_ascii_lowercase();
    let exe_stem = app
        .executable_path
        .as_deref()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if lower_name.contains("microsoft edge") || exe_stem == "msedge" {
        if let Some(l) = local {
            push_if_dir(dirs, "Edge User Data", l.join("Microsoft").join("Edge").join("User Data"));
        }
    } else if lower_name.contains("google chrome") || exe_stem == "chrome" {
        if let Some(l) = local {
            push_if_dir(dirs, "Chrome User Data", l.join("Google").join("Chrome").join("User Data"));
        }
    } else if lower_name.contains("visual studio code") || exe_stem == "code" {
        if let Some(r) = roaming {
            push_if_dir(dirs, "VS Code Data", r.join("Code"));
        }
        if let Some(u) = profile {
            push_if_dir(dirs, "VS Code Extensions", u.join(".vscode"));
        }
    } else if lower_name.starts_with("cursor") || exe_stem == "cursor" {
        if let Some(r) = roaming {
            push_if_dir(dirs, "Cursor Data", r.join("Cursor"));
        }
        if let Some(l) = local {
            push_if_dir(dirs, "Cursor Local Data", l.join("Cursor"));
        }
        if let Some(u) = profile {
            push_if_dir(dirs, "Cursor Extensions", u.join(".cursor"));
        }
    } else if lower_name.contains("wps office") || lower_name.contains("wps") {
        if let Some(r) = roaming {
            push_if_dir(dirs, "WPS Data", r.join("kingsoft"));
        }
        if let Some(l) = local {
            push_if_dir(dirs, "WPS Local Data", l.join("Kingsoft"));
        }
    } else if lower_name == "qq" || lower_name.starts_with("qq ") || exe_stem == "qq" {
        if let Some(r) = roaming {
            push_if_dir(dirs, "QQ Roaming Data", r.join("Tencent").join("QQ"));
            push_if_dir(dirs, "QQ NT Data", r.join("Tencent").join("QQNT"));
        }
        if let Some(l) = local {
            push_if_dir(dirs, "QQ Local Data", l.join("Tencent").join("QQ"));
        }
        if let Some(u) = profile {
            push_if_dir(dirs, "QQ Files", u.join("Documents").join("Tencent Files"));
        }
    } else if lower_name.contains("微信") || lower_name.contains("wechat") || exe_stem.contains("wechat") {
        if let Some(r) = roaming {
            push_if_dir(dirs, "WeChat Roaming Data", r.join("Tencent").join("WeChat"));
            push_if_dir(dirs, "WeChat Data", r.join("Tencent").join("xwechat"));
        }
        if let Some(u) = profile {
            push_if_dir(dirs, "WeChat Files", u.join("Documents").join("WeChat Files"));
            push_if_dir(dirs, "WeChat Files", u.join("Documents").join("xwechat_files"));
        }
    } else if lower_name.contains("quark") || lower_name.contains("夸克") {
        if let Some(l) = local {
            push_if_dir(dirs, "Quark Local Data", l.join("Quark"));
            push_if_dir(dirs, "Quark Local Data", l.join("QuarkCloudDrive"));
        }
        if let Some(r) = roaming {
            push_if_dir(dirs, "Quark Data", r.join("Quark"));
            push_if_dir(dirs, "Quark Data", r.join("QuarkCloudDrive"));
        }
    }
}

fn build_app_folder_candidates(app: &AppRecord) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_token = |raw: &str| {
        if let Some(tok) = sanitize_folder_candidate(raw)
            && !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&tok))
        {
            out.push(tok);
        }
    };

    push_token(&app.name);
    // Strip parenthesized suffixes like `Cursor (User)` or `WPS Office (12.1.0.29690)`.
    if let Some((head, _)) = app.name.split_once('(') {
        push_token(head);
    }
    // Strip trailing dotted version tokens like `OpenMausBot 0.1.146`.
    let trimmed_ver = strip_trailing_version_token(app.name.trim());
    push_token(trimmed_ver);
    if let Some(stem) = app
        .executable_path
        .as_deref()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
    {
        push_token(stem);
    }
    out
}

fn build_publisher_candidates(publisher: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_token = |raw: &str| {
        if let Some(tok) = sanitize_folder_candidate(raw)
            && !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&tok))
        {
            out.push(tok);
        }
    };
    push_token(publisher);
    for suffix in [" Corporation", " Inc.", " Inc", " LLC", " Ltd.", " Ltd", " Co., Ltd."] {
        if let Some(stripped) = publisher.trim().strip_suffix(suffix) {
            push_token(stripped);
        }
    }
    out
}

fn strip_trailing_version_token(name: &str) -> &str {
    let Some((head, tail)) = name.rsplit_once(' ') else {
        return name;
    };
    let clean_tail = tail.trim_start_matches(['v', 'V']);
    if !clean_tail.is_empty()
        && clean_tail.chars().all(|c| c.is_ascii_digit() || c == '.')
        && clean_tail.contains('.')
    {
        head.trim()
    } else {
        name
    }
}

fn push_if_dir(out: &mut Vec<(String, PathBuf)>, label: &str, path: PathBuf) {
    if path.is_dir() {
        out.push((label.to_string(), path));
    }
}

fn sanitize_folder_candidate(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !is_safe_folder_token(trimmed) {
        return None;
    }
    Some(trimmed.to_string())
}

fn is_safe_folder_token(token: &str) -> bool {
    if token.len() < 3
        || token.contains('\\')
        || token.contains('/')
        || token.contains(':')
        || token.contains("..")
    {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    !GENERIC_FOLDER_NAMES.contains(&lower.as_str())
}

fn mark_seen(seen: &mut HashSet<String>, path: &Path) -> bool {
    let key = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    seen.insert(key)
}
