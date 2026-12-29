//! Module 3 (`OP`) `FilesEngine` orchestration: properties aggregation, cancellable streaming
//! hashing, dual-pane folder comparison, Restart Manager process locking, UAC elevated
//! continuation, guarded ACL takeover, custom external commands, taskbar progress, and isolated
//! Windows Shell context-menu hosting.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::model::{
    ContextMenuPinConfig, CustomExternalCommand, FileHashAlgorithm, LockingProcessInfo,
    ShellMenuItem, TransferItemFailure, TransferKind, TransferProgress,
};
use crate::ops::{
    CancelToken, UndoStack, collect_properties_summary, compare_folders, compute_file_hash,
};
use crate::vfs::ensure_os_shell_safe_path;
use crate::win_shell::{
    CustomCommandsStore, ElevatedOpRequest, IsolatedShellHostClient, ShellHostConfig,
    TaskbarProgressState, apply_taskbar_progress, execute_custom_command, is_access_denied,
    is_sharing_or_lock_violation, launch_elevated_op_via_uac, query_locking_processes,
    validate_acl_takeover_target,
};

use super::engine::{FilesEngine, emit};
use super::events::{FilesEvent, FilesWakeCallback};
use super::transfers::{collect_parent_dirs, emit_affected_dirs};

const HASH_PROGRESS_THROTTLE: Duration = Duration::from_millis(50);
const TRANSFER_QUEUE_WORKERS: usize = 2;

struct TransferJob {
    volume_keys: Vec<String>,
    run: Box<dyn FnOnce() + Send + 'static>,
}

struct TransferQueueState {
    pending: VecDeque<TransferJob>,
    active_volumes: HashSet<String>,
    shutdown: bool,
}

struct TransferQueueShared {
    state: Mutex<TransferQueueState>,
    cv: Condvar,
}

/// Bounded volume-aware transfer scheduler: serializes same-volume transfers while permitting up
/// to 2 concurrent cross-volume transfers without spawning unbounded threads.
pub(super) struct TransferQueue {
    shared: Arc<TransferQueueShared>,
    workers: Vec<JoinHandle<()>>,
}

impl TransferQueue {
    pub(super) fn new() -> Self {
        let shared = Arc::new(TransferQueueShared {
            state: Mutex::new(TransferQueueState {
                pending: VecDeque::new(),
                active_volumes: HashSet::new(),
                shutdown: false,
            }),
            cv: Condvar::new(),
        });
        let workers = (0..TRANSFER_QUEUE_WORKERS)
            .filter_map(|idx| {
                let shared = Arc::clone(&shared);
                thread::Builder::new()
                    .name(format!("nanofiles-xfer-{idx}"))
                    .spawn(move || transfer_worker_loop(&shared))
                    .ok()
            })
            .collect();
        Self { shared, workers }
    }

    pub(super) fn submit(&self, volume_keys: Vec<String>, job: impl FnOnce() + Send + 'static) {
        let Ok(mut st) = self.shared.state.lock() else {
            return;
        };
        if st.shutdown {
            return;
        }
        st.pending.push_back(TransferJob {
            volume_keys,
            run: Box::new(job),
        });
        self.shared.cv.notify_all();
    }
}

impl Drop for TransferQueue {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.shutdown = true;
            st.pending.clear();
            self.shared.cv.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

struct ActiveVolumesGuard {
    shared: Arc<TransferQueueShared>,
    volume_keys: Vec<String>,
}

impl Drop for ActiveVolumesGuard {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.state.lock() {
            for key in &self.volume_keys {
                st.active_volumes.remove(key);
            }
            self.shared.cv.notify_all();
        }
    }
}

fn transfer_worker_loop(shared: &Arc<TransferQueueShared>) {
    loop {
        let next_job = {
            let Ok(mut st) = shared.state.lock() else {
                return;
            };
            loop {
                if st.shutdown {
                    break None;
                }
                let runnable_pos = st.pending.iter().position(|job| {
                    job.volume_keys.iter().all(|vol| !st.active_volumes.contains(vol))
                });
                if let Some(pos) = runnable_pos
                    && let Some(job) = st.pending.remove(pos)
                {
                    for vol in &job.volume_keys {
                        st.active_volumes.insert(vol.clone());
                    }
                    break Some(job);
                }
                let Ok(next) = shared.cv.wait(st) else {
                    return;
                };
                st = next;
            }
        };
        let Some(job) = next_job else {
            return;
        };
        let _guard = ActiveVolumesGuard {
            shared: Arc::clone(shared),
            volume_keys: job.volume_keys,
        };
        (job.run)();
    }
}

