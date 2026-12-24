//! Pure declarative state container, filtering/sorting logic, and keyboard shortcuts for NanoArchive.

use std::cmp::Ordering;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};

use nano_i18n::UiLocale;
use rune::{Key, Mods, TextEdit};

use super::model::{
    ArchiveAction, ArchiveCodepageOption, ArchiveDialogState, ArchiveEntryKind, ArchiveEntryRow,
    ArchiveFormatPreset, ArchiveHubTab, ArchiveQueueCard, ArchiveQuickFilter, ArchiveSortDir,
    ArchiveSortField, ArchiveTabState, ArchiveTaskStatus, ArchiveToolbarMenu,
    ArchiveWindowControl, ArchiveWindowMode, AssocExtChip, CompressWizardState, ExtractPanelState,
    RecentArchiveCard, TempEditBannerState, VaultPasswordItem,
};

/// Complete pure-UI state for the standalone NanoArchive window.
pub struct NanoArchiveState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub tiled_sidebar: bool,
    pub window_active: bool,

    pub mode: ArchiveWindowMode,
    pub prev_mode: ArchiveWindowMode,
    pub hub_tab: ArchiveHubTab,
    pub sidebar_visible: bool,

    pub tabs: Vec<ArchiveTabState>,
    pub active_tab: usize,
    pub search: TextEdit,
    pub search_focus_requested: bool,
    pub open_toolbar_menu: Option<ArchiveToolbarMenu>,
    pub drag_over_active: bool,
    pub temp_edit_banner: Option<TempEditBannerState>,
    pub viewport_height: f32,

    pub recents: Vec<RecentArchiveCard>,
    pub queue: Vec<ArchiveQueueCard>,
    pub queue_parallel: bool,
    pub convert_sources: Vec<String>,
    pub convert_target: ArchiveFormatPreset,
    pub vault_items: Vec<VaultPasswordItem>,
    pub vault_new_label: TextEdit,
    pub vault_new_secret: TextEdit,
    pub assoc_chips: Vec<AssocExtChip>,

    pub wizard: CompressWizardState,
    pub extract_panel: ExtractPanelState,
    pub dialog: ArchiveDialogState,
    pub dialog_password_edit: TextEdit,
    pub dialog_password_visible: bool,
    pub dialog_remember_password: bool,
    pub inline_rename_edit: TextEdit,

    pub on_action: Option<Arc<dyn Fn(ArchiveAction) + Send + Sync>>,
    pub on_window_control: Option<Arc<dyn Fn(ArchiveWindowControl) + Send + Sync>>,
    /// Lock-free live scroll offset bits mirrored from Rune's scroll viewport so virtual slicing
    /// updates `tab.scroll_offset` without forcing per-pixel full-tree rebuilds.
    #[doc(hidden)]
    pub live_scroll_y_bits: Arc<AtomicU32>,
}

