//! Action dispatcher for `NanoArchiveState`, `ProgressHudState`, and window traffic-light controls.
//!
//! All Win32 file/folder dialogs run on dedicated STA worker threads (never on `submit_mta`, Gate 18).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use shell_archive::ops::enqueue_extract;
use shell_archive::win_assoc;
use shell_archive::{CompressLevel, CompressSpec, EditOperation, ExtractMode};
use shell_win32::pick_folder_dialog;

use crate::ui::{
    ArchiveAction, ArchiveDialogState, ArchiveWindowControl, ArchiveWindowMode,
    CompressWizardState, CompressWizardWindowState, NanoArchiveState, ProgressHudKind,
    ProgressHudStatus,
};

use super::controller::{ArchiveWindowController, PendingPasswordOp};
use super::projection::{
    build_encryption_spec, next_free_archive_path, sanitize_output_stem, ui_to_compress_format,
    ui_to_engine_codepage, ui_to_split_preset,
};

/// Handles a UI `ArchiveAction` emitted from `archive_view` or `progress_hud_view`.
pub(super) fn handle_archive_action(
    ctrl: &mut ArchiveWindowController,
    action: ArchiveAction,
    state: Option<&mut NanoArchiveState>,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    match action {
        ArchiveAction::SwitchTab(_)
        | ArchiveAction::SetQuickFilter(_)
        | ArchiveAction::SetSearchQuery(_)
        | ArchiveAction::FocusSearch
        | ArchiveAction::SetSort(_, _)
        | ArchiveAction::SelectTreeDir(_)
        | ArchiveAction::SelectHubTab(_)
        | ArchiveAction::BeginRename(_)
        | ArchiveAction::WizardFormatChanged(_)
        | ArchiveAction::WizardLevelChanged(_) => {}

        ArchiveAction::OpenCompressWizard => ctrl.open_compress_wizard(Vec::new()),

        ArchiveAction::CloseTab(idx) => handle_close_tab(ctrl, state, idx),
        ArchiveAction::OpenArchiveDialog => {
            spawn_pick_archive_dialog(ctrl.locale.is_chinese(), self_weak)
        }
        ArchiveAction::OpenArchivePath(path) => ctrl.open_archive(PathBuf::from(path), None),
        ArchiveAction::BatchSmartExtract => {
            spawn_batch_smart_extract_dialog(ctrl.locale.is_chinese(), self_weak)
        }
        ArchiveAction::SmartExtract => {
            extract_active_tab(ctrl, state, ExtractMode::Smart, None, false)
        }
        ArchiveAction::ExtractHere => {
            extract_active_tab(ctrl, state, ExtractMode::Here, None, false)
        }
        ArchiveAction::ExtractToDir => spawn_extract_to_dir_dialog(ctrl, state, self_weak),
        ArchiveAction::ExtractSelected => {
            extract_active_tab(ctrl, state, ExtractMode::Here, None, true)
        }
        ArchiveAction::ExtractDrawerToggle(open) => {
            if open
                && let Some(st) = state
                && st.extract_panel.dest_dir.trim().is_empty()
                && let Some(path) = active_archive_path(Some(st))
                && let Some(parent) = path.parent()
            {
                st.extract_panel.dest_dir = parent.to_string_lossy().into_owned();
            }
        }
        ArchiveAction::ExtractDrawerBrowseDest => {
            spawn_extract_drawer_dest_dialog(ctrl.locale.is_chinese(), self_weak);
        }
        ArchiveAction::ExtractDrawerStart => handle_extract_drawer_start(ctrl, state),
        ArchiveAction::AddFilesDialog => spawn_add_files_dialog(ctrl, state, self_weak),
        ArchiveAction::DropPaths(paths) => handle_drop_paths(ctrl, state, paths, self_weak),
        ArchiveAction::DeleteSelected => handle_delete_selected(ctrl, state, self_weak),
        ArchiveAction::CommitRename {
            entry_path,
            new_name,
        } => {
            handle_commit_rename(ctrl, state, entry_path, new_name, self_weak);
        }
        ArchiveAction::OpenEntry(entry_path) => handle_open_entry(ctrl, state, entry_path),
        ArchiveAction::TestArchive => {
            if let Some(path) = active_archive_path(state.as_deref()) {
                ctrl.start_test_archive(path, self_weak);
            }
        }
        ArchiveAction::QuickLook(entry_path) => {
            if let Some((path, cp)) = active_archive_and_cp(state.as_deref()) {
                ctrl.start_quick_look(path, entry_path, cp);
            }
        }
        ArchiveAction::SwitchCodepage(cp) => {
            if let Some(path) = active_archive_path(state.as_deref()) {
                ctrl.redecode_tab_codepage(&path, cp);
            }
        }
        other => handle_hub_and_dialog_action(ctrl, other, state, self_weak),
    }
}

