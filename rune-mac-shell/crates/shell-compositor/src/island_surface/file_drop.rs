//! Win32 `WM_DROPFILES` (`HDROP`) extraction helpers for NanoIsland's File Drop Shelf.
//!
//! Guarantees zero handle leaks via an RAII [`HdropFinishGuard`] that unconditionally invokes
//! `DragFinish` on scope exit (including early returns or panics).

use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};

use crate::hit_test::DockDropFilesEvent;

struct HdropFinishGuard(HDROP);

impl Drop for HdropFinishGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: `self.0` is an owned `HDROP` handle from `WM_DROPFILES` until `DragFinish`.
            unsafe {
                DragFinish(self.0);
            }
        }
    }
}

fn decode_utf16_nul_truncated(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Safely extracts all dropped file and directory paths from a Win32 `WM_DROPFILES` `HDROP`
/// handle and unconditionally calls `DragFinish` via RAII guard before returning.
///
/// Returns an empty `Vec` if `hdrop` is null or contains no valid paths.
///
/// # Safety
/// When `hdrop` is non-null, it must be a valid, owned `HDROP` handle received from
/// `WM_DROPFILES` that has not already been finalized with `DragFinish`.
pub unsafe fn extract_hdrop_paths(hdrop: HDROP) -> Vec<String> {
    if hdrop.0.is_null() {
        return Vec::new();
    }
    let _finish = HdropFinishGuard(hdrop);

    // SAFETY: `hdrop` is validated non-null and guaranteed valid by caller contract.
    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
    let mut paths = Vec::with_capacity(count as usize);

    for idx in 0..count {
        // SAFETY: `idx < count` on valid `hdrop`.
        let len = unsafe { DragQueryFileW(hdrop, idx, None) };
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        // SAFETY: `buf` has space for `len + 1` UTF-16 code units including NUL terminator.
        let written = unsafe { DragQueryFileW(hdrop, idx, Some(&mut buf)) };
        if written > 0 {
            let valid_len = (written as usize).min(buf.len());
            let decoded = decode_utf16_nul_truncated(&buf[..valid_len]);
            if !decoded.is_empty() {
                paths.push(decoded);
            }
        }
    }

    paths
}

/// Convenience wrapper around [`extract_hdrop_paths`] accepting the raw `wParam` (`usize`) from a
/// `WM_DROPFILES` message.
///
/// Returns an empty `Vec` if `wparam == 0`.
///
/// # Safety
/// When `wparam != 0`, it must represent a valid, owned `HDROP` handle from `WM_DROPFILES` not
/// yet finalized with `DragFinish`.
pub unsafe fn extract_hdrop_paths_from_wparam(wparam: usize) -> Vec<String> {
    if wparam == 0 {
        return Vec::new();
    }
    // SAFETY: Caller upholds the `HDROP` ownership contract.
    unsafe { extract_hdrop_paths(HDROP(wparam as *mut _)) }
}

/// Converts a [`DockDropFilesEvent`] emitted by [`crate::ClickThroughSubclass`] into UTF-8 path
/// strings (filtering empty paths) ready for NanoIsland's File Drop Shelf.
pub fn drop_event_paths_as_strings(event: &DockDropFilesEvent) -> Vec<String> {
    event
        .paths
        .iter()
        .filter_map(|p| {
            let s = p.to_string_lossy().into_owned();
            (!s.is_empty()).then_some(s)
        })
        .collect()
}
