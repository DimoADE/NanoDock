//! Pure declarative macOS Tahoe / Liquid Glass UI for NanoArchive.

pub mod bottom_bar;
pub mod compress_wizard;
pub mod dialogs;
pub mod entry_table;
pub mod extract_drawer;
pub mod hub;
pub mod model;
pub mod progress_hud;
#[cfg(any(test, feature = "dev-tooling"))]
pub mod sample;
pub mod state;
pub mod toolbar;
pub mod tree_sidebar;
pub mod view;

#[cfg(test)]
mod tests;

pub use compress_wizard::compress_wizard_window_view;
pub use model::{
    ARCHIVE_BOTTOM_BAR_HEIGHT_DIP, ARCHIVE_LIST_HEADER_HEIGHT_DIP, ARCHIVE_SIDEBAR_WIDTH_DIP,
    ARCHIVE_TITLEBAR_HEIGHT_DIP, ARCHIVE_TOOLBAR_HEIGHT_DIP, ARCHIVE_TREE_INDENT_DIP,
    ArchiveAction, ArchiveCodepageOption, ArchiveDialogState, ArchiveEntryKind, ArchiveEntryRow,
    ArchiveFormatPreset, ArchiveHubTab, ArchiveQueueCard, ArchiveQuickFilter, ArchiveSortDir,
    ArchiveSortField, ArchiveSplitPreset, ArchiveTabState, ArchiveTaskStatus, ArchiveToolbarMenu,
    ArchiveTreeNode, ArchiveWindowControl, ArchiveWindowMode, AssocExtChip, CompressWizardState,
    CompressWizardWindowState, ExtractConflictOption, ExtractModeOption, ExtractPanelState,
    NANOARCHIVE_DEFAULT_SIZE, NANOARCHIVE_HUD_CARD_WIDTH_DIP, NANOARCHIVE_HUD_COMPACT_HEIGHT_DIP,
    NANOARCHIVE_HUD_RADIUS_DIP, NANOARCHIVE_HUD_RUNNING_HEIGHT_DIP,
    NANOARCHIVE_HUD_SHADOW_MARGIN_DIP, NANOARCHIVE_HUD_SIZE, NANOARCHIVE_MIN_SIZE,
    NANOARCHIVE_WIZARD_EXPANDED_SIZE, NANOARCHIVE_WIZARD_MIN_SIZE, NANOARCHIVE_WIZARD_SIZE,
    ProgressHudKind, ProgressHudState, ProgressHudStatus, RecentArchiveCard, TempEditBannerState,
    VaultPasswordItem, WizardSourceItem, format_bytes, hud_card_height_dip,
    password_strength_score,
};
pub use progress_hud::progress_hud_view;
#[cfg(any(test, feature = "dev-tooling"))]
pub use sample::{
    sample_bomb_alert_state, sample_explorer_state, sample_hub_state, sample_hud_completed_state,
    sample_hud_state, sample_smart_extract_state, sample_wizard_state, sample_wizard_window_state,
};
pub use state::{NanoArchiveState, handle_archive_key_shortcut};
pub use view::archive_view;
