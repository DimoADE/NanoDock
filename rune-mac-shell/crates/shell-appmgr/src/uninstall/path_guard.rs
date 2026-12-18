//! Strict Windows system path whitelist and shared runtime/framework protection rules.
//!
//! Guards every leftover scanner and quarantine path operation so critical Windows directories,
//! user root folders, driver/runtime stores, and NanoDock's own directory are never touched.

use std::path::Path;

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

/// Returns `true` when `path` is a protected Windows system, root, runtime, or NanoDock directory
/// that must NEVER be deleted or quarantined.
pub fn is_protected_system_path(path: &Path) -> bool {
    let norm = normalize_windows_path(path);
    if norm.is_empty() {
        return true;
    }
    let bytes = norm.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return true;
    }
    if norm.len() == 2 {
        return true;
    }

    let after_drive = &norm[2..];
    if after_drive.is_empty() || after_drive == r"\" {
        return true;
    }

    is_protected_system_root_or_subtree(after_drive)
        || is_protected_user_root(after_drive)
        || is_protected_nanodock_or_runtime(&norm, after_drive)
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
