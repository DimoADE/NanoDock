//! Pure-Rust ZIP codec: list (preserving raw bytes & UTF-8 flags), preview, extract, create, test,
//! and atomic Raw-Stream-Copy in-place editing.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use zip::result::ZipError;
use zip::unstable::write::FileOptionsExt;
use zip::write::{FileOptions, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::codecs::dispatch::{
    ParsedEditPlan, SourceInput, atomic_replace_file, civil_datetime_to_unix,
    collect_source_inputs, compute_stats, make_temp_archive_path, should_extract_entry,
    write_stream_checked,
};
use crate::encoding::{
    decode_name_bytes, detect_codepage, extract_infozip_unicode_path, normalize_decoded_path,
    redecode_index,
};
use crate::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveIndex, ArchiveResult, Codepage,
    CompressLevel, CompressSpec, EditOperation, ExtractOptions, ExtractSummary, TestIssue,
    TestReport,
};
use crate::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use crate::security::{
    StreamBombGuard, check_zip_bomb, is_safe_symlink_target, resolve_safe_extract_path,
};
use crate::smart_extract::{ConflictResolution, plan_smart_extract, resolve_conflict_path};
use crate::volumes::{MultiVolumeReader, SplitWriter};

const COPY_BUF_SIZE: usize = 64 * 1024;
const GPBF_UTF8_FLAG: u16 = 1 << 11;

/// Opens a ZIP archive (including split `.zip.001` or `.z01`+`.zip`) and parses its directory index.
pub fn open_zip(path: &Path, preferred_locale: &str) -> ArchiveResult<ArchiveIndex> {
    let (reader, volumes) = MultiVolumeReader::open_discovered(path)?;
    let archive_file_bytes = reader.total_len();
    let mut archive = ZipArchive::new(reader).map_err(map_zip_err)?;
    let comment_bytes = archive.comment().to_vec();
    let comment = (!comment_bytes.is_empty())
        .then(|| String::from_utf8_lossy(&comment_bytes).into_owned());

    let mut entries = Vec::with_capacity(archive.len());
    let mut header_offsets = Vec::with_capacity(archive.len());
    for idx in 0..archive.len() {
        let entry = archive.by_index_raw(idx).map_err(map_zip_err)?;
        header_offsets.push(entry.central_header_start());
        let (raw_name_bytes, name_is_utf8) = match entry
            .extra_data()
            .and_then(extract_infozip_unicode_path)
        {
            Some(u) => (u.into_bytes(), true),
            None => (entry.name_raw().to_vec(), false),
        };
        let modified_unix_secs = entry.last_modified().map_or(0, |dt| {
            civil_datetime_to_unix(i32::from(dt.year()), dt.month(), dt.day(), dt.hour(), dt.minute(), dt.second())
        });
        entries.push(ArchiveEntry {
            index: idx, path: normalize_decoded_path(&String::from_utf8_lossy(&raw_name_bytes)),
            raw_name_bytes, name_is_utf8, is_dir: entry.is_dir(), is_symlink: entry.is_symlink(),
            symlink_target: None, size_bytes: entry.size(), compressed_bytes: Some(entry.compressed_size()),
            modified_unix_secs, is_encrypted: entry.encrypted(), crc32: Some(entry.crc32()),
            method: format!("{:?}", entry.compression()),
        });
    }

    // Buffer central-directory reads so scanning the UTF-8 flag costs ~1 buffered read instead
    // of one raw `seek + read_exact(2)` syscall pair per non-UTF-8 entry.
    let mut raw_reader = std::io::BufReader::with_capacity(64 * 1024, archive.into_inner());
    for (entry, &cd_offset) in entries.iter_mut().zip(&header_offsets) {
        if !entry.name_is_utf8 && read_central_dir_utf8_flag(&mut raw_reader, cd_offset) {
            entry.name_is_utf8 = true;
        }
    }

    let detected_codepage = detect_codepage(&entries, preferred_locale);
    let stats = compute_stats(&entries, archive_file_bytes, false, false, volumes.len());
    let mut index = ArchiveIndex {
        archive_path: path.to_path_buf(),
        format: ArchiveFormat::Zip,
        detected_codepage,
        active_codepage: Codepage::Auto,
        comment,
        volume_paths: volumes,
        stats,
        entries,
    };
    redecode_index(&mut index, Codepage::Auto);
    Ok(index)
}

