//! High-throughput 256 KiB streaming copy/move, permanent delete, and batch rename.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use crate::model::{
    BatchRenameItem, BatchRenameRule, ConflictPolicy, CreatedFileIdentity, OverwrittenBackup,
    TransferKind, TransferProgress, UndoRecord,
};

use super::cancel::{
    CancelToken, resolve_conflict_path, split_stem_and_ext, unique_keep_both_path,
    validate_file_name,
};

/// Streaming I/O copy buffer size (256 KiB) for high-throughput disk transfers.
pub const STREAM_BUFFER_SIZE: usize = 256 * 1024;

static STAGING_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct CopyJournal {
    created_top_level: Vec<PathBuf>,
    created_files: Vec<CreatedFileIdentity>,
    created_dirs: Vec<PathBuf>,
    overwritten: Vec<OverwrittenBackup>,
}

/// Creates a new empty file of the given type inside `parent`, automatically resolving name
/// collisions with `unique_keep_both_path` (e.g. `新建文本文档.txt`, `新建文本文档 (2).txt`).
pub fn create_new_file(parent: &Path, stem: &str, extension: &str) -> io::Result<PathBuf> {
    let clean_stem = stem.trim();
    if clean_stem.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file stem cannot be empty",
        ));
    }
    let clean_ext = extension.trim().trim_start_matches('.');
    let file_name = if clean_ext.is_empty() {
        clean_stem.to_owned()
    } else {
        format!("{clean_stem}.{clean_ext}")
    };
    validate_file_name(&file_name)?;

    let desired = parent.join(&file_name);
    for _ in 0..16 {
        let candidate = unique_keep_both_path(&desired);
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("unable to allocate unique file name under {}", parent.display()),
    ))
}

// Different windows can reach the same directory through different junctions
// or casing. Check the resolved paths on the transfer worker before any writes.
fn validate_destination(sources: &[PathBuf], dir: &Path, policy: ConflictPolicy) -> io::Result<()> {
    // A caller may request a new destination. Resolve the existing parent so
    // an uncreated child of a junction is checked against its real source.
    let absolute = std::path::absolute(dir)?;
    let mut parent = absolute.as_path();
    let dest = loop {
        match fs::canonicalize(parent) {
            Ok(resolved) => {
                let suffix = absolute.strip_prefix(parent).map_err(io::Error::other)?;
                break resolved.join(suffix);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                parent = parent.parent().ok_or(error)?;
            }
            Err(error) => return Err(error),
        }
    };
    for src in sources {
        let overwrite = policy == ConflictPolicy::Overwrite;
        if !src.is_dir() && !overwrite {
            continue;
        }
        let source = fs::canonicalize(src)?;
        let recursive = dest.ancestors().any(|p| p.as_os_str().eq_ignore_ascii_case(source.as_os_str()));
        let same_target = overwrite && src.file_name().is_some_and(|name| {
            fs::canonicalize(dest.join(name)).is_ok_and(|target| target == source)
        });
        if recursive || same_target {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "destination overlaps source"));
        }
    }
    Ok(())
}

