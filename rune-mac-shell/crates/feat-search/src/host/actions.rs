//! Host file actions, Quick Look text loading, and privileged `NanoSearchService` lifecycle helpers.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use shell_search::service::SearchEngine;
use shell_win32::{
    allow_set_foreground_window_any, copy_text_to_clipboard, open_path_safely, reveal_in_explorer,
};

use super::bridge::{SearchHostBridge, submit_mta};

const QUICKLOOK_MAX_BYTES: usize = 16 * 1024;

/// Opens the selected file or folder via NanoFiles or Win32 shell association and records frecency.
pub fn open_result_path(
    bridge: &Arc<dyn SearchHostBridge>,
    engine: &Arc<SearchEngine>,
    path: PathBuf,
    is_dir: bool,
) {
    engine.record_open(&path);
    if is_dir
        && bridge.search_preferences().reveal_in_nanofiles
        && bridge.is_files_enabled()
        && bridge.open_in_files(path.clone())
    {
        return;
    }
    if bridge.is_headless() {
        return;
    }
    submit_mta(bridge, move || {
        allow_set_foreground_window_any();
        if let Err(err) = open_path_safely(&path) {
            shell_win32::log_warn(format!("[NanoSearch] open_path_safely failed: {err}"));
        }
    });
}

/// Resolves the directory to open and optional entry to select when revealing a search hit.
pub fn resolve_reveal_target(path: &Path, is_dir: bool) -> (PathBuf, Option<PathBuf>) {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        return (parent.to_path_buf(), Some(path.to_path_buf()));
    }
    if is_dir {
        (path.to_path_buf(), None)
    } else {
        (path.to_path_buf(), Some(path.to_path_buf()))
    }
}

/// Reveals the item in NanoFiles (when enabled & preferred) or falls back to Windows Explorer.
///
/// Uses the non-blocking `reveal_in_files` UI handoff rather than any synchronous external IPC
/// path to avoid UI-thread deadlocks when triggered from NanoSearch callbacks.
pub fn reveal_result_path(bridge: &Arc<dyn SearchHostBridge>, path: PathBuf, is_dir: bool) {
    let search_prefs = bridge.search_preferences();
    if search_prefs.reveal_in_nanofiles && bridge.is_files_enabled() {
        let (dir, select) = resolve_reveal_target(&path, is_dir);
        if bridge.reveal_in_files(dir, select) {
            return;
        }
    }
    if bridge.is_headless() {
        return;
    }
    submit_mta(bridge, move || {
        allow_set_foreground_window_any();
        if let Err(err) = reveal_in_explorer(&path) {
            shell_win32::log_warn(format!("[NanoSearch] reveal_in_explorer failed: {err}"));
        }
    });
}

/// Copies the full filesystem path of a search hit to the Windows clipboard.
pub fn copy_result_path(full_path: &str) {
    if let Err(err) = copy_text_to_clipboard(full_path) {
        shell_win32::log_warn(format!("[NanoSearch] copy_text_to_clipboard failed: {err}"));
    }
}

/// Opens Windows Terminal (or PowerShell fallback) in the selected item's directory.
pub fn open_terminal_at(bridge: &Arc<dyn SearchHostBridge>, path: &Path, is_dir: bool) {
    if bridge.is_headless() {
        return;
    }
    let dir = if is_dir {
        path.to_path_buf()
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    };
    submit_mta(bridge, move || {
        allow_set_foreground_window_any();
        let wt = std::process::Command::new("wt.exe")
            .arg("-d")
            .arg(&dir)
            .spawn();
        if wt.is_err() {
            let _ = std::process::Command::new("powershell.exe")
                .current_dir(&dir)
                .spawn();
        }
    });
}

/// Moves a file or directory to the Windows Recycle Bin on a dedicated STA thread (Gate 19 safe).
pub fn trash_result_path(path: PathBuf, on_done: impl FnOnce(bool) + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("nanosearch-trash-sta".into())
        .spawn(move || {
            let ok = match shell_files::StaShellWorker::spawn() {
                Ok(worker) => worker.delete_to_trash(vec![path]).is_ok(),
                Err(_) => false,
            };
            on_done(ok);
        });
}

/// Loads up to 16 KiB of UTF-8 text preview for Quick Look / right inspector without blocking UI.
///
/// Skips UNC / network paths and online-only cloud placeholders (`FILE_ATTRIBUTE_OFFLINE` /
/// `RECALL_ON_OPEN` / `RECALL_ON_DATA_ACCESS`) before opening the file so Quick Look never blocks
/// on dead SMB shares or hydrates OneDrive placeholders (`FS-P0-04`).
pub fn load_quicklook_text(path: &Path, is_dir: bool) -> Option<String> {
    if is_dir || shell_files::fs_listing::is_network_path(path) {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let is_text = matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "rs"
            | "toml"
            | "json"
            | "yaml"
            | "yml"
            | "xml"
            | "html"
            | "css"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "py"
            | "go"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "java"
            | "ps1"
            | "sh"
            | "bat"
            | "cmd"
            | "ini"
            | "cfg"
            | "log"
            | "csv"
            | "sql"
            | "iss"
    );
    if !is_text {
        return None;
    }
    if shell_files::win_shell::cloud::is_online_only_path(path) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut buf = vec![0u8; QUICKLOOK_MAX_BYTES];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Resolves `nanosearch-svc.exe` adjacent to the running `shell-app.exe` / `NanoDock.exe`.
pub fn resolve_service_exe_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let direct = dir.join("nanosearch-svc.exe");
    if direct.is_file() {
        return Some(direct);
    }
    None
}

/// Triggers elevated installation & startup of `NanoSearchService` (on-demand UAC prompt).
pub fn install_or_start_service_elevated() -> Result<(), String> {
    let exe = resolve_service_exe_path()
        .ok_or_else(|| "nanosearch-svc.exe not found next to NanoDock.exe".to_owned())?;
    shell_search::ipc::install_service_elevated(&exe).map_err(|e| e.to_string())
}

/// Triggers elevated uninstallation of `NanoSearchService` (on-demand UAC prompt).
pub fn uninstall_service_elevated() -> Result<(), String> {
    shell_search::ipc::uninstall_service_elevated().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_reveal_target_opens_parent_and_selects_files_archives_and_subdirs() {
        assert_eq!(
            resolve_reveal_target(Path::new(r"C:\Users\demo\report.md"), false),
            (
                PathBuf::from(r"C:\Users\demo"),
                Some(PathBuf::from(r"C:\Users\demo\report.md")),
            )
        );
        assert_eq!(
            resolve_reveal_target(Path::new(r"C:\Users\demo\bundle.zip"), false),
            (
                PathBuf::from(r"C:\Users\demo"),
                Some(PathBuf::from(r"C:\Users\demo\bundle.zip")),
            )
        );
        assert_eq!(
            resolve_reveal_target(Path::new(r"C:\Users\demo\Projects"), true),
            (
                PathBuf::from(r"C:\Users\demo"),
                Some(PathBuf::from(r"C:\Users\demo\Projects")),
            )
        );
        assert_eq!(
            resolve_reveal_target(Path::new(r"C:\"), true),
            (PathBuf::from(r"C:\"), None)
        );
    }

    #[test]
    fn load_quicklook_text_skips_unc_paths_without_io() {
        assert!(load_quicklook_text(Path::new(r"\\dead-smb-host\share\notes.txt"), false).is_none());
        assert!(
            load_quicklook_text(Path::new(r"\\?\UNC\dead-smb-host\share\notes.md"), false)
                .is_none()
        );
    }
}
