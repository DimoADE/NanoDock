//! High-throughput 256 KiB streaming copy/move, permanent delete, and cancellation-aware measurement.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use crate::model::path_ext::{strip_extended_prefix, to_extended_win32_path};
use crate::model::{
    ConflictPolicy, CreatedFileIdentity, OverwrittenBackup, TransferKind, TransferProgress,
    UndoRecord,
};

use super::cancel::{
    CancelToken, PauseFlag, resolve_conflict_path, unique_keep_both_path, validate_file_name,
};
use super::fast_copy::{
    SpeedMeter, TransferRunOptions, is_access_denied_error, is_sharing_violation_error,
    record_item_failure, wait_if_paused_with_progress,
};
use super::hash_and_compare::verify_copied_file_bytes;

/// Streaming I/O copy buffer size (256 KiB) for high-throughput disk transfers.
pub const STREAM_BUFFER_SIZE: usize = 256 * 1024;
pub(crate) const MAX_DIR_COPY_DEPTH: usize = 64;

static STAGING_SEQ: AtomicU64 = AtomicU64::new(1);

#[inline]
fn io_path(path: &Path) -> PathBuf {
    to_extended_win32_path(path)
}

#[inline]
fn path_exists(path: &Path) -> bool {
    fs::symlink_metadata(io_path(path)).is_ok()
}

#[inline]
fn path_is_dir(path: &Path) -> bool {
    fs::metadata(io_path(path)).is_ok_and(|m| m.is_dir())
}

fn restore_display_prefix(original: &Path, resolved: PathBuf) -> PathBuf {
    if original.to_string_lossy().starts_with(r"\\?\") {
        resolved
    } else {
        strip_extended_prefix(&resolved)
    }
}

fn unique_keep_both_long(target: &Path) -> PathBuf {
    restore_display_prefix(target, unique_keep_both_path(&io_path(target)))
}

pub(crate) fn resolve_conflict_long(target: &Path, policy: ConflictPolicy) -> io::Result<Option<PathBuf>> {
    Ok(resolve_conflict_path(&io_path(target), policy)?.map(|r| restore_display_prefix(target, r)))
}

#[derive(Default)]
struct CopyJournal {
    created_top_level: Vec<PathBuf>,
    created_files: Vec<CreatedFileIdentity>,
    created_dirs: Vec<PathBuf>,
    overwritten: Vec<OverwrittenBackup>,
}

struct CopyContext<'a> {
    options: &'a TransferRunOptions,
    cancel: &'a CancelToken,
    buf: &'a mut [u8],
    speed: &'a mut SpeedMeter,
    progress: &'a mut TransferProgress,
}

/// Creates a new empty file of the given type inside `parent`, resolving collisions automatically.
pub fn create_new_file(parent: &Path, stem: &str, extension: &str) -> io::Result<PathBuf> {
    let clean_stem = stem.trim();
    if clean_stem.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "file stem cannot be empty"));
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
        let candidate = unique_keep_both_long(&desired);
        match OpenOptions::new().write(true).create_new(true).open(io_path(&candidate)) {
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

pub(crate) fn validate_destination(sources: &[PathBuf], dir: &Path, policy: ConflictPolicy) -> io::Result<()> {
    let absolute = std::path::absolute(dir)?;
    let mut parent = absolute.as_path();
    let dest = loop {
        match fs::canonicalize(io_path(parent)) {
            Ok(resolved) => break resolved.join(absolute.strip_prefix(parent).map_err(io::Error::other)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => parent = parent.parent().ok_or(error)?,
            Err(error) => return Err(error),
        }
    };
    for src in sources {
        let overwrite = policy == ConflictPolicy::Overwrite;
        if !path_is_dir(src) && !overwrite {
            continue;
        }
        let source = fs::canonicalize(io_path(src))?;
        let recursive = dest.ancestors().any(|p| p.as_os_str().eq_ignore_ascii_case(source.as_os_str()));
        let same_target = overwrite
            && src.file_name().is_some_and(|name| {
                fs::canonicalize(io_path(&dest.join(name))).is_ok_and(|target| target == source)
            });
        if recursive || same_target {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "destination overlaps source"));
        }
    }
    Ok(())
}