/// Copies files and directories into `dest_dir` using 256 KiB streaming buffers.
///
/// New files are written into a same-volume staging file before atomic commit so cancellation
/// or mid-transfer I/O errors never truncate or destroy an existing destination. Preexisting
/// overwritten files are backed up for lossless undo, and merged directories only record newly
/// created subdirectories.
pub fn copy_items<F>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<UndoRecord>
where
    F: FnMut(TransferProgress),
{
    validate_destination(sources, dest_dir, policy)?;
    let (items_total, bytes_total) = measure_sources(sources);
    let mut progress = TransferProgress::started(task_id, TransferKind::Copy, items_total, bytes_total);
    progress.dest_dir = Some(dest_dir.to_path_buf());
    on_progress(progress.clone());

    let mut buf = vec![0u8; STREAM_BUFFER_SIZE];
    let mut journal = CopyJournal::default();
    let mut created_paths = Vec::with_capacity(sources.len());

    for src in sources {
        if cancel.is_cancelled() {
            progress.cancelled = true;
            progress.failed_or_skipped = true;
            progress.created_paths = created_paths;
            progress.finished = true;
            on_progress(progress);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        let Some(name) = src.file_name() else {
            progress.failed_or_skipped = true;
            continue;
        };
        let desired = dest_dir.join(name);
        let Some(dest) = resolve_conflict_path(&desired, policy)? else {
            progress.failed_or_skipped = true;
            continue;
        };

        let existed_before = dest.exists();
        if src.is_dir() {
            copy_dir_recursive(
                src,
                &dest,
                policy,
                cancel,
                &mut buf,
                &mut progress,
                &mut on_progress,
                Some(&mut journal),
            )?;
        } else {
            copy_file_stream(
                src,
                &dest,
                cancel,
                &mut buf,
                &mut progress,
                &mut on_progress,
                Some(&mut journal),
            )?;
        }
        created_paths.push(dest.clone());
        if !existed_before {
            journal.created_top_level.push(dest);
        }
    }

    progress.created_paths = created_paths;
    progress.finished = true;
    on_progress(progress);
    Ok(UndoRecord::Copy {
        created: journal.created_top_level,
        created_files: journal.created_files,
        created_dirs: journal.created_dirs,
        overwritten: journal.overwritten,
    })
}

/// Moves files and directories into `dest_dir`, using O(1) `fs::rename` on same-volume moves
/// and falling back to staged 256 KiB streaming copy + commit + source removal strictly on
/// confirmed cross-device errors.
///
/// Defers recursive source size measurement so same-volume renames remain strictly O(1), and
/// preserves any existing destination until the replacement has been safely committed.
pub fn move_items<F>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<UndoRecord>
where
    F: FnMut(TransferProgress),
{
    validate_destination(sources, dest_dir, policy)?;
    let mut progress = TransferProgress::started(task_id, TransferKind::Move, sources.len(), 0);
    progress.source_dirs = collect_unique_parents(sources);
    progress.dest_dir = Some(dest_dir.to_path_buf());
    on_progress(progress.clone());

    let mut copy_buf: Option<Vec<u8>> = None;
    let mut pairs = Vec::with_capacity(sources.len());
    let mut created_paths = Vec::with_capacity(sources.len());
    let mut overwritten = Vec::new();

    for src in sources {
        if cancel.is_cancelled() {
            progress.cancelled = true;
            progress.failed_or_skipped = true;
            progress.created_paths = created_paths;
            progress.finished = true;
            on_progress(progress);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "move cancelled"));
        }
        let Some(name) = src.file_name() else {
            progress.failed_or_skipped = true;
            continue;
        };
        let desired = dest_dir.join(name);
        if desired == *src {
            progress.failed_or_skipped = true;
            continue;
        }
        let Some(dest) = resolve_conflict_path(&desired, policy)? else {
            progress.failed_or_skipped = true;
            continue;
        };
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }

        progress.current_item = name.to_string_lossy().into_owned();
        let overwrite_existing = policy == ConflictPolicy::Overwrite && dest.exists();
        if let Some(backup) = move_single_item(
            src,
            &dest,
            overwrite_existing,
            policy,
            cancel,
            &mut copy_buf,
            &mut progress,
            &mut on_progress,
        )? {
            overwritten.push(backup);
        }
        created_paths.push(dest.clone());
        pairs.push((src.clone(), dest));
    }

    progress.created_paths = created_paths;
    progress.finished = true;
    on_progress(progress);
    Ok(UndoRecord::Move { pairs, overwritten })
}

fn collect_unique_parents(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in paths {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let key = parent
                .to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase();
            if seen.insert(key) {
                out.push(parent.to_path_buf());
            }
        }
    }
    out
}

/// Permanently deletes the provided files or directories (bypassing Recycle Bin).
pub fn permanent_delete<F>(
    task_id: u64,
    paths: &[PathBuf],
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<usize>
where
    F: FnMut(TransferProgress),
{
    let mut progress = TransferProgress::started(task_id, TransferKind::PermanentDelete, paths.len(), 0);
    on_progress(progress.clone());

    let mut removed = 0usize;
    for path in paths {
        if cancel.is_cancelled() {
            progress.cancelled = true;
            progress.finished = true;
            on_progress(progress);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "delete cancelled"));
        }
        progress.current_item = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        remove_path(path)?;
        removed += 1;
        progress.items_done = removed;
        on_progress(progress.clone());
    }

    progress.finished = true;
    on_progress(progress);
    Ok(removed)
}

