//! Cloud Files API (`cldapi.dll`) metadata probing and reparse/symlink target resolution (`FS-P1-04`).

use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, CreateSymbolicLinkW, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_PINNED,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_UNPINNED, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetFileAttributesW, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING,
    SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE, SYMBOLIC_LINK_FLAG_DIRECTORY,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCSTR, PCWSTR};

use crate::model::CloudFileState;
use crate::model::path_ext::{
    encode_wide_extended_path, encode_wide_raw, needs_extended_prefix,
};

/// Win32 reparse point tag for directory junctions / mount points.
pub const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
/// Win32 reparse point tag for symbolic links.
pub const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

/// Maximum `REPARSE_DATA_BUFFER` payload size defined by Windows (`16 KiB`).
const MAX_REPARSE_BUFFER_BYTES: usize = 16 * 1024;
const ERROR_INVALID_PARAMETER_CODE: i32 = 87;

// `CF_PLACEHOLDER_STATE` flags from `<cfapi.h>`.
const CF_PLACEHOLDER_STATE_PLACEHOLDER: u32 = 0x0000_0001;
const CF_PLACEHOLDER_STATE_IN_SYNC: u32 = 0x0000_0008;
const CF_PLACEHOLDER_STATE_PARTIAL: u32 = 0x0000_0010;
const CF_PLACEHOLDER_STATE_PARTIALLY_ON_DISK: u32 = 0x0000_0020;
const CF_PLACEHOLDER_STATE_INVALID: u32 = 0xFFFF_FFFF;

// `CF_SYNC_ROOT_INFO_BASIC = 0`.
const CF_SYNC_ROOT_INFO_BASIC: u32 = 0;

type CfGetSyncRootInfoByPathFn = unsafe extern "system" fn(
    file_path: PCWSTR,
    info_class: u32,
    info_buffer: *mut c_void,
    info_buffer_length: u32,
    returned_length: *mut u32,
) -> i32;

type CfGetPlaceholderStateFromAttributeTagFn =
    unsafe extern "system" fn(file_attributes: u32, reparse_tag: u32) -> u32;

struct CldApiTable {
    // Module handle kept loaded for process lifetime so resolved function pointers stay valid.
    _module_addr: usize,
    get_sync_root_info_by_path: Option<CfGetSyncRootInfoByPathFn>,
    get_placeholder_state_from_attr_tag: Option<CfGetPlaceholderStateFromAttributeTagFn>,
}

static CLD_API: OnceLock<CldApiTable> = OnceLock::new();

fn cld_api() -> &'static CldApiTable {
    CLD_API.get_or_init(load_cld_api)
}

fn load_cld_api() -> CldApiTable {
    const CLDAPI_WIDE: &[u16] = &[
        b'c' as u16,
        b'l' as u16,
        b'd' as u16,
        b'a' as u16,
        b'p' as u16,
        b'i' as u16,
        b'.' as u16,
        b'd' as u16,
        b'l' as u16,
        b'l' as u16,
        0,
    ];

    // SAFETY: `CLDAPI_WIDE` is a static NUL-terminated UTF-16 DLL name.
    let Ok(hmod) = (unsafe { LoadLibraryW(PCWSTR(CLDAPI_WIDE.as_ptr())) }) else {
        return CldApiTable {
            _module_addr: 0,
            get_sync_root_info_by_path: None,
            get_placeholder_state_from_attr_tag: None,
        };
    };

    // SAFETY: `hmod` is a valid module returned by `LoadLibraryW` and the symbol name is static NUL-terminated ASCII.
    let raw_sync_root =
        unsafe { GetProcAddress(hmod, PCSTR(c"CfGetSyncRootInfoByPath".as_ptr().cast())) };
    // SAFETY: `CfGetSyncRootInfoByPath` exported by `cldapi.dll` matches `CfGetSyncRootInfoByPathFn`'s stdcall ABI.
    let get_sync_root_info_by_path = raw_sync_root.map(|proc| unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, CfGetSyncRootInfoByPathFn>(
            proc,
        )
    });

    // SAFETY: `hmod` is a valid module returned by `LoadLibraryW` and the symbol name is static NUL-terminated ASCII.
    let raw_placeholder = unsafe {
        GetProcAddress(
            hmod,
            PCSTR(c"CfGetPlaceholderStateFromAttributeTag".as_ptr().cast()),
        )
    };
    // SAFETY: `CfGetPlaceholderStateFromAttributeTag` exported by `cldapi.dll` matches `CfGetPlaceholderStateFromAttributeTagFn`'s stdcall ABI.
    let get_placeholder_state_from_attr_tag = raw_placeholder.map(|proc| unsafe {
        std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            CfGetPlaceholderStateFromAttributeTagFn,
        >(proc)
    });

    CldApiTable {
        _module_addr: hmod.0 as usize,
        get_sync_root_info_by_path,
        get_placeholder_state_from_attr_tag,
    }
}

