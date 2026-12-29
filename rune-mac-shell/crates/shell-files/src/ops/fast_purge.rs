//! Iterative bottom-up reference-counted permanent deletion with adaptive concurrency
//! throttling, background I/O thread priority, read-only attribute stripping, and transient
//! sharing-violation retry (`OP-P1-02`).

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAGS_AND_ATTRIBUTES, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SetFileAttributesW,
};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
};
use windows::core::PCWSTR;

use crate::fs_listing::dir_size_cache::volume_has_seek_penalty;
use crate::model::path_ext::{encode_wide_extended_path, to_extended_win32_path};
use crate::model::{TransferKind, TransferProgress};

use super::cancel::{CancelToken, PauseFlag};
use super::fast_copy::{is_sharing_violation_error, record_item_failure};

const RETRY_BACKOFF_MS: [u64; 3] = [15, 40, 80];
const LATENCY_SAMPLE_WINDOW: usize = 32;
const HIGH_LATENCY_SPIKE_US: u64 = 15_000;
const MODERATE_SPIKE_FLOOR_US: u64 = 4_000;
const FAST_LATENCY_US: u64 = 2_000;

#[inline]
fn lock_ok<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// RAII guard enabling Win32 background I/O priority (`THREAD_MODE_BACKGROUND_BEGIN`) on workers.
struct BackgroundThreadGuard(bool);

impl BackgroundThreadGuard {
    fn enter() -> Self {
        // SAFETY: `GetCurrentThread` returns the valid current-thread pseudo-handle.
        let ok = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN).is_ok() };
        Self(ok)
    }
}

impl Drop for BackgroundThreadGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Paired with a successful `THREAD_MODE_BACKGROUND_BEGIN` on this thread.
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
            }
        }
    }
}

struct DirNode {
    path: PathBuf,
    parent: Option<usize>,
    pending_children: AtomicUsize,
}

#[derive(Debug)]
struct LeafTask {
    path: PathBuf,
    parent: Option<usize>,
    is_reparse_dir: bool,
}

#[derive(Debug)]
enum DeleteWork {
    Leaf(LeafTask),
    Dir(usize),
}

struct AdaptiveThrottle {
    max_workers: usize,
    active_limit: AtomicUsize,
    samples_us: Mutex<(Vec<u64>, Option<u64>)>,
}

impl AdaptiveThrottle {
    fn new(max_workers: usize) -> Self {
        let clamped = max_workers.max(1);
        Self {
            max_workers: clamped,
            active_limit: AtomicUsize::new(clamped),
            samples_us: Mutex::new((Vec::with_capacity(LATENCY_SAMPLE_WINDOW), None)),
        }
    }

    fn current_limit(&self) -> usize {
        self.active_limit.load(Ordering::Acquire)
    }

    fn record_sample(&self, elapsed_us: u64) {
        if self.max_workers <= 1 {
            return;
        }
        let Ok(mut win) = self.samples_us.lock() else {
            return;
        };
        win.0.push(elapsed_us);
        if win.0.len() < LATENCY_SAMPLE_WINDOW {
            return;
        }
        win.0.sort_unstable();
        let median = win.0[win.0.len() / 2];
        win.0.clear();

        let baseline = match win.1 {
            None => {
                let b = median.max(200);
                win.1 = Some(b);
                b
            }
            Some(prev) => {
                let b = (prev * 3 + median.max(200)) / 4;
                win.1 = Some(b);
                b
            }
        };

        let cur = self.active_limit.load(Ordering::Acquire);
        if median > HIGH_LATENCY_SPIKE_US || (median > MODERATE_SPIKE_FLOOR_US && median > baseline.saturating_mul(3)) {
            self.active_limit.store((cur / 2).max(1), Ordering::Release);
        } else if median < FAST_LATENCY_US && cur < self.max_workers {
            self.active_limit.store(cur + 1, Ordering::Release);
        }
    }
}

struct PurgeQueue {
    leaves: VecDeque<LeafTask>,
    ready_dirs: VecDeque<usize>,
    remaining_items: usize,
    aborted: bool,
}

struct SharedPurgeState<'a, F> {
    nodes: Vec<DirNode>,
    queue: Mutex<PurgeQueue>,
    queue_cv: Condvar,
    throttle: AdaptiveThrottle,
    deleted_count: AtomicUsize,
    had_error: AtomicBool,
    first_error: Mutex<Option<io::Error>>,
    progress: Mutex<TransferProgress>,
    on_progress: Mutex<&'a mut F>,
    last_emit: Mutex<Instant>,
}

