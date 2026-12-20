//! Core data types, layout metrics, and callback contracts for the NanoSearch Liquid Glass UI.

use std::sync::Arc;

use macos_kit::icons::MacIcon;
use macos_optical::MipmapIconHandle;
use rune::Icon;

/// Default standalone NanoSearch window width in DIPs.
pub const NANOSEARCH_DEFAULT_WIDTH_DIP: f32 = 960.0;
/// Default standalone NanoSearch window height in DIPs.
pub const NANOSEARCH_DEFAULT_HEIGHT_DIP: f32 = 640.0;
/// Top Liquid Glass search bar height in DIPs.
pub const NANOSEARCH_TOP_BAR_HEIGHT_DIP: f32 = 54.0;
/// Category filter chips bar height in DIPs.
pub const NANOSEARCH_FILTER_BAR_HEIGHT_DIP: f32 = 32.0;
/// Sticky sortable column header height in DIPs.
pub const NANOSEARCH_TABLE_HEADER_HEIGHT_DIP: f32 = 28.0;
/// Bottom index health & telemetry status bar height in DIPs.
pub const NANOSEARCH_STATUS_BAR_HEIGHT_DIP: f32 = 26.0;
/// Optional right-side inspector glass panel width in DIPs.
pub const NANOSEARCH_INSPECTOR_WIDTH_DIP: f32 = 260.0;

/// Built-in file-type filter categories synchronized with the top chip bar (`Alt+1..8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum NanoSearchCategory {
    #[default]
    All,
    Folder,
    Document,
    Picture,
    Video,
    Audio,
    Archive,
    Application,
}

impl NanoSearchCategory {
    /// All 8 categories in toolbar display and `Alt+1..8` hotkey order.
    pub const ALL: [Self; 8] = [
        Self::All,
        Self::Folder,
        Self::Document,
        Self::Picture,
        Self::Video,
        Self::Audio,
        Self::Archive,
        Self::Application,
    ];

    /// 0-based index matching [`Self::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Folder => 1,
            Self::Document => 2,
            Self::Picture => 3,
            Self::Video => 4,
            Self::Audio => 5,
            Self::Archive => 6,
            Self::Application => 7,
        }
    }

    /// Maps `Alt+1..=8` hotkey slots onto a category.
    #[inline]
    pub const fn from_hotkey(slot: u8) -> Option<Self> {
        match slot {
            1 => Some(Self::All),
            2 => Some(Self::Folder),
            3 => Some(Self::Document),
            4 => Some(Self::Picture),
            5 => Some(Self::Video),
            6 => Some(Self::Audio),
            7 => Some(Self::Archive),
            8 => Some(Self::Application),
            _ => None,
        }
    }

    /// Canonical `MacIcon` vector glyph for this category chip.
    #[inline]
    pub fn icon(self) -> &'static Icon {
        match self {
            Self::All => &MacIcon::SEARCH,
            Self::Folder => &MacIcon::FOLDER,
            Self::Document => &MacIcon::DOC,
            Self::Picture => &MacIcon::PHOTO,
            Self::Video => &MacIcon::FILM,
            Self::Audio => &MacIcon::MUSIC_NOTE,
            Self::Archive => &MacIcon::ARCHIVE_BOX,
            Self::Application => &MacIcon::APP_GRID,
        }
    }

    /// Corresponding Everything/NanoSearch query macro token (empty for `All`).
    #[inline]
    pub const fn query_macro(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Folder => "folder:",
            Self::Document => "doc:",
            Self::Picture => "pic:",
            Self::Video => "video:",
            Self::Audio => "audio:",
            Self::Archive => "zip:",
            Self::Application => "exe:",
        }
    }
}

/// Active sort column for the NanoSearch result table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum NanoSearchSortColumn {
    #[default]
    Relevance,
    Name,
    Path,
    Size,
    Modified,
}

impl NanoSearchSortColumn {
    /// Default initial sort direction when switching to this column.
    #[inline]
    pub const fn default_ascending(self) -> bool {
        matches!(self, Self::Name | Self::Path)
    }
}

/// Active indexing backend tier displayed in the bottom health bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum NanoSearchTier {
    /// Tier A: Privileged `NanoSearchService` reading NTFS/ReFS MFT & USN via Named Pipe.
    #[default]
    NtfsService,
    /// Tier B: In-process elevated direct NTFS/ReFS USN engine.
    DirectUsn,
    /// Tier C: Unprivileged portable directory scanner + `notify` watcher fallback.
    PortableFallback,
}

/// Instant inline query mode toggles inside the search capsule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NanoSearchOption {
    /// Case-sensitive matching (`Aa`).
    MatchCase,
    /// Match against full path instead of filename only (`Path`).
    MatchPath,
    /// Regular expression matching (`.*`).
    UseRegex,
}

