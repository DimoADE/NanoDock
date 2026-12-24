//! Unified archive codec dispatch facade and shared atomic-IO / edit-plan / source helpers.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::codecs::{external_probe, rar_codec, sevenz_codec, tar_codec, zip_codec};
use crate::detect::{detect_archive_format, strip_archive_stem};
use crate::encoding::normalize_decoded_path;
use crate::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveIndex, ArchiveResult, ArchiveStats, Codepage,
    CompressFormat, CompressSpec, ConflictPolicy, EditOperation, ExternalCodecStatus, ExtractMode,
    ExtractOptions, ExtractSummary, TestReport,
};
use crate::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use crate::security::{StreamBombGuard, inherit_motw_zone};
use crate::smart_extract::{is_dev_build_entry, is_os_junk_entry};

/// Probes for an optional external `7z.exe` binary.
#[must_use]
pub fn probe_external_7z(override_path: Option<&Path>) -> ExternalCodecStatus {
    external_probe::probe_external_7z(override_path)
}

/// Opens an archive and returns its parsed in-memory [`ArchiveIndex`].
pub fn open_archive(path: &Path, password: Option<&str>, preferred_locale: &str) -> ArchiveResult<ArchiveIndex> {
    open_archive_with_external(path, password, preferred_locale, None)
}

/// Opens an archive with an optional user-configured external `7z.exe` fallback path.
pub fn open_archive_with_external(
    path: &Path,
    password: Option<&str>,
    preferred_locale: &str,
    external_7z_path: Option<&Path>,
) -> ArchiveResult<ArchiveIndex> {
    let format = detect_archive_format(path)
        .ok_or_else(|| ArchiveError::UnsupportedFormat(path.display().to_string()))?;
    match format {
        ArchiveFormat::Zip => zip_codec::open_zip(path, preferred_locale),
        ArchiveFormat::SevenZ => {
            sevenz_codec::open_sevenz_with_external(path, password, external_7z_path)
        }
        ArchiveFormat::Rar => {
            rar_codec::open_rar_with_external(path, password, preferred_locale, external_7z_path)
        }
        _ => tar_codec::open_tar_or_stream(path, format, preferred_locale),
    }
}

/// Reads a single archive entry into memory bounded by `max_bytes` (for Quick Look preview).
pub fn read_entry_bytes(
    path: &Path,
    entry_path: &str,
    codepage: Codepage,
    password: Option<&str>,
    max_bytes: usize,
) -> ArchiveResult<Vec<u8>> {
    let format = detect_archive_format(path)
        .ok_or_else(|| ArchiveError::UnsupportedFormat(path.display().to_string()))?;
    match format {
        ArchiveFormat::Zip => zip_codec::read_zip_entry_bytes(path, entry_path, codepage, password, max_bytes),
        ArchiveFormat::SevenZ => sevenz_codec::read_sevenz_entry_bytes(path, entry_path, password, max_bytes),
        ArchiveFormat::Rar => rar_codec::read_rar_entry_bytes(path, entry_path, max_bytes),
        _ => tar_codec::read_tar_or_stream_bytes(path, format, entry_path, max_bytes),
    }
}

/// Extracts an archive according to `options` with 4-layer security, progress, pause, and cancel.
pub fn extract_archive(
    path: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    let format = detect_archive_format(path)
        .ok_or_else(|| ArchiveError::UnsupportedFormat(path.display().to_string()))?;
    match format {
        ArchiveFormat::Zip => zip_codec::extract_zip(path, options, cancel, pause, progress),
        ArchiveFormat::SevenZ => sevenz_codec::extract_sevenz(path, options, cancel, pause, progress),
        ArchiveFormat::Rar => rar_codec::extract_rar(path, options, cancel, pause, progress),
        _ => tar_codec::extract_tar_or_stream(path, format, options, cancel, pause, progress),
    }
}

