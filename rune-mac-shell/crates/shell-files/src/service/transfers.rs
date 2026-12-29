//! `FilesEngine` async file transfers, mutations, undo/redo, and STA Windows Shell actions.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::archive::{create_zip_from_paths, extract_archive};
use crate::model::{
    BatchRenameItem, BatchRenameRule, ConflictPolicy, ShellMenuItem, TerminalKind, TransferKind,
    TransferProgress, UndoRecord,
};
use crate::ops::{
    CancelToken, UndoStack, apply_batch_rename, copy_items, create_directory, create_new_file,
    move_items, permanent_delete, safe_rename,
};
use crate::tags::TagStore;
use crate::vfs::ensure_os_shell_safe_path;

use super::engine::{FilesEngine, emit};
use super::events::{FilesEvent, FilesWakeCallback};
use super::vfs_ops::sync_moved_tags;

const PROGRESS_THROTTLE: Duration = Duration::from_millis(60);

struct ThrottledProgressEmitter<'a> {
    tx: &'a mpsc::Sender<FilesEvent>,
    wake: &'a Option<FilesWakeCallback>,
    last_emit: Option<Instant>,
}

impl<'a> ThrottledProgressEmitter<'a> {
    fn new(tx: &'a mpsc::Sender<FilesEvent>, wake: &'a Option<FilesWakeCallback>) -> Self {
        Self {
            tx,
            wake,
            last_emit: None,
        }
    }

    fn emit_progress(&mut self, progress: TransferProgress) {
        let now = Instant::now();
        let force = self.last_emit.is_none()
            || progress.finished
            || progress.cancelled
            || progress.error.is_some();
        if force
            || self
                .last_emit
                .is_some_and(|prev| now.duration_since(prev) >= PROGRESS_THROTTLE)
        {
            self.last_emit = Some(now);
            emit(self.tx, self.wake, FilesEvent::TransferUpdated(progress));
        }
    }
}

impl FilesEngine {
    /// Starts an asynchronous 256 KiB buffered copy task, returning its `task_id`.
    pub fn copy_items_async(
        &self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
    ) -> u64 {
        let (task_id, cancel) = self.register_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let undo = Arc::clone(&self.undo_stack);
        let tags = Arc::clone(&self.tag_store);
        let cancels = Arc::clone(&self.task_cancels);

        let affected = vec![dest_dir.clone()];
        let _ = thread::Builder::new()
            .name("nanofiles-copy".into())
            .spawn(move || {
                let mut throttled = ThrottledProgressEmitter::new(&tx, &wake);
                let res = copy_items(task_id, &sources, &dest_dir, policy, &cancel, |p| {
                    throttled.emit_progress(p);
                });
                let ctx = TransferFinishCtx {
                    task_id,
                    kind: TransferKind::Copy,
                    source_dirs: Vec::new(),
                    dest_dir: Some(dest_dir),
                    undo: &undo,
                    tag_store: &tags,
                    cancels: &cancels,
                    tx: &tx,
                    wake: &wake,
                };
                finish_transfer_task(&ctx, res);
                emit_affected_dirs(affected, &tx, &wake);
            });
        task_id
    }

    /// Starts an asynchronous move task, returning its `task_id`.
    pub fn move_items_async(
        &self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
    ) -> u64 {
        let (task_id, cancel) = self.register_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let undo = Arc::clone(&self.undo_stack);
        let tags = Arc::clone(&self.tag_store);
        let cancels = Arc::clone(&self.task_cancels);

        let source_dirs = collect_parent_dirs(&sources);
        let mut affected = source_dirs.clone();
        affected.push(dest_dir.clone());
        let _ = thread::Builder::new()
            .name("nanofiles-move".into())
            .spawn(move || {
                let mut throttled = ThrottledProgressEmitter::new(&tx, &wake);
                let res = move_items(task_id, &sources, &dest_dir, policy, &cancel, |p| {
                    throttled.emit_progress(p);
                });
                let ctx = TransferFinishCtx {
                    task_id,
                    kind: TransferKind::Move,
                    source_dirs,
                    dest_dir: Some(dest_dir),
                    undo: &undo,
                    tag_store: &tags,
                    cancels: &cancels,
                    tx: &tx,
                    wake: &wake,
                };
                finish_transfer_task(&ctx, res);
                emit_affected_dirs(affected, &tx, &wake);
            });
        task_id
    }

