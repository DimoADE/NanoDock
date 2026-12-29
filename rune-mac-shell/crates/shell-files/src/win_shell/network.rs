//! Windows Network Neighborhood (`FOLDERID_NetworkFolder`), WNet connected/remembered shares,
//! and UNC server share enumeration (`NetShareEnum` + `WNetOpenEnumW` + Shell `IEnumShellItems`).

use std::collections::HashSet;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, HANDLE};
use windows::Win32::NetworkManagement::NetManagement::{
    MAX_PREFERRED_LENGTH, NERR_Success, NetApiBufferFree,
};
use windows::Win32::NetworkManagement::WNet::{
    NETRESOURCEW, RESOURCE_CONNECTED, RESOURCE_GLOBALNET, RESOURCE_REMEMBERED, RESOURCETYPE_DISK,
    WNET_OPEN_ENUM_USAGE, WNetCloseEnum, WNetEnumResourceW, WNetOpenEnumW,
};
use windows::Win32::Storage::FileSystem::{NetShareEnum, SHARE_INFO_1};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_NetworkFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_NORMALDISPLAY,
};
use windows::core::{PCWSTR, PWSTR};

use crate::fs_listing::{CompiledFilter, sort_entries};
use crate::model::{BrowseLocation, DirSnapshot, FileEntry, FilterSpec, SortSpec, VolumeKind};

use super::volumes::enumerate_volumes;

const MAX_NETWORK_ITEMS: usize = 256;
/// Win32 `lmshare.h` share type constants (`STYPE_DISKTREE`, `STYPE_MASK`, `STYPE_SPECIAL`).
const STYPE_DISKTREE: u32 = 0;
const STYPE_MASK: u32 = 0x0FFF_FFFF;
const STYPE_SPECIAL: u32 = 0x8000_0000;

struct ThreadComGuard(bool);
impl ThreadComGuard {
    fn init_sta() -> Self {
        // SAFETY: Called on a dedicated worker thread; paired with `CoUninitialize` in `Drop`.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}
impl Drop for ThreadComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the successful `CoInitializeEx` on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct OwnedNetApiBuf(*mut u8);
impl Drop for OwnedNetApiBuf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Buffer allocated by `NetShareEnum` and freed once.
            unsafe {
                let _ = NetApiBufferFree(Some(self.0.cast()));
            }
        }
    }
}

struct OwnedWNetEnum(HANDLE);
impl Drop for OwnedWNetEnum {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Valid handle returned by `WNetOpenEnumW`.
            unsafe {
                let _ = WNetCloseEnum(self.0);
            }
        }
    }
}

/// Returns `true` when `path` is a UNC server root (`\\server` or `\\192.168.1.10`) without a
/// share segment, excluding device/extended prefixes (`\\?\...`, `\\.\...`).
#[must_use]
pub fn is_unc_server_root(path: &Path) -> bool {
    unc_server_name(path).is_some()
}

/// Extracts the host/server name from a UNC server root (`\\server` or `\\server\` -> `"server"`).
#[must_use]
pub fn unc_server_name(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy().replace('/', "\\");
    let rest = raw.trim().strip_prefix(r"\\")?;
    if rest.starts_with("?\\") || rest.starts_with(".\\") || rest == "?" || rest == "." {
        return None;
    }
    let trimmed = rest.trim_end_matches('\\');
    if trimmed.is_empty() || trimmed.contains('\\') {
        return None;
    }
    Some(trimmed.to_owned())
}

/// If `path` is a UNC share root (`\\server\share` or `\\server\share\`), returns the parent UNC
/// server path (`\\server`). Returns `None` for deeper paths (`\\server\share\sub`) or local paths.
#[must_use]
pub fn unc_share_parent_server(path: &Path) -> Option<PathBuf> {
    let raw = path.to_string_lossy().replace('/', "\\");
    let rest = raw.trim().strip_prefix(r"\\")?;
    if rest.starts_with("?\\") || rest.starts_with(".\\") {
        return None;
    }
    let parts: Vec<&str> = rest.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.len() == 2 {
        Some(PathBuf::from(format!(r"\\{}", parts[0])))
    } else {
        None
    }
}

/// Computes the parent [`BrowseLocation`] for "Go Up", properly stepping from `\\server\share`
/// up to `\\server` and from `\\server` up to [`BrowseLocation::Network`].
#[must_use]
pub fn parent_browse_location(loc: &BrowseLocation) -> Option<BrowseLocation> {
    match loc {
        BrowseLocation::Home | BrowseLocation::Network => None,
        BrowseLocation::Local(p) => {
            if is_unc_server_root(p) {
                Some(BrowseLocation::Network)
            } else if let Some(server) = unc_share_parent_server(p) {
                Some(BrowseLocation::Local(server))
            } else {
                p.parent().map(|par| BrowseLocation::Local(par.to_path_buf()))
            }
        }
        BrowseLocation::Archive(uri) => Some(uri.parent_location()),
        BrowseLocation::Remote(uri) => uri.parent_uri().map(BrowseLocation::Remote),
        BrowseLocation::Portable(_)
        | BrowseLocation::TagFilter { .. }
        | BrowseLocation::GlobalSearch { .. } => None,
        BrowseLocation::SearchResults { root, .. } => Some(BrowseLocation::Local(root.clone())),
    }
}

