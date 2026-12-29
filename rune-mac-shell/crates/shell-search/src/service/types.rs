//! Public data contracts for the high-level `SearchEngine` service API.

use std::path::PathBuf;

use crate::index::volume_index::ExcludeFilter;
use crate::usn::types::VolumeFsKind;

/// Active indexing backend tier chosen automatically at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexBackendTier {
    /// Connected to the elevated `NanoSearchService` over local Named Pipe (fastest, zero UAC).
    TierANtfsService,
    /// Process itself is elevated; reading NTFS/ReFS MFT & USN directly in-process.
    TierBDirectUsn,
    /// Non-elevated portable directory scanner + `notify` watcher fallback.
    TierCPortableFallback,
}

/// Top-level file category filter chip (synchronized with DSL type macros).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchCategory {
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

/// Sort column for search results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchSortColumn {
    #[default]
    Relevance,
    Name,
    Path,
    Size,
    Modified,
}

/// Configuration for [`crate::service::SearchEngine`].
#[derive(Debug, Clone)]
pub struct SearchEngineConfig {
    pub prefer_ntfs_service: bool,
    pub index_removable_ntfs: bool,
    pub match_pinyin_initials: bool,
    pub match_case_default: bool,
    pub match_path_default: bool,
    pub show_hidden_files: bool,
    pub track_run_frequency: bool,
    pub excluded_volumes: Vec<String>,
    pub excluded_patterns: Vec<String>,
    pub fallback_roots: Vec<String>,
    pub snapshot_path: Option<PathBuf>,
    pub frecency_path: Option<PathBuf>,
}

impl Default for SearchEngineConfig {
    fn default() -> Self {
        Self {
            prefer_ntfs_service: true,
            index_removable_ntfs: false,
            match_pinyin_initials: true,
            match_case_default: false,
            match_path_default: false,
            show_hidden_files: false,
            track_run_frequency: true,
            excluded_volumes: Vec::new(),
            excluded_patterns: ExcludeFilter::default_patterns(),
            fallback_roots: Vec::new(),
            snapshot_path: None,
            frecency_path: None,
        }
    }
}

/// Query request executed against the in-memory index.
#[derive(Debug, Clone)]
pub struct SearchQueryRequest {
    pub query: String,
    pub category: SearchCategory,
    pub match_case: bool,
    pub match_path: bool,
    pub use_regex: bool,
    pub show_hidden: bool,
    /// When `true` (default), runs bitmask-pruned fuzzy similar-results fallback if exact AST search returns 0 hits.
    pub fuzzy: bool,
    pub sort_by: SearchSortColumn,
    pub sort_asc: bool,
    pub offset: usize,
    pub limit: usize,
    pub timeout_ms: Option<u64>,
    pub parent_filter: Option<PathBuf>,
    pub max_depth: Option<usize>,
}

impl Default for SearchQueryRequest {
    fn default() -> Self {
        Self {
            query: String::new(),
            category: SearchCategory::All,
            match_case: false,
            match_path: false,
            use_regex: false,
            show_hidden: false,
            fuzzy: true,
            sort_by: SearchSortColumn::Relevance,
            sort_asc: false,
            offset: 0,
            limit: 1_000,
            timeout_ms: None,
            parent_filter: None,
            max_depth: None,
        }
    }
}

/// UTF-8 byte offset span highlighting a matched substring in a filename or path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchSpan {
    pub start: usize,
    pub end: usize,
}

/// Single materialized search hit returned by [`crate::service::SearchEngine::query`].
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub node_id: u32,
    pub name: String,
    pub parent_path: String,
    pub full_path: PathBuf,
    pub extension: String,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub size_bytes: Option<u64>,
    pub modified_epoch_secs: Option<i64>,
    pub score: i32,
    pub run_count: u32,
    pub name_spans: Vec<MatchSpan>,
    pub path_spans: Vec<MatchSpan>,
}

/// Result envelope for a single query invocation.
#[derive(Debug, Clone)]
pub struct SearchResponse {
    pub generation: u64,
    pub hits: Vec<SearchHit>,
    pub total_matched: usize,
    pub elapsed_us: u64,
    pub truncated: bool,
    pub needs_hydration: bool,
    /// True when the query exceeded `req.timeout_ms` before finishing (distinct from zero hits).
    pub timed_out: bool,
    /// True when superseded by a newer query generation before finishing.
    pub cancelled: bool,
    /// True when exact AST search yielded 0 hits and results came from fuzzy similar-results fallback.
    pub is_similar_fallback: bool,
}

/// Public alias matching `SearchEngine::query_with_request` callers.
pub type SearchQueryResponse = SearchResponse;

/// Per-volume status telemetry reported in [`IndexStatusSnapshot`].
#[derive(Debug, Clone)]
pub struct VolumeStatusEntry {
    pub mount_point: String,
    pub volume_guid: String,
    pub label: String,
    pub fs_kind: VolumeFsKind,
    pub entry_count: usize,
    pub usn_active: bool,
    pub is_scanning: bool,
}

/// Aggregate index health and telemetry snapshot for the UI status bar & Settings page.
#[derive(Debug, Clone)]
pub struct IndexStatusSnapshot {
    pub tier: IndexBackendTier,
    pub volume_count: usize,
    pub total_entries: usize,
    pub indexed_bytes_estimate: usize,
    pub is_scanning: bool,
    pub last_error: Option<String>,
    pub volumes: Vec<VolumeStatusEntry>,
}