/// Copies files and directories into `dest_dir` using 256 KiB streaming buffers.
pub fn copy_items<F: FnMut(TransferProgress)>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    on_progress: F,
) -> io::Result<UndoRecord> {
    let options = TransferRunOptions {
        policy,
        pause: PauseFlag::new(),
        verify_after_copy: false,
    };
    copy_items_with_options(task_id, sources, dest_dir, &options, cancel, on_progress)
}

/// Copies files and directories into `dest_dir` with speed/ETA metering, cooperative pause,
/// optional post-copy byte verification, and failure/elevation reporting (`OP-P0-03`).
pub fn copy_items_with_options<F: FnMut(TransferProgress)>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    options: &TransferRunOptions,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<UndoRecord> {
    validate_destination(sources, dest_dir, options.policy)?;
    let (items_total, bytes_total) = match measure_sources(sources, cancel) {
        Ok(totals) => totals,
        Err(err) => {
            let mut p = TransferProgress::started(task_id, TransferKind::Copy, sources.len(), 0);
            p.dest_dir = Some(dest_dir.to_path_buf());
            p.verify_after_copy = options.verify_after_copy;
            p.cancelled = cancel.is_cancelled() || err.kind() == io::ErrorKind::Interrupted;
            p.failed_or_skipped = true;
            p.finished = true;
            on_progress(p);
            return Err(err);
        }
    };

    let mut progress = TransferProgress::started(task_id, TransferKind::Copy, items_total, bytes_total);
    progress.dest_dir = Some(dest_dir.to_path_buf());
    progress.verify_after_copy = options.verify_after_copy;
    on_progress(progress.clone());

    let mut buf = vec![0u8; STREAM_BUFFER_SIZE];
    let mut speed = SpeedMeter::new();
    speed.record(0);
    let mut journal = CopyJournal::default();
    let mut created_paths = Vec::with_capacity(sources.len());
    let mut first_access_denied: Option<io::Error> = None;

    for src in sources {
        if wait_if_paused_with_progress(&options.pause, cancel, &mut speed, &mut progress, &mut on_progress) {
            return abort_transfer(&mut progress, created_paths, "copy cancelled", &mut on_progress);
        }
        let Some(name) = src.file_name() else {
            progress.failed_or_skipped = true;
            continue;
        };
        let Some(dest) = resolve_conflict_long(&dest_dir.join(name), options.policy)? else {
            progress.failed_or_skipped = true;
            continue;
        };

        let existed_before = path_exists(&dest);
        let mut ctx = CopyContext {
            options,
            cancel,
            buf: &mut buf,
            speed: &mut speed,
            progress: &mut progress,
        };
        let res = if path_is_dir(src) {
            copy_dir_recursive(src, &dest, &mut ctx, &mut on_progress, Some(&mut journal))
        } else {
            copy_file_stream(src, &dest, &mut ctx, &mut on_progress, Some(&mut journal))
        };
        if let Err(err) = res {
            if is_access_denied_error(&err) {
                record_item_failure(&mut progress, src, &err);
                if first_access_denied.is_none() {
                    first_access_denied = Some(err);
                }
                continue;
            }
            return fail_or_cancel_transfer(src, err, &mut progress, created_paths, &mut on_progress);
        }
        created_paths.push(dest.clone());
        if !existed_before {
            journal.created_top_level.push(dest);
        }
    }

    speed.record(progress.bytes_done);
    speed.apply_to_progress(&mut progress);
    progress.created_paths = created_paths;
    progress.finished = true;
    if let Some(err) = first_access_denied {
        progress.failed_or_skipped = true;
        progress.error = Some(err.to_string());
        on_progress(progress);
        return Err(err);
    }
    on_progress(progress);
    Ok(UndoRecord::Copy {
        created: journal.created_top_level,
        created_files: journal.created_files,
        created_dirs: journal.created_dirs,
        overwritten: journal.overwritten,
    })
}

/// Moves files and directories into `dest_dir`, using O(1) rename on same-volume moves.
pub fn move_items<F: FnMut(TransferProgress)>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    on_progress: F,
) -> io::Result<UndoRecord> {
    let options = TransferRunOptions {
        policy,
        pause: PauseFlag::new(),
        verify_after_copy: false,
    };
    move_items_with_options(task_id, sources, dest_dir, &options, cancel, on_progress)
}

