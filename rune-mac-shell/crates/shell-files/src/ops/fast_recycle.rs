//! O(1) direct `$Recycle.Bin` fast recycle with Windows `$I` v2 metadata codec,
//! strict multi-point safety guards, lossless fallback, and `Ctrl+Z` restore (`OP-P1-03`).

use std::collections::HashMap;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::mem::size_of_val;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_MAX_SID_SIZE, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW, GetVolumeInformationW,
    GetVolumeNameForVolumeMountPointW, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::model::RecycledItemRecord;
use crate::model::path_ext::{
    encode_wide_extended_path, strip_extended_prefix, to_extended_win32_path,
};
use crate::win_shell::{is_in_cloud_sync_root, is_online_only_path};

use super::cancel::CancelToken;
use super::transfer::restore_backup_best_effort;

const RECYCLE_INFO_V2_HEADER: u64 = 2;
const RECYCLE_INFO_V2_FIXED_BYTES: usize = 28;
const DRIVE_FIXED: u32 = 3;
const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;
const MAX_SIZE_WALK_ITEMS: usize = 2_048;
const MAX_SIZE_WALK_BUDGET: Duration = Duration::from_millis(40);
const MAX_SIZE_WALK_DEPTH: usize = 64;
const BASE36_CHARS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

static RECYCLE_NAME_SEQ: AtomicU64 = AtomicU64::new(1);

/// Error signaling direct fast recycle is ineligible or failed safely; caller falls back to `IFileOperation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastRecycleFallback {
    pub reason: String,
}

impl FastRecycleFallback {
    fn new(reason: impl Into<String>) -> Self {
        Self { reason: reason.into() }
    }
}

impl fmt::Display for FastRecycleFallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fast recycle fallback required: {}", self.reason)
    }
}

impl Error for FastRecycleFallback {}

/// Decoded Windows Vista/10/11 `$I` version 2 Recycle Bin metadata record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecycleInfoV2 {
    pub original_size: i64,
    pub deleted_filetime: i64,
    pub original_path: PathBuf,
}

/// Encodes [`RecycleInfoV2`] into Windows `$I` v2 binary layout (header `2u64`, size `i64`,
/// FILETIME `i64`, UTF-16 char count incl. NUL `u32`, NUL-terminated UTF-16LE display path).
pub fn encode_recycle_info_v2(info: &RecycleInfoV2) -> io::Result<Vec<u8>> {
    let display = strip_extended_prefix(&info.original_path);
    let mut wide: Vec<u16> = display.as_os_str().encode_wide().collect();
    if wide.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "recycle metadata path cannot be empty"));
    }
    if wide.last().copied() != Some(0) {
        wide.push(0);
    }
    let char_len = u32::try_from(wide.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "recycle metadata path exceeds u32 length"))?;

    let mut out = Vec::with_capacity(RECYCLE_INFO_V2_FIXED_BYTES + wide.len() * 2);
    out.extend_from_slice(&RECYCLE_INFO_V2_HEADER.to_le_bytes());
    out.extend_from_slice(&info.original_size.to_le_bytes());
    out.extend_from_slice(&info.deleted_filetime.to_le_bytes());
    out.extend_from_slice(&char_len.to_le_bytes());
    for unit in wide {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(out)
}

