//! Disk-aware parallel Win32 `CopyFile2` transfer engine, `SpeedMeter` sliding-window throughput
//! estimator, and shared transfer options/error helpers (`OP-P0-03`, `OP-P1-01`).

use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::{
    COPY_FILE_NO_BUFFERING, COPYFILE_FLAGS, COPYFILE2_CALLBACK_CHUNK_FINISHED,
    COPYFILE2_EXTENDED_PARAMETERS, COPYFILE2_MESSAGE, COPYFILE2_MESSAGE_ACTION,
    COPYFILE2_PROGRESS_CANCEL, COPYFILE2_PROGRESS_CONTINUE, CopyFile2, FILE_ATTRIBUTE_ARCHIVE,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM,
    FILE_FLAGS_AND_ATTRIBUTES, GetDriveTypeW, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
    SetFileAttributesW,
};
use windows::core::PCWSTR;

use crate::fs_listing::dir_size_cache::volume_has_seek_penalty;
use crate::model::path_ext::{
    encode_wide_extended_path, strip_extended_prefix, to_extended_win32_path,
};
use crate::model::{
    ConflictPolicy, CreatedFileIdentity, OverwrittenBackup, TransferItemFailure, TransferKind,
    TransferProgress, UndoRecord,
};

use super::cancel::{CancelToken, PauseFlag};
use super::hash_and_compare::verify_copied_file_bytes;
use super::transfer::{
    MAX_DIR_COPY_DEPTH, STREAM_BUFFER_SIZE, capture_file_identity, create_dir_all_tracking,
    is_reparse_or_symlink_meta, resolve_conflict_long, restore_backup_best_effort,
    stage_overwrite_backup, validate_destination,
};

const SPEED_WINDOW: Duration = Duration::from_millis(3500);
const LARGE_FILE_THRESHOLD_BYTES: u64 = 1024 * 1024;
const NO_BUFFERING_THRESHOLD_BYTES: u64 = 256 * 1024 * 1024;
const COPY_FILE_REQUEST_COMPRESSED_TRAFFIC: u32 = 0x1000_0000;
const DRIVE_REMOTE: u32 = 4;
const ERROR_NOT_SUPPORTED_CODE: u32 = 50;
const ERROR_INVALID_PARAMETER_CODE: u32 = 87;
const ERROR_REQUEST_ABORTED_CODE: u32 = 1235;
const PRESERVED_DIR_ATTR_MASK: u32 =
    FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0 | FILE_ATTRIBUTE_ARCHIVE.0;

