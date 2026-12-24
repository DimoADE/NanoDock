//! Strict Windows system path whitelist, Win32 canonicalization, reparse-point defense,
//! and shared runtime/framework protection rules.
//!
//! Guards every leftover scanner, elevated cleanup, and quarantine backup/restore path operation
//! so critical Windows directories, user root folders, driver/runtime stores, 8.3 short-name
//! aliases, traversal paths, reparse points, and NanoDock's own directory are never touched.

use std::path::{Component, Path, PathBuf};

use crate::model::{AppMgrError, AppMgrResult};

const SHARED_FRAMEWORK_MARKERS: [&str; 17] = [
    ".net",
    "dotnet",
    "vc++",
    "vcredist",
    "visual c++",
    "webview2",
    "edgewebview",
    "directx",
    "vulkan",
    "opengl",
    "nvidia",
    "amd",
    "intel",
    "windows kits",
    "common files",
    "microsoft.net",
    "microsoft\\shared",
];

/// Normalizes a Windows path for case-insensitive protection and deduplication checks.
pub(crate) fn normalize_windows_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(collapsed) = lexical_collapse_windows_path(&raw) {
        return collapsed;
    }
    let trimmed = raw.trim();
    let without_verbatim = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    let unified = without_verbatim.replace('/', r"\");
    let stripped = unified.trim_end_matches('\\');
    stripped.to_ascii_lowercase()
}

/// Normalizes a display name or directory stem for resilient token matching.
pub(crate) fn normalize_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '.' | '®' | '™'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Returns `true` when `path_lower` points inside a shared runtime/framework location
/// (such as `.NET`, `VC++`, or `WebView2`) that should be automatically skipped unless the
/// application being uninstalled IS that runtime itself.
pub(crate) fn is_shared_framework_path(path_lower: &str, app_name_norm: &str) -> bool {
    for marker in SHARED_FRAMEWORK_MARKERS {
        if path_lower.contains(marker) {
            let marker_norm = normalize_token(marker);
            if app_name_norm != marker_norm {
                return true;
            }
        }
    }
    false
}

/// Validates that `path` is a clean, drive-qualified absolute Windows path without quotes,
/// control characters, traversal (`..` / `.`), UNC/device prefixes, or NTFS alternate data streams.
pub(crate) fn validate_absolute_clean_path(field: &str, path: &Path) -> AppMgrResult<()> {
    let text = path.to_str().ok_or_else(|| {
        AppMgrError::InvalidInput(format!("{field} is not valid UTF-8"))
    })?;
    if text.is_empty()
        || text.contains(['"', '\0', '\r', '\n'])
        || text.starts_with(r"\\")
        || text.starts_with("//")
        || text.contains("..")
    {
        return Err(AppMgrError::InvalidInput(format!(
            "{field} must be a clean absolute path without quotes, device prefix, or traversal: {text}"
        )));
    }
    let bytes = text.as_bytes();
    let is_drive_abs = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    if !is_drive_abs || text[2..].contains(':') {
        return Err(AppMgrError::InvalidInput(format!(
            "{field} must be a drive-qualified absolute path without alternate data streams: {text}"
        )));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir | Component::CurDir) {
            return Err(AppMgrError::InvalidInput(format!(
                "{field} must not contain relative traversal components: {text}"
            )));
        }
    }
    Ok(())
}

/// Performs full security validation for a destructive cleanup, quarantine, or restore target path:
/// 1. Clean drive-qualified absolute path check (`validate_absolute_clean_path`).
/// 2. Win32 canonicalization (`GetFullPathNameW` + `GetLongPathNameW` + `GetFinalPathNameByHandleW`)
///    and protected system directory / 8.3 short-name guard (`is_protected_system_path`).
/// 3. Direct reparse-point / symlink / NTFS junction rejection (`FILE_ATTRIBUTE_REPARSE_POINT`).
pub(crate) fn validate_clean_target_path(field: &str, path: &Path) -> AppMgrResult<()> {
    validate_absolute_clean_path(field, path)?;
    if is_protected_system_path(path) {
        return Err(AppMgrError::ProtectedTarget(format!(
            "refusing to target protected system path ({field}): {}",
            path.display()
        )));
    }
    if is_path_reparse_point(path) {
        return Err(AppMgrError::ProtectedTarget(format!(
            "refusing to target reparse point or symlink ({field}): {}",
            path.display()
        )));
    }
    Ok(())
}