fn handle_hub_and_dialog_action(
    ctrl: &mut ArchiveWindowController,
    action: ArchiveAction,
    state: Option<&mut NanoArchiveState>,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    match action {
        ArchiveAction::ClearRecents => {
            ctrl.recents.clear();
            if let Some(st) = state {
                st.recents.clear();
            }
        }
        ArchiveAction::QueuePause(id) => {
            let _ = ctrl.queue().pause_task(id);
        }
        ArchiveAction::QueueResume(id) => {
            let _ = ctrl.queue().resume_task(id);
        }
        ArchiveAction::QueueCancel(id) => {
            let _ = ctrl.queue().cancel_task(id);
        }
        ArchiveAction::QueueRevealFolder(dir) if !dir.is_empty() => {
            ctrl.open_folder_destination(Path::new(&dir));
        }
        ArchiveAction::SetQueueParallel(parallel) => {
            ctrl.prefs.max_parallel_tasks = if parallel { 3 } else { 1 };
            if let Some(bridge) = &ctrl.bridge {
                bridge.save_archive_preferences(&ctrl.prefs);
            }
        }
        ArchiveAction::StartConvert { sources, target } => {
            let paths: Vec<PathBuf> = sources.into_iter().map(PathBuf::from).collect();
            if !paths.is_empty() {
                ctrl.enqueue_convert_batch(paths, target);
            }
        }
        ArchiveAction::VaultAdd { label, secret } => {
            let _ = ctrl.vault.add_password(label, secret);
            ctrl.refresh_vault_and_assoc();
        }
        ArchiveAction::VaultRemove(id) => {
            let _ = ctrl.vault.remove_password(&id);
            ctrl.refresh_vault_and_assoc();
        }
        ArchiveAction::VaultToggleReveal(id) => {
            if let Some(st) = state
                && let Some(item) = st.vault_items.iter_mut().find(|v| v.id == id)
            {
                item.revealed = !item.revealed;
            }
        }
        ArchiveAction::VaultClearAll => {
            let _ = ctrl.vault.clear();
            ctrl.refresh_vault_and_assoc();
        }
        ArchiveAction::ToggleAssocExt(ext) => handle_toggle_assoc_ext(ctrl, &ext),
        ArchiveAction::OpenWindowsDefaultApps => {
            let _ = win_assoc::open_windows_default_apps_page();
        }
        ArchiveAction::RestoreAssociations => {
            let _ = win_assoc::restore_all_associations();
            ctrl.refresh_vault_and_assoc();
        }
        ArchiveAction::WizardStartCompress => handle_wizard_start_compress(ctrl, state),
        ArchiveAction::TempEditUpdate {
            archive_path,
            entry_path,
            temp_path,
        } => {
            handle_temp_edit_update(ctrl, state, archive_path, entry_path, temp_path, self_weak);
        }
        ArchiveAction::TempEditIgnore(temp_path) => {
            ctrl.temp_edit.cleanup_session(Path::new(&temp_path));
            if let Some(st) = state {
                st.temp_edit_banner = None;
            }
        }
        ArchiveAction::DialogConfirmPassword { password, remember } => {
            handle_dialog_confirm_password(ctrl, password, remember, self_weak);
        }
        ArchiveAction::DialogBombAbort => {
            ctrl.pending_bomb_archive = None;
            if let Some(st) = state {
                st.dialog = ArchiveDialogState::None;
            }
        }
        ArchiveAction::DialogBombBrowseOnly => {
            if let Some(path) = ctrl.pending_bomb_archive.take() {
                ctrl.open_archive(path, None);
            }
        }
        ArchiveAction::DialogDismiss => {
            ctrl.pending_password = None;
            ctrl.pending_bomb_archive = None;
        }
        ArchiveAction::OpenSettings => {
            if let Some(bridge) = &ctrl.bridge {
                bridge.open_archive_settings();
            }
        }
        ArchiveAction::HudClose(_) => {
            ctrl.hud_open = false;
            if let Some(bd) = ctrl.hud_backdrop.as_mut() {
                let _ = bd.hide();
            }
            ctrl.hud_handle.hide();
            ctrl.maybe_quit_standalone();
        }
        _ => {}
    }
}

