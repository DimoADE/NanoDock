//! Safe Win32 clipboard file-path reader (`CF_HDROP` with `CF_UNICODETEXT` fallback) and shared
//! `HDROP` / `CF_UNICODETEXT` extraction helpers for inbound OLE drop targets.

use std::collections::HashSet;
use std::mem::size_of;
use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use crate::{normalize_path_key, utf16_slice_to_string};

/// Defensive cap (2 MiB of UTF-16 code units) when reading `CF_UNICODETEXT` handles.
const MAX_UNICODE_TEXT_U16: usize = 1_048_576;
const OPEN_CLIPBOARD_ATTEMPTS: usize = 5;
const OPEN_CLIPBOARD_RETRY_MS: u64 = 4;

fn open_clipboard_with_retry(owner: Option<HWND>) -> bool {
    for attempt in 0..OPEN_CLIPBOARD_ATTEMPTS {
        if unsafe { OpenClipboard(owner) }.is_ok() {
            return true;
        }
        if attempt + 1 < OPEN_CLIPBOARD_ATTEMPTS {
            std::thread::sleep(std::time::Duration::from_millis(OPEN_CLIPBOARD_RETRY_MS));
        }
    }
    false
}

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

struct GlobalLockGuard {
    hglobal: HGLOBAL,
}

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalUnlock(self.hglobal);
        }
    }
}

/// Extracts all non-empty file/folder paths from a Win32 `HDROP` handle, preserving order and
/// deduplicating case-insensitively.
pub(super) fn read_hdrop_paths(hdrop: HDROP) -> Vec<PathBuf> {
    if hdrop.0.is_null() {
        return Vec::new();
    }
    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut buf = Vec::new();
    for idx in 0..count {
        let len = unsafe { DragQueryFileW(hdrop, idx, None) } as usize;
        if len == 0 {
            continue;
        }
        buf.resize(len + 1, 0u16);
        let copied = unsafe { DragQueryFileW(hdrop, idx, Some(&mut buf)) } as usize;
        if copied > 0 {
            let text = utf16_slice_to_string(&buf[..copied.min(buf.len())]);
            if !text.is_empty() && seen.insert(normalize_path_key(Path::new(&text))) {
                out.push(PathBuf::from(text));
            }
        }
    }
    out
}

/// Reads a NUL-terminated UTF-16 string from a `CF_UNICODETEXT` `HGLOBAL` handle with RAII
/// `GlobalUnlock` protection.
pub(super) fn read_hglobal_unicode_text(hglobal: HGLOBAL) -> Option<String> {
    if hglobal.0.is_null() {
        return None;
    }
    let byte_len = unsafe { GlobalSize(hglobal) };
    if byte_len < size_of::<u16>() {
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) } as *const u16;
    if ptr.is_null() {
        return None;
    }
    let _unlock = GlobalLockGuard { hglobal };
    let max_u16 = (byte_len / size_of::<u16>()).min(MAX_UNICODE_TEXT_U16);
    let slice = unsafe { std::slice::from_raw_parts(ptr, max_u16) };
    // A truncated final line could point to an unrelated file or directory.
    let nul_pos = slice.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&slice[..nul_pos]))
}

/// Splits UTF-8 text by line breaks, trims outer whitespace and matching double quotes, keeps
/// only paths that currently exist on disk (`Path::new(line).exists()`), and deduplicates them.
pub(super) fn parse_existing_file_paths_from_text(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim().trim_start_matches('\u{feff}').trim();
        let unquoted = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
            trimmed[1..trimmed.len() - 1].trim()
        } else {
            trimmed
        };
        let path = Path::new(unquoted);
        // Never probe arbitrary UNC hosts, device paths or paths relative to the app's cwd
        // when a drag source supplies plain text instead of a Shell file list.
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            continue;
        };
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            && path.is_absolute()
            && seen.insert(normalize_path_key(path))
            && path.exists()
        {
            out.push(path.to_path_buf());
        }
    }
    out
}

/// Reads copied file or folder paths from the Windows system clipboard without panicking.
///
/// 1. Prefers `CF_HDROP` (`DragQueryFileW`) when files were copied in Explorer / NanoFiles / apps.
/// 2. Falls back to `CF_UNICODETEXT`, splitting lines, stripping surrounding whitespace and paired
///    double quotes, and retaining only deduplicated local paths that currently exist on disk.
///
/// Returns an empty `Vec` if the clipboard cannot be opened, is empty, or holds no valid paths.
pub fn read_clipboard_file_paths() -> Vec<PathBuf> {
    read_clipboard_file_transfer().0
}

