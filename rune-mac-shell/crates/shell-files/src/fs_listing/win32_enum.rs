//! High-speed Win32 directory enumeration via `FindFirstFileExW` + `FIND_FIRST_EX_LARGE_FETCH`.

use std::ffi::OsString;
use std::io;
use std::ops::ControlFlow;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FIND_FIRST_EX_LARGE_FETCH, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FindClose,
    FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, GetDriveTypeW,
    WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

/// Win32 `DRIVE_REMOTE` return value from `GetDriveTypeW`.
const DRIVE_REMOTE: u32 = 4;

use crate::model::path_ext::to_extended_win32_path;
use crate::model::{BrowseLocation, CloudFileState, DirSnapshot, FileEntry, FilterSpec, SortSpec};
use crate::ops::CancelToken;
use crate::win_shell::cloud::{
    cloud_state_from_attributes, cloud_state_from_attributes_and_tag, is_symlink_or_junction_tag,
};

use super::natural_sort::CompiledFilter;
use super::win32_handle_enum::{
    can_use_handle_enum, list_directory_handle, sort_entries_adaptive,
};

/// Difference between Windows FILETIME epoch (1601-01-01) and Unix epoch (1970-01-01) in seconds.
const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
/// Number of 100-nanosecond ticks per second.
const TICKS_PER_SEC: i64 = 10_000_000;
/// Check cancellation token every N items to amortize atomic loads.
const CANCEL_CHECK_INTERVAL: usize = 512;

/// Zero-allocation view of a single raw `WIN32_FIND_DATAW` item yielded by `enumerate_raw_dir_stream`.
pub struct RawFindItem<'a> {
    pub name_utf16: &'a [u16],
    pub attributes: u32,
    pub reparse_tag: u32,
    pub size_bytes: u64,
    pub modified_unix_secs: i64,
    pub created_unix_secs: i64,
}

impl RawFindItem<'_> {
    #[inline]
    #[must_use]
    pub const fn is_dir(&self) -> bool {
        (self.attributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        (self.attributes & FILE_ATTRIBUTE_HIDDEN.0) != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_system(&self) -> bool {
        (self.attributes & FILE_ATTRIBUTE_SYSTEM.0) != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_readonly(&self) -> bool {
        (self.attributes & FILE_ATTRIBUTE_READONLY.0) != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_symlink(&self) -> bool {
        if (self.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0 {
            return false;
        }
        if self.reparse_tag != 0 {
            return is_symlink_or_junction_tag(self.reparse_tag);
        }
        matches!(
            cloud_state_from_attributes(self.attributes),
            CloudFileState::Local
        )
    }

    /// Returns the cloud placeholder state inferred from Win32 file attributes and reparse tag
    /// without opening the file or triggering cloud hydration (`FS-P0-04`).
    #[inline]
    #[must_use]
    pub fn cloud_state(&self) -> CloudFileState {
        cloud_state_from_attributes_and_tag(self.attributes, self.reparse_tag)
    }

    #[inline]
    #[must_use]
    pub const fn file_size(&self) -> Option<u64> {
        if self.is_dir() {
            None
        } else {
            Some(self.size_bytes)
        }
    }

    /// Decodes the entry's UTF-16 filename into an `OsString` and UTF-8 `String`.
    #[must_use]
    pub fn decode_name(&self) -> (OsString, String) {
        let os_name = OsString::from_wide(self.name_utf16);
        let name = os_name.to_string_lossy().into_owned();
        (os_name, name)
    }

    /// Materializes a full `FileEntry` from this raw item and pre-decoded filename.
    #[must_use]
    pub fn into_file_entry(&self, dir: &Path, os_name: &OsString, name: String) -> FileEntry {
        let mut entry = FileEntry::new(
            dir.join(os_name),
            name,
            self.is_dir(),
            self.is_symlink(),
            self.file_size(),
            self.modified_unix_secs,
            self.created_unix_secs,
            self.is_hidden(),
            self.is_system(),
            self.is_readonly(),
        );
        entry.cloud_state = self.cloud_state();
        entry
    }
}

/// RAII guard for a Win32 search handle returned by `FindFirstFileExW`.
struct FindHandle(HANDLE);

impl Drop for FindHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is a valid handle returned by `FindFirstFileExW` and closed once.
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }
}

/// Converts a Windows `FILETIME` (100ns intervals since 1601-01-01 UTC) to Unix timestamp seconds.
#[must_use]
pub fn filetime_to_unix_secs(ft: FILETIME) -> i64 {
    let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    if ticks == 0 {
        return 0;
    }
    (ticks as i64 / TICKS_PER_SEC) - WINDOWS_TO_UNIX_EPOCH_SECS
}

/// Returns `true` if `path` resides on a UNC share (`\\server\share`) or mapped network drive.
#[must_use]
pub fn is_network_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.starts_with("\\\\") {
        if raw
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("\\\\?\\unc\\"))
        {
            return true;
        }
        // Extended local paths like `\\?\C:\...` are not UNC network paths.
        if raw.starts_with("\\\\?\\") || raw.starts_with("\\\\.\\") {
            if let Some(drive_byte) = raw.as_bytes().get(4)
                && drive_byte.is_ascii_alphabetic()
                && raw.as_bytes().get(5) == Some(&b':')
            {
                return is_remote_drive_letter(*drive_byte as char);
            }
            return false;
        }
        return true;
    }

    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return is_remote_drive_letter(bytes[0] as char);
    }
    false
}