/// Computes non-destructive batch rename targets for previewing before applying.
#[must_use]
pub fn preview_batch_rename(paths: &[PathBuf], rule: &BatchRenameRule) -> Vec<BatchRenameItem> {
    let start = if rule.start_index == 0 { 1 } else { rule.start_index };
    paths
        .iter()
        .enumerate()
        .map(|(idx, original)| {
            let file_name = original
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (stem, ext) = split_stem_and_ext(&file_name);

            let mut new_stem = if let Some(template) = rule.sequence_template.as_deref()
                && !template.is_empty()
            {
                let seq = format!("{:0width$}", start + idx, width = rule.zero_pad_width);
                template.replace("{n}", &seq).replace("{name}", stem)
            } else {
                stem.to_string()
            };

            if !rule.find.is_empty() {
                new_stem = replace_text(&new_stem, &rule.find, &rule.replace, rule.case_sensitive);
            }
            new_stem = format!("{}{new_stem}{}", rule.prefix, rule.suffix);

            let new_name = if ext.is_empty() {
                new_stem
            } else {
                format!("{new_stem}.{ext}")
            };
            let target = original
                .parent()
                .map_or_else(|| PathBuf::from(&new_name), |p| p.join(&new_name));
            let changed = target != *original;

            BatchRenameItem {
                original: original.clone(),
                target,
                new_name,
                changed,
            }
        })
        .collect()
}

/// Applies a batch rename rule atomically (two-phase staging to avoid intra-batch collisions).
pub fn apply_batch_rename(
    paths: &[PathBuf],
    rule: &BatchRenameRule,
) -> io::Result<(Vec<BatchRenameItem>, UndoRecord)> {
    let plan = preview_batch_rename(paths, rule);
    let mut seen_targets = HashSet::new();
    let sources_lower: HashSet<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
        .collect();

    for item in &plan {
        if !item.changed {
            continue;
        }
        validate_file_name(&item.new_name)?;
        let key = item.target.to_string_lossy().to_ascii_lowercase();
        if !seen_targets.insert(key.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("batch rename collision on {}", item.new_name),
            ));
        }
        if item.target.exists() && !sources_lower.contains(&key) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("target already exists: {}", item.target.display()),
            ));
        }
    }

    // Two-phase rename via unique temporary names to handle swaps/shifts cleanly.
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    let pid = std::process::id();
    for (idx, item) in plan.iter().enumerate() {
        if !item.changed {
            continue;
        }
        let parent = item.original.parent().unwrap_or_else(|| Path::new(""));
        let tmp = parent.join(format!(".nanofiles-rename-{pid}-{idx}.tmp"));
        fs::rename(&item.original, &tmp)?;
        staged.push((item.original.clone(), tmp, item.target.clone()));
    }

    let mut pairs = Vec::with_capacity(staged.len());
    for (orig, tmp, target) in staged {
        fs::rename(&tmp, &target)?;
        pairs.push((orig, target));
    }

    Ok((plan, UndoRecord::BatchRename { pairs }))
}

