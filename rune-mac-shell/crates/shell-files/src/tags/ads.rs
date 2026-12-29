//! NTFS / ReFS Alternate Data Stream (`:nanofiles.tags`) persistence with exact `mtime`
//! preservation and automatic cloud-sync directory exclusion.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, GetFileTime, GetVolumeInformationW,
    OPEN_EXISTING, SetFileTime,
};
use windows::core::PCWSTR;

use crate::model::path_ext::{
    EXTENDED_PATH_THRESHOLD, encode_wide_extended_path, needs_extended_prefix,
    to_extended_win32_path,
};
use crate::model::{SiteKind, classify_local_path_site};

/// Alternate Data Stream name written beside tagged local NTFS/ReFS files.
pub const TAGS_ADS_STREAM_NAME: &str = "nanofiles.tags";
/// Win32 `FILE_NAMED_STREAMS` volume flag (`0x0004_0000`).
const FILE_NAMED_STREAMS_FLAG: u32 = 0x0004_0000;

const CLOUD_ENV_VARS: &[&str] = &[
    "OneDrive",
    "OneDriveConsumer",
    "OneDriveCommercial",
    "QuarkCloudDrive",
    "QuarkPan",
    "BaiduNetdisk",
    "BaiduSyncdisk",
];

const CLOUD_DIR_NAMES: &[&str] = &[
    "onedrive",
    "dropbox",
    "iclouddrive",
    "google drive",
    "quarkclouddrive",
    "baidunetdisk",
    "baidusyncdisk",
    "夸克网盘",
    "百度网盘",
];

/// Returns the NTFS Alternate Data Stream path `<path>:nanofiles.tags`, automatically applying
/// the `\\?\` extended-length prefix when the stream path would approach or exceed `MAX_PATH`.
#[must_use]
pub fn ads_stream_path(path: &Path) -> PathBuf {
    let wide_len = path.as_os_str().encode_wide().count();
    let needs_ext = needs_extended_prefix(path)
        || wide_len + TAGS_ADS_STREAM_NAME.len() + 1 >= EXTENDED_PATH_THRESHOLD;
    let base = if needs_ext {
        to_extended_win32_path(path)
    } else {
        path.to_path_buf()
    };
    let mut os: OsString = base.into_os_string();
    os.push(":");
    os.push(TAGS_ADS_STREAM_NAME);
    PathBuf::from(os)
}

/// Returns `true` when `path` lies inside a known cloud-sync directory where writing ADS streams
/// could trigger unwanted re-uploads or sync conflicts.
#[must_use]
pub fn is_likely_cloud_sync_path(path: &Path) -> bool {
    let norm = normalize_win_path_lower(path);
    for env_key in CLOUD_ENV_VARS {
        if let Some(val) = std::env::var_os(env_key) {
            let root_norm = normalize_win_path_lower(Path::new(&val));
            if !root_norm.is_empty() && path_starts_with_dir(&norm, &root_norm) {
                return true;
            }
        }
    }
    for comp in path.components() {
        if let Component::Normal(seg) = comp {
            let lower = seg.to_string_lossy().to_ascii_lowercase();
            if CLOUD_DIR_NAMES
                .iter()
                .any(|cloud| lower == *cloud || lower.starts_with(&format!("{cloud} - ")))
            {
                return true;
            }
        }
    }
    false
}

/// Queries the underlying volume of `path` to determine whether it supports NTFS/ReFS named streams.
#[must_use]
pub fn volume_supports_named_streams(path: &Path) -> bool {
    let Some(root) = extract_drive_root(path) else {
        return false;
    };
    let wide_root: Vec<u16> = OsString::from(root)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut fs_flags = 0u32;
    // SAFETY: `wide_root` is NUL-terminated UTF-16; `fs_flags` is a stack local.
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(wide_root.as_ptr()),
            None,
            None,
            None,
            Some(&mut fs_flags),
            None,
        )
    };
    ok.is_ok() && (fs_flags & FILE_NAMED_STREAMS_FLAG) != 0
}