#[inline]
fn lock_ok<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[inline]
fn into_ok<T>(m: Mutex<T>) -> T {
    m.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Options controlling conflict resolution, cooperative pause, and post-copy verification (`OP-P0-03`).
#[derive(Debug, Clone)]
pub struct TransferRunOptions {
    pub policy: ConflictPolicy,
    pub pause: PauseFlag,
    pub verify_after_copy: bool,
}

impl Default for TransferRunOptions {
    fn default() -> Self {
        Self { policy: ConflictPolicy::Ask, pause: PauseFlag::new(), verify_after_copy: false }
    }
}

/// 3.5-second sliding ring-buffer throughput & ETA estimator (`OP-P0-03`).
#[derive(Debug, Clone, Default)]
pub struct SpeedMeter {
    samples: VecDeque<(Instant, u64)>,
}

impl SpeedMeter {
    #[must_use]
    pub fn new() -> Self {
        Self { samples: VecDeque::with_capacity(64) }
    }

    pub fn record(&mut self, bytes_done: u64) {
        self.record_at(Instant::now(), bytes_done);
    }

    pub fn record_at(&mut self, at: Instant, bytes_done: u64) {
        if let Some((last_t, last_b)) = self.samples.back_mut()
            && at <= *last_t
        {
            *last_b = (*last_b).max(bytes_done);
            return;
        }
        self.samples.push_back((at, bytes_done));
        while self.samples.len() > 2 {
            if self.samples.front().is_some_and(|(t, _)| at.saturating_duration_since(*t) > SPEED_WINDOW) {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn on_resume(&mut self, current_bytes: u64) {
        self.samples.clear();
        self.samples.push_back((Instant::now(), current_bytes));
    }

    #[must_use]
    pub fn bytes_per_sec(&self) -> u64 {
        let (Some(&(first_t, first_b)), Some(&(last_t, last_b))) = (self.samples.front(), self.samples.back()) else {
            return 0;
        };
        let dt_secs = last_t.saturating_duration_since(first_t).as_secs_f64();
        if dt_secs <= f64::EPSILON || last_b <= first_b {
            return 0;
        }
        ((last_b - first_b) as f64 / dt_secs).round().max(0.0) as u64
    }

    #[must_use]
    pub fn eta_secs(&self, bytes_done: u64, bytes_total: u64) -> Option<u64> {
        if bytes_total == 0 {
            return None;
        }
        if bytes_done >= bytes_total {
            return Some(0);
        }
        let bps = self.bytes_per_sec();
        (bps > 0).then(|| (bytes_total - bytes_done).div_ceil(bps))
    }

    pub fn apply_to_progress(&self, progress: &mut TransferProgress) {
        progress.bytes_per_sec = self.bytes_per_sec();
        progress.eta_secs = self.eta_secs(progress.bytes_done, progress.bytes_total);
    }
}

/// Storage media classification guiding copy/purge worker concurrency (`OP-P1-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferMediaKind {
    SsdLocal,
    SmbNetwork,
    HddLocal,
}

/// Disk-aware concurrency plan computed from source & destination volumes (`OP-P1-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskConcurrencyPlan {
    pub media_kind: TransferMediaKind,
    pub max_workers: usize,
    pub target_is_smb: bool,
}

/// Probes source and destination volumes (`SmbNetwork` -> 4, `HddLocal` -> 1, `SsdLocal` -> `min(8, cores)`).
#[must_use]
pub fn probe_transfer_concurrency(src: &Path, dst: &Path) -> DiskConcurrencyPlan {
    let src_smb = is_smb_or_network_path(src);
    let dst_smb = is_smb_or_network_path(dst);
    if src_smb || dst_smb {
        return DiskConcurrencyPlan { media_kind: TransferMediaKind::SmbNetwork, max_workers: 4, target_is_smb: dst_smb };
    }
    if volume_has_seek_penalty(src) || volume_has_seek_penalty(dst) {
        return DiskConcurrencyPlan { media_kind: TransferMediaKind::HddLocal, max_workers: 1, target_is_smb: false };
    }
    let cores = usize::from(thread::available_parallelism().unwrap_or(std::num::NonZeroUsize::MIN));
    DiskConcurrencyPlan { media_kind: TransferMediaKind::SsdLocal, max_workers: cores.clamp(1, 8), target_is_smb: false }
}

pub(crate) fn is_access_denied_error(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5)
}

pub(crate) fn is_sharing_violation_error(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32 | 33))
}

pub(crate) fn record_item_failure(progress: &mut TransferProgress, path: &Path, err: &io::Error) {
    let needs_elevation = is_access_denied_error(err);
    progress.failed_or_skipped = true;
    progress.failed_items.push(TransferItemFailure {
        path: path.to_path_buf(),
        reason: err.to_string(),
        locking_processes: Vec::new(),
        needs_elevation,
    });
    if needs_elevation && !progress.elevation_candidates.iter().any(|p| p == path) {
        progress.elevation_candidates.push(path.to_path_buf());
    }
}

pub(crate) fn wait_if_paused_with_progress<F: FnMut(TransferProgress)>(
    pause: &PauseFlag,
    cancel: &CancelToken,
    speed: &mut SpeedMeter,
    progress: &mut TransferProgress,
    on_progress: &mut F,
) -> bool {
    if cancel.is_cancelled() {
        return true;
    }
    if !pause.is_paused() {
        return false;
    }
    progress.paused = true;
    on_progress(progress.clone());
    let cancelled = pause.wait_if_paused(cancel);
    progress.paused = false;
    if !cancelled {
        speed.on_resume(progress.bytes_done);
        on_progress(progress.clone());
    }
    cancelled
}

#[derive(Debug, Clone)]
struct FileCopyTask {
    src: PathBuf,
    dst: PathBuf,
    size: u64,
    parent_key: PathBuf,
    existed_before: bool,
    top_level_new: bool,
}