/// RAII handle guard that closes a Win32 file/directory handle exactly once on drop.
struct SafeHandle(HANDLE);

impl Drop for SafeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was obtained from `CreateFileW` and is owned exclusively by this guard.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Returns `true` when `reparse_tag` identifies a Windows symbolic link or directory junction.
#[inline]
#[must_use]
pub const fn is_symlink_or_junction_tag(reparse_tag: u32) -> bool {
    reparse_tag == IO_REPARSE_TAG_SYMLINK || reparse_tag == IO_REPARSE_TAG_MOUNT_POINT
}

/// Classifies a Win32 `dwFileAttributes` bitmask into a [`CloudFileState`] purely from attribute
/// bits without opening the file or triggering cloud hydration (`FS-P0-04`).
#[inline]
#[must_use]
pub const fn cloud_state_from_attributes(attrs: u32) -> CloudFileState {
    let online_mask = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
        | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
        | FILE_ATTRIBUTE_OFFLINE.0;
    if (attrs & online_mask) != 0 {
        return CloudFileState::OnlineOnly;
    }
    if (attrs & FILE_ATTRIBUTE_PINNED.0) != 0 {
        return CloudFileState::Pinned;
    }
    if (attrs & FILE_ATTRIBUTE_UNPINNED.0) != 0 {
        return CloudFileState::LocallyAvailable;
    }
    CloudFileState::Local
}

/// Refines [`cloud_state_from_attributes`] using `cldapi.dll`'s pure in-memory
/// `CfGetPlaceholderStateFromAttributeTag` when a reparse point tag is available.
/// Never performs file I/O or triggers hydration.
#[must_use]
pub fn cloud_state_from_attributes_and_tag(attrs: u32, reparse_tag: u32) -> CloudFileState {
    let attr_state = cloud_state_from_attributes(attrs);
    if attr_state.is_online_only() {
        return CloudFileState::OnlineOnly;
    }

    if (reparse_tag != 0 || (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0)
        && let Some(func) = cld_api().get_placeholder_state_from_attr_tag
    {
        // SAFETY: `CfGetPlaceholderStateFromAttributeTag` is a pure metadata bitmask helper
        // taking two `u32` values with no pointers or file handle access.
        let ph_state = unsafe { func(attrs, reparse_tag) };
        if ph_state != CF_PLACEHOLDER_STATE_INVALID
            && (ph_state & CF_PLACEHOLDER_STATE_PLACEHOLDER) != 0
        {
            if (ph_state & (CF_PLACEHOLDER_STATE_PARTIAL | CF_PLACEHOLDER_STATE_PARTIALLY_ON_DISK))
                != 0
            {
                return CloudFileState::OnlineOnly;
            }
            if (attrs & FILE_ATTRIBUTE_PINNED.0) != 0 {
                return CloudFileState::Pinned;
            }
            if (ph_state & CF_PLACEHOLDER_STATE_IN_SYNC) == 0 {
                return CloudFileState::Syncing;
            }
            return CloudFileState::LocallyAvailable;
        }
    }

    attr_state
}

/// Probes `path`'s [`CloudFileState`] via `GetFileAttributesW` without opening a handle or
/// hydrating online-only cloud placeholders.
#[must_use]
pub fn probe_path_cloud_state_no_open(path: &Path) -> CloudFileState {
    let wide = encode_wide_extended_path(path);
    // SAFETY: `wide` is a NUL-terminated UTF-16 path; `GetFileAttributesW` only reads metadata.
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return CloudFileState::Local;
    }
    cloud_state_from_attributes(attrs)
}

