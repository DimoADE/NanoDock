//! Menu targets can be outside the visible directory, especially on the Drop Shelf.
//!
//! All NanoArchive actions are dispatched through [`super::bridge::FilesHostBridge`] (defaulting to
//! Layer 2 `AppCommand` messages targeting `feat.archive`) so `feat-files` has zero direct
//! coupling to `feat-archive` or `shell-archive`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};
use std::time::UNIX_EPOCH;

use shell_files::{
    BatchRenameRule, BrowseLocation, ConflictPolicy, FileEntry, FileHashAlgorithm,
    FileHashProgress, FileHashResult, FilePropertiesSummary, FolderCompareDiffKind,
    FolderCompareResult,
};
use shell_ui::i18n::files::files_strings;

use crate::ui::{
    BatchRenamePreviewRow, FilesContextCommand, FilesDialogState, FolderCompareCounts,
    FolderCompareEvent, FolderCompareRow, FolderCompareView, FolderDiffKind, NanoFilesState,
    PropertiesAttributes, PropertiesHashAlgorithm, PropertiesHashView, PropertiesModalEvent,
    PropertiesModalView, PropertiesTargetKind,
};

use super::controller::FilesWindowController;
use super::mapping::{format_file_size, format_unix_timestamp, map_file_entry, map_shelf_item};
use super::routing::map_terminal_kind;
use super::workspace::{PendingConflict, normalize_win_path_key};

impl FilesWindowController {
    pub(super) fn run_context_command(
        &mut self,
        pane: usize,
        paths: &[String],
        command: FilesContextCommand,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let Some(first) = paths.first() else { return };
        let path = Path::new(first);
        let sources = || paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        match command {
            FilesContextCommand::QuickLook => {
                if !self.prefs.quick_look_enabled {
                    return;
                }
                let entry = state
                    .pane(pane)
                    .current_tab()
                    .and_then(|tab| tab.entries.iter().find(|e| e.path == *first))
                    .cloned()
                    .or_else(|| {
                        let item = self
                            .engine
                            .as_ref()?
                            .shelf()
                            .items()
                            .iter()
                            .find(|i| i.path == path)?;
                        let entry = FileEntry::new(
                            item.path.clone(),
                            item.name.clone(),
                            item.is_dir,
                            false,
                            item.size_bytes,
                            0,
                            0,
                            false,
                            false,
                            false,
                        );
                        Some(map_file_entry(&entry, self.locale, true, None))
                    });
                if let Some(entry) = entry {
                    self.show_quick_look(entry, state);
                }
            }
            FilesContextCommand::Copy | FilesContextCommand::Cut => {
                self.copy_paths(sources(), command == FilesContextCommand::Cut, state);
            }
            FilesContextCommand::Paste => {
                self.paste_into_dir(pane, path.to_path_buf(), state, self_weak);
            }
            FilesContextCommand::CopyPath => {
                let text = paths
                    .iter()
                    .map(|p| normalize_copy_path_display(p))
                    .collect::<Vec<_>>()
                    .join("\r\n");
                if !text.is_empty() {
                    let _ = shell_win32::copy_text_to_clipboard(&text);
                }
            }
            FilesContextCommand::Delete { permanent } => {
                self.request_delete(sources(), permanent, state);
            }
            FilesContextCommand::BatchRename => Self::open_batch_rename(paths.to_vec(), state),
            FilesContextCommand::Rename => {
                if let Some(name) = path.file_name() {
                    let is_dir = state
                        .pane(pane)
                        .current_tab()
                        .and_then(|tab| tab.entries.iter().find(|e| e.path == *first))
                        .map_or_else(|| path.is_dir(), |e| e.is_dir);
                    state.new_folder_edit =
                        NanoFilesState::rename_text_edit(name.to_string_lossy().into_owned(), is_dir);
                    state.dialog = FilesDialogState::Rename {
                        pane,
                        path: first.clone(),
                    };
                }
            }
            FilesContextCommand::Compress => {
                if self.bridge.archive_enabled() {
                    self.bridge.trigger_archive_quick_compress(sources(), false);
                }
            }
            FilesContextCommand::Compress7z => {
                if self.bridge.archive_enabled() {
                    self.bridge.trigger_archive_quick_compress(sources(), true);
                }
            }
            FilesContextCommand::CompressWizard => {
                if self.bridge.archive_enabled() {
                    self.bridge.open_archive_compress_wizard(sources());
                }
            }
            FilesContextCommand::ExtractSmart => {
                if self.bridge.archive_enabled() {
                    self.bridge.open_archive_smart_extract(path.to_path_buf());
                }
            }
            FilesContextCommand::ExtractQuick => {
                if self.bridge.archive_enabled() {
                    self.bridge
                        .trigger_archive_extract_subfolder(path.to_path_buf());
                }
            }
            FilesContextCommand::OpenInNanoArchive => {
                if self.bridge.archive_enabled() {
                    self.bridge.open_archive_window(path.to_path_buf());
                }
            }
            FilesContextCommand::TestArchive => {
                if self.bridge.archive_enabled() {
                    self.bridge.trigger_archive_test(path.to_path_buf());
                }
            }
            FilesContextCommand::OpenLinkTarget => {
                self.open_symlink_target(pane, first, state);
            }
            FilesContextCommand::RevealInFolder => {
                self.reveal_path_in_folder(pane, first, state);
            }
            FilesContextCommand::Terminal => {
                if !self.is_path_os_shell_safe(path) {
                    return;
                }
                if let Some(sta) = self.sta_shell.clone() {
                    let target = path.to_path_buf();
                    let kind = map_terminal_kind(self.prefs.default_terminal);
                    let _ = std::thread::Builder::new()
                        .name("nanofiles-terminal".into())
                        .spawn(move || {
                            let dir = if target.is_dir() {
                                Some(target.as_path())
                            } else {
                                target.parent()
                            };
                            if let Some(dir) = dir {
                                let _ = sta.open_in_terminal(dir.to_path_buf(), kind);
                            }
                        });
                }
            }
        }
    }