impl Default for NanoArchiveState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: false,
            reduce_transparency: false,
            reduce_motion: false,
            tiled_sidebar: false,
            window_active: true,
            mode: ArchiveWindowMode::Hub,
            prev_mode: ArchiveWindowMode::Hub,
            hub_tab: ArchiveHubTab::Workspace,
            sidebar_visible: true,
            tabs: Vec::new(),
            active_tab: 0,
            search: TextEdit::default(),
            search_focus_requested: false,
            open_toolbar_menu: None,
            drag_over_active: false,
            temp_edit_banner: None,
            viewport_height: 0.0,
            recents: Vec::new(),
            queue: Vec::new(),
            queue_parallel: false,
            convert_sources: Vec::new(),
            convert_target: ArchiveFormatPreset::SevenZ,
            vault_items: Vec::new(),
            vault_new_label: TextEdit::default(),
            vault_new_secret: TextEdit::default(),
            assoc_chips: default_assoc_chips(),
            wizard: CompressWizardState {
                format: ArchiveFormatPreset::Zip,
                level: 2,
                encrypt_names: true,
                exclude_junk: true,
                ..Default::default()
            },
            extract_panel: ExtractPanelState::default(),
            dialog: ArchiveDialogState::None,
            dialog_password_edit: TextEdit::default(),
            dialog_password_visible: false,
            dialog_remember_password: true,
            inline_rename_edit: TextEdit::default(),
            on_action: None,
            on_window_control: None,
            live_scroll_y_bits: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl NanoArchiveState {
    pub fn emit(&self, action: ArchiveAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }

    pub fn emit_window_control(&self, control: ArchiveWindowControl) {
        if let Some(cb) = &self.on_window_control {
            cb(control);
        }
    }

    pub fn active_tab(&self) -> Option<&ArchiveTabState> {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.tabs.get(idx)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut ArchiveTabState> {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.tabs.get_mut(idx)
    }

    pub fn active_task_count(&self) -> usize {
        self.queue
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    ArchiveTaskStatus::Queued
                        | ArchiveTaskStatus::Running
                        | ArchiveTaskStatus::Paused
                )
            })
            .count()
    }

    pub fn registered_assoc_count(&self) -> usize {
        self.assoc_chips.iter().filter(|c| c.registered).count()
    }

    pub fn dismiss_popups(&mut self) {
        self.open_toolbar_menu = None;
    }

    pub fn open_compress_wizard(&mut self) {
        self.dismiss_popups();
        if self.mode != ArchiveWindowMode::CompressWizard {
            self.prev_mode = self.mode;
        }
        self.mode = ArchiveWindowMode::CompressWizard;
        self.emit(ArchiveAction::OpenCompressWizard);
    }

    pub fn filter_counts(&self) -> (usize, usize, usize, usize) {
        let Some(tab) = self.active_tab() else {
            return (0, 0, 0, 0);
        };
        let (mut all, mut docs, mut images, mut enc) = (0, 0, 0, 0);
        for e in tab.entries.iter().filter(|e| !e.is_dir) {
            all += 1;
            if matches!(e.kind, ArchiveEntryKind::Document | ArchiveEntryKind::Code) {
                docs += 1;
            }
            if e.kind == ArchiveEntryKind::Image {
                images += 1;
            }
            if e.encrypted {
                enc += 1;
            }
        }
        (all, docs, images, enc)
    }

    pub fn filtered_entries(&self) -> Vec<&ArchiveEntryRow> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        let query = self.search.text.trim().to_ascii_lowercase();
        let cur_dir = tab.current_dir.trim_matches('/');
        let cur_dir_prefix = if cur_dir.is_empty() {
            String::new()
        } else {
            format!("{cur_dir}/")
        };
        let global = !query.is_empty() || tab.quick_filter != ArchiveQuickFilter::All;

        let mut rows: Vec<&ArchiveEntryRow> = tab
            .entries
            .iter()
            .filter(|e| {
                if global {
                    if !cur_dir_prefix.is_empty() && !e.full_path.starts_with(&cur_dir_prefix) {
                        return false;
                    }
                    if e.is_dir && tab.quick_filter != ArchiveQuickFilter::All {
                        return false;
                    }
                } else if e.parent_dir.trim_matches('/') != cur_dir {
                    return false;
                }
                matches_quick_filter(e, tab.quick_filter)
                    && (query.is_empty()
                        || contains_ascii_ignore_case(&e.name, &query)
                        || contains_ascii_ignore_case(&e.full_path, &query))
            })
            .collect();

        rows.sort_by(|a, b| compare_entries(a, b, tab.sort_field, tab.sort_dir));
        rows
    }

    pub fn first_selected_entry(&self) -> Option<&ArchiveEntryRow> {
        let tab = self.active_tab()?;
        let id = tab.selected_ids.first()?;
        tab.entries.iter().find(|e| &e.id == id)
    }

    pub fn select_visible_row(&mut self, index: usize, ctrl: bool, shift: bool) {
        let ids: Vec<String> = self.filtered_entries().iter().map(|e| e.id.clone()).collect();
        let Some(target) = ids.get(index).cloned() else { return };
        if let Some(tab) = self.active_tab_mut() {
            if shift && let Some(anchor) = tab.focused_index {
                tab.selected_ids = ids[anchor.min(index)..=anchor.max(index)].to_vec();
            } else if ctrl {
                if let Some(pos) = tab.selected_ids.iter().position(|id| id == &target) {
                    tab.selected_ids.remove(pos);
                } else {
                    tab.selected_ids.push(target);
                }
            } else {
                tab.selected_ids = vec![target];
            }
            tab.focused_index = Some(index);
        }
    }

    pub fn move_selection(&mut self, delta: isize) -> bool {
        let ids: Vec<String> = self.filtered_entries().iter().map(|e| e.id.clone()).collect();
        if ids.is_empty() {
            return false;
        }
        let next = match self.active_tab().and_then(|t| t.focused_index) {
            Some(cur) => (cur as isize + delta).clamp(0, (ids.len() - 1) as isize) as usize,
            None if delta < 0 => ids.len() - 1,
            None => 0,
        };
        if let Some(tab) = self.active_tab_mut() {
            tab.focused_index = Some(next);
            tab.selected_ids = vec![ids[next].clone()];
        }
        true
    }

    pub fn switch_codepage(&mut self, cp: ArchiveCodepageOption) {
        self.dismiss_popups();
        if let Some(tab) = self.active_tab_mut() {
            tab.codepage = cp;
        }
        self.emit(ArchiveAction::SwitchCodepage(cp));
    }

    pub fn toggle_sort(&mut self, field: ArchiveSortField) {
        let Some(tab) = self.active_tab_mut() else { return };
        let next_dir = if tab.sort_field == field {
            tab.sort_dir.toggled()
        } else if matches!(field, ArchiveSortField::Name) {
            ArchiveSortDir::Asc
        } else {
            ArchiveSortDir::Desc
        };
        tab.sort_field = field;
        tab.sort_dir = next_dir;
        self.emit(ArchiveAction::SetSort(field, next_dir));
    }

    pub fn select_tree_dir(&mut self, dir: String) {
        self.dismiss_popups();
        let clean = dir.trim_matches('/').to_owned();
        if let Some(tab) = self.active_tab_mut() {
            tab.current_dir = clean.clone();
            tab.selected_ids.clear();
            tab.focused_index = None;
            tab.scroll_offset = 0.0;
        }
        self.live_scroll_y_bits
            .store(0.0f32.to_bits(), AtomicOrdering::Relaxed);
        self.emit(ArchiveAction::SelectTreeDir(clean));
    }

    pub fn toggle_tree_node(&mut self, path: &str) {
        if let Some(tab) = self.active_tab_mut()
            && let Some(node) = tab.tree_nodes.iter_mut().find(|n| n.path == path)
        {
            node.expanded = !node.expanded;
        }
    }
}

