//! Local fixed NTFS/ReFS volume whitelist and strict GUID path validation for `nanosearch-svc`.
//!
//! Ensures the elevated service never opens arbitrary UNC paths (`\\attacker\share\x`),
//! raw physical disk devices (`\\.\PhysicalDrive0`), path traversal sequences (`..`),
//! or non-fixed volumes.

use std::collections::HashSet;
use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use shell_search::usn::volume::validate_volume_guid_path;
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDriveTypeW, GetVolumeInformationW,
};
use windows::core::PCWSTR;

const DRIVE_FIXED: u32 = 3;
const WHITELIST_REFRESH_TTL: Duration = Duration::from_secs(5);

/// RAII guard closing a `FindFirstVolumeW` enumeration handle on drop.
struct VolumeFindGuard(HANDLE);

impl Drop for VolumeFindGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle was returned by `FindFirstVolumeW` and is owned exclusively here.
            let _ = unsafe { FindVolumeClose(self.0) };
        }
    }
}

/// Strictly validates a client-supplied volume path against
/// `\\?\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` (with at most one optional trailing `\`)
/// and returns the canonical `CreateFileW` device path without trailing `\`.
pub fn validate_strict_volume_guid(input: &str) -> io::Result<String> {
    validate_volume_guid_path(input)
}

/// Normalizes a volume GUID string to a canonical lowercase lookup key (stripping at most one
/// trailing backslash) so with/without trailing `\` and mixed hex casing map to the same entry.
pub fn canonical_volume_key(volume_guid: &str) -> String {
    volume_guid
        .strip_suffix('\\')
        .unwrap_or(volume_guid)
        .to_ascii_lowercase()
}

/// Formats a validated `\\?\Volume{GUID}` string into its canonical whitelist form
/// (`\\?\Volume{<lowercase-hex-guid>}`, no trailing backslash), which itself satisfies
/// [`validate_strict_volume_guid`].
fn canonical_whitelist_entry(validated_path: &str) -> String {
    let mut out = String::with_capacity(validated_path.len());
    out.push_str(r"\\?\Volume{");
    out.push_str(&validated_path[11..].to_ascii_lowercase());
    out
}

/// Enumerates all local fixed (`DRIVE_FIXED`) NTFS/ReFS volume GUIDs directly via Win32
/// `FindFirstVolumeW` / `FindNextVolumeW` / `FindVolumeClose` + `GetDriveTypeW` +
/// `GetVolumeInformationW`.
///
/// Returned entries are canonical `\\?\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`
/// strings (lowercase hex GUID, no trailing backslash).
pub fn enumerate_local_fixed_ntfs_volumes() -> io::Result<HashSet<String>> {
    let mut vol_buf = vec![0u16; 260];
    // SAFETY: `vol_buf` is a writable UTF-16 buffer for `FindFirstVolumeW`.
    let find_handle = match unsafe { FindFirstVolumeW(&mut vol_buf) } {
        Ok(h) => h,
        Err(err) if err.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(HashSet::new()),
        Err(err) => return Err(win_err_to_io(err)),
    };
    let _guard = VolumeFindGuard(find_handle);

    let mut allowed = HashSet::new();
    loop {
        if let Some(canonical_key) = inspect_fixed_ntfs_volume(&vol_buf) {
            allowed.insert(canonical_key);
        }

        vol_buf.fill(0);
        // SAFETY: `find_handle` is active and `vol_buf` is valid for writing.
        match unsafe { FindNextVolumeW(find_handle, &mut vol_buf) } {
            Ok(()) => {}
            Err(err) if err.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
            Err(err) => return Err(win_err_to_io(err)),
        }
    }

    Ok(allowed)
}

fn inspect_fixed_ntfs_volume(vol_buf: &[u16]) -> Option<String> {
    let vol_guid = utf16_cstr_to_string(vol_buf);
    let canonical = validate_strict_volume_guid(&vol_guid).ok()?;

    // SAFETY: `vol_buf` is NUL-terminated UTF-16 as populated by `FindFirstVolumeW`/`FindNextVolumeW`.
    let drive_type = unsafe { GetDriveTypeW(PCWSTR(vol_buf.as_ptr())) };
    if drive_type != DRIVE_FIXED {
        return None;
    }

    let mut fs_buf = [0u16; 64];
    // SAFETY: `vol_buf` is NUL-terminated UTF-16 root path (`\\?\Volume{...}\`); `fs_buf` is writable.
    let info_ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(vol_buf.as_ptr()),
            None,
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
    if !fs_name.eq_ignore_ascii_case("NTFS") && !fs_name.eq_ignore_ascii_case("ReFS") {
        return None;
    }

    Some(canonical_whitelist_entry(&canonical))
}

fn utf16_cstr_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn win_err_to_io(err: windows::core::Error) -> io::Error {
    let code = err.code().0;
    if (code as u32) & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code as u32 & 0xFFFF) as i32)
    } else {
        io::Error::from_raw_os_error(code)
    }
}

struct WhitelistState {
    allowed: HashSet<String>,
    last_refresh: Option<Instant>,
}

/// Thread-safe cache of authorized local fixed NTFS/ReFS volume GUIDs.
pub struct LocalVolumeWhitelist {
    live_refresh: bool,
    state: Mutex<WhitelistState>,
}

impl LocalVolumeWhitelist {
    /// Builds a live whitelist populated from the host's local fixed NTFS/ReFS volumes.
    pub fn new_live() -> Self {
        let (allowed, last_refresh) = match enumerate_local_fixed_ntfs_volumes() {
            Ok(set) => (set, Some(Instant::now())),
            Err(_) => (HashSet::new(), None),
        };
        Self {
            live_refresh: true,
            state: Mutex::new(WhitelistState {
                allowed,
                last_refresh,
            }),
        }
    }

    /// Builds a deterministic static whitelist from explicit volume GUID entries (tests only).
    #[cfg(test)]
    pub fn from_entries<I, S>(entries: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut allowed = HashSet::new();
        for entry in entries {
            if let Ok(canonical) = validate_strict_volume_guid(entry.as_ref()) {
                allowed.insert(canonical_whitelist_entry(&canonical));
            }
        }
        Self {
            live_refresh: false,
            state: Mutex::new(WhitelistState {
                allowed,
                last_refresh: Some(Instant::now()),
            }),
        }
    }

    /// Strictly validates `volume_guid` format and verifies membership in the whitelist,
    /// returning the canonical `CreateFileW` device path (`\\?\Volume{...}` without trailing `\`).
    pub fn authorize_volume(&self, volume_guid: &str) -> io::Result<String> {
        let canonical = validate_strict_volume_guid(volume_guid)?;
        let key = canonical_whitelist_entry(&canonical);

        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.allowed.contains(&key) {
            return Ok(canonical);
        }

        if self.live_refresh {
            let should_refresh = state
                .last_refresh
                .is_none_or(|ts| ts.elapsed() >= WHITELIST_REFRESH_TTL);
            if should_refresh {
                state.last_refresh = Some(Instant::now());
                if let Ok(fresh) = enumerate_local_fixed_ntfs_volumes() {
                    state.allowed = fresh;
                }
                if state.allowed.contains(&key) {
                    return Ok(canonical);
                }
            }
        }

        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("volume is not in local fixed volume whitelist: {canonical}"),
        ))
    }
}
