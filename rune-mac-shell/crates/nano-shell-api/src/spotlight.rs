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

/// Scoped in-directory search request routed through Layer 2 (e.g. from NanoFiles to `feat-search`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectorySearchRequest {
    /// Root directory path to constrain search hits within.
    pub root_dir: String,
    /// Free-text or DSL query string entered by the user.
    pub query: String,
    /// Maximum number of hits to return.
    pub max_results: usize,
    /// Whether subdirectories under `root_dir` should be searched recursively.
    pub recursive: bool,
}

impl DirectorySearchRequest {
    /// Creates a new scoped [`DirectorySearchRequest`].
    #[must_use]
    pub fn new(root_dir: impl Into<String>, query: impl Into<String>, max_results: usize) -> Self {
        Self {
            root_dir: root_dir.into(),
            query: query.into(),
            max_results,
            recursive: true,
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
}

/// Layer 2 contract for instant scoped directory search consumed by file managers without
/// directly depending on a Layer 3 search feature crate.
pub trait DirectorySearchService: Send + Sync {
    /// Returns `true` when the underlying index is ready to answer instant queries.
    fn is_index_ready(&self) -> bool;

    /// Executes a scoped directory search, returning `Ok(hits)` or `Err(FeatureError)`.
    fn search_directory(
        &self,
        req: &DirectorySearchRequest,
    ) -> Result<Vec<DirectorySearchHit>, FeatureError>;
}