/// Handles actions emitted from the standalone `"archive_wizard"` window.
pub(super) fn handle_wizard_action(
    ctrl: &mut ArchiveWindowController,
    action: ArchiveAction,
    state: &mut CompressWizardWindowState,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    match action {
        ArchiveAction::WizardDropPaths(raw_paths) => {
            let paths: Vec<PathBuf> = raw_paths.into_iter().map(PathBuf::from).collect();
            ctrl.append_wizard_sources(paths);
        }
        ArchiveAction::WizardAddFilesDialog => {
            spawn_wizard_add_file_dialog(ctrl.locale.is_chinese(), self_weak);
        }
        ArchiveAction::WizardAddFolderDialog => {
            spawn_wizard_add_folder_dialog(ctrl.locale.is_chinese(), self_weak);
        }
        ArchiveAction::WizardRemoveSource(path) => {
            state
                .wizard
                .source_paths
                .retain(|p| !p.eq_ignore_ascii_case(&path));
            state
                .wizard
                .preview_items
                .retain(|item| !item.path.eq_ignore_ascii_case(&path));
            state.wizard.source_total_bytes =
                state.wizard.preview_items.iter().map(|i| i.size_bytes).sum();
        }
        ArchiveAction::WizardToggleAdvanced(open) => {
            ctrl.resize_wizard_window(open);
        }
        ArchiveAction::WizardStartCompress
            if start_compress_from_wizard_state(ctrl, &state.wizard) =>
        {
            ctrl.hide_wizard_window();
        }
        _ => {}
    }
}

/// Handles traffic-light window chrome controls for the standalone `"archive_wizard"` window.
pub(super) fn handle_wizard_window_control(
    ctrl: &mut ArchiveWindowController,
    control: ArchiveWindowControl,
) {
    let hwnd = ctrl.wizard_hwnd;
    match control {
        ArchiveWindowControl::Minimize if hwnd != 0 => {
            let _ = shell_win32::minimize_window(hwnd);
        }
        ArchiveWindowControl::ToggleMaximize if hwnd != 0 => {
            let _ = shell_win32::maximize_window(hwnd);
        }
        ArchiveWindowControl::Close => ctrl.hide_wizard_window(),
        _ => {}
    }
}

/// Handles traffic-light window chrome controls (`Minimize`, `ToggleMaximize`, `Close`).
pub(super) fn handle_window_control(
    ctrl: &mut ArchiveWindowController,
    control: ArchiveWindowControl,
) {
    let hwnd = ctrl.archive_hwnd;
    match control {
        ArchiveWindowControl::Minimize if hwnd != 0 => {
            let _ = shell_win32::minimize_window(hwnd);
        }
        ArchiveWindowControl::ToggleMaximize if hwnd != 0 => {
            let _ = shell_win32::maximize_window(hwnd);
        }
        ArchiveWindowControl::Close => ctrl.close_archive_window(),
        _ => {}
    }
}

fn active_archive_path(state: Option<&NanoArchiveState>) -> Option<PathBuf> {
    state
        .and_then(NanoArchiveState::active_tab)
        .filter(|t| !t.archive_path.is_empty())
        .map(|t| PathBuf::from(&t.archive_path))
}

fn active_archive_and_cp(
    state: Option<&NanoArchiveState>,
) -> Option<(PathBuf, shell_archive::Codepage)> {
    let tab = state.and_then(NanoArchiveState::active_tab)?;
    if tab.archive_path.is_empty() {
        return None;
    }
    Some((
        PathBuf::from(&tab.archive_path),
        ui_to_engine_codepage(tab.codepage),
    ))
}

