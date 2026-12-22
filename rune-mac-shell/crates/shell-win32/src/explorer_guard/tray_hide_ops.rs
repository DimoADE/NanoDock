//! Verified native-taskbar hiding operations and structured diagnostic logging.
//!
//! Separated from `tray_guard.rs` to keep the WinEvent guard module under the 1,000-line budget
//! while capturing real Win32 return codes, owning PID, cloak status, and post-call visibility so
//! failed hides are never misreported as successful.

use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{ERROR_SUCCESS, GetLastError, HWND, SetLastError};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindowVisible, SW_HIDE, SWP_ASYNCWINDOWPOS, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow,
    ShowWindowAsync,
};

use super::tray_cloak::cloak_tray_window;
use super::tray_discovery::is_own_process_hwnd;

static LAST_REHIDE_OK_WARN_SECS: AtomicU64 = AtomicU64::new(0);
static LAST_REHIDE_FAIL_WARN_SECS: AtomicU64 = AtomicU64::new(0);

/// Structured outcome of attempting to cloak and hide a native Windows taskbar HWND.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::explorer_guard) struct TrayHideOutcome {
    pub(in crate::explorer_guard) hwnd: isize,
    pub(in crate::explorer_guard) pid: u32,
    pub(in crate::explorer_guard) cloaked: bool,
    pub(in crate::explorer_guard) show_async_ok: bool,
    pub(in crate::explorer_guard) set_pos_ok: bool,
    pub(in crate::explorer_guard) sync_hide_attempted: bool,
    pub(in crate::explorer_guard) sync_hide_ok: bool,
    pub(in crate::explorer_guard) still_visible: bool,
    pub(in crate::explorer_guard) last_error: u32,
}

impl TrayHideOutcome {
    /// Returns `true` when the hide was incomplete (the HWND is still visible or could not be
    /// cloaked) and the tray guard should schedule a follow-up verification retry.
    #[inline]
    pub(in crate::explorer_guard) const fn needs_followup(&self) -> bool {
        self.still_visible || !self.cloaked
    }

    /// Formats a truthful diagnostic message distinguishing verified re-hides from failed hides.
    pub(in crate::explorer_guard) fn format_diagnostic(&self, reason: &str) -> String {
        if self.still_visible {
            format!(
                "explorer_guard failed to hide native taskbar hwnd=0x{:x} pid={} via {reason} \
                 still_visible=true cloaked={} show_async_ok={} set_pos_ok={} \
                 sync_hide_attempted={} sync_hide_ok={} last_error=0x{:08x}",
                self.hwnd,
                self.pid,
                self.cloaked,
                self.show_async_ok,
                self.set_pos_ok,
                self.sync_hide_attempted,
                self.sync_hide_ok,
                self.last_error
            )
        } else {
            format!(
                "explorer_guard re-hid resurfaced native taskbar hwnd=0x{:x} pid={} via {reason} \
                 still_visible=false cloaked={}",
                self.hwnd, self.pid, self.cloaked
            )
        }
    }
}

/// Cloaks and hides an Explorer taskbar (`Shell_TrayWnd` or any `Shell_SecondaryTrayWnd`) while
/// preserving its shell Z-order band (`SWP_NOZORDER`) and original `GWL_EXSTYLE` for 100% lossless
/// restoration, returning verified outcome diagnostics.
pub(in crate::explorer_guard) fn hide_tray_window_async(hwnd: HWND) -> TrayHideOutcome {
    let raw = hwnd.0 as isize;
    if hwnd.0.is_null() {
        return TrayHideOutcome {
            hwnd: 0,
            pid: 0,
            cloaked: false,
            show_async_ok: false,
            set_pos_ok: false,
            sync_hide_attempted: false,
            sync_hide_ok: false,
            still_visible: false,
            last_error: 0,
        };
    }

    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }

    // Pre-emptively apply dual-layer cloak (`WS_EX_LAYERED | WS_EX_TRANSPARENT` + `LWA_ALPHA=0`,
    // plus `DWMWA_CLOAK = 1`) so Explorer's synchronous `SW_SHOW` composites 0 visible pixels.
    let mut cloaked = cloak_tray_window(hwnd);
    let mut last_error: u32 = 0;

    let show_async_ok = unsafe {
        SetLastError(ERROR_SUCCESS);
        let ok = ShowWindowAsync(hwnd, SW_HIDE).as_bool();
        if !ok {
            last_error = GetLastError().0;
        }
        ok
    };

    let set_pos_ok = unsafe {
        SetLastError(ERROR_SUCCESS);
        match SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_HIDEWINDOW
                | SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_ASYNCWINDOWPOS,
        ) {
            Ok(()) => true,
            Err(err) => {
                if last_error == 0 {
                    let gle = GetLastError().0;
                    last_error = if gle != 0 { gle } else { err.code().0 as u32 };
                }
                false
            }
        }
    };

    let mut still_visible = unsafe { IsWindowVisible(hwnd).as_bool() };
    let mut sync_hide_attempted = false;
    let mut sync_hide_ok = false;

    // Never synchronously call `ShowWindow` on an own-process test window (can deadlock if the
    // owning thread hasn't pumped messages yet).
    if !is_own_process_hwnd(hwnd) && still_visible {
        sync_hide_attempted = true;
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let _ = ShowWindow(hwnd, SW_HIDE);
            let gle = GetLastError().0;
            still_visible = IsWindowVisible(hwnd).as_bool();
            sync_hide_ok = !still_visible;
            if still_visible && last_error == 0 {
                last_error = gle;
            }
        }
        cloaked = cloak_tray_window(hwnd) || cloaked;
    }

    TrayHideOutcome {
        hwnd: raw,
        pid,
        cloaked,
        show_async_ok,
        set_pos_ok,
        sync_hide_attempted,
        sync_hide_ok,
        still_visible,
        last_error,
    }
}

/// Logs the outcome of a taskbar re-hide attempt with separate throttling for verified hides
/// (10 s) vs. failed hides where the taskbar remained visible (5 s), so a failure warning is never
/// suppressed by an earlier successful re-hide log.
pub(in crate::explorer_guard) fn log_rehide_outcome_throttled(
    reason: &str,
    outcome: TrayHideOutcome,
) {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (slot, min_interval) = if outcome.still_visible {
        (&LAST_REHIDE_FAIL_WARN_SECS, 5u64)
    } else {
        (&LAST_REHIDE_OK_WARN_SECS, 10u64)
    };
    let prev = slot.load(Ordering::Acquire);
    if (prev == 0 || now_secs.saturating_sub(prev) >= min_interval)
        && slot
            .compare_exchange(prev, now_secs, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        crate::logger::log_warn(outcome.format_diagnostic(reason));
    }
}
