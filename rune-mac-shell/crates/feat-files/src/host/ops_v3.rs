//! Wave 2 Module 3 (`OP`, all 15 items) host integration for [`FilesWindowController`]:
//! - Non-blocking operation error / Restart Manager locking-process toasts (`OP-P0-02`, `OP-P1-04`)
//! - Conflict queue with source/destination metadata & "Apply to All" (`OP-P0-02`)
//! - Transfer speed/ETA/pause/resume/failed-item Retry & Skip + Taskbar `ITaskbarList3` progress (`OP-P0-03`, `OP-P1-05`)
//! - Full Batch Rename submission with error toast reporting (`OP-P0-04`)
//! - Partial UAC continuation & guarded ACL takeover (`OP-P1-04`, `OP-P2-04`)
//! - Isolated Shell extension host + menu pinning & custom external commands (`OP-P1-06`, `OP-P2-03`)
//! - Liquid Glass Properties & streaming hash verification (`OP-P2-01`)
//! - Verify-after-copy & Dual-Pane Folder Comparison (`OP-P2-02`)
//! - DropShelf <-> NanoIsland `SharedShelfHub` bidirectional sync with zero feedback loop (`OP-P2-03`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use nano_shell_api::{
    SharedShelfHub, SharedShelfItem, SharedShelfOrigin, SharedShelfSnapshot,
    global_shared_shelf_hub,
};
use shell_files::win_shell::{
    IsolatedShellHostClient, ShellHostConfig, TaskbarProgressState,
    apply_shell_menu_pins_and_order, validate_acl_takeover_target,
};
use shell_files::{
    BrowseLocation, ConflictPolicy, ContextMenuPinConfig, CustomExternalCommand, FilesEngine,
    FilesEvent, TransferKind, TransferProgress,
};
use shell_ui::i18n::files::files_strings;

use crate::ui::{
    AclTakeoverBannerView, AclTakeoverEvent, FilesFileOpAction, FilesShellMenuEntry,
    LockingProcessInfo, NanoFilesState, OpToastEvent, OpToastItem, OpToastKind,
    UacContinuationEvent, UacContinuationView,
};

use super::controller::FilesWindowController;
use super::mapping::{map_shelf_item, map_transfer_progress};
use super::workspace::{map_shell_menu_entries, normalize_win_path_key};

const MAX_OP_TOAST_HISTORY: usize = 12;

/// RAII subscription guard that unregisters this controller from [`global_shared_shelf_hub`]
/// automatically when dropped or reset.
#[derive(Default)]
pub(super) struct SharedShelfSubscriptionGuard {
    token: Option<u64>,
}

impl SharedShelfSubscriptionGuard {
    pub(super) fn replace(&mut self, next: Option<u64>) {
        if let Some(prev) = self.token.take() {
            global_shared_shelf_hub().unsubscribe(prev);
        }
        self.token = next;
    }

    pub(super) fn clear(&mut self) {
        self.replace(None);
    }
}

impl Drop for SharedShelfSubscriptionGuard {
    fn drop(&mut self) {
        self.clear();
    }
}