    /// Moves `paths` into the Windows Recycle Bin on the isolated STA Shell worker.
    pub fn delete_to_trash_async(&self, paths: Vec<PathBuf>) -> u64 {
        let (task_id, _cancel) = self.register_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let sta = Arc::clone(&self.sta_worker);
        let cancels = Arc::clone(&self.task_cancels);

        let affected = collect_parent_dirs(&paths);
        let _ = thread::Builder::new()
            .name("nanofiles-trash".into())
            .spawn(move || {
                let total = paths.len();
                let mut progress =
                    TransferProgress::started(task_id, TransferKind::DeleteToTrash, total, 0);
                emit(&tx, &wake, FilesEvent::TransferUpdated(progress.clone()));
                let safe_check = paths
                    .iter()
                    .try_for_each(|p| ensure_os_shell_safe_path(p).map(|_| ()));
                let ok = match safe_check.and_then(|()| sta.delete_to_trash(paths)) {
                    Ok(()) => {
                        progress.items_done = total;
                        progress.finished = true;
                        true
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        progress.finished = true;
                        progress.failed_or_skipped = true;
                        progress.error = Some(msg.clone());
                        emit(
                            &tx,
                            &wake,
                            FilesEvent::ActionError {
                                action: "delete_to_trash".to_owned(),
                                error: msg,
                            },
                        );
                        false
                    }
                };
                emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                if ok {
                    emit_affected_dirs(affected, &tx, &wake);
                }
                if let Ok(mut map) = cancels.lock() {
                    map.remove(&task_id);
                }
            });
        task_id
    }

    /// Permanently deletes `paths` off the UI thread.
    pub fn permanent_delete_async(&self, paths: Vec<PathBuf>) -> u64 {
        let (task_id, cancel) = self.register_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.task_cancels);

        let affected = collect_parent_dirs(&paths);
        let _ = thread::Builder::new()
            .name("nanofiles-delete".into())
            .spawn(move || {
                let mut throttled = ThrottledProgressEmitter::new(&tx, &wake);
                let res = permanent_delete(task_id, &paths, &cancel, |p| {
                    throttled.emit_progress(p);
                });
                match res {
                    Ok(_) => emit_affected_dirs(affected, &tx, &wake),
                    Err(err) if err.kind() != io::ErrorKind::Interrupted => {
                        emit_transfer_error(
                            task_id,
                            TransferKind::PermanentDelete,
                            err,
                            affected,
                            None,
                            &tx,
                            &wake,
                        );
                    }
                    Err(_) => {}
                }
                if let Ok(mut map) = cancels.lock() {
                    map.remove(&task_id);
                }
            });
        task_id
    }

    /// Extracts an archive off the UI thread with Zip Slip protection and progress reporting.
    pub fn extract_archive_async(&self, archive_path: PathBuf, dest_dir: PathBuf) -> u64 {
        let (task_id, cancel) = self.register_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.task_cancels);

        let affected = vec![dest_dir.clone()];
        let _ = thread::Builder::new()
            .name("nanofiles-extract".into())
            .spawn(move || {
                let mut throttled = ThrottledProgressEmitter::new(&tx, &wake);
                let res = extract_archive(&archive_path, &dest_dir, task_id, &cancel, |p| {
                    throttled.emit_progress(p);
                });
                match res {
                    Ok(_) => emit_affected_dirs(affected, &tx, &wake),
                    Err(err) if err.kind() != io::ErrorKind::Interrupted => {
                        emit_transfer_error(
                            task_id,
                            TransferKind::ExtractArchive,
                            err,
                            Vec::new(),
                            Some(dest_dir),
                            &tx,
                            &wake,
                        );
                    }
                    Err(_) => {}
                }
                if let Ok(mut map) = cancels.lock() {
                    map.remove(&task_id);
                }
            });
        task_id
    }

    /// Creates a `.zip` archive from `sources` off the UI thread.
    pub fn create_zip_async(&self, sources: Vec<PathBuf>, output_zip: PathBuf) -> u64 {
        let (task_id, cancel) = self.register_task();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.task_cancels);

        let affected: Vec<PathBuf> = output_zip.parent().map(Path::to_path_buf).into_iter().collect();
        let _ = thread::Builder::new()
            .name("nanofiles-zip".into())
            .spawn(move || {
                let mut throttled = ThrottledProgressEmitter::new(&tx, &wake);
                let res = create_zip_from_paths(&sources, &output_zip, task_id, &cancel, |p| {
                    throttled.emit_progress(p);
                });
                match res {
                    Ok(_) => emit_affected_dirs(affected, &tx, &wake),
                    Err(err) if err.kind() != io::ErrorKind::Interrupted => {
                        emit_transfer_error(
                            task_id,
                            TransferKind::CreateZip,
                            err,
                            Vec::new(),
                            output_zip.parent().map(Path::to_path_buf),
                            &tx,
                            &wake,
                        );
                    }
                    Err(_) => {}
                }
                if let Ok(mut map) = cancels.lock() {
                    map.remove(&task_id);
                }
            });
        task_id
    }

    /// Cancels a running background transfer task by `task_id`.
    pub fn cancel_task(&self, task_id: u64) -> bool {
        if let Ok(map) = self.task_cancels.lock()
            && let Some(tok) = map.get(&task_id)
        {
            tok.cancel();
            return true;
        }
        false
    }

    /// Creates a directory and records it on the undo stack.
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

    /// Safely renames a single item and records it on the undo stack.
    pub fn rename_item(&self, path: &Path, new_name: &str) -> io::Result<PathBuf> {
        let (target, record) = safe_rename(path, new_name)?;
        self.notify_paths_moved_for_tags(&[(path.to_path_buf(), target.clone())]);
        self.push_undo(record);
        if let Some(parent) = path.parent() {
            emit_affected_dirs([parent.to_path_buf()], &self.event_tx, &self.wake_cb);
        }
        Ok(target)
    }

    /// Applies a batch rename and records it on the undo stack.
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

    /// Undoes the last reversible file mutation.
    pub fn undo(&self) -> io::Result<Option<UndoRecord>> {
        let mut guard = self
            .undo_stack
            .lock()
            .map_err(|_| io::Error::other("undo stack lock poisoned"))?;
        let res = guard.undo()?;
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

    /// Redoes the last undone file mutation.
    pub fn redo(&self) -> io::Result<Option<UndoRecord>> {
        let mut guard = self
            .undo_stack
            .lock()
            .map_err(|_| io::Error::other("undo stack lock poisoned"))?;
        let res = guard.redo()?;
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

    fn push_undo(&self, record: UndoRecord) {
        if let Ok(mut guard) = self.undo_stack.lock() {
            guard.push(record);
            let (can_undo, can_redo) = (guard.can_undo(), guard.can_redo());
            drop(guard);
            emit(
                &self.event_tx,
                &self.wake_cb,
                FilesEvent::UndoStackChanged { can_undo, can_redo },
            );
        }
    }
}

struct TransferFinishCtx<'a> {
    task_id: u64,
    kind: TransferKind,
    source_dirs: Vec<PathBuf>,
    dest_dir: Option<PathBuf>,
    undo: &'a Arc<Mutex<UndoStack>>,
    tag_store: &'a Arc<Mutex<TagStore>>,
    cancels: &'a Arc<Mutex<HashMap<u64, CancelToken>>>,
    tx: &'a mpsc::Sender<FilesEvent>,
    wake: &'a Option<FilesWakeCallback>,
}

