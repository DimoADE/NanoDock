//! Shared Win32 RAII guards consolidated for workspace-wide reuse.

use windows::Win32::Foundation::HWND;
use windows::Win32::Networking::WinHttp::WinHttpCloseHandle;
use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
use windows::Win32::System::Services::{CloseServiceHandle, SC_HANDLE};
use windows::Win32::UI::Shell::{DragFinish, HDROP};

pub use crate::raii::{OwnedHandle, OwnedLibrary};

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

/// RAII guard ensuring `CloseClipboard()` is always paired with `OpenClipboard(...)`.
pub struct ClipboardGuard {
    _private: (),
}

impl ClipboardGuard {
    /// Attempts to open the Win32 clipboard once for `owner` (`None` = current task).
    pub fn open(owner: Option<HWND>) -> Option<Self> {
        // SAFETY: `OpenClipboard` is safe to invoke with a valid or `None` owner HWND.
        if unsafe { OpenClipboard(owner) }.is_ok() {
            Some(Self { _private: () })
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
        // SAFETY: `Self` can only be constructed after `OpenClipboard` succeeded.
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
