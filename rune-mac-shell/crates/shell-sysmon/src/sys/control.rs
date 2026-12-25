//! Safe process control operations.
//!
//! Force termination is strictly delegated to `shell_win32::terminate_pid_verified` and
//! `shell_win32::terminate_process_tree_safely` so Gate 13 (`TerminateProcess` confinement) holds.

use std::ffi::c_void;
use std::fmt;
use std::mem::size_of;

use shell_win32::{
    OwnedHandle, ShellWin32Error, is_protected_system_process, nt_resume_process,
    nt_suspend_process, terminate_pid_verified, terminate_process_tree_safely,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcessId,
    HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_SUSPEND_RESUME, ProcessPowerThrottling, REALTIME_PRIORITY_CLASS,
    SetPriorityClass, SetProcessAffinityMask, SetProcessInformation,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

use crate::model::ProcessPriority;
use crate::sys::process_query::query_process_static_meta;

/// Structured error returned by process control actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlError {
    InvalidPid,
    ProtectedProcess(String),
    PidReused,
    AccessDenied(String),
    Win32(String),
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPid => write!(f, "invalid PID"),
            Self::ProtectedProcess(msg) => write!(f, "protected process: {msg}"),
            Self::PidReused => write!(f, "PID reused: creation time mismatch"),
            Self::AccessDenied(msg) => write!(f, "access denied: {msg}"),
            Self::Win32(msg) => write!(f, "win32 error: {msg}"),
        }
    }
}

impl std::error::Error for ControlError {}

/// Result alias for safe process control operations.
pub type ControlResult<T> = std::result::Result<T, ControlError>;

fn ensure_controllable_pid(pid: u32) -> ControlResult<()> {
    if pid <= 4 {
        return Err(ControlError::ProtectedProcess(format!("system pid {pid}")));
    }
    let self_pid = unsafe { GetCurrentProcessId() };
    if pid == self_pid {
        return Err(ControlError::ProtectedProcess(
            "cannot modify current NanoDock process".into(),
        ));
    }
    let meta = query_process_static_meta(pid, "", false);
    if meta.is_protected
        || meta
            .exe_path
            .as_deref()
            .is_some_and(|p| is_protected_system_process(Some(std::path::Path::new(p))))
    {
        return Err(ControlError::ProtectedProcess(
            meta.exe_path.unwrap_or_else(|| format!("pid {pid}")),
        ));
    }
    Ok(())
}

fn map_win32_error(err: ShellWin32Error) -> ControlError {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("pid reused") || lower.contains("creation time mismatch") {
        ControlError::PidReused
    } else if lower.contains("protected") || lower.contains("current shell") {
        ControlError::ProtectedProcess(text)
    } else if lower.contains("access is denied") || lower.contains("0x80070005") {
        ControlError::AccessDenied(text)
    } else {
        ControlError::Win32(text)
    }
}

struct CloseWindowCtx {
    target_pid: u32,
    posted: usize,
}

unsafe extern "system" fn enum_close_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut CloseWindowCtx) };
    let mut win_pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
    }
    if win_pid == ctx.target_pid
        && unsafe { IsWindowVisible(hwnd) }.as_bool()
        && unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
    {
        ctx.posted += 1;
    }
    BOOL(1)
}

/// Politely requests all visible top-level windows belonging to `pid` to close via `PostMessageW(WM_CLOSE)`.
pub fn close_process_windows(pid: u32) -> ControlResult<usize> {
    ensure_controllable_pid(pid)?;
    let mut ctx = CloseWindowCtx {
        target_pid: pid,
        posted: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_close_proc), LPARAM((&mut ctx as *mut CloseWindowCtx) as isize));
    }
    Ok(ctx.posted)
}

/// Safely force-terminates `pid` via `shell_win32::terminate_pid_verified` with PID-reuse verification.
pub fn terminate_process_safe(
    pid: u32,
    expected_creation_time_100ns: Option<u64>,
) -> ControlResult<()> {
    terminate_pid_verified(pid, expected_creation_time_100ns).map_err(map_win32_error)
}

/// Safely force-terminates `root_pid` and its `descendants` via `shell_win32::terminate_process_tree_safely`.
pub fn terminate_tree_safe(root_pid: u32, descendants: &[u32]) -> ControlResult<Vec<u32>> {
    terminate_process_tree_safely(root_pid, descendants).map_err(map_win32_error)
}