/// Global keyboard shortcut handler for NanoArchive (`Ctrl+E`, `Space`, `F2`, `Delete`,
/// `Ctrl+T`, `Ctrl+F`, `Escape`, arrow navigation, `Enter`).
pub fn handle_archive_key_shortcut(state: &mut NanoArchiveState, key: &Key, mods: Mods) -> bool {
    if *key == Key::Escape {
        return handle_escape(state);
    }
    if state.dialog != ArchiveDialogState::None {
        return false;
    }
    if (mods.ctrl || mods.cmd) && !mods.alt
        && let Some(ch) = key_letter(key)
    {
        return match ch {
            'e' => { state.dismiss_popups(); state.emit(ArchiveAction::SmartExtract); true }
            't' => { state.dismiss_popups(); state.emit(ArchiveAction::TestArchive); true }
            'f' => {
                state.dismiss_popups();
                state.search_focus_requested = true;
                state.emit(ArchiveAction::FocusSearch);
                true
            }
            _ => false,
        };
    }
    if state.mode != ArchiveWindowMode::Explorer {
        return false;
    }
    match key {
        Key::Text(ch) if ch == " " => state.first_selected_entry().cloned().is_some_and(|e| {
            state.dismiss_popups();
            state.emit(ArchiveAction::QuickLook(e.full_path));
            true
        }),
        Key::Function(2) => state.first_selected_entry().cloned().is_some_and(|e| {
            state.dismiss_popups();
            state.inline_rename_edit = TextEdit::new(e.name);
            state.dialog = ArchiveDialogState::RenameEntry { entry_path: e.full_path.clone() };
            state.emit(ArchiveAction::BeginRename(e.full_path));
            true
        }),
        Key::Delete if state.active_tab().is_some_and(|t| !t.selected_ids.is_empty()) => {
            state.dismiss_popups();
            state.emit(ArchiveAction::DeleteSelected);
            true
        }
        Key::Up => state.move_selection(-1),
        Key::Down => state.move_selection(1),
        Key::Enter => state.first_selected_entry().cloned().is_some_and(|e| {
            if e.is_dir { state.select_tree_dir(e.full_path); }
            else { state.emit(ArchiveAction::OpenEntry(e.full_path)); }
            true
        }),
        _ => false,
    }
}

