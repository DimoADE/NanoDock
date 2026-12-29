//! `FilesEngine` bounded volume-aware `TransferQueue`, async file transfers with pause/resume,
//! fast copy/purge/recycle, Restart Manager enrichment, persisted undo/redo, and STA Shell actions.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::archive::{create_zip_from_paths_with_pause, extract_archive_with_pause};
use crate::model::{
    BatchRenameItem, BatchRenameRule, ConflictPolicy, ShellMenuItem, TerminalKind, TransferKind,
    TransferProgress, UndoRecord,
};
use crate::ops::{
    CancelToken, PauseFlag, TransferRunOptions, UndoStack, apply_batch_rename, create_directory,
    create_new_file, fast_copy_items, fast_permanent_delete, fast_recycle_items,
    move_items_with_options, safe_rename,
};
use crate::tags::TagStore;
use crate::vfs::ensure_os_shell_safe_path;

use super::engine::{FilesEngine, emit};
use super::events::{FilesEvent, FilesWakeCallback};
use super::ops_v3::{
    collect_volume_keys, enrich_terminal_error_progress, enrich_transfer_progress,
    maybe_emit_elevated_op_needed, persist_undo_stack,
};
use super::vfs_ops::sync_moved_tags;

const PROGRESS_THROTTLE: Duration = Duration::from_millis(60);

struct ThrottledProgressEmitter<'a> {
    task_id: u64,
    tx: &'a mpsc::Sender<FilesEvent>,
    wake: &'a Option<FilesWakeCallback>,
    cancels: &'a Arc<Mutex<HashMap<u64, CancelToken>>>,
    pauses: &'a Arc<Mutex<HashMap<u64, PauseFlag>>>,
    last_emit: Option<Instant>,
    last_paused: Option<bool>,
    terminal: Option<TransferProgress>,
}

impl<'a> ThrottledProgressEmitter<'a> {
    fn new(
        task_id: u64,
        tx: &'a mpsc::Sender<FilesEvent>,
        wake: &'a Option<FilesWakeCallback>,
        cancels: &'a Arc<Mutex<HashMap<u64, CancelToken>>>,
        pauses: &'a Arc<Mutex<HashMap<u64, PauseFlag>>>,
    ) -> Self {
        Self {
            task_id,
            tx,
            wake,
            cancels,
            pauses,
            last_emit: None,
            last_paused: None,
            terminal: None,
        }
    }

    fn emit_progress(&mut self, mut progress: TransferProgress) {
        let now = Instant::now();
        let paused_changed = self.last_paused != Some(progress.paused);
        let force = self.last_emit.is_none()
            || paused_changed
            || progress.finished
            || progress.cancelled
            || progress.error.is_some();
        if force
            || self
                .last_emit
                .is_some_and(|prev| now.duration_since(prev) >= PROGRESS_THROTTLE)
        {
            if progress.finished {
                enrich_transfer_progress(&mut progress, None);
                self.terminal = Some(progress.clone());
                cleanup_task_controls(self.cancels, self.pauses, self.task_id);
            }
            self.last_emit = Some(now);
            self.last_paused = Some(progress.paused);
            emit(self.tx, self.wake, FilesEvent::TransferUpdated(progress));
        }
    }
}

impl FilesEngine {
    /// Starts an asynchronous fast copy task using default options (`verify_after_copy = false`).
    pub fn copy_items_async(
        &self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
    ) -> u64 {
        self.copy_items_with_options_async(sources, dest_dir, policy, false)
    }