/// Moves files and directories into `dest_dir` with cooperative pause, speed/ETA metering,
/// optional cross-volume verification, and failure/elevation reporting (`OP-P0-03`).
pub fn move_items_with_options<F: FnMut(TransferProgress)>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    options: &TransferRunOptions,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<UndoRecord> {
    validate_destination(sources, dest_dir, options.policy)?;
    let mut progress = TransferProgress::started(task_id, TransferKind::Move, sources.len(), 0);
    progress.source_dirs = collect_unique_parents(sources);
    progress.dest_dir = Some(dest_dir.to_path_buf());
    progress.verify_after_copy = options.verify_after_copy;
    on_progress(progress.clone());

    let mut copy_buf: Option<Vec<u8>> = None;
    let mut speed = SpeedMeter::new();
    speed.record(0);
    let mut pairs = Vec::with_capacity(sources.len());
    let mut created_paths = Vec::with_capacity(sources.len());
    let mut overwritten = Vec::new();
    let mut first_access_denied: Option<io::Error> = None;

    for src in sources {
        if wait_if_paused_with_progress(&options.pause, cancel, &mut speed, &mut progress, &mut on_progress) {
            return abort_transfer(&mut progress, created_paths, "move cancelled", &mut on_progress);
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
        let Some(dest) = resolve_conflict_long(&desired, options.policy)? else {
            progress.failed_or_skipped = true;
            continue;
        };
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(io_path(parent))?;
        }

        progress.current_item = name.to_string_lossy().into_owned();
        let overwrite_existing = options.policy == ConflictPolicy::Overwrite && path_exists(&dest);
        match move_single_item(
            src,
            &dest,
            overwrite_existing,
            options,
            cancel,
            &mut copy_buf,
            &mut speed,
            &mut progress,
            &mut on_progress,
        ) {
            Ok(Some(backup)) => overwritten.push(backup),
            Ok(None) => {}
            Err(err) if is_access_denied_error(&err) => {
                record_item_failure(&mut progress, src, &err);
                if first_access_denied.is_none() {
                    first_access_denied = Some(err);
                }
                continue;
            }
            Err(err) => {
                return fail_or_cancel_transfer(src, err, &mut progress, created_paths, &mut on_progress);
            }
        }
        created_paths.push(dest.clone());
        pairs.push((src.clone(), dest));
    }

    speed.record(progress.bytes_done);
    speed.apply_to_progress(&mut progress);
    progress.created_paths = created_paths;
    progress.finished = true;
    if let Some(err) = first_access_denied {
        progress.failed_or_skipped = true;
        progress.error = Some(err.to_string());
        on_progress(progress);
        return Err(err);
    }
    on_progress(progress);
    Ok(UndoRecord::Move { pairs, overwritten })
}

fn abort_transfer<F: FnMut(TransferProgress), T>(
    progress: &mut TransferProgress,
    created_paths: Vec<PathBuf>,
    msg: &str,
    on_progress: &mut F,
) -> io::Result<T> {
    progress.cancelled = true;
    progress.failed_or_skipped = true;
    progress.paused = false;
    progress.created_paths = created_paths;
    progress.finished = true;
    on_progress(progress.clone());
    Err(io::Error::new(io::ErrorKind::Interrupted, msg))
}

fn fail_or_cancel_transfer<F: FnMut(TransferProgress), T>(
    src: &Path,
    err: io::Error,
    progress: &mut TransferProgress,
    created_paths: Vec<PathBuf>,
    on_progress: &mut F,
) -> io::Result<T> {
    if err.kind() == io::ErrorKind::Interrupted {
        return abort_transfer(progress, created_paths, "transfer cancelled", on_progress);
    }
    if is_access_denied_error(&err) || is_sharing_violation_error(&err) {
        record_item_failure(progress, src, &err);
    } else {
        progress.failed_or_skipped = true;
    }
    progress.error = Some(err.to_string());
    progress.paused = false;
    progress.created_paths = created_paths;
    progress.finished = true;
    on_progress(progress.clone());
    Err(err)
}

fn collect_unique_parents(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in paths {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let key = parent.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
            if seen.insert(key) {
                out.push(parent.to_path_buf());
            }
        }
    }
    out
}