/// Resolves a relative path from a quarantine manifest strictly within `base_dir`.
///
/// Requires every path component to be [`Component::Normal`] (forbidding `ParentDir`, `CurDir`,
/// `RootDir`, and `Prefix`), rejects any reparse point along the resolved chain, and verifies
/// via Win32 final path resolution that an existing target cannot escape `base_dir`.
pub(crate) fn resolve_confined_relative_path(base_dir: &Path, rel: &str) -> AppMgrResult<PathBuf> {
    if rel.is_empty()
        || rel.contains(['\0', '\r', '\n', ':'])
        || rel.starts_with(['/', '\\'])
        || rel.contains("..")
    {
        return Err(AppMgrError::InvalidInput(format!(
            "invalid relative path in quarantine manifest: {rel}"
        )));
    }
    if is_path_reparse_point(base_dir) {
        return Err(AppMgrError::ProtectedTarget(format!(
            "quarantine batch directory must not be a reparse point: {}",
            base_dir.display()
        )));
    }

    let mut joined = base_dir.to_path_buf();
    let mut normal_count = 0usize;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => {
                if seg.is_empty() || seg == "." || seg == ".." {
                    return Err(AppMgrError::InvalidInput(format!(
                        "unsafe path segment in quarantine manifest: {rel}"
                    )));
                }
                joined.push(seg);
                normal_count += 1;
                if is_path_reparse_point(&joined) {
                    return Err(AppMgrError::ProtectedTarget(format!(
                        "refusing to traverse reparse point inside quarantine batch: {}",
                        joined.display()
                    )));
                }
            }
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => {
                return Err(AppMgrError::InvalidInput(format!(
                    "manifest relative path contains forbidden component: {rel}"
                )));
            }
        }
    }
    if normal_count == 0 {
        return Err(AppMgrError::InvalidInput(format!(
            "manifest relative path has no normal components: {rel}"
        )));
    }

    #[cfg(windows)]
    if joined.exists() {
        let Some(base_final) = win32_get_final_path_by_handle(base_dir) else {
            return Err(AppMgrError::ProtectedTarget(format!(
                "unable to canonicalize quarantine base directory: {}",
                base_dir.display()
            )));
        };
        let Some(joined_final) = win32_get_final_path_by_handle(&joined) else {
            return Err(AppMgrError::ProtectedTarget(format!(
                "unable to canonicalize quarantine artifact path: {}",
                joined.display()
            )));
        };
        let base_norm = lexical_collapse_windows_path(&base_final.to_string_lossy());
        let joined_norm = lexical_collapse_windows_path(&joined_final.to_string_lossy());
        let confined = match (base_norm.as_deref(), joined_norm.as_deref()) {
            (Some(b), Some(j)) => starts_with_path_segment(j, b),
            _ => false,
        };
        if !confined {
            return Err(AppMgrError::ProtectedTarget(format!(
                "quarantine artifact escapes batch directory: {rel}"
            )));
        }
    }

    Ok(joined)
}

/// Returns `true` when `path` exists on disk and carries `FILE_ATTRIBUTE_REPARSE_POINT`
/// (NTFS Directory Junction, symlink, mount point, etc.).
pub(crate) fn is_path_reparse_point(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
        };
        use windows::core::PCWSTR;

        let wide = encode_wide_nul(path);
        // SAFETY: `wide` is NUL-terminated UTF-16 valid for the call duration.
        let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
        attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
    }
    #[cfg(not(windows))]
    {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
    }
}