    /// Starts an asynchronous disk-aware `CopyFile2` transfer with pause/resume, throughput/ETA,
    /// optional post-copy byte verification, Restart Manager lock enrichment, and UAC continuation.
    pub fn copy_items_with_options_async(
        &self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
        verify_after_copy: bool,
    ) -> u64 {
        let (task_id, cancel, pause) = self.register_transfer_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let undo = Arc::clone(&self.undo_stack);
        let undo_path = self.undo_store_path.clone();
        let tags = Arc::clone(&self.tag_store);
        let cancels = Arc::clone(&self.task_cancels);
        let pauses = Arc::clone(&self.task_pauses);

        let volumes = collect_volume_keys(&sources, Some(&dest_dir));
        let affected = vec![dest_dir.clone()];
        self.transfer_queue.submit(volumes, move || {
            let options = TransferRunOptions {
                policy,
                pause,
                verify_after_copy,
            };
            let mut throttled =
                ThrottledProgressEmitter::new(task_id, &tx, &wake, &cancels, &pauses);
            let res = fast_copy_items(task_id, &sources, &dest_dir, &options, &cancel, |p| {
                throttled.emit_progress(p);
            });
            let ctx = TransferFinishCtx {
                task_id,
                kind: TransferKind::Copy,
                sources: &sources,
                source_dirs: Vec::new(),
                dest_dir: Some(dest_dir),
                undo: &undo,
                undo_path: undo_path.as_ref(),
                tag_store: &tags,
                cancels: &cancels,
                pauses: &pauses,
                tx: &tx,
                wake: &wake,
            };
            finish_transfer_task(&ctx, res, throttled.terminal);
            emit_affected_dirs(affected, &tx, &wake);
        });
        task_id
    }

    /// Starts an asynchronous move task using default options (`verify_after_copy = false`).
    pub fn move_items_async(
        &self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
    ) -> u64 {
        self.move_items_with_options_async(sources, dest_dir, policy, false)
    }

    /// Starts an asynchronous move task with pause/resume, throughput/ETA, optional cross-volume
    /// byte verification, Restart Manager lock enrichment, and UAC continuation.
    pub fn move_items_with_options_async(
        &self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
        verify_after_copy: bool,
    ) -> u64 {
        let (task_id, cancel, pause) = self.register_transfer_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let undo = Arc::clone(&self.undo_stack);
        let undo_path = self.undo_store_path.clone();
        let tags = Arc::clone(&self.tag_store);
        let cancels = Arc::clone(&self.task_cancels);
        let pauses = Arc::clone(&self.task_pauses);

        let volumes = collect_volume_keys(&sources, Some(&dest_dir));
        let source_dirs = collect_parent_dirs(&sources);
        let mut affected = source_dirs.clone();
        affected.push(dest_dir.clone());
        self.transfer_queue.submit(volumes, move || {
            let options = TransferRunOptions {
                policy,
                pause,
                verify_after_copy,
            };
            let mut throttled =
                ThrottledProgressEmitter::new(task_id, &tx, &wake, &cancels, &pauses);
            let res =
                move_items_with_options(task_id, &sources, &dest_dir, &options, &cancel, |p| {
                    throttled.emit_progress(p);
                });
            let ctx = TransferFinishCtx {
                task_id,
                kind: TransferKind::Move,
                sources: &sources,
                source_dirs,
                dest_dir: Some(dest_dir),
                undo: &undo,
                undo_path: undo_path.as_ref(),
                tag_store: &tags,
                cancels: &cancels,
                pauses: &pauses,
                tx: &tx,
                wake: &wake,
            };
            finish_transfer_task(&ctx, res, throttled.terminal);
            emit_affected_dirs(affected, &tx, &wake);
        });
        task_id
    }