/// Returns `true` ONLY when writing `:nanofiles.tags` ADS metadata is safe:
/// - Caller did not mark `is_cloud_root`,
/// - `path` is an absolute local Windows drive path (not UNC / WSL / relative),
/// - `path` is not inside a detected cloud sync folder,
/// - The target volume supports named streams (`FILE_NAMED_STREAMS`).
#[must_use]
pub fn should_write_ads(path: &Path, is_cloud_root: bool) -> bool {
    if is_cloud_root || !path.is_absolute() {
        return false;
    }
    if classify_local_path_site(path) != SiteKind::Local {
        return false;
    }
    if is_likely_cloud_sync_path(path) {
        return false;
    }
    volume_supports_named_streams(path)
}

/// Writes `tag_ids` to `<path>:nanofiles.tags` (or deletes the stream when empty) while
/// capturing and restoring the file's original `Creation`, `LastAccess`, and `LastWrite`
/// timestamps via `GetFileTime` / `SetFileTime`.
///
/// Returns `Ok(true)` when ADS was updated, or `Ok(false)` when safely skipped (e.g. cloud dir or
/// non-NTFS volume).
pub fn write_tags_ads_preserving_mtime(
    path: &Path,
    tag_ids: &[String],
    is_cloud_root: bool,
) -> io::Result<bool> {
    if !should_write_ads(path, is_cloud_root) {
        return Ok(false);
    }
    let handle = open_attr_handle(path)?;
    let (created, accessed, modified) = read_file_times(handle.0)?;

    let stream = ads_stream_path(path);
    let write_res = if tag_ids.is_empty() {
        match fs::remove_file(&stream) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    } else {
        let payload = serde_json::to_vec(tag_ids).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("failed to serialize tag ADS payload: {e}"),
            )
        })?;
        fs::write(&stream, payload)
    };

    // Always restore original timestamps even if the ADS write failed partway.
    let restore_res = write_file_times(handle.0, &created, &accessed, &modified);
    write_res?;
    restore_res?;
    Ok(true)
}

/// Reads tag IDs stored in `<path>:nanofiles.tags`, returning an empty list when absent.
pub fn read_tags_ads(path: &Path) -> io::Result<Vec<String>> {
    let stream = ads_stream_path(path);
    let raw = match fs::read(&stream) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_slice(&raw).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid tag ADS JSON: {err}"),
        )
    })
}

struct OwnedFileHandle(HANDLE);

impl Drop for OwnedFileHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Closes the Win32 handle opened by `CreateFileW`.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn open_attr_handle(path: &Path) -> io::Result<OwnedFileHandle> {
    let wide = encode_wide_extended_path(path);
    // SAFETY: Opens an attribute-only handle with full sharing so sibling ADS I/O can run concurrently.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_READ_ATTRIBUTES.0 | FILE_WRITE_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map_err(|e| io::Error::other(format!("CreateFileW failed for '{}': {e}", path.display())))?;
    Ok(OwnedFileHandle(handle))
}

fn read_file_times(handle: HANDLE) -> io::Result<(FILETIME, FILETIME, FILETIME)> {
    let mut created = FILETIME::default();
    let mut accessed = FILETIME::default();
    let mut modified = FILETIME::default();
    // SAFETY: `handle` is open with `FILE_READ_ATTRIBUTES`; outputs are stack locals.
    unsafe {
        GetFileTime(
            handle,
            Some(&mut created),
            Some(&mut accessed),
            Some(&mut modified),
        )
    }
    .map_err(|e| io::Error::other(format!("GetFileTime failed: {e}")))?;
    Ok((created, accessed, modified))
}

fn write_file_times(
    handle: HANDLE,
    created: &FILETIME,
    accessed: &FILETIME,
    modified: &FILETIME,
) -> io::Result<()> {
    // SAFETY: `handle` is open with `FILE_WRITE_ATTRIBUTES`.
    unsafe { SetFileTime(handle, Some(created), Some(accessed), Some(modified)) }
        .map_err(|e| io::Error::other(format!("SetFileTime failed: {e}")))
}

fn extract_drive_root(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(format!("{}:\\", bytes[0] as char))
    } else {
        None
    }
}

fn normalize_win_path_lower(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn path_starts_with_dir(path_lower: &str, root_lower: &str) -> bool {
    if path_lower == root_lower {
        return true;
    }
    path_lower
        .strip_prefix(root_lower)
        .is_some_and(|rest| rest.starts_with('\\'))
}