#[derive(Default)]
struct FastCopyJournal {
    created_top_level: Vec<PathBuf>,
    created_files: Vec<CreatedFileIdentity>,
    created_dirs: Vec<PathBuf>,
    overwritten: Vec<OverwrittenBackup>,
    created_paths: Vec<PathBuf>,
}

struct SharedCopyState<'a, F> {
    queue: Mutex<VecDeque<FileCopyTask>>,
    journal: Mutex<FastCopyJournal>,
    bytes_done: AtomicU64,
    items_done: AtomicU64,
    failed: AtomicBool,
    first_error: Mutex<Option<io::Error>>,
    speed: Mutex<SpeedMeter>,
    progress: Mutex<TransferProgress>,
    on_progress: Mutex<&'a mut F>,
    last_emit: Mutex<Instant>,
    target_is_smb: bool,
    verify_after_copy: bool,
}

/// High-throughput disk-aware parallel copy engine using Win32 `CopyFile2`, pre-created directory
/// trees with attribute preservation, large-first + parent-folder round-robin scheduling,
/// ReFS block-cloning support, SMB compressed traffic hints, and lossless undo journaling (`OP-P1-01`).
pub fn fast_copy_items<F: FnMut(TransferProgress) + Send>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    options: &TransferRunOptions,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<UndoRecord> {
    validate_destination(sources, dest_dir, options.policy)?;
    if cancel.is_cancelled() {
        let mut p = TransferProgress::started(task_id, TransferKind::Copy, sources.len(), 0);
        p.dest_dir = Some(dest_dir.to_path_buf());
        p.verify_after_copy = options.verify_after_copy;
        p.cancelled = true;
        p.failed_or_skipped = true;
        p.finished = true;
        on_progress(p);
        return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
    }

    let mut journal = FastCopyJournal::default();
    let mut skipped_any = false;
    let file_tasks = plan_and_prepare_tree(sources, dest_dir, options.policy, cancel, &mut journal, &mut skipped_any)?;

    let bytes_total: u64 = file_tasks.iter().map(|t| t.size).sum();
    let items_total = file_tasks.len();
    let scheduled = schedule_copy_tasks(file_tasks);

    let mut progress = TransferProgress::started(task_id, TransferKind::Copy, items_total, bytes_total);
    progress.dest_dir = Some(dest_dir.to_path_buf());
    progress.verify_after_copy = options.verify_after_copy;
    progress.failed_or_skipped = skipped_any;
    on_progress(progress.clone());

    let plan = sources.first().map_or(
        DiskConcurrencyPlan { media_kind: TransferMediaKind::SsdLocal, max_workers: 1, target_is_smb: is_smb_or_network_path(dest_dir) },
        |first| probe_transfer_concurrency(first, dest_dir),
    );
    let worker_count = if scheduled.len() <= 1 { 1 } else { plan.max_workers.min(scheduled.len()).max(1) };

    let mut speed = SpeedMeter::new();
    speed.record(0);
    let shared = SharedCopyState {
        queue: Mutex::new(scheduled),
        journal: Mutex::new(journal),
        bytes_done: AtomicU64::new(0),
        items_done: AtomicU64::new(0),
        failed: AtomicBool::new(false),
        first_error: Mutex::new(None),
        speed: Mutex::new(speed),
        progress: Mutex::new(progress),
        on_progress: Mutex::new(&mut on_progress),
        last_emit: Mutex::new(Instant::now()),
        target_is_smb: plan.target_is_smb,
        verify_after_copy: options.verify_after_copy,
    };

    thread::scope(|scope| {
        for _ in 0..worker_count {
            let s = &shared;
            scope.spawn(move || copy_worker_loop(s, &options.pause, cancel));
        }
    });

    finalize_fast_copy(shared, cancel)
}