/// Reads a single ZIP entry into memory, bounded by `max_bytes`.
pub fn read_zip_entry_bytes(
    path: &Path,
    entry_path: &str,
    codepage: Codepage,
    password: Option<&str>,
    max_bytes: usize,
) -> ArchiveResult<Vec<u8>> {
    let mut index = open_zip(path, "zh-CN")?;
    redecode_index(&mut index, codepage);
    let target = normalize_decoded_path(entry_path);
    let entry_idx = index
        .entries
        .iter()
        .find(|e| e.path == target)
        .map(|e| e.index)
        .ok_or_else(|| ArchiveError::Other(format!("ZIP entry not found: {target}")))?;

    let (reader, _) = MultiVolumeReader::open_discovered(path)?;
    let mut archive = ZipArchive::new(reader).map_err(map_zip_err)?;
    let mut file = open_zip_entry(&mut archive, entry_idx, password)?;
    let mut out = Vec::with_capacity((file.size() as usize).min(max_bytes));
    file.by_ref().take(max_bytes as u64).read_to_end(&mut out)?;
    Ok(out)
}

/// Extracts a ZIP archive with smart planning, codepage decoding, and 4-layer security guards.
pub fn extract_zip(
    path: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    let mut index = open_zip(path, "zh-CN")?;
    redecode_index(&mut index, options.codepage);
    if options.zip_bomb_guard {
        check_zip_bomb(&index, &options.dest_parent)
            .map_err(|a| ArchiveError::SecurityBlocked(Box::new(a)))?;
    }
    let plan = plan_smart_extract(path, &index.entries, options.mode, &options.dest_parent, options.ignore_os_junk);
    fs::create_dir_all(&plan.target_dir)?;

    let (reader, _) = MultiVolumeReader::open_discovered(path)?;
    let mut archive = ZipArchive::new(reader).map_err(map_zip_err)?;
    progress.set_totals(index.entries.len(), index.stats.total_uncompressed_bytes);

    let mut summary = ExtractSummary { output_dir: plan.target_dir.clone(), ..ExtractSummary::default() };
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut bomb_guard = options.zip_bomb_guard.then(|| {
        StreamBombGuard::with_default_policy(path, index.stats.archive_file_bytes, &plan.target_dir)
    });

    for meta in &index.entries {
        pause.wait_or_cancel(cancel)?;
        let Some(rel_str) = should_extract_entry(&meta.path, options) else { continue };
        let target = resolve_safe_extract_path(&plan.target_dir, &rel_str)?;
        if meta.is_dir {
            fs::create_dir_all(&target)?;
            summary.extracted_dirs += 1;
            progress.advance_item(&rel_str);
            continue;
        }
        let mut entry = open_zip_entry(&mut archive, meta.index, options.password.as_deref())?;
        if meta.is_symlink {
            let mut target_buf = String::new();
            let _ = entry.by_ref().take(4096).read_to_string(&mut target_buf);
            if !is_safe_symlink_target(&plan.target_dir, target.parent().unwrap_or(&plan.target_dir), target_buf.trim()) {
                summary.blocked_symlinks += 1;
            }
            progress.advance_item(&rel_str);
            continue;
        }
        let write_path = match resolve_conflict_path(&target, options.conflict_policy, meta.modified_unix_secs) {
            ConflictResolution::Write(p) => p,
            ConflictResolution::Skip | ConflictResolution::AskUser => {
                summary.skipped_conflicts += 1;
                progress.advance_item(&rel_str);
                continue;
            }
        };
        let _ = write_stream_checked(
            path,
            &write_path,
            &mut entry,
            &mut buf,
            options.inherit_motw_zone,
            bomb_guard.as_mut(),
            meta.compressed_bytes,
            cancel,
            pause,
            progress,
            &mut summary,
        )?;
        progress.advance_item(&rel_str);
    }
    Ok(summary)
}

/// Creates a new ZIP archive (single file or split `.001`/`.002` volumes) from `spec`.
pub fn create_zip(
    spec: &CompressSpec,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<Vec<PathBuf>> {
    let inputs = collect_source_inputs(spec)?;
    progress.set_totals(inputs.len(), inputs.iter().map(|i| i.size_bytes).sum());
    if let Some(parent) = spec.output_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }

    if let Some(part_size) = spec.split.volume_size_bytes() {
        let mut writer = ZipWriter::new(SplitWriter::new(spec.output_path.clone(), part_size)?);
        write_zip_entries(&mut writer, &inputs, spec, cancel, pause, progress)?;
        Ok(writer.finish().map_err(map_zip_err)?.finish()?)
    } else {
        let mut writer = ZipWriter::new(File::create(&spec.output_path)?);
        if let Err(err) = write_zip_entries(&mut writer, &inputs, spec, cancel, pause, progress) {
            drop(writer);
            let _ = fs::remove_file(&spec.output_path);
            return Err(err);
        }
        writer.finish().map_err(map_zip_err)?.sync_all()?;
        Ok(vec![spec.output_path.clone()])
    }
}

