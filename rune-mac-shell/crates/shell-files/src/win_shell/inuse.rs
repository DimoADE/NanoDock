//! Windows Restart Manager integration (`OP-P1-04`) for identifying processes holding open locks
//! on files that fail copy/move/delete with sharing or lock violations.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_APP_TYPE, RM_PROCESS_INFO, RmConsole, RmCritical, RmEndSession,
    RmExplorer, RmGetList, RmMainWindow, RmOtherWindow, RmRegisterResources, RmService,
    RmStartSession, RmUnknownApp,
};
use windows::core::{PCWSTR, PWSTR};

use crate::model::LockingProcessInfo;

use super::actions::to_wide_nul;

const MAX_LOCKING_PROCESSES: usize = 64;
const INITIAL_PROCESS_CAPACITY: usize = 16;
const MAX_RM_GET_LIST_RETRIES: usize = 4;

/// Win32 `ERROR_ACCESS_DENIED`.
const WIN32_ERROR_ACCESS_DENIED: i32 = 5;
/// Win32 `ERROR_SHARING_VIOLATION`.
const WIN32_ERROR_SHARING_VIOLATION: i32 = 32;
/// Win32 `ERROR_LOCK_VIOLATION`.
const WIN32_ERROR_LOCK_VIOLATION: i32 = 33;

/// RAII guard for a Windows Restart Manager session, ensuring `RmEndSession` is always called.
struct RmSessionGuard {
    handle: u32,
}

impl RmSessionGuard {
    fn start() -> io::Result<Self> {
        let mut handle = 0u32;
        let mut session_key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];
        // SAFETY: `handle` and NUL-terminated buffer `session_key` have exact sizes required by
        // `RmStartSession`.
        let err = unsafe { RmStartSession(&mut handle, Some(0), PWSTR(session_key.as_mut_ptr())) };
        if err != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(err.0 as i32));
        }
        Ok(Self { handle })
    }

    fn register_file(&self, wide_path: &[u16]) -> io::Result<()> {
        let files = [PCWSTR(wide_path.as_ptr())];
        // SAFETY: `self.handle` is a valid RM session and `wide_path` is NUL-terminated UTF-16.
        let err = unsafe { RmRegisterResources(self.handle, Some(&files), None, None) };
        if err != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(err.0 as i32));
        }
        Ok(())
    }

    fn query_processes(&self) -> io::Result<Vec<LockingProcessInfo>> {
        let mut capacity = INITIAL_PROCESS_CAPACITY;
        for _ in 0..MAX_RM_GET_LIST_RETRIES {
            let mut needed = 0u32;
            let mut count = capacity as u32;
            let mut reboot_reasons = 0u32;
            let mut buffer = vec![RM_PROCESS_INFO::default(); capacity];

            // SAFETY: `buffer` has length `count` and valid writable `RM_PROCESS_INFO` elements.
            let err = unsafe {
                RmGetList(
                    self.handle,
                    &mut needed,
                    &mut count,
                    Some(buffer.as_mut_ptr()),
                    &mut reboot_reasons,
                )
            };

            if err == ERROR_SUCCESS {
                let returned = (count as usize).min(buffer.len());
                return Ok(extract_process_list(&buffer[..returned]));
            }
            if err == ERROR_MORE_DATA {
                let target = (needed as usize).clamp(capacity + 1, MAX_LOCKING_PROCESSES);
                if target <= capacity {
                    let returned = (count as usize).min(buffer.len());
                    return Ok(extract_process_list(&buffer[..returned]));
                }
                capacity = target;
                continue;
            }
            return Err(io::Error::from_raw_os_error(err.0 as i32));
        }
        Ok(Vec::new())
    }
}

impl Drop for RmSessionGuard {
    fn drop(&mut self) {
        // SAFETY: `self.handle` was created by `RmStartSession` and is closed exactly once.
        unsafe {
            let _ = RmEndSession(self.handle);
        }
    }
}

/// Queries Windows Restart Manager for processes currently holding an open handle on `path`.
///
/// Returns an empty vector if `path` is unlocked, does not exist, or Restart Manager returns an
/// OS error. Buffer sizing automatically grows up to 64 processes on `ERROR_MORE_DATA`.
#[must_use]
pub fn query_locking_processes(path: &Path) -> Vec<LockingProcessInfo> {
    if path.as_os_str().is_empty() {
        return Vec::new();
    }
    let wide = to_wide_nul(path);
    let Ok(session) = RmSessionGuard::start() else {
        return Vec::new();
    };
    if session.register_file(&wide).is_err() {
        return Vec::new();
    }
    session.query_processes().unwrap_or_default()
}

/// Returns `true` when `err` represents a Windows sharing violation (`32`) or lock violation (`33`).
#[must_use]
pub fn is_sharing_or_lock_violation(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(WIN32_ERROR_SHARING_VIOLATION | WIN32_ERROR_LOCK_VIOLATION)
    )
}

/// Returns `true` when `err` represents `PermissionDenied` or Windows `ERROR_ACCESS_DENIED` (`5`).
#[must_use]
pub fn is_access_denied(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied
        || err.raw_os_error() == Some(WIN32_ERROR_ACCESS_DENIED)
}

fn extract_process_list(entries: &[RM_PROCESS_INFO]) -> Vec<LockingProcessInfo> {
    let mut seen_pids = HashSet::with_capacity(entries.len());
    let mut result = Vec::with_capacity(entries.len());
    for info in entries {
        let pid = info.Process.dwProcessId;
        if pid == 0 || !seen_pids.insert(pid) {
            continue;
        }
        let app_name = utf16_nul_to_string(&info.strAppName);
        let name = if !app_name.is_empty() {
            app_name
        } else {
            let service = utf16_nul_to_string(&info.strServiceShortName);
            if !service.is_empty() {
                service
            } else {
                format!("PID {pid}")
            }
        };
        result.push(LockingProcessInfo {
            pid,
            name,
            app_type: format_rm_app_type(info.ApplicationType).to_owned(),
        });
    }
    result
}

fn utf16_nul_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&ch| ch == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end])
        .to_string_lossy()
        .trim()
        .to_owned()
}

fn format_rm_app_type(app_type: RM_APP_TYPE) -> &'static str {
    if app_type == RmMainWindow {
        "Application"
    } else if app_type == RmOtherWindow {
        "Window"
    } else if app_type == RmService {
        "Service"
    } else if app_type == RmExplorer {
        "Explorer"
    } else if app_type == RmConsole {
        "Console"
    } else if app_type == RmCritical {
        "Critical"
    } else if app_type == RmUnknownApp {
        "Unknown"
    } else {
        "Other"
    }
}