    /// Moves `paths` into the Windows Recycle Bin, attempting O(1) direct `$Recycle.Bin` moves
    /// with `UndoRecord::Recycle` support first and falling back seamlessly to `IFileOperation`.
    pub fn delete_to_trash_async(&self, paths: Vec<PathBuf>) -> u64 {
        let (task_id, cancel, _pause) = self.register_transfer_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let sta = Arc::clone(&self.sta_worker);
        let undo = Arc::clone(&self.undo_stack);
        let undo_path = self.undo_store_path.clone();
        let cancels = Arc::clone(&self.task_cancels);
        let pauses = Arc::clone(&self.task_pauses);

        let volumes = collect_volume_keys(&paths, None);
        let affected = collect_parent_dirs(&paths);
        self.transfer_queue.submit(volumes, move || {
            let total = paths.len();
            let mut progress =
                TransferProgress::started(task_id, TransferKind::DeleteToTrash, total, 0);
            progress.source_dirs = affected.clone();
            emit(&tx, &wake, FilesEvent::TransferUpdated(progress.clone()));

            let safe_check = paths
                .iter()
                .try_for_each(|p| ensure_os_shell_safe_path(p).map(|_| ()));
            let mut any_succeeded = false;
            match safe_check {
                Err(err) => {
                    emit_trash_error(&mut progress, err, &tx, &wake);
                }
                Ok(()) => {
                    let (recycled, remaining, _fb) = fast_recycle_items(&paths, &cancel);
                    let recycled_len = recycled.len();
                    if !recycled.is_empty() {
                        any_succeeded = true;
                        push_and_persist_undo(&undo, undo_path.as_ref(), UndoRecord::Recycle { pairs: recycled }, &tx, &wake);
                        progress.items_done = recycled_len;
                    }
                    if cancel.is_cancelled() {
                        progress.cancelled = true;
                        progress.failed_or_skipped = true;
                        progress.finished = true;
                    } else if remaining.is_empty() {
                        progress.items_done = total;
                        progress.finished = true;
                    } else {
                        match sta.delete_to_trash(remaining) {
                            Ok(()) => {
                                any_succeeded = true;
                                progress.items_done = total;
                                progress.finished = true;
                            }
                            Err(err) => emit_trash_error(&mut progress, err, &tx, &wake),
                        }
                    }
                }
            }
            cleanup_task_controls(&cancels, &pauses, task_id);
            emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
            if any_succeeded {
                emit_affected_dirs(affected, &tx, &wake);
            }
        });
        task_id
    }

    /// Permanently deletes `paths` off the UI thread using bottom-up adaptive `fast_permanent_delete`
    /// with pause/resume, Restart Manager enrichment, and UAC elevation hints.
    pub fn permanent_delete_async(&self, paths: Vec<PathBuf>) -> u64 {
        let (task_id, cancel, pause) = self.register_transfer_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.task_cancels);
        let pauses = Arc::clone(&self.task_pauses);

