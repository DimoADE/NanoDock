//! Cycle-safe directory size measurement and three-tier application storage breakdown.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::data_mgr::cache::{
    cache_leaf_kind, is_cache_profile_container, two_part_cache_leaf,
};
use crate::data_mgr::reparse::read_directory_junction;
use crate::model::{AppDataPath, AppDataPathKind, AppRecord, AppStorageBreakdown};

const DEFAULT_MAX_DEPTH: usize = 32;
/// Entry cap for a single measurement pass so huge app trees (WeChat/Chrome/VS Code) cannot
/// trigger hundreds of thousands of syscalls on the background storage worker.
const MAX_MEASURE_ENTRIES: usize = 65_536;
/// Wall-clock cap for a single measurement pass; remaining entries are skipped gracefully.
const MAX_MEASURE_TIME: Duration = Duration::from_secs(10);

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

fn metadata_is_reparse(meta: &fs::Metadata) -> bool {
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

/// Returns `true` if `path` exists and is an NTFS reparse point (Junction/Symlink) or symlink.
pub fn is_directory_junction_or_reparse(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| metadata_is_reparse(&meta))
}

#[derive(Debug)]
struct CacheRootStat {
    path: PathBuf,
    kind: AppDataPathKind,
    size_bytes: u64,
}

#[derive(Debug, Default)]
struct TreeMeasure {
    total_bytes: u64,
    cache_roots: Vec<CacheRootStat>,
}

struct WalkFrame {
    dir: PathBuf,
    depth: usize,
    /// `Some(d)` while this directory is still on the cache-discovery frontier at depth `d`.
    disc_depth: Option<usize>,
    /// When the directory is an allowlisted two-segment cache parent (e.g. `crashpad`), the
    /// nested leaf name to look for (`reports`).
    two_part_leaf: Option<&'static str>,
    /// Index into `TreeMeasure::cache_roots` when already inside a discovered cache subtree.
    cache_root: Option<usize>,
}

fn register_cache_root(
    measure: &mut TreeMeasure,
    path: PathBuf,
    kind: AppDataPathKind,
) -> usize {
    let idx = measure.cache_roots.len();
    measure.cache_roots.push(CacheRootStat {
        path,
        kind,
        size_bytes: 0,
    });
    idx
}

