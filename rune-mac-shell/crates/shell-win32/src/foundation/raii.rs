//! Shared Win32 RAII guards consolidated for workspace-wide reuse.

use std::sync::{Mutex, MutexGuard, TryLockError};

use windows::Win32::Foundation::HWND;
use windows::Win32::Networking::WinHttp::WinHttpCloseHandle;
use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
use windows::Win32::System::Services::{CloseServiceHandle, SC_HANDLE};
use windows::Win32::UI::Shell::{DragFinish, HDROP};

pub use crate::raii::{OwnedHandle, OwnedLibrary};

/// Process-wide lock serializing Win32 `OpenClipboard` / `CloseClipboard` across threads.
///
/// Win32 `OpenClipboard(NULL)` associates ownership with the current process rather than the
/// calling thread. Concurrent `OpenClipboard`/`CloseClipboard` calls across threads inside the
/// same process can close the clipboard while another thread is reading a `GetClipboardData`
/// `HGLOBAL` handle, causing `STATUS_HEAP_CORRUPTION` (`0xc0000374`).
static PROCESS_CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());

/// RAII guard around a Win32 Service Control Manager / Service handle (`SC_HANDLE`).
pub struct OwnedScHandle(pub SC_HANDLE);

impl OwnedScHandle {
    /// Wraps a raw `SC_HANDLE`, returning `None` if it is invalid/null.
    pub fn from_raw(handle: SC_HANDLE) -> Option<Self> {
        if handle.is_invalid() || handle.0.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    #[inline]
    pub fn raw(&self) -> SC_HANDLE {
        self.0
    }
}

impl Drop for OwnedScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: `self.0` is an owned service handle acquired from SCM APIs.
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
            self.0 = SC_HANDLE::default();
        }
    }
}

/// RAII guard ensuring `CloseClipboard()` is always paired with `OpenClipboard(...)` and
/// serialized across all threads within the current process.
pub struct ClipboardGuard {
    _process_lock: MutexGuard<'static, ()>,
}

impl ClipboardGuard {
    /// Attempts to open the Win32 clipboard once for `owner` (`None` = current task).
    /// Returns `None` immediately without blocking if another thread in this process or another
    /// application currently holds the clipboard open.
    pub fn open(owner: Option<HWND>) -> Option<Self> {
        let lock = match PROCESS_CLIPBOARD_LOCK.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        // SAFETY: `OpenClipboard` is serialized within this process by `_process_lock`.
        if unsafe { OpenClipboard(owner) }.is_ok() {
            Some(Self {
                _process_lock: lock,
            })
        } else {
            None
        }
    }

    /// Retries `OpenClipboard` up to `retries` times with short backoff for transient contention.
    pub fn open_with_retry(
        owner: Option<HWND>,
        retries: usize,
        delay: std::time::Duration,
    ) -> Option<Self> {
        for attempt in 0..retries.max(1) {
            if let Some(guard) = Self::open(owner) {
                return Some(guard);
            }
            if attempt + 1 < retries.max(1) {
                std::thread::sleep(delay);
            }
        }
        None
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: `Self` can only be constructed after `OpenClipboard` succeeded while holding
        // `_process_lock`. Rust runs `Drop::drop` before dropping struct fields, so
        // `CloseClipboard()` completes before `_process_lock` is released.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// RAII guard guaranteeing `DragFinish(hdrop)` is invoked on every `WM_DROPFILES` exit path.
pub struct HdropFinishGuard(pub HDROP);

impl Drop for HdropFinishGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: `self.0` was received via `WM_DROPFILES` and has not yet been finished.
            unsafe {
                DragFinish(self.0);
            }
            self.0 = HDROP::default();
        }
    }
}

/// RAII guard for WinHTTP session / connection / request handles (`WinHttpCloseHandle`).
pub struct WinHttpHandle(pub *mut std::ffi::c_void);

// SAFETY: WinHTTP handles are thread-safe kernel/WinHTTP handles closed once on drop.
unsafe impl Send for WinHttpHandle {}

impl WinHttpHandle {
    /// Wraps a raw WinHTTP handle pointer, returning `None` if null.
    pub fn from_raw(ptr: *mut std::ffi::c_void) -> Option<Self> {
        if ptr.is_null() { None } else { Some(Self(ptr)) }
    }

    #[inline]
    pub fn raw(&self) -> *mut std::ffi::c_void {
        self.0
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is an owned WinHTTP handle not yet closed.
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ClipboardGuard;
    use std::time::Duration;

    #[test]
    fn clipboard_guard_serializes_concurrent_open_within_process() {
        let Some(guard) = ClipboardGuard::open_with_retry(None, 10, Duration::from_millis(5))
        else {
            // Another desktop process temporarily owns the clipboard; skip without false failure.
            return;
        };

        // Re-entrant open on the same thread and concurrent open on another thread MUST both fail
        // cleanly without calling Win32 `OpenClipboard(None)` a second time.
        assert!(ClipboardGuard::open(None).is_none());
        let other_thread_opened = std::thread::spawn(|| ClipboardGuard::open(None).is_some())
            .join()
            .expect("join concurrent clipboard check");
        assert!(
            !other_thread_opened,
            "second thread must not acquire Win32 clipboard while another thread holds ClipboardGuard"
        );

        drop(guard);

        assert!(
            ClipboardGuard::open_with_retry(None, 10, Duration::from_millis(5)).is_some(),
            "clipboard lock must be released once ClipboardGuard drops"
        );
    }
}
