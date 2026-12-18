//! Four-layer archive extraction security guards: Zip Slip/ADS, Zip Bomb, Symlink escape, MOTW.

use std::path::{Component, Path, PathBuf};

use crate::model::{ArchiveError, ArchiveIndex, ArchiveResult, SecurityAlert};

/// Uncompressed size threshold (10 GiB) above which extreme expansion ratios trigger a Zip Bomb alert.
pub const ZIP_BOMB_SIZE_THRESHOLD_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Expansion ratio (`uncompressed / compressed`) threshold paired with [`ZIP_BOMB_SIZE_THRESHOLD_BYTES`].
pub const ZIP_BOMB_RATIO_THRESHOLD: f64 = 100.0;

const RESERVED_WIN_DEVICES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const MOTW_EXECUTABLE_EXTS: [&str; 10] = [
    "exe", "bat", "cmd", "ps1", "msi", "vbs", "js", "scr", "com", "dll",
];

/// Sanitizes an archive relative entry path against Zip Slip, UNC, drive prefix, ADS, NUL, and
/// reserved Windows device names.
pub fn sanitize_archive_rel_path(raw: &str) -> ArchiveResult<PathBuf> {
    if raw.contains('\0') {
        return Err(ArchiveError::ZipSlipBlocked(format!(
            "NUL byte in entry path: {raw}"
        )));
    }

    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(ArchiveError::ZipSlipBlocked(format!(
            "absolute or UNC path blocked: {raw}"
        )));
    }

    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ArchiveError::ZipSlipBlocked(
            "empty archive entry path".to_string(),
        ));
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(ArchiveError::ZipSlipBlocked(format!(
            "Windows drive prefix blocked: {raw}"
        )));
    }

    let mut clean = PathBuf::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(ArchiveError::ZipSlipBlocked(format!(
                "parent directory traversal blocked: {raw}"
            )));
        }
        if segment.contains(':') {
            return Err(ArchiveError::ZipSlipBlocked(format!(
                "alternate data stream / colon blocked: {raw}"
            )));
        }
        if is_reserved_windows_device_name(segment) {
            return Err(ArchiveError::ZipSlipBlocked(format!(
                "reserved Windows device name blocked: {raw}"
            )));
        }
        clean.push(segment);
    }

    for comp in clean.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(ArchiveError::ZipSlipBlocked(format!(
                "non-normal path component blocked: {raw}"
            )));
        }
    }

    if clean.as_os_str().is_empty() {
        return Err(ArchiveError::ZipSlipBlocked(format!(
            "archive entry resolves to empty path: {raw}"
        )));
    }
    Ok(clean)
}

/// Resolves a safe extraction target path strictly contained within `dest_dir`.
pub fn resolve_safe_extract_path(dest_dir: &Path, raw: &str) -> ArchiveResult<PathBuf> {
    let rel = sanitize_archive_rel_path(raw)?;
    Ok(dest_dir.join(rel))
}

/// Checks an [`ArchiveIndex`] for Zip Bomb characteristics or insufficient destination disk space.
pub fn check_zip_bomb(index: &ArchiveIndex, dest_dir: &Path) -> Result<(), SecurityAlert> {
    let uncompressed = index.stats.total_uncompressed_bytes;
    let compressed = index
        .stats
        .total_compressed_bytes
        .max(index.stats.archive_file_bytes);
    let ratio = index.stats.expansion_ratio();
    let available = available_disk_space(dest_dir);

    let (unsafe_path_count, symlink_escape_count) = count_path_anomalies(index, dest_dir);

    let is_bomb = uncompressed > ZIP_BOMB_SIZE_THRESHOLD_BYTES && ratio > ZIP_BOMB_RATIO_THRESHOLD;
    let exceeds_disk = available.is_some_and(|free| uncompressed > free);

    if is_bomb || exceeds_disk {
        let reason = if is_bomb {
            format!(
                "Zip Bomb suspected: {uncompressed} uncompressed bytes ({ratio:.1}:1 expansion ratio)"
            )
        } else {
            format!(
                "Uncompressed size ({uncompressed} bytes) exceeds available disk space ({} bytes)",
                available.unwrap_or(0)
            )
        };
        return Err(SecurityAlert {
            archive_path: index.archive_path.clone(),
            compressed_bytes: compressed,
            estimated_uncompressed_bytes: uncompressed,
            expansion_ratio: ratio,
            available_disk_bytes: available,
            unsafe_path_count,
            symlink_escape_count,
            reason,
        });
    }
    Ok(())
}