/// Permanently deletes files and arbitrarily deep directory trees (500+ levels safe, zero recursion)
/// using bottom-up reference-counted directory reclamation, adaptive concurrency throttling,
/// background I/O thread priority, read-only attribute stripping, and sharing retries (`OP-P1-02`).
pub fn fast_permanent_delete<F: FnMut(TransferProgress) + Send>(
    task_id: u64,
    paths: &[PathBuf],
    pause: &PauseFlag,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<usize> {
    if cancel.is_cancelled() {
        let mut p = TransferProgress::started(task_id, TransferKind::PermanentDelete, paths.len(), 0);
        p.cancelled = true;
        p.failed_or_skipped = true;
        p.finished = true;
        on_progress(p);
        return Err(io::Error::new(io::ErrorKind::Interrupted, "delete cancelled"));
    }

    let (nodes, leaves, ready_dirs, walk_failures) = build_bottom_up_plan(paths, pause, cancel)?;
    let total_work = nodes.len() + leaves.len();

    let mut progress = TransferProgress::started(task_id, TransferKind::PermanentDelete, total_work.max(paths.len()), 0);
    let mut first_walk_err: Option<io::Error> = None;
    for (failed_path, err) in walk_failures {
        record_item_failure(&mut progress, &failed_path, &err);
        if first_walk_err.is_none() {
            first_walk_err = Some(err);
        }
    }
    on_progress(progress.clone());

    if total_work == 0 {
        progress.finished = true;
        if let Some(err) = first_walk_err {
            progress.error = Some(err.to_string());
            on_progress(progress);
            return Err(err);
        }
        on_progress(progress);
        return Ok(0);
    }

    let worker_count = choose_purge_workers(paths, total_work);
    let shared = SharedPurgeState {
        nodes,
        queue: Mutex::new(PurgeQueue { leaves, ready_dirs, remaining_items: total_work, aborted: false }),
        queue_cv: Condvar::new(),
        throttle: AdaptiveThrottle::new(worker_count),
        deleted_count: AtomicUsize::new(0),
        had_error: AtomicBool::new(first_walk_err.is_some()),
        first_error: Mutex::new(first_walk_err),
        progress: Mutex::new(progress),
        on_progress: Mutex::new(&mut on_progress),
        last_emit: Mutex::new(Instant::now()),
    };

    thread::scope(|scope| {
        for worker_id in 0..worker_count {
            let shared_ref = &shared;
            scope.spawn(move || {
                let _bg = BackgroundThreadGuard::enter();
                purge_worker_loop(worker_id, shared_ref, pause, cancel);
            });
        }
    });

    let deleted = shared.deleted_count.load(Ordering::Acquire);
    let mut final_progress = lock_ok(&shared.progress).clone();
    final_progress.items_done = deleted;
    final_progress.paused = false;
    final_progress.finished = true;

    if cancel.is_cancelled() {
        final_progress.cancelled = true;
        final_progress.failed_or_skipped = true;
        (*lock_ok(&shared.on_progress))(final_progress);
        return Err(io::Error::new(io::ErrorKind::Interrupted, "delete cancelled"));
    }
    if shared.had_error.load(Ordering::Acquire) {
        let err = lock_ok(&shared.first_error)
            .take()
            .unwrap_or_else(|| io::Error::other("one or more items failed to delete"));
        final_progress.failed_or_skipped = true;
        final_progress.error = Some(err.to_string());
        (*lock_ok(&shared.on_progress))(final_progress);
        return Err(err);
    }
    (*lock_ok(&shared.on_progress))(final_progress);
    Ok(deleted)
}

fn choose_purge_workers(paths: &[PathBuf], total_work: usize) -> usize {
    if total_work <= 4 || paths.first().is_some_and(|p| volume_has_seek_penalty(p)) {
        return 1;
    }
    let cores = usize::from(thread::available_parallelism().unwrap_or(std::num::NonZeroUsize::MIN));
    cores.min(8).clamp(1, total_work)
}

type PlanOutput = (Vec<DirNode>, VecDeque<LeafTask>, VecDeque<usize>, Vec<(PathBuf, io::Error)>);

fn build_bottom_up_plan(paths: &[PathBuf], pause: &PauseFlag, cancel: &CancelToken) -> io::Result<PlanOutput> {
    let mut nodes: Vec<DirNode> = Vec::new();
    let mut leaves: VecDeque<LeafTask> = VecDeque::new();
    let mut ready_dirs: VecDeque<usize> = VecDeque::new();
    let mut failures: Vec<(PathBuf, io::Error)> = Vec::new();
    let mut walk_stack: Vec<usize> = Vec::new();

    for root in paths {
        if cancel.is_cancelled() || pause.wait_if_paused(cancel) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "delete cancelled"));
        }
        let meta = match fs::symlink_metadata(to_extended_win32_path(root)) {
            Ok(m) => m,
            Err(err) => {
                failures.push((root.clone(), err));
                continue;
            }
        };
        let is_reparse = is_reparse_or_symlink(&meta);
        let is_dir_attr = (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
        if is_dir_attr && !is_reparse {
            let idx = nodes.len();
            nodes.push(DirNode { path: root.clone(), parent: None, pending_children: AtomicUsize::new(0) });
            walk_stack.push(idx);
        } else {
            leaves.push_back(LeafTask { path: root.clone(), parent: None, is_reparse_dir: is_dir_attr });
        }
    }

    while let Some(dir_idx) = walk_stack.pop() {
        if cancel.is_cancelled() || pause.wait_if_paused(cancel) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "delete cancelled"));
        }
        let dir_path = nodes[dir_idx].path.clone();
        let entries = match fs::read_dir(to_extended_win32_path(&dir_path)) {
            Ok(it) => it,
            Err(err) => {
                failures.push((dir_path, err));
                continue;
            }
        };

        let mut child_count = 0usize;
        for entry_res in entries {
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    failures.push((dir_path.clone(), err));
                    continue;
                }
            };
            let child_path = dir_path.join(entry.file_name());
            let meta = match fs::symlink_metadata(to_extended_win32_path(&child_path)) {
                Ok(m) => m,
                Err(err) => {
                    failures.push((child_path, err));
                    continue;
                }
            };
            let is_reparse = is_reparse_or_symlink(&meta);
            let is_dir_attr = (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
            child_count += 1;
            if is_dir_attr && !is_reparse {
                let child_idx = nodes.len();
                nodes.push(DirNode { path: child_path, parent: Some(dir_idx), pending_children: AtomicUsize::new(0) });
                walk_stack.push(child_idx);
            } else {
                leaves.push_back(LeafTask { path: child_path, parent: Some(dir_idx), is_reparse_dir: is_dir_attr });
            }
        }
        nodes[dir_idx].pending_children.store(child_count, Ordering::Release);
        if child_count == 0 {
            ready_dirs.push_back(dir_idx);
        }
    }
    Ok((nodes, leaves, ready_dirs, failures))
}

