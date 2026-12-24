//! Four-layer archive extraction security guards: Zip Slip/ADS, Zip Bomb, Symlink escape, MOTW.

use std::path::{Component, Path, PathBuf};

use crate::model::{ArchiveError, ArchiveIndex, ArchiveResult, SecurityAlert};

/// Uncompressed size threshold (10 GiB) above which extreme expansion ratios trigger a Zip Bomb alert.
pub const ZIP_BOMB_SIZE_THRESHOLD_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Expansion ratio (`uncompressed / compressed`) threshold for Zip Bomb detection.
pub const ZIP_BOMB_RATIO_THRESHOLD: f64 = 100.0;
/// Minimum uncompressed bytes (1 MiB) before the expansion-ratio rule activates,
/// preventing false positives on small highly compressible files.
pub const ZIP_BOMB_RATIO_MIN_BYTES: u64 = 1024 * 1024;

/// Configurable policy enforced both pre-extraction and in real time during streaming writes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZipBombPolicy {
    /// Hard upper bound on cumulative uncompressed bytes across an archive extraction.
    pub max_total_uncompressed_bytes: u64,
    /// Hard upper bound on uncompressed bytes written for any single entry.
    pub max_single_file_bytes: u64,
    /// Maximum allowed `uncompressed / compressed` ratio once output reaches
    /// [`Self::ratio_min_uncompressed_bytes`].
    pub max_expansion_ratio: f64,
    /// Minimum uncompressed output bytes before the expansion-ratio check activates.
    pub ratio_min_uncompressed_bytes: u64,
}

impl Default for ZipBombPolicy {
    fn default() -> Self {
        Self {
            max_total_uncompressed_bytes: ZIP_BOMB_SIZE_THRESHOLD_BYTES,
            max_single_file_bytes: ZIP_BOMB_SIZE_THRESHOLD_BYTES,
            max_expansion_ratio: ZIP_BOMB_RATIO_THRESHOLD,
            ratio_min_uncompressed_bytes: ZIP_BOMB_RATIO_MIN_BYTES,
        }
    }
}

/// Real-time streaming Zip Bomb quota tracker enforced on every read/write chunk.
#[derive(Debug, Clone)]
pub struct StreamBombGuard {
    archive_path: PathBuf,
    policy: ZipBombPolicy,
    archive_compressed_bytes: u64,
    available_disk_bytes: Option<u64>,
    total_written_bytes: u64,
    entry_written_bytes: u64,
    entry_compressed_bytes: Option<u64>,
}

impl StreamBombGuard {
    /// Creates a new streaming guard anchored to the real on-disk `archive_compressed_bytes`.
    #[must_use]
    pub fn new(
        archive_path: impl AsRef<Path>,
        archive_compressed_bytes: u64,
        dest_dir: &Path,
        policy: ZipBombPolicy,
    ) -> Self {
        Self {
            archive_path: archive_path.as_ref().to_path_buf(),
            policy,
            archive_compressed_bytes: archive_compressed_bytes.max(1),
            available_disk_bytes: available_disk_space(dest_dir),
            total_written_bytes: 0,
            entry_written_bytes: 0,
            entry_compressed_bytes: None,
        }
    }

    /// Creates a streaming guard using [`ZipBombPolicy::default`].
    #[must_use]
    pub fn with_default_policy(
        archive_path: impl AsRef<Path>,
        archive_compressed_bytes: u64,
        dest_dir: &Path,
    ) -> Self {
        Self::new(
            archive_path,
            archive_compressed_bytes,
            dest_dir,
            ZipBombPolicy::default(),
        )
    }

    /// Resets per-entry counters when starting a new archive entry stream.
    pub fn begin_entry(&mut self, entry_compressed_bytes: Option<u64>) {
        self.entry_written_bytes = 0;
        self.entry_compressed_bytes = entry_compressed_bytes.filter(|&c| c > 0);
    }

    /// Cumulative uncompressed bytes accepted so far across all entries.
    #[must_use]
    pub const fn total_written_bytes(&self) -> u64 {
        self.total_written_bytes
    }

    /// Uncompressed bytes accepted so far for the active entry.
    #[must_use]
    pub const fn entry_written_bytes(&self) -> u64 {
        self.entry_written_bytes
    }

