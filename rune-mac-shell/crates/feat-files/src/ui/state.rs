//! Reactive UI state container and deterministic sample state builder for NanoFiles.

use std::sync::Arc;

use rune::TextEdit;

use shell_ui::UiLocale;
use shell_ui::i18n::files::files_strings;

use super::compare_view::FolderCompareView;
use super::content_photos::clamp_photo_row_height;
use super::keyboard_nav::TypeAheadBuffer;
use super::model::{
    DEFAULT_MILLER_COLUMN_W_DIP, FilesAction, FilesColumnPreview, FilesContextMenuState,
    FilesCustomSidebarGroup, FilesDialogState, FilesInternalDrag, FilesMarqueeState,
    FilesNewTemplateItem, FilesPaneState, FilesQuickLookState, FilesSelectionAction,
    FilesShelfItem, FilesSidebarEntry, FilesSmartFolderItem, FilesSortDir, FilesSortField,
    FilesTabState, FilesTagDef, FilesToolbarMenu, FilesTransferStatus, FilesViewMode,
    INSPECTOR_MIN_W_DIP, MAX_MILLER_COLUMN_W_DIP, MIN_MILLER_COLUMN_W_DIP, PhotoEntryMeta,
    QuickLookPreviewKind,
};
use super::op_toasts::{AclTakeoverBannerView, OpToastItem, UacContinuationView};
use super::palette::FilesPaletteState;
use super::properties_window::PropertiesModalView;
use super::quick_look_rich::QlExifStrip;