/// Permanently deletes the provided files or directories (bypassing Recycle Bin).
pub fn permanent_delete<F: FnMut(TransferProgress)>(
    task_id: u64,
    paths: &[PathBuf],
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<usize> {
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
        progress.current_item = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        remove_path(path)?;
        removed += 1;
        progress.items_done = removed;
        on_progress(progress.clone());
    }

    progress.finished = true;
    on_progress(progress);
    Ok(removed)
}

#[allow(clippy::too_many_arguments)]
fn move_single_item<F: FnMut(TransferProgress)>(
    src: &Path,
    dest: &Path,
    overwrite_existing: bool,
    options: &TransferRunOptions,
    cancel: &CancelToken,
    copy_buf: &mut Option<Vec<u8>>,
    speed: &mut SpeedMeter,
    progress: &mut TransferProgress,
    on_progress: &mut F,
) -> io::Result<Option<OverwrittenBackup>> {
    if overwrite_existing {
        let staged_old = unique_sibling_path(dest, "old")?;
        fs::rename(io_path(dest), io_path(&staged_old))?;
        match fs::rename(io_path(src), io_path(dest)) {
            Ok(()) => {
                let backup = relocate_backup_to_undo_store(&staged_old);
                let (replaced_len, replaced_modified_nanos) = capture_file_identity(dest).unwrap_or((0, None));
                progress.items_done += 1;
                on_progress(progress.clone());
                return Ok(Some(OverwrittenBackup {
                    target: dest.to_path_buf(),
                    backup,
                    replaced_len,
                    replaced_modified_nanos,
                }));
            }
            Err(err) => {
                if let Err(rb_err) = fs::rename(io_path(&staged_old), io_path(dest)) {
                    eprintln!("[shell-files::transfer] rollback {} -> {}: {rb_err}", staged_old.display(), dest.display());
                }
                if !is_cross_device_error(&err) {
                    return Err(err);
                }
            }
        }
    } else {
        match fs::rename(io_path(src), io_path(dest)) {
            Ok(()) => {
                progress.items_done += 1;
                on_progress(progress.clone());
                return Ok(None);
            }
            Err(err) if !is_cross_device_error(&err) => return Err(err),
            Err(_) => {}
        }
    }

    let (cnt, sz) = measure_single(src, cancel)?;
    progress.items_total = progress.items_total.saturating_sub(1).saturating_add(cnt.max(1));
    progress.bytes_total = progress.bytes_total.saturating_add(sz);
    on_progress(progress.clone());

    let buf = copy_buf.get_or_insert_with(|| vec![0u8; STREAM_BUFFER_SIZE]);
    let mut ctx = CopyContext { options, cancel, buf, speed, progress };
    cross_volume_move_with_staging(src, dest, overwrite_existing, &mut ctx, on_progress)
}

fn cross_volume_move_with_staging<F: FnMut(TransferProgress)>(
    src: &Path,
    dest: &Path,
    overwrite_existing: bool,
    ctx: &mut CopyContext<'_>,
    on_progress: &mut F,
) -> io::Result<Option<OverwrittenBackup>> {
    let staged_new = unique_sibling_path(dest, "move")?;
    let copy_res = if path_is_dir(src) {
        copy_dir_recursive(src, &staged_new, ctx, on_progress, None)
    } else {
        copy_file_stream(src, &staged_new, ctx, on_progress, None)
    };
    if let Err(err) = copy_res {
        let _ = remove_path(&staged_new);
        return Err(err);
    }

    let staged_old = if overwrite_existing && path_exists(dest) {
        let old = unique_sibling_path(dest, "old")?;
        if let Err(err) = fs::rename(io_path(dest), io_path(&old)) {
            let _ = remove_path(&staged_new);
            return Err(err);
        }
        Some(old)
    } else {
        None
    };

    if let Err(err) = fs::rename(io_path(&staged_new), io_path(dest)) {
        if let Some(old) = staged_old
            && let Err(rb_err) = fs::rename(io_path(&old), io_path(dest))
        {
            eprintln!("[shell-files::transfer] rollback {} -> {}: {rb_err}", old.display(), dest.display());
        }
        let _ = remove_path(&staged_new);
        return Err(err);
    }

    if let Err(err) = remove_path(src) {
        let _ = remove_path(dest);
        if let Some(old) = staged_old
            && let Err(rb_err) = fs::rename(io_path(&old), io_path(dest))
        {
            eprintln!("[shell-files::transfer] rollback after src rm {} -> {}: {rb_err}", old.display(), dest.display());
        }
        return Err(err);
    }

    Ok(staged_old.map(|old| {
        let backup = relocate_backup_to_undo_store(&old);
        let (replaced_len, replaced_modified_nanos) = capture_file_identity(dest).unwrap_or((0, None));
        OverwrittenBackup { target: dest.to_path_buf(), backup, replaced_len, replaced_modified_nanos }
    }))
}