    pub(super) fn copy_paths(
        &mut self,
        paths: Vec<PathBuf>,
        cut: bool,
        state: &mut NanoFilesState,
    ) {
        if paths.is_empty() {
            return;
        }
        if self.hwnd != 0 {
            let _ = shell_win32::write_clipboard_file_paths(self.hwnd, &paths, cut);
        }
        self.clipboard_sequence = shell_win32::clipboard_sequence_number();
        self.clipboard_paths = paths;
        self.clipboard_cut = cut;
        self.sync_cut_paths_to_ui(state);
    }

    pub(super) fn sync_cut_paths_to_ui(&self, state: &mut NanoFilesState) {
        state.cut_paths = if self.clipboard_cut {
            self.clipboard_paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        } else {
            Vec::new()
        };
    }

    pub(super) fn refresh_cut_state_from_clipboard(&mut self, state: &mut NanoFilesState) {
        let sequence = shell_win32::clipboard_sequence_number();
        if self.clipboard_sequence == sequence {
            return;
        }
        let (paths, cut) = shell_win32::read_clipboard_file_transfer();
        self.clipboard_sequence = sequence;
        self.clipboard_paths = paths;
        self.clipboard_cut = cut;
        self.sync_cut_paths_to_ui(state);
    }

    pub(super) fn open_batch_rename(paths: Vec<String>, state: &mut NanoFilesState) {
        if !paths.is_empty() {
            let default_rule = shell_files::BatchRenameRule {
                start_index: 1,
                ..shell_files::BatchRenameRule::default()
            };
            let preview_rows = build_batch_rename_preview_rows(&paths, &default_rule);
            state.dialog = FilesDialogState::BatchRename {
                paths,
                prefix: String::new(),
                suffix: String::new(),
                find: String::new(),
                replace: String::new(),
                sequence_template: String::new(),
                start_index: 1,
                zero_pad_width: 0,
                case_sensitive: false,
                use_regex: false,
                preserve_extension: true,
                regex_error: None,
                preview_rows,
            };
            state.sync_dialog_edits();
        }
    }
}