/// Single-pass directory tree measurement.
///
/// Uses `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)` on Windows so file size,
/// directory bit and reparse-point bit arrive in one batch per directory (no per-entry
/// `symlink_metadata` calls). When `discover_caches` is enabled, allowlisted cache/log
/// subdirectories are identified during the same walk and their bytes are accumulated separately
/// so `UserData` totals and cache attribution need no second or third traversal.
fn measure_tree(root: &Path, max_depth: usize, discover_caches: bool) -> TreeMeasure {
    let mut measure = TreeMeasure::default();
    let Ok(root_meta) = fs::symlink_metadata(root) else {
        return measure;
    };
    if metadata_is_reparse(&root_meta) {
        return measure;
    }
    if root_meta.is_file() {
        measure.total_bytes = root_meta.len();
        return measure;
    }
    if !root_meta.is_dir() {
        return measure;
    }

    let started = Instant::now();
    let mut visited = 0usize;
    let mut stack = vec![WalkFrame {
        dir: root.to_path_buf(),
        depth: 0,
        disc_depth: discover_caches.then_some(0usize),
        two_part_leaf: None,
        cache_root: None,
    }];

    while let Some(frame) = stack.pop() {
        if visited >= MAX_MEASURE_ENTRIES || started.elapsed() > MAX_MEASURE_TIME {
            break;
        }
        let parent_depth = frame.depth;
        let parent_disc = frame.disc_depth;
        let parent_two_part = frame.two_part_leaf;
        let parent_cache_root = frame.cache_root;
        let parent_dir = frame.dir;
        let stop = std::sync::atomic::AtomicBool::new(false);

        for_each_dir_entry(&parent_dir, |name, is_dir, is_reparse, size| {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            if visited >= MAX_MEASURE_ENTRIES || started.elapsed() > MAX_MEASURE_TIME {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            visited += 1;
            if is_reparse {
                return;
            }
            if !is_dir {
                measure.total_bytes = measure.total_bytes.saturating_add(size);
                if let Some(idx) = parent_cache_root {
                    measure.cache_roots[idx].size_bytes =
                        measure.cache_roots[idx].size_bytes.saturating_add(size);
                }
                return;
            }
            if parent_depth >= max_depth {
                return;
            }

            let child_path = parent_dir.join(name);
            let mut child_cache_root = parent_cache_root;
            let mut child_disc = None;
            let mut child_two_part = None;

            if parent_cache_root.is_none() {
                if let Some(leaf) = parent_two_part {
                    if name.eq_ignore_ascii_case(leaf) && is_safe_cache_child(&child_path) {
                        child_cache_root =
                            Some(register_cache_root(&mut measure, child_path.clone(), AppDataPathKind::Cache));
                    }
                } else if let Some(d) = parent_disc {
                    let lower = name.to_ascii_lowercase();
                    let mut matched_cache_leaf = false;
                    if let Some(kind) = cache_leaf_kind(&lower)
                        && is_safe_cache_child(&child_path)
                    {
                        child_cache_root =
                            Some(register_cache_root(&mut measure, child_path.clone(), kind));
                        matched_cache_leaf = true;
                    }
                    if !matched_cache_leaf {
                        if let Some(leaf) = two_part_cache_leaf(&lower) {
                            child_two_part = Some(leaf);
                        } else if d < 2 && is_cache_profile_container(&lower) {
                            child_disc = Some(d + 1);
                        }
                    }
                }
            }

            stack.push(WalkFrame {
                dir: child_path,
                depth: parent_depth + 1,
                disc_depth: child_disc,
                two_part_leaf: child_two_part,
                cache_root: child_cache_root,
            });
        }, || stop.load(std::sync::atomic::Ordering::Relaxed));
    }

    measure
}

fn is_safe_cache_child(path: &Path) -> bool {
    crate::data_mgr::cache::is_safe_cache_dir(path)
}

/// Enumerates one directory via `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)`
/// on Windows, yielding `(name, is_dir, is_reparse, size_bytes)` without per-entry stat calls.
#[cfg(windows)]
fn for_each_dir_entry(
    dir: &Path,
    mut visit: impl FnMut(&str, bool, bool, u64),
    should_stop: impl Fn() -> bool,
) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        WIN32_FIND_DATAW,
    };
    use windows::core::PCWSTR;

    struct FindHandle(HANDLE);
    impl Drop for FindHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: handle came from FindFirstFileExW and is closed exactly once.
                unsafe {
                    let _ = FindClose(self.0);
                }
            }
        }
    }

    let pattern = dir.join("*");
    let wide = build_extended_wide(&pattern);
    let mut find_data = WIN32_FIND_DATAW::default();
    // SAFETY: `wide` is NUL-terminated UTF-16 and `find_data` is valid writable memory.
    let Ok(handle) = (unsafe {
        FindFirstFileExW(
            PCWSTR(wide.as_ptr()),
            FindExInfoBasic,
            std::ptr::from_mut(&mut find_data).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    }) else {
        return;
    };
    let _guard = FindHandle(handle);

    loop {
        if should_stop() {
            return;
        }
        let nul = find_data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(find_data.cFileName.len());
        let name_utf16 = &find_data.cFileName[..nul];
        let is_dot = (nul == 1 && name_utf16[0] == u16::from(b'.'))
            || (nul == 2
                && name_utf16[0] == u16::from(b'.')
                && name_utf16[1] == u16::from(b'.'));
        if !is_dot {
            let name = String::from_utf16_lossy(name_utf16);
            let attrs = find_data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
            let size = (u64::from(find_data.nFileSizeHigh) << 32) | u64::from(find_data.nFileSizeLow);
            visit(&name, is_dir, is_reparse, size);
        }
        // SAFETY: `handle` is valid and `find_data` is writable for the next entry.
        if unsafe { FindNextFileW(handle, &mut find_data) }.is_err() {
            break;
        }
    }
}