/// Decodes a Windows `$I` v2 binary buffer into [`RecycleInfoV2`].
pub fn decode_recycle_info_v2(bytes: &[u8]) -> io::Result<RecycleInfoV2> {
    if bytes.len() < RECYCLE_INFO_V2_FIXED_BYTES + 2 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "recycle $I buffer too short"));
    }
    let header = u64::from_le_bytes(bytes[0..8].try_into().unwrap_or([0; 8]));
    if header != RECYCLE_INFO_V2_HEADER {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unsupported recycle $I version: {header}")));
    }
    let original_size = i64::from_le_bytes(bytes[8..16].try_into().unwrap_or([0; 8]));
    let deleted_filetime = i64::from_le_bytes(bytes[16..24].try_into().unwrap_or([0; 8]));
    let char_len = u32::from_le_bytes(bytes[24..28].try_into().unwrap_or([0; 4])) as usize;
    if char_len == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "recycle $I v2 path length is zero"));
    }
    let needed = RECYCLE_INFO_V2_FIXED_BYTES
        .checked_add(char_len.saturating_mul(2))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "recycle $I length overflow"))?;
    if bytes.len() < needed {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "recycle $I v2 buffer truncated"));
    }

    let mut wide = Vec::with_capacity(char_len);
    for &chunk in bytes[RECYCLE_INFO_V2_FIXED_BYTES..needed].as_chunks::<2>().0 {
        wide.push(u16::from_le_bytes(chunk));
    }
    if wide.last().copied() != Some(0) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "recycle $I v2 path missing NUL terminator"));
    }
    wide.pop();
    Ok(RecycleInfoV2 {
        original_size,
        deleted_filetime,
        original_path: PathBuf::from(OsString::from_wide(&wide)),
    })
}

/// Returns `true` if `path` satisfies all strict safety guards for O(1) direct `$Recycle.Bin` move.
#[must_use]
pub fn can_use_fast_recycle(path: &Path) -> bool {
    probe_fast_recycle_eligibility(path).is_ok()
}

/// Verifies every safety invariant for direct `$Recycle.Bin` recycling and returns the validated
/// per-user recycle bin directory (`X:\$Recycle.Bin\<SID>`) on success.
pub fn probe_fast_recycle_eligibility(path: &Path) -> Result<PathBuf, FastRecycleFallback> {
    let mut cache = HashMap::new();
    probe_item_eligibility_cached(path, &mut cache)
}

fn probe_volume_recycle_bin(drive_root: &str) -> Result<PathBuf, FastRecycleFallback> {
    if !is_fixed_ntfs_drive(drive_root) {
        return Err(FastRecycleFallback::new("volume is not a fixed NTFS drive"));
    }
    if is_recycle_disabled_by_policy(drive_root) {
        return Err(FastRecycleFallback::new("recycle bin disabled by Windows policy"));
    }

    let current_user = query_current_user_sid()?;
    let bin_dir = PathBuf::from(drive_root).join("$Recycle.Bin").join(&current_user.sid_string);
    let bin_meta = fs::symlink_metadata(to_extended_win32_path(&bin_dir))
        .map_err(|_| FastRecycleFallback::new("user $Recycle.Bin directory does not exist"))?;
    if !bin_meta.is_dir() {
        return Err(FastRecycleFallback::new("user $Recycle.Bin entry is not a directory"));
    }
    if !directory_owned_by_sid(&bin_dir, current_user.sid_ptr()) {
        return Err(FastRecycleFallback::new("user $Recycle.Bin is not owned by current user SID"));
    }
    verify_existing_metadata_are_v2(&bin_dir)?;
    Ok(bin_dir)
}

fn probe_item_eligibility_cached(
    path: &Path,
    volume_cache: &mut HashMap<String, Result<PathBuf, FastRecycleFallback>>,
) -> Result<PathBuf, FastRecycleFallback> {
    let clean = strip_extended_prefix(path);
    let meta = fs::symlink_metadata(to_extended_win32_path(path))
        .map_err(|e| FastRecycleFallback::new(format!("metadata probe failed: {e}")))?;
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return Err(FastRecycleFallback::new("reparse points fall back to shell recycle"));
    }

    let drive_root = extract_local_drive_root(&clean)
        .ok_or_else(|| FastRecycleFallback::new("not a local drive path"))?;
    if is_in_cloud_sync_root(&clean) || is_online_only_path(&clean) {
        return Err(FastRecycleFallback::new("cloud sync root or online-only placeholder excluded"));
    }

    let clean_lower = clean.to_string_lossy().to_ascii_lowercase();
    let bin_root_lower = format!("{}$recycle.bin", drive_root.to_ascii_lowercase());
    if clean_lower.starts_with(&bin_root_lower) {
        return Err(FastRecycleFallback::new("source is already inside $Recycle.Bin"));
    }

    volume_cache
        .entry(drive_root.clone())
        .or_insert_with(|| probe_volume_recycle_bin(&drive_root))
        .clone()
}