/// Returns `true` when `path` is a protected Windows system, root, runtime, or NanoDock directory
/// that must NEVER be deleted, quarantined, or overwritten.
///
/// Defends against `..` traversal, trailing dot/space tricks, 8.3 short-name aliases
/// (`PROGRA~1`, `WINDOW~1`), and symlink/NTFS junction redirection via Win32 canonicalization.
pub fn is_protected_system_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let Some(collapsed) = lexical_collapse_windows_path(&raw) else {
        return true;
    };
    if is_protected_collapsed_path(&collapsed) {
        return true;
    }

    #[cfg(windows)]
    {
        let Some(full_path) = win32_get_full_path_name(path) else {
            return true;
        };
        let Some(full_collapsed) = lexical_collapse_windows_path(&full_path.to_string_lossy())
        else {
            return true;
        };
        if is_protected_collapsed_path(&full_collapsed) {
            return true;
        }

        let long_path = win32_expand_long_path_best_effort(&full_path);
        let Some(long_collapsed) = lexical_collapse_windows_path(&long_path.to_string_lossy())
        else {
            return true;
        };
        if is_protected_collapsed_path(&long_collapsed)
            || has_8dot3_short_name_segment(&long_collapsed)
        {
            return true;
        }

        match win32_resolve_final_path_with_tail(&long_path) {
            FinalPathResolution::UnresolvableReparsePoint => return true,
            FinalPathResolution::Resolved(final_path) => {
                let Some(final_collapsed) =
                    lexical_collapse_windows_path(&final_path.to_string_lossy())
                else {
                    return true;
                };
                if is_protected_collapsed_path(&final_collapsed) {
                    return true;
                }
            }
            FinalPathResolution::NotOnDisk => {}
        }
        false
    }

    #[cfg(not(windows))]
    {
        has_8dot3_short_name_segment(&collapsed)
    }
}