/// Enumerates LAN network hosts and mapped/remembered network shares for [`BrowseLocation::Network`].
pub fn enumerate_network_root(
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> io::Result<DirSnapshot> {
    let _com = ThreadComGuard::init_sta();
    let compiled = CompiledFilter::new(filter);
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    collect_shell_network_folder(&compiled, &mut seen, &mut entries);
    collect_wnet_resources(RESOURCE_CONNECTED, None, &compiled, &mut seen, &mut entries);
    collect_wnet_resources(RESOURCE_REMEMBERED, None, &compiled, &mut seen, &mut entries);

    for vol in enumerate_volumes()
        .into_iter()
        .filter(|v| v.kind == VolumeKind::Network)
    {
        push_network_dir_entry(vol.path, vol.label, &compiled, &mut seen, &mut entries);
    }

    sort_entries(&mut entries, sort);
    let total_count = entries.len();
    Ok(DirSnapshot {
        generation,
        location: BrowseLocation::Network,
        entries,
        total_count,
        total_size_bytes: 0,
        is_network_path: true,
        truncated: false,
        is_partial: false,
        is_similar_fallback: false,
    })
}

/// Enumerates SMB / disk shares exposed by a UNC server root (e.g. `\\NAS` or `\\192.168.1.10`).
pub fn enumerate_unc_server_shares(
    server_path: &Path,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> io::Result<DirSnapshot> {
    let Some(server_name) = unc_server_name(server_path) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a UNC server root",
        ));
    };
    super::net_probe::probe_smb_host(&server_name, super::net_probe::DEFAULT_PROBE_TIMEOUT)?;
    let _com = ThreadComGuard::init_sta();
    let compiled = CompiledFilter::new(filter);
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    let canonical_server = format!(r"\\{server_name}");
    collect_net_share_enum(&canonical_server, filter.show_hidden, &compiled, &mut seen, &mut entries);
    if entries.is_empty() {
        collect_wnet_resources(
            RESOURCE_GLOBALNET,
            Some(&canonical_server),
            &compiled,
            &mut seen,
            &mut entries,
        );
    }
    if entries.is_empty() {
        collect_shell_item_children(&canonical_server, &compiled, &mut seen, &mut entries);
    }

    sort_entries(&mut entries, sort);
    let total_count = entries.len();
    Ok(DirSnapshot {
        generation,
        location: BrowseLocation::Local(server_path.to_path_buf()),
        entries,
        total_count,
        total_size_bytes: 0,
        is_network_path: true,
        truncated: false,
        is_partial: false,
        is_similar_fallback: false,
    })
}

fn collect_shell_network_folder(
    compiled: &CompiledFilter,
    seen: &mut HashSet<String>,
    entries: &mut Vec<FileEntry>,
) {
    // SAFETY: STA COM is initialized on the calling worker thread.
    let Ok(net_item): windows::core::Result<IShellItem> =
        (unsafe { SHGetKnownFolderItem(&FOLDERID_NetworkFolder, KF_FLAG_DEFAULT, None) })
    else {
        return;
    };
    collect_enum_from_shell_item(&net_item, compiled, seen, entries);
}

fn collect_shell_item_children(
    parsing_path: &str,
    compiled: &CompiledFilter,
    seen: &mut HashSet<String>,
    entries: &mut Vec<FileEntry>,
) {
    let wide = to_wide_nul(parsing_path);
    // SAFETY: `wide` is NUL-terminated UTF-16 and STA COM is initialized.
    let Ok(item): windows::core::Result<IShellItem> =
        (unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None) })
    else {
        return;
    };
    collect_enum_from_shell_item(&item, compiled, seen, entries);
}