fn finish_transfer_task(ctx: &TransferFinishCtx<'_>, res: io::Result<UndoRecord>) {
    match res {
        Ok(record) if !record.is_empty() => {
            if let UndoRecord::Move { pairs, .. } = &record {
                sync_moved_tags(ctx.tag_store, pairs, ctx.tx, ctx.wake);
            }
            if let Ok(mut guard) = ctx.undo.lock() {
                guard.push(record);
                let (can_undo, can_redo) = (guard.can_undo(), guard.can_redo());
                drop(guard);
                emit(
                    ctx.tx,
                    ctx.wake,
                    FilesEvent::UndoStackChanged { can_undo, can_redo },
                );
            }
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
        Err(err) => emit_transfer_error(
            ctx.task_id,
            ctx.kind,
            err,
            ctx.source_dirs.clone(),
            ctx.dest_dir.clone(),
            ctx.tx,
            ctx.wake,
        ),
    }
    if let Ok(mut map) = ctx.cancels.lock() {
        map.remove(&ctx.task_id);
    }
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
        | UndoRecord::Copy { .. } => Vec::new(),
    }
}

fn emit_transfer_error(
    task_id: u64,
    kind: TransferKind,
    err: io::Error,
    source_dirs: Vec<PathBuf>,
    dest_dir: Option<PathBuf>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    let mut progress = TransferProgress::started(task_id, kind, 0, 0);
    progress.finished = true;
    progress.failed_or_skipped = true;
    progress.source_dirs = source_dirs;
    progress.dest_dir = dest_dir;
    progress.error = Some(err.to_string());
    emit(tx, wake, FilesEvent::TransferUpdated(progress));
}

fn collect_parent_dirs(paths: &[PathBuf]) -> Vec<PathBuf> {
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
    }
    out
}

fn emit_affected_dirs(
    dirs: impl IntoIterator<Item = PathBuf>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    let mut seen = std::collections::HashSet::new();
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
