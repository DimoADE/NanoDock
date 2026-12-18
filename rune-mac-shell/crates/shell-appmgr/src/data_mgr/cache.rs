//! Strict safety-bounded cache discovery and cleaner.
//!
//! Only explicitly allowlisted cache/log subdirectories may be cleaned; system directories,
//! drive roots, installation binary directories, user document trees, and core database files
//! are strictly refused.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::data_mgr::storage::is_directory_junction_or_reparse;
use crate::model::{AppDataPath, AppDataPathKind, AppMgrResult};

/// Single-segment allowlisted cache directory names (matched case-insensitively).
const ALLOWED_CACHE_LEAF_NAMES: &[&str] = &[
    "cache",
    "code cache",
    "gpucache",
    "dawncache",
    "dawngraphitecache",
    "dawnwebgpucache",
    "shadercache",
    "cacheddata",
    "grshadercache",
    "graphitedawncache",
    "cache_data",
    "webcache",
    "inetcache",
    "blob_storage",
    "temp",
    "tmp",
];

/// Single-segment allowlisted log directory names (matched case-insensitively).
const ALLOWED_LOG_LEAF_NAMES: &[&str] = &["logs", "log"];

/// Two-segment allowlisted relative directory tails `(parent, leaf)`.
const ALLOWED_TWO_PART_TAILS: &[(&str, &str)] = &[
    ("crashpad", "reports"),
    ("service worker", "cachestorage"),
];

/// High-value user document / database extensions that cache cleanup must never delete.
const PROTECTED_FILE_EXTENSIONS: &[&str] = &[
    "sqlite", "sqlite3", "db", "mdb", "accdb", "pst", "ost", "kdbx", "docx", "xlsx", "pptx",
    "pdf", "exe", "dll", "msi",
];

/// Returns `true` only when `path` is strictly within an allowlisted, non-system, non-reparse
/// cache or log subdirectory.
pub fn is_safe_cache_dir(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }

    let mut normal_segments: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir | Component::CurDir => return false,
            Component::Normal(os) => normal_segments.push(os.to_string_lossy().to_ascii_lowercase()),
            Component::Prefix(_) | Component::RootDir => {}
        }
    }

    // Must sit at least 2 normal levels deep (e.g. `<root>\<app>\Cache`), never `C:\` or `C:\Temp`.
    if normal_segments.len() < 2 {
        return false;
    }

    if is_protected_system_or_user_docs(&normal_segments) {
        return false;
    }

    if !matches_cache_whitelist(&normal_segments) {
        return false;
    }

    // Never follow a junction/symlink into an arbitrary target directory during cache cleanup.
    if is_directory_junction_or_reparse(path) {
        return false;
    }

    // Refuse directories that directly hold executable binaries (install root safeguard).
    if directory_contains_root_binaries(path) {
        return false;
    }

    true
}

/// Safely cleans files inside allowlisted `Cache` / `Logs` paths and returns total bytes freed.
///
/// Locked or in-use files are skipped gracefully without aborting the cleanup pass.
pub fn clean_app_cache(paths: &[AppDataPath]) -> AppMgrResult<u64> {
    let mut total_freed = 0u64;

    for item in paths {
        if !matches!(item.kind, AppDataPathKind::Cache | AppDataPathKind::Logs) {
            continue;
        }
        if !is_safe_cache_dir(&item.path) || !item.path.is_dir() {
            continue;
        }
        total_freed = total_freed.saturating_add(clean_dir_contents_safe(&item.path, 0));
    }

    Ok(total_freed)
}

/// Discovers allowlisted cache/log subdirectories under `base_dir` (including nested Chromium /
/// Electron / AppX profile containers such as `User Data\Default\Cache` or `LocalCache`).
/// Standalone cache-subdirectory discovery. Storage measurement now performs an equivalent
/// fused single-pass walk, so this helper is retained for internal reuse/diagnostics.
#[allow(dead_code)]
pub(crate) fn discover_cache_subdirs(base_dir: &Path) -> Vec<(PathBuf, AppDataPathKind)> {
    let mut found = Vec::new();
    discover_cache_subdirs_depth(base_dir, 0, &mut found);
    found
}

fn discover_cache_subdirs_depth(
    base_dir: &Path,
    depth: usize,
    found: &mut Vec<(PathBuf, AppDataPathKind)>,
) {
    let Ok(entries) = fs::read_dir(base_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let child = entry.path();
        if is_directory_junction_or_reparse(&child) || !child.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();

        if ALLOWED_CACHE_LEAF_NAMES.contains(&name.as_str()) && is_safe_cache_dir(&child) {
            found.push((child, AppDataPathKind::Cache));
        } else if ALLOWED_LOG_LEAF_NAMES.contains(&name.as_str()) && is_safe_cache_dir(&child) {
            found.push((child, AppDataPathKind::Logs));
        } else {
            let mut matched_two_part = false;
            for &(parent, leaf) in ALLOWED_TWO_PART_TAILS {
                if name == parent {
                    let nested = child.join(leaf);
                    if nested.is_dir() && is_safe_cache_dir(&nested) {
                        found.push((nested, AppDataPathKind::Cache));
                        matched_two_part = true;
                    }
                }
            }
            if !matched_two_part && depth < 2 && is_profile_container_dir(&name) {
                discover_cache_subdirs_depth(&child, depth + 1, found);
            }
        }
    }
}