fn is_remote_drive_letter(letter: char) -> bool {
    let root: [u16; 4] = [letter as u16, u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: `root` is a NUL-terminated UTF-16 drive root string.
    let drive_type = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    drive_type == DRIVE_REMOTE
}

/// Streaming callback-based directory enumerator backed by `FindFirstFileExW` +
/// `FIND_FIRST_EX_LARGE_FETCH`. Avoids allocating `FileEntry` / `PathBuf` / `String` for
/// skipped entries and stops early if `on_item` returns `ControlFlow::Break(())`.
pub fn enumerate_raw_dir_stream<F>(
    dir: &Path,
    cancel: Option<&CancelToken>,
    mut on_item: F,
) -> io::Result<()>
where
    F: FnMut(&RawFindItem<'_>) -> ControlFlow<()>,
{
    let pattern = build_search_pattern(dir);
    let mut find_data = WIN32_FIND_DATAW::default();

    // SAFETY: `pattern` is NUL-terminated UTF-16; `find_data` is valid writable memory.
    let handle_res = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            std::ptr::from_mut(&mut find_data).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    let handle = match handle_res {
        Ok(h) => FindHandle(h),
        Err(err) => {
            if err.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                || err.code() == ERROR_NO_MORE_FILES.to_hresult()
            {
                return Ok(());
            }
            return Err(io::Error::from_raw_os_error(err.code().0));
        }
    };

    let mut seen = 0usize;
    loop {
        if let Some(tok) = cancel
            && seen.is_multiple_of(CANCEL_CHECK_INTERVAL)
            && tok.is_cancelled()
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "listing cancelled",
            ));
        }
        seen += 1;

        let nul_pos = find_data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(find_data.cFileName.len());
        let name_slice = &find_data.cFileName[..nul_pos];
        let is_dot = (name_slice.len() == 1 && name_slice[0] == u16::from(b'.'))
            || (name_slice.len() == 2
                && name_slice[0] == u16::from(b'.')
                && name_slice[1] == u16::from(b'.'));

        if !is_dot {
            let reparse_tag = if (find_data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
            {
                find_data.dwReserved0
            } else {
                0
            };
            let item = RawFindItem {
                name_utf16: name_slice,
                attributes: find_data.dwFileAttributes,
                reparse_tag,
                size_bytes: ((find_data.nFileSizeHigh as u64) << 32)
                    | (find_data.nFileSizeLow as u64),
                modified_unix_secs: filetime_to_unix_secs(find_data.ftLastWriteTime),
                created_unix_secs: filetime_to_unix_secs(find_data.ftCreationTime),
            };
            if on_item(&item).is_break() {
                break;
            }
        }

        // SAFETY: `handle.0` is an open find handle; `find_data` is valid writable storage.
        let next = unsafe { FindNextFileW(handle.0, &mut find_data) };
        if let Err(err) = next {
            if err.code() == ERROR_NO_MORE_FILES.to_hresult() {
                break;
            }
            return Err(io::Error::from_raw_os_error(err.code().0));
        }
    }

    Ok(())
}