fn handle_close_tab(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    idx: usize,
) {
    if let Some(st) = state
        && idx < st.tabs.len()
    {
        let removed = st.tabs.remove(idx);
        ctrl.index_cache.remove(Path::new(&removed.archive_path));
        ctrl.temp_edit
            .cleanup_sessions_for_archive(Path::new(&removed.archive_path));
        if st
            .temp_edit_banner
            .as_ref()
            .is_some_and(|b| b.archive_path.eq_ignore_ascii_case(&removed.archive_path))
        {
            st.temp_edit_banner = None;
        }
        if st.tabs.is_empty() {
            st.active_tab = 0;
            st.mode = ArchiveWindowMode::Hub;
        } else {
            st.active_tab = st.active_tab.min(st.tabs.len() - 1);
        }
    }
}

fn extract_active_tab(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    mode: ExtractMode,
    dest: Option<PathBuf>,
    only_selected: bool,
) {
    let Some(st) = state.as_deref() else { return };
    let Some(tab) = st.active_tab() else { return };
    if tab.archive_path.is_empty() {
        return;
    }
    let selected = if only_selected {
        let paths: Vec<String> = tab
            .entries
            .iter()
            .filter(|e| tab.selected_ids.contains(&e.id))
            .map(|e| e.full_path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        Some(paths)
    } else {
        None
    };
    ctrl.start_extract(
        PathBuf::from(&tab.archive_path),
        mode,
        dest,
        selected,
        true,
    );
}

fn handle_drop_paths(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    raw_paths: Vec<String>,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    let paths: Vec<PathBuf> = raw_paths.into_iter().map(PathBuf::from).collect();
    if paths.is_empty() {
        return;
    }
    let in_explorer = state
        .as_deref()
        .is_some_and(|s| s.mode == ArchiveWindowMode::Explorer && s.active_tab().is_some());
    if in_explorer
        && let Some(tab) = state.as_deref().and_then(NanoArchiveState::active_tab)
        && !tab.is_readonly
    {
        let archive = PathBuf::from(&tab.archive_path);
        let target_dir = tab.current_dir.clone();
        ctrl.enqueue_edit_ops(
            archive,
            vec![EditOperation::AddFiles {
                sources: paths,
                target_dir,
            }],
            self_weak,
        );
        return;
    }
    if paths.len() == 1 && shell_archive::detect::detect_archive_format(&paths[0]).is_some() {
        ctrl.open_archive(paths[0].clone(), None);
    } else {
        ctrl.open_compress_wizard(paths);
    }
}

fn handle_delete_selected(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    let Some(tab) = state.as_deref().and_then(NanoArchiveState::active_tab) else {
        return;
    };
    if tab.is_readonly || tab.selected_ids.is_empty() {
        return;
    }
    let entry_paths: Vec<String> = tab
        .entries
        .iter()
        .filter(|e| tab.selected_ids.contains(&e.id))
        .map(|e| e.full_path.clone())
        .collect();
    if entry_paths.is_empty() {
        return;
    }
    ctrl.enqueue_edit_ops(
        PathBuf::from(&tab.archive_path),
        vec![EditOperation::DeleteEntries { entry_paths }],
        self_weak,
    );
}

fn handle_commit_rename(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    entry_path: String,
    new_name: String,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return;
    }
    let Some(archive) = active_archive_path(state.as_deref()) else {
        return;
    };
    let new_path = match entry_path.rsplit_once('/') {
        Some((parent, _)) => format!("{parent}/{trimmed}"),
        None => trimmed.to_owned(),
    };
    ctrl.enqueue_edit_ops(
        archive,
        vec![EditOperation::RenameEntry {
            old_path: entry_path,
            new_path,
        }],
        self_weak,
    );
}

fn handle_open_entry(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    entry_path: String,
) {
    let Some((archive_path, cp)) = active_archive_and_cp(state.as_deref()) else {
        return;
    };
    let pw = ctrl.tab_passwords.get(&archive_path).cloned();
    let ui_handle = ctrl.archive_handle.clone();
    let _ = ctrl.temp_edit.open_entry_for_edit(
        &archive_path,
        &entry_path,
        cp,
        pw.as_deref(),
        ctrl.headless,
        Arc::new(move |banner| {
            ui_handle.update(move |st, _| st.temp_edit_banner = Some(banner));
        }),
    );
}

