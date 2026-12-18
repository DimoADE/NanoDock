//! Restart Manager file/directory lock detection for safe uninstallation.
//!
//! Wraps `RmStartSession` / `RmRegisterResources` / `RmGetList` / `RmEndSession`
//! and filters out protected Windows system processes via `shell_win32::is_protected_system_process`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
    RmStartSession,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

const MAX_REGISTERED_FILES: usize = 256;
const MAX_SCAN_DEPTH: usize = 4;

/// A non-system process currently holding open file handles under a target path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockingProcess {
    pub pid: u32,
    pub app_name: String,
    pub service_short_name: String,
}

struct RmSessionGuard {
    handle: u32,
}

impl RmSessionGuard {
    fn start() -> Option<Self> {
        let mut handle: u32 = 0;
        let mut session_key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];
        let status =
            unsafe { RmStartSession(&mut handle, Some(0), PWSTR(session_key.as_mut_ptr())) };
        if status == ERROR_SUCCESS {
            Some(Self { handle })
        } else {
            None
        }
    }
}

impl Drop for RmSessionGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = RmEndSession(self.handle);
        }
    }
}

/// Detects non-system processes locking any of the provided files or directories.
///
/// Directories are expanded to their contained files (up to a bounded sample limit) because
/// Restart Manager tracks handles on files rather than directory paths. Returns an empty list
/// safely when `paths` is empty or no target files exist.
pub fn detect_locking_processes(paths: &[PathBuf]) -> Vec<LockingProcess> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut files = Vec::new();
    for path in paths {
        if files.len() >= MAX_REGISTERED_FILES {
            break;
        }
        collect_target_files(path, 0, &mut files);
    }
    if files.is_empty() {
        return Vec::new();
    }
    query_restart_manager(&files)
}

/// Detects non-system processes locking files inside `dir`.
///
/// Returns an empty list when `dir` does not exist, is empty, or has no locking processes.
pub fn detect_locking_processes_in_dir(dir: &Path) -> Vec<LockingProcess> {
    if !dir.exists() {
        return Vec::new();
    }
    detect_locking_processes(&[dir.to_path_buf()])
}

fn collect_target_files(path: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if out.len() >= MAX_REGISTERED_FILES || depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_file() {
        out.push(path.to_path_buf());
        return;
    }
    if !meta.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_REGISTERED_FILES {
            break;
        }
        collect_target_files(&entry.path(), depth + 1, out);
    }
}

fn query_restart_manager(files: &[PathBuf]) -> Vec<LockingProcess> {
    let Some(session) = RmSessionGuard::start() else {
        return Vec::new();
    };

    let wide_paths: Vec<HSTRING> = files
        .iter()
        .map(|p| HSTRING::from(p.as_os_str()))
        .collect();
    let ptrs: Vec<PCWSTR> = wide_paths
        .iter()
        .map(|s| PCWSTR::from_raw(s.as_ptr()))
        .collect();

    let reg_status = unsafe { RmRegisterResources(session.handle, Some(&ptrs), None, None) };
    if reg_status != ERROR_SUCCESS {
        return Vec::new();
    }

    let infos = fetch_rm_process_list(session.handle);
    filter_locking_processes(&infos)
}

fn fetch_rm_process_list(session_handle: u32) -> Vec<RM_PROCESS_INFO> {
    let mut needed: u32 = 0;
    let mut count: u32 = 0;
    let mut reboot_reasons: u32 = 0;

    let first = unsafe {
        RmGetList(
            session_handle,
            &mut needed,
            &mut count,
            None,
            &mut reboot_reasons,
        )
    };
    if first == ERROR_SUCCESS || first != ERROR_MORE_DATA || needed == 0 {
        return Vec::new();
    }

    for _ in 0..3 {
        let cap = (needed as usize).saturating_add(4);
        let mut buf = vec![RM_PROCESS_INFO::default(); cap];
        count = cap as u32;
        let status = unsafe {
            RmGetList(
                session_handle,
                &mut needed,
                &mut count,
                Some(buf.as_mut_ptr()),
                &mut reboot_reasons,
            )
        };
        if status == ERROR_SUCCESS {
            buf.truncate(count as usize);
            return buf;
        }
        if status != ERROR_MORE_DATA {
            return Vec::new();
        }
    }
    Vec::new()
}

pub(crate) fn is_filtered_locking_process(pid: u32, app_name: &str, service_name: &str) -> bool {
    if pid == 0 || pid == 4 || pid == std::process::id() {
        return true;
    }
    if !app_name.is_empty() && shell_win32::is_protected_system_process(Some(Path::new(app_name))) {
        return true;
    }
    if !app_name.is_empty() {
        let with_exe = if app_name.to_ascii_lowercase().ends_with(".exe") {
            app_name.to_owned()
        } else {
            format!("{app_name}.exe")
        };
        if shell_win32::is_protected_system_process(Some(Path::new(&with_exe))) {
            return true;
        }
    }
    let lower_app = app_name.trim().to_ascii_lowercase();
    if lower_app == "windows explorer" || lower_app == "file explorer" {
        return true;
    }
    if !service_name.is_empty()
        && shell_win32::is_protected_system_process(Some(Path::new(service_name)))
    {
        return true;
    }
    false
}

fn filter_locking_processes(infos: &[RM_PROCESS_INFO]) -> Vec<LockingProcess> {
    let mut seen_pids = HashSet::new();
    let mut out = Vec::new();
    for info in infos {
        let pid = info.Process.dwProcessId;
        if !seen_pids.insert(pid) {
            continue;
        }
        let app_name = shell_win32::utf16_slice_to_string(&info.strAppName)
            .trim()
            .to_owned();
        let service_short_name = shell_win32::utf16_slice_to_string(&info.strServiceShortName)
            .trim()
            .to_owned();
        if is_filtered_locking_process(pid, &app_name, &service_short_name) {
            continue;
        }
        let display_name = if app_name.is_empty() {
            if service_short_name.is_empty() {
                format!("PID {pid}")
            } else {
                service_short_name.clone()
            }
        } else {
            app_name
        };
        out.push(LockingProcess {
            pid,
            app_name: display_name,
            service_short_name,
        });
    }
    out
}