/// Verifies every entry in a ZIP archive by streaming through CRC32 & AES authentication checks.
pub fn test_zip(
    path: &Path,
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<TestReport> {
    let start = Instant::now();
    let index = open_zip(path, "zh-CN")?;
    let (reader, _) = MultiVolumeReader::open_discovered(path)?;
    let mut archive = ZipArchive::new(reader).map_err(map_zip_err)?;
    progress.set_totals(index.entries.len(), index.stats.total_uncompressed_bytes);

    let mut report = TestReport {
        archive_path: path.to_path_buf(),
        format: Some(ArchiveFormat::Zip),
        total_entries: index.entries.len(),
        ..TestReport::default()
    };
    let mut buf = vec![0u8; COPY_BUF_SIZE];

    for meta in &index.entries {
        pause.wait_or_cancel(cancel)?;
        if meta.is_dir {
            progress.advance_item(&meta.path);
            continue;
        }
        let mut file = match open_zip_entry(&mut archive, meta.index, password) {
            Ok(f) => f,
            Err(e @ (ArchiveError::PasswordRequired | ArchiveError::WrongPassword)) => return Err(e),
            Err(e) => {
                report.issues.push(TestIssue { entry_path: meta.path.clone(), reason: e.to_string() });
                progress.advance_item(&meta.path);
                continue;
            }
        };
        loop {
            pause.wait_or_cancel(cancel)?;
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => { report.total_bytes_verified += n as u64; progress.add_bytes(n as u64); }
                Err(e) => { report.issues.push(TestIssue { entry_path: meta.path.clone(), reason: e.to_string() }); break; }
            }
        }
        report.tested_files += 1;
        progress.advance_item(&meta.path);
    }
    report.elapsed_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

/// Atomically edits a ZIP archive in-place using Raw Stream Copy for untouched/renamed entries.
pub fn edit_zip_in_place(
    path: &Path,
    ops: &[EditOperation],
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let plan = ParsedEditPlan::from_ops(ops)?;
    let tmp_path = make_temp_archive_path(path);
    if let Err(err) = rewrite_zip_to_temp(path, &tmp_path, &plan, password, cancel, pause, progress)
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    atomic_replace_file(&tmp_path, path)
}

fn rewrite_zip_to_temp(
    src_path: &Path,
    tmp_path: &Path,
    plan: &ParsedEditPlan,
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let mut archive = ZipArchive::new(File::open(src_path)?).map_err(map_zip_err)?;
    let existing_comment = String::from_utf8_lossy(archive.comment()).into_owned();
    let mut writer = ZipWriter::new(File::create(tmp_path)?);
    let comment = plan.new_comment.as_deref().unwrap_or(&existing_comment);
    if !comment.is_empty() {
        writer.set_comment(comment);
    }

    let mut written = BTreeSet::new();
    progress.set_totals(archive.len() + plan.added_inputs.len() + plan.added_dirs.len(), 0);
    for idx in 0..archive.len() {
        pause.wait_or_cancel(cancel)?;
        let raw = archive.by_index_raw(idx).map_err(map_zip_err)?;
        let norm = normalize_decoded_path(&decode_name_bytes(raw.name_raw(), Codepage::Utf8));
        if plan.is_deleted(&norm) || plan.updated.contains_key(&norm) {
            progress.advance_item(&norm);
            continue;
        }
        if let Some(new_name) = plan.resolve_rename(&norm) {
            let final_name = if raw.is_dir() && !new_name.ends_with('/') { format!("{new_name}/") } else { new_name };
            writer.raw_copy_file_rename(raw, &final_name).map_err(map_zip_err)?;
            written.insert(normalize_decoded_path(&final_name));
        } else {
            writer.raw_copy_file(raw).map_err(map_zip_err)?;
            written.insert(norm.clone());
        }
        progress.advance_item(&norm);
    }
    drop(archive);

    let mut buf = vec![0u8; COPY_BUF_SIZE];
    for (entry_path, disk_file) in &plan.updated {
        pause.wait_or_cancel(cancel)?;
        write_zip_file(&mut writer, entry_path, disk_file, CompressLevel::Normal, password, true, &mut buf, cancel, pause, progress)?;
        written.insert(entry_path.clone());
    }
    for dir in &plan.added_dirs {
        if written.insert(dir.clone()) {
            writer.add_directory(format!("{dir}/"), zip_file_options(CompressLevel::Normal, None, true)).map_err(map_zip_err)?;
        }
    }
    for input in &plan.added_inputs {
        pause.wait_or_cancel(cancel)?;
        if input.is_dir {
            if written.insert(input.archive_path.clone()) {
                writer.add_directory(format!("{}/", input.archive_path), zip_file_options(CompressLevel::Normal, None, true)).map_err(map_zip_err)?;
            }
        } else {
            write_zip_file(&mut writer, &input.archive_path, &input.disk_path, CompressLevel::Normal, password, true, &mut buf, cancel, pause, progress)?;
            written.insert(input.archive_path.clone());
        }
        progress.advance_item(&input.archive_path);
    }
    writer.finish().map_err(map_zip_err)?.sync_all()?;
    Ok(())
}

fn write_zip_entries<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    inputs: &[SourceInput],
    spec: &CompressSpec,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    if let Some(comment) = &spec.comment {
        writer.set_comment(comment.as_str());
    }
    let pw = spec.encryption.as_ref().map(|e| e.password.as_str());
    let use_aes = spec.encryption.as_ref().is_none_or(|e| e.use_aes256);
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    for input in inputs {
        pause.wait_or_cancel(cancel)?;
        if input.is_dir {
            writer
                .add_directory(format!("{}/", input.archive_path), zip_file_options(spec.level, None, true))
                .map_err(map_zip_err)?;
        } else {
            write_zip_file(writer, &input.archive_path, &input.disk_path, spec.level, pw, use_aes, &mut buf, cancel, pause, progress)?;
        }
        progress.advance_item(&input.archive_path);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_zip_file<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    archive_path: &str,
    disk_path: &Path,
    level: CompressLevel,
    password: Option<&str>,
    use_aes: bool,
    buf: &mut [u8],
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    writer
        .start_file(archive_path, zip_file_options(level, password, use_aes))
        .map_err(map_zip_err)?;
    let mut src = File::open(disk_path)?;
    loop {
        pause.wait_or_cancel(cancel)?;
        let n = src.read(buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        progress.add_bytes(n as u64);
    }
    Ok(())
}

fn zip_file_options<'a>(
    level: CompressLevel,
    password: Option<&'a str>,
    use_aes256: bool,
) -> FileOptions<'a, ()> {
    let base = match level {
        CompressLevel::Store => SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        other => SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(i64::from(other.deflate_level()))),
    };
    match password {
        Some(pw) if !pw.is_empty() && use_aes256 => base.with_aes_encryption(AesMode::Aes256, pw),
        Some(pw) if !pw.is_empty() => base.with_deprecated_encryption(pw.as_bytes()),
        _ => base,
    }
}