fn collect_enum_from_shell_item(
    parent: &IShellItem,
    compiled: &CompiledFilter,
    seen: &mut HashSet<String>,
    entries: &mut Vec<FileEntry>,
) {
    // SAFETY: Valid COM `IShellItem` on an STA thread.
    let Ok(enumerator): windows::core::Result<IEnumShellItems> =
        (unsafe { parent.BindToHandler(None, &BHID_EnumItems) })
    else {
        return;
    };

    let mut batch: [Option<IShellItem>; 16] = Default::default();
    loop {
        if entries.len() >= MAX_NETWORK_ITEMS {
            break;
        }
        let mut fetched = 0u32;
        // SAFETY: Valid enumerator and output buffer.
        let hr = unsafe { enumerator.Next(&mut batch, Some(&mut fetched)) };
        if hr.is_err() || fetched == 0 {
            break;
        }
        for slot in batch.iter_mut().take(fetched as usize) {
            let Some(child) = slot.take() else {
                continue;
            };
            let parsing = unsafe { child.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) }
                .ok()
                .map(take_com_pwstr)
                .unwrap_or_default();
            if !is_browsable_network_target(&parsing) {
                continue;
            }
            let display = unsafe { child.GetDisplayName(SIGDN_NORMALDISPLAY) }
                .ok()
                .map(take_com_pwstr)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    parsing
                        .trim_start_matches('\\')
                        .rsplit('\\')
                        .next()
                        .unwrap_or(&parsing)
                        .to_owned()
                });
            push_network_dir_entry(PathBuf::from(parsing), display, compiled, seen, entries);
            if entries.len() >= MAX_NETWORK_ITEMS {
                break;
            }
        }
    }
}

fn collect_net_share_enum(
    server_unc: &str,
    show_hidden: bool,
    compiled: &CompiledFilter,
    seen: &mut HashSet<String>,
    entries: &mut Vec<FileEntry>,
) {
    let mut server_wide = to_wide_nul(server_unc);
    let mut buf_ptr: *mut u8 = std::ptr::null_mut();
    let mut entries_read = 0u32;
    let mut total_entries = 0u32;
    let mut resume_handle = 0u32;

    // SAFETY: `server_wide` is NUL-terminated; returned buffer is wrapped in `OwnedNetApiBuf`.
    let status = unsafe {
        NetShareEnum(
            PWSTR(server_wide.as_mut_ptr()),
            1,
            &mut buf_ptr,
            MAX_PREFERRED_LENGTH,
            &mut entries_read,
            &mut total_entries,
            Some(&mut resume_handle),
        )
    };
    let _buf_guard = OwnedNetApiBuf(buf_ptr);
    if status != NERR_Success || buf_ptr.is_null() || entries_read == 0 {
        return;
    }

    // SAFETY: `NetShareEnum(level = 1)` returned `entries_read` valid `SHARE_INFO_1` structs.
    let slice = unsafe {
        std::slice::from_raw_parts(buf_ptr.cast::<SHARE_INFO_1>(), entries_read as usize)
    };
    for info in slice {
        let base_type = info.shi1_type.0 & STYPE_MASK;
        if base_type != STYPE_DISKTREE {
            continue;
        }
        let share_name = pwstr_to_string(info.shi1_netname);
        if share_name.is_empty() {
            continue;
        }
        let is_hidden_share =
            (info.shi1_type.0 & STYPE_SPECIAL) != 0 || share_name.ends_with('$');
        if is_hidden_share && !show_hidden {
            continue;
        }
        let full_path = PathBuf::from(format!(r"{server_unc}\{share_name}"));
        push_network_dir_entry(full_path, share_name, compiled, seen, entries);
        if entries.len() >= MAX_NETWORK_ITEMS {
            break;
        }
    }
}

