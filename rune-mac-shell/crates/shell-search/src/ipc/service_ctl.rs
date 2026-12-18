//! Read-only Windows Service status probing and UAC-elevated install/uninstall triggers.
//!
//! Status detection works without administrator privileges via `SC_MANAGER_CONNECT` +
//! `SERVICE_QUERY_STATUS`. Elevation requests strictly go through `ShellExecuteW("runas")`
//! and never invoke `TerminateProcess` or `SendMessageW`.

use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SERVICE_DOES_NOT_EXIST, GetLastError};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATUS_PROCESS,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};

use super::protocol::SERVICE_NAME;

/// Current installation and runtime state of `NanoSearchService`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatus {
    /// Service is not registered in the Windows Service Control Manager.
    NotInstalled,
    /// Service is registered but not currently running.
    Stopped,
    /// Service is running (or starting up).
    Running,
    /// Access to the Service Control Manager or service entry was denied.
    AccessDenied,
}

/// RAII wrapper around a Win32 `SC_HANDLE`.
struct OwnedScHandle(SC_HANDLE);

impl OwnedScHandle {
    fn new(handle: SC_HANDLE) -> io::Result<Self> {
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    #[inline]
    fn raw(&self) -> SC_HANDLE {
        self.0
    }
}

impl Drop for OwnedScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle is owned exclusively by this wrapper.
            let _ = unsafe { CloseServiceHandle(self.0) };
        }
    }
}

/// Probes the status of [`SERVICE_NAME`] (`NanoSearchService`) without requiring elevation.
pub fn query_service_status() -> ServiceStatus {
    query_named_service_status(SERVICE_NAME)
}

/// Probes the status of an arbitrary Windows Service by name using read-only SCM access.
pub fn query_named_service_status(service_name: &str) -> ServiceStatus {
    // SAFETY: Read-only connect to local SCM database.
    let scm_raw = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) };
    let scm = match scm_raw {
        Ok(h) => match OwnedScHandle::new(h) {
            Ok(owned) => owned,
            Err(_) => return ServiceStatus::AccessDenied,
        },
        Err(_) => {
            let err = unsafe { GetLastError() };
            return if err == ERROR_ACCESS_DENIED {
                ServiceStatus::AccessDenied
            } else {
                ServiceStatus::NotInstalled
            };
        }
    };

    let wide_name = encode_str_wide(service_name);
    // SAFETY: `scm` is valid and `wide_name` is NUL-terminated UTF-16.
    let svc_raw =
        unsafe { OpenServiceW(scm.raw(), PCWSTR(wide_name.as_ptr()), SERVICE_QUERY_STATUS) };
    let svc = match svc_raw {
        Ok(h) => match OwnedScHandle::new(h) {
            Ok(owned) => owned,
            Err(_) => return ServiceStatus::NotInstalled,
        },
        Err(_) => {
            let err = unsafe { GetLastError() };
            return if err == ERROR_SERVICE_DOES_NOT_EXIST {
                ServiceStatus::NotInstalled
            } else if err == ERROR_ACCESS_DENIED {
                ServiceStatus::AccessDenied
            } else {
                ServiceStatus::NotInstalled
            };
        }
    };

    query_open_service_state(svc.raw())
}

fn query_open_service_state(svc: SC_HANDLE) -> ServiceStatus {
    let mut buf = [0u8; size_of::<SERVICE_STATUS_PROCESS>()];
    let mut bytes_needed = 0u32;
    // SAFETY: `buf` is sized exactly to `SERVICE_STATUS_PROCESS` and properly aligned on read_unaligned.
    let res = unsafe {
        QueryServiceStatusEx(
            svc,
            SC_STATUS_PROCESS_INFO,
            Some(&mut buf),
            &mut bytes_needed,
        )
    };
    if res.is_err() {
        let err = unsafe { GetLastError() };
        return if err == ERROR_ACCESS_DENIED {
            ServiceStatus::AccessDenied
        } else {
            ServiceStatus::Stopped
        };
    }

    // SAFETY: `QueryServiceStatusEx` populated `SERVICE_STATUS_PROCESS` bytes into `buf`.
    let info = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<SERVICE_STATUS_PROCESS>()) };
    if info.dwCurrentState == SERVICE_RUNNING || info.dwCurrentState == SERVICE_START_PENDING {
        ServiceStatus::Running
    } else {
        ServiceStatus::Stopped
    }
}

/// Launches `nanosearch-svc.exe --install` via UAC (`ShellExecuteW` with `"runas"`).
pub fn install_service_elevated(exe_path: &Path) -> io::Result<()> {
    if !exe_path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("service executable not found: {}", exe_path.display()),
        ));
    }
    shell_execute_runas(exe_path, "--install")
}

/// Triggers UAC-elevated uninstallation of [`SERVICE_NAME`].
///
/// Prefers invoking a sibling `nanosearch-svc.exe --uninstall` if present next to the current
/// executable; otherwise falls back to `cmd.exe /C "sc.exe stop ... & sc.exe delete ..."`.
pub fn uninstall_service_elevated() -> io::Result<()> {
    if let Some(svc_exe) = sibling_service_exe() {
        return shell_execute_runas(&svc_exe, "--uninstall");
    }
    let fallback_args = format!("/C sc.exe stop {SERVICE_NAME} & sc.exe delete {SERVICE_NAME}");
    shell_execute_runas(Path::new("cmd.exe"), &fallback_args)
}

/// Resolves `nanosearch-svc.exe` located alongside the currently running executable, if present.
pub(crate) fn sibling_service_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join("nanosearch-svc.exe");
    candidate.is_file().then_some(candidate)
}

fn shell_execute_runas(target: &Path, args: &str) -> io::Result<()> {
    let wide_file = encode_os_wide(target.as_os_str());
    let wide_args = encode_str_wide(args);
    // SAFETY: All pointers are valid NUL-terminated UTF-16 slices for the duration of the call.
    let hinst = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(wide_file.as_ptr()),
            PCWSTR(wide_args.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    let code = hinst.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(map_shell_execute_error(code))
    }
}

pub(crate) fn map_shell_execute_error(code: isize) -> io::Error {
    match code {
        2 => io::Error::new(io::ErrorKind::NotFound, "ShellExecuteW: file not found"),
        3 => io::Error::new(io::ErrorKind::NotFound, "ShellExecuteW: path not found"),
        5 => io::Error::new(
            io::ErrorKind::PermissionDenied,
            "ShellExecuteW: access denied or UAC cancelled",
        ),
        _ => {
            let os_err = io::Error::last_os_error();
            io::Error::other(format!("ShellExecuteW failed (code {code}): {os_err}"))
        }
    }
}

fn encode_str_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn encode_os_wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}
