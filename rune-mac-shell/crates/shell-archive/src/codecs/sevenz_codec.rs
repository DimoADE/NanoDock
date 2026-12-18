//! Pure-Rust 7z codec via `sevenz-rust2` (LZMA2, AES-256 + header encryption, split volumes,
//! bounded preview, integrity test, and atomic in-place editing).

use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    Archive as SevenZArchive, ArchiveEntry as SzEntry, ArchiveReader, ArchiveWriter,
    EncoderConfiguration, EncoderMethod, Error as SevenZError, Password,
};

use crate::codecs::dispatch::{
    ParsedEditPlan, SourceInput, atomic_replace_file, collect_source_inputs, compute_stats,
    make_temp_archive_path, should_extract_entry, write_stream_checked,
};
use crate::encoding::normalize_decoded_path;
use crate::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveIndex, ArchiveResult, Codepage,
    CompressLevel, CompressSpec, EditOperation, EncryptionSpec, ExtractOptions, ExtractSummary,
    TestIssue, TestReport,
};
use crate::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use crate::security::{check_zip_bomb, resolve_safe_extract_path};
use crate::smart_extract::{ConflictResolution, plan_smart_extract, resolve_conflict_path};
use crate::volumes::{MultiVolumeReader, SplitWriter};

const COPY_BUF_SIZE: usize = 64 * 1024;
const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
const TICKS_PER_SEC: i64 = 10_000_000;

/// Opens a `.7z` archive (including multi-volume `.7z.001`) and parses its directory index.
pub fn open_sevenz(path: &Path, password: Option<&str>) -> ArchiveResult<ArchiveIndex> {
    let (mut reader, volumes) = MultiVolumeReader::open_discovered(path)?;
    let archive_file_bytes = reader.total_len();
    let archive = SevenZArchive::read(&mut reader, &make_password(password))
        .map_err(|e| map_sevenz_err(e, password.is_some()))?;

    let entries: Vec<ArchiveEntry> = archive
        .files
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            let is_encrypted = archive.is_file_encrypted(idx);
            ArchiveEntry {
                index: idx,
                path: normalize_decoded_path(&f.name),
                raw_name_bytes: Vec::new(),
                name_is_utf8: true,
                is_dir: f.is_directory,
                is_symlink: false,
                symlink_target: None,
                size_bytes: f.size,
                compressed_bytes: Some(f.compressed_size),
                modified_unix_secs: sz_entry_mtime(f),
                is_encrypted,
                crc32: f.has_crc.then_some(f.crc as u32),
                method: if is_encrypted { "LZMA2+AES256".into() } else { "LZMA2".into() },
            }
        })
        .collect();

    let has_encrypted_headers = password.is_some()
        && entries.iter().any(|e| e.is_encrypted)
        && SevenZArchive::read(&mut MultiVolumeReader::open(volumes.clone())?, &Password::empty())
            .is_err();

    let stats = compute_stats(
        &entries,
        archive_file_bytes,
        archive.is_solid,
        has_encrypted_headers,
        volumes.len(),
    );
    Ok(ArchiveIndex {
        archive_path: path.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        detected_codepage: Codepage::Utf8,
        active_codepage: Codepage::Auto,
        comment: None,
        volume_paths: volumes,
        stats,
        entries,
    })
}

/// Reads a single 7z entry into memory up to `max_bytes`.
pub fn read_sevenz_entry_bytes(
    path: &Path,
    entry_path: &str,
    password: Option<&str>,
    max_bytes: usize,
) -> ArchiveResult<Vec<u8>> {
    let target = normalize_decoded_path(entry_path);
    let (reader, _) = MultiVolumeReader::open_discovered(path)?;
    let mut sz = ArchiveReader::new(reader, make_password(password))
        .map_err(|e| map_sevenz_err(e, password.is_some()))?;
    let mut found = None;
    sz.for_each_entries(|entry, stream| {
        if normalize_decoded_path(&entry.name) == target {
            let mut out = Vec::with_capacity((entry.size as usize).min(max_bytes));
            stream.take(max_bytes as u64).read_to_end(&mut out)?;
            found = Some(out);
            return Ok(false);
        }
        Ok(true)
    })
    .map_err(|e| map_sevenz_err(e, password.is_some()))?;
    found.ok_or_else(|| ArchiveError::Other(format!("7z entry not found: {target}")))
}