pub(super) fn handle_temp_edit_update(
    ctrl: &mut ArchiveWindowController,
    mut state: Option<&mut NanoArchiveState>,
    archive_path: String,
    entry_path: String,
    temp_path: String,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) -> Option<u64> {
    if let Some(st) = state.as_deref_mut() {
        st.temp_edit_banner = None;
    }
    if archive_path.is_empty() {
        return None;
    }
    let tab_open_and_writable = state.as_deref().is_some_and(|st| {
        st.tabs
            .iter()
            .any(|t| !t.is_readonly && t.archive_path.eq_ignore_ascii_case(&archive_path))
    });
    let src = PathBuf::from(&temp_path);
    if !tab_open_and_writable {
        ctrl.temp_edit.cleanup_session(&src);
        shell_win32::logger::log_warn(format!(
            "[nanoarchive] aborted temp-edit write-back: original tab closed or readonly ({archive_path})"
        ));
        return None;
    }
    let verified_archive = match ctrl.temp_edit.validate_session_for_writeback(
        Path::new(&archive_path),
        &entry_path,
        &src,
    ) {
        Ok(path) => path,
        Err(reason) => {
            ctrl.temp_edit.cleanup_session(&src);
            shell_win32::logger::log_warn(format!(
                "[nanoarchive] aborted temp-edit write-back for {archive_path}::{entry_path}: {reason}"
            ));
            return None;
        }
    };
    Some(ctrl.enqueue_edit_ops_with_temp_cleanup(
        verified_archive,
        vec![EditOperation::UpdateFileBytes {
            entry_path,
            source_file: src.clone(),
        }],
        Some(src),
        self_weak,
    ))
}

fn handle_wizard_start_compress(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
) {
    let Some(st) = state else { return };
    if start_compress_from_wizard_state(ctrl, &st.wizard) {
        st.mode = st.prev_mode;
    }
}

fn start_compress_from_wizard_state(
    ctrl: &mut ArchiveWindowController,
    wizard: &CompressWizardState,
) -> bool {
    if wizard.source_paths.is_empty() {
        return false;
    }
    let format = ui_to_compress_format(wizard.format);
    let ext = format.to_archive_format().canonical_ext();
    let dir = if wizard.output_dir.trim().is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(wizard.output_dir.trim())
    };
    let stem = sanitize_output_stem(&wizard.output_name.text, ext);
    let output_path = next_free_archive_path(&dir, &stem, ext);
    let encryption = build_encryption_spec(
        &wizard.password.text,
        ctrl.prefs.zip_use_aes256,
        wizard.encrypt_names,
    );
    let spec = CompressSpec {
        sources: wizard.source_paths.iter().map(PathBuf::from).collect(),
        output_path,
        format,
        level: CompressLevel::from_u32(u32::from(wizard.level)),
        encryption,
        split: ui_to_split_preset(wizard.split_preset),
        exclude_os_junk: wizard.exclude_junk,
        exclude_dev_build_dirs: wizard.exclude_dev,
        comment: None,
        flatten_roots: false,
    };
    ctrl.enqueue_compress_job(spec, true);
    true
}

fn handle_dialog_confirm_password(
    ctrl: &mut ArchiveWindowController,
    password: String,
    remember: bool,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    if remember && !password.is_empty() {
        let label = match &ctrl.pending_password {
            Some(PendingPasswordOp::OpenArchive(p))
            | Some(PendingPasswordOp::Extract { archive: p, .. })
            | Some(PendingPasswordOp::Test(p)) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Archive".to_owned()),
            None => "Archive".to_owned(),
        };
        let _ = ctrl.vault.add_password(label, password.clone());
    }
    match ctrl.pending_password.take() {
        Some(PendingPasswordOp::OpenArchive(path)) => ctrl.open_archive(path, Some(password)),
        Some(PendingPasswordOp::Extract {
            archive,
            mut options,
            show_hud,
        }) => {
            ctrl.tab_passwords.insert(archive.clone(), password.clone());
            options.password = Some(password);
            let name = archive
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Archive".to_owned());
            let task_id = enqueue_extract(ctrl.queue(), archive, options);
            if show_hud {
                ctrl.active_hud_task_id = Some(task_id);
                ctrl.hud_status = ProgressHudStatus::Running;
                let title = if ctrl.locale.is_chinese() {
                    "智能解压中…".to_owned()
                } else {
                    "Extracting…".to_owned()
                };
                ctrl.hud_handle.update(move |hud, _| {
                    hud.task_id = task_id;
                    hud.kind = ProgressHudKind::Extract;
                    hud.operation_title = title;
                    hud.archive_name = name;
                    hud.current_file.clear();
                    hud.speed_label.clear();
                    hud.eta_label.clear();
                    hud.processed_items = 0;
                    hud.total_items = 0;
                    hud.processed_bytes_label.clear();
                    hud.progress = 0.0;
                    hud.status = ProgressHudStatus::Running;
                    hud.error_message = None;
                });
                ctrl.show_hud_window();
            }
        }
        Some(PendingPasswordOp::Test(path)) => {
            ctrl.tab_passwords.insert(path.clone(), password);
            ctrl.start_test_archive(path, self_weak);
        }
        None => {}
    }
}

