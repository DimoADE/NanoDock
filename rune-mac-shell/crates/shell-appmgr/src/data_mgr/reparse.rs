//! Native Win32 NTFS Directory Junction primitives (`IO_REPARSE_TAG_MOUNT_POINT`).
//!
//! Uses `CreateFileW` + `DeviceIoControl` (`FSCTL_SET_REPARSE_POINT`,
//! `FSCTL_GET_REPARSE_POINT`, `FSCTL_DELETE_REPARSE_POINT`) with RAII handle cleanup.

use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{AppMgrError, AppMgrResult};

/// NTFS Mount Point / Directory Junction reparse tag (`0xA0000003`).
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
/// Maximum NTFS reparse data buffer size defined by Windows (`16 KiB`).
const MAXIMUM_REPARSE_DATA_BUFFER_SIZE: usize = 16 * 1024;
/// Fixed header size of `REPARSE_DATA_BUFFER` up to `PathBuffer`:
/// `ReparseTag (4) + ReparseDataLength (2) + Reserved (2) + MountPoint offsets/lengths (8)`.
const MOUNT_POINT_HEADER_LEN: usize = 16;

/// Creates an NTFS Directory Junction at `link_dir` pointing to `target_dir`.
///
/// If `link_dir` does not exist, it is created as an empty directory first and cleaned up
/// automatically if setting the reparse point fails.
pub fn create_directory_junction(link_dir: &Path, target_dir: &Path) -> AppMgrResult<()> {
    #[cfg(windows)]
    {
        create_directory_junction_win(link_dir, target_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = (link_dir, target_dir);
        Err(AppMgrError::CommandFailed(
            "NTFS Directory Junctions are only supported on Windows".into(),
        ))
    }
}

/// Reads the target directory of an NTFS Directory Junction, returning `Ok(None)` when
/// `link_dir` does not exist or is not a mount-point junction.
pub fn read_directory_junction(link_dir: &Path) -> AppMgrResult<Option<PathBuf>> {
    #[cfg(windows)]
    {
        read_directory_junction_win(link_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = link_dir;
        Ok(None)
    }
}

/// Deletes an NTFS Directory Junction reparse point and removes the empty junction shell directory
/// without touching any files in the target directory.
pub fn remove_directory_junction(link_dir: &Path) -> AppMgrResult<()> {
    #[cfg(windows)]
    {
        remove_directory_junction_win(link_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = link_dir;
        Err(AppMgrError::CommandFailed(
            "NTFS Directory Junctions are only supported on Windows".into(),
        ))
    }
}

/// Builds a standard Win32 `REPARSE_DATA_BUFFER` payload for `IO_REPARSE_TAG_MOUNT_POINT`.
pub(crate) fn build_mount_point_reparse_buffer(target_dir: &Path) -> AppMgrResult<Vec<u8>> {
    let abs_target = canonicalize_or_absolutize(target_dir)?;
    let print_name = strip_extended_prefix(&abs_target);
    let substitute_name = format!(r"\??\{print_name}");

    let sub_utf16: Vec<u16> = substitute_name.encode_utf16().collect();
    let print_utf16: Vec<u16> = print_name.encode_utf16().collect();

    let sub_byte_len = sub_utf16.len() * 2;
    let print_byte_len = print_utf16.len() * 2;
    let print_offset = sub_byte_len + 2; // after substitute NUL terminator
    let path_buf_bytes = print_offset + print_byte_len + 2; // + print NUL terminator
    let reparse_data_len = 8 + path_buf_bytes;
    let total_len = 8 + reparse_data_len;

    if total_len > MAXIMUM_REPARSE_DATA_BUFFER_SIZE {
        return Err(AppMgrError::InvalidInput(
            "junction target path exceeds NTFS 16 KiB reparse buffer limit".into(),
        ));
    }

    let mut buf = Vec::with_capacity(total_len);
    buf.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf.extend_from_slice(&(reparse_data_len as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // Reserved
    buf.extend_from_slice(&0u16.to_le_bytes()); // SubstituteNameOffset
    buf.extend_from_slice(&(sub_byte_len as u16).to_le_bytes());
    buf.extend_from_slice(&(print_offset as u16).to_le_bytes());
    buf.extend_from_slice(&(print_byte_len as u16).to_le_bytes());

    for unit in sub_utf16 {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());

    for unit in print_utf16 {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());

    Ok(buf)
}

/// Parses a `REPARSE_DATA_BUFFER` returned by `FSCTL_GET_REPARSE_POINT`.
pub(crate) fn parse_mount_point_reparse_buffer(buf: &[u8]) -> Option<PathBuf> {
    if buf.len() < MOUNT_POINT_HEADER_LEN {
        return None;
    }

    let tag = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if tag != IO_REPARSE_TAG_MOUNT_POINT {
        return None;
    }

    let sub_offset = usize::from(u16::from_le_bytes([buf[8], buf[9]]));
    let sub_len = usize::from(u16::from_le_bytes([buf[10], buf[11]]));
    let print_offset = usize::from(u16::from_le_bytes([buf[12], buf[13]]));
    let print_len = usize::from(u16::from_le_bytes([buf[14], buf[15]]));

    let path_data = buf.get(MOUNT_POINT_HEADER_LEN..)?;

    let raw_target = decode_utf16_slice(path_data, sub_offset, sub_len)
        .filter(|s| !s.is_empty())
        .or_else(|| decode_utf16_slice(path_data, print_offset, print_len))?;

    let cleaned = strip_nt_prefix(&raw_target);
    if cleaned.is_empty() {
        None
    } else {
        Some(PathBuf::from(cleaned))
    }
}

fn decode_utf16_slice(data: &[u8], byte_offset: usize, byte_len: usize) -> Option<String> {
    if byte_len == 0 || !byte_len.is_multiple_of(2) {
        return None;
    }
    let end = byte_offset.checked_add(byte_len)?;
    let slice = data.get(byte_offset..end)?;
    let units: Vec<u16> = slice
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

fn canonicalize_or_absolutize(path: &Path) -> AppMgrResult<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(AppMgrError::InvalidInput(
            "junction target path must not be empty".into(),
        ));
    }
    if let Ok(canon) = fs::canonicalize(path) {
        return Ok(canon);
    }
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let cwd = std::env::current_dir()?;
    Ok(cwd.join(path))
}

fn strip_extended_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = strip_nt_prefix(&raw);
    if stripped.len() > 3 {
        stripped.trim_end_matches('\\').to_string()
    } else {
        stripped.to_string()
    }
}

fn strip_nt_prefix(raw: &str) -> &str {
    raw.strip_prefix(r"\??\")
        .or_else(|| raw.strip_prefix(r"\\?\"))
        .unwrap_or(raw)
}

#[cfg(windows)]
struct OwnedWinHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for OwnedWinHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle was returned by `CreateFileW` and is owned exclusively by this guard.
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

#[cfg(windows)]
fn open_reparse_dir_handle(path: &Path, desired_access: u32) -> AppMgrResult<OwnedWinHandle> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_core::PCWSTR;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;

    // SAFETY: `wide` is NUL-terminated and valid for the duration of `CreateFileW`.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            desired_access,
            share,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    }
    .map_err(|e| AppMgrError::Io(format!("CreateFileW failed for {}: {e}", path.display())))?;

    Ok(OwnedWinHandle(handle))
}

#[cfg(windows)]
fn create_directory_junction_win(link_dir: &Path, target_dir: &Path) -> AppMgrResult<()> {
    use windows::Win32::Foundation::GENERIC_WRITE;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;

    let reparse_buf = build_mount_point_reparse_buffer(target_dir)?;

    let created_here = if link_dir.exists() {
        let mut entries = fs::read_dir(link_dir)?;
        if entries.next().is_some() {
            return Err(AppMgrError::InvalidInput(format!(
                "junction path already exists and is non-empty: {}",
                link_dir.display()
            )));
        }
        false
    } else {
        fs::create_dir(link_dir)?;
        true
    };

    let result = (|| -> AppMgrResult<()> {
        let handle = open_reparse_dir_handle(link_dir, GENERIC_WRITE.0)?;
        let mut returned = 0u32;
        // SAFETY: `handle` is an open directory handle and `reparse_buf` is a valid
        // `REPARSE_DATA_BUFFER` of length `reparse_buf.len()`.
        unsafe {
            DeviceIoControl(
                handle.0,
                FSCTL_SET_REPARSE_POINT,
                Some(reparse_buf.as_ptr().cast()),
                reparse_buf.len() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .map_err(|e| {
            AppMgrError::Io(format!(
                "FSCTL_SET_REPARSE_POINT failed for {}: {e}",
                link_dir.display()
            ))
        })?;
        Ok(())
    })();

    if result.is_err() && created_here {
        let _ = fs::remove_dir(link_dir);
    }
    result
}

#[cfg(windows)]
fn read_directory_junction_win(link_dir: &Path) -> AppMgrResult<Option<PathBuf>> {
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;

    if !crate::data_mgr::storage::is_directory_junction_or_reparse(link_dir) {
        return Ok(None);
    }

    let handle = open_reparse_dir_handle(link_dir, 0)?;
    let mut out_buf = vec![0u8; MAXIMUM_REPARSE_DATA_BUFFER_SIZE];
    let mut returned = 0u32;

    // SAFETY: `handle` is open with `FILE_FLAG_OPEN_REPARSE_POINT` and `out_buf` has 16 KiB capacity.
    unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(out_buf.as_mut_ptr().cast()),
            out_buf.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map_err(|e| {
        AppMgrError::Io(format!(
            "FSCTL_GET_REPARSE_POINT failed for {}: {e}",
            link_dir.display()
        ))
    })?;

    let valid_slice = out_buf.get(..returned as usize).unwrap_or(&out_buf);
    Ok(parse_mount_point_reparse_buffer(valid_slice))
}

#[cfg(windows)]
fn remove_directory_junction_win(link_dir: &Path) -> AppMgrResult<()> {
    use windows::Win32::Foundation::GENERIC_WRITE;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_DELETE_REPARSE_POINT;

    if read_directory_junction_win(link_dir)?.is_none() {
        return Err(AppMgrError::InvalidInput(format!(
            "path is not an NTFS Directory Junction: {}",
            link_dir.display()
        )));
    }

    {
        let handle = open_reparse_dir_handle(link_dir, GENERIC_WRITE.0)?;
        let mut header = [0u8; 8];
        header[..4].copy_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        let mut returned = 0u32;

        // SAFETY: `handle` is open for write with `FILE_FLAG_OPEN_REPARSE_POINT` and `header`
        // holds the 8-byte `REPARSE_DATA_BUFFER` delete header.
        unsafe {
            DeviceIoControl(
                handle.0,
                FSCTL_DELETE_REPARSE_POINT,
                Some(header.as_ptr().cast()),
                header.len() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .map_err(|e| {
            AppMgrError::Io(format!(
                "FSCTL_DELETE_REPARSE_POINT failed for {}: {e}",
                link_dir.display()
            ))
        })?;
    }

    // Reparse tag is gone; remove the now-empty shell directory (target remains untouched).
    fs::remove_dir(link_dir)?;
    Ok(())
}