fn normalize_copy_path_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        return rest.to_owned();
    }
    trimmed.to_owned()
}

impl FilesWindowController {
    /// Starts a copy/move transfer after scanning `dest_dir` for collisions (`OP-P0-02`).
    pub(super) fn start_transfer_with_conflict_check(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        is_move: bool,
        from_cut: bool,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if sources.is_empty() || !super::windows::valid_transfer(&sources, &dest_dir, is_move) {
            return;
        }
        let mut resolved_keep_both = Vec::new();
        let mut first_conflict: Option<PathBuf> = None;
        let mut remaining_sources = Vec::new();
        for src in sources {
            if first_conflict.is_some() {
                remaining_sources.push(src);
                continue;
            }
            let collides = src
                .file_name()
                .is_some_and(|name| dest_dir.join(name).exists());
            if collides {
                first_conflict = Some(src);
            } else {
                resolved_keep_both.push(src);
            }
        }
        if let Some(conflict_src) = first_conflict {
            let pending = PendingConflict {
                dest_dir,
                is_move,
                from_cut,
                resolved_overwrite: Vec::new(),
                resolved_keep_both,
                remaining_sources,
                current_source: Some(conflict_src),
            };
            let dialog = build_conflict_dialog_state(&pending);
            self.pending_conflict = Some(pending);
            state.dialog = dialog;
            return;
        }
        if self.engine.is_some() {
            self.start_transfer(
                resolved_keep_both,
                dest_dir,
                is_move,
                ConflictPolicy::KeepBoth,
                Some(state),
                self_weak,
            );
            if is_move && from_cut {
                self.finish_cut_commit(state, self_weak);
            }
        }
    }

    /// Resolves a single conflict or applies the chosen policy to all remaining conflicts (`OP-P0-02`).
    pub(super) fn resolve_conflict_v3(
        &mut self,
        choice: u32,
        apply_to_all: bool,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        state.dialog = FilesDialogState::None;
        let Some(mut pending) = self.pending_conflict.take() else {
            return;
        };
        let policy = match choice {
            0 => ConflictPolicy::Overwrite,
            1 => ConflictPolicy::Skip,
            _ => ConflictPolicy::KeepBoth,
        };
        if apply_to_all {
            let mut rest = Vec::new();
            if let Some(cur) = pending.current_source.take() {
                rest.push(cur);
            }
            rest.append(&mut pending.remaining_sources);
            self.dispatch_conflict_batch(&pending, rest, policy, state, self_weak);
            return;
        }
        if let Some(cur) = pending.current_source.take() {
            match policy {
                ConflictPolicy::Overwrite => pending.resolved_overwrite.push(cur),
                ConflictPolicy::KeepBoth => pending.resolved_keep_both.push(cur),
                ConflictPolicy::Skip | ConflictPolicy::Ask => {}
            }
        }
        let mut next_remaining = Vec::new();
        let mut next_conflict: Option<PathBuf> = None;
        for src in pending.remaining_sources.drain(..) {
            if next_conflict.is_some() {
                next_remaining.push(src);
                continue;
            }
            let collides = src
                .file_name()
                .is_some_and(|name| pending.dest_dir.join(name).exists());
            if collides {
                next_conflict = Some(src);
            } else {
                pending.resolved_keep_both.push(src);
            }
        }
        if let Some(conflict_src) = next_conflict {
            pending.current_source = Some(conflict_src);
            pending.remaining_sources = next_remaining;
            state.dialog = build_conflict_dialog_state(&pending);
            self.pending_conflict = Some(pending);
            return;
        }
        self.dispatch_conflict_batch(&pending, Vec::new(), ConflictPolicy::Skip, state, self_weak);
    }