/// Returns `true` when `path` is marked as an online-only cloud placeholder (`OnlineOnly`),
/// checked solely via `GetFileAttributesW` so reading metadata never triggers a download.
#[must_use]
pub fn is_online_only_path(path: &Path) -> bool {
    probe_path_cloud_state_no_open(path).is_online_only()
}

/// Returns `true` when `path` resides inside a Windows Cloud Files sync root (OneDrive, iCloud,
/// Dropbox Cloud Files, etc.) queried dynamically via `cldapi.dll` without hydrating file data.
#[must_use]
pub fn is_in_cloud_sync_root(path: &Path) -> bool {
    let Some(func) = cld_api().get_sync_root_info_by_path else {
        return false;
    };
    let wide = if needs_extended_prefix(path) {
        encode_wide_extended_path(path)
    } else {
        encode_wide_raw(path)
    };
    let mut info_buf = [0u64; 8];
    let mut returned = 0u32;
    // SAFETY: `wide` is NUL-terminated UTF-16; `info_buf` is valid 64-byte aligned writable memory
    // large enough for `CF_SYNC_ROOT_BASIC_INFO` (8 bytes); `returned` is valid writable storage.
    let hr = unsafe {
        func(
            PCWSTR(wide.as_ptr()),
            CF_SYNC_ROOT_INFO_BASIC,
            info_buf.as_mut_ptr().cast::<c_void>(),
            (info_buf.len() * std::mem::size_of::<u64>()) as u32,
            &mut returned,
        )
    };
    hr >= 0
}

/// Deep cloud-state probe combining Win32 attribute bits, `CfGetPlaceholderStateFromAttributeTag`,
/// and `CfGetSyncRootInfoByPath` while guaranteeing zero placeholder hydration.
#[must_use]
pub fn probe_cloud_file_state(path: &Path, attrs: u32, reparse_tag: u32) -> CloudFileState {
    let state = cloud_state_from_attributes_and_tag(attrs, reparse_tag);
    if state != CloudFileState::Local {
        return state;
    }
    if is_in_cloud_sync_root(path) {
        return CloudFileState::LocallyAvailable;
    }
    CloudFileState::Local
}

/// Parses a raw Windows `REPARSE_DATA_BUFFER` payload for `IO_REPARSE_TAG_SYMLINK` (`0xA000_000C`)
/// and `IO_REPARSE_TAG_MOUNT_POINT` (`0xA000_0003`), returning a clean human-readable target path
/// with leading `\??\` / `\\?\` prefixes stripped.
#[must_use]
pub fn parse_reparse_data_buffer(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 16 {
        return None;
    }
    let tag = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let path_buf_offset = match tag {
        IO_REPARSE_TAG_SYMLINK => 20usize,
        IO_REPARSE_TAG_MOUNT_POINT => 16usize,
        _ => return None,
    };
    if bytes.len() < path_buf_offset {
        return None;
    }

    let sub_offset = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    let sub_len = usize::from(u16::from_le_bytes([bytes[10], bytes[11]]));
    let print_offset = usize::from(u16::from_le_bytes([bytes[12], bytes[13]]));
    let print_len = usize::from(u16::from_le_bytes([bytes[14], bytes[15]]));

    let raw_target = decode_utf16_range(bytes, path_buf_offset, print_offset, print_len)
        .filter(|s| !s.is_empty())
        .or_else(|| decode_utf16_range(bytes, path_buf_offset, sub_offset, sub_len))?;

    Some(clean_reparse_target_prefix(&raw_target))
}

fn decode_utf16_range(
    bytes: &[u8],
    base: usize,
    offset: usize,
    len_bytes: usize,
) -> Option<String> {
    if len_bytes == 0 || !len_bytes.is_multiple_of(2) {
        return None;
    }
    let start = base.checked_add(offset)?;
    let end = start.checked_add(len_bytes)?;
    let slice = bytes.get(start..end)?;
    let mut wide = Vec::with_capacity(len_bytes / 2);
    for pair in slice.as_chunks::<2>().0 {
        wide.push(u16::from_le_bytes(*pair));
    }
    Some(OsString::from_wide(&wide).to_string_lossy().into_owned())
}