/// Extracts a 7z archive with smart planning, Zip Bomb / Zip Slip / MOTW guards, pause & cancel.
pub fn extract_sevenz(
    path: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    let index = open_sevenz(path, options.password.as_deref())?;
    if options.zip_bomb_guard {
        check_zip_bomb(&index, &options.dest_parent)
            .map_err(|a| ArchiveError::SecurityBlocked(Box::new(a)))?;
    }
    let plan = plan_smart_extract(path, &index.entries, options.mode, &options.dest_parent, options.ignore_os_junk);
    fs::create_dir_all(&plan.target_dir)?;

    let (reader, _) = MultiVolumeReader::open_discovered(path)?;
    let mut sz = ArchiveReader::new(reader, make_password(options.password.as_deref()))
        .map_err(|e| map_sevenz_err(e, options.password.is_some()))?;
    progress.set_totals(index.entries.len(), index.stats.total_uncompressed_bytes);

    let mut summary = ExtractSummary { output_dir: plan.target_dir.clone(), ..ExtractSummary::default() };
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut abort_err: Option<ArchiveError> = None;

    let res = sz.for_each_entries(|entry, stream| {
        if let Err(e) = pause.wait_or_cancel(cancel) { abort_err = Some(e); return Ok(false); }
        let Some(rel_str) = should_extract_entry(&entry.name, options) else { return Ok(true); };
        let target = match resolve_safe_extract_path(&plan.target_dir, &rel_str) {
            Ok(t) => t,
            Err(e) => { abort_err = Some(e); return Ok(false); }
        };
        if entry.is_directory {
            if let Err(e) = fs::create_dir_all(&target) { abort_err = Some(ArchiveError::Io(e)); return Ok(false); }
            summary.extracted_dirs += 1;
            progress.advance_item(&rel_str);
            return Ok(true);
        }
        let write_path = match resolve_conflict_path(&target, options.conflict_policy, sz_entry_mtime(entry)) {
            ConflictResolution::Write(p) => p,
            ConflictResolution::Skip | ConflictResolution::AskUser => {
                summary.skipped_conflicts += 1;
                progress.advance_item(&rel_str);
                return Ok(true);
            }
        };
        if let Err(e) = write_stream_checked(
            path, &write_path, stream, &mut buf, options.inherit_motw_zone, cancel, pause, progress, &mut summary,
        ) {
            abort_err = Some(e);
            return Ok(false);
        }
        progress.advance_item(&rel_str);
        Ok(true)
    });

    if let Some(err) = abort_err {
        return Err(err);
    }
    res.map_err(|e| map_sevenz_err(e, options.password.is_some()))?;
    Ok(summary)
}

/// Creates a `.7z` archive (LZMA2 preset, optional AES-256 + header encryption, split volumes).
pub fn create_sevenz(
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
        let mut writer = ArchiveWriter::new(SplitWriter::new(spec.output_path.clone(), part_size)?)
            .map_err(|e| map_sevenz_err(e, false))?;
        configure_sevenz_writer(&mut writer, spec.level, spec.encryption.as_ref());
        write_sevenz_inputs(&mut writer, &inputs, cancel, pause, progress)?;
        Ok(writer.finish()?.finish()?)
    } else {
        let mut writer =
            ArchiveWriter::new(File::create(&spec.output_path)?).map_err(|e| map_sevenz_err(e, false))?;
        configure_sevenz_writer(&mut writer, spec.level, spec.encryption.as_ref());
        if let Err(err) = write_sevenz_inputs(&mut writer, &inputs, cancel, pause, progress) {
            drop(writer);
            let _ = fs::remove_file(&spec.output_path);
            return Err(err);
        }
        writer.finish()?.sync_all()?;
        Ok(vec![spec.output_path.clone()])
    }
}