fn volume_key_for_path(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = raw.strip_prefix("\\\\?\\").unwrap_or(&raw);
    if let Some(unc) = stripped.strip_prefix("UNC\\").or_else(|| stripped.strip_prefix("\\\\")) {
        let mut parts = unc.split('\\').filter(|s| !s.is_empty());
        if let (Some(host), Some(share)) = (parts.next(), parts.next()) {
            return format!("\\\\{}\\{}", host.to_ascii_lowercase(), share.to_ascii_lowercase());
        }
        return format!("\\\\{}", unc.to_ascii_lowercase());
    }
    let bytes = stripped.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return format!("{}:", (bytes[0] as char).to_ascii_lowercase());
    }
    "default".to_owned()
}

pub(super) fn collect_volume_keys(paths: &[PathBuf], extra: Option<&Path>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut keys = Vec::new();
    for path in paths {
        let key = volume_key_for_path(path);
        if seen.insert(key.clone()) {
            keys.push(key);
        }
    }
    if let Some(extra_path) = extra {
        let key = volume_key_for_path(extra_path);
        if seen.insert(key.clone()) {
            keys.push(key);
        }
    }
    if keys.is_empty() {
        keys.push("default".to_owned());
    }
    keys.sort();
    keys
}

pub(super) fn load_undo_stack(data_dir: &Path) -> (UndoStack, PathBuf) {
    let path = data_dir.join("nanofiles-undo.json");
    let stack = match UndoStack::load_from_path(&path) {
        Ok(loaded) => loaded,
        Err(err) => {
            eprintln!(
                "[shell-files] undo history load failed at '{}': {err}; falling back to empty",
                path.display()
            );
            UndoStack::new()
        }
    };
    (stack, path)
}

pub(super) fn persist_undo_stack(stack: &UndoStack, path: Option<&PathBuf>) {
    if let Some(target) = path
        && let Err(err) = stack.save_to_path(target)
    {
        eprintln!(
            "[shell-files] undo history save failed at '{}': {err}",
            target.display()
        );
    }
}

pub(super) fn load_custom_commands_store(data_dir: &Path) -> CustomCommandsStore {
    let path = data_dir.join("custom_commands.json");
    match CustomCommandsStore::load(path.clone()) {
        Ok(store) => store,
        Err(err) => {
            eprintln!(
                "[shell-files] custom commands store load failed at '{}': {err}; falling back to empty",
                path.display()
            );
            CustomCommandsStore::empty(path)
        }
    }
}

pub(super) fn create_isolated_shell_host() -> Arc<IsolatedShellHostClient> {
    Arc::new(IsolatedShellHostClient::new(ShellHostConfig {
        host_exe: std::env::current_exe().ok(),
        ..ShellHostConfig::default()
    }))
}

pub(super) fn enrich_transfer_progress(
    progress: &mut TransferProgress,
    top_err: Option<&io::Error>,
) {
    let top_is_lock = top_err.is_some_and(is_sharing_or_lock_violation);
    for failure in &mut progress.failed_items {
        if failure.locking_processes.is_empty() && (!failure.needs_elevation || top_is_lock) {
            failure.locking_processes = query_locking_processes(&failure.path);
        }
        if failure.needs_elevation
            && !progress
                .elevation_candidates
                .iter()
                .any(|p| p == &failure.path)
        {
            progress.elevation_candidates.push(failure.path.clone());
        }
    }
}