/// Creates a new archive (single file or split volumes) from `spec`.
pub fn create_archive(
    spec: &CompressSpec,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<Vec<PathBuf>> {
    match spec.format {
        CompressFormat::Zip => zip_codec::create_zip(spec, cancel, pause, progress),
        CompressFormat::SevenZ => sevenz_codec::create_sevenz(spec, cancel, pause, progress),
        CompressFormat::Tar | CompressFormat::TarGz | CompressFormat::TarXz => {
            tar_codec::create_tar_or_stream(spec, cancel, pause, progress)
        }
    }
}

/// Applies atomic in-place add/delete/rename/mkdir/update/comment operations to an existing archive.
pub fn edit_archive_in_place(
    path: &Path,
    ops: &[EditOperation],
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let format = detect_archive_format(path)
        .ok_or_else(|| ArchiveError::UnsupportedFormat(path.display().to_string()))?;
    match format {
        ArchiveFormat::Zip => zip_codec::edit_zip_in_place(path, ops, password, cancel, pause, progress),
        ArchiveFormat::SevenZ => sevenz_codec::edit_sevenz_in_place(path, ops, password, cancel, pause, progress),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarXz => {
            tar_codec::edit_tar_in_place(path, format, ops, cancel, pause, progress)
        }
        _ => Err(ArchiveError::UnsupportedFormat(format!("{} does not support in-place editing", format.badge()))),
    }
}

/// Verifies archive integrity by streaming all entries to discard and checking CRCs/auth tags.
pub fn test_archive(
    path: &Path,
    password: Option<&str>,
    external_7z_path: Option<&Path>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<TestReport> {
    let format = detect_archive_format(path)
        .ok_or_else(|| ArchiveError::UnsupportedFormat(path.display().to_string()))?;
    match format {
        ArchiveFormat::Zip => zip_codec::test_zip(path, password, cancel, pause, progress),
        ArchiveFormat::SevenZ => {
            sevenz_codec::test_sevenz(path, password, external_7z_path, cancel, pause, progress)
        }
        ArchiveFormat::Rar => rar_codec::test_rar(path, password, external_7z_path, cancel, pause, progress),
        _ => tar_codec::test_tar_or_stream(path, format, cancel, pause, progress),
    }
}

/// Converts an existing archive into a new format via an isolated staging directory.
pub fn convert_archive(
    source_path: &Path,
    target_spec: &CompressSpec,
    source_password: Option<&str>,
    source_codepage: Codepage,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<Vec<PathBuf>> {
    let staging_parent = target_spec
        .output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(std::env::temp_dir, Path::to_path_buf);
    let staging_dir = staging_parent.join(format!(
        ".nanoarchive-convert-{}-{}-{}",
        std::process::id(),
        strip_archive_stem(source_path),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    fs::create_dir_all(&staging_dir)?;

    let extract_opts = ExtractOptions {
        mode: ExtractMode::Here, dest_parent: staging_dir.clone(),
        conflict_policy: ConflictPolicy::OverwriteAll, codepage: source_codepage,
        password: source_password.map(str::to_string), selected_entries: None, strip_prefix: None,
        ignore_os_junk: target_spec.exclude_os_junk, zip_bomb_guard: true,
        inherit_motw_zone: false, external_7z_path: None,
    };
    if let Err(err) = extract_archive(source_path, &extract_opts, cancel, pause, progress) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }
    let mut staged_sources: Vec<PathBuf> =
        fs::read_dir(&staging_dir)?.filter_map(Result::ok).map(|e| e.path()).collect();
    staged_sources.sort();

    let mut recompress = target_spec.clone();
    recompress.sources = staged_sources;
    let res = create_archive(&recompress, cancel, pause, progress);
    let _ = fs::remove_dir_all(&staging_dir);
    res
}

// ---------------------------------------------------------------------------
// Shared internal codec helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct SourceInput {
    pub disk_path: PathBuf,
    pub archive_path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

pub(crate) struct ParsedEditPlan {
    pub deleted: BTreeSet<String>,
    pub renamed: BTreeMap<String, String>,
    pub updated: BTreeMap<String, PathBuf>,
    pub added_dirs: Vec<String>,
    pub added_inputs: Vec<SourceInput>,
    pub new_comment: Option<String>,
    /// Precomputed `"{deleted}/"` prefixes so subtree checks allocate nothing per entry.
    deleted_prefixes: Vec<String>,
    /// Precomputed `("{old}/", "{new}/")` pairs for subtree renames.
    renamed_prefixes: Vec<(String, String)>,
}

impl ParsedEditPlan {
    pub fn from_ops(ops: &[EditOperation]) -> ArchiveResult<Self> {
        let mut plan = Self {
            deleted: BTreeSet::new(), renamed: BTreeMap::new(), updated: BTreeMap::new(),
            added_dirs: Vec::new(), added_inputs: Vec::new(), new_comment: None,
            deleted_prefixes: Vec::new(), renamed_prefixes: Vec::new(),
        };
        for op in ops {
            match op {
                EditOperation::DeleteEntries { entry_paths } => {
                    plan.deleted.extend(entry_paths.iter().map(|p| normalize_decoded_path(p)));
                }
                EditOperation::RenameEntry { old_path, new_path } => {
                    plan.renamed.insert(normalize_decoded_path(old_path), normalize_decoded_path(new_path));
                }
                EditOperation::CreateDirectory { dir_path } => {
                    let norm = normalize_decoded_path(dir_path);
                    if !norm.is_empty() {
                        plan.added_dirs.push(norm);
                    }
                }
                EditOperation::UpdateFileBytes { entry_path, source_file } => {
                    plan.updated.insert(normalize_decoded_path(entry_path), source_file.clone());
                }
                EditOperation::AddFiles { sources, target_dir } => {
                    let prefix = normalize_decoded_path(target_dir);
                    for src in sources {
                        collect_one_input(src, &prefix, false, false, false, &mut plan.added_inputs)?;
                    }
                }
                EditOperation::SetComment { comment } => plan.new_comment = Some(comment.clone()),
            }
        }
        plan.deleted_prefixes = plan.deleted.iter().map(|d| format!("{d}/")).collect();
        plan.renamed_prefixes = plan
            .renamed
            .iter()
            .map(|(old, new)| (format!("{old}/"), format!("{new}/")))
            .collect();
        Ok(plan)
    }

    pub fn is_deleted(&self, norm: &str) -> bool {
        self.deleted.contains(norm)
            || self.deleted_prefixes.iter().any(|prefix| norm.starts_with(prefix))
    }

    pub fn resolve_rename(&self, norm: &str) -> Option<String> {
        if let Some(exact) = self.renamed.get(norm) {
            return Some(exact.clone());
        }
        self.renamed_prefixes.iter().find_map(|(old_prefix, new_prefix)| {
            norm.strip_prefix(old_prefix)
                .map(|rest| format!("{new_prefix}{rest}"))
        })
    }
}

pub(crate) fn collect_source_inputs(spec: &CompressSpec) -> ArchiveResult<Vec<SourceInput>> {
    let mut out = Vec::new();
    for src in &spec.sources {
        collect_one_input(src, "", spec.flatten_roots, spec.exclude_os_junk, spec.exclude_dev_build_dirs, &mut out)?;
    }
    Ok(out)
}

fn collect_one_input(
    path: &Path,
    prefix: &str,
    flatten: bool,
    exclude_os_junk: bool,
    exclude_dev: bool,
    out: &mut Vec<SourceInput>,
) -> ArchiveResult<()> {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return Ok(());
    };
    let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
    if (exclude_os_junk && is_os_junk_entry(&rel)) || (exclude_dev && is_dev_build_entry(&rel)) {
        return Ok(());
    }
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        if !flatten {
            out.push(SourceInput { disk_path: path.to_path_buf(), archive_path: rel.clone(), is_dir: true, size_bytes: 0 });
        }
        let mut children: Vec<PathBuf> = fs::read_dir(path)?.filter_map(Result::ok).map(|e| e.path()).collect();
        children.sort();
        let next_prefix = if flatten { "" } else { &rel };
        for child in children {
            collect_one_input(&child, next_prefix, flatten, exclude_os_junk, exclude_dev, out)?;
        }
    } else {
        out.push(SourceInput {
            disk_path: path.to_path_buf(),
            archive_path: if flatten { name } else { rel },
            is_dir: false,
            size_bytes: meta.len(),
        });
    }
    Ok(())
}

pub(crate) fn should_extract_entry(entry_path: &str, options: &ExtractOptions) -> Option<String> {
    let norm = normalize_decoded_path(entry_path);
    if norm.is_empty() || (options.ignore_os_junk && is_os_junk_entry(&norm)) {
        return None;
    }
    if let Some(selected) = &options.selected_entries
        && !selected.iter().any(|sel| {
            let s = normalize_decoded_path(sel);
            norm == s || is_under_dir_prefix(&norm, &s)
        })
    {
        return None;
    }
    if let Some(prefix) = &options.strip_prefix {
        let p = normalize_decoded_path(prefix);
        if !p.is_empty() {
            return norm
                .strip_prefix(p.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
    }
    Some(norm)
}

/// Zero-allocation `norm.starts_with(&format!("{dir}/"))` check.
#[inline]
fn is_under_dir_prefix(norm: &str, dir: &str) -> bool {
    norm.len() > dir.len()
        && norm.as_bytes()[dir.len()] == b'/'
        && norm.starts_with(dir)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn write_stream_checked(
    archive_path: &Path,
    dst: &Path,
    src: &mut dyn Read,
    buf: &mut [u8],
    do_motw: bool,
    mut quota: Option<&mut StreamBombGuard>,
    entry_compressed_bytes: Option<u64>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
    summary: &mut ExtractSummary,
) -> ArchiveResult<u64> {
    if let Some(guard) = quota.as_deref_mut() {
        guard.begin_entry(entry_compressed_bytes);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out = File::create(dst)?;
    let mut entry_written = 0u64;
    loop {
        if let Err(e) = pause.wait_or_cancel(cancel) {
            drop(out);
            let _ = fs::remove_file(dst);
            return Err(e);
        }
        let n = match src.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(dst);
                return Err(ArchiveError::Io(e));
            }
        };
        if let Some(guard) = quota.as_deref_mut()
            && let Err(alert) = guard.check_and_record(n as u64)
        {
            drop(out);
            let _ = fs::remove_file(dst);
            return Err(ArchiveError::SecurityBlocked(Box::new(alert)));
        }
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = fs::remove_file(dst);
            return Err(ArchiveError::Io(e));
        }
        entry_written = entry_written.saturating_add(n as u64);
        summary.extracted_bytes = summary.extracted_bytes.saturating_add(n as u64);
        progress.add_bytes(n as u64);
    }
    if let Err(e) = out.flush() {
        drop(out);
        let _ = fs::remove_file(dst);
        return Err(ArchiveError::Io(e));
    }
    drop(out);
    if do_motw && inherit_motw_zone(archive_path, dst) {
        summary.motw_tagged_files += 1;
    }
    summary.extracted_files += 1;
    Ok(entry_written)
}

pub(crate) fn compute_stats(
    entries: &[ArchiveEntry],
    archive_file_bytes: u64,
    is_solid: bool,
    has_encrypted_headers: bool,
    volume_count: usize,
) -> ArchiveStats {
    let mut stats = ArchiveStats {
        archive_file_bytes, is_solid, has_encrypted_headers,
        is_multi_volume: volume_count > 1, volume_count: volume_count.max(1),
        ..ArchiveStats::default()
    };
    for e in entries {
        if e.is_dir {
            stats.dir_count += 1;
        } else {
            stats.file_count += 1;
        }
        stats.encrypted_count += usize::from(e.is_encrypted);
        stats.symlink_count += usize::from(e.is_symlink);
        stats.total_uncompressed_bytes = stats.total_uncompressed_bytes.saturating_add(e.size_bytes);
        if let Some(c) = e.compressed_bytes {
            stats.total_compressed_bytes = stats.total_compressed_bytes.saturating_add(c);
        }
    }
    stats
}

pub(crate) fn make_temp_archive_path(archive_path: &Path) -> PathBuf {
    let mut os = archive_path.as_os_str().to_os_string();
    os.push(".nanoarchive.tmp");
    PathBuf::from(os)
}

pub(crate) fn atomic_replace_file(tmp: &Path, dst: &Path) -> ArchiveResult<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        use windows::core::PCWSTR;

        let src_w: Vec<u16> = tmp.as_os_str().encode_wide().chain([0]).collect();
        let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: Both buffers are valid null-terminated UTF-16 paths.
        unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
            .map_err(|e| ArchiveError::Other(format!("atomic file replace failed: {e}")))?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(tmp, dst)?;
        Ok(())
    }
}

pub(crate) fn civil_datetime_to_unix(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second)
}