fn copy_dir_recursive<F: FnMut(TransferProgress)>(
    src: &Path,
    dest: &Path,
    ctx: &mut CopyContext<'_>,
    on_progress: &mut F,
    journal: Option<&mut CopyJournal>,
) -> io::Result<()> {
    copy_dir_recursive_depth(src, dest, ctx, on_progress, journal, 0)
}

pub(crate) fn is_reparse_or_symlink_meta(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (meta.file_attributes() & 0x0400) != 0 {
            return true;
        }
    }
    false
}

fn is_symlink_or_reparse_dir(path: &Path) -> bool {
    fs::symlink_metadata(io_path(path)).is_ok_and(|meta| is_reparse_or_symlink_meta(&meta))
}

fn copy_dir_recursive_depth<F: FnMut(TransferProgress)>(
    src: &Path,
    dest: &Path,
    ctx: &mut CopyContext<'_>,
    on_progress: &mut F,
    mut journal: Option<&mut CopyJournal>,
    depth: usize,
) -> io::Result<()> {
    if depth > MAX_DIR_COPY_DEPTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("directory copy exceeded max depth ({MAX_DIR_COPY_DEPTH}): {}", src.display()),
        ));
    }
    if is_symlink_or_reparse_dir(src) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing to recursively copy directory symlink/junction: {}", src.display()),
        ));
    }
    if let (Ok(canon_src), Some(parent)) = (fs::canonicalize(io_path(src)), dest.parent())
        && let Ok(canon_parent) = fs::canonicalize(io_path(parent))
        && canon_parent.starts_with(&canon_src)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing cyclic copy of `{}` into descendant `{}`", src.display(), dest.display()),
        ));
    }
    if let Ok(meta) = fs::symlink_metadata(io_path(dest)) {
        if !meta.is_dir() {
            if ctx.options.policy != ConflictPolicy::Overwrite {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("destination exists as a file: {}", dest.display())));
            }
            let backup = stage_overwrite_backup(dest)?;
            if let Err(err) = fs::create_dir(io_path(dest)) {
                let _ = restore_backup_best_effort(&backup, dest);
                return Err(err);
            }
            if let Some(j) = journal.as_deref_mut() {
                j.created_dirs.push(dest.to_path_buf());
                j.overwritten.push(OverwrittenBackup { target: dest.to_path_buf(), backup, replaced_len: 0, replaced_modified_nanos: None });
            }
        }
    } else if let Some(j) = journal.as_deref_mut() {
        create_dir_all_tracking(dest, &mut j.created_dirs)?;
    } else {
        fs::create_dir_all(io_path(dest))?;
    }

    for entry in fs::read_dir(io_path(src))? {
        if wait_if_paused_with_progress(&ctx.options.pause, ctx.cancel, ctx.speed, ctx.progress, on_progress) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        let entry = entry?;
        let child_name = entry.file_name();
        let child_src = src.join(&child_name);
        let Some(child_dest) = resolve_conflict_long(&dest.join(&child_name), ctx.options.policy)? else {
            continue;
        };
        if path_is_dir(&child_src) {
            copy_dir_recursive_depth(&child_src, &child_dest, ctx, on_progress, journal.as_deref_mut(), depth + 1)?;
        } else {
            copy_file_stream(&child_src, &child_dest, ctx, on_progress, journal.as_deref_mut())?;
        }
    }
    Ok(())
}

