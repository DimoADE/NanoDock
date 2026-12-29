//! Windows Taskbar progress indicator (`ITaskbarList3`) for background file transfers (`OP-P0-03`).

use std::ffi::c_void;
use std::io;

use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Shell::{
    ITaskbarList3, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED,
    TaskbarList,
};

/// Visual progress state displayed on a Windows taskbar button via `ITaskbarList3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarProgressState {
    /// Clears any taskbar progress bar indicator.
    None,
    /// Displays an indeterminate marquee animation.
    Indeterminate,
    /// Displays a green determinate progress bar (`completed / total`).
    Normal { completed: u64, total: u64 },
    /// Displays a yellow paused progress bar (`completed / total`).
    Paused { completed: u64, total: u64 },
    /// Displays a red error progress bar (`completed / total`).
    Error { completed: u64, total: u64 },
}

struct ComScopeGuard {
    should_uninit: bool,
}

impl ComScopeGuard {
    fn ensure_sta() -> io::Result<Self> {
        // SAFETY: Initializes STA COM on the current thread if not already initialized.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            // Thread already initialized COM (e.g., MTA or STA); do not call `CoUninitialize`.
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(io::Error::other(format!(
                "CoInitializeEx failed for TaskbarList3: HRESULT(0x{:08X})",
                hr.0 as u32
            )))
        }
    }
}

impl Drop for ComScopeGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Matches the successful `CoInitializeEx` on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Applies `state` to the Windows taskbar button owning `hwnd`.
///
/// Returns `Ok(())` as a safe no-op when `hwnd == 0` (headless runs, `--snap`, and unit tests).
pub fn apply_taskbar_progress(hwnd: isize, state: TaskbarProgressState) -> io::Result<()> {
    if hwnd == 0 {
        return Ok(());
    }
    let _com = ComScopeGuard::ensure_sta()?;
    let target_hwnd = HWND(hwnd as *mut c_void);

    // SAFETY: COM is initialized on the calling thread; `TaskbarList` is an in-proc shell object.
    let taskbar: ITaskbarList3 =
        unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }.map_err(|e| {
            io::Error::other(format!("CoCreateInstance(ITaskbarList3) failed: {e}"))
        })?;

    // SAFETY: `HrInit` must be called before invoking `ITaskbarList3` methods.
    unsafe { taskbar.HrInit() }
        .map_err(|e| io::Error::other(format!("ITaskbarList3::HrInit failed: {e}")))?;

    match state {
        TaskbarProgressState::None => {
            // SAFETY: `target_hwnd` was checked non-null by caller; `taskbar` is initialized.
            unsafe { taskbar.SetProgressState(target_hwnd, TBPF_NOPROGRESS) }
                .map_err(|e| io::Error::other(format!("SetProgressState(NOPROGRESS) failed: {e}")))
        }
        TaskbarProgressState::Indeterminate => {
            // SAFETY: `target_hwnd` is non-null and `taskbar` is initialized.
            unsafe { taskbar.SetProgressState(target_hwnd, TBPF_INDETERMINATE) }.map_err(|e| {
                io::Error::other(format!("SetProgressState(INDETERMINATE) failed: {e}"))
            })
        }
        TaskbarProgressState::Normal { completed, total } => {
            let (done, denom) = normalize_progress_ratio(completed, total);
            // SAFETY: `taskbar` is initialized on this COM thread.
            unsafe {
                taskbar.SetProgressState(target_hwnd, TBPF_NORMAL)?;
                taskbar.SetProgressValue(target_hwnd, done, denom)?;
            }
            Ok(())
        }
        TaskbarProgressState::Paused { completed, total } => {
            let (done, denom) = normalize_progress_ratio(completed, total);
            // SAFETY: `taskbar` is initialized on this COM thread.
            unsafe {
                taskbar.SetProgressValue(target_hwnd, done, denom)?;
                taskbar.SetProgressState(target_hwnd, TBPF_PAUSED)?;
            }
            Ok(())
        }
        TaskbarProgressState::Error { completed, total } => {
            let (done, denom) = normalize_progress_ratio(completed, total);
            // SAFETY: `taskbar` is initialized on this COM thread.
            unsafe {
                taskbar.SetProgressValue(target_hwnd, done, denom)?;
                taskbar.SetProgressState(target_hwnd, TBPF_ERROR)?;
            }
            Ok(())
        }
    }
}

fn normalize_progress_ratio(completed: u64, total: u64) -> (u64, u64) {
    if total == 0 {
        (0, 1)
    } else {
        (completed.min(total), total)
    }
}