        let volumes = collect_volume_keys(&paths, None);
        let affected = collect_parent_dirs(&paths);
        self.transfer_queue.submit(volumes, move || {
            let mut throttled =
                ThrottledProgressEmitter::new(task_id, &tx, &wake, &cancels, &pauses);
            let res = fast_permanent_delete(task_id, &paths, &pause, &cancel, |p| {
                throttled.emit_progress(p);
            });
            finish_simple_transfer(
                task_id,
                TransferKind::PermanentDelete,
                &paths,
                affected,
                None,
                res,
                throttled.terminal,
                &cancels,
                &pauses,
                &tx,
                &wake,
            );
        });
        task_id
    }

    /// Extracts an archive off the UI thread with Zip Slip protection, cooperative pause/resume,
    /// and throughput/ETA progress reporting (`OP-P1-05`).
    pub fn extract_archive_async(&self, archive_path: PathBuf, dest_dir: PathBuf) -> u64 {
        let (task_id, cancel, pause) = self.register_transfer_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.task_cancels);
        let pauses = Arc::clone(&self.task_pauses);

        let volumes = collect_volume_keys(std::slice::from_ref(&archive_path), Some(&dest_dir));
        let affected = vec![dest_dir.clone()];
        self.transfer_queue.submit(volumes, move || {
            let mut throttled =
                ThrottledProgressEmitter::new(task_id, &tx, &wake, &cancels, &pauses);
            let res = extract_archive_with_pause(&archive_path, &dest_dir, task_id, &cancel, &pause, |p| {
                throttled.emit_progress(p);
            });
            finish_simple_transfer(
                task_id,
                TransferKind::ExtractArchive,
                std::slice::from_ref(&archive_path),
                affected,
                Some(dest_dir),
                res,
                throttled.terminal,
                &cancels,
                &pauses,
                &tx,
                &wake,
            );
        });
        task_id
    }

    /// Creates a `.zip` archive from `sources` off the UI thread with cooperative pause/resume
    /// and throughput/ETA progress reporting (`OP-P1-05`).
    pub fn create_zip_async(&self, sources: Vec<PathBuf>, output_zip: PathBuf) -> u64 {
        let (task_id, cancel, pause) = self.register_transfer_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.task_cancels);
        let pauses = Arc::clone(&self.task_pauses);

        let volumes = collect_volume_keys(&sources, Some(&output_zip));
        let parent_dir = output_zip.parent().map(Path::to_path_buf);
        let affected: Vec<PathBuf> = parent_dir.clone().into_iter().collect();
        self.transfer_queue.submit(volumes, move || {
            let mut throttled =
                ThrottledProgressEmitter::new(task_id, &tx, &wake, &cancels, &pauses);
            let res = create_zip_from_paths_with_pause(&sources, &output_zip, task_id, &cancel, &pause, |p| {
                throttled.emit_progress(p);
            });
            finish_simple_transfer(
                task_id,
                TransferKind::CreateZip,
                &sources,
                affected,
                parent_dir,
                res,
                throttled.terminal,
                &cancels,
                &pauses,
                &tx,
                &wake,
            );
        });
        task_id
    }

    /// Pauses an active background transfer task by `task_id`.
    pub fn pause_transfer(&self, task_id: u64) -> bool {
        if let Ok(map) = self.task_pauses.lock()
            && let Some(flag) = map.get(&task_id)
        {
            flag.pause();
            return true;
        }
        false
    }

    /// Resumes a paused background transfer task by `task_id`.
    pub fn resume_transfer(&self, task_id: u64) -> bool {
        if let Ok(map) = self.task_pauses.lock()
            && let Some(flag) = map.get(&task_id)
        {
            flag.resume();
            return true;
        }
        false
    }

    /// Toggles pause state for an active transfer task, returning `Some(now_paused)`.
    pub fn toggle_transfer_pause(&self, task_id: u64) -> Option<bool> {
        self.task_pauses
            .lock()
            .ok()
            .and_then(|map| map.get(&task_id).map(PauseFlag::toggle))
    }

    /// Cancels a running or paused background transfer task by `task_id`.
    pub fn cancel_task(&self, task_id: u64) -> bool {
        let mut cancelled = false;
        if let Ok(map) = self.task_cancels.lock()
            && let Some(tok) = map.get(&task_id)
        {
            tok.cancel();
            cancelled = true;
        }
        if let Ok(map) = self.task_pauses.lock()
            && let Some(flag) = map.get(&task_id)
        {
            flag.resume();
        }
        cancelled
    }

    /// Creates a directory and records it on the persisted undo stack.
    pub fn create_directory(&self, parent: &Path, name: &str) -> io::Result<PathBuf> {
        let (path, record) = create_directory(parent, name)?;
        self.push_undo(record);
        emit_affected_dirs([parent.to_path_buf()], &self.event_tx, &self.wake_cb);
        Ok(path)
    }

    /// Creates a new empty file of the requested type (auto-incrementing duplicate names),
    /// pushes an undo entry, and notifies UI listeners to refresh `parent`.
    pub fn create_new_file(
        &self,
        parent: PathBuf,
        stem: String,
        extension: String,
    ) -> io::Result<PathBuf> {
        let path = create_new_file(&parent, &stem, &extension)?;
        self.push_undo(UndoRecord::CreateFile { path: path.clone() });
        emit(&self.event_tx, &self.wake_cb, FilesEvent::DirectoryChanged(parent));
        Ok(path)
    }

    /// Safely renames a single item and records it on the persisted undo stack.
    pub fn rename_item(&self, path: &Path, new_name: &str) -> io::Result<PathBuf> {
        let (target, record) = safe_rename(path, new_name)?;
        self.notify_paths_moved_for_tags(&[(path.to_path_buf(), target.clone())]);
        self.push_undo(record);
        if let Some(parent) = path.parent() {
            emit_affected_dirs([parent.to_path_buf()], &self.event_tx, &self.wake_cb);
        }
        Ok(target)
    }

    /// Applies a batch rename and records it on the persisted undo stack.
    pub fn batch_rename(
        &self,
        paths: &[PathBuf],
        rule: &BatchRenameRule,
    ) -> io::Result<Vec<BatchRenameItem>> {
        let (items, record) = apply_batch_rename(paths, rule)?;
        let moved: Vec<(PathBuf, PathBuf)> = items
            .iter()
            .filter(|item| item.changed)
            .map(|item| (item.original.clone(), item.target.clone()))
            .collect();
        self.notify_paths_moved_for_tags(&moved);
        self.push_undo(record);
        emit_affected_dirs(collect_parent_dirs(paths), &self.event_tx, &self.wake_cb);
        Ok(items)
    }

    /// Undoes the last reversible file mutation and persists the updated stack.
    pub fn undo(&self) -> io::Result<Option<UndoRecord>> {
        let mut guard = self
            .undo_stack
            .lock()
            .map_err(|_| io::Error::other("undo stack lock poisoned"))?;
        let res = guard.undo()?;
        persist_undo_stack(&guard, self.undo_store_path.as_ref());
        let (can_undo, can_redo) = (guard.can_undo(), guard.can_redo());
        drop(guard);
        emit(
            &self.event_tx,
            &self.wake_cb,
            FilesEvent::UndoStackChanged { can_undo, can_redo },
        );
        if let Some(record) = &res {
            let reversed = collect_undo_tag_moves(record, true);
            self.notify_paths_moved_for_tags(&reversed);
            emit_affected_dirs(collect_undo_dirs(record), &self.event_tx, &self.wake_cb);
        }
        Ok(res)
    }

    /// Redoes the last undone file mutation and persists the updated stack.
    pub fn redo(&self) -> io::Result<Option<UndoRecord>> {
        let mut guard = self
            .undo_stack
            .lock()
            .map_err(|_| io::Error::other("undo stack lock poisoned"))?;
        let res = guard.redo()?;
        persist_undo_stack(&guard, self.undo_store_path.as_ref());
        let (can_undo, can_redo) = (guard.can_undo(), guard.can_redo());
        drop(guard);
        emit(
            &self.event_tx,
            &self.wake_cb,
            FilesEvent::UndoStackChanged { can_undo, can_redo },
        );
        if let Some(record) = &res {
            let forward = collect_undo_tag_moves(record, false);
            self.notify_paths_moved_for_tags(&forward);
            emit_affected_dirs(collect_undo_dirs(record), &self.event_tx, &self.wake_cb);
        }
        Ok(res)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.undo_stack.lock().is_ok_and(|g| g.can_undo())
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.undo_stack.lock().is_ok_and(|g| g.can_redo())
    }

    pub fn open_file(&self, path: PathBuf) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.sta_worker.open_file(path)
    }

    pub fn open_with_dialog(&self, path: PathBuf) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.sta_worker.open_with_dialog(path)
    }

    pub fn show_properties(&self, path: PathBuf) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.sta_worker.show_properties(path)
    }

    pub fn open_in_terminal(&self, dir: PathBuf, terminal: TerminalKind) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&dir)?;
        self.sta_worker.open_in_terminal(dir, terminal)
    }

    pub fn query_system_context_menu(&self, path: PathBuf) -> io::Result<Vec<ShellMenuItem>> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.sta_worker.query_system_context_menu(path)
    }

    pub fn invoke_system_context_menu(&self, path: PathBuf, command_id: u32) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(&path)?;
        self.sta_worker.invoke_system_context_menu(path, command_id)
    }

    pub(super) fn register_task(&self) -> (u64, CancelToken) {
        let task_id = self.next_task_id.fetch_add(1, Ordering::AcqRel);
        let cancel = CancelToken::new();
        if let Ok(mut map) = self.task_cancels.lock() {
            map.insert(task_id, cancel.clone());
        }
        (task_id, cancel)
    }

    fn register_transfer_task(&self) -> (u64, CancelToken, PauseFlag) {
        let (task_id, cancel) = self.register_task();
        let pause = PauseFlag::new();
        if let Ok(mut map) = self.task_pauses.lock() {
            map.insert(task_id, pause.clone());
        }
        (task_id, cancel, pause)
    }

    fn push_undo(&self, record: UndoRecord) {
        push_and_persist_undo(
            &self.undo_stack,
            self.undo_store_path.as_ref(),
            record,
            &self.event_tx,
            &self.wake_cb,
        );
    }
}