/// Verifies integrity of every entry in a `.7z` archive.
pub fn test_sevenz(
    path: &Path,
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<TestReport> {
    let start = Instant::now();
    let index = open_sevenz(path, password)?;
    let (reader, _) = MultiVolumeReader::open_discovered(path)?;
    let mut sz = ArchiveReader::new(reader, make_password(password))
        .map_err(|e| map_sevenz_err(e, password.is_some()))?;
    progress.set_totals(index.entries.len(), index.stats.total_uncompressed_bytes);

    let mut report = TestReport {
        archive_path: path.to_path_buf(),
        format: Some(ArchiveFormat::SevenZ),
        total_entries: index.entries.len(),
        ..TestReport::default()
    };
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut cancelled = false;

    let res = sz.for_each_entries(|entry, stream| {
        if pause.wait_or_cancel(cancel).is_err() {
            cancelled = true;
            return Ok(false);
        }
        if entry.is_directory {
            progress.advance_item(&entry.name);
            return Ok(true);
        }
        loop {
            if pause.wait_or_cancel(cancel).is_err() {
                cancelled = true;
                return Ok(false);
            }
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    report.total_bytes_verified += n as u64;
                    progress.add_bytes(n as u64);
                }
                Err(e) => {
                    report.issues.push(TestIssue {
                        entry_path: entry.name.clone(),
                        reason: e.to_string(),
                    });
                    break;
                }
            }
        }
        report.tested_files += 1;
        progress.advance_item(&entry.name);
        Ok(true)
    });

    if cancelled {
        return Err(ArchiveError::Cancelled);
    }
    if let Err(err) = res {
        match map_sevenz_err(err, password.is_some()) {
            e @ (ArchiveError::PasswordRequired | ArchiveError::WrongPassword) => return Err(e),
            other => report.issues.push(TestIssue {
                entry_path: path.to_string_lossy().into_owned(),
                reason: other.to_string(),
            }),
        }
    }
    report.elapsed_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

/// Atomically edits a `.7z` archive in-place by rebuilding into a temp file and replacing atomically.
pub fn edit_sevenz_in_place(
    path: &Path,
    ops: &[EditOperation],
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let plan = ParsedEditPlan::from_ops(ops)?;
    let tmp_path = make_temp_archive_path(path);
    if let Err(err) = rewrite_sevenz_to_temp(path, &tmp_path, &plan, password, cancel, pause, progress)
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    atomic_replace_file(&tmp_path, path)
}

fn rewrite_sevenz_to_temp(
    src_path: &Path,
    tmp_path: &Path,
    plan: &ParsedEditPlan,
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let mut writer = ArchiveWriter::create(tmp_path).map_err(|e| map_sevenz_err(e, false))?;
    let enc_spec = password.filter(|p| !p.is_empty()).map(|pw| EncryptionSpec {
        password: pw.to_string(),
        use_aes256: true,
        encrypt_file_names: true,
    });
    configure_sevenz_writer(&mut writer, CompressLevel::Normal, enc_spec.as_ref());

    let (reader, _) = MultiVolumeReader::open_discovered(src_path)?;
    let mut sz = ArchiveReader::new(reader, make_password(password))
        .map_err(|e| map_sevenz_err(e, password.is_some()))?;
    let mut abort_err: Option<ArchiveError> = None;

    let res = sz.for_each_entries(|entry, stream| {
        if let Err(e) = pause.wait_or_cancel(cancel) {
            abort_err = Some(e);
            return Ok(false);
        }
        let norm = normalize_decoded_path(&entry.name);
        if plan.is_deleted(&norm) || plan.updated.contains_key(&norm) {
            return Ok(true);
        }
        let out_name = plan.resolve_rename(&norm).unwrap_or(norm);
        if entry.is_directory {
            let _ = writer.push_archive_entry(SzEntry::new_directory(&out_name), None::<Cursor<Vec<u8>>>);
        } else {
            // Stream the decompressed entry straight into the 7z encoder (push_archive_entry reads
            // incrementally in 4 KiB chunks) instead of materializing multi-GB entries in RAM.
            if let Err(e) = writer.push_archive_entry(SzEntry::new_file(&out_name), Some(&mut *stream)) {
                abort_err = Some(map_sevenz_err(e, false));
                return Ok(false);
            }
        }
        progress.advance_item(&out_name);
        Ok(true)
    });
    if let Some(err) = abort_err {
        return Err(err);
    }
    res.map_err(|e| map_sevenz_err(e, password.is_some()))?;
    drop(sz);

    for (entry_path, disk_path) in &plan.updated {
        pause.wait_or_cancel(cancel)?;
        writer
            .push_archive_entry(SzEntry::from_path(disk_path, entry_path.clone()), Some(File::open(disk_path)?))
            .map_err(|e| map_sevenz_err(e, false))?;
    }
    for dir in &plan.added_dirs {
        writer
            .push_archive_entry(SzEntry::new_directory(dir), None::<File>)
            .map_err(|e| map_sevenz_err(e, false))?;
    }
    write_sevenz_inputs(&mut writer, &plan.added_inputs, cancel, pause, progress)?;
    writer.finish()?.sync_all()?;
    Ok(())
}