pub(crate) fn dos_datetime_to_unix(dos_date: u16, dos_time: u16) -> i64 {
    let year = 1980 + i32::from((dos_date >> 9) & 0x7F);
    let month = ((dos_date >> 5) & 0x0F).clamp(1, 12) as u8;
    let day = (dos_date & 0x1F).clamp(1, 31) as u8;
    let hour = ((dos_time >> 11) & 0x1F).min(23) as u8;
    let minute = ((dos_time >> 5) & 0x3F).min(59) as u8;
    let second = ((dos_time & 0x1F) * 2).min(59) as u8;
    civil_datetime_to_unix(year, month, day, hour, minute, second)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TaskKind;
    use crate::security::ZipBombPolicy;

    #[test]
    fn write_stream_checked_aborts_and_deletes_file_on_forged_small_stream_overflow() {
        let dir = std::env::temp_dir().join(format!(
            "nanoarchive-dispatch-quota-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("forged.zip");
        let dst = dir.join("payload.bin");

        // Stream outputs 256 KiB despite an archive compressed size of 512 bytes (512:1 ratio).
        let payload = vec![0u8; 256 * 1024];
        let mut cursor = std::io::Cursor::new(payload);
        let policy = ZipBombPolicy {
            max_total_uncompressed_bytes: 1024 * 1024,
            max_single_file_bytes: 128 * 1024,
            max_expansion_ratio: 100.0,
            ratio_min_uncompressed_bytes: 64 * 1024,
        };
        let mut guard = StreamBombGuard::new(&archive, 512, &dir, policy);
        let cancel = CancelToken::new();
        let pause = PauseFlag::new();
        let mut progress = ProgressReporter::noop(TaskKind::Extract);
        let mut summary = ExtractSummary::default();
        let mut buf = vec![0u8; 16 * 1024];

        let err = write_stream_checked(
            &archive,
            &dst,
            &mut cursor,
            &mut buf,
            false,
            Some(&mut guard),
            Some(512),
            &cancel,
            &pause,
            &mut progress,
            &mut summary,
        )
        .expect_err("forged small stream exceeding quota must be blocked");

        assert!(matches!(err, ArchiveError::SecurityBlocked(_)));
        assert!(!dst.exists(), "partial output file must be deleted on quota abort");
        assert_eq!(summary.extracted_files, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
