//! Top-level application inventory scanner and fast per-app data path discovery.

use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::inventory::appx::scan_appx_packages;
use crate::inventory::dedup::{deduplicate_apps, sort_apps};
use crate::inventory::portable::scan_portable_apps;
use crate::inventory::registry::{is_generic_root_dir, scan_registry_apps};
use crate::model::{AppDataPath, AppDataPathKind, AppRecord, AppSortField};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

const BLOCKED_CANDIDATE_NAMES: [&str; 14] = [
    "microsoft",
    "windows",
    "common",
    "common files",
    "system",
    "system32",
    "temp",
    "tmp",
    "programs",
    "program files",
    "packages",
    "cache",
    "data",
    "app",
];

const CACHE_SUBDIR_NAMES: [&str; 8] = [
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "CachedData",
    "ShaderCache",
    "LocalCache",
    "TempState",
];

const LOG_SUBDIR_NAMES: [&str; 3] = ["logs", "Logs", "CrashDumps"];

/// Scans all installed applications across Registry, MSI, AppX, and Portable sources,
/// deduplicates overlapping records, optionally hides system components, and returns a sorted list.
pub fn scan_installed_apps(include_system_components: bool) -> Vec<AppRecord> {
    let mut combined = scan_registry_apps();
    combined.extend(scan_appx_packages());
    combined.extend(scan_portable_apps());

    let mut apps = deduplicate_apps(combined);
    if !include_system_components {
        apps.retain(|app| !app.is_system_component);
    }
    sort_apps(&mut apps, AppSortField::NameAsc);
    apps
}

/// Quickly discovers filesystem paths owned by `app`: installation directory, AppData Roaming/Local,
/// AppX `Packages\<FamilyName>` storage, and well-known cache/log subdirectories.
pub fn discover_app_data_paths(app: &AppRecord) -> Vec<AppDataPath> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some(install_dir) = app.install_dir.as_deref()
        && install_dir.exists()
        && !is_generic_root_dir(install_dir)
    {
        push_unique_path(
            &mut out,
            &mut seen,
            "Install Directory",
            install_dir,
            AppDataPathKind::InstallDir,
        );
    }

    if let Some(migrated) = app.migrated_to.as_deref()
        && migrated.exists()
    {
        push_unique_path(
            &mut out,
            &mut seen,
            "Migrated Location",
            migrated,
            AppDataPathKind::Migrated,
        );
    }

    if let Some(local_appdata) = env_path("LOCALAPPDATA") {
        if let Some(family) = app.package_family_name.as_deref() {
            let pkg_root = local_appdata.join("Packages").join(family);
            if pkg_root.is_dir() {
                push_unique_path(
                    &mut out,
                    &mut seen,
                    "AppX Package Data",
                    &pkg_root,
                    AppDataPathKind::UserData,
                );
                for cache_rel in ["LocalCache", "TempState", r"AC\INetCache"] {
                    let sub = pkg_root.join(cache_rel);
                    if sub.is_dir() {
                        push_unique_path(
                            &mut out,
                            &mut seen,
                            "AppX Cache",
                            &sub,
                            AppDataPathKind::Cache,
                        );
                    }
                }
            }
        }
        discover_under_appdata_root(&local_appdata, "AppData Local", app, &mut seen, &mut out);
    }

    if let Some(roaming_appdata) = env_path("APPDATA") {
        discover_under_appdata_root(&roaming_appdata, "AppData Roaming", app, &mut seen, &mut out);
    }

    if let Some(program_data) = env_path("ProgramData") {
        discover_under_appdata_root(&program_data, "ProgramData", app, &mut seen, &mut out);
    }

    out
}

fn discover_under_appdata_root(
    root: &Path,
    label_prefix: &str,
    app: &AppRecord,
    seen: &mut HashSet<String>,
    out: &mut Vec<AppDataPath>,
) {
    if !root.is_dir() {
        return;
    }
    let candidates = candidate_folder_names(app);
    for folder in &candidates {
        let direct = root.join(folder);
        if direct.is_dir() {
            push_unique_path(out, seen, label_prefix, &direct, AppDataPathKind::UserData);
            collect_cache_and_log_children(&direct, seen, out);
        }
        if !app.publisher.trim().is_empty() && !is_blocked_candidate(&app.publisher) {
            let nested = root.join(app.publisher.trim()).join(folder);
            if nested.is_dir() {
                push_unique_path(out, seen, label_prefix, &nested, AppDataPathKind::UserData);
                collect_cache_and_log_children(&nested, seen, out);
            }
        }
    }
}

fn collect_cache_and_log_children(
    base_dir: &Path,
    seen: &mut HashSet<String>,
    out: &mut Vec<AppDataPath>,
) {
    for sub in CACHE_SUBDIR_NAMES {
        let p = base_dir.join(sub);
        if p.is_dir() {
            push_unique_path(out, seen, &format!("Cache ({sub})"), &p, AppDataPathKind::Cache);
        }
    }
    for sub in LOG_SUBDIR_NAMES {
        let p = base_dir.join(sub);
        if p.is_dir() {
            push_unique_path(out, seen, &format!("Logs ({sub})"), &p, AppDataPathKind::Logs);
        }
    }
}

fn candidate_folder_names(app: &AppRecord) -> Vec<String> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();

    let mut push = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.len() < 3 || is_blocked_candidate(trimmed) {
            return;
        }
        if trimmed.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            return;
        }
        if seen.insert(trimmed.to_ascii_lowercase()) {
            names.push(trimmed.to_owned());
        }
    };

    push(&app.name);
    if let Some(stem) = app
        .executable_path
        .as_deref()
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
    {
        push(stem);
    }
    if let Some(dir_name) = app
        .install_dir
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
    {
        push(dir_name);
    }
    names
}

fn is_blocked_candidate(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    BLOCKED_CANDIDATE_NAMES.contains(&lower.as_str())
}

fn push_unique_path(
    out: &mut Vec<AppDataPath>,
    seen: &mut HashSet<String>,
    label: &str,
    path: &Path,
    kind: AppDataPathKind,
) {
    let norm = path
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    if !seen.insert(norm) {
        return;
    }
    let (is_junction, junction_target) = detect_reparse_junction(path);
    out.push(AppDataPath {
        label: label.to_owned(),
        path: path.to_path_buf(),
        kind: if is_junction && kind == AppDataPathKind::InstallDir {
            AppDataPathKind::Migrated
        } else {
            kind
        },
        size_bytes: 0,
        is_junction,
        junction_target,
    });
}

fn detect_reparse_junction(path: &Path) -> (bool, Option<PathBuf>) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (false, None);
    };
    let is_reparse = (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
    if !is_reparse {
        return (false, None);
    }
    let target = std::fs::read_link(path).ok();
    (true, target)
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}