fn purge_worker_loop<F: FnMut(TransferProgress)>(
    worker_id: usize,
    shared: &SharedPurgeState<'_, F>,
    pause: &PauseFlag,
    cancel: &CancelToken,
) {
    loop {
        if cancel.is_cancelled() {
            signal_abort(shared);
            return;
        }
        if pause.is_paused() {
            update_paused_state(shared, true);
            let cancelled = pause.wait_if_paused(cancel);
            update_paused_state(shared, false);
            if cancelled {
                signal_abort(shared);
                return;
            }
        }
        while worker_id >= shared.throttle.current_limit() {
            if cancel.is_cancelled() {
                signal_abort(shared);
                return;
            }
            if lock_ok(&shared.queue).remaining_items == 0 {
                return;
            }
            thread::sleep(Duration::from_millis(8));
        }

        let Some(work) = pop_next_work(shared, cancel) else { return };
        let started = Instant::now();
        let (item_path, parent_idx, res) = match work {
            DeleteWork::Leaf(leaf) => {
                let r = delete_path_with_retry(&leaf.path, leaf.is_reparse_dir, cancel);
                (leaf.path, leaf.parent, r)
            }
            DeleteWork::Dir(dir_idx) => {
                let dir_path = shared.nodes[dir_idx].path.clone();
                let r = delete_path_with_retry(&dir_path, true, cancel);
                (dir_path, shared.nodes[dir_idx].parent, r)
            }
        };
        shared.throttle.record_sample(started.elapsed().as_micros() as u64);

        match res {
            Ok(()) => {
                let done = shared.deleted_count.fetch_add(1, Ordering::AcqRel) + 1;
                complete_work_item(shared, parent_idx);
                emit_throttled_progress(shared, &item_path, done);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                signal_abort(shared);
                return;
            }
            Err(err) => {
                record_purge_failure(shared, &item_path, err);
                complete_work_item(shared, parent_idx);
            }
        }
    }
}

