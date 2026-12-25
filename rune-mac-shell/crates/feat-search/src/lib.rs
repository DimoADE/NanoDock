#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical self-contained feature crate for NanoSearch.
//!
//! Owns the pure declarative Liquid Glass UI (`ui`), decoupled Win32/Rune host window & engine
//! coordinator (`host`), Layer 2 microkernel integration (`feature`: `ShellFeature`,
//! `SettingsContributor`, `SpotlightProvider`, `DirectorySearchService`), and re-exports the
//! lower-layer search engine (`shell_search`).

pub mod feature;
pub mod host;
mod settings_view;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    EngineIndexSource, SEARCH_FEATURE_ID, SEARCH_SETTINGS_PAGE_GENERAL, SEARCH_SETTINGS_PAGE_INDEX,
    SEARCH_SPOTLIGHT_PROVIDER_ID, SEARCH_VERB_CLEAR_CACHE, SEARCH_VERB_REBUILD_INDEX,
    SEARCH_VERB_START_INDEXING, SearchFeature, SearchHandledCommand, SearchIndexSource,
};
pub use host::{
    HeadlessSearchHostBridge, NanoFilesSearchAdapter, SearchHostBridge, SearchHostHandle,
    build_engine_config, build_search_window, copy_result_path, default_frecency_path,
    default_snapshot_path, extract_win32_hwnd, install_or_start_service_elevated,
    load_quicklook_text, open_result_path, open_terminal_at, present_window_handle,
    resolve_reveal_target, resolve_service_exe_path, reveal_result_path, submit_mta,
    trash_result_path, uninstall_service_elevated,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use host::{SEARCH_SCENES, SearchSceneEntry, apply_initial_search_scene};
pub use shell_search;
#[cfg(any(test, feature = "dev-tooling"))]
pub use ui::sample_nanosearch_state;
pub use ui::{
    DEFAULT_COLUMN_WIDTHS_DIP, HighlightSegment, NANOSEARCH_DEFAULT_HEIGHT_DIP,
    NANOSEARCH_DEFAULT_WIDTH_DIP, NANOSEARCH_FILTER_BAR_HEIGHT_DIP, NANOSEARCH_INSPECTOR_WIDTH_DIP,
    NANOSEARCH_STATUS_BAR_HEIGHT_DIP, NANOSEARCH_TABLE_HEADER_HEIGHT_DIP,
    NANOSEARCH_TOP_BAR_HEIGHT_DIP, NanoSearchBoolCallback, NanoSearchCallbacks, NanoSearchCategory,
    NanoSearchCategoryCallback, NanoSearchContextActionCallback, NanoSearchHydrateCallback,
    NanoSearchOption, NanoSearchOptionCallback, NanoSearchRowCallback, NanoSearchRowItem,
    NanoSearchSimpleCallback, NanoSearchSortCallback, NanoSearchSortColumn, NanoSearchSpan,
    NanoSearchState, NanoSearchStringCallback, NanoSearchTier, RESULT_SCROLL_KEY, SEARCH_INPUT_KEY,
    SearchContextAction, SearchContextMenuTarget, SearchStrings, format_elapsed_ms,
    format_file_size, format_thousands, handle_search_key_preview, nanosearch_view,
    nanosearch_view_with_callbacks, search_row_height_dip, search_strings,
    split_highlight_segments,
};