#[allow(clippy::too_many_arguments)]
fn move_single_item<F>(
    src: &Path,
    dest: &Path,
    overwrite_existing: bool,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    copy_buf: &mut Option<Vec<u8>>,
    progress: &mut TransferProgress,
    on_progress: &mut F,
) -> io::Result<Option<OverwrittenBackup>>
where
    F: FnMut(TransferProgress),
{
    if overwrite_existing {
        let staged_old = unique_sibling_path(dest, "old")?;
        fs::rename(dest, &staged_old)?;
        match fs::rename(src, dest) {
            Ok(()) => {
                let backup_path = relocate_backup_to_undo_store(&staged_old);
                let (replaced_len, replaced_modified_nanos) =
                    capture_file_identity(dest).unwrap_or((0, None));
                progress.items_done += 1;
                on_progress(progress.clone());
                return Ok(Some(OverwrittenBackup {
                    target: dest.to_path_buf(),
                    backup: backup_path,
                    replaced_len,
                    replaced_modified_nanos,
                }));
            }
            Err(err) => {
                // Immediately restore the original destination before inspecting the error.
                let _ = fs::rename(&staged_old, dest);
                if !is_cross_device_error(&err) {
                    return Err(err);
                }
            }
        }
    } else {
        match fs::rename(src, dest) {
            Ok(()) => {
                progress.items_done += 1;
                on_progress(progress.clone());
                return Ok(None);
            }
            Err(err) if !is_cross_device_error(&err) => return Err(err),
            Err(_) => {}
        }
    }

    // Confirmed cross-device move: stage the complete copy on the target volume first so
    // cancellation or I/O errors leave both the source and any existing destination untouched.
    let (cnt, sz) = measure_single(src);
    progress.items_total = progress
        .items_total
        .saturating_sub(1)
        .saturating_add(cnt.max(1));
    progress.bytes_total = progress.bytes_total.saturating_add(sz);
    on_progress(progress.clone());

    let buf = copy_buf.get_or_insert_with(|| vec![0u8; STREAM_BUFFER_SIZE]);
    cross_volume_move_with_staging(
        src,
        dest,
        overwrite_existing,
        policy,
        cancel,
        buf,
        progress,
        on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn cross_volume_move_with_staging<F>(
    src: &Path,
    dest: &Path,
    overwrite_existing: bool,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    buf: &mut [u8],
    progress: &mut TransferProgress,
    on_progress: &mut F,
) -> io::Result<Option<OverwrittenBackup>>
where
    F: FnMut(TransferProgress),
{
    let staged_new = unique_sibling_path(dest, "move")?;
    let copy_res = if src.is_dir() {
        copy_dir_recursive(src, &staged_new, policy, cancel, buf, progress, on_progress, None)
    } else {
        copy_file_stream(src, &staged_new, cancel, buf, progress, on_progress, None)
    };
    if let Err(err) = copy_res {
        let _ = remove_path(&staged_new);
        return Err(err);
    }

    let staged_old = if overwrite_existing && dest.exists() {
        let old = unique_sibling_path(dest, "old")?;
        if let Err(err) = fs::rename(dest, &old) {
            let _ = remove_path(&staged_new);
            return Err(err);
        }
        Some(old)
    } else {
        None
    };

    if let Err(err) = fs::rename(&staged_new, dest) {
        if let Some(old) = staged_old {
            let _ = fs::rename(&old, dest);
        }
        let _ = remove_path(&staged_new);
        return Err(err);
    }

    // Only remove source after the target has been atomically committed. If source removal fails
    // (e.g. locked source file), roll back the target so neither source nor original dest is lost.
    if let Err(err) = remove_path(src) {
        let _ = remove_path(dest);
        if let Some(old) = staged_old {
            let _ = fs::rename(&old, dest);
        }
        return Err(err);
    }

    Ok(staged_old.map(|old| {
        let backup_path = relocate_backup_to_undo_store(&old);
        let (replaced_len, replaced_modified_nanos) =
            capture_file_identity(dest).unwrap_or((0, None));
        OverwrittenBackup {
            target: dest.to_path_buf(),
            backup: backup_path,
            replaced_len,
            replaced_modified_nanos,
        }
    }))
}

#[allow(clippy::too_many_arguments)]
fn copy_dir_recursive<F>(
    src: &Path,
    dest: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    buf: &mut [u8],
    progress: &mut TransferProgress,
    on_progress: &mut F,
    mut journal: Option<&mut CopyJournal>,
) -> io::Result<()>
where
    F: FnMut(TransferProgress),
{
    if let Ok(meta) = fs::symlink_metadata(dest) {
        if !meta.is_dir() {
            if policy != ConflictPolicy::Overwrite {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("destination exists as a file: {}", dest.display()),
                ));
            }
            let backup = stage_overwrite_backup(dest)?;
            if let Err(err) = fs::create_dir(dest) {
                let _ = restore_backup_best_effort(&backup, dest);
                return Err(err);
            }
            if let Some(j) = journal.as_deref_mut() {
                j.created_dirs.push(dest.to_path_buf());
                j.overwritten.push(OverwrittenBackup {
                    target: dest.to_path_buf(),
                    backup,
                    replaced_len: 0,
                    replaced_modified_nanos: None,
                });
            }
        }
        // Existing directory: merge contents without recording `dest` in `created_dirs`.
    } else if let Some(j) = journal.as_deref_mut() {
        create_dir_all_tracking(dest, &mut j.created_dirs)?;
    } else {
        fs::create_dir_all(dest)?;
    }

    for entry in fs::read_dir(src)? {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        let entry = entry?;
        let child_src = entry.path();
        let desired = dest.join(entry.file_name());
        let Some(child_dest) = resolve_conflict_path(&desired, policy)? else {
            continue;
        };
        if child_src.is_dir() {
            copy_dir_recursive(
                &child_src,
                &child_dest,
                policy,
                cancel,
                buf,
                progress,
                on_progress,
                journal.as_deref_mut(),
            )?;
        } else {
            copy_file_stream(
                &child_src,
                &child_dest,
                cancel,
                buf,
                progress,
                on_progress,
                journal.as_deref_mut(),
            )?;
        }
    }
    Ok(())
}