fn pop_next_work<F>(shared: &SharedPurgeState<'_, F>, cancel: &CancelToken) -> Option<DeleteWork> {
    let mut q = lock_ok(&shared.queue);
    loop {
        if q.aborted || cancel.is_cancelled() {
            return None;
        }
        if let Some(dir_idx) = q.ready_dirs.pop_front() {
            return Some(DeleteWork::Dir(dir_idx));
        }
        if let Some(leaf) = q.leaves.pop_front() {
            return Some(DeleteWork::Leaf(leaf));
        }
        if q.remaining_items == 0 {
            return None;
        }
        let (guard, _) = shared.queue_cv.wait_timeout(q, Duration::from_millis(25)).unwrap_or_else(std::sync::PoisonError::into_inner);
        q = guard;
    }
}

fn complete_work_item<F>(shared: &SharedPurgeState<'_, F>, parent_idx: Option<usize>) {
    let newly_ready = parent_idx.and_then(|pidx| {
        (shared.nodes[pidx].pending_children.fetch_sub(1, Ordering::AcqRel) == 1).then_some(pidx)
    });
    let mut q = lock_ok(&shared.queue);
    q.remaining_items = q.remaining_items.saturating_sub(1);
    if let Some(pidx) = newly_ready {
        q.ready_dirs.push_back(pidx);
    }
    shared.queue_cv.notify_all();
}

fn signal_abort<F>(shared: &SharedPurgeState<'_, F>) {
    lock_ok(&shared.queue).aborted = true;
    shared.queue_cv.notify_all();
}

fn record_purge_failure<F>(shared: &SharedPurgeState<'_, F>, path: &Path, err: io::Error) {
    shared.had_error.store(true, Ordering::Release);
    record_item_failure(&mut lock_ok(&shared.progress), path, &err);
    let mut first = lock_ok(&shared.first_error);
    if first.is_none() {
        *first = Some(err);
    }
}

fn update_paused_state<F: FnMut(TransferProgress)>(shared: &SharedPurgeState<'_, F>, paused: bool) {
    let snapshot = {
        let mut p = lock_ok(&shared.progress);
        if p.paused == paused {
            return;
        }
        p.paused = paused;
        p.clone()
    };
    (*lock_ok(&shared.on_progress))(snapshot);
}

fn emit_throttled_progress<F: FnMut(TransferProgress)>(shared: &SharedPurgeState<'_, F>, path: &Path, items_done: usize) {
    {
        let mut last = lock_ok(&shared.last_emit);
        if last.elapsed().as_millis() < 25 {
            return;
        }
        *last = Instant::now();
    }
    let snapshot = {
        let mut p = lock_ok(&shared.progress);
        p.items_done = items_done;
        p.current_item = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        p.clone()
    };
    (*lock_ok(&shared.on_progress))(snapshot);
}

fn delete_path_with_retry(path: &Path, is_dir_entry: bool, cancel: &CancelToken) -> io::Result<()> {
    let target = to_extended_win32_path(path);
    strip_readonly_if_needed(path);

    let mut attempt = 0usize;
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "delete cancelled"));
        }
        let res = if is_dir_entry { fs::remove_dir(&target) } else { fs::remove_file(&target) };
        match res {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) if (is_sharing_violation_error(&err) || err.raw_os_error() == Some(145)) && attempt < RETRY_BACKOFF_MS.len() => {
                thread::sleep(Duration::from_millis(RETRY_BACKOFF_MS[attempt]));
                attempt += 1;
            }
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied && attempt == 0 => {
                strip_readonly_if_needed(path);
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

fn strip_readonly_if_needed(path: &Path) {
    let wide = encode_wide_extended_path(path);
    // SAFETY: `wide` is NUL-terminated UTF-16.
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_READONLY.0) != 0 {
        // SAFETY: `wide` is NUL-terminated UTF-16 and cleared mask is valid.
        unsafe {
            let _ = SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attrs & !FILE_ATTRIBUTE_READONLY.0));
        }
    }
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
}
