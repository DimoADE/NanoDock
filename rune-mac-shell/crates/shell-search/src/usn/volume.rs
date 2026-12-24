//! Local volume discovery, elevation detection, and overlapped `VolumeHandle` RAII wrapper.
//!
//! Adapted from `wangfu91/usn-journal-rs` (MIT License) for workspace `windows` 0.62 with
//! Overlapped I/O and `CancelIoEx` instant cancellation support.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_NO_MORE_FILES, ERROR_OPERATION_ABORTED,
    GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TokenElevation};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDriveTypeW,
    GetVolumeInformationW, GetVolumePathNamesForVolumeNameW, OPEN_EXISTING,
};
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::core::PCWSTR;

use crate::usn::types::{VolumeDescriptor, VolumeFsKind};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const IO_POLL_SLICE_MS: u32 = 200;

/// Small RAII guard for temporary Win32 kernel handles.
struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn create_manual_event() -> io::Result<Self> {
        let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .map_err(win_err_to_io)?;
        Ok(Self(handle))
    }

    #[inline]
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// RAII guard for `FindFirstVolumeW` / `FindVolumeClose`.
struct VolumeFindGuard(HANDLE);

impl Drop for VolumeFindGuard {
    fn drop(&mut self) {
        let _ = unsafe { FindVolumeClose(self.0) };
    }
}

pub(crate) fn win_err_to_io(err: windows::core::Error) -> io::Error {
    let code = err.code().0;
    // Extract Win32 error code from HRESULT_FROM_WIN32 if applicable.
    if (code as u32) & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code as u32 & 0xFFFF) as i32)
    } else {
        io::Error::from_raw_os_error(code)
    }
}

/// Encodes a Rust string as a null-terminated UTF-16 vector.
pub(crate) fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const VOLUME_GUID_PREFIX: &str = r"\\?\Volume{";
const VOLUME_GUID_NO_SLASH_LEN: usize = 48;

/// Strictly validates a Win32 volume GUID path (`\\?\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`,
/// optionally followed by at most one trailing `\`) and returns the canonical `CreateFileW` device
/// path without a trailing backslash.
///
/// Rejects UNC paths (`\\attacker\share\x`), raw physical devices (`\\.\PhysicalDrive0`),
/// path traversal (`..`), trailing subpaths, extra backslashes, whitespace, and malformed GUIDs.
pub fn validate_volume_guid_path(input: &str) -> io::Result<String> {
    let without_slash = input.strip_suffix('\\').unwrap_or(input);
    let bytes = without_slash.as_bytes();
    if bytes.len() != VOLUME_GUID_NO_SLASH_LEN
        || !without_slash.starts_with(VOLUME_GUID_PREFIX)
        || bytes[VOLUME_GUID_NO_SLASH_LEN - 1] != b'}'
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            r"invalid volume GUID path: expected \\?\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}",
        ));
    }

    let guid = &bytes[VOLUME_GUID_PREFIX.len()..VOLUME_GUID_NO_SLASH_LEN - 1];
    let valid_guid = guid.len() == 36
        && guid[8] == b'-'
        && guid[13] == b'-'
        && guid[18] == b'-'
        && guid[23] == b'-'
        && guid
            .iter()
            .enumerate()
            .all(|(i, &b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit());

    if !valid_guid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid volume GUID format",
        ));
    }

    Ok(without_slash.to_string())
}

/// Strictly validates and normalizes a local drive root (`"C:\\"`, `"C:"`, `"C"`, `"\\\\.\\C:"`)
/// or exact volume GUID (`"\\\\?\\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}"` with optional
/// single trailing `"\\"`) into the Win32 device path accepted by `CreateFileW`.
pub(crate) fn normalize_volume_device_path(volume_guid_or_mount: &str) -> io::Result<String> {
    if volume_guid_or_mount.starts_with(VOLUME_GUID_PREFIX) {
        return validate_volume_guid_path(volume_guid_or_mount);
    }

    let bytes = volume_guid_or_mount.as_bytes();
    let drive_letter = match bytes {
        [d] if d.is_ascii_alphabetic() => *d as char,
        [d, b':'] if d.is_ascii_alphabetic() => *d as char,
        [d, b':', b'\\'] if d.is_ascii_alphabetic() => *d as char,
        [b'\\', b'\\', b'.', b'\\', d, b':'] if d.is_ascii_alphabetic() => *d as char,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                r"invalid volume device path: expected \\?\Volume{GUID} or local drive root",
            ));
        }
    };

    Ok(format!(r"\\.\{drive_letter}:"))
}