#[cfg(windows)]
fn build_extended_wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    let text = path.to_string_lossy();
    let mut out = Vec::with_capacity(raw.len() + 8);
    if path.is_absolute() && !text.starts_with(r"\\?\") && !text.starts_with(r"\\.\") {
        if text.starts_with(r"\\") && raw.len() >= 2 {
            out.extend(r"\\?\UNC\".encode_utf16());
            out.extend_from_slice(&raw[2..]);
        } else {
            out.extend(r"\\?\".encode_utf16());
            out.extend_from_slice(&raw);
        }
    } else {
        out.extend_from_slice(&raw);
    }
    out.push(0);
    out
}

#[cfg(not(windows))]
fn for_each_dir_entry(
    dir: &Path,
    mut visit: impl FnMut(&str, bool, bool, u64),
    should_stop: impl Fn() -> bool,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if should_stop() {
            return;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        visit(
            &name,
            meta.is_dir(),
            metadata_is_reparse(&meta),
            if meta.is_file() { meta.len() } else { 0 },
        );
    }
}

/// Measures the total byte size of a file or directory tree without recursing into NTFS reparse
/// points / symlinks or exceeding `max_depth`.
pub fn measure_dir_size_safe(path: &Path, max_depth: usize) -> u64 {
    measure_tree(path, max_depth, false).total_bytes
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
    match kind {
        AppDataPathKind::InstallDir => {
            let entry = inspect_path_entry(label, path, kind);
            breakdown.program_bytes = breakdown.program_bytes.saturating_add(entry.size_bytes);
            discovered.push(entry);
        }
        AppDataPathKind::Cache | AppDataPathKind::Logs => {
            let entry = inspect_path_entry(label, path, kind);
            breakdown.cache_bytes = breakdown.cache_bytes.saturating_add(entry.size_bytes);
            discovered.push(entry);
        }
        AppDataPathKind::UserData | AppDataPathKind::Migrated => {
            // Single fused pass: measure the whole tree AND identify allowlisted cache/log
            // subdirectories at the same time (no second discovery walk, no re-measurement).
            let is_junction = is_directory_junction_or_reparse(path);
            let junction_target = if is_junction {
                read_directory_junction(path).ok().flatten()
            } else {
                None
            };
            let scan_root = junction_target.as_deref().unwrap_or(path);
            let measured = if is_junction && junction_target.is_none() {
                TreeMeasure::default()
            } else {
                measure_tree(scan_root, DEFAULT_MAX_DEPTH, true)
            };

            let mut sub_cache_total = 0u64;
            let mut cache_entries = Vec::new();
            for root in measured.cache_roots {
                if !mark_seen(seen, &root.path) {
                    continue;
                }
                let sub_label = root
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Cache")
                    .to_string();
                sub_cache_total = sub_cache_total.saturating_add(root.size_bytes);
                cache_entries.push(AppDataPath {
                    label: sub_label,
                    path: root.path,
                    kind: root.kind,
                    size_bytes: root.size_bytes,
                    is_junction: false,
                    junction_target: None,
                });
            }

            let net_user_data = measured.total_bytes.saturating_sub(sub_cache_total);
            let entry = AppDataPath {
                label: label.to_string(),
                path: path.to_path_buf(),
                kind: if is_junction && junction_target.is_some() {
                    AppDataPathKind::Migrated
                } else {
                    kind
                },
                size_bytes: net_user_data,
                is_junction,
                junction_target,
            };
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

pub(super) fn build_app_folder_candidates(app: &AppRecord) -> Vec<String> {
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

pub(super) fn build_publisher_candidates(publisher: &str) -> Vec<String> {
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

pub(super) fn strip_trailing_version_token(name: &str) -> &str {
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

pub(super) fn is_safe_folder_token(token: &str) -> bool {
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
