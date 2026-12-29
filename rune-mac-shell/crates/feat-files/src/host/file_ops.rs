//! Drop Shelf, clipboard/paste/conflict resolution, delete/rename/new-folder, Quick Look,
//! context menu shell extensions, dialog actions, and window control handlers for
//! [`FilesWindowController`].

use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};

use shell_files::BatchRenameRule;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, IsWindow};

use crate::ui::{
    FilesDialogAction, FilesDialogState, FilesFileOpAction, FilesShelfAction, FilesWindowAction,
    NanoFilesState,
};

use super::controller::FilesWindowController;
use super::mapping::map_shelf_item;
use super::routing::{default_initial_directory, map_terminal_kind, unique_archive_name};
use super::transfer_sync::PendingSelect;

impl FilesWindowController {
    pub(super) fn handle_shelf_action(
        &mut self,
        action: FilesShelfAction,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match action {
            FilesShelfAction::ReadClipboard if self.prefs.show_drop_shelf => {
                let paths = shell_win32::read_clipboard_file_paths();
                if !paths.is_empty()
                    && let Some(eng) = self.engine.as_mut()
                {
                    eng.shelf_mut().add_many(paths);
                    state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
                    self.push_shelf_to_shared_hub();
                }
            }
            FilesShelfAction::AddSelected(pane) if self.prefs.show_drop_shelf => {
                let paths = self.selected_paths_in(pane);
                if let Some(eng) = self.engine.as_mut() {
                    eng.shelf_mut().add_many(paths);
                    state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
                    self.push_shelf_to_shared_hub();
                }
            }
            FilesShelfAction::DropPaths(paths) if self.prefs.show_drop_shelf => {
                if let Some(eng) = self.engine.as_mut() {
                    eng.shelf_mut().add_many(paths.iter().map(PathBuf::from));
                    state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
                    self.push_shelf_to_shared_hub();
                }
            }
            FilesShelfAction::Remove(raw) => {
                if let Some(eng) = self.engine.as_mut() {
                    eng.shelf_mut().remove(Path::new(&raw));
                    state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
                    self.push_shelf_to_shared_hub();
                }
            }
            FilesShelfAction::Clear => {
                if let Some(eng) = self.engine.as_mut() {
                    eng.shelf_mut().clear();
                    state.shelf_items.clear();
                    self.push_shelf_to_shared_hub();
                }
            }
            FilesShelfAction::CopyToActive => {
                self.execute_shelf_transfer(false, false, state, self_weak);
            }
            FilesShelfAction::MoveToActive => {
                self.execute_shelf_transfer(true, false, state, self_weak);
            }
            FilesShelfAction::ZipToActive => {
                let shelf_paths: Vec<PathBuf> = self
                    .engine
                    .as_ref()
                    .map(|eng| eng.shelf().items().iter().map(|i| i.path.clone()).collect())
                    .unwrap_or_default();
                if !shelf_paths.is_empty() && self.bridge.archive_enabled() {
                    self.bridge.open_archive_compress_wizard(shelf_paths);
                } else {
                    self.execute_shelf_transfer(false, true, state, self_weak);
                }
            }
            FilesShelfAction::ReadClipboard
            | FilesShelfAction::AddSelected(_)
            | FilesShelfAction::DropPaths(_) => {}
        }
    }

    pub(super) fn handle_dialog_action(
        &mut self,
        action: FilesDialogAction,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match action {
            FilesDialogAction::Confirm => self.confirm_pending_delete(false, state),
            FilesDialogAction::ConfirmDelete { dont_ask_again } => {
                self.confirm_pending_delete(dont_ask_again, state);
            }
            FilesDialogAction::Cancel => {
                self.pending_delete = None;
                self.pending_conflict = None;
                state.dialog = FilesDialogState::None;
            }
            FilesDialogAction::ResolveConflict {
                choice,
                apply_to_all,
            } => {
                self.resolve_conflict_v3(choice, apply_to_all, state, self_weak);
            }
        }
    }

