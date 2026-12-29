//! Contract #3: [`SpotlightProvider`] search aggregation and activation contract.

use std::sync::atomic::{AtomicU64, Ordering};

use nano_i18n::UiLocale;

use crate::command::{FeatureError, FeatureRuntimeCtx};

/// Search request dispatched to all registered [`SpotlightProvider`] implementations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotlightQuery {
    pub text: String,
    pub locale: UiLocale,
    pub max_results: usize,
    /// Expected cancellation token generation; if `cancel.load(Ordering::Acquire) != generation`,
    /// the query has been superseded and must stop early.
    pub generation: u64,
}

impl SpotlightQuery {
    /// Creates a new [`SpotlightQuery`].
    #[must_use]
    pub fn new(
        text: impl Into<String>,
        locale: UiLocale,
        max_results: usize,
        generation: u64,
    ) -> Self {
        Self {
            text: text.into(),
            locale,
            max_results,
            generation,
        }
    }

    /// Returns `true` when the external atomic cancellation counter no longer matches
    /// [`Self::generation`].
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self, cancel: &AtomicU64) -> bool {
        cancel.load(Ordering::Acquire) != self.generation
    }
}

/// Semantic category badge for a [`SpotlightHit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpotlightHitKind {
    App,
    File,
    Setting,
    Command,
    Calculator,
    Web,
    Plugin,
}

/// Single ranked search hit returned by a [`SpotlightProvider`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotlightHit {
    pub provider_id: &'static str,
    pub item_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon_hint: Option<String>,
    pub kind: SpotlightHitKind,
    /// Higher score ranks first during multi-provider aggregation.
    pub score: i64,
    pub payload: String,
}

/// Microkernel contract for pluggable Spotlight search result providers.
pub trait SpotlightProvider: Send + Sync {
    /// Stable provider identifier matching [`SpotlightHit::provider_id`].
    fn provider_id(&self) -> &'static str;

    /// Evaluates `req` and returns ranked hits, periodically polling `cancel` to abort when
    /// [`SpotlightQuery::is_cancelled`] becomes `true`.
    fn query(&self, req: &SpotlightQuery, cancel: &AtomicU64) -> Vec<SpotlightHit>;

    /// Executes the primary activation action for a hit previously returned by this provider.
    fn activate(&self, hit: &SpotlightHit, ctx: &FeatureRuntimeCtx) -> Result<(), FeatureError>;
}

/// Search scope requested for a [`DirectorySearchRequest`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DirectorySearchScope {
    /// Recursive search rooted at `root_dir`.
    #[default]
    CurrentFolder,
    /// Direct children of `root_dir` only (depth 1).
    CurrentLevelOnly,
    /// Global search across all indexed drives ("This PC").
    GlobalAllDrives,
}

/// File category filter chip synchronized with Everything-style DSL type macros.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DirectorySearchCategory {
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

/// Sort column for indexed directory or global search results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DirectorySearchSort {
    #[default]
    Relevance,
    Name,
    Path,
    Size,
    Modified,
}

/// UTF-8 byte offset span highlighting a matched substring inside a hit name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DirectorySearchMatchSpan {
    pub start: usize,
    pub end: usize,
}

/// Scoped in-directory or global search request routed through Layer 2 (e.g. from NanoFiles to `feat-search`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectorySearchRequest {
    /// Root directory path to constrain search hits within (ignored for `GlobalAllDrives`).
    pub root_dir: String,
    /// Free-text or Everything-style DSL query string entered by the user.
    pub query: String,
    /// Maximum number of hits to return.
    pub max_results: usize,
    /// Whether subdirectories under `root_dir` should be searched recursively.
    pub recursive: bool,
    /// Explicit search scope (CurrentFolder / CurrentLevelOnly / GlobalAllDrives).
    pub scope: DirectorySearchScope,
    /// Optional top-level file category filter chip.
    pub category: DirectorySearchCategory,
    /// Case-sensitive matching flag.
    pub match_case: bool,
    /// Match against full path instead of filename only.
    pub match_path: bool,
    /// Interpret query as regular expression.
    pub use_regex: bool,
    /// Allow fuzzy subsequence scoring and similar-result fallback when exact matching yields zero hits.
    pub fuzzy: bool,
    /// Include hidden/system entries when `true`.
    pub show_hidden: bool,
    /// Result sort column.
    pub sort_by: DirectorySearchSort,
    /// Ascending sort direction (`false` = descending, e.g. highest relevance first).
    pub sort_asc: bool,
    /// Pagination offset into sorted results.
    pub offset: usize,
}

impl DirectorySearchRequest {
    /// Creates a new scoped [`DirectorySearchRequest`] with sensible defaults.
    #[must_use]
    pub fn new(root_dir: impl Into<String>, query: impl Into<String>, max_results: usize) -> Self {
        Self {
            root_dir: root_dir.into(),
            query: query.into(),
            max_results,
            recursive: true,
            scope: DirectorySearchScope::CurrentFolder,
            category: DirectorySearchCategory::All,
            match_case: false,
            match_path: false,
            use_regex: false,
            fuzzy: true,
            show_hidden: false,
            sort_by: DirectorySearchSort::Relevance,
            sort_asc: false,
            offset: 0,
        }
    }
}

/// Single file/folder hit returned by a [`DirectorySearchService`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectorySearchHit {
    /// Absolute path of the matched entry.
    pub path: String,
    /// Display file or folder name.
    pub name: String,
    /// `true` when the entry is a directory.
    pub is_dir: bool,
    /// File size in bytes (`0` for directories).
    pub size_bytes: u64,
    /// Last modification timestamp in Unix seconds when available.
    pub modified_unix_secs: Option<u64>,
    /// UTF-8 byte spans in `name` that matched the query for UI highlighting.
    pub match_spans: Vec<DirectorySearchMatchSpan>,
    /// `true` when returned via fuzzy/similar fallback after zero exact matches.
    pub is_similar_fallback: bool,
}

/// Aggregated subtree size for a direct child directory computed from the in-memory index (`SR-P2-01`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildDirSizeSummary {
    pub path: String,
    pub total_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
}

/// Layer 2 contract for instant scoped/global directory search and indexed folder-size aggregation
/// consumed by file managers without directly depending on a Layer 3 search feature crate.
pub trait DirectorySearchService: Send + Sync {
    /// Returns `true` when the underlying index is ready to answer instant queries.
    fn is_index_ready(&self) -> bool;

    /// Executes a scoped or global directory search, returning `Ok(hits)` or `Err(FeatureError)`.
    fn search_directory(
        &self,
        req: &DirectorySearchRequest,
    ) -> Result<Vec<DirectorySearchHit>, FeatureError>;

    /// Aggregates recursive sizes of direct child directories under `parent_dir` directly from
    /// the in-memory index with zero disk traversal. Returns `None` when `parent_dir` is unindexed.
    fn query_child_dir_sizes(&self, _parent_dir: &str) -> Option<Vec<ChildDirSizeSummary>> {
        None
    }
}