/// Read the paths and their preferred move effect under one clipboard lock.
pub fn read_clipboard_file_transfer() -> (Vec<PathBuf>, bool) {
    if !open_clipboard_with_retry(None) {
        return (Vec::new(), false);
    }
    let clip_guard = ClipboardGuard;

    if let Ok(handle) = unsafe { GetClipboardData(CF_HDROP.0 as u32) } {
        let paths = read_hdrop_paths(HDROP(handle.0));
        if !paths.is_empty() {
            return (paths, clipboard_prefers_move());
        }
    }

    if let Ok(handle) = unsafe { GetClipboardData(CF_UNICODETEXT.0 as u32) }
        && let Some(text) = read_hglobal_unicode_text(HGLOBAL(handle.0))
    {
        // File system checks must not keep the system clipboard locked.
        drop(clip_guard);
        return (parse_existing_file_paths_from_text(&text), false);
    }

    (Vec::new(), false)
}

fn clipboard_prefers_move() -> bool {
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_MOVE};
    use windows::core::w;

    // SAFETY: the caller holds the clipboard open. The DWORD is read only
    // after checking the size of the buffer and locking it successfully.
    unsafe {
        let format = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        let Ok(handle) = GetClipboardData(format) else { return false };
        let hglobal = HGLOBAL(handle.0);
        if GlobalSize(hglobal) < size_of::<u32>() {
            return false;
        }
        let ptr = GlobalLock(hglobal).cast::<u32>();
        if ptr.is_null() {
            return false;
        }
        let _guard = GlobalLockGuard { hglobal };
        let effect = ptr.read_unaligned();
        (effect & DROPEFFECT_MOVE.0) != 0 && (effect & DROPEFFECT_COPY.0) == 0
    }
}

fn clipboard_buffer(bytes: &[u8]) -> Option<crate::raii::OwnedHGlobal> {
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
    // SAFETY: a movable block of precisely the size copied below, owned until publication.
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }.ok()?;
    let buffer = crate::raii::OwnedHGlobal::new(handle);
    let ptr = unsafe { GlobalLock(handle) }.cast::<u8>();
    if ptr.is_null() {
        return None;
    }
    let _guard = GlobalLockGuard { hglobal: handle };
    // SAFETY: the locked allocation is writable and independent of the source slice.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len()) };
    Some(buffer)
}

/// Publishes a Windows file list and the requested copy/cut effect for Explorer.
pub fn write_clipboard_file_paths(hwnd: isize, paths: &[PathBuf], cut: bool) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_MOVE};
    use windows::core::w;

    let Some(payload) = super::build_hdrop_payload_bytes(paths) else { return false };
    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
    let (Some(mut files), Some(mut preferred)) =
        (clipboard_buffer(&payload), clipboard_buffer(&effect.0.to_le_bytes())) else { return false };
    // SAFETY: the owner is the active NanoFiles window. Both allocations are prepared before
    // clearing the clipboard. Only successful SetClipboardData calls transfer ownership.
    unsafe {
        let format = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if hwnd == 0 || format == 0 || !open_clipboard_with_retry(Some(HWND(hwnd as *mut _))) {
            return false;
        }
        let _guard = ClipboardGuard;
        if EmptyClipboard().is_err()
            || SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(files.handle().0))).is_err() {
            return false;
        }
        let _ = files.defuse();
        if SetClipboardData(format, Some(HANDLE(preferred.handle().0))).is_ok() {
            let _ = preferred.defuse();
        }
    }
    true
}

/// Clears the Windows clipboard if its sequence number still matches `expected_sequence`
/// (used after a cut-move paste completes so stale `DROPEFFECT_MOVE` entries are not re-pasted).
pub fn clear_clipboard_if_sequence(hwnd: isize, expected_sequence: u32) -> bool {
    if hwnd == 0 || expected_sequence == 0 {
        return false;
    }
    // SAFETY: only empties the clipboard if the sequence counter still matches our cut write.
    unsafe {
        if GetClipboardSequenceNumber() != expected_sequence {
            return false;
        }
        if !open_clipboard_with_retry(Some(HWND(hwnd as *mut _))) {
            return false;
        }
        let _guard = ClipboardGuard;
        if GetClipboardSequenceNumber() != expected_sequence {
            return false;
        }
        EmptyClipboard().is_ok()
    }
}