    pub(super) fn handle_window_action(
        &mut self,
        action: FilesWindowAction,
        state: &mut NanoFilesState,
    ) {
        match action {
            FilesWindowAction::NewWindow => {
                let bridge = std::sync::Arc::clone(&self.bridge);
                self.bridge.dispatch_on_ui_thread(Box::new(move || {
                    super::instances::spawn_on_ui(&bridge, None);
                }));
            }
            FilesWindowAction::OpenSettings => {
                self.bridge.open_files_settings();
            }
            FilesWindowAction::Close => {
                state.dismiss_popups();
                state.quick_look.visible = false;
                self.on_window_closed();
            }
            FilesWindowAction::Minimize | FilesWindowAction::Zoom => {}
        }
    }

    pub(super) fn commit_inline_rename(
        &mut self,
        pane: usize,
        raw_path: &str,
        new_name: &str,
        state: &mut NanoFilesState,
    ) {
        state.inline_rename_path = None;
        let trimmed = new_name.trim();
        let orig = Path::new(raw_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !trimmed.is_empty() && trimmed != orig {
            if self.try_rename_in_active_archive(pane, raw_path, trimmed) {
                return;
            }
            if let Some(eng) = self.engine.as_mut() {
                match eng.rename_item(Path::new(raw_path), trimmed) {
                    Ok(target) => {
                        eng.notify_paths_moved_for_tags(&[(
                            PathBuf::from(raw_path),
                            target.clone(),
                        )]);
                        if eng.shelf_mut().remove(Path::new(raw_path)) {
                            eng.shelf_mut().add_path(target);
                            state.shelf_items =
                                eng.shelf().items().iter().map(map_shelf_item).collect();
                            self.push_shelf_to_shared_hub();
                        }
                        self.reload_active_pane(pane);
                    }
                    Err(err) => {
                        self.push_action_error_toast("rename", &err.to_string(), state);
                    }
                }
            }
        }
    }

    pub(super) fn handle_file_op_action(
        &mut self,
        action: FilesFileOpAction,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if self.handle_fs_v2_file_op_action(&action, state)
            || self.handle_op_v3_file_op_action(&action, state, self_weak)
        {
            return;
        }
        match action {
            FilesFileOpAction::ContextCommand {
                pane,
                paths,
                command,
            } => {
                self.run_context_command(pane, &paths, command, state, self_weak);
            }
            FilesFileOpAction::CopySelected(pane) => {
                self.copy_paths(self.selected_paths_in(pane), false, state);
            }
            FilesFileOpAction::CutSelected(pane) => {
                self.copy_paths(self.selected_paths_in(pane), true, state);
            }
            FilesFileOpAction::ClearCut => {
                if self.clipboard_cut {
                    self.clipboard_cut = false;
                    self.clipboard_paths.clear();
                }
                state.cut_paths.clear();
            }
            FilesFileOpAction::Paste(pane) => self.paste_into_pane(pane, state, self_weak),
            FilesFileOpAction::DeleteSelected { pane, permanent } => {
                self.request_delete(self.selected_paths_in(pane), permanent, state);
            }
            FilesFileOpAction::Undo => {
                let res = self.engine.as_ref().map(|eng| eng.undo());
                match res {
                    Some(Ok(Some(_))) => self.reload_active_pane(self.active_pane),
                    Some(Ok(None)) | None => {}
                    Some(Err(err)) => {
                        self.push_action_error_toast("undo", &err.to_string(), state);
                    }
                }
            }
            FilesFileOpAction::Redo => {
                let res = self.engine.as_ref().map(|eng| eng.redo());
                match res {
                    Some(Ok(Some(_))) => self.reload_active_pane(self.active_pane),
                    Some(Ok(None)) | None => {}
                    Some(Err(err)) => {
                        self.push_action_error_toast("redo", &err.to_string(), state);
                    }
                }
            }
            FilesFileOpAction::OpenBatchRename(pane) => {
                let paths: Vec<String> = self
                    .selected_paths_in(pane)
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                Self::open_batch_rename(paths, state);
            }
            FilesFileOpAction::SubmitBatchRename {
                paths,
                prefix,
                suffix,
                find,
                replace,
                sequence_template,
                start_index,
                zero_pad_width,
                case_sensitive,
                use_regex,
                preserve_extension,
            } => {
                let rule = BatchRenameRule {
                    prefix,
                    suffix,
                    find,
                    replace,
                    case_sensitive,
                    sequence_template: (!sequence_template.is_empty()).then_some(sequence_template),
                    start_index: start_index as usize,
                    zero_pad_width: usize::from(zero_pad_width),
                    use_regex,
                    preserve_extension,
                };
                self.submit_batch_rename_v3(&paths, rule, state);
            }
            FilesFileOpAction::OpenNewFolder(_pane) => {
                state.dialog = FilesDialogState::NewFolder {
                    name: String::new(),
                };
                state.sync_dialog_edits();
            }
            FilesFileOpAction::SubmitNewFolder(pane, name) => {
                if let Some(dir) = self.active_local_dir(pane) {
                    let res = self
                        .engine
                        .as_ref()
                        .map(|eng| eng.create_directory(&dir, name.trim()));
                    match res {
                        Some(Ok(created)) => {
                            self.pending_select = Some(PendingSelect::single(created));
                            self.reload_active_pane(pane);
                        }
                        Some(Err(err)) => {
                            self.push_action_error_toast("new_folder", &err.to_string(), state);
                        }
                        None => {}
                    }
                }
            }
            FilesFileOpAction::CreateNewFile {
                pane,
                label,
                extension,
            } => self.create_new_file_in_pane(pane, &label, &extension, state),
            FilesFileOpAction::MoveSelectedToDir(pane) => {
                self.move_selected_to_dir(pane, self_weak);
            }
            FilesFileOpAction::DropFilesIntoPath {
                target_path,
                paths,
                is_move,
            } => self.handle_drop_files_into_path(&target_path, &paths, is_move, state, self_weak),
            FilesFileOpAction::OutboundDragEnded { paths, moved, .. } => {
                self.handle_outbound_drag_ended(&paths, moved, state);
            }
            FilesFileOpAction::OpenContextMenu(ctx) => {
                self.open_context_menu(ctx, state, self_weak);
            }
            FilesFileOpAction::CloseContextMenu => {
                state.context_menu.open = false;
                self.context_menu_target = None;
            }
            FilesFileOpAction::CancelTransfer(task_id) => {
                if let Some(eng) = self.engine.as_ref() {
                    eng.cancel_task(task_id);
                }
            }
            FilesFileOpAction::DismissTransfer(task_id) => {
                state.transfers.retain(|t| t.task_id != task_id);
            }
            other => self.handle_shell_op_action(other, self_weak),
        }
    }

    fn handle_shell_op_action(
        &mut self,
        action: FilesFileOpAction,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match action {
            FilesFileOpAction::OpenTerminal(pane) => {
                let dir = self
                    .active_local_dir(pane)
                    .unwrap_or_else(default_initial_directory);
                let kind = map_terminal_kind(self.prefs.default_terminal);
                if let Some(sta) = self.sta_shell.clone() {
                    let _ = std::thread::Builder::new()
                        .name("nanofiles-terminal".into())
                        .spawn(move || {
                            let _ = sta.open_in_terminal(dir, kind);
                        });
                }
            }
            FilesFileOpAction::OpenWith(path) => {
                let target = PathBuf::from(path);
                if !self.is_path_os_shell_safe(&target) {
                    return;
                }
                if let Some(sta) = self.sta_shell.clone() {
                    let _ = std::thread::Builder::new()
                        .name("nanofiles-open-with".into())
                        .spawn(move || {
                            let _ = sta.open_with_dialog(target);
                        });
                }
            }
            FilesFileOpAction::OpenWithApp { path, app_id } => {
                let target = PathBuf::from(path);
                if !self.is_path_os_shell_safe(&target) {
                    return;
                }
                if let Some(sta) = self.sta_shell.clone() {
                    let _ = std::thread::Builder::new()
                        .name("nanofiles-open-with-app".into())
                        .spawn(move || {
                            let _ = sta.open_with_app(target, app_id);
                        });
                }
            }
            FilesFileOpAction::InvokeContextAction(cmd) => {
                if cmd == "compress_zip" {
                    let pane = self.active_pane;
                    let sources = self.selected_paths_in(pane);
                    if !sources.is_empty()
                        && let (Some(dest_dir), Some(eng)) =
                            (self.active_local_dir(pane), self.engine.as_ref())
                    {
                        let out_zip = unique_archive_name(&dest_dir);
                        eng.create_zip_async(sources, out_zip);
                    }
                }
            }
            FilesFileOpAction::InvokeShellMenuCmd(cmd_id) => {
                self.invoke_shell_menu_cmd_v3(cmd_id, self_weak);
            }
            FilesFileOpAction::ShowNativeContextMenu { path, x_dip, y_dip } => {
                self.show_native_context_menu(path, x_dip, y_dip, self_weak);
            }
            _ => {}
        }
    }

    fn show_native_context_menu(
        &self,
        raw_path: String,
        x_dip: f32,
        y_dip: f32,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if self.is_headless || raw_path.trim().is_empty() {
            return;
        }
        let Some(sta) = self.sta_shell.clone() else {
            return;
        };
        let target = PathBuf::from(raw_path);
        if !self.is_path_os_shell_safe(&target) {
            return;
        }
        let (screen_x_px, screen_y_px) =
            resolve_context_menu_screen_point(self.hwnd, self.window_scale, x_dip, y_dip);
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let _ = std::thread::Builder::new()
            .name("nanofiles-native-ctx".into())
            .spawn(move || {
                match sta.show_native_context_menu(target.clone(), screen_x_px, screen_y_px) {
                    Ok(true) => notify_dirs_after_shell_cmd(target, handle, weak),
                    Ok(false) => {}
                    Err(err) => {
                        eprintln!(
                            "[feat-files] NanoFiles show_native_context_menu failed for '{}': {err}",
                            target.display()
                        );
                    }
                }
            });
    }

    fn selected_paths_in(&self, pane_idx: usize) -> Vec<PathBuf> {
        self.panes[pane_idx.min(self.panes.len() - 1)]
            .current()
            .map(|t| t.selected_paths.clone())
            .unwrap_or_default()
    }

    pub(super) fn active_local_dir(&self, pane_idx: usize) -> Option<PathBuf> {
        self.panes[pane_idx.min(self.panes.len() - 1)]
            .current()
            .and_then(|t| t.location.local_path().map(Path::to_path_buf))
    }

    fn execute_shelf_transfer(
        &mut self,
        is_move: bool,
        as_zip: bool,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let Some(dest_dir) = self.active_local_dir(self.active_pane) else {
            return;
        };
        let (plan_sources, plan_dest) = {
            let Some(eng) = self.engine.as_ref() else {
                return;
            };
            if eng.shelf().is_empty() {
                return;
            }
            if as_zip {
                let plan = eng.shelf().build_zip_plan(unique_archive_name(&dest_dir));
                eng.create_zip_async(plan.sources, plan.destination);
                return;
            }
            let plan = if is_move {
                eng.shelf().build_move_plan(dest_dir)
            } else {
                eng.shelf().build_copy_plan(dest_dir)
            };
            (plan.sources, plan.destination)
        };
        self.start_transfer_with_conflict_check(
            plan_sources,
            plan_dest,
            is_move,
            false,
            state,
            self_weak,
        );
    }

    fn sync_clipboard_before_paste(&mut self) {
        let sequence = shell_win32::clipboard_sequence_number();
        if self.clipboard_sequence != sequence {
            let (paths, cut) = shell_win32::read_clipboard_file_transfer();
            if paths.is_empty() {
                return;
            }
            self.clipboard_paths = paths;
            self.clipboard_cut = cut;
            self.clipboard_sequence = sequence;
        }
    }

    fn is_known_local_dir(&self, pane_idx: usize, path: &Path) -> bool {
        let key = super::workspace::normalize_win_path_key(path);
        if let Some(tab) = self.panes[pane_idx.min(self.panes.len() - 1)].current() {
            if let Some(entry) = tab
                .raw_entries
                .iter()
                .find(|e| super::workspace::normalize_win_path_key(&e.path) == key)
            {
                return entry.is_dir;
            }
            for children in tab.expanded_children.values() {
                if let Some(entry) = children
                    .iter()
                    .find(|e| super::workspace::normalize_win_path_key(&e.path) == key)
                {
                    return entry.is_dir;
                }
            }
        }
        path.is_dir()
    }

    fn resolve_paste_target_dir(&self, pane_idx: usize) -> Option<PathBuf> {
        let selected = self.selected_paths_in(pane_idx);
        if selected.len() == 1 {
            let candidate = &selected[0];
            if self.is_known_local_dir(pane_idx, candidate)
                && super::windows::valid_transfer(
                    &self.clipboard_paths,
                    candidate,
                    self.clipboard_cut,
                )
            {
                return Some(candidate.clone());
            }
        }
        self.active_local_dir(pane_idx)
    }

    pub(super) fn finish_cut_commit(
        &mut self,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let prev_seq = self.clipboard_sequence;
        self.clear_local_cut_state(state);
        if self.hwnd != 0 && shell_win32::clear_clipboard_if_sequence(self.hwnd, prev_seq) {
            self.clipboard_sequence = shell_win32::clipboard_sequence_number();
        }
        super::instances::broadcast_clear_cut(self_weak);
    }

    fn paste_into_pane(
        &mut self,
        pane_idx: usize,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        self.sync_clipboard_before_paste();
        if self.clipboard_paths.is_empty() {
            return;
        }
        let Some(dest_dir) = self.resolve_paste_target_dir(pane_idx) else {
            return;
        };
        self.paste_into_resolved_dir(dest_dir, state, self_weak);
    }

    pub(super) fn paste_into_dir(
        &mut self,
        _pane_idx: usize,
        dest_dir: PathBuf,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        self.sync_clipboard_before_paste();
        if self.clipboard_paths.is_empty() {
            return;
        }
        self.paste_into_resolved_dir(dest_dir, state, self_weak);
    }

    fn paste_into_resolved_dir(
        &mut self,
        dest_dir: PathBuf,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let sources = self.clipboard_paths.clone();
        let is_move = self.clipboard_cut;
        self.start_transfer_with_conflict_check(sources, dest_dir, is_move, is_move, state, self_weak);
    }

    pub(super) fn request_delete(
        &mut self,
        paths: Vec<PathBuf>,
        permanent: bool,
        state: &mut NanoFilesState,
    ) {
        if paths.is_empty() {
            return;
        }
        if self.try_delete_in_active_archive(self.active_pane, &paths) {
            return;
        }
        if permanent && self.prefs.confirm_permanent_delete {
            let path_strs = paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            self.pending_delete = Some((paths, true));
            state.dialog = FilesDialogState::ConfirmDelete {
                paths: path_strs,
                permanent: true,
                dont_ask_again: false,
            };
            return;
        }
        if let Some(eng) = self.engine.as_ref() {
            if permanent {
                eng.permanent_delete_async(paths);
            } else {
                eng.delete_to_trash_async(paths);
            }
        }
    }

    fn confirm_pending_delete(&mut self, dont_ask_again: bool, state: &mut NanoFilesState) {
        state.dialog = FilesDialogState::None;
        let Some((paths, permanent)) = self.pending_delete.take() else {
            return;
        };
        if permanent && dont_ask_again {
            self.disable_permanent_delete_confirmation();
        }
        if let Some(eng) = self.engine.as_ref() {
            if permanent {
                eng.permanent_delete_async(paths);
            } else {
                eng.delete_to_trash_async(paths);
            }
        }
    }

    fn disable_permanent_delete_confirmation(&mut self) {
        self.prefs.confirm_permanent_delete = false;
        if self.is_headless {
            return;
        }
        self.queue_pref_commit(
            Box::new(|prefs| {
                prefs.confirm_permanent_delete = false;
            }),
            true,
            true,
            "confirm_permanent_delete",
        );
    }

    fn create_new_file_in_pane(
        &mut self,
        pane_idx: usize,
        label: &str,
        extension: &str,
        state: &mut NanoFilesState,
    ) {
        let pane = pane_idx.min(self.panes.len() - 1);
        let Some(dest_dir) = self.active_local_dir(pane) else {
            return;
        };
        let res = self
            .engine
            .as_ref()
            .map(|eng| eng.create_new_file(dest_dir, label.to_owned(), extension.to_owned()));
        match res {
            Some(Ok(created)) => {
                self.pending_select = Some(PendingSelect::single(created));
                self.reload_active_pane(pane);
            }
            Some(Err(err)) => {
                self.push_action_error_toast("new_file", &err.to_string(), state);
            }
            None => {}
        }
    }

    fn move_selected_to_dir(&mut self, pane_idx: usize, self_weak: &Weak<Mutex<Self>>) {
        let pane = pane_idx.min(self.panes.len() - 1);
        let sources = self.selected_paths_in(pane);
        if sources.is_empty() {
            return;
        }
        let current_dir = self.active_local_dir(pane);
        if self.is_headless {
            return;
        }
        let owner_hwnd = self.hwnd;
        let title = shell_ui::i18n::files::files_strings(self.locale)
            .cmd_move
            .to_owned();
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let _ = std::thread::Builder::new()
            .name("nanofiles-move-picker".into())
            .spawn(move || {
                let Some(dest_dir) = shell_win32::pick_folder_dialog(owner_hwnd, &title) else {
                    return;
                };
                if current_dir.as_deref() == Some(dest_dir.as_path()) {
                    return;
                }
                handle.update(move |st, _| {
                    if let Some(arc) = weak.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        ctrl.start_transfer_with_conflict_check(
                            sources, dest_dir, true, false, st, &weak,
                        );
                    }
                });
            });
    }