/// Minimum Grid tile width in DIPs for continuous `Ctrl+Scroll` zoom (`QL-P2-02`).
pub const GRID_MIN_ZOOM_PX: f32 = 72.0;
/// Default Grid tile width in DIPs.
pub const GRID_DEFAULT_ZOOM_PX: f32 = 112.0;
/// Maximum Grid tile width in DIPs for continuous `Ctrl+Scroll` zoom (`QL-P2-02`).
pub const GRID_MAX_ZOOM_PX: f32 = 220.0;
/// Default Photos Wall target row height in DIPs (`QL-P2-02`).
pub const PHOTOS_DEFAULT_STATE_ROW_H: f32 = 180.0;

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
    pub smart_folders: Vec<FilesSmartFolderItem>,
    pub tag_defs: Vec<FilesTagDef>,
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
    pub sidebar_drop_hover_path: Option<String>,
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
    pub collapsed_failed_transfer_ids: Vec<u64>,
    pub verify_after_copy: bool,
    pub op_toasts: Vec<OpToastItem>,
    pub uac_continuation: Option<UacContinuationView>,
    pub acl_takeover_banner: Option<AclTakeoverBannerView>,
    pub properties_modal: Option<PropertiesModalView>,
    pub properties_expected_hash_input: TextEdit,
    pub folder_compare: Option<FolderCompareView>,
    pub custom_commands: Vec<shell_files::CustomExternalCommand>,
    pub pinned_shell_labels: Vec<String>,
    pub quick_look: FilesQuickLookState,
    /// User-dragged widths in DIPs per Miller column level (`0.0` / missing uses default).
    pub column_widths: Vec<f32>,
    /// Live inline Quick Look preview for the selected item in Columns view / inspector panel.
    pub inline_preview: Option<(String, QuickLookPreviewKind)>,
    /// Live inline EXIF summary strip paired with `inline_preview` for the selected photo.
    pub inline_exif: Option<(String, QlExifStrip)>,
    /// True after the 250ms skeleton threshold while waiting for an inline preview decode.
    pub inspector_loading: bool,
    /// Continuous Grid view tile size in DIPs (`72.0..=220.0`, default `112.0`).
    pub grid_zoom_px: f32,
    /// Photos Wall Masonry target row height in DIPs (`96.0..=320.0`, default `180.0`).
    pub photos_row_height: f32,
    /// Hydrated EXIF / dimension metadata keyed by lowercase path for Photos Wall Masonry.
    pub photo_meta: std::collections::HashMap<String, PhotoEntryMeta>,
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
    pub batch_template_edit: TextEdit,
    pub batch_start_index_edit: TextEdit,
    pub batch_zero_pad_edit: TextEdit,
    pub archive_password_edit: TextEdit,
    pub remote_name_edit: TextEdit,
    pub remote_host_edit: TextEdit,
    pub remote_port_edit: TextEdit,
    pub remote_user_edit: TextEdit,
    pub remote_password_edit: TextEdit,
    pub remote_root_edit: TextEdit,
    pub symlink_name_edit: TextEdit,
    pub symlink_target_edit: TextEdit,
    pub smart_folder_name_edit: TextEdit,
    pub palette: FilesPaletteState,
    pub type_ahead: TypeAheadBuffer,
    pub keyboard_scroll_nonce: u64,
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
            smart_folders: Vec::new(),
            tag_defs: super::fs_badges::default_ui_tag_defs(UiLocale::ZhCn),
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
            sidebar_drop_hover_path: None,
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
            collapsed_failed_transfer_ids: Vec::new(),
            verify_after_copy: false,
            op_toasts: Vec::new(),
            uac_continuation: None,
            acl_takeover_banner: None,
            properties_modal: None,
            properties_expected_hash_input: TextEdit::default(),
            folder_compare: None,
            custom_commands: Vec::new(),
            pinned_shell_labels: Vec::new(),
            quick_look: FilesQuickLookState::default(),
            column_widths: Vec::new(),
            inline_preview: None,
            inline_exif: None,
            inspector_loading: false,
            grid_zoom_px: GRID_DEFAULT_ZOOM_PX,
            photos_row_height: PHOTOS_DEFAULT_STATE_ROW_H,
            photo_meta: std::collections::HashMap::new(),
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
            batch_template_edit: TextEdit::default(),
            batch_start_index_edit: TextEdit::new("1".to_owned()),
            batch_zero_pad_edit: TextEdit::new("0".to_owned()),
            archive_password_edit: TextEdit::default(),
            remote_name_edit: TextEdit::default(),
            remote_host_edit: TextEdit::default(),
            remote_port_edit: TextEdit::new("443".to_owned()),
            remote_user_edit: TextEdit::default(),
            remote_password_edit: TextEdit::default(),
            remote_root_edit: TextEdit::new("/".to_owned()),
            symlink_name_edit: TextEdit::default(),
            symlink_target_edit: TextEdit::default(),
            smart_folder_name_edit: TextEdit::default(),
            palette: FilesPaletteState::default(),
            type_ahead: TypeAheadBuffer::new(),
            keyboard_scroll_nonce: 10_000,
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
        self.palette.close();
    }

    /// Initializes inline rename for `path`, pre-selecting the filename stem (excluding the final
    /// extension on regular files, or the full name for folders / dot-files) and clearing transient
    /// popups or drags so `Escape` and outside clicks behave predictably.
    pub fn begin_inline_rename(&mut self, path: String, is_dir: bool) {
        self.dismiss_popups();
        self.marquee = None;
        self.marquee_base_ids.clear();
        self.internal_drag = None;
        self.tab_drag = None;
        let name = path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_owned();
        let edit = Self::rename_text_edit(name.clone(), is_dir);
        self.inline_rename_path = Some(path);
        self.inline_rename_draft = name;
        self.inline_rename_edit = edit;
    }

    /// Cancels an active inline rename without modifying the filesystem.
    pub fn cancel_inline_rename(&mut self) {
        if self.inline_rename_path.take().is_some() {
            self.inline_rename_draft.clear();
            self.dispatch(FilesAction::Selection(FilesSelectionAction::CancelInlineRename));
        }
    }

    /// Ends an active inline rename (on `Enter` or focus loss / outside click), committing only
    /// when the trimmed draft is non-empty and differs from the original filename.
    pub fn finish_inline_rename(&mut self, pane_idx: usize) {
        let Some(path) = self.inline_rename_path.take() else {
            return;
        };
        let orig = path.rsplit(['\\', '/']).next().unwrap_or_default();
        let draft = self.inline_rename_edit.text.trim().to_owned();
        self.inline_rename_draft.clear();
        if !draft.is_empty() && draft != orig {
            self.dispatch(FilesAction::Selection(FilesSelectionAction::CommitInlineRename(pane_idx, path, draft)));
        } else {
            self.dispatch(FilesAction::Selection(FilesSelectionAction::CancelInlineRename));
        }
    }

    /// Computes the effective width in DIPs for Miller column `level_idx`.
    ///
    /// Single-column mode defaults to [`DEFAULT_MILLER_COLUMN_W_DIP`] (`380.0`) so long filenames
    /// remain legible while reserving at least [`INSPECTOR_MIN_W_DIP`] for the preview column.
    /// Multi-column mode shares available width cleanly until the user drags a divider.
    pub fn column_width_for(&self, level_idx: usize, level_count: usize, pane_w: f32) -> f32 {
        let count = level_count.max(1);
        let avail_for_cols = (pane_w - INSPECTOR_MIN_W_DIP).max(MIN_MILLER_COLUMN_W_DIP);
        let default_w = if count == 1 {
            DEFAULT_MILLER_COLUMN_W_DIP.min(avail_for_cols)
        } else {
            (avail_for_cols / count as f32).clamp(240.0, DEFAULT_MILLER_COLUMN_W_DIP)
        };
        let max_w = self.max_column_width_for(level_idx, count, pane_w);
        self.column_widths
            .get(level_idx)
            .copied()
            .filter(|&w| w > 0.0)
            .unwrap_or(default_w)
            .clamp(MIN_MILLER_COLUMN_W_DIP, max_w)
    }

    /// Maximum draggable width in DIPs for Miller column `level_idx` while keeping sibling
    /// columns and the trailing preview/info column visible.
    pub fn max_column_width_for(&self, level_idx: usize, level_count: usize, pane_w: f32) -> f32 {
        let count = level_count.max(1);
        let other_cols_min = count.saturating_sub(1) as f32 * MIN_MILLER_COLUMN_W_DIP;
        let other_cols_actual: f32 = (0..count)
            .filter(|&i| i != level_idx)
            .map(|i| {
                self.column_widths
                    .get(i)
                    .copied()
                    .filter(|&w| w > 0.0)
                    .unwrap_or(240.0)
            })
            .sum();
        let reserved = other_cols_actual.max(other_cols_min) + INSPECTOR_MIN_W_DIP + count as f32;
        (pane_w - reserved).clamp(MIN_MILLER_COLUMN_W_DIP, MAX_MILLER_COLUMN_W_DIP)
    }

    /// Updates the dragged width in DIPs for Miller column `level_idx`.
    pub fn set_column_width(&mut self, level_idx: usize, width: f32, max_w: f32) {
        if self.column_widths.len() <= level_idx {
            self.column_widths.resize(level_idx + 1, 0.0);
        }
        let clamped_max = max_w.clamp(MIN_MILLER_COLUMN_W_DIP, MAX_MILLER_COLUMN_W_DIP);
        self.column_widths[level_idx] = width.clamp(MIN_MILLER_COLUMN_W_DIP, clamped_max);
    }

    /// Resets Miller column `level_idx` back to its adaptive default width.
    pub fn reset_column_width(&mut self, level_idx: usize) {
        if let Some(slot) = self.column_widths.get_mut(level_idx) {
            *slot = 0.0;
        }
    }

    /// Updates the continuous Grid tile zoom width clamped to `72.0..=220.0`.
    pub fn set_grid_zoom(&mut self, zoom_px: f32) -> f32 {
        let clamped = if zoom_px.is_finite() {
            zoom_px.clamp(GRID_MIN_ZOOM_PX, GRID_MAX_ZOOM_PX)
        } else {
            GRID_DEFAULT_ZOOM_PX
        };
        self.grid_zoom_px = clamped;
        clamped
    }

    /// Updates the Photos Wall Masonry target row height clamped to `96.0..=320.0`.
    pub fn set_photos_row_height(&mut self, row_h: f32) -> f32 {
        let clamped = clamp_photo_row_height(row_h);
        self.photos_row_height = clamped;
        clamped
    }

    /// Returns a preview model for the currently selected item in the active tab (for inspector
    /// or trailing Miller column preview), merging any live inline Quick Look preview payload.
    pub fn selected_preview(&self) -> Option<FilesColumnPreview> {
        let tab = self.active_tab()?;
        let live_for = |path: &str| -> Option<QuickLookPreviewKind> {
            self.inline_preview
                .as_ref()
                .filter(|(p, _)| p.eq_ignore_ascii_case(path))
                .map(|(_, kind)| kind.clone())
        };
        let exif_for = |path: &str| -> Option<QlExifStrip> {
            self.inline_exif
                .as_ref()
                .filter(|(p, _)| p.eq_ignore_ascii_case(path))
                .map(|(_, exif)| exif.clone())
        };
        if let Some(mut preview) = tab.column_preview.clone() {
            if preview.preview_kind.is_none() {
                preview.preview_kind = live_for(&preview.path);
            }
            if preview.exif.is_none() {
                preview.exif = exif_for(&preview.path);
            }
            preview.loading = preview.loading || (self.inspector_loading && preview.preview_kind.is_none());
            return Some(preview);
        }
        let selected_id = tab.selected_ids.first()?;
        let entry = tab.entries.iter().find(|e| &e.id == selected_id)?;
        let preview_kind = live_for(&entry.path);
        let loading = self.inspector_loading && preview_kind.is_none();
        Some(FilesColumnPreview {
            title: entry.display_name.clone(),
            path: entry.path.clone(),
            kind_label: entry.kind_label.clone(),
            size_label: entry.size_label.clone(),
            modified_label: entry.modified_label.clone(),
            icon_kind: entry.icon_kind,
            thumbnail: entry.thumbnail.clone(),
            detail_note: None,
            link_target: entry.link_target.clone(),
            preview_kind,
            exif: exif_for(&entry.path),
            loading,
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
                sequence_template,
                start_index,
                zero_pad_width,
                ..
            } => {
                self.batch_prefix_edit = TextEdit::new(prefix.clone());
                self.batch_suffix_edit = TextEdit::new(suffix.clone());
                self.batch_find_edit = TextEdit::new(find.clone());
                self.batch_replace_edit = TextEdit::new(replace.clone());
                self.batch_template_edit = TextEdit::new(sequence_template.clone());
                self.batch_start_index_edit = TextEdit::new(start_index.to_string());
                self.batch_zero_pad_edit = TextEdit::new(zero_pad_width.to_string());
            }
            FilesDialogState::ArchivePassword { .. } => {
                self.archive_password_edit = TextEdit::default();
            }
            FilesDialogState::AddRemoteConnection { protocol, .. } => {
                self.remote_name_edit = TextEdit::default();
                self.remote_host_edit = TextEdit::default();
                self.remote_port_edit = TextEdit::new(protocol.default_port().to_string());
                self.remote_user_edit = TextEdit::default();
                self.remote_password_edit = TextEdit::default();
                self.remote_root_edit = TextEdit::new("/".to_owned());
            }
            FilesDialogState::CreateSymlink { .. } => {
                self.symlink_name_edit = TextEdit::default();
            }
            FilesDialogState::SaveSmartFolder { name, .. } => {
                self.smart_folder_name_edit = TextEdit::new(name.clone());
            }
            _ => {}
        }
    }

    /// Creates a [`TextEdit`] pre-selecting the filename stem (excluding the trailing extension
    /// for regular files, or the full name for directories and leading-dot files like `.gitignore`).
    pub fn rename_text_edit(name: String, is_dir: bool) -> TextEdit {
        let sel_end = if is_dir {
            name.len()
        } else {
            name.rfind('.').filter(|&dot| dot > 0).unwrap_or(name.len())
        };
        let mut edit = TextEdit::new(name);
        edit.anchor = 0;
        edit.focus = sel_end;
        edit
    }
}
