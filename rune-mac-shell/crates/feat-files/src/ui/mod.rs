//! Declarative Liquid Glass UI for NanoFiles.

mod action;
mod command_bar;
mod content_columns;
mod content_grid;
mod content_list;
mod context_menu;
mod context_menu_fs;
mod dialogs;
mod dialogs_fs;
mod drag;
mod entry_icon;
mod fs_badges;
mod home;
mod inline_preview;
mod list_header;
mod marquee;
mod menus;
mod model;
mod quick_look;
#[cfg(any(test, feature = "dev-tooling"))]
mod sample;
mod sidebar;
mod state;
mod tab_bar;
mod toolbar;
mod transfers;
mod view;
mod win_controls;

#[cfg(test)]
mod columns_tests;
#[cfg(test)]
mod context_menu_tests;
#[cfg(test)]
mod rename_tests;
#[cfg(test)]
mod sidebar_drop_tests;
#[cfg(test)]
mod tests;

pub use action::{
    FilesAction, FilesDialogAction, FilesFileOpAction, FilesNavAction, FilesSelectionAction,
    FilesShelfAction, FilesTabAction, FilesViewAction, FilesWindowAction,
};
pub use content_list::list_row_height_dip;
pub use drag::{FilesDropBounds, OutboundDragSnapshot, normalize_drag_out_path};
pub use home::HOME_PATH;
pub use model::{
    DEFAULT_MILLER_COLUMN_W_DIP, FilesBreadcrumbItem, FilesCloudState, FilesColumnLevel,
    FilesColumnPreview, FilesContextCommand, FilesContextMenuState, FilesCustomSidebarGroup,
    FilesDialogState, FilesDiskUsage, FilesEntryIconKind, FilesEntryItem, FilesFilter,
    FilesInternalDrag, FilesLoadErrorBanner, FilesMarqueeState, FilesNewTemplateItem,
    FilesOpenWithApp, FilesPaneState, FilesQuickLookState, FilesRemoteProtocol, FilesShelfItem,
    FilesShellMenuEntry, FilesSidebarEntry, FilesSidebarIcon, FilesSidebarSectionKind,
    FilesSortDir, FilesSortField, FilesTabState, FilesTagColor, FilesTagDef, FilesToolbarMenu,
    FilesTransferStatus, FilesVcsStatus, FilesViewMode, HomeItem, HomeSection,
    INSPECTOR_MIN_W_DIP, MAX_MILLER_COLUMN_W_DIP, MIN_MILLER_COLUMN_W_DIP,
    NANOFILES_BOTTOM_BAR_HEIGHT_DIP, NANOFILES_COMMAND_BAR_HEIGHT_DIP, NANOFILES_DEFAULT_SIZE,
    NANOFILES_LIST_HEADER_HEIGHT_DIP, NANOFILES_MIN_SIZE, NANOFILES_OUTLINE_INDENT_DIP,
    NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP, QuickLookPreviewKind,
};
pub use state::{DragGhostBuilder, NanoFilesState, WindowDrop, default_new_file_templates};
pub use view::{files_view, handle_files_key_shortcut};