fn copy_file_stream<F: FnMut(TransferProgress)>(
    src: &Path,
    dest: &Path,
    ctx: &mut CopyContext<'_>,
    on_progress: &mut F,
    mut journal: Option<&mut CopyJournal>,
) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        if let Some(j) = journal.as_deref_mut() {
            create_dir_all_tracking(parent, &mut j.created_dirs)?;
        } else {
            fs::create_dir_all(io_path(parent))?;
        }
    }
    ctx.progress.current_item = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();

    let mut reader = File::open(io_path(src))?;
    let (staging_path, mut writer) = create_staging_file_next_to(dest)?;
    let stream_res: io::Result<()> = (|| {
        loop {
            if wait_if_paused_with_progress(&ctx.options.pause, ctx.cancel, ctx.speed, ctx.progress, on_progress) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
            }
            let n = reader.read(ctx.buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&ctx.buf[..n])?;
            ctx.progress.bytes_done = ctx.progress.bytes_done.saturating_add(n as u64);
            ctx.speed.record(ctx.progress.bytes_done);
            ctx.speed.apply_to_progress(ctx.progress);
            on_progress(ctx.progress.clone());
        }
        writer.flush()
    })();
    drop(writer);
    if let Err(err) = stream_res {
        let _ = fs::remove_file(io_path(&staging_path));
        return Err(err);
    }

    if ctx.options.verify_after_copy {
        match verify_copied_file_bytes(src, &staging_path, ctx.cancel) {
            Ok(true) => {}
            Ok(false) => {
                let _ = fs::remove_file(io_path(&staging_path));
                return Err(io::Error::other(format!("post-copy byte verification mismatch: {}", dest.display())));
            }
            Err(err) => {
                let _ = fs::remove_file(io_path(&staging_path));
                return Err(err);
            }
        }
    }

    commit_staged_copy(&staging_path, dest, journal)?;
    ctx.progress.items_done += 1;
    ctx.speed.record(ctx.progress.bytes_done);
    ctx.speed.apply_to_progress(ctx.progress);
    on_progress(ctx.progress.clone());
    Ok(())
}

fn commit_staged_copy(staging_path: &Path, dest: &Path, journal: Option<&mut CopyJournal>) -> io::Result<()> {
    if path_exists(dest) {
        let backup = match stage_overwrite_backup(dest) {
            Ok(b) => b,
            Err(err) => {
                let _ = fs::remove_file(io_path(staging_path));
                return Err(err);
            }
        };
        if let Err(err) = fs::rename(io_path(staging_path), io_path(dest)) {
            let _ = restore_backup_best_effort(&backup, dest);
            let _ = fs::remove_file(io_path(staging_path));
            return Err(err);
        }
        if let Some(j) = journal {
            let (replaced_len, replaced_modified_nanos) = capture_file_identity(dest).unwrap_or((0, None));
            j.overwritten.push(OverwrittenBackup { target: dest.to_path_buf(), backup, replaced_len, replaced_modified_nanos });
        } else {
            let _ = remove_path(&backup);
        }
    } else {
        if let Err(err) = fs::rename(io_path(staging_path), io_path(dest)) {
            let _ = fs::remove_file(io_path(staging_path));
            return Err(err);
        }
        if let Some(j) = journal {
            let (len, modified_nanos) = capture_file_identity(dest).unwrap_or((0, None));
            j.created_files.push(CreatedFileIdentity { path: dest.to_path_buf(), len, modified_nanos });
        }
    }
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
    let meta = fs::symlink_metadata(io_path(path))?;
    let modified_nanos = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos());
    Ok((meta.len(), modified_nanos))
}

pub(crate) fn create_dir_all_tracking(dir: &Path, created_dirs: &mut Vec<PathBuf>) -> io::Result<()> {
    if dir.as_os_str().is_empty() || path_exists(dir) {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut cur = dir;
    while !cur.as_os_str().is_empty() && !path_exists(cur) {
        missing.push(cur.to_path_buf());
        match cur.parent() {
            Some(parent) if parent != cur => cur = parent,
            _ => break,
        }
    }
    for path in missing.into_iter().rev() {
        match fs::create_dir(io_path(&path)) {
            Ok(()) => created_dirs.push(path),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && path_is_dir(&path) => {}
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
        if !path_exists(&candidate) {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("unable to allocate staging path under {}", parent.display())))
}

fn create_staging_file_next_to(dest: &Path) -> io::Result<(PathBuf, File)> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".nanofiles-part-{pid}-{seq}.tmp"));
        match OpenOptions::new().write(true).create_new(true).open(io_path(&candidate)) {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("unable to allocate staging file under {}", parent.display())))
}

fn allocate_undo_backup_path() -> io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("nanofiles-undo-backups");
    fs::create_dir_all(io_path(&dir))?;
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!("bak-{pid}-{seq}"));
        if !path_exists(&candidate) {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "unable to allocate undo backup path"))
}