/// Moves a single eligible file or folder directly into `$Recycle.Bin\<SID>` in O(1) time.
pub fn fast_recycle_item(path: &Path, cancel: &CancelToken) -> Result<RecycledItemRecord, FastRecycleFallback> {
    if cancel.is_cancelled() {
        return Err(FastRecycleFallback::new("cancelled before fast recycle"));
    }
    let bin_dir = probe_fast_recycle_eligibility(path)?;
    fast_recycle_into_bin_dir(path, &bin_dir, cancel)
}

/// Batch helper attempting fast recycling for each item; caches per-volume eligibility once per
/// volume, stops on first fallback, and returns remaining items.
pub fn fast_recycle_items(
    paths: &[PathBuf],
    cancel: &CancelToken,
) -> (Vec<RecycledItemRecord>, Vec<PathBuf>, Option<FastRecycleFallback>) {
    let mut completed = Vec::with_capacity(paths.len());
    let mut volume_cache: HashMap<String, Result<PathBuf, FastRecycleFallback>> = HashMap::new();
    for (idx, path) in paths.iter().enumerate() {
        if cancel.is_cancelled() {
            return (completed, paths[idx..].to_vec(), Some(FastRecycleFallback::new("cancelled")));
        }
        let bin_dir = match probe_item_eligibility_cached(path, &mut volume_cache) {
            Ok(dir) => dir,
            Err(fb) => return (completed, paths[idx..].to_vec(), Some(fb)),
        };
        match fast_recycle_into_bin_dir(path, &bin_dir, cancel) {
            Ok(rec) => completed.push(rec),
            Err(fb) => return (completed, paths[idx..].to_vec(), Some(fb)),
        }
    }
    (completed, Vec::new(), None)
}

fn fast_recycle_into_bin_dir(
    path: &Path,
    bin_dir: &Path,
    cancel: &CancelToken,
) -> Result<RecycledItemRecord, FastRecycleFallback> {
    let clean_orig = strip_extended_prefix(path);
    let size = compute_bounded_item_size(path, cancel)?;
    let (meta_path, data_path) = allocate_recycle_pair(bin_dir, &clean_orig)?;

    let encoded = encode_recycle_info_v2(&RecycleInfoV2 {
        original_size: i64::try_from(size).unwrap_or(i64::MAX),
        deleted_filetime: current_windows_filetime(),
        original_path: clean_orig.clone(),
    })
    .map_err(|e| FastRecycleFallback::new(format!("encode $I v2 failed: {e}")))?;

    write_meta_atomically(&meta_path, &encoded)?;
    if let Err(err) = move_file_ex_o1(path, &data_path) {
        if let Err(rm_err) = fs::remove_file(to_extended_win32_path(&meta_path)) {
            eprintln!("[shell-files::fast_recycle] cleanup $I {} failed: {rm_err}", meta_path.display());
        }
        return Err(FastRecycleFallback::new(format!("MoveFileExW failed: {err}")));
    }

    Ok(RecycledItemRecord {
        original: clean_orig,
        recycled_data: data_path,
        recycled_meta: Some(meta_path),
    })
}