    fn dispatch_conflict_batch(
        &mut self,
        pending: &PendingConflict,
        tail: Vec<PathBuf>,
        tail_policy: ConflictPolicy,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if self.engine.is_none() {
            return;
        }
        let mut started = false;
        if !pending.resolved_overwrite.is_empty() {
            self.start_transfer(
                pending.resolved_overwrite.clone(),
                pending.dest_dir.clone(),
                pending.is_move,
                ConflictPolicy::Overwrite,
                Some(state),
                self_weak,
            );
            started = true;
        }
        if !pending.resolved_keep_both.is_empty() {
            self.start_transfer(
                pending.resolved_keep_both.clone(),
                pending.dest_dir.clone(),
                pending.is_move,
                ConflictPolicy::KeepBoth,
                Some(state),
                self_weak,
            );
            started = true;
        }
        if !tail.is_empty() {
            self.start_transfer(
                tail,
                pending.dest_dir.clone(),
                pending.is_move,
                tail_policy,
                Some(state),
                self_weak,
            );
            started = true;
        }
        if started && pending.is_move && pending.from_cut {
            self.finish_cut_commit(state, self_weak);
        }
    }

    /// Submits the full [`BatchRenameRule`] and reports failures via non-blocking toast (`OP-P0-04`).
    pub(super) fn submit_batch_rename_v3(
        &mut self,
        paths: &[String],
        rule: BatchRenameRule,
        state: &mut NanoFilesState,
    ) {
        let pbufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let Some(eng) = self.engine.as_mut() else {
            return;
        };
        match eng.batch_rename(&pbufs, &rule) {
            Ok(items) => {
                let moved_for_tags: Vec<(PathBuf, PathBuf)> = items
                    .iter()
                    .filter(|item| item.changed)
                    .map(|item| (item.original.clone(), item.target.clone()))
                    .collect();
                if !moved_for_tags.is_empty() {
                    eng.notify_paths_moved_for_tags(&moved_for_tags);
                }
                let renamed: Vec<_> = items
                    .into_iter()
                    .filter(|item| item.changed && eng.shelf_mut().remove(&item.original))
                    .map(|item| item.target)
                    .collect();
                if !renamed.is_empty() {
                    eng.shelf_mut().add_many(renamed);
                    state.shelf_items = eng.shelf().items().iter().map(map_shelf_item).collect();
                    self.push_shelf_to_shared_hub();
                }
                self.reload_active_pane(self.active_pane);
            }
            Err(err) => {
                self.push_action_error_toast("batch_rename", &err.to_string(), state);
            }
        }
    }

    /// Opens the Liquid Glass Properties & Streaming Hash modal (`OP-P2-01`).
    pub(super) fn open_properties_modal_v3(&mut self, paths: &[String], state: &mut NanoFilesState) {
        if paths.is_empty() {
            return;
        }
        let pbufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        self.ops_v3.properties_paths = pbufs.clone();
        self.ops_v3.active_hash_request_id = 0;
        state.properties_expected_hash_input = rune::TextEdit::default();

        let target_kind = if pbufs.len() > 1 {
            PropertiesTargetKind::Multiple
        } else if pbufs[0].is_dir() {
            PropertiesTargetKind::Folder
        } else {
            PropertiesTargetKind::File
        };
        let display_name = if pbufs.len() > 1 {
            format!("{} {}", pbufs.len(), files_strings(self.locale).items_unit)
        } else {
            pbufs[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| paths[0].clone())
        };
        state.properties_modal = Some(PropertiesModalView {
            visible: true,
            target_kind,
            display_name,
            location: pbufs[0]
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            hash: PropertiesHashView::default(),
            ..PropertiesModalView::default()
        });
        if let Some(eng) = self.engine.as_ref() {
            self.ops_v3.properties_request_id = eng.request_properties_async(pbufs);
        }
    }