/// Updates the Win32 scheduling priority class for `pid`.
pub fn set_process_priority(pid: u32, priority: ProcessPriority) -> ControlResult<()> {
    ensure_controllable_pid(pid)?;
    let flag: PROCESS_CREATION_FLAGS = match priority {
        ProcessPriority::Idle => IDLE_PRIORITY_CLASS,
        ProcessPriority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        ProcessPriority::Normal => NORMAL_PRIORITY_CLASS,
        ProcessPriority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        ProcessPriority::High => HIGH_PRIORITY_CLASS,
        ProcessPriority::Realtime => REALTIME_PRIORITY_CLASS,
        ProcessPriority::Unknown => return Err(ControlError::Win32("unknown priority class".into())),
    };
    let handle = OwnedHandle::open_process(PROCESS_SET_INFORMATION, false, pid)
        .map_err(map_win32_error)?;
    unsafe { SetPriorityClass(handle.0, flag) }
        .map_err(|e| ControlError::Win32(format!("SetPriorityClass: {e}")))
}

/// Enables or disables Windows EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`) on `pid`.
pub fn set_process_eco_qos(pid: u32, enabled: bool) -> ControlResult<()> {
    ensure_controllable_pid(pid)?;
    let handle = OwnedHandle::open_process(PROCESS_SET_INFORMATION, false, pid)
        .map_err(map_win32_error)?;
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if enabled {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    unsafe {
        SetProcessInformation(
            handle.0,
            ProcessPowerThrottling,
            (&mut state as *mut PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .map_err(|e| ControlError::Win32(format!("SetProcessInformation(EcoQoS): {e}")))
}

/// Applies a CPU logical-core affinity bitmask to `pid`.
pub fn set_process_affinity(pid: u32, mask: u64) -> ControlResult<()> {
    if mask == 0 {
        return Err(ControlError::Win32("affinity mask cannot be zero".into()));
    }
    ensure_controllable_pid(pid)?;
    let handle = OwnedHandle::open_process(PROCESS_SET_INFORMATION, false, pid)
        .map_err(map_win32_error)?;
    unsafe { SetProcessAffinityMask(handle.0, mask as usize) }
        .map_err(|e| ControlError::Win32(format!("SetProcessAffinityMask: {e}")))
}

/// Suspends all threads of `pid` via `shell_win32::nt_suspend_process`.
pub fn suspend_process(pid: u32) -> ControlResult<()> {
    ensure_controllable_pid(pid)?;
    let handle = OwnedHandle::open_process(PROCESS_SUSPEND_RESUME, false, pid)
        .map_err(map_win32_error)?;
    let status = nt_suspend_process(handle.0);
    if status >= 0 {
        Ok(())
    } else {
        Err(ControlError::Win32(format!(
            "NtSuspendProcess failed: NTSTATUS {status:#010x}"
        )))
    }
}

/// Resumes all threads of `pid` via `shell_win32::nt_resume_process`.
pub fn resume_process(pid: u32) -> ControlResult<()> {
    ensure_controllable_pid(pid)?;
    let handle = OwnedHandle::open_process(PROCESS_SUSPEND_RESUME, false, pid)
        .map_err(map_win32_error)?;
    let status = nt_resume_process(handle.0);
    if status >= 0 {
        Ok(())
    } else {
        Err(ControlError::Win32(format!(
            "NtResumeProcess failed: NTSTATUS {status:#010x}"
        )))
    }
}

/// Empties the working set of an explicitly selected external process via `K32EmptyWorkingSet`.
pub fn empty_target_working_set(pid: u32) -> ControlResult<()> {
    ensure_controllable_pid(pid)?;
    let handle = OwnedHandle::open_process(
        PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
        false,
        pid,
    )
    .map_err(map_win32_error)?;
    let ok = unsafe { K32EmptyWorkingSet(handle.0) };
    if ok.as_bool() {
        Ok(())
    } else {
        Err(ControlError::Win32("K32EmptyWorkingSet failed".into()))
    }
}

#[cfg(test)]
#[path = "tests/control.rs"]
mod tests;
