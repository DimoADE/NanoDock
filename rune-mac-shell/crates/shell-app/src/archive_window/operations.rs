//! Background archive operations on [`ArchiveWindowController`]: extract, quick/wizard
//! compress, integrity test, in-memory Quick Look, in-place edit reload, and batch conversion.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use shell_archive::codecs::{open_archive_with_external, read_entry_bytes};
use shell_archive::detect::strip_archive_stem;
use shell_archive::ops::{
    CancelToken, PauseFlag, ProgressReporter, enqueue_compress, enqueue_convert, enqueue_edit,
    enqueue_extract, run_test,
};
use shell_archive::security::check_zip_bomb;
use shell_archive::{
    ArchiveError, Codepage, CompressFormat, CompressLevel, CompressSpec, ConflictPolicy,
    EditOperation, ExtractMode, ExtractOptions, SplitPreset, TaskKind, TaskState,
};
use shell_ui::archive::{
    ArchiveDialogState, ArchiveFormatPreset, ArchiveHubTab, ArchiveWindowMode, ExtractModeOption,
    ExtractPanelState, ProgressHudKind, ProgressHudStatus, WizardSourceItem, format_bytes,
};

use super::controller::{ArchiveWindowController, PendingPasswordOp};
use super::projection::{
    build_quick_look_preview, default_archive_stem_for_source, file_name_str, guess_mime_label,
    is_image_ext, next_free_archive_path, path_size_hint, pref_to_ui_format, ui_to_compress_format,
};

const QUICK_LOOK_MAX_BYTES: usize = 16 * 1024 * 1024;

impl ArchiveWindowController {
    pub fn open_compress_wizard(&mut self, sources: Vec<PathBuf>) {
        let preview_items: Vec<WizardSourceItem> = sources
            .iter()
            .map(|p| WizardSourceItem {
                path: p.to_string_lossy().into_owned(),
                name: file_name_str(p),
                is_dir: p.is_dir(),
                size_bytes: path_size_hint(p),
            })
            .collect();
        let total_bytes: u64 = preview_items.iter().map(|i| i.size_bytes).sum();
        let out_dir = sources
            .first()
            .and_then(|p| p.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                shell_win32::known_user_dir("Downloads")
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| r"C:\".to_owned())
            });
        let base_name = if sources.len() == 1 {
            default_archive_stem_for_source(&sources[0])
        } else {
            "Archive".to_owned()
        };
        let source_strs: Vec<String> = preview_items.iter().map(|i| i.path.clone()).collect();
        let fmt = pref_to_ui_format(self.prefs.default_create_format);
        let level = self.prefs.default_compress_level.min(4) as u8;
        let enc_names = self.prefs.sevenz_encrypt_headers;
        let excl_junk = self.prefs.exclude_os_junk_files;
        let excl_dev = self.prefs.exclude_dev_build_dirs;