    fn handle_drop_files_into_path(
        &mut self,
        target_path: &str,
        paths: &[String],
        is_move: bool,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let sources: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        if self.try_add_files_to_active_archive(self.active_pane, sources.clone()) {
            return;
        }
        let dest_dir = PathBuf::from(target_path);
        if !sources.is_empty() && super::workspace::can_drop_paths_into_dir(&sources, &dest_dir) {
            self.start_transfer_with_conflict_check(
                sources, dest_dir, is_move, false, state, self_weak,
            );
        }
    }

    fn handle_outbound_drag_ended(
        &mut self,
        paths: &[String],
        moved: bool,
        state: &mut NanoFilesState,
    ) {
        self.clear_drop_hovers();
        if !moved {
            return;
        }
        if let Some(eng) = self.engine.as_mut() {
            let mut shelf_changed = false;
            for raw in paths {
                let p = Path::new(raw);
                if !p.exists() && eng.shelf_mut().remove(p) {
                    shelf_changed = true;
                }
            }
            if shelf_changed {
                state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
                self.push_shelf_to_shared_hub();
            }
        }
        self.reload_active_pane(self.active_pane);
    }
}

pub(super) fn notify_dirs_after_shell_cmd(
    target: PathBuf,
    handle: rune::AppHandle<NanoFilesState>,
    weak: Weak<Mutex<FilesWindowController>>,
) {
    let mut affected = Vec::new();
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        affected.push(parent.to_path_buf());
    }
    if target.is_dir() {
        affected.push(target);
    }
    if !affected.is_empty() {
        let broadcast = affected.clone();
        let weak_bc = Weak::clone(&weak);
        handle.update(move |st, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.on_external_dirs_changed(&affected, st, &weak);
            }
        });
        super::instances::broadcast_dirs_changed(&weak_bc, broadcast);
    }
}

fn resolve_context_menu_screen_point(
    hwnd: isize,
    scale_factor: f32,
    x_dip: f32,
    y_dip: f32,
) -> (i32, i32) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    if hwnd != 0 && x_dip.is_finite() && y_dip.is_finite() {
        let hwnd_win = HWND(hwnd as *mut _);
        let mut pt = POINT {
            x: (x_dip * scale).round() as i32,
            y: (y_dip * scale).round() as i32,
        };
        // SAFETY: Validates `hwnd_win` via `IsWindow` before translating client coords to screen.
        let ok = unsafe {
            IsWindow(Some(hwnd_win)).as_bool() && ClientToScreen(hwnd_win, &mut pt).as_bool()
        };
        if ok {
            return (pt.x, pt.y);
        }
    }
    let mut cursor = POINT::default();
    // SAFETY: `cursor` is a valid stack `POINT`.
    if unsafe { GetCursorPos(&mut cursor) }.is_ok() {
        (cursor.x, cursor.y)
    } else {
        (x_dip.round() as i32, y_dip.round() as i32)
    }
}
