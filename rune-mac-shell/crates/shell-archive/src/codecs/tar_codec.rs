//! Pure-Rust TAR (`.tar`, `.tar.gz`, `.tar.xz`, `.tar.zst`, `.tar.bz2`) and single-file stream
//! (`.gz`, `.xz`, `.zst`, `.bz2`) codec.

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use bzip2_rs::DecoderReader as Bz2Decoder;
use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use lzma_rust2::{XzOptions, XzReader, XzWriter};
use ruzstd::decoding::StreamingDecoder as ZstdDecoder;

use crate::codecs::dispatch::{
    ParsedEditPlan, SourceInput, atomic_replace_file, collect_source_inputs, compute_stats,
    make_temp_archive_path, should_extract_entry, write_stream_checked,
};
use crate::detect::strip_archive_stem;
use crate::encoding::{detect_codepage, normalize_decoded_path, redecode_index};
use crate::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveIndex, ArchiveResult, Codepage,
    CompressFormat, CompressSpec, EditOperation, ExtractOptions, ExtractSummary, SecurityAlert,
    TestIssue, TestReport,
};
use crate::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use crate::security::{
    ZIP_BOMB_RATIO_THRESHOLD, ZIP_BOMB_SIZE_THRESHOLD_BYTES, available_disk_space,
    check_zip_bomb, inherit_motw_zone, is_safe_symlink_target, resolve_safe_extract_path,
};
use crate::smart_extract::{ConflictResolution, plan_smart_extract, resolve_conflict_path};
use crate::volumes::MultiVolumeReader;

const COPY_BUF_SIZE: usize = 64 * 1024;

/// Opens a TAR container or single-file compressed stream and builds its [`ArchiveIndex`].
pub fn open_tar_or_stream(
    path: &Path,
    format: ArchiveFormat,
    preferred_locale: &str,
) -> ArchiveResult<ArchiveIndex> {
    let (vol_reader, volumes) = MultiVolumeReader::open_discovered(path)?;
    let archive_file_bytes = vol_reader.total_len();
    drop(vol_reader);

    if !format.is_container() {
        let entries = vec![ArchiveEntry {
            index: 0, path: strip_archive_stem(path), raw_name_bytes: Vec::new(), name_is_utf8: true,
            is_dir: false, is_symlink: false, symlink_target: None, size_bytes: 0,
            compressed_bytes: Some(archive_file_bytes), modified_unix_secs: 0, is_encrypted: false,
            crc32: None, method: format.badge().to_string(),
        }];
        let stats = compute_stats(&entries, archive_file_bytes, true, false, volumes.len());
        return Ok(ArchiveIndex {
            archive_path: path.to_path_buf(), format, detected_codepage: Codepage::Utf8,
            active_codepage: Codepage::Auto, comment: None, volume_paths: volumes, stats, entries,
        });
    }

    let mut tar = tar::Archive::new(open_decompressed_reader(path, format)?);
    let mut entries = Vec::new();
    for (idx, item) in tar.entries()?.enumerate() {
        let entry = item?;
        let raw_bytes = entry.path_bytes().into_owned();
        let entry_type = entry.header().entry_type();
        let is_symlink = entry_type.is_symlink() || entry_type.is_hard_link();
        let symlink_target = is_symlink
            .then(|| entry.link_name().ok().flatten().map(|p| p.to_string_lossy().into_owned()))
            .flatten();
        let path_str = normalize_decoded_path(&String::from_utf8_lossy(&raw_bytes));
        if path_str.is_empty() { continue; }
        entries.push(ArchiveEntry {
            index: idx, path: path_str, raw_name_bytes: raw_bytes, name_is_utf8: false,
            is_dir: entry_type.is_dir(), is_symlink, symlink_target,
            size_bytes: entry.header().size().unwrap_or(0), compressed_bytes: None,
            modified_unix_secs: entry.header().mtime().unwrap_or(0) as i64, is_encrypted: false,
            crc32: None, method: format.badge().to_string(),
        });
    }

    let detected = detect_codepage(&entries, preferred_locale);
    let stats = compute_stats(&entries, archive_file_bytes, true, false, volumes.len());
    let mut index = ArchiveIndex {
        archive_path: path.to_path_buf(), format, detected_codepage: detected,
        active_codepage: Codepage::Auto, comment: None, volume_paths: volumes, stats, entries,
    };
    redecode_index(&mut index, Codepage::Auto);
    Ok(index)
}