/// Lexically collapses a drive-qualified Windows path (resolving `.` and `..`, unifying slashes,
/// stripping verbatim `\\?\` prefix for drive paths, and stripping Windows trailing dots/spaces
/// per path segment). Returns `None` for empty, relative, UNC, device, ADS, or control-char paths.
fn lexical_collapse_windows_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(['\0', '\r', '\n']) {
        return None;
    }
    let without_verbatim = if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        let rb = rest.as_bytes();
        if rb.len() >= 2 && rb[0].is_ascii_alphabetic() && rb[1] == b':' {
            rest
        } else {
            return None;
        }
    } else if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return None;
    } else {
        trimmed
    };

    let unified = without_verbatim.replace('/', r"\");
    let bytes = unified.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let drive = unified[..2].to_ascii_lowercase();
    let rest = &unified[2..];
    if rest.contains(':') {
        return None;
    }
    if rest.is_empty() {
        return Some(drive);
    }
    if !rest.starts_with('\\') {
        return None;
    }

    let mut stack: Vec<String> = Vec::new();
    for seg in rest.split('\\') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            stack.pop();
            continue;
        }
        let cleaned = seg.trim_end_matches(['.', ' ']).to_ascii_lowercase();
        if cleaned.is_empty() {
            return None;
        }
        stack.push(cleaned);
    }

    if stack.is_empty() {
        Some(format!(r"{drive}\"))
    } else {
        Some(format!(r"{drive}\{}", stack.join(r"\")))
    }
}

/// Detects Windows 8.3 short-name path segments such as `PROGRA~1`, `WINDOW~1`, or `MICROS~2`.
fn has_8dot3_short_name_segment(collapsed_lower: &str) -> bool {
    let Some(after_drive) = collapsed_lower.get(2..) else {
        return false;
    };
    for seg in after_drive.split('\\').filter(|s| !s.is_empty()) {
        let (stem, ext_ok) = match seg.split_once('.') {
            Some((s, e)) => (s, !e.contains('.') && e.len() <= 3),
            None => (seg, true),
        };
        if !ext_ok || stem.len() > 8 {
            continue;
        }
        if let Some((prefix, digits)) = stem.rsplit_once('~')
            && !prefix.is_empty()
            && !digits.is_empty()
            && digits.len() <= 4
            && digits.bytes().all(|b| b.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

fn is_protected_collapsed_path(norm: &str) -> bool {
    if norm.is_empty() || norm.len() <= 2 {
        return true;
    }
    let after_drive = &norm[2..];
    if after_drive.is_empty() || after_drive == r"\" {
        return true;
    }

    is_protected_system_root_or_subtree(after_drive)
        || is_protected_user_root(after_drive)
        || is_protected_nanodock_or_runtime(norm, after_drive)
}

fn is_protected_system_root_or_subtree(after_drive: &str) -> bool {
    let exact_roots = [
        r"\program files",
        r"\program files (x86)",
        r"\program files\common files",
        r"\program files (x86)\common files",
        r"\programdata",
        r"\programdata\microsoft",
        r"\programdata\microsoft\windows",
        r"\users",
        r"\users\public",
        r"\users\default",
    ];
    if exact_roots.contains(&after_drive) {
        return true;
    }

    let protected_subtrees = [
        r"\windows",
        r"\system32",
        r"\syswow64",
        r"\$recycle.bin",
        r"\system volume information",
        r"\recovery",
        r"\perflogs",
        r"\boot",
        r"\program files\windowsapps",
        r"\program files\windows defender",
        r"\program files\windows nt",
        r"\program files\windows mail",
        r"\program files\windows media player",
        r"\program files\windowspowershell",
        r"\program files\internet explorer",
        r"\program files (x86)\windows defender",
        r"\program files (x86)\windows nt",
        r"\program files (x86)\internet explorer",
        r"\program files (x86)\windows kits",
        r"\program files\windows kits",
        r"\programdata\microsoft\windows defender",
    ];
    for prefix in protected_subtrees {
        if after_drive == prefix || starts_with_path_segment(after_drive, prefix) {
            return true;
        }
    }

    for env_var in ["SystemRoot", "WINDIR"] {
        if let Ok(val) = std::env::var(env_var) {
            let env_norm = normalize_windows_path(Path::new(&val));
            if !env_norm.is_empty()
                && let Some(env_after) = env_norm.get(2..)
                && (after_drive == env_after || starts_with_path_segment(after_drive, env_after))
            {
                return true;
            }
        }
    }
    false
}

fn is_protected_user_root(after_drive: &str) -> bool {
    let Some(rest) = after_drive.strip_prefix(r"\users\") else {
        return false;
    };
    let segments: Vec<&str> = rest.split('\\').filter(|s| !s.is_empty()).collect();
    match segments.as_slice() {
        [_] => true,
        [_, sub] => matches!(
            *sub,
            "appdata"
                | "desktop"
                | "documents"
                | "downloads"
                | "pictures"
                | "videos"
                | "music"
                | "favorites"
                | "contacts"
                | "searches"
                | "links"
                | "onedrive"
        ),
        [_, "appdata", tier] => matches!(*tier, "local" | "roaming" | "locallow"),
        [_, "appdata", "local" | "roaming", sub] => {
            matches!(*sub, "temp" | "microsoft" | "packages")
        }
        [_, "appdata", "roaming", "microsoft", "windows"] => true,
        [_, "appdata", "roaming", "microsoft", "windows", "start menu"] => true,
        [_, "appdata", "roaming", "microsoft", "windows", "start menu", "programs"] => true,
        _ => false,
    }
}

fn is_protected_nanodock_or_runtime(full_norm: &str, after_drive: &str) -> bool {
    if after_drive.split('\\').any(|seg| seg == "nanodock") {
        return true;
    }
    if after_drive.contains(r"\drivers\")
        || after_drive.ends_with(r"\drivers")
        || after_drive.contains(r"\driverstore")
        || after_drive.contains(r"\microsoft.net")
        || after_drive.contains(r"\winsxs")
    {
        return true;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        let self_dir = normalize_windows_path(exe_dir);
        if !self_dir.is_empty()
            && self_dir.len() > 4
            && (full_norm == self_dir || starts_with_path_segment(full_norm, &self_dir))
            && self_dir.contains("nanodock")
            && !self_dir.contains(r"\target\")
        {
            return true;
        }
    }
    false
}

fn starts_with_path_segment(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('\\'))
}

#[cfg(windows)]
enum FinalPathResolution {
    Resolved(PathBuf),
    UnresolvableReparsePoint,
    NotOnDisk,
}

#[cfg(windows)]
fn encode_wide_nul(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn win32_get_full_path_name(path: &Path) -> Option<PathBuf> {
    use windows::Win32::Storage::FileSystem::GetFullPathNameW;
    use windows::core::PCWSTR;

    let wide = encode_wide_nul(path);
    let mut buf = vec![0u16; 260];
    for _ in 0..3 {
        // SAFETY: `wide` is NUL-terminated UTF-16 and `buf` is valid writable memory.
        let len = unsafe { GetFullPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf), None) };
        if len == 0 {
            return None;
        }
        let len_usize = len as usize;
        if len_usize < buf.len() {
            return Some(PathBuf::from(String::from_utf16_lossy(&buf[..len_usize])));
        }
        buf.resize(len_usize + 1, 0);
    }
    None
}

#[cfg(windows)]
fn win32_get_long_path_name(path: &Path) -> Option<PathBuf> {
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    use windows::core::PCWSTR;

    let wide = encode_wide_nul(path);
    let mut buf = vec![0u16; 260];
    for _ in 0..3 {
        // SAFETY: `wide` is NUL-terminated UTF-16 and `buf` is valid writable memory.
        let len = unsafe { GetLongPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf)) };
        if len == 0 {
            return None;
        }
        let len_usize = len as usize;
        if len_usize < buf.len() {
            return Some(PathBuf::from(String::from_utf16_lossy(&buf[..len_usize])));
        }
        buf.resize(len_usize + 1, 0);
    }
    None
}

#[cfg(windows)]
fn win32_expand_long_path_best_effort(path: &Path) -> PathBuf {
    if let Some(long) = win32_get_long_path_name(path) {
        return long;
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let (Some(parent), Some(name)) = (cur.parent(), cur.file_name()) {
        tail.push(name.to_os_string());
        cur = parent;
        if let Some(mut expanded) = win32_get_long_path_name(cur) {
            for seg in tail.into_iter().rev() {
                expanded.push(seg);
            }
            return expanded;
        }
    }
    path.to_path_buf()
}

#[cfg(windows)]
fn win32_get_final_path_by_handle(path: &Path) -> Option<PathBuf> {
    use shell_win32::OwnedHandle;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetFinalPathNameByHandleW, OPEN_EXISTING, VOLUME_NAME_DOS,
    };
    use windows::core::PCWSTR;

    let wide = encode_wide_nul(path);
    // SAFETY: `wide` is NUL-terminated UTF-16; `desired_access = 0` queries metadata without
    // requiring read/write permissions, and `OwnedHandle` closes the handle on drop.
    let raw_handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .ok()?;
    let handle = OwnedHandle::from_raw(raw_handle)?;

    let mut buf = vec![0u16; 260];
    for _ in 0..3 {
        // SAFETY: `handle` is valid and `buf` is valid writable UTF-16 storage.
        let len = unsafe { GetFinalPathNameByHandleW(handle.0, &mut buf, VOLUME_NAME_DOS) };
        if len == 0 {
            return None;
        }
        let len_usize = len as usize;
        if len_usize < buf.len() {
            return Some(PathBuf::from(String::from_utf16_lossy(&buf[..len_usize])));
        }
        buf.resize(len_usize + 1, 0);
    }
    None
}

#[cfg(windows)]
fn win32_resolve_final_path_with_tail(path: &Path) -> FinalPathResolution {
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
    };
    use windows::core::PCWSTR;

    let mut tail = Vec::new();
    let mut cur = path;
    loop {
        let wide = encode_wide_nul(cur);
        // SAFETY: `wide` is NUL-terminated UTF-16.
        let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
        if attrs != INVALID_FILE_ATTRIBUTES {
            if let Some(mut resolved) = win32_get_final_path_by_handle(cur) {
                for seg in tail.into_iter().rev() {
                    resolved.push(seg);
                }
                return FinalPathResolution::Resolved(resolved);
            }
            if (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
                return FinalPathResolution::UnresolvableReparsePoint;
            }
            return FinalPathResolution::NotOnDisk;
        }
        let (Some(parent), Some(name)) = (cur.parent(), cur.file_name()) else {
            return FinalPathResolution::NotOnDisk;
        };
        tail.push(name.to_os_string());
        cur = parent;
    }
}