fn copy_file_stream<F>(
    src: &Path,
    dest: &Path,
    cancel: &CancelToken,
    buf: &mut [u8],
    progress: &mut TransferProgress,
    on_progress: &mut F,
    mut journal: Option<&mut CopyJournal>,
) -> io::Result<()>
where
    F: FnMut(TransferProgress),
{
    if let Some(parent) = dest.parent() {
        if let Some(j) = journal.as_deref_mut() {
            create_dir_all_tracking(parent, &mut j.created_dirs)?;
        } else {
            fs::create_dir_all(parent)?;
        }
    }
    progress.current_item = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut reader = File::open(src)?;
    let (staging_path, mut writer) = create_staging_file_next_to(dest)?;
    let stream_res: io::Result<()> = (|| {
        loop {
            if cancel.is_cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
            }
            let n = reader.read(buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
            progress.bytes_done = progress.bytes_done.saturating_add(n as u64);
            on_progress(progress.clone());
        }
        writer.flush()?;
        Ok(())
    })();
    drop(writer);
    if let Err(err) = stream_res {
        let _ = fs::remove_file(&staging_path);
        return Err(err);
    }

    let existed = dest.exists();
    if existed {
        let backup = match stage_overwrite_backup(dest) {
            Ok(b) => b,
            Err(err) => {
                let _ = fs::remove_file(&staging_path);
                return Err(err);
            }
        };
        if let Err(err) = fs::rename(&staging_path, dest) {
            let _ = restore_backup_best_effort(&backup, dest);
            let _ = fs::remove_file(&staging_path);
            return Err(err);
        }
        if let Some(j) = journal {
            let (replaced_len, replaced_modified_nanos) =
                capture_file_identity(dest).unwrap_or((0, None));
            j.overwritten.push(OverwrittenBackup {
                target: dest.to_path_buf(),
                backup,
                replaced_len,
                replaced_modified_nanos,
            });
        } else {
            let _ = remove_path(&backup);
        }
    } else {
        if let Err(err) = fs::rename(&staging_path, dest) {
            let _ = fs::remove_file(&staging_path);
            return Err(err);
        }
        if let Some(j) = journal {
            let (len, modified_nanos) = capture_file_identity(dest).unwrap_or((0, None));
            j.created_files.push(CreatedFileIdentity {
                path: dest.to_path_buf(),
                len,
                modified_nanos,
            });
        }
    }

    progress.items_done += 1;
    on_progress(progress.clone());
    Ok(())
}

pub(crate) fn is_cross_device_error(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(windows)]
    if err.raw_os_error() == Some(17) {
        return true;
    }
    #[cfg(not(windows))]
    if err.raw_os_error() == Some(18) {
        return true;
    }
    false
}

pub(crate) fn capture_file_identity(path: &Path) -> io::Result<(u64, Option<u128>)> {
    let meta = fs::symlink_metadata(path)?;
    let modified_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos());
    Ok((meta.len(), modified_nanos))
}