/// Enumerates raw directory entries using `FindFirstFileExW` + `FindExInfoBasic` +
/// `FIND_FIRST_EX_LARGE_FETCH`, without sorting.
pub fn enumerate_raw_dir(
    dir: &Path,
    cancel: Option<&CancelToken>,
) -> io::Result<Vec<FileEntry>> {
    let mut entries = Vec::with_capacity(128);
    enumerate_raw_dir_stream(dir, cancel, |item| {
        let (os_name, name) = item.decode_name();
        entries.push(item.into_file_entry(dir, &os_name, name));
        ControlFlow::Continue(())
    })?;
    Ok(entries)
}

/// Synchronously enumerates, filters, and sorts a local or network directory into a `DirSnapshot`.
/// Automatically routes local fixed/removable volumes to the 64 KiB `GetFileInformationByHandleEx`
/// direct-handle pipeline with transparent fallback to `FindFirstFileExW`.
pub fn list_directory(
    dir: &Path,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
    cancel: Option<&CancelToken>,
) -> io::Result<DirSnapshot> {
    if crate::win_shell::is_unc_server_root(dir) {
        return crate::win_shell::enumerate_unc_server_shares(dir, sort, filter, generation);
    }
    if can_use_handle_enum(dir) {
        return list_directory_handle(dir, sort, filter, generation, cancel);
    }

    let compiled = CompiledFilter::new(filter);
    let mut entries = Vec::with_capacity(128);
    enumerate_raw_dir_stream(dir, cancel, |item| {
        if !compiled.matches_attrs_and_size(
            item.is_dir(),
            item.file_size(),
            item.is_hidden(),
            item.is_system(),
        ) {
            return ControlFlow::Continue(());
        }
        let (os_name, name) = item.decode_name();
        if compiled.matches_name_and_ext(&name, item.is_dir()) {
            entries.push(item.into_file_entry(dir, &os_name, name));
        }
        ControlFlow::Continue(())
    })?;

    if let Some(tok) = cancel
        && tok.is_cancelled()
    {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "listing cancelled",
        ));
    }

    sort_entries_adaptive(&mut entries, sort);

    let total_count = entries.len();
    let total_size_bytes = entries.iter().filter_map(|e| e.size_bytes).sum();
    let network = is_network_path(dir);

    Ok(DirSnapshot {
        generation,
        location: BrowseLocation::Local(dir.to_path_buf()),
        entries,
        total_count,
        total_size_bytes,
        is_network_path: network,
        truncated: false,
        is_partial: false,
        is_similar_fallback: false,
    })
}

/// Spawns a background directory enumeration returning the `DirSnapshot` over a channel.
#[must_use]
pub fn list_directory_async(
    dir: PathBuf,
    sort: SortSpec,
    filter: FilterSpec,
    generation: u64,
    cancel: CancelToken,
) -> mpsc::Receiver<io::Result<DirSnapshot>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("nanofiles-dir-list".into())
        .spawn(move || {
            let res = list_directory(&dir, sort, &filter, generation, Some(&cancel));
            let _ = tx.send(res);
        });
    rx
}

fn build_search_pattern(dir: &Path) -> Vec<u16> {
    let extended = to_extended_win32_path(dir);
    let mut wide: Vec<u16> = extended.as_os_str().encode_wide().collect();
    if !matches!(wide.last().copied(), Some(0x5C | 0x2F)) {
        wide.push(b'\\' as u16);
    }
    wide.push(b'*' as u16);
    wide.push(0);
    wide
}
