//! Declarative Liquid Glass UI for NanoFiles.

mod action;
mod command_bar;
mod compare_view;
mod content_columns;
mod content_grid;
mod content_list;
mod content_photos;
mod context_menu;
mod context_menu_fs;
mod dialogs;
mod dialogs_fs;
mod drag;
mod entry_icon;
mod fs_badges;
mod home;
mod inline_preview;
mod keyboard_nav;
mod list_header;
mod marquee;
mod menus;
mod model;
mod op_toasts;
mod palette;
mod properties_window;
mod quick_look;
mod quick_look_rich;
#[cfg(any(test, feature = "dev-tooling"))]
mod sample;
mod search_bar;
mod search_highlight;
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
pub use compare_view::{
    FolderCompareCounts, FolderCompareEvent, FolderCompareRow, FolderCompareView, FolderDiffKind,
    build_diff_kind_badge, build_folder_compare_bar, build_folder_compare_panel,
    filter_compare_rows,
};
pub use content_list::{list_row_height_dip, list_row_height_for_tab};
pub use content_photos::{
    PHOTOS_DEFAULT_GAP_DIP, PHOTOS_DEFAULT_ROW_HEIGHT_DIP, PHOTOS_MAX_ROW_HEIGHT_DIP,
    PHOTOS_MIN_ROW_HEIGHT_DIP, PhotoGroupBand, PhotoMasonryRow, PhotoMasonryTile,
    PhotoTimelineMark, PhotoWallItem, PhotosWallEvent, build_photos_wall_view,
    clamp_photo_row_height, compute_masonry_bands, compute_visible_band_range,
    photo_zoom_percent, step_photo_zoom,
};
pub use dialogs::recompute_batch_rename_preview;
pub use drag::{FilesDropBounds, OutboundDragSnapshot, normalize_drag_out_path};
pub use home::HOME_PATH;
pub use keyboard_nav::{CursorMove, FilesKeyboardNavIntent, TypeAheadBuffer};
pub use model::{
    BatchRenamePreviewRow, DEFAULT_MILLER_COLUMN_W_DIP, FilesBreadcrumbItem, FilesCloudState,
    FilesColumnLevel, FilesColumnPreview, FilesContextCommand, FilesContextMenuState,
    FilesCustomSidebarGroup, FilesDialogState, FilesDiskUsage, FilesEntryIconKind, FilesEntryItem,
    FilesFilter, FilesInternalDrag, FilesLoadErrorBanner, FilesMarqueeState, FilesNewTemplateItem,
    FilesOpenWithApp, FilesPaneState, FilesQuickLookState, FilesRemoteProtocol, FilesShelfItem,
    FilesShellMenuEntry, FilesSidebarEntry, FilesSidebarIcon, FilesSidebarSectionKind,
    FilesSmartFolderItem, FilesSortDir, FilesSortField, FilesTabState, FilesTagColor, FilesTagDef,
    FilesToolbarMenu, FilesTransferFailureItem, FilesTransferStatus, FilesVcsStatus, FilesViewMode,
    HomeItem, HomeSection, INSPECTOR_MIN_W_DIP, MAX_MILLER_COLUMN_W_DIP, MIN_MILLER_COLUMN_W_DIP,
    NANOFILES_BOTTOM_BAR_HEIGHT_DIP, NANOFILES_COMMAND_BAR_HEIGHT_DIP, NANOFILES_DEFAULT_SIZE,
    NANOFILES_LIST_HEADER_HEIGHT_DIP, NANOFILES_MIN_SIZE, NANOFILES_OUTLINE_INDENT_DIP,
    NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP, PhotoEntryMeta,
    QuickLookPreviewKind,
};
pub use quick_look_rich::{
    QL_MAX_ZOOM, QL_MIN_ZOOM, QlActionBarConfig, QlExifStrip, QlHexLine, QlHexView,
    QlHighlightedLine, QlHighlightedSpan, QlImageTransform, QlMarkdownBlock, QlOfficeDoc,
    QlOfficeSheet, QlOfficeSlide, QlPdfState, QlRichAction, QlStageCtx, QlSyntaxTokenKind,
    QlVideoPlayerState, build_exif_info_strip, build_hex_stage, build_highlighted_code_stage,
    build_markdown_stage, build_office_stage, build_pdf_stage, build_quick_look_action_bar,
    build_video_audio_stage, format_hex_bytes, format_media_timestamp,
};
pub use op_toasts::{
    AclTakeoverBannerView, AclTakeoverEvent, LockingProcessInfo, OP_TOAST_MAX_VISIBLE,
    OP_TOAST_WIDTH_DIP, OpToastEvent, OpToastItem, OpToastKind, UacContinuationEvent,
    UacContinuationView, build_acl_takeover_banner, build_op_toast_stack,
    build_uac_continuation_banner,
};
pub use palette::{
    FilesPaletteCategory, FilesPaletteEntry, FilesPaletteEvent, FilesPaletteMode,
    FilesPalettePayload, FilesPaletteState,
};
pub use properties_window::{
    HashCompareResult, PROPERTIES_MODAL_WIDTH_DIP, PropertiesAttributes,
    PropertiesExpectedHashInput, PropertiesHashAlgorithm, PropertiesHashView, PropertiesModalEvent,
    PropertiesModalView, PropertiesTargetKind, build_properties_overlay,
    build_properties_overlay_with_input, compare_hash_hex, normalize_hash_hex,
};
pub use search_bar::{
    FilesSearchBarEvent, FilesSearchBarProps, QuickFilterPreset, SearchCategoryFilter,
    SearchFilterToken, SearchScope, SearchTokenKind,
};
pub use search_highlight::build_default_palette_entries;
pub use state::{
    DragGhostBuilder, GRID_DEFAULT_ZOOM_PX, GRID_MAX_ZOOM_PX, GRID_MIN_ZOOM_PX, NanoFilesState,
    PHOTOS_DEFAULT_STATE_ROW_H, WindowDrop, default_new_file_templates,
};
pub use view::{files_view, handle_files_key_shortcut};