fn read_central_dir_utf8_flag<R: Read + Seek>(reader: &mut R, cd_offset: u64) -> bool {
    let mut flag_bytes = [0u8; 2];
    reader.seek(SeekFrom::Start(cd_offset + 8)).is_ok()
        && reader.read_exact(&mut flag_bytes).is_ok()
        && (u16::from_le_bytes(flag_bytes) & GPBF_UTF8_FLAG) != 0
}

fn open_zip_entry<'a, R: Read + Seek>(
    archive: &'a mut ZipArchive<R>,
    idx: usize,
    password: Option<&str>,
) -> ArchiveResult<zip::read::ZipFile<'a, R>> {
    match password {
        Some(pw) if !pw.is_empty() => archive.by_index_decrypt(idx, pw.as_bytes()).map_err(map_zip_err),
        _ => archive.by_index(idx).map_err(map_zip_err),
    }
}

fn map_zip_err(err: ZipError) -> ArchiveError {
    match err {
        ZipError::Io(e) => ArchiveError::Io(e),
        ZipError::InvalidPassword => ArchiveError::WrongPassword,
        ZipError::UnsupportedArchive(msg) if msg == ZipError::PASSWORD_REQUIRED => {
            ArchiveError::PasswordRequired
        }
        ZipError::InvalidArchive(msg) => ArchiveError::CorruptArchive(msg.to_string()),
        other => ArchiveError::Other(other.to_string()),
    }
}