    pub(super) fn apply_properties_summary(
        &self,
        summary: &FilePropertiesSummary,
        state: &mut NanoFilesState,
    ) {
        let target_kind = if summary.item_count > 1 {
            PropertiesTargetKind::Multiple
        } else if summary.dir_count > 0 && summary.file_count == 0 {
            PropertiesTargetKind::Folder
        } else {
            PropertiesTargetKind::File
        };
        let prev_hash = state
            .properties_modal
            .as_ref()
            .map(|m| m.hash.clone())
            .unwrap_or_default();
        let (display_name, kind_label) = localize_properties_summary(summary, self.locale);
        state.properties_modal = Some(PropertiesModalView {
            visible: true,
            target_kind,
            display_name,
            kind_label,
            location: summary.parent_dir.clone(),
            file_count: summary.file_count,
            folder_count: summary.dir_count,
            total_size_label: format_file_size(Some(summary.total_size_bytes)),
            size_on_disk_label: format_file_size(Some(summary.size_on_disk_bytes)),
            link_target: summary.link_target.clone(),
            created_label: summary
                .created_unix_secs
                .map_or_else(|| "--".to_owned(), format_unix_timestamp),
            modified_label: summary
                .modified_unix_secs
                .map_or_else(|| "--".to_owned(), format_unix_timestamp),
            accessed_label: summary
                .accessed_unix_secs
                .map_or_else(|| "--".to_owned(), format_unix_timestamp),
            attributes: PropertiesAttributes {
                read_only: summary.is_read_only,
                hidden: summary.is_hidden,
                system: summary.is_system,
            },
            is_online_only: summary.is_online_only,
            hash: prev_hash,
        });
    }

