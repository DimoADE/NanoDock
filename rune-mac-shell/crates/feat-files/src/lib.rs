#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical feature crate for NanoFiles.
//!
//! Owns the declarative Liquid Glass file manager UI (`ui`), hierarchical 8-domain
//! [`FilesAction`], decoupled multi-window/multi-tab host controller & [`FilesHostBridge`]
//! (`host`), and Layer 2 microkernel integration (`feature`: `ShellFeature`, `SettingsContributor`).

pub mod feature;
pub mod host;
mod settings_view;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    FILES_FEATURE_ID, FILES_SETTINGS_PAGE_GENERAL, FILES_VERB_CLOSE, FILES_VERB_OPEN,
    FILES_VERB_OPEN_NEW, FILES_VERB_REVEAL, FILES_VERB_TOGGLE, FilesFeature, FilesHandledCommand,
};
pub use host::{
    DirectorySearchServiceAdapter, FilesHostBridge, FilesHostHandle, FilesWindowBuildOptions,
    FilesWindowController, HeadlessFilesHostBridge, TARGET_ARCHIVE_FEATURE_ID, build_files_window,
    compute_drop_effect, default_initial_directory, extract_win32_hwnd, map_new_file_templates,
    map_sort_field, map_terminal_kind, map_view_mode, present_window_handle,
    should_route_dock_finder_to_files, should_route_radial_explorer_to_files,
    should_route_spotlight_to_files, to_engine_sort,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use host::{FILES_SCENES, FilesSceneEntry, apply_initial_scene};
pub use ui::{
    DEFAULT_MILLER_COLUMN_W_DIP, DragGhostBuilder, FilesAction, FilesBreadcrumbItem,
    FilesColumnLevel, FilesColumnPreview, FilesContextCommand, FilesContextMenuState,
    FilesCustomSidebarGroup, FilesDialogAction, FilesDialogState, FilesDiskUsage, FilesDropBounds,
    FilesEntryIconKind, FilesEntryItem, FilesFileOpAction, FilesFilter, FilesInternalDrag,
    FilesMarqueeState, FilesNavAction, FilesNewTemplateItem, FilesOpenWithApp, FilesPaneState,
    FilesQuickLookState, FilesSelectionAction, FilesShelfAction, FilesShelfItem,
    FilesShellMenuEntry, FilesSidebarEntry, FilesSidebarIcon, FilesSidebarSectionKind,
    FilesSortDir, FilesSortField, FilesTabAction, FilesTabState, FilesToolbarMenu,
    FilesTransferStatus, FilesViewAction, FilesViewMode, FilesWindowAction, HOME_PATH,
    INSPECTOR_MIN_W_DIP, MAX_MILLER_COLUMN_W_DIP, MIN_MILLER_COLUMN_W_DIP,
    NANOFILES_BOTTOM_BAR_HEIGHT_DIP, NANOFILES_COMMAND_BAR_HEIGHT_DIP, NANOFILES_DEFAULT_SIZE,
    NANOFILES_LIST_HEADER_HEIGHT_DIP, NANOFILES_MIN_SIZE, NANOFILES_OUTLINE_INDENT_DIP,
    NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP, NanoFilesState,
    OutboundDragSnapshot, QuickLookPreviewKind, WindowDrop, default_new_file_templates, files_view,
    handle_files_key_shortcut, list_row_height_dip, normalize_drag_out_path,
};