fn configure_sevenz_writer<W: Write + Seek>(
    writer: &mut ArchiveWriter<W>,
    level: CompressLevel,
    encryption: Option<&EncryptionSpec>,
) {
    let mut methods = Vec::new();
    if let Some(enc) = encryption.filter(|e| !e.password.is_empty()) {
        methods.push(AesEncoderOptions::new(Password::from(enc.password.as_str())).into());
        writer.set_encrypt_header(enc.encrypt_file_names);
    }
    methods.push(match level {
        CompressLevel::Store => EncoderConfiguration::new(EncoderMethod::COPY),
        other => Lzma2Options::from_level(other.lzma_preset()).into(),
    });
    writer.set_content_methods(methods);
}

fn write_sevenz_inputs<W: Write + Seek>(
    writer: &mut ArchiveWriter<W>,
    inputs: &[SourceInput],
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    for input in inputs {
        pause.wait_or_cancel(cancel)?;
        if input.is_dir {
            writer
                .push_archive_entry(SzEntry::new_directory(&input.archive_path), None::<File>)
                .map_err(|e| map_sevenz_err(e, false))?;
        } else {
            let entry = SzEntry::from_path(&input.disk_path, input.archive_path.clone());
            writer
                .push_archive_entry(entry, Some(File::open(&input.disk_path)?))
                .map_err(|e| map_sevenz_err(e, false))?;
            progress.add_bytes(input.size_bytes);
        }
        progress.advance_item(&input.archive_path);
    }
    Ok(())
}

fn sz_entry_mtime(entry: &SzEntry) -> i64 {
    if entry.has_last_modified_date {
        (u64::from(entry.last_modified_date) as i64 / TICKS_PER_SEC) - WINDOWS_TO_UNIX_EPOCH_SECS
    } else {
        0
    }
}

fn make_password(password: Option<&str>) -> Password {
    password
        .filter(|pw| !pw.is_empty())
        .map_or_else(Password::empty, Password::from)
}

fn map_sevenz_err(err: SevenZError, had_password: bool) -> ArchiveError {
    match err {
        SevenZError::PasswordRequired | SevenZError::MaybeBadPassword(_) => {
            if had_password {
                ArchiveError::WrongPassword
            } else {
                ArchiveError::PasswordRequired
            }
        }
        SevenZError::Io(e, _) | SevenZError::FileOpen(e, _) => ArchiveError::Io(e),
        SevenZError::BadSignature(_)
        | SevenZError::ChecksumVerificationFailed
        | SevenZError::NextHeaderCrcMismatch => ArchiveError::CorruptArchive(err.to_string()),
        other => ArchiveError::Other(other.to_string()),
    }
}