pub(super) fn enrich_terminal_error_progress(
    progress: &mut TransferProgress,
    err: &io::Error,
    candidate_paths: &[PathBuf],
) {
    let access_denied = is_access_denied(err);
    let lock_violation = is_sharing_or_lock_violation(err);
    if progress.failed_items.is_empty() && (access_denied || lock_violation) {
        for path in candidate_paths {
            let locking_processes = if lock_violation {
                query_locking_processes(path)
            } else {
                Vec::new()
            };
            progress.failed_items.push(TransferItemFailure {
                path: path.clone(),
                reason: err.to_string(),
                locking_processes,
                needs_elevation: access_denied,
            });
            if access_denied && !progress.elevation_candidates.iter().any(|p| p == path) {
                progress.elevation_candidates.push(path.clone());
            }
        }
    } else {
        enrich_transfer_progress(progress, Some(err));
    }
}

pub(super) fn maybe_emit_elevated_op_needed(
    progress: &TransferProgress,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    if progress.elevation_candidates.is_empty() {
        return;
    }
    let reason = progress
        .error
        .clone()
        .unwrap_or_else(|| "access denied; administrator elevation required".to_owned());
    emit(
        tx,
        wake,
        FilesEvent::ElevatedOpNeeded {
            task_id: progress.task_id,
            kind: progress.kind,
            paths: progress.elevation_candidates.clone(),
            dest_dir: progress.dest_dir.clone(),
            reason,
        },
    );
}

impl FilesEngine {
    /// Overrides the JSON persistence path for `UndoStack` (or disables persistence with `None`),
    /// immediately loading any valid persisted history from the new path.
    pub fn with_undo_store_path(mut self, path: Option<PathBuf>) -> Self {
        if let Some(ref store_path) = path {
            let loaded = UndoStack::load_from_path(store_path).unwrap_or_else(|err| {
                eprintln!(
                    "[shell-files] undo history load failed at '{}': {err}; falling back to empty",
                    store_path.display()
                );
                UndoStack::new()
            });
            if let Ok(mut guard) = self.undo_stack.lock() {
                *guard = loaded;
            }
        }
        self.undo_store_path = path;
        self
    }

