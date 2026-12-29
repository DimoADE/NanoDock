//! Menu targets can be outside the visible directory, especially on the Drop Shelf.
//!
//! All NanoArchive actions are dispatched through [`super::bridge::FilesHostBridge`] (defaulting to
//! Layer 2 `AppCommand` messages targeting `feat.archive`) so `feat-files` has zero direct
//! coupling to `feat-archive` or `shell-archive`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};

use shell_files::FileEntry;

use crate::ui::{FilesContextCommand, FilesDialogState, NanoFilesState};

use super::controller::FilesWindowController;
use super::mapping::map_file_entry;
use super::routing::map_terminal_kind;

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
            FilesContextCommand::Terminal => {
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
            state.dialog = FilesDialogState::BatchRename {
                paths,
                prefix: String::new(),
                suffix: String::new(),
                find: String::new(),
                replace: String::new(),
                start_index: 1,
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