fn handle_toggle_assoc_ext(ctrl: &mut ArchiveWindowController, ext: &str) {
    if ctrl.headless {
        return;
    }
    let norm = win_assoc::normalize_extension(ext);
    if norm.is_empty() {
        return;
    }
    if let Some(pos) = ctrl
        .prefs
        .associated_extensions
        .iter()
        .position(|e| e.eq_ignore_ascii_case(&norm))
    {
        ctrl.prefs.associated_extensions.remove(pos);
    } else {
        ctrl.prefs.associated_extensions.push(norm);
    }
    if ctrl.prefs.associated_extensions.is_empty() {
        let _ = win_assoc::restore_all_associations();
    } else if let Ok(exe) = std::env::current_exe() {
        let _ = win_assoc::apply_associations(
            &exe,
            &ctrl.prefs.associated_extensions,
            ctrl.prefs.register_explorer_menu,
        );
    }
    if let Some(bridge) = &ctrl.bridge {
        bridge.save_archive_preferences(&ctrl.prefs);
    }
    ctrl.refresh_vault_and_assoc();
}

fn handle_extract_drawer_start(
    ctrl: &mut ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
) {
    let Some(st) = state.as_deref() else { return };
    let Some(tab) = st.active_tab() else { return };
    if tab.archive_path.is_empty() {
        return;
    }
    let selected = if st.extract_panel.only_selected && !tab.selected_ids.is_empty() {
        Some(
            tab.entries
                .iter()
                .filter(|e| tab.selected_ids.contains(&e.id))
                .map(|e| e.full_path.clone())
                .collect(),
        )
    } else {
        None
    };
    let panel = st.extract_panel.clone();
    let cp = ui_to_engine_codepage(tab.codepage);
    ctrl.start_extract_from_panel(PathBuf::from(&tab.archive_path), &panel, cp, selected);
}

fn spawn_extract_drawer_dest_dialog(
    is_zh: bool,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    let title = if is_zh {
        "选择解压目标文件夹"
    } else {
        "Choose Extraction Folder"
    };
    let weak = Weak::clone(self_weak);
    let _ = std::thread::Builder::new()
        .name("nanoarchive-drawer-dest-picker".into())
        .spawn(move || {
            let Some(dest) = pick_folder_dialog(0, title) else {
                return;
            };
            let dest_str = dest.to_string_lossy().into_owned();
            if let Some(arc) = weak.upgrade()
                && let Ok(ctrl) = arc.lock()
            {
                ctrl.archive_handle.update(move |st, _| {
                    st.extract_panel.dest_dir = dest_str;
                });
            }
        });
}

fn spawn_extract_to_dir_dialog(
    ctrl: &ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    let Some(archive) = active_archive_path(state.as_deref()) else {
        return;
    };
    let title = if ctrl.locale.is_chinese() {
        "选择解压目标文件夹"
    } else {
        "Choose Extraction Folder"
    };
    let weak = Weak::clone(self_weak);
    let _ = std::thread::Builder::new()
        .name("nanoarchive-folder-picker".into())
        .spawn(move || {
            let Some(dest) = pick_folder_dialog(0, title) else {
                return;
            };
            if let Some(arc) = weak.upgrade()
                && let Ok(mut c) = arc.lock()
            {
                c.start_extract(archive, ExtractMode::CustomDir, Some(dest), None, true);
            }
        });
}