/// Restores a previously recycled item from `$Recycle.Bin` back to its original path (`OP-P1-03`).
pub fn restore_recycled_item(record: &RecycledItemRecord) -> io::Result<()> {
    if fs::symlink_metadata(to_extended_win32_path(&record.recycled_data)).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("recycled item no longer exists: {}", record.recycled_data.display()),
        ));
    }
    if fs::symlink_metadata(to_extended_win32_path(&record.original)).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("destination already exists: {}", record.original.display()),
        ));
    }
    if let Some(parent) = record.original.parent() {
        fs::create_dir_all(to_extended_win32_path(parent))?;
    }
    restore_backup_best_effort(&record.recycled_data, &record.original)?;

    if let Some(meta_path) = &record.recycled_meta
        && let Err(err) = fs::remove_file(to_extended_win32_path(meta_path))
        && err.kind() != io::ErrorKind::NotFound
    {
        eprintln!("[shell-files::fast_recycle] remove $I {} after restore: {err}", meta_path.display());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Internal Win32 / SID / Policy / Allocation helpers
// ---------------------------------------------------------------------------

#[repr(C)]
struct UserSidBuffer {
    user: TOKEN_USER,
    storage: [u8; SECURITY_MAX_SID_SIZE as usize],
}

struct CurrentUserSid {
    info: UserSidBuffer,
    sid_string: String,
}

impl CurrentUserSid {
    fn sid_ptr(&self) -> PSID {
        self.info.user.User.Sid
    }
}

struct OwnedLocalSid(PWSTR);
impl Drop for OwnedLocalSid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Allocated by `ConvertSidToStringSidW` and freed once via `LocalFree`.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0.cast())));
            }
        }
    }
}

struct OwnedSecurityDescriptor(PSECURITY_DESCRIPTOR);
impl Drop for OwnedSecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Allocated by `GetNamedSecurityInfoW` and freed once via `LocalFree`.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

fn query_current_user_sid() -> Result<CurrentUserSid, FastRecycleFallback> {
    let mut info = UserSidBuffer {
        user: TOKEN_USER::default(),
        storage: [0u8; SECURITY_MAX_SID_SIZE as usize],
    };
    // Windows 8+ `GetCurrentProcessToken()` inline pseudo-handle `((HANDLE)(LONG_PTR)-4)`.
    let current_process_token = HANDLE((-4isize) as *mut std::ffi::c_void);
    let mut needed = 0u32;
    // SAFETY: `current_process_token` is the documented Win32 pseudo-handle (no close needed).
    unsafe {
        GetTokenInformation(
            current_process_token,
            TokenUser,
            Some(std::ptr::from_mut(&mut info).cast()),
            size_of_val(&info) as u32,
            &mut needed,
        )
    }
    .map_err(|e| FastRecycleFallback::new(format!("GetTokenInformation failed: {e}")))?;

    let mut sid_pwstr = PWSTR::null();
    // SAFETY: `info.user.User.Sid` points into `info.storage`.
    unsafe { ConvertSidToStringSidW(info.user.User.Sid, &mut sid_pwstr) }
        .map_err(|e| FastRecycleFallback::new(format!("ConvertSidToStringSidW failed: {e}")))?;
    let guard = OwnedLocalSid(sid_pwstr);
    // SAFETY: `guard.0` is a valid NUL-terminated UTF-16 string allocated by Windows.
    let sid_string = unsafe { guard.0.to_string() }
        .map_err(|e| FastRecycleFallback::new(format!("SID UTF-16 decode failed: {e}")))?;
    Ok(CurrentUserSid { info, sid_string })
}

fn directory_owned_by_sid(dir: &Path, expected_sid: PSID) -> bool {
    let wide = encode_wide_extended_path(dir);
    let mut owner_sid = PSID::default();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `wide` is NUL-terminated UTF-16; output pointers are valid stack locals.
    let status = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(wide.as_ptr()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner_sid),
            None,
            None,
            None,
            &mut sd,
        )
    };
    let _sd_guard = OwnedSecurityDescriptor(sd);
    if status.0 != 0 || owner_sid.is_invalid() {
        return false;
    }
    // SAFETY: Both `owner_sid` (backed by `_sd_guard`) and `expected_sid` are valid SIDs.
    unsafe { EqualSid(owner_sid, expected_sid).is_ok() }
}