/// Reads a single TAR or compressed-stream entry into memory bounded by `max_bytes`.
pub fn read_tar_or_stream_bytes(
    path: &Path,
    format: ArchiveFormat,
    entry_path: &str,
    max_bytes: usize,
) -> ArchiveResult<Vec<u8>> {
    let mut reader = open_decompressed_reader(path, format)?;
    if !format.is_container() {
        let mut out = Vec::new();
        reader.by_ref().take(max_bytes as u64).read_to_end(&mut out)?;
        return Ok(out);
    }
    let target = normalize_decoded_path(entry_path);
    let mut tar = tar::Archive::new(reader);
    for item in tar.entries()? {
        let mut entry = item?;
        if normalize_decoded_path(&String::from_utf8_lossy(&entry.path_bytes())) == target {
            let mut out = Vec::new();
            entry.by_ref().take(max_bytes as u64).read_to_end(&mut out)?;
            return Ok(out);
        }
    }
    Err(ArchiveError::Other(format!("TAR entry not found: {target}")))
}

struct StagedTarItem {
    is_dir: bool,
    is_link: bool,
    link_target: Option<String>,
    staged_file: Option<PathBuf>,
    size_bytes: u64,
    mtime: i64,
}

fn create_staging_dir(dest_parent: &Path) -> io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = dest_parent.join(format!(
        ".nanoarchive-staging-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn check_bomb_incremental(
    archive_path: &Path,
    archive_file_bytes: u64,
    total_uncompressed: u64,
    dest_parent: &Path,
) -> ArchiveResult<()> {
    let compressed = archive_file_bytes.max(1);
    let ratio = total_uncompressed as f64 / compressed as f64;
    let available = available_disk_space(dest_parent);
    let is_bomb = total_uncompressed > ZIP_BOMB_SIZE_THRESHOLD_BYTES
        && ratio > ZIP_BOMB_RATIO_THRESHOLD;
    let exceeds_disk = available.is_some_and(|free| total_uncompressed > free);
    if is_bomb || exceeds_disk {
        let reason = if is_bomb {
            format!(
                "Zip Bomb suspected: {total_uncompressed} uncompressed bytes ({ratio:.1}:1 expansion ratio)"
            )
        } else {
            format!(
                "Uncompressed size ({total_uncompressed} bytes) exceeds available disk space ({} bytes)",
                available.unwrap_or(0)
            )
        };
        return Err(ArchiveError::SecurityBlocked(Box::new(SecurityAlert {
            archive_path: archive_path.to_path_buf(),
            compressed_bytes: compressed,
            estimated_uncompressed_bytes: total_uncompressed,
            expansion_ratio: ratio,
            available_disk_bytes: available,
            unsafe_path_count: 0,
            symlink_escape_count: 0,
            reason,
        })));
    }
    Ok(())
}

/// Extracts a TAR archive or single-file stream with smart planning and 4-layer security guards.
///
/// Container archives are decompressed exactly once: entries stream into a same-volume staging
/// folder while metadata is collected, then paths are codepage-decoded, the smart-extract plan
/// and Zip-Bomb guard are applied, and staged files are promoted into the final target.
pub fn extract_tar_or_stream(
    path: &Path,
    format: ArchiveFormat,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    if !format.is_container() {
        return extract_single_stream(path, format, options, cancel, pause, progress);
    }
    let (vol_reader, volumes) = MultiVolumeReader::open_discovered(path)?;
    let archive_file_bytes = vol_reader.total_len();
    drop(vol_reader);

    fs::create_dir_all(&options.dest_parent)?;
    let staging_dir = create_staging_dir(&options.dest_parent)?;
    let result = extract_tar_single_pass(
        path,
        format,
        options,
        cancel,
        pause,
        progress,
        archive_file_bytes,
        volumes.len(),
        &staging_dir,
    );
    let _ = fs::remove_dir_all(&staging_dir);
    result
}

#[allow(clippy::too_many_arguments)]
fn stage_tar_entries(
    path: &Path,
    format: ArchiveFormat,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
    archive_file_bytes: u64,
    staging_dir: &Path,
) -> ArchiveResult<(Vec<ArchiveEntry>, Vec<StagedTarItem>)> {
    let mut tar = tar::Archive::new(open_decompressed_reader(path, format)?);
    let mut entries: Vec<ArchiveEntry> = Vec::new();
    let mut items: Vec<StagedTarItem> = Vec::new();
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut total_uncompressed = 0u64;
    let mut next_staged_id = 0u64;
    let mut entry_index = 0usize;

    for item in tar.entries()? {
        pause.wait_or_cancel(cancel)?;
        let mut entry = item?;
        let raw_bytes = entry.path_bytes().into_owned();
        let entry_type = entry.header().entry_type();
        let is_dir = entry_type.is_dir();
        let is_symlink = entry_type.is_symlink() || entry_type.is_hard_link();
        let symlink_target = is_symlink
            .then(|| entry.link_name().ok().flatten().map(|p| p.to_string_lossy().into_owned()))
            .flatten();
        let size_bytes = entry.header().size().unwrap_or(0);
        let mtime = entry.header().mtime().unwrap_or(0) as i64;
        let path_str = normalize_decoded_path(&String::from_utf8_lossy(&raw_bytes));
        if path_str.is_empty() {
            continue;
        }
        entries.push(ArchiveEntry {
            index: entry_index,
            path: path_str,
            raw_name_bytes: raw_bytes,
            name_is_utf8: false,
            is_dir,
            is_symlink,
            symlink_target: symlink_target.clone(),
            size_bytes,
            compressed_bytes: None,
            modified_unix_secs: mtime,
            is_encrypted: false,
            crc32: None,
            method: format.badge().to_string(),
        });
        entry_index += 1;
        total_uncompressed = total_uncompressed.saturating_add(size_bytes);
        if options.zip_bomb_guard {
            check_bomb_incremental(path, archive_file_bytes, total_uncompressed, &options.dest_parent)?;
        }
        if is_symlink || is_dir {
            items.push(StagedTarItem {
                is_dir,
                is_link: is_symlink,
                link_target: if is_symlink { symlink_target } else { None },
                staged_file: None,
                size_bytes,
                mtime,
            });
            continue;
        }

        // Stream the file payload straight to a numbered staging file (never buffered in RAM).
        let staged_path = staging_dir.join(format!("{next_staged_id:016x}.bin"));
        next_staged_id += 1;
        let mut out = File::create(&staged_path)?;
        loop {
            pause.wait_or_cancel(cancel)?;
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            progress.add_bytes(n as u64);
        }
        out.flush()?;
        items.push(StagedTarItem {
            is_dir: false,
            is_link: false,
            link_target: None,
            staged_file: Some(staged_path),
            size_bytes,
            mtime,
        });
    }
    Ok((entries, items))
}

#[allow(clippy::too_many_arguments)]
fn promote_staged_tar_items(
    archive_path: &Path,
    target_dir: &Path,
    entries: &[ArchiveEntry],
    items: Vec<StagedTarItem>,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    let mut summary = ExtractSummary {
        output_dir: target_dir.to_path_buf(),
        ..ExtractSummary::default()
    };
    for (meta, staged) in entries.iter().zip(items) {
        pause.wait_or_cancel(cancel)?;
        let Some(rel_str) = should_extract_entry(&meta.path, options) else {
            if let Some(staged_path) = staged.staged_file {
                let _ = fs::remove_file(staged_path);
            }
            progress.advance_item(&meta.path);
            continue;
        };
        let target = resolve_safe_extract_path(target_dir, &rel_str)?;
        if staged.is_link {
            let link_target = staged.link_target.unwrap_or_default();
            if !is_safe_symlink_target(target_dir, target.parent().unwrap_or(target_dir), &link_target) {
                summary.blocked_symlinks += 1;
            }
            progress.advance_item(&rel_str);
            continue;
        }
        if staged.is_dir {
            fs::create_dir_all(&target)?;
            summary.extracted_dirs += 1;
            progress.advance_item(&rel_str);
            continue;
        }
        let Some(staged_path) = staged.staged_file else {
            progress.advance_item(&rel_str);
            continue;
        };
        let write_path = match resolve_conflict_path(&target, options.conflict_policy, staged.mtime) {
            ConflictResolution::Write(p) => p,
            ConflictResolution::Skip | ConflictResolution::AskUser => {
                let _ = fs::remove_file(&staged_path);
                summary.skipped_conflicts += 1;
                progress.advance_item(&rel_str);
                continue;
            }
        };
        if let Some(parent) = write_path.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::rename(&staged_path, &write_path).is_err() {
            fs::copy(&staged_path, &write_path)?;
            let _ = fs::remove_file(&staged_path);
        }
        summary.extracted_bytes = summary.extracted_bytes.saturating_add(staged.size_bytes);
        if options.inherit_motw_zone && inherit_motw_zone(archive_path, &write_path) {
            summary.motw_tagged_files += 1;
        }
        summary.extracted_files += 1;
        progress.advance_item(&rel_str);
    }
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
fn extract_tar_single_pass(
    path: &Path,
    format: ArchiveFormat,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
    archive_file_bytes: u64,
    volume_count: usize,
    staging_dir: &Path,
) -> ArchiveResult<ExtractSummary> {
    let (entries, items) = stage_tar_entries(
        path,
        format,
        options,
        cancel,
        pause,
        progress,
        archive_file_bytes,
        staging_dir,
    )?;
    let detected = detect_codepage(&entries, "zh-CN");
    let stats = compute_stats(&entries, archive_file_bytes, true, false, volume_count);
    let mut index = ArchiveIndex {
        archive_path: path.to_path_buf(),
        format,
        detected_codepage: detected,
        active_codepage: Codepage::Auto,
        comment: None,
        volume_paths: Vec::new(),
        stats,
        entries,
    };
    redecode_index(&mut index, options.codepage);
    if options.zip_bomb_guard {
        check_zip_bomb(&index, &options.dest_parent)
            .map_err(|a| ArchiveError::SecurityBlocked(Box::new(a)))?;
    }
    let plan = plan_smart_extract(
        path,
        &index.entries,
        options.mode,
        &options.dest_parent,
        options.ignore_os_junk,
    );
    fs::create_dir_all(&plan.target_dir)?;
    progress.set_totals(index.entries.len(), index.stats.total_uncompressed_bytes);
    promote_staged_tar_items(
        path,
        &plan.target_dir,
        &index.entries,
        items,
        options,
        cancel,
        pause,
        progress,
    )
}

/// Creates a `.tar`, `.tar.gz`, or `.tar.xz` archive from `spec`.
pub fn create_tar_or_stream(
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

    let file = File::create(&spec.output_path)?;
    let writer: Box<dyn TarFinish> = match spec.format {
        CompressFormat::Tar => Box::new(file),
        CompressFormat::TarGz => Box::new(GzEncoder::new(file, Compression::new(spec.level.deflate_level()))),
        CompressFormat::TarXz => Box::new(XzWriter::new(file, XzOptions::with_preset(spec.level.lzma_preset()))?),
        _ => return Err(ArchiveError::UnsupportedFormat("expected TAR format".to_string())),
    };
    if let Err(err) = write_tar_to_writer(writer, &inputs, cancel, pause, progress) {
        let _ = fs::remove_file(&spec.output_path);
        return Err(err);
    }
    Ok(vec![spec.output_path.clone()])
}

/// Verifies a TAR container or single-file stream by decompressing every byte.
pub fn test_tar_or_stream(
    path: &Path,
    format: ArchiveFormat,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<TestReport> {
    let start = Instant::now();
    let mut report = TestReport {
        archive_path: path.to_path_buf(),
        format: Some(format),
        ..TestReport::default()
    };
    let mut reader = open_decompressed_reader(path, format)?;
    let mut buf = vec![0u8; COPY_BUF_SIZE];

    if !format.is_container() {
        report.total_entries = 1;
        report.tested_files = 1;
        drain_verify(&mut reader, &strip_archive_stem(path), &mut buf, cancel, pause, progress, &mut report)?;
        report.elapsed_ms = start.elapsed().as_millis() as u64;
        return Ok(report);
    }

    let mut tar = tar::Archive::new(reader);
    for item in tar.entries()? {
        pause.wait_or_cancel(cancel)?;
        let mut entry = match item {
            Ok(e) => e,
            Err(e) => {
                report.issues.push(TestIssue {
                    entry_path: path.to_string_lossy().into_owned(),
                    reason: e.to_string(),
                });
                break;
            }
        };
        report.total_entries += 1;
        let name = normalize_decoded_path(&String::from_utf8_lossy(&entry.path_bytes()));
        if !entry.header().entry_type().is_dir() {
            drain_verify(&mut entry, &name, &mut buf, cancel, pause, progress, &mut report)?;
            report.tested_files += 1;
        }
        progress.advance_item(&name);
    }
    report.elapsed_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

/// Atomically edits a writable TAR archive (`.tar`, `.tar.gz`, `.tar.xz`) in-place via temp file.
pub fn edit_tar_in_place(
    path: &Path,
    format: ArchiveFormat,
    ops: &[EditOperation],
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let plan = ParsedEditPlan::from_ops(ops)?;
    let tmp_path = make_temp_archive_path(path);
    if let Err(err) = rewrite_tar_to_temp(path, &tmp_path, format, &plan, cancel, pause, progress) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    atomic_replace_file(&tmp_path, path)
}

fn rewrite_tar_to_temp(
    src_path: &Path,
    tmp_path: &Path,
    format: ArchiveFormat,
    plan: &ParsedEditPlan,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let out_file = File::create(tmp_path)?;
    let out_writer: Box<dyn TarFinish> = match format {
        ArchiveFormat::Tar => Box::new(out_file),
        ArchiveFormat::TarGz => Box::new(GzEncoder::new(out_file, Compression::default())),
        ArchiveFormat::TarXz => Box::new(XzWriter::new(out_file, XzOptions::with_preset(5))?),
        _ => return Err(ArchiveError::UnsupportedFormat(format!("{} is read-only", format.badge()))),
    };
    let mut builder = tar::Builder::new(out_writer);

    let mut src_tar = tar::Archive::new(open_decompressed_reader(src_path, format)?);
    for item in src_tar.entries()? {
        pause.wait_or_cancel(cancel)?;
        let mut entry = item?;
        let norm = normalize_decoded_path(&String::from_utf8_lossy(&entry.path_bytes()));
        if norm.is_empty() || plan.is_deleted(&norm) || plan.updated.contains_key(&norm) {
            continue;
        }
        let out_name = plan.resolve_rename(&norm).unwrap_or(norm);
        let mut header = entry.header().clone();
        if !header.entry_type().is_dir() {
            let entry_size = entry.header().size().unwrap_or(0);
            header.set_size(entry_size);
        }
        header.set_cksum();
        // Stream the entry payload directly into the output tar instead of buffering it in a Vec.
        builder.append_data(&mut header, &out_name, &mut entry)?;
        progress.advance_item(&out_name);
    }
    drop(src_tar);

    for (entry_path, disk_path) in &plan.updated {
        pause.wait_or_cancel(cancel)?;
        builder.append_path_with_name(disk_path, entry_path)?;
    }
    for dir in &plan.added_dirs {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, format!("{dir}/"), io::empty())?;
    }
    for input in &plan.added_inputs {
        pause.wait_or_cancel(cancel)?;
        if input.is_dir {
            builder.append_dir(&input.archive_path, &input.disk_path)?;
        } else {
            builder.append_path_with_name(&input.disk_path, &input.archive_path)?;
        }
        progress.advance_item(&input.archive_path);
    }
    builder.into_inner()?.finish_stream()?;
    Ok(())
}

fn open_decompressed_reader(path: &Path, format: ArchiveFormat) -> ArchiveResult<Box<dyn Read>> {
    let (vol, _) = MultiVolumeReader::open_discovered(path)?;
    let buf = BufReader::new(vol);
    match format {
        ArchiveFormat::Tar => Ok(Box::new(buf)),
        ArchiveFormat::TarGz | ArchiveFormat::Gzip => Ok(Box::new(MultiGzDecoder::new(buf))),
        ArchiveFormat::TarXz | ArchiveFormat::Xz => Ok(Box::new(XzReader::new(buf, true))),
        ArchiveFormat::TarZst | ArchiveFormat::Zstd => Ok(Box::new(
            ZstdDecoder::new(buf).map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?,
        )),
        ArchiveFormat::TarBz2 | ArchiveFormat::Bzip2 => Ok(Box::new(Bz2Decoder::new(buf))),
        other => Err(ArchiveError::UnsupportedFormat(other.badge().to_string())),
    }
}

fn extract_single_stream(
    path: &Path,
    format: ArchiveFormat,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    fs::create_dir_all(&options.dest_parent)?;
    let out_name = strip_archive_stem(path);
    let target = resolve_safe_extract_path(&options.dest_parent, &out_name)?;
    let write_path = match resolve_conflict_path(&target, options.conflict_policy, 0) {
        ConflictResolution::Write(p) => p,
        ConflictResolution::Skip | ConflictResolution::AskUser => {
            return Ok(ExtractSummary {
                output_dir: options.dest_parent.clone(),
                skipped_conflicts: 1,
                ..ExtractSummary::default()
            });
        }
    };
    let mut reader = open_decompressed_reader(path, format)?;
    let mut summary = ExtractSummary { output_dir: options.dest_parent.clone(), ..ExtractSummary::default() };
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    progress.set_totals(1, 0);
    write_stream_checked(
        path, &write_path, &mut reader, &mut buf, options.inherit_motw_zone, cancel, pause, progress, &mut summary,
    )?;
    progress.advance_item(&out_name);
    Ok(summary)
}

fn drain_verify<R: Read>(
    src: &mut R,
    entry_name: &str,
    buf: &mut [u8],
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
    report: &mut TestReport,
) -> ArchiveResult<()> {
    loop {
        pause.wait_or_cancel(cancel)?;
        match src.read(buf) {
            Ok(0) => break,
            Ok(n) => { report.total_bytes_verified += n as u64; progress.add_bytes(n as u64); }
            Err(e) => { report.issues.push(TestIssue { entry_path: entry_name.to_string(), reason: e.to_string() }); break; }
        }
    }
    Ok(())
}

trait TarFinish: Write {
    fn finish_stream(self: Box<Self>) -> io::Result<()>;
}

impl TarFinish for File {
    fn finish_stream(mut self: Box<Self>) -> io::Result<()> { self.flush()?; self.sync_all() }
}
impl TarFinish for GzEncoder<File> {
    fn finish_stream(self: Box<Self>) -> io::Result<()> { let mut f = (*self).finish()?; f.flush()?; f.sync_all() }
}
impl TarFinish for XzWriter<File> {
    fn finish_stream(self: Box<Self>) -> io::Result<()> { let mut f = (*self).finish()?; f.flush()?; f.sync_all() }
}

fn write_tar_to_writer(
    writer: Box<dyn TarFinish>,
    inputs: &[SourceInput],
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    let mut builder = tar::Builder::new(writer);
    for input in inputs {
        pause.wait_or_cancel(cancel)?;
        if input.is_dir {
            builder.append_dir(&input.archive_path, &input.disk_path)?;
        } else {
            builder.append_path_with_name(&input.disk_path, &input.archive_path)?;
            progress.add_bytes(input.size_bytes);
        }
        progress.advance_item(&input.archive_path);
    }
    builder.into_inner()?.finish_stream()?;
    Ok(())
}