fn finalize_fast_copy<F: FnMut(TransferProgress)>(
    shared: SharedCopyState<'_, F>,
    cancel: &CancelToken,
) -> io::Result<UndoRecord> {
    let journal = into_ok(shared.journal);
    let mut final_progress = into_ok(shared.progress);
    final_progress.bytes_done = shared.bytes_done.load(Ordering::Acquire);
    final_progress.items_done = shared.items_done.load(Ordering::Acquire) as usize;
    final_progress.created_paths = journal.created_paths;
    final_progress.paused = false;
    final_progress.finished = true;

    let mut speed = into_ok(shared.speed);
    speed.record(final_progress.bytes_done);
    speed.apply_to_progress(&mut final_progress);

    let cb = into_ok(shared.on_progress);
    if cancel.is_cancelled() {
        final_progress.cancelled = true;
        final_progress.failed_or_skipped = true;
        cb(final_progress);
        return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
    }
    if shared.failed.load(Ordering::Acquire) || !final_progress.elevation_candidates.is_empty() {
        let err = into_ok(shared.first_error).unwrap_or_else(|| io::Error::other("fast copy failed"));
        final_progress.failed_or_skipped = true;
        final_progress.error = Some(err.to_string());
        cb(final_progress);
        return Err(err);
    }

    cb(final_progress);
    Ok(UndoRecord::Copy {
        created: journal.created_top_level,
        created_files: journal.created_files,
        created_dirs: journal.created_dirs,
        overwritten: journal.overwritten,
    })
}

fn plan_and_prepare_tree(
    sources: &[PathBuf],
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    journal: &mut FastCopyJournal,
    skipped_any: &mut bool,
) -> io::Result<Vec<FileCopyTask>> {
    let mut tasks = Vec::new();
    let mut dir_stack: Vec<(PathBuf, PathBuf, usize)> = Vec::new();

    for src in sources {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        let Some(name) = src.file_name() else {
            *skipped_any = true;
            continue;
        };
        let Some(dest) = resolve_conflict_long(&dest_dir.join(name), policy)? else {
            *skipped_any = true;
            continue;
        };

        let src_meta = fs::symlink_metadata(to_extended_win32_path(src))?;
        let existed_before = fs::symlink_metadata(to_extended_win32_path(&dest)).is_ok();
        if src_meta.is_dir() {
            if is_reparse_or_symlink_meta(&src_meta) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("refusing to copy directory symlink/junction: {}", src.display())));
            }
            prepare_destination_dir(src, &dest, policy, journal)?;
            journal.created_paths.push(dest.clone());
            if !existed_before {
                journal.created_top_level.push(dest.clone());
            }
            dir_stack.push((src.clone(), dest, 0));
        } else {
            if let Some(parent) = dest.parent() {
                create_dir_all_tracking(parent, &mut journal.created_dirs)?;
            }
            tasks.push(FileCopyTask {
                src: src.clone(),
                dst: dest.clone(),
                size: src_meta.len(),
                parent_key: dest.parent().unwrap_or(dest_dir).to_path_buf(),
                existed_before,
                top_level_new: !existed_before,
            });
            journal.created_paths.push(dest);
        }
    }

    while let Some((cur_src, cur_dst, depth)) = dir_stack.pop() {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        if depth >= MAX_DIR_COPY_DEPTH {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("directory copy exceeded max depth ({MAX_DIR_COPY_DEPTH})")));
        }
        for entry_res in fs::read_dir(to_extended_win32_path(&cur_src))? {
            if cancel.is_cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
            }
            let entry = entry_res?;
            let child_name = entry.file_name();
            let child_src = cur_src.join(&child_name);
            let Some(child_dst) = resolve_conflict_long(&cur_dst.join(&child_name), policy)? else {
                *skipped_any = true;
                continue;
            };
            let meta = fs::symlink_metadata(to_extended_win32_path(&child_src))?;
            if meta.is_dir() {
                if is_reparse_or_symlink_meta(&meta) {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("refusing to copy directory symlink/junction: {}", child_src.display())));
                }
                prepare_destination_dir(&child_src, &child_dst, policy, journal)?;
                dir_stack.push((child_src, child_dst, depth + 1));
            } else {
                let existed = fs::symlink_metadata(to_extended_win32_path(&child_dst)).is_ok();
                tasks.push(FileCopyTask {
                    src: child_src,
                    dst: child_dst,
                    size: meta.len(),
                    parent_key: cur_dst.clone(),
                    existed_before: existed,
                    top_level_new: false,
                });
            }
        }
    }
    Ok(tasks)
}