    pub(super) fn handle_properties_event(
        &mut self,
        event: PropertiesModalEvent,
        state: &mut NanoFilesState,
    ) {
        match event {
            PropertiesModalEvent::Close => {
                if self.ops_v3.active_hash_request_id != 0
                    && let Some(eng) = self.engine.as_ref()
                {
                    eng.cancel_file_hash(self.ops_v3.active_hash_request_id);
                }
                self.ops_v3.active_hash_request_id = 0;
                state.properties_modal = None;
            }
            PropertiesModalEvent::SelectHashAlgorithm(algo) => {
                if let Some(modal) = state.properties_modal.as_mut() {
                    modal.hash.algorithm = algo;
                    modal.hash.digest = None;
                    modal.hash.error = None;
                    modal.hash.copied_feedback = false;
                }
            }
            PropertiesModalEvent::StartHash => {
                let Some(path) = self.ops_v3.properties_paths.first().cloned() else {
                    return;
                };
                if let Some(modal) = state.properties_modal.as_mut() {
                    if modal.is_online_only {
                        return;
                    }
                    let algo = to_engine_hash_algo(modal.hash.algorithm);
                    modal.hash.computing = true;
                    modal.hash.progress = 0.0;
                    modal.hash.digest = None;
                    modal.hash.error = None;
                    modal.hash.copied_feedback = false;
                    if let Some(eng) = self.engine.as_ref() {
                        self.ops_v3.active_hash_request_id = eng.start_file_hash_async(path, algo);
                    }
                }
            }
            PropertiesModalEvent::CancelHash => {
                if self.ops_v3.active_hash_request_id != 0
                    && let Some(eng) = self.engine.as_ref()
                {
                    eng.cancel_file_hash(self.ops_v3.active_hash_request_id);
                }
                self.ops_v3.active_hash_request_id = 0;
                if let Some(modal) = state.properties_modal.as_mut() {
                    modal.hash.computing = false;
                }
            }
            PropertiesModalEvent::CopyHash(digest) => {
                let _ = shell_win32::copy_text_to_clipboard(&digest);
                if let Some(modal) = state.properties_modal.as_mut() {
                    modal.hash.copied_feedback = true;
                }
            }
            PropertiesModalEvent::ExpectedHashChanged(val) => {
                if let Some(modal) = state.properties_modal.as_mut() {
                    modal.hash.expected_hash = val;
                }
            }
            PropertiesModalEvent::PasteExpectedHash => {
                let pasted = shell_win32::try_read_clipboard_text_preview(256)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| state.properties_expected_hash_input.text.trim().to_owned());
                state.properties_expected_hash_input = rune::TextEdit::new(pasted.clone());
                if let Some(modal) = state.properties_modal.as_mut() {
                    modal.hash.expected_hash = pasted;
                }
            }
            PropertiesModalEvent::ClearExpectedHash => {
                state.properties_expected_hash_input = rune::TextEdit::default();
                if let Some(modal) = state.properties_modal.as_mut() {
                    modal.hash.expected_hash.clear();
                }
            }
            PropertiesModalEvent::OpenSystemAdvanced => {
                if let Some(first) = self.ops_v3.properties_paths.first().cloned()
                    && self.is_path_os_shell_safe(&first)
                {
                    if let Some(sta) = self.sta_shell.clone() {
                        let _ = std::thread::Builder::new()
                            .name("nanofiles-sys-props".into())
                            .spawn(move || {
                                let _ = sta.show_properties(first);
                            });
                    } else if let Some(eng) = self.engine.as_ref() {
                        let _ = eng.show_properties(first);
                    }
                }
            }
        }
    }

    pub(super) fn apply_hash_progress(&self, prog: &FileHashProgress, state: &mut NanoFilesState) {
        if prog.request_id != self.ops_v3.active_hash_request_id {
            return;
        }
        if let Some(modal) = state.properties_modal.as_mut() {
            modal.hash.computing = true;
            modal.hash.progress = if prog.bytes_total > 0 {
                (prog.bytes_done as f32 / prog.bytes_total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }

    pub(super) fn apply_hash_ready(&mut self, res: &FileHashResult, state: &mut NanoFilesState) {
        if res.request_id != self.ops_v3.active_hash_request_id {
            return;
        }
        self.ops_v3.active_hash_request_id = 0;
        if let Some(modal) = state.properties_modal.as_mut() {
            modal.hash.computing = false;
            modal.hash.progress = 1.0;
            modal.hash.digest = Some(res.hex_digest.clone());
            modal.hash.error = None;
        }
    }

    /// Starts a Dual-Pane Folder Comparison (`OP-P2-02`) between `left_dir` and `right_dir`.
    pub(super) fn start_folder_compare(
        &mut self,
        left_dir: PathBuf,
        right_dir: PathBuf,
        state: &mut NanoFilesState,
    ) {
        let req_id = self
            .engine
            .as_ref()
            .map_or(0, |eng| eng.compare_folders_async(left_dir.clone(), right_dir.clone()));
        self.ops_v3.folder_compare_request_id = req_id;
        state.folder_compare = Some(FolderCompareView {
            active: true,
            left_root: left_dir.to_string_lossy().into_owned(),
            right_root: right_dir.to_string_lossy().into_owned(),
            show_diffs_only: false,
            counts: FolderCompareCounts::default(),
            rows: Vec::new(),
        });
    }

    /// Triggers folder compare from Command Palette (`folder.compare`) using open local tabs.
    pub(super) fn trigger_palette_folder_compare(&mut self, state: &mut NanoFilesState) {
        let pane = self.active_pane;
        let Some(left) = self.active_local_dir(pane) else {
            return;
        };
        let selected_dirs: Vec<PathBuf> = self.panes[pane]
            .current()
            .map(|t| t.selected_paths.iter().filter(|p| p.is_dir()).cloned().collect())
            .unwrap_or_default();
        if selected_dirs.len() >= 2 {
            self.start_folder_compare(selected_dirs[0].clone(), selected_dirs[1].clone(), state);
            return;
        }
        let right = self.panes[pane]
            .tabs
            .iter()
            .enumerate()
            .find_map(|(idx, tab)| {
                if idx != self.panes[pane].active_tab
                    && let BrowseLocation::Local(p) = &tab.location
                    && normalize_win_path_key(p) != normalize_win_path_key(&left)
                {
                    return Some(p.clone());
                }
                None
            })
            .or_else(|| selected_dirs.into_iter().next());
        if let Some(right_dir) = right {
            self.start_folder_compare(left, right_dir, state);
        }
    }

    pub(super) fn apply_folder_compare_result(
        &self,
        result: &FolderCompareResult,
        state: &mut NanoFilesState,
    ) {
        let rows: Vec<FolderCompareRow> = result
            .items
            .iter()
            .map(|item| FolderCompareRow {
                relative_path: item.relative_name.clone(),
                is_dir: item.is_dir,
                kind: map_folder_diff_kind(item.diff_kind),
                left_size: item.left_size.map(|b| format_file_size(Some(b))),
                left_modified: item.left_modified_secs.map(format_unix_timestamp),
                right_size: item.right_size.map(|b| format_file_size(Some(b))),
                right_modified: item.right_modified_secs.map(format_unix_timestamp),
                selected: false,
            })
            .collect();
        let counts = FolderCompareCounts::from_rows(&rows);
        let show_diffs_only = state
            .folder_compare
            .as_ref()
            .is_some_and(|c| c.show_diffs_only);
        state.folder_compare = Some(FolderCompareView {
            active: true,
            left_root: result.left_dir.to_string_lossy().into_owned(),
            right_root: result.right_dir.to_string_lossy().into_owned(),
            show_diffs_only,
            counts,
            rows,
        });
    }

    pub(super) fn handle_folder_compare_event(
        &mut self,
        event: FolderCompareEvent,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match event {
            FolderCompareEvent::ToggleShowDiffsOnly => {
                if let Some(cmp) = state.folder_compare.as_mut() {
                    cmp.show_diffs_only = !cmp.show_diffs_only;
                }
            }
            FolderCompareEvent::SelectAllDifferences => {
                if let Some(cmp) = state.folder_compare.as_mut() {
                    for row in &mut cmp.rows {
                        row.selected = row.kind.is_difference();
                    }
                }
            }
            FolderCompareEvent::SelectRow(rel) => {
                if let Some(cmp) = state.folder_compare.as_mut()
                    && let Some(row) = cmp.rows.iter_mut().find(|r| r.relative_path == rel)
                {
                    row.selected = !row.selected;
                }
            }
            FolderCompareEvent::SyncLeftToRight => {
                let sync_plan = state.folder_compare.as_ref().map(|cmp| {
                    let left_root = PathBuf::from(&cmp.left_root);
                    let right_root = PathBuf::from(&cmp.right_root);
                    let any_selected = cmp.rows.iter().any(|r| r.selected);
                    let sources: Vec<PathBuf> = cmp
                        .rows
                        .iter()
                        .filter(|r| {
                            let eligible = matches!(
                                r.kind,
                                FolderDiffKind::OnlyLeft
                                    | FolderDiffKind::NewerLeft
                                    | FolderDiffKind::Different
                            );
                            eligible && (!any_selected || r.selected)
                        })
                        .map(|r| left_root.join(&r.relative_path))
                        .collect();
                    (sources, right_root)
                });
                if let Some((sources, right_root)) = sync_plan
                    && !sources.is_empty()
                {
                    self.start_transfer(
                        sources,
                        right_root,
                        false,
                        ConflictPolicy::Overwrite,
                        Some(state),
                        self_weak,
                    );
                }
            }
            FolderCompareEvent::Close => {
                state.folder_compare = None;
            }
        }
    }
}

fn build_batch_rename_preview_rows(
    paths: &[String],
    rule: &BatchRenameRule,
) -> Vec<BatchRenamePreviewRow> {
    let pbufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    shell_files::ops::preview_batch_rename(&pbufs, rule)
        .into_iter()
        .map(|item| BatchRenamePreviewRow {
            original: item
                .original
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            target: item.new_name,
            changed: item.changed,
            collision: item.collision,
        })
        .collect()
}

fn build_conflict_dialog_state(pending: &PendingConflict) -> FilesDialogState {
    let src_path = pending.current_source.as_deref().unwrap_or(Path::new(""));
    let source_name = src_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| src_path.to_string_lossy().into_owned());
    let dest_path = pending.dest_dir.join(&source_name);
    let (source_size, source_modified) = inspect_file_meta_labels(src_path);
    let (dest_size, dest_modified) = inspect_file_meta_labels(&dest_path);
    let extra_conflicts = pending
        .remaining_sources
        .iter()
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| pending.dest_dir.join(n).exists())
        })
        .count();
    FilesDialogState::Conflict {
        source_name,
        dest_path: dest_path.to_string_lossy().into_owned(),
        source_size,
        source_modified,
        dest_size,
        dest_modified,
        remaining_conflicts: 1 + extra_conflicts,
        apply_to_all: false,
    }
}