/// UTF-8 byte offset span `[start, end)` highlighting a matched substring in a filename or path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NanoSearchSpan {
    pub start: usize,
    pub end: usize,
}

impl NanoSearchSpan {
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// One materialized search hit row ready for virtualized table & inspector rendering.
#[derive(Clone, Debug)]
pub struct NanoSearchRowItem {
    pub node_id: u32,
    pub name: String,
    pub parent_path: String,
    pub full_path: String,
    pub extension: String,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub size_bytes: Option<u64>,
    pub modified_label: String,
    pub run_count: u32,
    pub name_spans: Vec<NanoSearchSpan>,
    pub path_spans: Vec<NanoSearchSpan>,
    pub icon: Option<MipmapIconHandle>,
}

/// Bound target snapshot captured when the user opens a row context menu, preventing
/// background result refreshes from silently redirecting actions to a different file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchContextMenuTarget {
    pub row_idx: usize,
    pub node_id: u32,
    pub full_path: String,
    pub is_dir: bool,
    pub rows_version: u64,
}

/// Action invoked from the NanoSearch row context menu against a bound target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchContextAction {
    Open,
    Reveal,
    CopyPath,
    OpenTerminal,
    Trash,
}

/// Callback receiving a string reference (e.g. search query updates).
pub type NanoSearchStringCallback = Arc<dyn Fn(&str) + Send + Sync>;
/// Callback receiving an inline option toggle `(option, enabled)`.
pub type NanoSearchOptionCallback = Arc<dyn Fn(NanoSearchOption, bool) + Send + Sync>;
/// Callback receiving a category selection change.
pub type NanoSearchCategoryCallback = Arc<dyn Fn(NanoSearchCategory) + Send + Sync>;
/// Callback receiving a sort change `(column, ascending)`.
pub type NanoSearchSortCallback = Arc<dyn Fn(NanoSearchSortColumn, bool) + Send + Sync>;
/// Callback receiving a row index (`0..rows.len()`).
pub type NanoSearchRowCallback = Arc<dyn Fn(usize) + Send + Sync>;
/// Callback receiving a verified context-menu action and its bound row identity.
pub type NanoSearchContextActionCallback =
    Arc<dyn Fn(SearchContextAction, SearchContextMenuTarget) + Send + Sync>;
/// Callback receiving a boolean visibility toggle (Quick Look / Inspector).
pub type NanoSearchBoolCallback = Arc<dyn Fn(bool) + Send + Sync>;
/// Callback requesting lazy metadata hydration for visible row range `(start, end)`.
pub type NanoSearchHydrateCallback = Arc<dyn Fn(usize, usize) + Send + Sync>;
/// Zero-argument host action callback.
pub type NanoSearchSimpleCallback = Arc<dyn Fn() + Send + Sync>;

/// Complete host callback bundle dispatched by [`super::nanosearch_view`].
#[derive(Clone, Default)]
pub struct NanoSearchCallbacks {
    pub on_query_change: Option<NanoSearchStringCallback>,
    pub on_toggle_option: Option<NanoSearchOptionCallback>,
    pub on_category_change: Option<NanoSearchCategoryCallback>,
    pub on_sort_change: Option<NanoSearchSortCallback>,
    pub on_select_row: Option<NanoSearchRowCallback>,
    pub on_open_row: Option<NanoSearchRowCallback>,
    pub on_reveal_row: Option<NanoSearchRowCallback>,
    pub on_copy_path: Option<NanoSearchRowCallback>,
    pub on_open_terminal: Option<NanoSearchRowCallback>,
    pub on_trash_row: Option<NanoSearchRowCallback>,
    pub on_context_action: Option<NanoSearchContextActionCallback>,
    pub on_quicklook_toggle: Option<NanoSearchBoolCallback>,
    pub on_inspector_toggle: Option<NanoSearchBoolCallback>,
    pub on_open_settings: Option<NanoSearchSimpleCallback>,
    pub on_upgrade_service: Option<NanoSearchSimpleCallback>,
    pub on_request_viewport_hydrate: Option<NanoSearchHydrateCallback>,
    /// Callback requesting lazy-loading of the next result page when scrolling near the end.
    pub on_load_more: Option<NanoSearchSimpleCallback>,
    pub on_window_close: Option<NanoSearchSimpleCallback>,
    pub on_window_minimize: Option<NanoSearchSimpleCallback>,
    pub on_window_maximize: Option<NanoSearchSimpleCallback>,
    pub on_window_drag: Option<NanoSearchSimpleCallback>,
}