fn create_dir_all_tracking(dir: &Path, created_dirs: &mut Vec<PathBuf>) -> io::Result<()> {
    if dir.as_os_str().is_empty() || dir.exists() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut cur = dir;
    while !cur.as_os_str().is_empty() && !cur.exists() {
        missing.push(cur.to_path_buf());
        match cur.parent() {
            Some(parent) if parent != cur => cur = parent,
            _ => break,
        }
    }
    for path in missing.into_iter().rev() {
        match fs::create_dir(&path) {
            Ok(()) => created_dirs.push(path),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn unique_sibling_path(dest: &Path, tag: &str) -> io::Result<PathBuf> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".nanofiles-{tag}-{pid}-{seq}.tmp"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("unable to allocate staging path under {}", parent.display()),
    ))
}

fn create_staging_file_next_to(dest: &Path) -> io::Result<(PathBuf, File)> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".nanofiles-part-{pid}-{seq}.tmp"));
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("unable to allocate staging file under {}", parent.display()),
    ))
}

fn undo_backup_dir() -> io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("nanofiles-undo-backups");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn allocate_undo_backup_path() -> io::Result<PathBuf> {
    let dir = undo_backup_dir()?;
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!("bak-{pid}-{seq}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "unable to allocate undo backup path",
    ))
}

fn stage_overwrite_backup(dest: &Path) -> io::Result<PathBuf> {
    if let Ok(backup_in_temp) = allocate_undo_backup_path() {
        match fs::rename(dest, &backup_in_temp) {
            Ok(()) => return Ok(backup_in_temp),
            Err(err) if !is_cross_device_error(&err) => return Err(err),
            Err(_) => {}
        }
    }
    let sibling = unique_sibling_path(dest, "bak")?;
    fs::rename(dest, &sibling)?;
    Ok(sibling)
}

fn relocate_backup_to_undo_store(staged_old: &Path) -> PathBuf {
    if let Ok(backup_in_temp) = allocate_undo_backup_path()
        && fs::rename(staged_old, &backup_in_temp).is_ok()
    {
        return backup_in_temp;
    }
    staged_old.to_path_buf()
}

pub(crate) fn restore_backup_best_effort(backup: &Path, target: &Path) -> io::Result<()> {
    match fs::rename(backup, target) {
        Ok(()) => Ok(()),
        Err(err) if is_cross_device_error(&err) => {
            let meta = fs::symlink_metadata(backup)?;
            if meta.is_dir() {
                let mut buf = vec![0u8; STREAM_BUFFER_SIZE];
                let mut progress = TransferProgress::started(0, TransferKind::Copy, 1, 0);
                copy_dir_recursive(
                    backup,
                    target,
                    ConflictPolicy::Overwrite,
                    &CancelToken::new(),
                    &mut buf,
                    &mut progress,
                    &mut |_| {},
                    None,
                )?;
                let _ = fs::remove_dir_all(backup);
            } else {
                fs::copy(backup, target)?;
                let _ = fs::remove_file(backup);
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

fn measure_sources(sources: &[PathBuf]) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    for src in sources {
        let (c, b) = measure_single(src);
        count += c;
        bytes = bytes.saturating_add(b);
    }
    (count, bytes)
}

fn measure_single(path: &Path) -> (usize, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if !meta.is_dir() {
        return (1, meta.len());
    }
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(iter) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in iter.flatten() {
            let Ok(m) = entry.metadata() else {
                continue;
            };
            if m.is_dir() {
                stack.push(entry.path());
            } else {
                count += 1;
                bytes = bytes.saturating_add(m.len());
            }
        }
    }
    (count.max(1), bytes)
}

fn remove_path(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn replace_text(input: &str, find: &str, replace: &str, case_sensitive: bool) -> String {
    if case_sensitive {
        return input.replace(find, replace);
    }
    let lower_input = input.to_lowercase();
    let lower_find = find.to_lowercase();
    if lower_find.is_empty() || lower_input.len() != input.len() {
        return input.replace(find, replace);
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = lower_input[cursor..].find(&lower_find) {
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        out.push_str(replace);
        cursor = start + lower_find.len();
    }
    out.push_str(&input[cursor..]);
    out
}
