//! Reactive UI state container and deterministic sample state builder for NanoFiles.

use std::sync::Arc;

use rune::TextEdit;

use crate::UiLocale;
use crate::i18n::files::files_strings;

use super::model::{
    FilesAction, FilesColumnPreview, FilesContextMenuState, FilesCustomSidebarGroup,
    FilesDialogState, FilesInternalDrag, FilesMarqueeState, FilesNewTemplateItem, FilesPaneState,
    FilesQuickLookState, FilesShelfItem, FilesSidebarEntry, FilesSortDir, FilesSortField,
    FilesTabState, FilesToolbarMenu, FilesTransferStatus, FilesViewMode,
};

/// Returns the default set of localized "New" file templates for the command bar dropdown.
pub fn default_new_file_templates(locale: UiLocale) -> Vec<FilesNewTemplateItem> {
    let s = files_strings(locale);
    vec![
        FilesNewTemplateItem {
            label: s.tpl_text_doc.to_owned(),
            extension: "txt".to_owned(),
        },
        FilesNewTemplateItem {
            label: s.tpl_markdown_doc.to_owned(),
            extension: "md".to_owned(),
        },
        FilesNewTemplateItem {
            label: s.tpl_json_file.to_owned(),
            extension: "json".to_owned(),
        },
        FilesNewTemplateItem {
            label: s.tpl_powershell_script.to_owned(),
            extension: "ps1".to_owned(),
        },
    ]
}

pub type WindowDrop = Arc<dyn Fn((i32, i32), &[String], bool) -> bool + Send + Sync>;
pub type DragGhostBuilder =
    Arc<dyn Fn(&str, usize, bool, bool, f32) -> Option<rune::DragImage> + Send + Sync>;

/// Top-level pure UI state for a NanoFiles window.
pub struct NanoFilesState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub tiled_sidebar: bool,
    pub window_active: bool,
    pub option_alt_held: bool,
    pub view_mode: FilesViewMode,
    pub sort_field: FilesSortField,
    pub sort_dir: FilesSortDir,
    pub folders_first: bool,
    pub active_pane: usize,
    pub primary_pane: FilesPaneState,
    pub sidebar_width: f32,
    pub sidebar_items: Vec<FilesSidebarEntry>,
    pub show_drop_shelf: bool,
    pub show_cloud: bool,
    pub archive_enabled: bool,
    pub recent_files: Vec<super::HomeItem>,
    pub home_section: super::HomeSection,
    pub tab_bounds: std::collections::HashMap<u64, [f32; 4]>,
    pub tab_drag: Option<(u64, u64)>,
    pub on_window_drop: Option<WindowDrop>,
    pub on_build_drag_ghost: Option<DragGhostBuilder>,
    pub show_quick_access: bool,
    pub quick_access: Vec<String>,
    pub show_hidden_files: bool,
    pub show_extensions: bool,
    pub item_checkboxes: bool,
    pub sidebar_menu_point: Option<[f32; 2]>,
    pub group_hover: Option<String>,
    pub open_context_submenu: Option<&'static str>,
    pub show_bookmarks_section: bool,
    pub show_locations_section: bool,
    pub confirm_eject_disk: bool,
    pub sidebar_on_right: bool,
    pub sidebar_collapsed: bool,
    pub custom_sidebar_groups: Vec<FilesCustomSidebarGroup>,
    pub show_path_bar: bool,
    pub path_bar_editing: bool,
    pub path_bar_edit: TextEdit,
    pub new_file_templates: Vec<FilesNewTemplateItem>,
    pub compact_rows: bool,
    pub search_query: String,
    pub search_edit: TextEdit,
    pub search_active: bool,
    pub shelf_items: Vec<FilesShelfItem>,
    pub shelf_drag_hover: bool,
    pub drop_bounds: super::FilesDropBounds,
    pub content_viewport_rect: rune::Live<[f32; 4]>,
    pub marquee: Option<FilesMarqueeState>,
    pub marquee_base_ids: Vec<String>,
    pub internal_drag: Option<FilesInternalDrag>,
    pub outbound_drag_paths: Vec<String>,
    pub cut_paths: Vec<String>,
    pub transfers: Vec<FilesTransferStatus>,
    pub show_transfer_popover: bool,
    pub quick_look: FilesQuickLookState,
    pub context_menu: FilesContextMenuState,
    pub dialog: FilesDialogState,
    pub inline_rename_path: Option<String>,
    pub inline_rename_draft: String,
    pub inline_rename_edit: TextEdit,
    pub new_folder_edit: TextEdit,
    pub sidebar_group_edit: TextEdit,
    pub batch_prefix_edit: TextEdit,
    pub batch_suffix_edit: TextEdit,
    pub batch_find_edit: TextEdit,
    pub batch_replace_edit: TextEdit,
    pub open_toolbar_menu: Option<FilesToolbarMenu>,
    pub inspector_visible: bool,
    pub viewport_height: f32,
    pub on_action: Option<Arc<dyn Fn(FilesAction) + Send + Sync>>,
}