fn extract_local_drive_root(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy();
    let b = raw.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
        .then(|| format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
}

fn is_fixed_ntfs_drive(drive_root: &str) -> bool {
    let wide_root: Vec<u16> = drive_root.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide_root` is NUL-terminated UTF-16 (`X:\`).
    if unsafe { GetDriveTypeW(PCWSTR(wide_root.as_ptr())) } != DRIVE_FIXED {
        return false;
    }
    let mut fs_name = [0u16; 32];
    // SAFETY: `wide_root` is NUL-terminated UTF-16 and `fs_name` is writable stack storage.
    if unsafe { GetVolumeInformationW(PCWSTR(wide_root.as_ptr()), None, None, None, None, Some(&mut fs_name)) }.is_err() {
        return false;
    }
    let nul = fs_name.iter().position(|&c| c == 0).unwrap_or(fs_name.len());
    String::from_utf16_lossy(&fs_name[..nul]).eq_ignore_ascii_case("NTFS")
}

fn is_recycle_disabled_by_policy(drive_root: &str) -> bool {
    let policy_subkey = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    for hive in [windows_registry::CURRENT_USER, windows_registry::LOCAL_MACHINE] {
        if let Ok(key) = hive.open(policy_subkey)
            && key.get_u32("NoRecycleFiles").ok().is_some_and(|v| v != 0)
        {
            return true;
        }
    }
    if let Some(vol_guid) = query_volume_guid(drive_root) {
        let subkey = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{vol_guid}");
        if let Ok(key) = windows_registry::CURRENT_USER.open(&subkey)
            && key.get_u32("NukeOnDelete").ok().is_some_and(|v| v != 0)
        {
            return true;
        }
    }
    false
}

fn query_volume_guid(drive_root: &str) -> Option<String> {
    let wide_root: Vec<u16> = drive_root.encode_utf16().chain(std::iter::once(0)).collect();
    let mut vol_name = [0u16; 64];
    // SAFETY: `wide_root` is NUL-terminated UTF-16 and `vol_name` is writable stack storage.
    unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(wide_root.as_ptr()), &mut vol_name) }.ok()?;
    let nul = vol_name.iter().position(|&c| c == 0).unwrap_or(vol_name.len());
    let full = String::from_utf16_lossy(&vol_name[..nul]);
    let (start, end) = (full.find('{')?, full.find('}')?);
    (end > start).then(|| full[start..=end].to_string())
}

fn verify_existing_metadata_are_v2(bin_dir: &Path) -> Result<(), FastRecycleFallback> {
    let entries = fs::read_dir(to_extended_win32_path(bin_dir))
        .map_err(|e| FastRecycleFallback::new(format!("read $Recycle.Bin failed: {e}")))?;
    let mut checked = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("$I") && !name.starts_with("$i") {
            continue;
        }
        let Ok(mut file) = fs::File::open(entry.path()) else { continue };
        let mut hdr = [0u8; 8];
        if io::Read::read_exact(&mut file, &mut hdr).is_ok() {
            let ver = u64::from_le_bytes(hdr);
            if ver != RECYCLE_INFO_V2_HEADER {
                return Err(FastRecycleFallback::new(format!("existing $I uses non-v2 format ({ver})")));
            }
            checked += 1;
            if checked >= 16 {
                break;
            }
        }
    }
    Ok(())
}

fn compute_bounded_item_size(path: &Path, cancel: &CancelToken) -> Result<u64, FastRecycleFallback> {
    let root = to_extended_win32_path(path);
    let meta = fs::symlink_metadata(&root).map_err(|e| FastRecycleFallback::new(format!("stat failed: {e}")))?;
    if !meta.is_dir() {
        return Ok(meta.len());
    }
    let started = Instant::now();
    let mut total = 0u64;
    let mut visited = 0usize;
    let mut stack = vec![(root, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(FastRecycleFallback::new("cancelled during size calculation"));
        }
        if started.elapsed() >= MAX_SIZE_WALK_BUDGET {
            return Ok(total);
        }
        let Ok(iter) = fs::read_dir(&dir) else { continue };
        for entry in iter.flatten() {
            visited += 1;
            if visited > MAX_SIZE_WALK_ITEMS
                || (visited.is_multiple_of(64) && started.elapsed() >= MAX_SIZE_WALK_BUDGET)
            {
                return Ok(total);
            }
            let child = entry.path();
            let Ok(m) = fs::symlink_metadata(&child) else { continue };
            if m.is_dir() && (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0 {
                if depth < MAX_SIZE_WALK_DEPTH {
                    stack.push((child, depth + 1));
                }
            } else {
                total = total.saturating_add(m.len());
            }
        }
    }
    Ok(total)
}

fn allocate_recycle_pair(bin_dir: &Path, original: &Path) -> Result<(PathBuf, PathBuf), FastRecycleFallback> {
    let ext_suffix = original
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 32)
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let pid = u64::from(std::process::id());
    for _ in 0..64 {
        let seq = RECYCLE_NAME_SEQ.fetch_add(1, Ordering::Relaxed);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::from(d.subsec_nanos()));
        let code = encode_base36_6(seq ^ (pid << 17) ^ (now << 7));
        let meta = bin_dir.join(format!("$I{code}{ext_suffix}"));
        let data = bin_dir.join(format!("$R{code}{ext_suffix}"));
        if fs::symlink_metadata(to_extended_win32_path(&meta)).is_err()
            && fs::symlink_metadata(to_extended_win32_path(&data)).is_err()
        {
            return Ok((meta, data));
        }
    }
    Err(FastRecycleFallback::new("failed to allocate unique $I/$R pair"))
}

fn encode_base36_6(mut val: u64) -> String {
    let mut out = [b'0'; 6];
    for slot in out.iter_mut().rev() {
        *slot = BASE36_CHARS[(val % 36) as usize];
        val /= 36;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_meta_atomically(meta_path: &Path, bytes: &[u8]) -> Result<(), FastRecycleFallback> {
    let parent = meta_path.parent().ok_or_else(|| FastRecycleFallback::new("invalid $I parent"))?;
    let seq = RECYCLE_NAME_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".nanofiles-meta-{}-{seq}.tmp", std::process::id()));
    let tmp_io = to_extended_win32_path(&tmp_path);

    let write_res: io::Result<()> = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp_io)?;
        f.write_all(bytes)?;
        f.flush()
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_io);
        return Err(FastRecycleFallback::new(format!("write temp $I failed: {err}")));
    }
    if let Err(err) = fs::rename(&tmp_io, to_extended_win32_path(meta_path)) {
        let _ = fs::remove_file(&tmp_io);
        return Err(FastRecycleFallback::new(format!("commit $I rename failed: {err}")));
    }
    Ok(())
}

fn move_file_ex_o1(src: &Path, dst: &Path) -> io::Result<()> {
    let src_wide = encode_wide_extended_path(src);
    let dst_wide = encode_wide_extended_path(dst);
    // SAFETY: Both `src_wide` and `dst_wide` are NUL-terminated UTF-16 extended Win32 paths.
    unsafe { MoveFileExW(PCWSTR(src_wide.as_ptr()), PCWSTR(dst_wide.as_ptr()), MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| io::Error::from_raw_os_error(((e.code().0 as u32) & 0xFFFF) as i32))
}

fn current_windows_filetime() -> i64 {
    let unix_100ns = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0u64, |d| {
        d.as_secs().saturating_mul(10_000_000).saturating_add(u64::from(d.subsec_nanos() / 100))
    });
    i64::try_from(unix_100ns.saturating_add(WINDOWS_TO_UNIX_EPOCH_SECS * 10_000_000)).unwrap_or(i64::MAX)
}