#[derive(Clone, Debug)]
pub(super) struct TransferRetryMeta {
    pub(super) kind: TransferKind,
    pub(super) dest_dir: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct ToastRetryTarget {
    kind: TransferKind,
    path: PathBuf,
    dest_dir: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct PendingUacContinuation {
    task_id: u64,
    kind: TransferKind,
    paths: Vec<PathBuf>,
    dest_dir: Option<PathBuf>,
}

/// Cohesive Module 3 (`OP`) controller state embedded inside [`FilesWindowController`].
#[derive(Default)]
pub(super) struct OpsV3ControllerState {
    pub(super) shared_shelf_sub: SharedShelfSubscriptionGuard,
    pub(super) verify_after_copy: bool,
    next_toast_id: u64,
    emitted_lock_toasts: HashSet<(u64, String)>,
    pub(super) transfer_retry_meta: HashMap<u64, TransferRetryMeta>,
    toast_retry_targets: HashMap<u64, ToastRetryTarget>,
    pending_uac: Option<PendingUacContinuation>,
    pub(super) properties_request_id: u64,
    pub(super) properties_paths: Vec<PathBuf>,
    pub(super) active_hash_request_id: u64,
    pub(super) folder_compare_request_id: u64,
    pub(super) custom_commands: Vec<CustomExternalCommand>,
    pub(super) context_menu_pins: ContextMenuPinConfig,
    pub(super) isolated_shell_host: Option<Arc<IsolatedShellHostClient>>,
}

impl OpsV3ControllerState {
    pub(super) fn next_toast_id(&mut self) -> u64 {
        self.next_toast_id = self.next_toast_id.saturating_add(1).max(1);
        self.next_toast_id
    }

    pub(super) fn reset_transient(&mut self) {
        self.shared_shelf_sub.clear();
        self.emitted_lock_toasts.clear();
        self.transfer_retry_meta.clear();
        self.toast_retry_targets.clear();
        self.pending_uac = None;
        self.properties_request_id = 0;
        self.properties_paths.clear();
        self.active_hash_request_id = 0;
        self.folder_compare_request_id = 0;
        if let Some(host) = self.isolated_shell_host.take() {
            host.shutdown();
        }
    }
}

/// Result of handling `FilesEvent::TransferUpdated` inside `ops_v3.rs`.
pub(super) struct TransferEventOutcome {
    pub(super) finished: bool,
    pub(super) changed_dirs: Vec<PathBuf>,
    pub(super) completed_dest: Option<(PathBuf, Vec<PathBuf>)>,
}

impl FilesWindowController {
    /// Initializes Module 3 state on a newly booted [`FilesEngine`]: loads custom commands,
    /// context menu pins, isolated shell host client, and subscribes to `global_shared_shelf_hub`
    /// when non-headless.
    pub(super) fn init_engine_op_v3(
        &mut self,
        engine: &FilesEngine,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        self.ops_v3.custom_commands = engine.custom_commands();
        self.ops_v3.context_menu_pins = engine.context_menu_pins();
        if self.ops_v3.isolated_shell_host.is_none() {
            self.ops_v3.isolated_shell_host = Some(Arc::new(IsolatedShellHostClient::new(
                ShellHostConfig {
                    host_exe: std::env::current_exe().ok(),
                    ..ShellHostConfig::default()
                },
            )));
        }
        if !self.is_headless {
            self.subscribe_shared_shelf_hub(self_weak);
        }
    }

    /// Subscribes this controller to `global_shared_shelf_hub()` so items staged on NanoIsland
    /// mirror into NanoFiles `DropShelf` with zero feedback loop (`OP-P2-03`).
    pub(super) fn subscribe_shared_shelf_hub(&mut self, self_weak: &Weak<Mutex<Self>>) {
        let weak = Weak::clone(self_weak);
        let handle = self.handle.clone();
        let token = global_shared_shelf_hub().subscribe(Arc::new(move |snap| {
            if snap.origin == SharedShelfOrigin::NanoFiles {
                return;
            }
            let cloned = snap.clone();
            let weak_ui = Weak::clone(&weak);
            handle.update(move |state, _| {
                if let Some(arc) = weak_ui.upgrade()
                    && let Ok(mut ctrl) = arc.lock()
                {
                    ctrl.apply_shared_shelf_snapshot(&cloned, state);
                }
            });
        }));
        self.ops_v3.shared_shelf_sub.replace(Some(token));
    }

    /// Applies an incoming [`SharedShelfSnapshot`] from NanoIsland into `DropShelf` and UI state
    /// without re-publishing back to the hub (zero feedback loop).
    pub(crate) fn apply_shared_shelf_snapshot(
        &mut self,
        snap: &SharedShelfSnapshot,
        state: &mut NanoFilesState,
    ) {
        if snap.origin == SharedShelfOrigin::NanoFiles {
            return;
        }
        let paths: Vec<PathBuf> = snap.items.iter().map(|i| PathBuf::from(&i.path)).collect();
        if let Some(eng) = self.engine.as_mut() {
            eng.shelf_mut().clear();
            eng.shelf_mut().add_many(paths);
            state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
        } else {
            state.shelf_items = snap
                .items
                .iter()
                .map(|i| {
                    let ext = Path::new(&i.path)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let icon = if i.is_dir {
                        crate::ui::FilesEntryIconKind::Folder
                    } else {
                        super::mapping::map_entry_icon_kind(
                            shell_files::model::classify_extension(&ext),
                            &ext,
                        )
                    };
                    crate::ui::FilesShelfItem {
                        path: i.path.clone(),
                        name: i.name.clone(),
                        is_dir: i.is_dir,
                        icon,
                    }
                })
                .collect();
        }
    }

    /// Pushes current `DropShelf` items to `global_shared_shelf_hub()` under
    /// [`SharedShelfOrigin::NanoFiles`].
    pub(super) fn push_shelf_to_shared_hub(&self) {
        if self.is_headless {
            return;
        }
        self.push_shelf_to_hub(global_shared_shelf_hub());
    }

    /// Pushes current `DropShelf` items to a specific [`SharedShelfHub`] instance.
    pub(crate) fn push_shelf_to_hub(&self, hub: &SharedShelfHub) {
        let items: Vec<SharedShelfItem> = self
            .engine
            .as_ref()
            .map(|eng| {
                eng.shelf()
                    .items()
                    .iter()
                    .map(|item| SharedShelfItem {
                        path: item.path.to_string_lossy().into_owned(),
                        name: item.name.clone(),
                        is_dir: item.is_dir,
                        size_bytes: item.size_bytes,
                    })
                    .collect()
            })
            .unwrap_or_default();
        hub.replace_items(SharedShelfOrigin::NanoFiles, items);
    }

    /// Resets transient Module 3 state and clears Windows Taskbar progress when closing a window.
    pub(super) fn reset_ops_v3_on_close(&mut self) {
        if let Some(eng) = self.engine.as_ref() {
            eng.set_taskbar_progress(self.hwnd, TaskbarProgressState::None);
        }
        self.ops_v3.reset_transient();
    }

    /// Routes Module 3 (`OP`) variants of [`FilesFileOpAction`]. Returns `true` if handled.
    pub(super) fn handle_op_v3_file_op_action(
        &mut self,
        action: &FilesFileOpAction,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) -> bool {
        match action {
            FilesFileOpAction::TogglePauseTransfer(task_id) => {
                if let Some(eng) = self.engine.as_ref()
                    && let Some(paused) = eng.toggle_transfer_pause(*task_id)
                {
                    if let Some(t) = state.transfers.iter_mut().find(|t| t.task_id == *task_id) {
                        t.paused = paused;
                    }
                    self.sync_taskbar_progress_from_transfers(state);
                }
                true
            }
            FilesFileOpAction::ToggleVerifyAfterCopy => {
                self.ops_v3.verify_after_copy = !self.ops_v3.verify_after_copy;
                state.verify_after_copy = self.ops_v3.verify_after_copy;
                true
            }
            FilesFileOpAction::RetryTransferItem { task_id, path } => {
                self.retry_failed_transfer_item(*task_id, path, state, self_weak);
                true
            }
            FilesFileOpAction::SkipTransferItem { task_id, path } => {
                if let Some(t) = state.transfers.iter_mut().find(|t| t.task_id == *task_id) {
                    t.failed_items.retain(|item| !item.path.eq_ignore_ascii_case(path));
                }
                true
            }
            FilesFileOpAction::ShowProperties(paths) => {
                self.open_properties_modal_v3(paths, state);
                true
            }
            FilesFileOpAction::PropertiesEvent(ev) => {
                self.handle_properties_event(ev.clone(), state);
                true
            }
            FilesFileOpAction::FolderCompareEvent(ev) => {
                self.handle_folder_compare_event(ev.clone(), state, self_weak);
                true
            }
            FilesFileOpAction::StartFolderCompare { left_dir, right_dir } => {
                self.start_folder_compare(PathBuf::from(left_dir), PathBuf::from(right_dir), state);
                true
            }
            FilesFileOpAction::OpToastEvent(ev) => {
                self.handle_op_toast_event(ev.clone(), state, self_weak);
                true
            }
            FilesFileOpAction::UacContinuationEvent(ev) => {
                self.handle_uac_continuation_event(ev.clone(), state);
                true
            }
            FilesFileOpAction::AclTakeoverEvent(ev) => {
                self.handle_acl_takeover_event(ev.clone(), state);
                true
            }
            FilesFileOpAction::InvokeCustomCommand {
                command_id,
                target_path,
            } => {
                if let Some(eng) = self.engine.as_ref()
                    && let Err(err) = eng.execute_custom_command(command_id, Path::new(target_path))
                {
                    self.push_action_error_toast("custom_command", &err.to_string(), state);
                }
                true
            }
            FilesFileOpAction::TogglePinShellMenuItem(label) => {
                if let Some(eng) = self.engine.as_ref() {
                    match eng.toggle_pin_shell_menu_item(label.clone()) {
                        Ok(_) => {
                            self.ops_v3.context_menu_pins = eng.context_menu_pins();
                            state.pinned_shell_labels =
                                self.ops_v3.context_menu_pins.pinned_shell_items.clone();
                        }
                        Err(err) => {
                            self.push_action_error_toast("pin_shell_menu", &err.to_string(), state);
                        }
                    }
                }
                true
            }
            FilesFileOpAction::SyncShelfToIsland(paths) => {
                self.sync_paths_to_island_shelf(paths, state);
                true
            }
            _ => false,
        }
    }

    /// Handles Module 3 (`OP`) asynchronous events from [`FilesEngine`].
    pub(super) fn handle_op_v3_event(&mut self, event: FilesEvent, state: &mut NanoFilesState) {
        match event {
            FilesEvent::ActionError { action, error } => {
                self.push_action_error_toast(&action, &error, state);
                if action == "file_hash"
                    && let Some(modal) = state.properties_modal.as_mut()
                {
                    modal.hash.computing = false;
                    modal.hash.error = Some(error);
                }
            }
            FilesEvent::FilePropertiesReady {
                request_id,
                summary,
            } => {
                if request_id == self.ops_v3.properties_request_id {
                    self.apply_properties_summary(&summary, state);
                }
            }
            FilesEvent::FileHashProgress(prog) => self.apply_hash_progress(&prog, state),
            FilesEvent::FileHashReady(res) => self.apply_hash_ready(&res, state),
            FilesEvent::FolderCompareReady { request_id, result } => {
                if request_id == self.ops_v3.folder_compare_request_id {
                    self.apply_folder_compare_result(&result, state);
                }
            }
            FilesEvent::ElevatedOpNeeded {
                task_id,
                kind,
                paths,
                dest_dir,
                reason,
            } => {
                let count = paths.len();
                self.ops_v3.pending_uac = Some(PendingUacContinuation {
                    task_id,
                    kind,
                    paths,
                    dest_dir,
                });
                state.uac_continuation = Some(UacContinuationView {
                    visible: true,
                    pending_items: count,
                    summary: Some(reason),
                    elevating: false,
                });
            }
            FilesEvent::AclTakeoverFinished {
                dir,
                succeeded,
                error,
            } => {
                if succeeded {
                    state.acl_takeover_banner = None;
                    let s = files_strings(self.locale);
                    self.push_op_toast(
                        OpToastKind::Info,
                        s.acl_takeover_btn.to_owned(),
                        Some(dir.to_string_lossy().into_owned()),
                        Vec::new(),
                        state,
                    );
                    self.reload_active_pane(self.active_pane);
                } else {
                    if let Some(banner) = state.acl_takeover_banner.as_mut() {
                        banner.taking_over = false;
                        banner.error = error.clone();
                    }
                    if let Some(err) = error {
                        self.push_action_error_toast("acl_takeover", &err, state);
                    }
                }
            }
            FilesEvent::CustomCommandsUpdated { commands, pins } => {
                self.ops_v3.custom_commands = commands.clone();
                self.ops_v3.context_menu_pins = pins.clone();
                state.custom_commands = commands;
                state.pinned_shell_labels = pins.pinned_shell_items;
            }
            _ => {}
        }
    }

    /// Processes `FilesEvent::TransferUpdated`, updating UI transfers, taskbar progress, locking
    /// process toasts, UAC banner completion, and returning affected directory changes.
    pub(super) fn handle_transfer_updated_v3(
        &mut self,
        progress: TransferProgress,
        state: &mut NanoFilesState,
    ) -> TransferEventOutcome {
        if progress.dest_dir.is_some() {
            self.ops_v3.transfer_retry_meta.insert(
                progress.task_id,
                TransferRetryMeta {
                    kind: progress.kind,
                    dest_dir: progress.dest_dir.clone(),
                },
            );
        }

        self.emit_locking_process_toasts(&progress, state);

        let status = map_transfer_progress(&progress, self.locale);
        if let Some(existing) = state
            .transfers
            .iter_mut()
            .find(|t| t.task_id == status.task_id)
        {
            *existing = status.clone();
        } else {
            state.transfers.push(status.clone());
        }

        if status.finished
            && self
                .ops_v3
                .pending_uac
                .as_ref()
                .is_some_and(|u| u.task_id == progress.task_id)
            && progress.error.is_none()
        {
            self.ops_v3.pending_uac = None;
            state.uac_continuation = None;
        }

        self.sync_taskbar_progress_from_transfers(state);

        let mut changed_dirs = Vec::new();
        let mut completed_dest = None;
        if status.finished {
            for dir in &progress.source_dirs {
                changed_dirs.push(dir.clone());
            }
            if let Some(dest) = &progress.dest_dir {
                changed_dirs.push(dest.clone());
            }
            if matches!(progress.kind, TransferKind::Copy | TransferKind::Move)
                && let Some(dest) = progress.dest_dir.clone()
            {
                if progress.kind == TransferKind::Move
                    && progress.source_dirs.len() == 1
                    && let Some(eng) = self.engine.as_ref()
                {
                    let src_dir = &progress.source_dirs[0];
                    let moved: Vec<(PathBuf, PathBuf)> = progress
                        .created_paths
                        .iter()
                        .filter_map(|dst| dst.file_name().map(|n| (src_dir.join(n), dst.clone())))
                        .collect();
                    if !moved.is_empty() {
                        eng.notify_paths_moved_for_tags(&moved);
                    }
                }
                completed_dest = Some((dest, progress.created_paths));
            }
        }
        TransferEventOutcome {
            finished: status.finished,
            changed_dirs,
            completed_dest,
        }
    }

    /// Aggregates active transfers and pushes `ITaskbarList3` progress to Windows Taskbar (`OP-P0-03`).
    pub(super) fn sync_taskbar_progress_from_transfers(&self, state: &NanoFilesState) {
        let Some(eng) = self.engine.as_ref() else {
            return;
        };
        let active: Vec<&crate::ui::FilesTransferStatus> =
            state.transfers.iter().filter(|t| !t.finished).collect();
        let tb_state = if active.is_empty() {
            TaskbarProgressState::None
        } else {
            let total = (active.len() as u64).saturating_mul(1_000);
            let completed: u64 = active
                .iter()
                .map(|t| (t.progress.clamp(0.0, 1.0) * 1_000.0).round() as u64)
                .sum();
            let has_error = active
                .iter()
                .any(|t| t.error.is_some() || !t.failed_items.is_empty());
            let all_paused = active.iter().all(|t| t.paused);
            if has_error {
                TaskbarProgressState::Error { completed, total }
            } else if all_paused {
                TaskbarProgressState::Paused { completed, total }
            } else {
                TaskbarProgressState::Normal { completed, total }
            }
        };
        eng.set_taskbar_progress(self.hwnd, tb_state);
    }

    /// Opens the Access-Denied ACL takeover banner when `error` indicates OS access denied on a
    /// safe non-system local directory (`OP-P2-04`).
    pub(super) fn maybe_show_acl_takeover_banner(
        &mut self,
        location: &BrowseLocation,
        error: &str,
        state: &mut NanoFilesState,
    ) {
        let BrowseLocation::Local(dir) = location else {
            state.acl_takeover_banner = None;
            return;
        };
        if is_access_denied_message(error) && validate_acl_takeover_target(dir).is_ok() {
            state.acl_takeover_banner = Some(AclTakeoverBannerView {
                visible: true,
                target_path: dir.to_string_lossy().into_owned(),
                taking_over: false,
                error: None,
            });
        } else {
            state.acl_takeover_banner = None;
        }
    }

    /// Queries third-party Shell extensions through the isolated host (`OP-P1-06`), partitioning
    /// pinned top-level verbs from remaining submenu items (`OP-P2-03`).
    pub(super) fn query_shell_menu_partitioned_isolated(
        &self,
        target: &Path,
    ) -> (Vec<FilesShellMenuEntry>, Vec<FilesShellMenuEntry>) {
        let raw = self
            .engine
            .as_ref()
            .and_then(|eng| eng.query_system_context_menu_isolated(target).ok())
            .unwrap_or_default();
        partition_shell_menu_entries(&raw, &self.ops_v3.context_menu_pins)
    }

    /// Invokes a third-party Shell context menu command strictly through the isolated child host
    /// (`OP-P1-06`). Never falls back to in-process `StaShellWorker` execution.
    pub(super) fn invoke_shell_menu_cmd_v3(
        &self,
        cmd_id: u32,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let Some(target) = self.context_menu_target.clone() else {
            return;
        };
        if !self.is_path_os_shell_safe(&target) {
            return;
        }
        if let Some(eng) = self.engine.as_ref()
            && self.is_headless
        {
            let _ = eng.invoke_system_context_menu_isolated(&target, cmd_id);
            return;
        }
        let Some(isolated) = self.ops_v3.isolated_shell_host.clone() else {
            return;
        };
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let _ = std::thread::Builder::new()
            .name("nanofiles-shell-cmd".into())
            .spawn(move || {
                if invoke_shell_menu_isolated_strict(Some(isolated.as_ref()), &target, cmd_id) {
                    super::file_ops::notify_dirs_after_shell_cmd(target, handle, weak);
                }
            });
    }

    pub(crate) fn push_action_error_toast(
        &mut self,
        action: &str,
        error: &str,
        state: &mut NanoFilesState,
    ) {
        let s = files_strings(self.locale);
        let title = format!("{} ({action})", s.transfer_failed);
        self.push_op_toast(
            OpToastKind::Error,
            title,
            Some(error.to_owned()),
            Vec::new(),
            state,
        );
    }

    pub(super) fn push_op_toast(
        &mut self,
        kind: OpToastKind,
        title: String,
        detail: Option<String>,
        locking_processes: Vec<LockingProcessInfo>,
        state: &mut NanoFilesState,
    ) -> u64 {
        self.push_op_toast_inner(kind, title, detail, locking_processes, None, state)
    }

    fn push_op_toast_inner(
        &mut self,
        kind: OpToastKind,
        title: String,
        detail: Option<String>,
        locking_processes: Vec<LockingProcessInfo>,
        retry_target: Option<ToastRetryTarget>,
        state: &mut NanoFilesState,
    ) -> u64 {
        let id = self.ops_v3.next_toast_id();
        let can_retry = retry_target.is_some();
        if let Some(target) = retry_target {
            self.ops_v3.toast_retry_targets.insert(id, target);
        }
        state.op_toasts.push(OpToastItem {
            id,
            kind,
            title,
            detail,
            locking_processes,
            can_retry,
        });
        if state.op_toasts.len() > MAX_OP_TOAST_HISTORY {
            let drain_count = state.op_toasts.len() - MAX_OP_TOAST_HISTORY;
            for removed in state.op_toasts.drain(0..drain_count) {
                self.ops_v3.toast_retry_targets.remove(&removed.id);
            }
        }
        id
    }

    fn emit_locking_process_toasts(
        &mut self,
        progress: &TransferProgress,
        state: &mut NanoFilesState,
    ) {
        for failure in &progress.failed_items {
            if failure.locking_processes.is_empty() {
                continue;
            }
            let dedup_key = (progress.task_id, normalize_win_path_key(&failure.path));
            if !self.ops_v3.emitted_lock_toasts.insert(dedup_key) {
                continue;
            }
            let name = failure
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| failure.path.to_string_lossy().into_owned());
            let procs: Vec<LockingProcessInfo> = failure
                .locking_processes
                .iter()
                .map(|p| LockingProcessInfo {
                    name: p.name.clone(),
                    pid: p.pid,
                })
                .collect();
            let s = files_strings(self.locale);
            let title = format!("{} · {name}", s.inuse_locked_by);
            let retry = ToastRetryTarget {
                kind: progress.kind,
                path: failure.path.clone(),
                dest_dir: progress.dest_dir.clone(),
            };
            self.push_op_toast_inner(
                OpToastKind::LockingProcess,
                title,
                Some(failure.reason.clone()),
                procs,
                Some(retry),
                state,
            );
        }
    }

    fn handle_op_toast_event(
        &mut self,
        event: OpToastEvent,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match event {
            OpToastEvent::Dismiss(id) => {
                state.op_toasts.retain(|t| t.id != id);
                self.ops_v3.toast_retry_targets.remove(&id);
            }
            OpToastEvent::Retry(id) => {
                state.op_toasts.retain(|t| t.id != id);
                if let Some(target) = self.ops_v3.toast_retry_targets.remove(&id) {
                    self.retry_transfer_target(
                        target.kind,
                        target.path,
                        target.dest_dir,
                        state,
                        self_weak,
                    );
                }
            }
        }
    }

    fn retry_failed_transfer_item(
        &mut self,
        task_id: u64,
        raw_path: &str,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if let Some(t) = state.transfers.iter_mut().find(|t| t.task_id == task_id) {
            t.failed_items
                .retain(|item| !item.path.eq_ignore_ascii_case(raw_path));
        }
        if let Some(meta) = self.ops_v3.transfer_retry_meta.get(&task_id).cloned() {
            self.retry_transfer_target(
                meta.kind,
                PathBuf::from(raw_path),
                meta.dest_dir,
                state,
                self_weak,
            );
        }
    }

    fn retry_transfer_target(
        &mut self,
        kind: TransferKind,
        path: PathBuf,
        dest_dir: Option<PathBuf>,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match kind {
            TransferKind::Copy => {
                if let Some(dest) = dest_dir {
                    self.start_transfer(
                        vec![path],
                        dest,
                        false,
                        ConflictPolicy::Overwrite,
                        Some(state),
                        self_weak,
                    );
                }
            }
            TransferKind::Move => {
                if let Some(dest) = dest_dir {
                    self.start_transfer(
                        vec![path],
                        dest,
                        true,
                        ConflictPolicy::Overwrite,
                        Some(state),
                        self_weak,
                    );
                }
            }
            TransferKind::DeleteToTrash => {
                if let Some(eng) = self.engine.as_ref() {
                    eng.delete_to_trash_async(vec![path]);
                }
            }
            TransferKind::PermanentDelete => {
                if let Some(eng) = self.engine.as_ref() {
                    eng.permanent_delete_async(vec![path]);
                }
            }
            TransferKind::ExtractArchive | TransferKind::CreateZip => {}
        }
    }

    fn handle_uac_continuation_event(
        &mut self,
        event: UacContinuationEvent,
        state: &mut NanoFilesState,
    ) {
        match event {
            UacContinuationEvent::ContinueAsAdmin => {
                if let Some(pending) = self.ops_v3.pending_uac.clone() {
                    if let Some(view) = state.uac_continuation.as_mut() {
                        view.elevating = true;
                    }
                    if let Some(eng) = self.engine.as_ref() {
                        eng.request_elevated_op_async(
                            pending.task_id,
                            pending.kind,
                            pending.paths,
                            pending.dest_dir,
                            true,
                        );
                    }
                }
            }
            UacContinuationEvent::Dismiss => {
                self.ops_v3.pending_uac = None;
                state.uac_continuation = None;
            }
        }
    }

    fn handle_acl_takeover_event(
        &mut self,
        event: AclTakeoverEvent,
        state: &mut NanoFilesState,
    ) {
        match event {
            AclTakeoverEvent::GrantAccess => {
                let target = state
                    .acl_takeover_banner
                    .as_ref()
                    .map(|b| PathBuf::from(&b.target_path));
                if let Some(dir) = target {
                    if let Some(banner) = state.acl_takeover_banner.as_mut() {
                        banner.taking_over = true;
                        banner.error = None;
                    }
                    if let Some(eng) = self.engine.as_ref() {
                        eng.request_acl_takeover_async(dir);
                    }
                }
            }
            AclTakeoverEvent::RetryOpen => {
                state.acl_takeover_banner = None;
                self.reload_active_pane(self.active_pane);
            }
        }
    }

    fn sync_paths_to_island_shelf(&mut self, paths: &[String], state: &mut NanoFilesState) {
        if paths.is_empty() {
            return;
        }
        let pbufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        if let Some(eng) = self.engine.as_mut() {
            eng.shelf_mut().add_many(pbufs);
            state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
            self.push_shelf_to_shared_hub();
        } else {
            let items: Vec<SharedShelfItem> = pbufs
                .iter()
                .map(|p| SharedShelfItem {
                    path: p.to_string_lossy().into_owned(),
                    name: p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    is_dir: p.is_dir(),
                    size_bytes: fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len()),
                })
                .collect();
            global_shared_shelf_hub().push_items(SharedShelfOrigin::NanoFiles, items);
        }
    }
}