fn is_profile_container_dir(lower_name: &str) -> bool {
    matches!(
        lower_name,
        "user data" | "default" | "localcache" | "localstate" | "tempstate" | "cache"
    ) || lower_name.starts_with("profile ")
}

/// Classifies a lower-cased directory leaf name as an allowlisted cache or log directory.
/// Shared by single-pass storage measurement so cache discovery matches cleanup safety rules.
pub(crate) fn cache_leaf_kind(lower_name: &str) -> Option<AppDataPathKind> {
    if ALLOWED_CACHE_LEAF_NAMES.contains(&lower_name) {
        Some(AppDataPathKind::Cache)
    } else if ALLOWED_LOG_LEAF_NAMES.contains(&lower_name) {
        Some(AppDataPathKind::Logs)
    } else {
        None
    }
}

/// Returns the expected nested leaf name when `lower_name` is the parent of an allowlisted
/// two-segment cache tail (e.g. `crashpad` -> `reports`, `service worker` -> `cachestorage`).
pub(crate) fn two_part_cache_leaf(lower_name: &str) -> Option<&'static str> {
    ALLOWED_TWO_PART_TAILS
        .iter()
        .find_map(|&(parent, leaf)| (lower_name == parent).then_some(leaf))
}

/// Returns `true` when discovery may descend into `lower_name` as a profile container.
pub(crate) fn is_cache_profile_container(lower_name: &str) -> bool {
    is_profile_container_dir(lower_name)
}

fn matches_cache_whitelist(segments: &[String]) -> bool {
    let Some(leaf) = segments.last().map(String::as_str) else {
        return false;
    };
    if ALLOWED_CACHE_LEAF_NAMES.contains(&leaf) || ALLOWED_LOG_LEAF_NAMES.contains(&leaf) {
        return true;
    }
    if segments.len() >= 3 {
        let parent = segments[segments.len() - 2].as_str();
        if ALLOWED_TWO_PART_TAILS
            .iter()
            .any(|&(p, l)| p == parent && l == leaf)
        {
            return true;
        }
    }
    false
}

fn is_protected_system_or_user_docs(segments: &[String]) -> bool {
    let first = segments.first().map(String::as_str).unwrap_or("");
    if matches!(
        first,
        "windows" | "system volume information" | "$recycle.bin" | "perflogs" | "recovery"
    ) {
        return true;
    }

    if first == "program files" || first == "program files (x86)" {
        // Never touch WindowsApps or top-level install binaries inside Program Files.
        if segments
            .get(1)
            .is_some_and(|s| s == "windowsapps" || s == "windows nt" || s == "common files")
        {
            return true;
        }
        // Inside Program Files\<App>, require at least 3 segments so `<App>` itself is never matched.
        if segments.len() < 3 {
            return true;
        }
    }

    if first == "programdata"
        && segments
            .get(1)
            .is_some_and(|s| s == "microsoft" && segments.get(2).is_some_and(|t| t == "windows"))
    {
        return true;
    }

    // Protect personal document folders under `Users\<name>\...`.
    if first == "users" && segments.len() >= 3 {
        let user_sub = segments[2].as_str();
        if matches!(
            user_sub,
            "documents" | "desktop" | "pictures" | "videos" | "music" | "downloads" | "onedrive"
        ) {
            return true;
        }
        // Protect `%LOCALAPPDATA%\Temp` root itself (must be at least a subdirectory inside Temp).
        if segments.len() == 5
            && user_sub == "appdata"
            && segments[3] == "local"
            && segments[4] == "temp"
        {
            return true;
        }
    }

    false
}

fn directory_contains_root_binaries(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten().take(64) {
        let p = entry.path();
        if p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("msi"))
        {
            return true;
        }
    }
    false
}

fn clean_dir_contents_safe(dir: &Path, depth: usize) -> u64 {
    const MAX_CLEAN_DEPTH: usize = 16;
    if depth > MAX_CLEAN_DEPTH || is_directory_junction_or_reparse(dir) {
        return 0;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };

    let mut freed = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };

        if is_directory_junction_or_reparse(&path) || meta.file_type().is_symlink() {
            continue;
        }

        if meta.is_dir() {
            freed = freed.saturating_add(clean_dir_contents_safe(&path, depth + 1));
            // Remove empty subdirectories gracefully; ignore errors if locked files remain.
            let _ = fs::remove_dir(&path);
        } else if meta.is_file() {
            if is_protected_file(&path) {
                continue;
            }
            let len = meta.len();
            if fs::remove_file(&path).is_ok() {
                freed = freed.saturating_add(len);
            }
        }
    }
    freed
}

fn is_protected_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            PROTECTED_FILE_EXTENSIONS
                .iter()
                .any(|p| ext.eq_ignore_ascii_case(p))
        })
}