fn clean_reparse_target_prefix(raw: &str) -> String {
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\??\unc\") || p.eq_ignore_ascii_case(r"\\?\unc\"))
    {
        return format!(r"\\{}", &raw[8..]);
    }
    if let Some(rest) = raw.strip_prefix(r"\??\").or_else(|| raw.strip_prefix(r"\\?\")) {
        return rest.to_owned();
    }
    raw.to_owned()
}

/// Reads the target path of a symbolic link or NTFS directory junction via
/// `DeviceIoControl(FSCTL_GET_REPARSE_POINT)` without following the link or hydrating cloud data.
#[must_use]
pub fn read_reparse_target(path: &Path) -> Option<String> {
    let wide = encode_wide_extended_path(path);
    // SAFETY: `wide` is NUL-terminated UTF-16; desired access `0` with `FILE_FLAG_OPEN_REPARSE_POINT`
    // opens only the reparse point metadata without accessing file content.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .ok()?;
    let guard = SafeHandle(handle);

    let mut aligned_buf = vec![0u64; MAX_REPARSE_BUFFER_BYTES / std::mem::size_of::<u64>()];
    let byte_cap = (aligned_buf.len() * std::mem::size_of::<u64>()) as u32;
    let mut bytes_returned = 0u32;

    // SAFETY: `guard.0` is an open handle; `aligned_buf` is valid writable memory of `byte_cap` bytes.
    let ok = unsafe {
        DeviceIoControl(
            guard.0,
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(aligned_buf.as_mut_ptr().cast::<c_void>()),
            byte_cap,
            Some(&mut bytes_returned),
            None,
        )
    };
    if ok.is_err() || bytes_returned == 0 {
        return None;
    }

    let valid_len = (bytes_returned as usize).min(MAX_REPARSE_BUFFER_BYTES);
    // SAFETY: `aligned_buf` is initialized `u64` storage of at least `valid_len` bytes.
    let raw_bytes =
        unsafe { std::slice::from_raw_parts(aligned_buf.as_ptr().cast::<u8>(), valid_len) };
    parse_reparse_data_buffer(raw_bytes)
}

/// Creates a Windows symbolic link at `link_path` pointing to `target_path`, enabling
/// `SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE` so Windows Developer Mode users do not need
/// elevation.
pub fn create_symlink(link_path: &Path, target_path: &Path, is_dir: bool) -> io::Result<()> {
    let link_wide = encode_wide_extended_path(link_path);
    let target_wide = if needs_extended_prefix(target_path) {
        encode_wide_extended_path(target_path)
    } else {
        encode_wide_raw(target_path)
    };
    let flags = if is_dir {
        SYMBOLIC_LINK_FLAG_DIRECTORY | SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE
    } else {
        SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE
    };

    // SAFETY: Both `link_wide` and `target_wide` are NUL-terminated UTF-16 strings.
    let created = unsafe {
        CreateSymbolicLinkW(
            PCWSTR(link_wide.as_ptr()),
            PCWSTR(target_wide.as_ptr()),
            flags,
        )
    };
    if created {
        return Ok(());
    }

    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(ERROR_INVALID_PARAMETER_CODE) {
        // Fallback for older Windows builds lacking `ALLOW_UNPRIVILEGED_CREATE`.
        let legacy_flags = if is_dir {
            SYMBOLIC_LINK_FLAG_DIRECTORY
        } else {
            windows::Win32::Storage::FileSystem::SYMBOLIC_LINK_FLAGS(0)
        };
        // SAFETY: Both buffers remain valid NUL-terminated UTF-16 strings.
        let retry_ok = unsafe {
            CreateSymbolicLinkW(
                PCWSTR(link_wide.as_ptr()),
                PCWSTR(target_wide.as_ptr()),
                legacy_flags,
            )
        };
        if retry_ok {
            return Ok(());
        }
        return Err(io::Error::last_os_error());
    }
    Err(err)
}