/// Returns `true` only when a symbolic link target stays strictly within `dest_root`.
#[must_use]
pub fn is_safe_symlink_target(dest_root: &Path, link_parent: &Path, target: &str) -> bool {
    if target.is_empty() || target.contains('\0') {
        return false;
    }
    let normalized = target.replace('\\', "/");
    if normalized.starts_with('/') {
        return false;
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }

    let Ok(rel_parent) = link_parent.strip_prefix(dest_root) else {
        return false;
    };

    let mut stack: Vec<String> = Vec::new();
    for comp in rel_parent.components() {
        match comp {
            Component::Normal(s) => stack.push(s.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return false,
        }
    }

    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if stack.pop().is_none() {
                return false;
            }
            continue;
        }
        if seg.contains(':') {
            return false;
        }
        stack.push(seg.to_string());
    }
    true
}

/// Propagates Windows Mark-of-the-Web (`:Zone.Identifier`) from `archive_path` to `extracted_file`
/// for executable/script extensions. Returns `true` if the zone stream was copied.
pub fn inherit_motw_zone(archive_path: &Path, extracted_file: &Path) -> bool {
    if !is_motw_target_extension(extracted_file) {
        return false;
    }
    copy_zone_identifier_ads(archive_path, extracted_file)
}

/// Returns available free bytes on the volume containing `dest_dir` when supported by the OS.
#[must_use]
pub fn available_disk_space(dest_dir: &Path) -> Option<u64> {
    query_free_disk_bytes(dest_dir)
}

fn is_reserved_windows_device_name(segment: &str) -> bool {
    let trimmed = segment.trim_end_matches([' ', '.']);
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    RESERVED_WIN_DEVICES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

fn is_motw_target_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    MOTW_EXECUTABLE_EXTS
        .iter()
        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
}

fn count_path_anomalies(index: &ArchiveIndex, dest_dir: &Path) -> (usize, usize) {
    let mut unsafe_paths = 0usize;
    let mut symlink_escapes = 0usize;
    for entry in &index.entries {
        match sanitize_archive_rel_path(&entry.path) {
            Ok(rel) => {
                if entry.is_symlink {
                    let full = dest_dir.join(rel);
                    let parent = full.parent().unwrap_or(dest_dir);
                    let target = entry.symlink_target.as_deref().unwrap_or("");
                    if !is_safe_symlink_target(dest_dir, parent, target) {
                        symlink_escapes += 1;
                    }
                }
            }
            Err(_) => unsafe_paths += 1,
        }
    }
    (unsafe_paths, symlink_escape_count_val(symlink_escapes))
}

#[inline]
fn symlink_escape_count_val(n: usize) -> usize {
    n
}

#[cfg(windows)]
fn query_free_disk_bytes(dest_dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    let mut probe = dest_dir.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            return None;
        }
    }
    let wide: Vec<u16> = probe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_available = 0u64;
    // SAFETY: `wide` is a valid null-terminated UTF-16 path and `free_available` is a valid out ptr.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_available),
            None,
            None,
        )
    };
    ok.ok().map(|()| free_available)
}

#[cfg(not(windows))]
fn query_free_disk_bytes(_dest_dir: &Path) -> Option<u64> {
    None
}

#[cfg(windows)]
fn copy_zone_identifier_ads(archive_path: &Path, extracted_file: &Path) -> bool {
    use std::ffi::OsString;
    let mut src_ads = OsString::from(archive_path.as_os_str());
    src_ads.push(":Zone.Identifier");
    let Ok(bytes) = std::fs::read(Path::new(&src_ads)) else {
        return false;
    };
    if bytes.is_empty() {
        return false;
    }
    let mut dst_ads = OsString::from(extracted_file.as_os_str());
    dst_ads.push(":Zone.Identifier");
    std::fs::write(Path::new(&dst_ads), bytes).is_ok()
}

#[cfg(not(windows))]
fn copy_zone_identifier_ads(_archive_path: &Path, _extracted_file: &Path) -> bool {
    false
}