fn collect_wnet_resources(
    scope: windows::Win32::NetworkManagement::WNet::NET_RESOURCE_SCOPE,
    remote_root: Option<&str>,
    compiled: &CompiledFilter,
    seen: &mut HashSet<String>,
    entries: &mut Vec<FileEntry>,
) {
    let mut remote_wide = remote_root.map(to_wide_nul);
    let mut root_res = NETRESOURCEW::default();
    let root_ptr = if let Some(w) = remote_wide.as_mut() {
        root_res.dwScope = scope;
        root_res.dwType = RESOURCETYPE_DISK;
        root_res.lpRemoteName = PWSTR(w.as_mut_ptr());
        Some(&root_res as *const NETRESOURCEW)
    } else {
        None
    };

    let mut handle = HANDLE::default();
    // SAFETY: `root_ptr` (if any) points to valid `NETRESOURCEW` backed by `remote_wide`.
    let open_err = unsafe {
        WNetOpenEnumW(
            scope,
            RESOURCETYPE_DISK,
            WNET_OPEN_ENUM_USAGE(0),
            root_ptr,
            &mut handle,
        )
    };
    if open_err.0 != 0 || handle.is_invalid() {
        return;
    }
    let _guard = OwnedWNetEnum(handle);

    let mut buf = vec![0u8; 16 * 1024];
    loop {
        if entries.len() >= MAX_NETWORK_ITEMS {
            break;
        }
        let mut count = u32::MAX;
        let mut buf_size = buf.len() as u32;
        // SAFETY: `handle` is open and `buf` holds `buf_size` writable bytes.
        let err = unsafe {
            WNetEnumResourceW(handle, &mut count, buf.as_mut_ptr().cast(), &mut buf_size)
        };
        if err == ERROR_NO_MORE_ITEMS || err.0 != 0 || count == 0 {
            break;
        }
        // SAFETY: `WNetEnumResourceW` wrote `count` `NETRESOURCEW` entries into `buf`.
        let items = unsafe {
            std::slice::from_raw_parts(buf.as_ptr().cast::<NETRESOURCEW>(), count as usize)
        };
        for res in items {
            let remote = pwstr_to_string(res.lpRemoteName);
            let local = pwstr_to_string(res.lpLocalName);
            let path_str = if !remote.is_empty() {
                remote
            } else if !local.is_empty() {
                format!(r"{local}\")
            } else {
                continue;
            };
            if !is_browsable_network_target(&path_str) {
                continue;
            }
            let display = if !local.is_empty() && path_str.starts_with(r"\\") {
                format!(
                    "{} ({local})",
                    path_str.trim_end_matches('\\').rsplit('\\').next().unwrap_or(&path_str)
                )
            } else {
                path_str
                    .trim_matches('\\')
                    .rsplit('\\')
                    .next()
                    .unwrap_or(&path_str)
                    .to_owned()
            };
            push_network_dir_entry(PathBuf::from(path_str), display, compiled, seen, entries);
            if entries.len() >= MAX_NETWORK_ITEMS {
                break;
            }
        }
    }
}

fn is_browsable_network_target(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with(r"\\")
        && !trimmed.starts_with(r"\\?\")
        && !trimmed.starts_with(r"\\.\")
    {
        return !trimmed.trim_start_matches('\\').is_empty();
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn push_network_dir_entry(
    path: PathBuf,
    display_name: String,
    compiled: &CompiledFilter,
    seen: &mut HashSet<String>,
    entries: &mut Vec<FileEntry>,
) {
    let key = path
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    if key.is_empty() || !seen.insert(key) {
        return;
    }
    if !compiled.matches_name_and_ext(&display_name, true) {
        return;
    }
    entries.push(FileEntry::new(
        path,
        display_name,
        true,
        false,
        None,
        0,
        0,
        false,
        false,
        false,
    ));
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn pwstr_to_string(ptr: PWSTR) -> String {
    if ptr.0.is_null() {
        return String::new();
    }
    // SAFETY: `ptr` is a valid NUL-terminated UTF-16 string from Windows APIs.
    unsafe { ptr.to_string() }.unwrap_or_default()
}

fn take_com_pwstr(ptr: PWSTR) -> String {
    if ptr.0.is_null() {
        return String::new();
    }
    // SAFETY: `ptr` is a COM-allocated NUL-terminated UTF-16 string freed via `CoTaskMemFree`.
    let s = unsafe { ptr.to_string() }.unwrap_or_default();
    unsafe {
        CoTaskMemFree(Some(ptr.0.cast()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unc_root_and_parent_location_navigation() {
        assert!(is_unc_server_root(Path::new(r"\\NAS-01")));
        assert!(is_unc_server_root(Path::new(r"\\192.168.1.10\")));
        assert!(!is_unc_server_root(Path::new(r"\\NAS-01\Media")));
        assert!(!is_unc_server_root(Path::new(r"\\?\C:\Users")));
        assert!(!is_unc_server_root(Path::new(r"C:\Users")));

        assert_eq!(
            unc_share_parent_server(Path::new(r"\\NAS-01\Media")),
            Some(PathBuf::from(r"\\NAS-01"))
        );
        assert_eq!(unc_share_parent_server(Path::new(r"\\NAS-01\Media\Photos")), None);

        assert_eq!(
            parent_browse_location(&BrowseLocation::Local(PathBuf::from(r"\\NAS-01"))),
            Some(BrowseLocation::Network)
        );
        assert_eq!(
            parent_browse_location(&BrowseLocation::Local(PathBuf::from(r"\\NAS-01\Media"))),
            Some(BrowseLocation::Local(PathBuf::from(r"\\NAS-01")))
        );
        assert_eq!(parent_browse_location(&BrowseLocation::Network), None);
    }

    #[test]
    fn browsable_network_target_filters_shell_guids_and_accepts_unc() {
        assert!(is_browsable_network_target(r"\\DESKTOP-DEV"));
        assert!(is_browsable_network_target(r"\\192.168.0.2\Public"));
        assert!(is_browsable_network_target(r"Z:\"));
        assert!(!is_browsable_network_target(r"::{208D2C60-3AEA-1069-A2D7-08002B30309D}"));
        assert!(!is_browsable_network_target(r"http://192.168.1.1:8080/"));
    }
}