fn inspect_file_meta_labels(path: &Path) -> (String, String) {
    let Ok(meta) = fs::metadata(path) else {
        return ("--".to_owned(), "--".to_owned());
    };
    let size = if meta.is_file() {
        format_file_size(Some(meta.len()))
    } else {
        "--".to_owned()
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| format_unix_timestamp(d.as_secs() as i64))
        .unwrap_or_else(|| "--".to_owned());
    (size, modified)
}

fn localize_properties_summary(
    summary: &FilePropertiesSummary,
    locale: nano_i18n::UiLocale,
) -> (String, String) {
    let s = files_strings(locale);
    let display_name = if summary.item_count > 1 {
        format!("{} {}", summary.item_count, s.items_unit)
    } else {
        summary.display_name.clone()
    };
    let kind_label = if summary.item_count > 1 {
        format!("{} {}", summary.item_count, s.items_unit)
    } else if summary.kind_label.eq_ignore_ascii_case("Folder") {
        s.kind_folder.to_owned()
    } else if summary.kind_label.eq_ignore_ascii_case("Symbolic Link")
        || summary.kind_label.eq_ignore_ascii_case("Folder Link")
    {
        s.kind_symlink.to_owned()
    } else if summary.kind_label.eq_ignore_ascii_case("File") {
        s.kind_document.to_owned()
    } else if let Some(ext_upper) = summary.kind_label.strip_suffix(" File") {
        format!("{ext_upper} {}", s.kind_document)
    } else {
        summary.kind_label.clone()
    };
    (display_name, kind_label)
}

const fn to_engine_hash_algo(algo: PropertiesHashAlgorithm) -> FileHashAlgorithm {
    match algo {
        PropertiesHashAlgorithm::Sha256 => FileHashAlgorithm::Sha256,
        PropertiesHashAlgorithm::Blake3 => FileHashAlgorithm::Blake3,
        PropertiesHashAlgorithm::Md5 => FileHashAlgorithm::Md5,
    }
}

const fn map_folder_diff_kind(kind: FolderCompareDiffKind) -> FolderDiffKind {
    match kind {
        FolderCompareDiffKind::Identical => FolderDiffKind::Identical,
        FolderCompareDiffKind::OnlyLeft => FolderDiffKind::OnlyLeft,
        FolderCompareDiffKind::OnlyRight => FolderDiffKind::OnlyRight,
        FolderCompareDiffKind::NewerLeft => FolderDiffKind::NewerLeft,
        FolderCompareDiffKind::NewerRight => FolderDiffKind::NewerRight,
        FolderCompareDiffKind::DifferentSize => FolderDiffKind::Different,
    }
}