fn prepare_destination_dir(
    src_dir: &Path,
    dst_dir: &Path,
    policy: ConflictPolicy,
    journal: &mut FastCopyJournal,
) -> io::Result<()> {
    let dst_io = to_extended_win32_path(dst_dir);
    if let Ok(meta) = fs::symlink_metadata(&dst_io) {
        if !meta.is_dir() {
            if policy != ConflictPolicy::Overwrite {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("destination exists as a file: {}", dst_dir.display())));
            }
            let backup = stage_overwrite_backup(dst_dir)?;
            if let Err(err) = fs::create_dir(&dst_io) {
                if let Err(rb) = restore_backup_best_effort(&backup, dst_dir) {
                    eprintln!("[shell-files::fast_copy] restore dir clash backup failed: {rb}");
                }
                return Err(err);
            }
            journal.created_dirs.push(dst_dir.to_path_buf());
            journal.overwritten.push(OverwrittenBackup { target: dst_dir.to_path_buf(), backup, replaced_len: 0, replaced_modified_nanos: None });
        }
    } else {
        create_dir_all_tracking(dst_dir, &mut journal.created_dirs)?;
    }
    preserve_directory_attributes(src_dir, dst_dir);
    Ok(())
}

fn preserve_directory_attributes(src_dir: &Path, dst_dir: &Path) {
    let src_wide = encode_wide_extended_path(src_dir);
    // SAFETY: `src_wide` is NUL-terminated UTF-16.
    let src_attrs = unsafe { GetFileAttributesW(PCWSTR(src_wide.as_ptr())) };
    if src_attrs == INVALID_FILE_ATTRIBUTES {
        return;
    }
    let keep = src_attrs & PRESERVED_DIR_ATTR_MASK;
    if keep == 0 {
        return;
    }
    let dst_wide = encode_wide_extended_path(dst_dir);
    // SAFETY: `dst_wide` is NUL-terminated UTF-16.
    let dst_attrs = unsafe { GetFileAttributesW(PCWSTR(dst_wide.as_ptr())) };
    if dst_attrs == INVALID_FILE_ATTRIBUTES {
        return;
    }
    let desired = (dst_attrs & !PRESERVED_DIR_ATTR_MASK) | keep;
    if desired != dst_attrs {
        // SAFETY: `dst_wide` is NUL-terminated UTF-16 and `desired` is a valid attribute bitmask.
        unsafe {
            let _ = SetFileAttributesW(PCWSTR(dst_wide.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(desired));
        }
    }
}

/// Schedules large files (`>= 1 MiB`) first and round-robins small files across parent folders.
fn schedule_copy_tasks(tasks: Vec<FileCopyTask>) -> VecDeque<FileCopyTask> {
    let mut large = Vec::new();
    let mut small_by_parent: BTreeMap<PathBuf, VecDeque<FileCopyTask>> = BTreeMap::new();
    for task in tasks {
        if task.size >= LARGE_FILE_THRESHOLD_BYTES {
            large.push(task);
        } else {
            small_by_parent.entry(task.parent_key.clone()).or_default().push_back(task);
        }
    }
    large.sort_unstable_by_key(|a| std::cmp::Reverse(a.size));

    let mut out = VecDeque::with_capacity(large.len() + small_by_parent.len() * 4);
    out.extend(large);
    while !small_by_parent.is_empty() {
        for bucket in small_by_parent.values_mut() {
            if let Some(task) = bucket.pop_front() {
                out.push_back(task);
            }
        }
        small_by_parent.retain(|_, v| !v.is_empty());
    }
    out
}

fn copy_worker_loop<F: FnMut(TransferProgress)>(shared: &SharedCopyState<'_, F>, pause: &PauseFlag, cancel: &CancelToken) {
    loop {
        if cancel.is_cancelled() || shared.failed.load(Ordering::Acquire) {
            return;
        }
        if pause.is_paused() {
            set_shared_paused(shared, true);
            let cancelled = pause.wait_if_paused(cancel);
            set_shared_paused(shared, false);
            if cancelled {
                return;
            }
        }
        let Some(task) = lock_ok(&shared.queue).pop_front() else {
            return;
        };
        if let Err(err) = execute_single_fast_copy(shared, &task, pause, cancel) {
            if err.kind() == io::ErrorKind::Interrupted {
                return;
            }
            record_item_failure(&mut lock_ok(&shared.progress), &task.src, &err);
            let access_denied = is_access_denied_error(&err);
            {
                let mut first = lock_ok(&shared.first_error);
                if first.is_none() {
                    *first = Some(err);
                }
            }
            if access_denied {
                // Continue completing all remaining non-elevated items so only the denied subset
                // needs UAC elevation (`OP-P1-04`).
                continue;
            }
            shared.failed.store(true, Ordering::Release);
            return;
        }
    }
}

fn execute_single_fast_copy<F: FnMut(TransferProgress)>(
    shared: &SharedCopyState<'_, F>,
    task: &FileCopyTask,
    pause: &PauseFlag,
    cancel: &CancelToken,
) -> io::Result<()> {
    let item_name = task.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let backup = if task.existed_before && fs::symlink_metadata(to_extended_win32_path(&task.dst)).is_ok() {
        Some(stage_overwrite_backup(&task.dst)?)
    } else {
        None
    };

    let copy_res = copy_via_copyfile2_or_fallback(shared, task, &item_name, pause, cancel);
    let final_res = match copy_res {
        Ok(()) if shared.verify_after_copy => match verify_copied_file_bytes(&task.src, &task.dst, cancel) {
            Ok(true) => Ok(()),
            Ok(false) => Err(io::Error::other(format!("post-copy byte verification mismatch: {}", task.dst.display()))),
            Err(err) => Err(err),
        },
        other => other,
    };

    if let Err(err) = final_res {
        let _ = fs::remove_file(to_extended_win32_path(&task.dst));
        if let Some(ref b) = backup
            && let Err(rb) = restore_backup_best_effort(b, &task.dst)
        {
            eprintln!("[shell-files::fast_copy] rollback backup failed: {rb}");
        }
        return Err(err);
    }

    {
        let mut j = lock_ok(&shared.journal);
        if let Some(b) = backup {
            let (replaced_len, replaced_modified_nanos) = capture_file_identity(&task.dst).unwrap_or((0, None));
            j.overwritten.push(OverwrittenBackup { target: task.dst.clone(), backup: b, replaced_len, replaced_modified_nanos });
        } else {
            let (len, modified_nanos) = capture_file_identity(&task.dst).unwrap_or((0, None));
            j.created_files.push(CreatedFileIdentity { path: task.dst.clone(), len, modified_nanos });
            if task.top_level_new {
                j.created_top_level.push(task.dst.clone());
            }
        }
    }

    let items_done = shared.items_done.fetch_add(1, Ordering::AcqRel) + 1;
    let bytes_done = shared.bytes_done.load(Ordering::Acquire);
    emit_shared_progress(shared, &item_name, items_done as usize, bytes_done, true);
    Ok(())
}

struct CopyFile2Ctx<'a, 'b, F> {
    shared: &'b SharedCopyState<'a, F>,
    pause: &'b PauseFlag,
    cancel: &'b CancelToken,
    item_name: &'b str,
    last_file_bytes: u64,
}

unsafe extern "system" fn copyfile2_progress_cb<F: FnMut(TransferProgress)>(
    message: *const COPYFILE2_MESSAGE,
    context: *const c_void,
) -> COPYFILE2_MESSAGE_ACTION {
    if context.is_null() {
        return COPYFILE2_PROGRESS_CONTINUE;
    }
    // SAFETY: `context` points to the stack-pinned `CopyFile2Ctx` alive for the entire `CopyFile2` call.
    let ctx = unsafe { &mut *(context as *mut CopyFile2Ctx<'_, '_, F>) };
    if ctx.cancel.is_cancelled() {
        return COPYFILE2_PROGRESS_CANCEL;
    }
    if ctx.pause.is_paused() {
        set_shared_paused(ctx.shared, true);
        let cancelled = ctx.pause.wait_if_paused(ctx.cancel);
        set_shared_paused(ctx.shared, false);
        if cancelled {
            return COPYFILE2_PROGRESS_CANCEL;
        }
    }
    if !message.is_null() {
        // SAFETY: `message` is a valid `COPYFILE2_MESSAGE` supplied by Windows `CopyFile2`.
        let msg = unsafe { &*message };
        if msg.Type == COPYFILE2_CALLBACK_CHUNK_FINISHED {
            // SAFETY: `ChunkFinished` union arm is active for `COPYFILE2_CALLBACK_CHUNK_FINISHED`.
            let transferred = unsafe { msg.Info.ChunkFinished.uliTotalBytesTransferred };
            let delta = transferred.saturating_sub(ctx.last_file_bytes);
            if delta > 0 {
                ctx.last_file_bytes = transferred;
                let total_bytes = ctx.shared.bytes_done.fetch_add(delta, Ordering::AcqRel) + delta;
                let done_items = ctx.shared.items_done.load(Ordering::Acquire) as usize;
                emit_shared_progress(ctx.shared, ctx.item_name, done_items, total_bytes, false);
            }
        }
    }
    COPYFILE2_PROGRESS_CONTINUE
}

fn copy_via_copyfile2_or_fallback<F: FnMut(TransferProgress)>(
    shared: &SharedCopyState<'_, F>,
    task: &FileCopyTask,
    item_name: &str,
    pause: &PauseFlag,
    cancel: &CancelToken,
) -> io::Result<()> {
    let mut flags = 0u32;
    if task.size >= NO_BUFFERING_THRESHOLD_BYTES {
        flags |= COPY_FILE_NO_BUFFERING.0;
    }
    let request_compressed = shared.target_is_smb && !is_already_compressed_ext(&task.src);
    if request_compressed {
        flags |= COPY_FILE_REQUEST_COMPRESSED_TRAFFIC;
    }

    let res = match invoke_copyfile2(shared, task, item_name, flags, pause, cancel) {
        Ok(()) => Ok(()),
        Err((err, prev_bytes)) if request_compressed && is_unsupported_flag_error(&err) => {
            if prev_bytes > 0 {
                shared.bytes_done.fetch_sub(prev_bytes, Ordering::AcqRel);
            }
            invoke_copyfile2(shared, task, item_name, flags & !COPY_FILE_REQUEST_COMPRESSED_TRAFFIC, pause, cancel)
        }
        Err(other) => Err(other),
    };

    match res {
        Ok(()) => Ok(()),
        Err((err, prev_bytes)) => {
            if cancel.is_cancelled() || err.kind() == io::ErrorKind::Interrupted {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
            }
            if is_access_denied_error(&err) || is_sharing_violation_error(&err) {
                return Err(err);
            }
            if prev_bytes > 0 {
                shared.bytes_done.fetch_sub(prev_bytes, Ordering::AcqRel);
            }
            copy_file_stream_fallback(shared, task, item_name, pause, cancel)
        }
    }
}

fn invoke_copyfile2<F: FnMut(TransferProgress)>(
    shared: &SharedCopyState<'_, F>,
    task: &FileCopyTask,
    item_name: &str,
    flags: u32,
    pause: &PauseFlag,
    cancel: &CancelToken,
) -> Result<(), (io::Error, u64)> {
    let src_wide = encode_wide_extended_path(&task.src);
    let dst_wide = encode_wide_extended_path(&task.dst);
    let mut ctx = CopyFile2Ctx { shared, pause, cancel, item_name, last_file_bytes: 0 };
    let params = COPYFILE2_EXTENDED_PARAMETERS {
        dwSize: size_of::<COPYFILE2_EXTENDED_PARAMETERS>() as u32,
        dwCopyFlags: COPYFILE_FLAGS(flags),
        pfCancel: std::ptr::null_mut(),
        pProgressRoutine: Some(copyfile2_progress_cb::<F>),
        pvCallbackContext: std::ptr::from_mut(&mut ctx).cast::<c_void>(),
    };

    // SAFETY: `src_wide`/`dst_wide` are NUL-terminated UTF-16; `params` and `ctx` outlive `CopyFile2`.
    match unsafe { CopyFile2(PCWSTR(src_wide.as_ptr()), PCWSTR(dst_wide.as_ptr()), Some(&params)) } {
        Ok(()) => {
            if task.size > ctx.last_file_bytes {
                shared.bytes_done.fetch_add(task.size - ctx.last_file_bytes, Ordering::AcqRel);
            }
            Ok(())
        }
        Err(hr) => {
            let win32 = (hr.code().0 as u32) & 0xFFFF;
            let err = if cancel.is_cancelled() || win32 == ERROR_REQUEST_ABORTED_CODE {
                io::Error::new(io::ErrorKind::Interrupted, "copy cancelled")
            } else {
                io::Error::from_raw_os_error(win32 as i32)
            };
            Err((err, ctx.last_file_bytes))
        }
    }
}

fn copy_file_stream_fallback<F: FnMut(TransferProgress)>(
    shared: &SharedCopyState<'_, F>,
    task: &FileCopyTask,
    item_name: &str,
    pause: &PauseFlag,
    cancel: &CancelToken,
) -> io::Result<()> {
    let mut reader = File::open(to_extended_win32_path(&task.src))?;
    let mut writer = File::create(to_extended_win32_path(&task.dst))?;
    let mut buf = vec![0u8; STREAM_BUFFER_SIZE];
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        if pause.is_paused() {
            set_shared_paused(shared, true);
            let cancelled = pause.wait_if_paused(cancel);
            set_shared_paused(shared, false);
            if cancelled {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
            }
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        let total_bytes = shared.bytes_done.fetch_add(n as u64, Ordering::AcqRel) + n as u64;
        let done_items = shared.items_done.load(Ordering::Acquire) as usize;
        emit_shared_progress(shared, item_name, done_items, total_bytes, false);
    }
    writer.flush()
}

fn set_shared_paused<F: FnMut(TransferProgress)>(shared: &SharedCopyState<'_, F>, paused: bool) {
    let snapshot = {
        let mut p = lock_ok(&shared.progress);
        if p.paused == paused {
            return;
        }
        p.paused = paused;
        if !paused {
            lock_ok(&shared.speed).on_resume(shared.bytes_done.load(Ordering::Acquire));
        }
        p.clone()
    };
    (*lock_ok(&shared.on_progress))(snapshot);
}

fn emit_shared_progress<F: FnMut(TransferProgress)>(
    shared: &SharedCopyState<'_, F>,
    item_name: &str,
    items_done: usize,
    bytes_done: u64,
    force: bool,
) {
    if !force {
        let mut last = lock_ok(&shared.last_emit);
        if last.elapsed().as_millis() < 25 {
            return;
        }
        *last = Instant::now();
    }
    let snapshot = {
        let mut speed = lock_ok(&shared.speed);
        speed.record(bytes_done);
        let mut p = lock_ok(&shared.progress);
        p.current_item = item_name.to_string();
        p.items_done = items_done;
        p.bytes_done = bytes_done;
        speed.apply_to_progress(&mut p);
        p.clone()
    };
    (*lock_ok(&shared.on_progress))(snapshot);
}

fn is_smb_or_network_path(path: &Path) -> bool {
    let clean = strip_extended_prefix(path);
    let raw = clean.to_string_lossy();
    if raw.starts_with(r"\\") && !raw.starts_with(r"\\.\") && !raw.starts_with(r"\\?\") {
        return true;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let root: [u16; 4] = [u16::from(bytes[0]), u16::from(b':'), u16::from(b'\\'), 0];
        // SAFETY: `root` is a NUL-terminated UTF-16 drive root (`X:\`).
        return unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } == DRIVE_REMOTE;
    }
    false
}

fn is_already_compressed_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zip" | "7z" | "rar" | "gz" | "xz" | "zst" | "bz2" | "jpg" | "jpeg" | "png" | "webp"
            | "avif" | "mp4" | "mkv" | "mov" | "mp3" | "aac" | "flac" | "ogg" | "pdf"
    )
}

fn is_unsupported_flag_error(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(c) if c as u32 == ERROR_INVALID_PARAMETER_CODE || c as u32 == ERROR_NOT_SUPPORTED_CODE
    )
}