impl Default for NanoFilesState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: false,
            reduce_transparency: false,
            tiled_sidebar: false,
            window_active: true,
            option_alt_held: false,
            view_mode: FilesViewMode::List,
            sort_field: FilesSortField::Modified,
            sort_dir: FilesSortDir::Desc,
            folders_first: true,
            active_pane: 0,
            primary_pane: FilesPaneState::default(),
            sidebar_width: 214.0,
            sidebar_items: Vec::new(),
            show_drop_shelf: true,
            show_cloud: true,
            archive_enabled: false,
            recent_files: Vec::new(),
            home_section: Default::default(),
            tab_bounds: Default::default(),
            tab_drag: None,
            on_window_drop: None,
            on_build_drag_ghost: None,
            show_quick_access: true,
            quick_access: Vec::new(),
            show_hidden_files: false,
            show_extensions: true,
            item_checkboxes: false,
            sidebar_menu_point: None,
            group_hover: None,
            open_context_submenu: None,
            show_bookmarks_section: true,
            show_locations_section: true,
            confirm_eject_disk: true,
            sidebar_on_right: false,
            sidebar_collapsed: false,
            custom_sidebar_groups: Vec::new(),
            show_path_bar: true,
            path_bar_editing: false,
            path_bar_edit: TextEdit::default(),
            new_file_templates: default_new_file_templates(UiLocale::ZhCn),
            compact_rows: false,
            search_query: String::new(),
            search_edit: TextEdit::default(),
            search_active: false,
            shelf_items: Vec::new(),
            shelf_drag_hover: false,
            drop_bounds: super::FilesDropBounds::default(),
            content_viewport_rect: rune::Live::new([0.0; 4]),
            marquee: None,
            marquee_base_ids: Vec::new(),
            internal_drag: None,
            outbound_drag_paths: Vec::new(),
            cut_paths: Vec::new(),
            transfers: Vec::new(),
            show_transfer_popover: false,
            quick_look: FilesQuickLookState::default(),
            context_menu: FilesContextMenuState::default(),
            dialog: FilesDialogState::None,
            inline_rename_path: None,
            inline_rename_draft: String::new(),
            inline_rename_edit: TextEdit::default(),
            new_folder_edit: TextEdit::default(),
            sidebar_group_edit: TextEdit::default(),
            batch_prefix_edit: TextEdit::default(),
            batch_suffix_edit: TextEdit::default(),
            batch_find_edit: TextEdit::default(),
            batch_replace_edit: TextEdit::default(),
            open_toolbar_menu: None,
            inspector_visible: false,
            viewport_height: 540.0,
            on_action: None,
        }
    }
}

impl NanoFilesState {
    /// Emits a semantic [`FilesAction`] to the registered host callback (if any).
    pub fn dispatch(&self, action: FilesAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }

    pub fn pane(&self, _index: usize) -> &FilesPaneState {
        &self.primary_pane
    }

    pub fn pane_mut(&mut self, _index: usize) -> &mut FilesPaneState {
        &mut self.primary_pane
    }

    /// Returns the active tab of the currently focused pane.
    pub fn active_tab(&self) -> Option<&FilesTabState> {
        self.pane(self.active_pane).current_tab()
    }

    /// Returns a mutable reference to the active tab of the currently focused pane.
    pub fn active_tab_mut(&mut self) -> Option<&mut FilesTabState> {
        let idx = self.active_pane;
        self.pane_mut(idx).current_tab_mut()
    }

    /// Match the dragged or right-clicked set in one pass, including expanded rows.
    pub(super) fn are_folders(&self, paths: &[String]) -> bool {
        if paths.is_empty() {
            return false;
        }
        let mut remaining: std::collections::HashSet<_> = paths.iter().collect();
        for item in &self.shelf_items {
            if item.is_dir { remaining.remove(&item.path); }
        }
        if let Some(tab) = self.active_tab().filter(|tab| !tab.is_archive_view) {
            for entry in &tab.entries {
                if entry.is_dir && remaining.remove(&entry.path) && remaining.is_empty() {
                    return true;
                }
            }
        }
        remaining.is_empty()
    }

    /// Effective sidebar width in DIPs (`0.0` when collapsed).
    #[inline]
    pub fn effective_sidebar_width(&self) -> f32 {
        if self.sidebar_collapsed {
            0.0
        } else {
            self.sidebar_width
        }
    }

    /// Returns `true` when the sidebar sits on the right edge and is expanded, hosting the top-right
    /// window caption controls inside its top inset.
    #[inline]
    pub fn sidebar_hosts_win_controls(&self) -> bool {
        self.sidebar_on_right && !self.sidebar_collapsed
    }

    /// Closes transient popovers and dropdown menus.
    pub fn dismiss_popups(&mut self) {
        self.context_menu.open = false;
        self.sidebar_menu_point = None;
        self.open_context_submenu = None;
        self.open_toolbar_menu = None;
        self.show_transfer_popover = false;
    }

    /// Returns a preview model for the currently selected item in the active tab (for inspector
    /// or trailing Miller column preview).
    pub fn selected_preview(&self) -> Option<FilesColumnPreview> {
        let tab = self.active_tab()?;
        if let Some(preview) = &tab.column_preview {
            return Some(preview.clone());
        }
        let selected_id = tab.selected_ids.first()?;
        let entry = tab.entries.iter().find(|e| &e.id == selected_id)?;
        Some(FilesColumnPreview {
            title: entry.display_name.clone(),
            path: entry.path.clone(),
            kind_label: entry.kind_label.clone(),
            size_label: entry.size_label.clone(),
            modified_label: entry.modified_label.clone(),
            icon_kind: entry.icon_kind,
            thumbnail: entry.thumbnail.clone(),
            detail_note: None,
        })
    }

    /// Syncs `TextEdit` draft buffers when opening a dialog programmatically.
    pub fn sync_dialog_edits(&mut self) {
        match &self.dialog {
            FilesDialogState::NewFolder { name } => {
                self.new_folder_edit = TextEdit::new(name.clone());
            }
            FilesDialogState::AddSidebarGroup { name, .. } => {
                self.sidebar_group_edit = TextEdit::new(name.clone());
            }
            FilesDialogState::BatchRename {
                prefix,
                suffix,
                find,
                replace,
                ..
            } => {
                self.batch_prefix_edit = TextEdit::new(prefix.clone());
                self.batch_suffix_edit = TextEdit::new(suffix.clone());
                self.batch_find_edit = TextEdit::new(find.clone());
                self.batch_replace_edit = TextEdit::new(replace.clone());
            }
            _ => {}
        }
    }
}