pub(crate) fn stage_overwrite_backup(dest: &Path) -> io::Result<PathBuf> {
    if let Ok(backup_in_temp) = allocate_undo_backup_path() {
        match fs::rename(io_path(dest), io_path(&backup_in_temp)) {
            Ok(()) => return Ok(backup_in_temp),
            Err(err) if !is_cross_device_error(&err) => return Err(err),
            Err(_) => {}
        }
    }
    let sibling = unique_sibling_path(dest, "bak")?;
    fs::rename(io_path(dest), io_path(&sibling))?;
    Ok(sibling)
}

fn relocate_backup_to_undo_store(staged_old: &Path) -> PathBuf {
    if let Ok(backup_in_temp) = allocate_undo_backup_path()
        && fs::rename(io_path(staged_old), io_path(&backup_in_temp)).is_ok()
    {
        return backup_in_temp;
    }
    staged_old.to_path_buf()
}

pub(crate) fn restore_backup_best_effort(backup: &Path, target: &Path) -> io::Result<()> {
    match fs::rename(io_path(backup), io_path(target)) {
        Ok(()) => Ok(()),
        Err(err) if is_cross_device_error(&err) => {
            let meta = fs::symlink_metadata(io_path(backup))?;
            if meta.is_dir() {
                let mut buf = vec![0u8; STREAM_BUFFER_SIZE];
                let mut speed = SpeedMeter::new();
                let mut progress = TransferProgress::started(0, TransferKind::Copy, 1, 0);
                let opts = TransferRunOptions { policy: ConflictPolicy::Overwrite, pause: PauseFlag::new(), verify_after_copy: false };
                let cancel = CancelToken::new();
                let mut ctx = CopyContext { options: &opts, cancel: &cancel, buf: &mut buf, speed: &mut speed, progress: &mut progress };
                copy_dir_recursive(backup, target, &mut ctx, &mut |_| {}, None)?;
                let _ = fs::remove_dir_all(io_path(backup));
            } else {
                fs::copy(io_path(backup), io_path(target))?;
                let _ = fs::remove_file(io_path(backup));
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

pub(crate) fn measure_sources(sources: &[PathBuf], cancel: &CancelToken) -> io::Result<(usize, u64)> {
    let mut count = 0usize;
    let mut bytes = 0u64;
    for src in sources {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "measure cancelled"));
        }
        let (c, b) = measure_single(src, cancel)?;
        count += c;
        bytes = bytes.saturating_add(b);
    }
    Ok((count, bytes))
}

fn measure_single(path: &Path, cancel: &CancelToken) -> io::Result<(usize, u64)> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "measure cancelled"));
    }
    let root = io_path(path);
    let Ok(meta) = fs::symlink_metadata(&root) else {
        return Ok((0, 0));
    };
    if is_reparse_or_symlink_meta(&meta) {
        return Ok((1, 0));
    }
    if !meta.is_dir() {
        return Ok((1, meta.len()));
    }
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![(root, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "measure cancelled"));
        }
        let Ok(iter) = fs::read_dir(&dir) else { continue };
        for entry in iter.flatten() {
            if cancel.is_cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "measure cancelled"));
            }
            let child = entry.path();
            let Ok(m) = fs::symlink_metadata(&child) else { continue };
            if is_reparse_or_symlink_meta(&m) {
                count += 1;
            } else if m.is_dir() {
                if depth < MAX_DIR_COPY_DEPTH {
                    stack.push((child, depth + 1));
                }
            } else {
                count += 1;
                bytes = bytes.saturating_add(m.len());
            }
        }
    }
    Ok((count.max(1), bytes))
}

fn remove_path(path: &Path) -> io::Result<()> {
    let target = io_path(path);
    let meta = fs::symlink_metadata(&target)?;
    #[cfg(windows)]
    let is_dir_attr = {
        use std::os::windows::fs::MetadataExt;
        (meta.file_attributes() & 0x10) != 0
    };
    #[cfg(not(windows))]
    let is_dir_attr = meta.is_dir();
    if is_dir_attr {
        if is_reparse_or_symlink_meta(&meta) {
            fs::remove_dir(&target)
        } else {
            fs::remove_dir_all(&target)
        }
    } else {
        fs::remove_file(&target)
    }
}