fn handle_escape(state: &mut NanoArchiveState) -> bool {
    if state.open_toolbar_menu.take().is_some() {
        return true;
    }
    if state.dialog != ArchiveDialogState::None {
        state.dialog = ArchiveDialogState::None;
        state.emit(ArchiveAction::DialogDismiss);
        return true;
    }
    if !state.search.text.is_empty() {
        state.search = TextEdit::default();
        state.emit(ArchiveAction::SetSearchQuery(String::new()));
        return true;
    }
    false
}

fn key_letter(key: &Key) -> Option<char> {
    match key {
        Key::Command(c) => Some(c.to_ascii_lowercase()),
        Key::Text(txt) if txt.len() == 1 => {
            let ch = txt.chars().next()?;
            Some(if ('\u{01}'..='\u{1a}').contains(&ch) {
                ((ch as u8 - 1) + b'a') as char
            } else {
                ch.to_ascii_lowercase()
            })
        }
        _ => None,
    }
}

fn matches_quick_filter(entry: &ArchiveEntryRow, filter: ArchiveQuickFilter) -> bool {
    match filter {
        ArchiveQuickFilter::All => true,
        ArchiveQuickFilter::Documents => {
            matches!(entry.kind, ArchiveEntryKind::Document | ArchiveEntryKind::Code)
        }
        ArchiveQuickFilter::Images => entry.kind == ArchiveEntryKind::Image,
        ArchiveQuickFilter::Encrypted => entry.encrypted,
    }
}

fn compare_entries(
    a: &ArchiveEntryRow,
    b: &ArchiveEntryRow,
    field: ArchiveSortField,
    dir: ArchiveSortDir,
) -> Ordering {
    if a.is_dir != b.is_dir {
        return b.is_dir.cmp(&a.is_dir);
    }
    let base = match field {
        ArchiveSortField::Name => cmp_ascii_ignore_case(&a.name, &b.name),
        ArchiveSortField::Size => a.size_bytes.cmp(&b.size_bytes),
        ArchiveSortField::Packed => a.packed_bytes.cmp(&b.packed_bytes),
        ArchiveSortField::Ratio => a.compression_ratio_pct().total_cmp(&b.compression_ratio_pct()),
        ArchiveSortField::Modified => a.modified_epoch.cmp(&b.modified_epoch),
    };
    let oriented = if dir == ArchiveSortDir::Asc { base } else { base.reverse() };
    oriented.then_with(|| cmp_ascii_ignore_case(&a.name, &b.name))
}

#[inline]
fn cmp_ascii_ignore_case(a: &str, b: &str) -> Ordering {
    for (ba, bb) in a.bytes().zip(b.bytes()) {
        let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

#[inline]
fn contains_ascii_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    let needle = needle_lower.as_bytes();
    if needle.is_empty() {
        return true;
    }
    let hay = haystack.as_bytes();
    if hay.len() < needle.len() {
        return false;
    }
    hay.windows(needle.len())
        .any(|w| w.iter().zip(needle).all(|(&a, &b)| a.to_ascii_lowercase() == b))
}

fn default_assoc_chips() -> Vec<AssocExtChip> {
    [
        (".zip", "ZIP", true, true),
        (".7z", "7-Zip", true, true),
        (".rar", "RAR", true, false),
        (".tar", "TAR", true, false),
        (".gz", "GZIP", true, false),
        (".tgz", "TAR.GZ", true, false),
        (".xz", "XZ", true, false),
        (".txz", "TAR.XZ", true, false),
        (".zst", "ZSTD", true, false),
        (".bz2", "BZIP2", false, false),
    ]
    .into_iter()
    .map(|(ext, label, registered, is_default)| AssocExtChip {
        ext: ext.to_owned(),
        label: label.to_owned(),
        registered,
        is_default,
    })
    .collect()
}