fn spawn_pick_archive_dialog(is_zh: bool, self_weak: &Weak<Mutex<ArchiveWindowController>>) {
    let weak = Weak::clone(self_weak);
    let _ = std::thread::Builder::new()
        .name("nanoarchive-open-picker".into())
        .spawn(move || {
            let _com = shell_win32::ComGuard::init_sta();
            let title = if is_zh { "打开压缩包" } else { "Open Archive" };
            if let Some(path) = pick_single_file_sta(title)
                && let Some(arc) = weak.upgrade()
                && let Ok(mut c) = arc.lock()
            {
                c.open_archive(path, None);
            }
        });
}

fn spawn_batch_smart_extract_dialog(is_zh: bool, self_weak: &Weak<Mutex<ArchiveWindowController>>) {
    let weak = Weak::clone(self_weak);
    let _ = std::thread::Builder::new()
        .name("nanoarchive-batch-picker".into())
        .spawn(move || {
            let _com = shell_win32::ComGuard::init_sta();
            let title = if is_zh {
                "选择要批量解压的压缩包"
            } else {
                "Select Archive to Extract"
            };
            if let Some(path) = pick_single_file_sta(title)
                && let Some(arc) = weak.upgrade()
                && let Ok(mut c) = arc.lock()
            {
                c.start_extract(path, ExtractMode::Smart, None, None, true);
            }
        });
}

fn spawn_add_files_dialog(
    ctrl: &ArchiveWindowController,
    state: Option<&mut NanoArchiveState>,
    self_weak: &Weak<Mutex<ArchiveWindowController>>,
) {
    let Some(tab) = state.as_deref().and_then(NanoArchiveState::active_tab) else {
        return;
    };
    if tab.is_readonly {
        return;
    }
    let archive = PathBuf::from(&tab.archive_path);
    let target_dir = tab.current_dir.clone();
    let is_zh = ctrl.locale.is_chinese();
    let weak = Weak::clone(self_weak);
    let _ = std::thread::Builder::new()
        .name("nanoarchive-add-picker".into())
        .spawn(move || {
            let _com = shell_win32::ComGuard::init_sta();
            let title = if is_zh {
                "添加文件到压缩包"
            } else {
                "Add File to Archive"
            };
            if let Some(path) = pick_single_file_sta(title)
                && let Some(arc) = weak.upgrade()
                && let Ok(mut c) = arc.lock()
            {
                c.enqueue_edit_ops(
                    archive,
                    vec![EditOperation::AddFiles {
                        sources: vec![path],
                        target_dir,
                    }],
                    &weak,
                );
            }
        });
}

fn spawn_wizard_add_file_dialog(is_zh: bool, self_weak: &Weak<Mutex<ArchiveWindowController>>) {
    let weak = Weak::clone(self_weak);
    let _ = std::thread::Builder::new()
        .name("nanoarchive-wiz-file-picker".into())
        .spawn(move || {
            let _com = shell_win32::ComGuard::init_sta();
            let title = if is_zh {
                "添加文件到压缩包"
            } else {
                "Add File to Archive"
            };
            if let Some(path) = pick_single_file_sta(title)
                && let Some(arc) = weak.upgrade()
                && let Ok(mut c) = arc.lock()
            {
                c.append_wizard_sources(vec![path]);
            }
        });
}

fn spawn_wizard_add_folder_dialog(is_zh: bool, self_weak: &Weak<Mutex<ArchiveWindowController>>) {
    let weak = Weak::clone(self_weak);
    let title = if is_zh {
        "添加文件夹到压缩包"
    } else {
        "Add Folder to Archive"
    };
    let _ = std::thread::Builder::new()
        .name("nanoarchive-wiz-folder-picker".into())
        .spawn(move || {
            let Some(dir) = pick_folder_dialog(0, title) else {
                return;
            };
            if let Some(arc) = weak.upgrade()
                && let Ok(mut c) = arc.lock()
            {
                c.append_wizard_sources(vec![dir]);
            }
        });
}

fn pick_single_file_sta(title: &str) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::HSTRING;

    // SAFETY: Caller initializes STA COM via `ComGuard::init_sta()` on this dedicated worker thread.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        let opts = dialog.GetOptions().unwrap_or_default();
        let _ = dialog.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM);
        dialog.Show(None).ok()?;
        let item = dialog.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let owned = shell_win32::OwnedCoTaskMemPwstr::from_raw(raw)?;
        let text = owned.to_string_lossy();
        (!text.is_empty()).then(|| PathBuf::from(text))
    }
}
