//! Pure declarative Liquid Glass UI for NanoSearch (`#![forbid(unsafe_code)]`, zero Win32).

mod context_menu;
mod filter_chips;
mod inspector;
mod model;
mod quicklook;
mod result_table;
#[cfg(any(test, feature = "dev-tooling"))]
mod sample;
mod search_bar;
mod state;
mod status_bar;
pub(crate) mod strings;
mod syntax_popover;
mod view;

#[cfg(test)]
mod tests;

pub use model::{
    NANOSEARCH_DEFAULT_HEIGHT_DIP, NANOSEARCH_DEFAULT_WIDTH_DIP, NANOSEARCH_FILTER_BAR_HEIGHT_DIP,
    NANOSEARCH_INSPECTOR_WIDTH_DIP, NANOSEARCH_STATUS_BAR_HEIGHT_DIP,
    NANOSEARCH_TABLE_HEADER_HEIGHT_DIP, NANOSEARCH_TOP_BAR_HEIGHT_DIP, NanoSearchBoolCallback,
    NanoSearchCallbacks, NanoSearchCategory, NanoSearchCategoryCallback,
    NanoSearchContextActionCallback, NanoSearchHydrateCallback, NanoSearchOption,
    NanoSearchOptionCallback, NanoSearchRowCallback, NanoSearchRowItem, NanoSearchSimpleCallback,
    NanoSearchSortCallback, NanoSearchSortColumn, NanoSearchSpan, NanoSearchStringCallback,
    NanoSearchTier, SearchContextAction, SearchContextMenuTarget,
};
pub use result_table::{RESULT_SCROLL_KEY, search_row_height_dip};
#[cfg(any(test, feature = "dev-tooling"))]
pub use sample::sample_nanosearch_state;
pub use search_bar::SEARCH_INPUT_KEY;
pub use state::{
    DEFAULT_COLUMN_WIDTHS_DIP, HighlightSegment, NanoSearchState, format_elapsed_ms,
    format_file_size, format_thousands, split_highlight_segments,
};
pub use strings::{SearchStrings, search_strings};
pub use view::{handle_search_key_preview, nanosearch_view, nanosearch_view_with_callbacks};