fn push_and_persist_undo(
    undo: &Arc<Mutex<UndoStack>>,
    undo_path: Option<&PathBuf>,
    record: UndoRecord,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    if let Ok(mut guard) = undo.lock() {
        guard.push(record);
        persist_undo_stack(&guard, undo_path);
        let (can_undo, can_redo) = (guard.can_undo(), guard.can_redo());
        drop(guard);
        emit(
            tx,
            wake,
            FilesEvent::UndoStackChanged { can_undo, can_redo },
        );
    }
}

fn emit_trash_error(
    progress: &mut TransferProgress,
    err: io::Error,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    let msg = err.to_string();
    progress.finished = true;
    progress.failed_or_skipped = true;
    progress.error = Some(msg.clone());
    emit(tx, wake, FilesEvent::ActionError { action: "delete_to_trash".to_owned(), error: msg });
}

#[allow(clippy::too_many_arguments)]
fn finish_simple_transfer(
    task_id: u64,
    kind: TransferKind,
    candidate_paths: &[PathBuf],
    affected: Vec<PathBuf>,
    dest_dir: Option<PathBuf>,
    res: io::Result<usize>,
    terminal: Option<TransferProgress>,
    cancels: &Arc<Mutex<HashMap<u64, CancelToken>>>,
    pauses: &Arc<Mutex<HashMap<u64, PauseFlag>>>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    cleanup_task_controls(cancels, pauses, task_id);
    match res {
        Ok(_) => emit_affected_dirs(affected, tx, wake),
        Err(err) if err.kind() != io::ErrorKind::Interrupted => {
            if let Some(term) = terminal {
                maybe_emit_elevated_op_needed(&term, tx, wake);
            } else {
                let src_dirs = if dest_dir.is_none() { affected } else { Vec::new() };
                emit_transfer_error(task_id, kind, candidate_paths, err, src_dirs, dest_dir, tx, wake);
            }
        }
        Err(_) => {}
    }
}