/// Queries third-party Shell menu items strictly via the isolated child host (`OP-P1-06`).
/// Degrades cleanly to `Vec::new()` on crash, timeout, or circuit-open without ever falling back
/// to in-process `StaShellWorker`.
pub(super) fn query_shell_menu_isolated_strict(
    isolated: Option<&IsolatedShellHostClient>,
    target: &Path,
) -> Vec<shell_files::ShellMenuItem> {
    isolated
        .and_then(|client| client.query_context_menu(target).ok())
        .unwrap_or_default()
}

/// Invokes a third-party Shell menu command strictly via the isolated child host (`OP-P1-06`).
/// Returns `false` on failure without ever falling back to in-process `StaShellWorker`.
pub(super) fn invoke_shell_menu_isolated_strict(
    isolated: Option<&IsolatedShellHostClient>,
    target: &Path,
    cmd_id: u32,
) -> bool {
    isolated.is_some_and(|client| client.invoke_context_menu(target, cmd_id).is_ok())
}

/// Partitions raw Windows Shell menu items into `(pinned_top_level, remaining_submenu)` entries.
pub(super) fn partition_shell_menu_entries(
    raw_items: &[shell_files::ShellMenuItem],
    pins: &ContextMenuPinConfig,
) -> (Vec<FilesShellMenuEntry>, Vec<FilesShellMenuEntry>) {
    let (pinned, remaining) = apply_shell_menu_pins_and_order(raw_items, pins);
    (
        map_shell_menu_entries(&pinned),
        map_shell_menu_entries(&remaining),
    )
}

fn is_access_denied_message(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("access is denied")
        || lower.contains("permission denied")
        || lower.contains("permissiondenied")
        || lower.contains("os error 5")
        || lower.contains("error_access_denied")
        || error.contains("拒绝访问")
}