    /// Collects multi-selection properties asynchronously on the local worker pool without
    /// hydrating cloud placeholders, emitting `FilesEvent::FilePropertiesReady` (`OP-P2-01`).
    pub fn request_properties_async(&self, paths: Vec<PathBuf>) -> u64 {
        let request_id = self.next_task_id.fetch_add(1, Ordering::AcqRel);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            let cancel = CancelToken::new();
            match collect_properties_summary(&paths, &cancel) {
                Ok(summary) => emit(
                    &tx,
                    &wake,
                    FilesEvent::FilePropertiesReady {
                        request_id,
                        summary,
                    },
                ),
                Err(err) if err.kind() != io::ErrorKind::Interrupted => emit(
                    &tx,
                    &wake,
                    FilesEvent::ActionError {
                        action: "properties".to_owned(),
                        error: err.to_string(),
                    },
                ),
                Err(_) => {}
            }
        });
        request_id
    }

    /// Starts a cancellable streaming cryptographic hash (`SHA-256`, `BLAKE3`, or `MD5`) on the
    /// worker pool, emitting throttled `FileHashProgress` and final `FileHashReady` (or
    /// `ActionError` for invalid/online-only cloud targets) (`OP-P2-01`).
    pub fn start_file_hash_async(&self, path: PathBuf, algorithm: FileHashAlgorithm) -> u64 {
        let request_id = self.next_task_id.fetch_add(1, Ordering::AcqRel);
        let cancel = CancelToken::new();
        if let Ok(mut map) = self.hash_cancels.lock() {
            map.insert(request_id, cancel.clone());
        }
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.hash_cancels);

        self.worker_pool.submit(move || {
            let mut last_emit: Option<Instant> = None;
            let res = compute_file_hash(request_id, &path, algorithm, &cancel, |prog| {
                let now = Instant::now();
                let force = last_emit.is_none()
                    || prog.bytes_done == 0
                    || prog.bytes_done >= prog.bytes_total;
                if force
                    || last_emit
                        .is_some_and(|prev| now.duration_since(prev) >= HASH_PROGRESS_THROTTLE)
                {
                    last_emit = Some(now);
                    emit(&tx, &wake, FilesEvent::FileHashProgress(prog));
                }
            });
            match res {
                Ok(result) => emit(&tx, &wake, FilesEvent::FileHashReady(result)),
                Err(err) if err.kind() != io::ErrorKind::Interrupted => emit(
                    &tx,
                    &wake,
                    FilesEvent::ActionError {
                        action: "file_hash".to_owned(),
                        error: err.to_string(),
                    },
                ),
                Err(_) => {}
            }
            if let Ok(mut map) = cancels.lock() {
                map.remove(&request_id);
            }
        });
        request_id
    }

    /// Cancels an active streaming file hash request by `request_id`.
    pub fn cancel_file_hash(&self, request_id: u64) {
        if let Ok(mut map) = self.hash_cancels.lock()
            && let Some(tok) = map.remove(&request_id)
        {
            tok.cancel();
        }
    }

    /// Compares two directories asynchronously on the worker pool and emits
    /// `FilesEvent::FolderCompareReady` (`OP-P2-02`).
    pub fn compare_folders_async(&self, left_dir: PathBuf, right_dir: PathBuf) -> u64 {
        let request_id = self.next_task_id.fetch_add(1, Ordering::AcqRel);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            let cancel = CancelToken::new();
            match compare_folders(&left_dir, &right_dir, &cancel) {
                Ok(result) => emit(
                    &tx,
                    &wake,
                    FilesEvent::FolderCompareReady { request_id, result },
                ),
                Err(err) if err.kind() != io::ErrorKind::Interrupted => emit(
                    &tx,
                    &wake,
                    FilesEvent::ActionError {
                        action: "compare_folders".to_owned(),
                        error: err.to_string(),
                    },
                ),
                Err(_) => {}
            }
        });
        request_id
    }

    /// Queries Windows Restart Manager for processes holding an open lock on `path` (`OP-P1-04`).
    #[must_use]
    pub fn query_locking_processes(&self, path: &Path) -> Vec<LockingProcessInfo> {
        query_locking_processes(path)
    }

    /// Launches a UAC-elevated continuation helper for `paths` that previously failed with
    /// `ERROR_ACCESS_DENIED`, emitting `TransferUpdated`, `DirectoryChanged`, or `ActionError`
    /// (`OP-P1-04`).
    pub fn request_elevated_op_async(
        &self,
        task_id: u64,
        kind: TransferKind,
        paths: Vec<PathBuf>,
        dest_dir: Option<PathBuf>,
        overwrite: bool,
    ) {
        let request = match kind {
            TransferKind::Copy => match dest_dir.clone() {
                Some(dest) => ElevatedOpRequest::CopyItems {
                    sources: paths.clone(),
                    dest_dir: dest,
                    overwrite,
                },
                None => {
                    emit(
                        &self.event_tx,
                        &self.wake_cb,
                        FilesEvent::ActionError {
                            action: "elevated_op".to_owned(),
                            error: "elevated copy requires a destination directory".to_owned(),
                        },
                    );
                    return;
                }
            },
            TransferKind::Move => match dest_dir.clone() {
                Some(dest) => ElevatedOpRequest::MoveItems {
                    sources: paths.clone(),
                    dest_dir: dest,
                    overwrite,
                },
                None => {
                    emit(
                        &self.event_tx,
                        &self.wake_cb,
                        FilesEvent::ActionError {
                            action: "elevated_op".to_owned(),
                            error: "elevated move requires a destination directory".to_owned(),
                        },
                    );
                    return;
                }
            },
            TransferKind::PermanentDelete => ElevatedOpRequest::PermanentDelete {
                paths: paths.clone(),
            },
            _ => {
                emit(
                    &self.event_tx,
                    &self.wake_cb,
                    FilesEvent::ActionError {
                        action: "elevated_op".to_owned(),
                        error: format!("elevated helper does not support transfer kind {kind:?}"),
                    },
                );
                return;
            }
        };

        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let total = paths.len();
        let source_dirs = collect_parent_dirs(&paths);
        let mut affected = source_dirs.clone();
        if let Some(ref dest) = dest_dir {
            affected.push(dest.clone());
        }

        self.worker_pool.submit(move || {
            let mut progress = TransferProgress::started(task_id, kind, total, 0);
            progress.source_dirs = source_dirs;
            progress.dest_dir = dest_dir;
            emit(&tx, &wake, FilesEvent::TransferUpdated(progress.clone()));

            let exe = match std::env::current_exe() {
                Ok(exe) => exe,
                Err(err) => {
                    let msg = format!("unable to locate current executable: {err}");
                    progress.finished = true;
                    progress.failed_or_skipped = true;
                    progress.error = Some(msg.clone());
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::ActionError {
                            action: "elevated_op".to_owned(),
                            error: msg,
                        },
                    );
                    return;
                }
            };

            match launch_elevated_op_via_uac(&exe, &request) {
                Ok(resp) => {
                    progress.items_done = resp.completed_count;
                    progress.finished = true;
                    progress.failed_or_skipped = !resp.succeeded || !resp.failed.is_empty();
                    progress.failed_items = resp
                        .failed
                        .into_iter()
                        .map(|(path, reason)| TransferItemFailure {
                            path,
                            reason,
                            locking_processes: Vec::new(),
                            needs_elevation: false,
                        })
                        .collect();
                    progress.error = resp.error.clone();
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    if resp.completed_count > 0 {
                        emit_affected_dirs(affected, &tx, &wake);
                    }
                    if !resp.succeeded {
                        let msg = resp
                            .error
                            .unwrap_or_else(|| "elevated operation failed".to_owned());
                        emit(
                            &tx,
                            &wake,
                            FilesEvent::ActionError {
                                action: "elevated_op".to_owned(),
                                error: msg,
                            },
                        );
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    progress.finished = true;
                    progress.failed_or_skipped = true;
                    progress.cancelled = err.kind() == io::ErrorKind::Interrupted;
                    progress.error = Some(msg.clone());
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    if err.kind() != io::ErrorKind::Interrupted {
                        emit(
                            &tx,
                            &wake,
                            FilesEvent::ActionError {
                                action: "elevated_op".to_owned(),
                                error: msg,
                            },
                        );
                    }
                }
            }
        });
    }

    /// Validates `dir` against protected Windows system paths first, then requests an elevated
    /// ACL/ownership takeover and emits `FilesEvent::AclTakeoverFinished` (`OP-P2-04`).
    pub fn request_acl_takeover_async(&self, dir: PathBuf) {
        if let Err(err) = validate_acl_takeover_target(&dir) {
            emit(
                &self.event_tx,
                &self.wake_cb,
                FilesEvent::AclTakeoverFinished {
                    dir,
                    succeeded: false,
                    error: Some(err.to_string()),
                },
            );
            return;
        }

        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            let exe = match std::env::current_exe() {
                Ok(exe) => exe,
                Err(err) => {
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::AclTakeoverFinished {
                            dir,
                            succeeded: false,
                            error: Some(format!("unable to locate current executable: {err}")),
                        },
                    );
                    return;
                }
            };
            let request = ElevatedOpRequest::TakeOwnershipAndGrantAccess { dir: dir.clone() };
            match launch_elevated_op_via_uac(&exe, &request) {
                Ok(resp) => {
                    let succeeded = resp.succeeded;
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::AclTakeoverFinished {
                            dir: dir.clone(),
                            succeeded,
                            error: resp.error,
                        },
                    );
                    if succeeded {
                        emit(&tx, &wake, FilesEvent::DirectoryChanged(dir));
                    }
                }
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::AclTakeoverFinished {
                        dir,
                        succeeded: false,
                        error: Some(err.to_string()),
                    },
                ),
            }
        });
    }

    /// Returns all persisted custom external tool commands (`OP-P2-03`).
    #[must_use]
    pub fn custom_commands(&self) -> Vec<CustomExternalCommand> {
        self.custom_commands
            .lock()
            .map(|store| store.commands().to_vec())
            .unwrap_or_default()
    }

    /// Returns the persisted Windows Shell context menu pin & ordering configuration (`OP-P2-03`).
    #[must_use]
    pub fn context_menu_pins(&self) -> ContextMenuPinConfig {
        self.custom_commands
            .lock()
            .map(|store| store.pins().clone())
            .unwrap_or_default()
    }

    /// Inserts or updates a custom external command, persists atomically, and emits
    /// `FilesEvent::CustomCommandsUpdated` (`OP-P2-03`).
    pub fn save_custom_command(&self, cmd: CustomExternalCommand) -> io::Result<()> {
        let (commands, pins) = {
            let mut store = self
                .custom_commands
                .lock()
                .map_err(|_| io::Error::other("custom commands store lock poisoned"))?;
            store.upsert_command(cmd)?;
            (store.commands().to_vec(), store.pins().clone())
        };
        emit(
            &self.event_tx,
            &self.wake_cb,
            FilesEvent::CustomCommandsUpdated { commands, pins },
        );
        Ok(())
    }

    /// Deletes a custom external command by `id`, persists atomically, and emits
    /// `FilesEvent::CustomCommandsUpdated` when removed (`OP-P2-03`).
    pub fn delete_custom_command(&self, id: &str) -> io::Result<bool> {
        let (removed, commands, pins) = {
            let mut store = self
                .custom_commands
                .lock()
                .map_err(|_| io::Error::other("custom commands store lock poisoned"))?;
            let removed = store.remove_command(id)?;
            (removed, store.commands().to_vec(), store.pins().clone())
        };
        if removed {
            emit(
                &self.event_tx,
                &self.wake_cb,
                FilesEvent::CustomCommandsUpdated { commands, pins },
            );
        }
        Ok(removed)
    }

    /// Toggles pinning for a Windows Shell context menu label/verb, persists atomically, and emits
    /// `FilesEvent::CustomCommandsUpdated`. Returns the new pinned state (`OP-P2-03`).
    pub fn toggle_pin_shell_menu_item(&self, label: String) -> io::Result<bool> {
        let trimmed = label.trim().to_owned();
        if trimmed.is_empty() {
            return Ok(false);
        }
        let (now_pinned, commands, pins) = {
            let mut store = self
                .custom_commands
                .lock()
                .map_err(|_| io::Error::other("custom commands store lock poisoned"))?;
            let already_pinned = store
                .pins()
                .pinned_shell_items
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&trimmed));
            if already_pinned {
                let _ = store.unpin_shell_item(&trimmed)?;
                (false, store.commands().to_vec(), store.pins().clone())
            } else {
                store.pin_shell_item(trimmed)?;
                (true, store.commands().to_vec(), store.pins().clone())
            }
        };
        emit(
            &self.event_tx,
            &self.wake_cb,
            FilesEvent::CustomCommandsUpdated { commands, pins },
        );
        Ok(now_pinned)
    }

    /// Executes a saved custom external command against `target_path` without shell interpolation.
    pub fn execute_custom_command(&self, cmd_id: &str, target_path: &Path) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(target_path)?;
        let cmd = {
            let store = self
                .custom_commands
                .lock()
                .map_err(|_| io::Error::other("custom commands store lock poisoned"))?;
            store
                .commands()
                .iter()
                .find(|item| item.id == cmd_id)
                .cloned()
        };
        let Some(cmd) = cmd else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("custom command '{cmd_id}' not found"),
            ));
        };
        execute_custom_command(&cmd, target_path)
    }

    /// Updates the Windows Taskbar progress indicator (`ITaskbarList3`) for `hwnd` (`OP-P0-03`).
    /// Safe no-op when `hwnd == 0`.
    pub fn set_taskbar_progress(&self, hwnd: isize, state: TaskbarProgressState) {
        let _ = apply_taskbar_progress(hwnd, state);
    }

    /// Queries third-party Windows Shell context menu items through the Job-Object-isolated child
    /// host (`--files-shell-host`), degrading cleanly to an empty list when the circuit breaker is
    /// open or the isolated host fails (`OP-P1-06`).
    pub fn query_system_context_menu_isolated(&self, path: &Path) -> io::Result<Vec<ShellMenuItem>> {
        let _ = ensure_os_shell_safe_path(path)?;
        match self.shell_host.query_context_menu(path) {
            Ok(items) => Ok(items),
            Err(_) => Ok(Vec::new()),
        }
    }

    /// Invokes a third-party Windows Shell context menu verb through the isolated host (`OP-P1-06`).
    pub fn invoke_system_context_menu_isolated(&self, path: &Path, command_id: u32) -> io::Result<()> {
        let _ = ensure_os_shell_safe_path(path)?;
        self.shell_host.invoke_context_menu(path, command_id)
    }
}