    /// Validates adding `chunk_bytes` against byte quotas, expansion ratio, and disk free space.
    ///
    /// Must be called **before** writing the chunk to disk so offending bytes are never persisted.
    pub fn check_and_record(&mut self, chunk_bytes: u64) -> Result<(), SecurityAlert> {
        let next_entry = self.entry_written_bytes.saturating_add(chunk_bytes);
        let next_total = self.total_written_bytes.saturating_add(chunk_bytes);
        let archive_ratio = next_total as f64 / self.archive_compressed_bytes as f64;

        if next_entry > self.policy.max_single_file_bytes {
            return Err(self.make_alert(
                self.archive_compressed_bytes,
                next_entry,
                archive_ratio,
                format!(
                    "Single-file extraction quota exceeded: {next_entry} bytes > limit {} bytes",
                    self.policy.max_single_file_bytes
                ),
            ));
        }

        if next_total > self.policy.max_total_uncompressed_bytes {
            return Err(self.make_alert(
                self.archive_compressed_bytes,
                next_total,
                archive_ratio,
                format!(
                    "Total extraction quota exceeded: {next_total} bytes > limit {} bytes",
                    self.policy.max_total_uncompressed_bytes
                ),
            ));
        }

        if let Some(free) = self.available_disk_bytes
            && next_total > free
        {
            return Err(self.make_alert(
                self.archive_compressed_bytes,
                next_total,
                archive_ratio,
                format!(
                    "Extracted size ({next_total} bytes) exceeds available disk space ({free} bytes)"
                ),
            ));
        }

        if next_total >= self.policy.ratio_min_uncompressed_bytes
            && archive_ratio > self.policy.max_expansion_ratio
        {
            return Err(self.make_alert(
                self.archive_compressed_bytes,
                next_total,
                archive_ratio,
                format!(
                    "Zip Bomb detected during streaming extraction: {next_total} bytes from {} compressed bytes ({archive_ratio:.1}:1 > {:.1}:1)",
                    self.archive_compressed_bytes, self.policy.max_expansion_ratio
                ),
            ));
        }

        if let Some(entry_comp) = self.entry_compressed_bytes {
            let entry_denom = entry_comp.min(self.archive_compressed_bytes).max(1);
            let entry_ratio = next_entry as f64 / entry_denom as f64;
            if next_entry >= self.policy.ratio_min_uncompressed_bytes
                && entry_ratio > self.policy.max_expansion_ratio
            {
                return Err(self.make_alert(
                    entry_denom,
                    next_entry,
                    entry_ratio,
                    format!(
                        "Zip Bomb detected in entry stream: {next_entry} bytes from {entry_denom} compressed bytes ({entry_ratio:.1}:1 > {:.1}:1)",
                        self.policy.max_expansion_ratio
                    ),
                ));
            }
        }

        self.entry_written_bytes = next_entry;
        self.total_written_bytes = next_total;
        Ok(())
    }

    fn make_alert(
        &self,
        compressed_bytes: u64,
        estimated_uncompressed_bytes: u64,
        expansion_ratio: f64,
        reason: String,
    ) -> SecurityAlert {
        SecurityAlert {
            archive_path: self.archive_path.clone(),
            compressed_bytes,
            estimated_uncompressed_bytes,
            expansion_ratio,
            available_disk_bytes: self.available_disk_bytes,
            unsafe_path_count: 0,
            symlink_escape_count: 0,
            reason,
        }
    }
}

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

/// Checks an [`ArchiveIndex`] for Zip Bomb characteristics or insufficient destination disk space
/// using [`ZipBombPolicy::default`].
pub fn check_zip_bomb(index: &ArchiveIndex, dest_dir: &Path) -> Result<(), SecurityAlert> {
    check_zip_bomb_with_policy(index, dest_dir, ZipBombPolicy::default())
}

/// Checks an [`ArchiveIndex`] against a specific [`ZipBombPolicy`] and destination free disk space.
pub fn check_zip_bomb_with_policy(
    index: &ArchiveIndex,
    dest_dir: &Path,
    policy: ZipBombPolicy,
) -> Result<(), SecurityAlert> {
    let uncompressed = index.stats.total_uncompressed_bytes;
    let compressed = index
        .stats
        .total_compressed_bytes
        .max(index.stats.archive_file_bytes);
    let ratio = index.stats.expansion_ratio();
    let max_entry = index
        .entries
        .iter()
        .map(|e| e.size_bytes)
        .max()
        .unwrap_or(0);
    let available = available_disk_space(dest_dir);

    let (unsafe_path_count, symlink_escape_count) = count_path_anomalies(index, dest_dir);

    let exceeds_single = max_entry > policy.max_single_file_bytes;
    let exceeds_total = uncompressed > policy.max_total_uncompressed_bytes;
    let exceeds_ratio = uncompressed >= policy.ratio_min_uncompressed_bytes
        && ratio > policy.max_expansion_ratio;
    let exceeds_disk = available.is_some_and(|free| uncompressed > free);

    if exceeds_single || exceeds_total || exceeds_ratio || exceeds_disk {
        let reason = if exceeds_ratio {
            format!(
                "Zip Bomb suspected: {uncompressed} uncompressed bytes ({ratio:.1}:1 expansion ratio > {:.1}:1)",
                policy.max_expansion_ratio
            )
        } else if exceeds_single {
            format!(
                "Single entry size ({max_entry} bytes) exceeds extraction limit ({} bytes)",
                policy.max_single_file_bytes
            )
        } else if exceeds_total {
            format!(
                "Total uncompressed size ({uncompressed} bytes) exceeds extraction limit ({} bytes)",
                policy.max_total_uncompressed_bytes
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