/// Returns `true` when the current process token is elevated (Administrator).
///
/// Uses the Windows 8+ `GetCurrentProcessToken()` pseudo-handle (`-4`) directly with
/// `GetTokenInformation` — zero kernel token handle allocation and zero leak risk.
pub fn is_process_elevated() -> bool {
    let current_token = HANDLE((-4isize) as *mut c_void);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut out_len = 0u32;
    let res = unsafe {
        GetTokenInformation(
            current_token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut out_len,
        )
    };
    res.is_ok() && elevation.TokenIsElevated != 0
}

/// Enumerates local NTFS and ReFS volumes mounted on drive letters or folder mount points.
pub fn list_local_volumes(include_removable: bool) -> io::Result<Vec<VolumeDescriptor>> {
    let mut vol_buf = vec![0u16; 260];
    let find_handle = unsafe { FindFirstVolumeW(&mut vol_buf) }.map_err(win_err_to_io)?;
    let _guard = VolumeFindGuard(find_handle);

    let mut result = Vec::new();
    loop {
        let vol_guid = utf16_cstr_to_string(&vol_buf);
        if let Some(desc) = inspect_volume(&vol_guid, include_removable) {
            result.push(desc);
        }

        vol_buf.fill(0);
        match unsafe { FindNextVolumeW(find_handle, &mut vol_buf) } {
            Ok(()) => {}
            Err(err) => {
                let io_err = win_err_to_io(err);
                if io_err.raw_os_error() == Some(ERROR_NO_MORE_FILES.0 as i32) {
                    break;
                }
                return Err(io_err);
            }
        }
    }

    result.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    Ok(result)
}

fn inspect_volume(volume_guid: &str, include_removable: bool) -> Option<VolumeDescriptor> {
    let guid_w = to_wide_null(volume_guid);
    let drive_type = unsafe { GetDriveTypeW(PCWSTR(guid_w.as_ptr())) };
    let is_removable = match drive_type {
        DRIVE_FIXED => false,
        DRIVE_REMOVABLE => {
            if !include_removable {
                return None;
            }
            true
        }
        _ => return None,
    };

    let mount_point = query_primary_mount_point(&guid_w)?;

    let mut label_buf = [0u16; 261];
    let mut fs_buf = [0u16; 64];
    let info_ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(guid_w.as_ptr()),
            Some(&mut label_buf),
            None,
            None,
            None,
            Some(&mut fs_buf),
        )
    };
    if info_ok.is_err() {
        return None;
    }

    let fs_name = utf16_cstr_to_string(&fs_buf);
    let fs_kind = if fs_name.eq_ignore_ascii_case("NTFS") {
        VolumeFsKind::Ntfs
    } else if fs_name.eq_ignore_ascii_case("ReFS") {
        VolumeFsKind::Refs
    } else {
        return None;
    };

    Some(VolumeDescriptor {
        mount_point,
        volume_guid: volume_guid.to_string(),
        label: utf16_cstr_to_string(&label_buf),
        fs_kind,
        is_removable,
    })
}

fn query_primary_mount_point(guid_w: &[u16]) -> Option<String> {
    let mut buf = vec![0u16; 512];
    let mut needed = 0u32;
    let res = unsafe {
        GetVolumePathNamesForVolumeNameW(PCWSTR(guid_w.as_ptr()), Some(&mut buf), &mut needed)
    };
    if let Err(err) = res {
        let io_err = win_err_to_io(err);
        if io_err.raw_os_error() == Some(ERROR_MORE_DATA.0 as i32) && needed > 0 {
            buf.resize(needed as usize, 0);
            unsafe {
                GetVolumePathNamesForVolumeNameW(
                    PCWSTR(guid_w.as_ptr()),
                    Some(&mut buf),
                    &mut needed,
                )
            }
            .ok()?;
        } else {
            return None;
        }
    }
    let first = utf16_cstr_to_string(&buf);
    if first.is_empty() { None } else { Some(first) }
}

fn utf16_cstr_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Overlapped read-only Win32 volume handle supporting `CancelIoEx` instant teardown.
pub struct VolumeHandle {
    handle: HANDLE,
    cancel_event: HANDLE,
}

// Win32 overlapped file handles support concurrent DeviceIoControl / CancelIoEx across threads.
unsafe impl Send for VolumeHandle {}
unsafe impl Sync for VolumeHandle {}

impl VolumeHandle {
    /// Opens a local NTFS/ReFS volume handle with `FILE_FLAG_OVERLAPPED` and read-only access.
    pub fn open_read_only(volume_guid_or_mount: &str) -> io::Result<Self> {
        let device_path = normalize_volume_device_path(volume_guid_or_mount)?;
        let wide = to_wide_null(&device_path);
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(win_err_to_io)?;

        if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }

        let cancel_event = match OwnedHandle::create_manual_event() {
            Ok(ev) => {
                let raw = ev.raw();
                std::mem::forget(ev);
                raw
            }
            Err(err) => {
                let _ = unsafe { CloseHandle(handle) };
                return Err(err);
            }
        };