        self.wizard_handle.update(move |state, _| {
            state.wizard.source_paths = source_strs;
            state.wizard.preview_items = preview_items;
            state.wizard.source_total_bytes = total_bytes;
            state.wizard.output_name = rune::TextEdit::new(base_name);
            state.wizard.output_dir = out_dir;
            state.wizard.format = fmt;
            state.wizard.level = level;
            state.wizard.password = rune::TextEdit::default();
            state.wizard.show_password = false;
            state.wizard.encrypt_names = enc_names;
            state.wizard.exclude_junk = excl_junk;
            state.wizard.exclude_dev = excl_dev;
            state.wizard.advanced_open = false;
        });
        self.resize_wizard_window(false);
        self.show_wizard_window();
    }

    /// Starts an extraction job configured from the Explorer right-side Smart Extract drawer,
    /// streaming live progress directly back into `state.extract_panel`.
    pub fn start_extract_from_panel(
        &mut self,
        archive: PathBuf,
        panel: &ExtractPanelState,
        codepage: Codepage,
        selected_entries: Option<Vec<String>>,
    ) {
        let dest_parent = if panel.dest_dir.trim().is_empty() {
            archive
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        } else {
            PathBuf::from(panel.dest_dir.trim())
        };
        let mode = match panel.mode {
            ExtractModeOption::Smart => ExtractMode::Smart,
            ExtractModeOption::Subfolder => ExtractMode::Subfolder,
            ExtractModeOption::Here => ExtractMode::Here,
        };
        let conflict_policy = ConflictPolicy::from_pref_index(panel.conflict.to_pref());
        let inspected = match self.probe_index_with_vault(&archive) {
            Ok(index) => Some(index),
            Err(ArchiveError::PasswordRequired | ArchiveError::WrongPassword) => {
                let options = ExtractOptions {
                    mode,
                    dest_parent,
                    conflict_policy,
                    codepage,
                    password: None,
                    selected_entries,
                    strip_prefix: None,
                    ignore_os_junk: self.prefs.exclude_os_junk_files,
                    zip_bomb_guard: self.prefs.zip_bomb_guard,
                    inherit_motw_zone: self.prefs.inherit_motw_zone,
                    external_7z_path: self.prefs.external_7z_path.as_ref().map(PathBuf::from),
                };
                self.prompt_password(
                    PendingPasswordOp::Extract {
                        archive,
                        options,
                        show_hud: false,
                    },
                    false,
                );
                return;
            }
            Err(_) if self.prefs.zip_bomb_guard => {
                self.open_archive(archive, None);
                return;
            }
            Err(_) => None,
        };
        if self.prefs.zip_bomb_guard
            && let Some(idx) = inspected
            && let Err(alert) = check_zip_bomb(&idx, &dest_parent)
        {
            self.pending_bomb_archive = Some(archive.clone());
            let name = file_name_str(&archive);
            let uncomp = format_bytes(alert.estimated_uncompressed_bytes);
            let packed = format_bytes(alert.compressed_bytes);
            let ratio = format!("{:.1} : 1", alert.expansion_ratio);
            let reason = alert.reason;
            self.archive_handle.update(move |state, _| {
                state.dialog = ArchiveDialogState::ZipBombAlert {
                    archive_name: name,
                    uncompressed_label: uncomp,
                    packed_label: packed,
                    ratio_label: ratio,
                    reason,
                };
            });
            return;
        }
        let password = self.tab_passwords.get(&archive).cloned();
        let out_dir_str = dest_parent.to_string_lossy().into_owned();
        let options = ExtractOptions {
            mode,
            dest_parent,
            conflict_policy,
            codepage,
            password,
            selected_entries,
            strip_prefix: None,
            ignore_os_junk: self.prefs.exclude_os_junk_files,
            zip_bomb_guard: self.prefs.zip_bomb_guard,
            inherit_motw_zone: self.prefs.inherit_motw_zone,
            external_7z_path: self.prefs.external_7z_path.as_ref().map(PathBuf::from),
        };
        let task_id = enqueue_extract(self.queue(), archive, options);
        self.active_panel_task_id = Some(task_id);
        self.panel_open_after_extract = panel.open_after;
        self.archive_handle.update(move |state, _| {
            state.extract_panel.active_task_id = Some(task_id);
            state.extract_panel.progress = 0.0;
            state.extract_panel.status = Some(ProgressHudStatus::Running);
            state.extract_panel.output_dir = out_dir_str;
            state.extract_panel.error_message = None;
        });
    }

    fn probe_index_with_vault(
        &mut self,
        archive: &Path,
    ) -> Result<Arc<shell_archive::ArchiveIndex>, ArchiveError> {
        let mut open_probe = self.archive_index(archive);
        if matches!(
            open_probe,
            Err(ArchiveError::PasswordRequired | ArchiveError::WrongPassword)
        ) && !self.tab_passwords.contains_key(archive)
            && self.prefs.auto_try_saved_passwords
        {
            let ext7z = self.prefs.external_7z_path.as_deref().map(Path::new);
            for secret in self.vault.auto_try_secrets() {
                if let Ok(idx) =
                    open_archive_with_external(archive, Some(&secret), self.locale.code(), ext7z)
                {
                    self.tab_passwords.insert(archive.to_path_buf(), secret);
                    open_probe = Ok(Arc::new(idx));
                    break;
                }
            }
        }
        open_probe
    }

    pub fn start_extract(
        &mut self,
        archive: PathBuf,
        mode: ExtractMode,
        dest: Option<PathBuf>,
        selected_entries: Option<Vec<String>>,
        show_hud: bool,
    ) {
        let dest_parent = dest.unwrap_or_else(|| {
            archive
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        });
        let cached_index = match self.probe_index_with_vault(&archive) {
            Ok(idx) => Some(idx),
            Err(ArchiveError::PasswordRequired | ArchiveError::WrongPassword) => {
                let options = ExtractOptions {
                    mode,
                    dest_parent,
                    conflict_policy: ConflictPolicy::from_pref_index(
                        self.prefs.default_conflict_policy,
                    ),
                    codepage: Codepage::from_pref_index(self.prefs.default_codepage),
                    password: None,
                    selected_entries,
                    strip_prefix: None,
                    ignore_os_junk: self.prefs.exclude_os_junk_files,
                    zip_bomb_guard: self.prefs.zip_bomb_guard,
                    inherit_motw_zone: self.prefs.inherit_motw_zone,
                    external_7z_path: self.prefs.external_7z_path.as_ref().map(PathBuf::from),
                };
                self.prompt_password(
                    PendingPasswordOp::Extract {
                        archive,
                        options,
                        show_hud,
                    },
                    false,
                );
                return;
            }
            Err(_) => None,
        };
        if self.prefs.zip_bomb_guard
            && let Some(ref idx) = cached_index
            && let Err(alert) = check_zip_bomb(idx, &dest_parent)
        {
            self.pending_bomb_archive = Some(archive.clone());
            let name = file_name_str(&archive);
            let uncomp = format_bytes(alert.estimated_uncompressed_bytes);
            let packed = format_bytes(alert.compressed_bytes);
            let ratio = format!("{:.1} : 1", alert.expansion_ratio);
            let reason = alert.reason;
            self.archive_handle.update(move |state, _| {
                state.dialog = ArchiveDialogState::ZipBombAlert {
                    archive_name: name,
                    uncompressed_label: uncomp,
                    packed_label: packed,
                    ratio_label: ratio,
                    reason,
                };
            });
            self.show_archive_window();
            return;
        }
        let codepage = cached_index
            .as_ref()
            .map(|i| i.active_codepage)
            .unwrap_or_else(|| Codepage::from_pref_index(self.prefs.default_codepage));
        let password = self.tab_passwords.get(&archive).cloned();
        let options = ExtractOptions {
            mode,
            dest_parent,
            conflict_policy: ConflictPolicy::from_pref_index(self.prefs.default_conflict_policy),
            codepage,
            password,
            selected_entries,
            strip_prefix: None,
            ignore_os_junk: self.prefs.exclude_os_junk_files,
            zip_bomb_guard: self.prefs.zip_bomb_guard,
            inherit_motw_zone: self.prefs.inherit_motw_zone,
            external_7z_path: self.prefs.external_7z_path.as_ref().map(PathBuf::from),
        };
        let task_id = enqueue_extract(self.queue(), archive.clone(), options);
        if show_hud {
            self.active_hud_task_id = Some(task_id);
            self.hud_status = ProgressHudStatus::Running;
            let title = if self.locale.is_chinese() {
                "智能解压中…".to_owned()
            } else {
                "Extracting…".to_owned()
            };
            let name = file_name_str(&archive);
            self.hud_handle.update(move |hud, _| {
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
            self.show_hud_window();
        }
    }

    pub fn start_quick_compress(&mut self, sources: Vec<PathBuf>, use_7z: bool) {
        if sources.is_empty() {
            return;
        }
        let format = if use_7z {
            CompressFormat::SevenZ
        } else {
            CompressFormat::Zip
        };
        let ext = format.to_archive_format().canonical_ext();
        let parent = sources[0]
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let stem = default_archive_stem_for_source(&sources[0]);
        let output_path = next_free_archive_path(&parent, &stem, ext);
        let spec = CompressSpec {
            sources,
            output_path,
            format,
            level: CompressLevel::from_u32(self.prefs.default_compress_level),
            encryption: None,
            split: SplitPreset::None,
            exclude_os_junk: self.prefs.exclude_os_junk_files,
            exclude_dev_build_dirs: self.prefs.exclude_dev_build_dirs,
            comment: None,
            flatten_roots: false,
        };
        self.enqueue_compress_job(spec, true);
    }

    pub fn enqueue_compress_job(&mut self, spec: CompressSpec, show_hud: bool) {
        let name = file_name_str(&spec.output_path);
        let out_dir = spec
            .output_path
            .parent()
            .unwrap_or(&spec.output_path)
            .to_string_lossy()
            .into_owned();
        let task_id = enqueue_compress(self.queue(), spec);
        if show_hud {
            self.active_hud_task_id = Some(task_id);
            self.hud_status = ProgressHudStatus::Running;
            let title = if self.locale.is_chinese() {
                "正在压缩…".to_owned()
            } else {
                "Compressing…".to_owned()
            };
            self.hud_handle.update(move |hud, _| {
                hud.task_id = task_id;
                hud.kind = ProgressHudKind::Compress;
                hud.operation_title = title;
                hud.archive_name = name;
                hud.current_file.clear();
                hud.speed_label.clear();
                hud.eta_label.clear();
                hud.processed_items = 0;
                hud.total_items = 0;
                hud.processed_bytes_label.clear();
                hud.output_dir = out_dir;
                hud.progress = 0.0;
                hud.status = ProgressHudStatus::Running;
                hud.error_message = None;
            });
            self.show_hud_window();
        }
    }

    pub fn start_test_archive(&mut self, archive: PathBuf, self_weak: &Weak<Mutex<Self>>) {
        let handle = self.archive_handle.clone();
        let password = self.tab_passwords.get(&archive).cloned();
        let ext7z = self.prefs.external_7z_path.as_ref().map(PathBuf::from);
        let name = file_name_str(&archive);
        let weak = Weak::clone(self_weak);
        self.show_archive_window();
        let _ = std::thread::Builder::new()
            .name("nanoarchive-test".into())
            .spawn(move || {
                let cancel = CancelToken::new();
                let pause = PauseFlag::new();
                let mut reporter = ProgressReporter::noop(TaskKind::Test);
                let result = run_test(
                    &archive,
                    password.as_deref(),
                    ext7z.as_deref(),
                    &cancel,
                    &pause,
                    &mut reporter,
                );
                match result {
                    Err(ArchiveError::PasswordRequired | ArchiveError::WrongPassword) => {
                        let wrong = matches!(result, Err(ArchiveError::WrongPassword));
                        if let Some(arc) = weak.upgrade()
                            && let Ok(mut ctrl) = arc.lock()
                        {
                            ctrl.prompt_password(PendingPasswordOp::Test(archive), wrong);
                        }
                    }
                    Ok(report) => {
                        let dialog = ArchiveDialogState::TestReport {
                            archive_name: name,
                            passed: report.is_ok(),
                            checked_entries: report.tested_files,
                            total_bytes_label: format_bytes(report.total_bytes_verified),
                            corrupted_items: report
                                .issues
                                .into_iter()
                                .map(|i| format!("{}: {}", i.entry_path, i.reason))
                                .collect(),
                            elapsed_ms: report.elapsed_ms,
                        };
                        handle.update(move |state, _| state.dialog = dialog);
                    }
                    Err(err) => {
                        let dialog = ArchiveDialogState::TestReport {
                            archive_name: name,
                            passed: false,
                            checked_entries: 0,
                            total_bytes_label: "0 B".into(),
                            corrupted_items: vec![err.to_string()],
                            elapsed_ms: 0,
                        };
                        handle.update(move |state, _| state.dialog = dialog);
                    }
                }
            });
    }

    pub(super) fn prompt_password(&mut self, op: PendingPasswordOp, wrong: bool) {
        let name = match &op {
            PendingPasswordOp::OpenArchive(p)
            | PendingPasswordOp::Extract { archive: p, .. }
            | PendingPasswordOp::Test(p) => file_name_str(p),
        };
        self.pending_password = Some(op);
        let err_msg = wrong.then(|| {
            if self.locale.is_chinese() {
                "密码不正确，请重试。".to_owned()
            } else {
                "Incorrect password. Please try again.".to_owned()
            }
        });
        self.archive_handle.update(move |state, _| {
            state.dialog_password_edit = rune::TextEdit::default();
            state.dialog = ArchiveDialogState::PasswordPrompt {
                archive_name: name,
                error: err_msg,
            };
        });
        self.show_archive_window();
    }

    pub fn start_quick_look(&self, archive_path: PathBuf, entry_path: String, cp: Codepage) {
        let handle = self.archive_handle.clone();
        let password = self.tab_passwords.get(&archive_path).cloned();
        let entry_name = entry_path.rsplit('/').next().unwrap_or(&entry_path).to_owned();
        let is_image = is_image_ext(&entry_name);
        let _ = std::thread::Builder::new()
            .name("nanoarchive-quicklook".into())
            .spawn(move || {
                let res = read_entry_bytes(
                    &archive_path,
                    &entry_path,
                    cp,
                    password.as_deref(),
                    QUICK_LOOK_MAX_BYTES,
                );
                let dialog = match res {
                    Ok(bytes) => {
                        let truncated = bytes.len() >= QUICK_LOOK_MAX_BYTES;
                        let size_label = format_bytes(bytes.len() as u64);
                        let mime_label = guess_mime_label(&entry_name).to_owned();
                        let text_preview = build_quick_look_preview(&bytes, is_image);
                        ArchiveDialogState::QuickLook {
                            entry_name,
                            entry_path,
                            size_label,
                            mime_label,
                            text_preview,
                            is_image,
                            truncated,
                        }
                    }
                    Err(err) => ArchiveDialogState::QuickLook {
                        entry_name,
                        entry_path,
                        size_label: "0 B".into(),
                        mime_label: "Error".into(),
                        text_preview: err.to_string(),
                        is_image: false,
                        truncated: false,
                    },
                };
                handle.update(move |state, _| state.dialog = dialog);
            });
    }

    pub fn enqueue_edit_ops(
        &mut self,
        archive: PathBuf,
        ops: Vec<EditOperation>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let _ = self.enqueue_edit_ops_with_temp_cleanup(archive, ops, None, self_weak);
    }

    pub fn enqueue_edit_ops_with_temp_cleanup(
        &mut self,
        archive: PathBuf,
        ops: Vec<EditOperation>,
        cleanup_temp_path: Option<PathBuf>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> u64 {
        let password = self.tab_passwords.get(&archive).cloned();
        let archive_reload = archive.clone();
        let weak = Weak::clone(self_weak);
        let task_id = enqueue_edit(self.queue(), archive, ops, password);
        let queue = Arc::clone(self.queue());
        let _ = std::thread::Builder::new()
            .name("nanoarchive-edit-reload".into())
            .spawn(move || {
                let completed = queue
                    .wait_task(task_id)
                    .is_some_and(|snap| snap.state == TaskState::Completed);
                if let Some(arc) = weak.upgrade()
                    && let Ok(mut ctrl) = arc.lock()
                {
                    if let Some(temp) = cleanup_temp_path {
                        ctrl.temp_edit.cleanup_session(&temp);
                    }
                    if completed {
                        ctrl.open_archive(archive_reload, None);
                    }
                }
            });
        task_id
    }

    pub fn enqueue_convert_batch(&mut self, sources: Vec<PathBuf>, target: ArchiveFormatPreset) {
        let format = ui_to_compress_format(target);
        let ext = format.to_archive_format().canonical_ext();
        let codepage = Codepage::from_pref_index(self.prefs.default_codepage);
        for src in sources {
            let parent = src
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            let stem = strip_archive_stem(&src);
            let out = next_free_archive_path(&parent, &stem, ext);
            let spec = CompressSpec {
                sources: Vec::new(),
                output_path: out,
                format,
                level: CompressLevel::from_u32(self.prefs.default_compress_level),
                encryption: None,
                split: SplitPreset::None,
                exclude_os_junk: self.prefs.exclude_os_junk_files,
                exclude_dev_build_dirs: self.prefs.exclude_dev_build_dirs,
                comment: None,
                flatten_roots: false,
            };
            let pw = self.tab_passwords.get(&src).cloned();
            let _ = enqueue_convert(self.queue(), src, spec, pw, codepage);
        }
        self.archive_handle.update(|state, _| {
            state.mode = ArchiveWindowMode::Hub;
            state.hub_tab = ArchiveHubTab::Queue;
        });
    }
}