fn cleanup_task_controls(
    cancels: &Arc<Mutex<HashMap<u64, CancelToken>>>,
    pauses: &Arc<Mutex<HashMap<u64, PauseFlag>>>,
    task_id: u64,
) {
    if let Ok(mut map) = cancels.lock() {
        map.remove(&task_id);
    }
    if let Ok(mut map) = pauses.lock() {
        map.remove(&task_id);
    }
}

struct TransferFinishCtx<'a> {
    task_id: u64,
    kind: TransferKind,
    sources: &'a [PathBuf],
    source_dirs: Vec<PathBuf>,
    dest_dir: Option<PathBuf>,
    undo: &'a Arc<Mutex<UndoStack>>,
    undo_path: Option<&'a PathBuf>,
    tag_store: &'a Arc<Mutex<TagStore>>,
    cancels: &'a Arc<Mutex<HashMap<u64, CancelToken>>>,
    pauses: &'a Arc<Mutex<HashMap<u64, PauseFlag>>>,
    tx: &'a mpsc::Sender<FilesEvent>,
    wake: &'a Option<FilesWakeCallback>,
}

fn finish_transfer_task(
    ctx: &TransferFinishCtx<'_>,
    res: io::Result<UndoRecord>,
    terminal: Option<TransferProgress>,
) {
    match res {
        Ok(record) if !record.is_empty() => {
            if let UndoRecord::Move { pairs, .. } = &record {
                sync_moved_tags(ctx.tag_store, pairs, ctx.tx, ctx.wake);
            }
            push_and_persist_undo(ctx.undo, ctx.undo_path, record, ctx.tx, ctx.wake);
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
        Err(err) => {
            if let Some(term) = terminal {
                maybe_emit_elevated_op_needed(&term, ctx.tx, ctx.wake);
            } else {
                emit_transfer_error(
                    ctx.task_id,
                    ctx.kind,
                    ctx.sources,
                    err,
                    ctx.source_dirs.clone(),
                    ctx.dest_dir.clone(),
                    ctx.tx,
                    ctx.wake,
                );
            }
        }
    }
    cleanup_task_controls(ctx.cancels, ctx.pauses, ctx.task_id);
}

fn collect_undo_tag_moves(record: &UndoRecord, reversed: bool) -> Vec<(PathBuf, PathBuf)> {
    match record {
        UndoRecord::Rename { from, to } => {
            if reversed {
                vec![(to.clone(), from.clone())]
            } else {
                vec![(from.clone(), to.clone())]
            }
        }
        UndoRecord::Move { pairs, .. } | UndoRecord::BatchRename { pairs } => {
            if reversed {
                pairs
                    .iter()
                    .rev()
                    .map(|(from, to)| (to.clone(), from.clone()))
                    .collect()
            } else {
                pairs.clone()
            }
        }
        UndoRecord::CreateDir { .. }
        | UndoRecord::CreateFile { .. }
        | UndoRecord::Copy { .. }
        | UndoRecord::Recycle { .. } => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_transfer_error(
    task_id: u64,
    kind: TransferKind,
    candidate_paths: &[PathBuf],
    err: io::Error,
    source_dirs: Vec<PathBuf>,
    dest_dir: Option<PathBuf>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    let mut progress = TransferProgress::started(task_id, kind, candidate_paths.len(), 0);
    progress.finished = true;
    progress.failed_or_skipped = true;
    progress.source_dirs = source_dirs;
    progress.dest_dir = dest_dir;
    progress.error = Some(err.to_string());
    enrich_terminal_error_progress(&mut progress, &err, candidate_paths);
    maybe_emit_elevated_op_needed(&progress, tx, wake);
    emit(tx, wake, FilesEvent::TransferUpdated(progress));
}

pub(super) fn collect_parent_dirs(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .filter(|p| !p.as_os_str().is_empty())
        .collect()
}

fn collect_undo_dirs(record: &UndoRecord) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push_parent = |p: &Path| {
        if let Some(parent) = p.parent()
            && !parent.as_os_str().is_empty()
        {
            out.push(parent.to_path_buf());
        }
    };
    match record {
        UndoRecord::Rename { from, to } => {
            push_parent(from);
            push_parent(to);
        }
        UndoRecord::CreateDir { path } | UndoRecord::CreateFile { path } => push_parent(path),
        UndoRecord::Move { pairs, .. } | UndoRecord::BatchRename { pairs } => {
            for (from, to) in pairs {
                push_parent(from);
                push_parent(to);
            }
        }
        UndoRecord::Copy {
            created,
            created_files,
            created_dirs,
            overwritten,
        } => {
            for p in created {
                push_parent(p);
            }
            for f in created_files {
                push_parent(&f.path);
            }
            for d in created_dirs {
                push_parent(d);
            }
            for o in overwritten {
                push_parent(&o.target);
            }
        }
        UndoRecord::Recycle { pairs } => {
            for rec in pairs {
                push_parent(&rec.original);
            }
        }
    }
    out
}

pub(super) fn emit_affected_dirs(
    dirs: impl IntoIterator<Item = PathBuf>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    let mut seen = HashSet::new();
    for dir in dirs {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let key = dir.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
        let norm = key.trim_end_matches('\\').to_owned();
        if seen.insert(norm) {
            emit(tx, wake, FilesEvent::DirectoryChanged(dir));
        }
    }
}