        Ok(Self {
            handle,
            cancel_event,
        })
    }

    /// Cancels any pending overlapped I/O on this volume handle immediately.
    pub fn cancel_io(&self) -> io::Result<()> {
        let _ = unsafe { SetEvent(self.cancel_event) };
        match unsafe { CancelIoEx(self.handle, None) } {
            Ok(()) => Ok(()),
            Err(err) => {
                let io_err = win_err_to_io(err);
                // ERROR_NOT_FOUND (1168) simply means no pending I/O was active.
                if io_err.raw_os_error() == Some(1168) {
                    Ok(())
                } else {
                    Err(io_err)
                }
            }
        }
    }

    /// Executes an overlapped `DeviceIoControl` call while respecting both `cancel_event` and
    /// `cancel: &AtomicBool`. Always waits for cancelled kernel I/O to complete before returning
    /// so stack/caller buffers remain valid for the entire I/O lifetime.
    pub(crate) fn device_io_control(
        &self,
        ioctl_code: u32,
        in_buf: Option<&[u8]>,
        out_buf: &mut [u8],
        cancel: &AtomicBool,
    ) -> io::Result<usize> {
        if cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "volume I/O cancelled",
            ));
        }

        let io_event = OwnedHandle::create_manual_event()?;
        let mut overlapped = OVERLAPPED {
            hEvent: io_event.raw(),
            ..Default::default()
        };
        let mut bytes_returned = 0u32;

        let in_ptr = in_buf.map(|b| b.as_ptr().cast::<c_void>());
        let in_len = in_buf.map_or(0, |b| b.len() as u32);
        let out_ptr = if out_buf.is_empty() {
            None
        } else {
            Some(out_buf.as_mut_ptr().cast::<c_void>())
        };
        let out_len = out_buf.len() as u32;

        let res = unsafe {
            DeviceIoControl(
                self.handle,
                ioctl_code,
                in_ptr,
                in_len,
                out_ptr,
                out_len,
                Some(&mut bytes_returned),
                Some(&mut overlapped),
            )
        };

        match res {
            Ok(()) => Ok(bytes_returned as usize),
            Err(err) => {
                let io_err = win_err_to_io(err);
                if io_err.raw_os_error() != Some(ERROR_IO_PENDING.0 as i32) {
                    return Err(io_err);
                }
                self.wait_overlapped(&mut overlapped, io_event.raw(), cancel)
            }
        }
    }

    fn wait_overlapped(
        &self,
        overlapped: &mut OVERLAPPED,
        io_event: HANDLE,
        cancel: &AtomicBool,
    ) -> io::Result<usize> {
        let handles = [io_event, self.cancel_event];
        loop {
            let wait = unsafe { WaitForMultipleObjects(&handles, false, IO_POLL_SLICE_MS) };
            if wait == WAIT_OBJECT_0 {
                let mut transferred = 0u32;
                unsafe { GetOverlappedResult(self.handle, overlapped, &mut transferred, false) }
                    .map_err(win_err_to_io)?;
                return Ok(transferred as usize);
            }
            let cancelled = wait.0 == WAIT_OBJECT_0.0 + 1
                || (wait == WAIT_TIMEOUT && cancel.load(Ordering::Acquire));
            if cancelled {
                let _ = unsafe { CancelIoEx(self.handle, Some(overlapped)) };
                let mut transferred = 0u32;
                let finish =
                    unsafe { GetOverlappedResult(self.handle, overlapped, &mut transferred, true) };
                return match finish {
                    Ok(()) => Ok(transferred as usize),
                    Err(e) => {
                        let io_err = win_err_to_io(e);
                        if io_err.raw_os_error() == Some(ERROR_OPERATION_ABORTED.0 as i32) {
                            Err(io::Error::new(
                                io::ErrorKind::Interrupted,
                                "volume I/O cancelled",
                            ))
                        } else {
                            Err(io_err)
                        }
                    }
                };
            }
            if wait != WAIT_TIMEOUT {
                let _ = unsafe { CancelIoEx(self.handle, Some(overlapped)) };
                let mut transferred = 0u32;
                let _ =
                    unsafe { GetOverlappedResult(self.handle, overlapped, &mut transferred, true) };
                return Err(io::Error::last_os_error());
            }
        }
    }
}

impl Drop for VolumeHandle {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(self.cancel_event) };
        let _ = unsafe { CancelIoEx(self.handle, None) };
        if !self.handle.is_invalid() {
            let _ = unsafe { CloseHandle(self.handle) };
        }
        if !self.cancel_event.is_invalid() {
            let _ = unsafe { CloseHandle(self.cancel_event) };
        }
    }
}
