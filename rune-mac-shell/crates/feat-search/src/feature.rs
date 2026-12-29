//! Layer 2 microkernel integration for NanoSearch: [`SearchFeature`] implementing
//! [`nano_shell_api::ShellFeature`], [`nano_shell_api::SettingsContributor`],
//! [`nano_shell_api::SpotlightProvider`], and [`nano_shell_api::DirectorySearchService`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use nano_config::{NanoSearchPreferences, ShellSettings};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, ChildDirSizeSummary, CommandHandled, DirectorySearchCategory, DirectorySearchHit,
    DirectorySearchMatchSpan, DirectorySearchRequest, DirectorySearchScope,
    DirectorySearchService, DirectorySearchSort, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsNavItem, SettingsRenderCtx,
    ShellFeature, SpotlightHit, SpotlightHitKind, SpotlightProvider, SpotlightQuery,
    WindowSurfaceKind,
};
use rune::{El, el};
use serde::{Deserialize, Serialize};
use shell_search::service::{
    IndexStatusSnapshot, SearchCategory, SearchEngine, SearchHit, SearchQueryRequest,
    SearchSortColumn,
};

use crate::host::{SearchHostHandle, open_result_path};
use crate::settings_view::{
    build_settings_nav_items, render_general_settings_page, render_index_settings_page,
};

/// Stable microkernel [`FeatureId`] identifying the NanoSearch vertical feature crate.
pub const SEARCH_FEATURE_ID: FeatureId = FeatureId::new("feat.search");

/// Stable [`SpotlightProvider::provider_id`] matching [`SEARCH_FEATURE_ID`].
pub const SEARCH_SPOTLIGHT_PROVIDER_ID: &str = "feat.search";

/// Settings page identifier for NanoSearch general preferences.
pub const SEARCH_SETTINGS_PAGE_GENERAL: &str = "search.general";

/// Settings page identifier for NanoSearch indexing & service telemetry.
pub const SEARCH_SETTINGS_PAGE_INDEX: &str = "search.index";

/// Custom command verb triggering a full index rebuild.
pub const SEARCH_VERB_REBUILD_INDEX: &str = "rebuild_index";

/// Custom command verb clearing persisted frecency and on-disk index snapshots.
pub const SEARCH_VERB_CLEAR_CACHE: &str = "clear_cache";

/// Custom command verb initiating background indexing if standby.
pub const SEARCH_VERB_START_INDEXING: &str = "start_indexing";

const DEFAULT_SPOTLIGHT_TIMEOUT_MS: u64 = 45;
const DEFAULT_DIRECTORY_TIMEOUT_MS: u64 = 150;
const DEFAULT_GLOBAL_TIMEOUT_MS: u64 = 300;
const RECURSIVE_DIR_MAX_DEPTH: usize = 64;
const SHALLOW_DIR_MAX_DEPTH: usize = 1;

/// Result envelope returned by [`SearchIndexSource::query_advanced`].
#[derive(Clone, Debug, Default)]
pub struct IndexedQueryOutput {
    pub hits: Vec<SearchHit>,
    pub is_similar_fallback: bool,
}

/// Last command handled by [`SearchFeature`], observable in diagnostics and headless unit tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchHandledCommand {
    Open { query: Option<String> },
    Close,
    Toggle { query: Option<String> },
    SyncSettings,
    RebuildIndex,
    ClearCache,
    StartIndexing,
}

/// Injectable index query source backing [`SearchFeature`]'s [`SpotlightProvider`] and
/// [`DirectorySearchService`] implementations.
///
/// Defaults to [`EngineIndexSource`] wrapping `Arc<OnceLock<Arc<SearchEngine>>>`, while allowing
/// deterministic test harnesses to inject synthetic hit sets and cancellation probes.
pub trait SearchIndexSource: Send + Sync {
    /// Returns `true` when the underlying index is initialized and populated for instant queries.
    fn is_ready(&self) -> bool;

    /// Executes a bounded Spotlight file search.
    fn query_spotlight(&self, query: &str, limit: usize, timeout_ms: u64) -> Vec<SearchHit>;

    /// Executes a directory-scoped search; returns `None` when `root` is not covered by the index.
    fn query_directory(
        &self,
        root: &Path,
        query: &str,
        max_results: usize,
        max_depth: usize,
        show_hidden: bool,
    ) -> Option<Vec<SearchHit>>;

    /// Executes a full-fidelity scoped or global [`SearchQueryRequest`] against the index.
    ///
    /// Returns `None` when a scoped `parent_filter` is not covered by the index or when the query
    /// times out / is cancelled.
    fn query_advanced(&self, req: &SearchQueryRequest) -> Option<IndexedQueryOutput> {
        let root = req.parent_filter.as_deref()?;
        let hits = self.query_directory(
            root,
            &req.query,
            req.limit,
            req.max_depth.unwrap_or(RECURSIVE_DIR_MAX_DEPTH),
            req.show_hidden,
        )?;
        Some(IndexedQueryOutput {
            hits,
            is_similar_fallback: false,
        })
    }

    /// Aggregates recursive sizes of direct child directories under `parent_dir` directly from
    /// the in-memory index with zero disk traversal (`SR-P2-01`).
    fn query_child_dir_sizes(&self, _parent_dir: &Path) -> Option<Vec<ChildDirSizeSummary>> {
        None
    }

    /// Records a file or directory activation to boost future frecency ranking.
    fn record_open(&self, path: &Path);

    /// Optional live telemetry snapshot for the Settings index page.
    fn status_snapshot(&self) -> Option<IndexStatusSnapshot> {
        None
    }
}

/// Live [`SearchIndexSource`] adapter backed by a shared `OnceLock<Arc<SearchEngine>>`.
pub struct EngineIndexSource {
    slot: Arc<OnceLock<Arc<SearchEngine>>>,
}

impl EngineIndexSource {
    /// Wraps a shared `SearchEngine` `OnceLock` slot.
    #[must_use]
    pub fn new(slot: Arc<OnceLock<Arc<SearchEngine>>>) -> Self {
        Self { slot }
    }

    /// Wraps an already initialized [`SearchEngine`].
    #[must_use]
    pub fn from_engine(engine: Arc<SearchEngine>) -> Self {
        let slot = Arc::new(OnceLock::new());
        let _ = slot.set(engine);
        Self { slot }
    }
}

impl SearchIndexSource for EngineIndexSource {
    fn is_ready(&self) -> bool {
        OnceLock::get(&self.slot).is_some_and(|eng| eng.status().total_entries > 0)
    }

    fn query_spotlight(&self, query: &str, limit: usize, timeout_ms: u64) -> Vec<SearchHit> {
        let Some(engine) = OnceLock::get(&self.slot) else {
            return Vec::new();
        };
        engine.query_spotlight(query, limit, timeout_ms).hits
    }

    fn query_directory(
        &self,
        root: &Path,
        query: &str,
        max_results: usize,
        max_depth: usize,
        show_hidden: bool,
    ) -> Option<Vec<SearchHit>> {
        let engine = OnceLock::get(&self.slot)?;
        engine.query_under_directory(root, query, max_results, max_depth, show_hidden)
    }

    fn query_advanced(&self, req: &SearchQueryRequest) -> Option<IndexedQueryOutput> {
        let engine = OnceLock::get(&self.slot)?;
        if let Some(root) = req.parent_filter.as_deref()
            && !engine.is_path_indexed(root)
        {
            return None;
        }
        let resp = engine.query(req);
        if resp.timed_out || resp.cancelled {
            return None;
        }
        Some(IndexedQueryOutput {
            hits: resp.hits,
            is_similar_fallback: resp.is_similar_fallback,
        })
    }

    fn query_child_dir_sizes(&self, parent_dir: &Path) -> Option<Vec<ChildDirSizeSummary>> {
        let engine = OnceLock::get(&self.slot)?;
        let indexed = engine.query_child_dir_sizes(parent_dir)?;
        Some(
            indexed
                .into_iter()
                .map(|item| ChildDirSizeSummary {
                    path: item.path.to_string_lossy().into_owned(),
                    total_bytes: item.total_bytes,
                    file_count: item.file_count,
                    dir_count: item.dir_count,
                })
                .collect(),
        )
    }

    fn record_open(&self, path: &Path) {
        if let Some(engine) = OnceLock::get(&self.slot) {
            engine.record_open(path);
        }
    }

    fn status_snapshot(&self) -> Option<IndexStatusSnapshot> {
        OnceLock::get(&self.slot).map(|eng| eng.status())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SpotlightFilePayload {
    path: String,
    is_dir: bool,
}

impl SpotlightFilePayload {
    fn decode(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with('{')
            && let Ok(parsed) = serde_json::from_str::<Self>(trimmed)
            && !parsed.path.trim().is_empty()
        {
            return Some(parsed);
        }
        Some(Self {
            path: trimmed.to_owned(),
            is_dir: Path::new(trimmed).is_dir(),
        })
    }
}

/// Self-contained Layer 3 microkernel feature for NanoSearch.
///
/// Implements:
/// - [`ShellFeature`] for lifecycle, command routing, settings sync, and orderly teardown;
/// - [`SettingsContributor`] for 4-locale Settings navigation & declarative page rendering;
/// - [`SpotlightProvider`] for instant file/folder search aggregation with `AtomicU64` cancellation;
/// - [`DirectorySearchService`] for Layer 2 scoped directory search consumed by file managers.
pub struct SearchFeature {
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
    host: Mutex<Option<SearchHostHandle>>,
    index_source: RwLock<Arc<dyn SearchIndexSource>>,
    latest_prefs: RwLock<NanoSearchPreferences>,
    last_command: Mutex<Option<SearchHandledCommand>>,
}

impl Default for SearchFeature {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchFeature {
    /// Creates a detached [`SearchFeature`] with an empty lazy `SearchEngine` slot.
    #[must_use]
    pub fn new() -> Self {
        let slot = Arc::new(OnceLock::new());
        Self::with_index_source(Arc::new(EngineIndexSource::new(slot)))
    }

    /// Creates a [`SearchFeature`] bound to a live [`SearchHostHandle`].
    #[must_use]
    pub fn with_host(host: SearchHostHandle) -> Self {
        let source = Arc::new(EngineIndexSource::new(host.engine_slot()));
        let prefs = host.bridge().search_preferences();
        Self {
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            host: Mutex::new(Some(host)),
            index_source: RwLock::new(source),
            latest_prefs: RwLock::new(prefs),
            last_command: Mutex::new(None),
        }
    }

    /// Creates a [`SearchFeature`] backed directly by an initialized [`SearchEngine`].
    #[must_use]
    pub fn with_engine(engine: Arc<SearchEngine>) -> Self {
        Self::with_index_source(Arc::new(EngineIndexSource::from_engine(engine)))
    }

    /// Creates a [`SearchFeature`] backed by a shared `OnceLock<Arc<SearchEngine>>` slot.
    #[must_use]
    pub fn with_engine_slot(slot: Arc<OnceLock<Arc<SearchEngine>>>) -> Self {
        Self::with_index_source(Arc::new(EngineIndexSource::new(slot)))
    }

    /// Creates a [`SearchFeature`] backed by a custom injectable [`SearchIndexSource`].
    #[must_use]
    pub fn with_index_source(source: Arc<dyn SearchIndexSource>) -> Self {
        Self {
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            host: Mutex::new(None),
            index_source: RwLock::new(source),
            latest_prefs: RwLock::new(NanoSearchPreferences::default()),
            last_command: Mutex::new(None),
        }
    }

    /// Attaches a live [`SearchHostHandle`] and switches the index source to its engine slot.
    pub fn attach_host(&self, host: SearchHostHandle) {
        let source: Arc<dyn SearchIndexSource> =
            Arc::new(EngineIndexSource::new(host.engine_slot()));
        *self
            .index_source
            .write()
            .unwrap_or_else(PoisonError::into_inner) = source;
        *self.host.lock().unwrap_or_else(PoisonError::into_inner) = Some(host);
    }

    /// Returns `true` after [`ShellFeature::init`] has completed.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Returns `true` after [`ShellFeature::shutdown`] has executed.
    #[must_use]
    pub fn is_shutdown(&self) -> bool {
        self.shutdown_called.load(Ordering::Acquire)
    }

    /// Returns a cloned snapshot of the latest synchronized [`NanoSearchPreferences`].
    #[must_use]
    pub fn latest_preferences(&self) -> NanoSearchPreferences {
        self.latest_prefs
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the most recent command consumed by [`ShellFeature::handle_command`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<SearchHandledCommand> {
        self.last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record_command(&self, record: SearchHandledCommand) {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(record);
    }

    fn host_snapshot(&self) -> Option<SearchHostHandle> {
        self.host
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn source_snapshot(&self) -> Arc<dyn SearchIndexSource> {
        Arc::clone(
            &self
                .index_source
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }
}

impl ShellFeature for SearchFeature {
    fn id(&self) -> FeatureId {
        SEARCH_FEATURE_ID
    }

    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        let prefs = ctx.settings.preferences.search.clone();
        *self
            .latest_prefs
            .write()
            .unwrap_or_else(PoisonError::into_inner) = prefs.clone();
        self.shutdown_called.store(false, Ordering::Release);
        self.initialized.store(true, Ordering::Release);
        if let Some(host) = self.host_snapshot() {
            host.apply_preferences(&prefs);
        }
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::Search { query }) => {
                self.record_command(SearchHandledCommand::Open {
                    query: query.clone(),
                });
                if let Some(host) = self.host_snapshot() {
                    host.open_window(query.clone());
                }
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::Search { .. }) => {
                self.record_command(SearchHandledCommand::Close);
                if let Some(host) = self.host_snapshot() {
                    host.hide_window();
                }
                CommandHandled::Handled
            }
            AppCommand::ToggleWindow(WindowSurfaceKind::Search { query }) => {
                self.record_command(SearchHandledCommand::Toggle {
                    query: query.clone(),
                });
                if let Some(host) = self.host_snapshot() {
                    host.toggle_window(query.clone());
                }
                CommandHandled::Handled
            }
            AppCommand::SyncSettings(settings) => {
                self.on_settings_changed(settings);
                self.record_command(SearchHandledCommand::SyncSettings);
                // Keep Ignored so downstream features also receive SyncSettings broadcasts.
                CommandHandled::Ignored
            }
            AppCommand::Custom {
                feature,
                verb,
                payload: _,
            } if *feature == SEARCH_FEATURE_ID => match verb.as_str() {
                SEARCH_VERB_REBUILD_INDEX => {
                    self.record_command(SearchHandledCommand::RebuildIndex);
                    if let Some(host) = self.host_snapshot() {
                        host.rebuild_index();
                    }
                    CommandHandled::Handled
                }
                SEARCH_VERB_CLEAR_CACHE => {
                    self.record_command(SearchHandledCommand::ClearCache);
                    if let Some(host) = self.host_snapshot() {
                        host.clear_frecency_and_snapshot();
                    }
                    CommandHandled::Handled
                }
                SEARCH_VERB_START_INDEXING => {
                    self.record_command(SearchHandledCommand::StartIndexing);
                    if let Some(host) = self.host_snapshot() {
                        host.start_indexing();
                    }
                    CommandHandled::Handled
                }
                _ => CommandHandled::Ignored,
            },
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        let prefs = settings.preferences.search.clone();
        *self
            .latest_prefs
            .write()
            .unwrap_or_else(PoisonError::into_inner) = prefs.clone();
        if let Some(host) = self.host_snapshot() {
            host.apply_preferences(&prefs);
        }
    }

    fn shutdown(&self) {
        self.shutdown_called.store(true, Ordering::Release);
        if let Some(host) = self.host_snapshot() {
            host.shutdown();
        }
    }
}

impl SpotlightProvider for SearchFeature {
    fn provider_id(&self) -> &'static str {
        SEARCH_SPOTLIGHT_PROVIDER_ID
    }

    fn query(&self, req: &SpotlightQuery, cancel: &AtomicU64) -> Vec<SpotlightHit> {
        if req.is_cancelled(cancel) || req.max_results == 0 {
            return Vec::new();
        }
        let prefs = self.latest_preferences();
        if !prefs.enabled || !prefs.integrate_spotlight {
            return Vec::new();
        }
        let trimmed = req.text.trim();
        if trimmed.chars().count() < 2 {
            return Vec::new();
        }
        let source = self.source_snapshot();
        if !source.is_ready() || req.is_cancelled(cancel) {
            return Vec::new();
        }
        let limit = req
            .max_results
            .min((prefs.max_spotlight_results as usize).clamp(3, 20));
        let raw_hits = source.query_spotlight(trimmed, limit, DEFAULT_SPOTLIGHT_TIMEOUT_MS);
        if req.is_cancelled(cancel) {
            return Vec::new();
        }

        let mut out = Vec::with_capacity(raw_hits.len());
        for hit in raw_hits {
            if req.is_cancelled(cancel) {
                return Vec::new();
            }
            out.push(map_search_hit_to_spotlight(hit, req.locale));
        }
        out.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.item_id.cmp(&b.item_id))
        });
        out.truncate(limit);
        out
    }

    fn activate(&self, hit: &SpotlightHit, ctx: &FeatureRuntimeCtx) -> Result<(), FeatureError> {
        if hit.provider_id != SEARCH_SPOTLIGHT_PROVIDER_ID {
            return Err(FeatureError::InvalidArgument(format!(
                "spotlight hit belongs to provider `{}`, expected `{SEARCH_SPOTLIGHT_PROVIDER_ID}`",
                hit.provider_id
            )));
        }
        let decoded = SpotlightFilePayload::decode(&hit.payload).ok_or_else(|| {
            FeatureError::InvalidArgument("spotlight hit payload is empty".to_owned())
        })?;
        let path = PathBuf::from(&decoded.path);
        self.source_snapshot().record_open(&path);

        if decoded.is_dir {
            let open_files_cmd = AppCommand::OpenWindow(WindowSurfaceKind::Files {
                path: Some(decoded.path.clone()),
            });
            if ctx.emit(open_files_cmd).is_ok() {
                return Ok(());
            }
            if let Some(host) = self.host_snapshot()
                && let Some(engine) = host.engine()
            {
                open_result_path(host.bridge(), &engine, path, true);
                return Ok(());
            }
            return Err(FeatureError::Unavailable(
                "no command dispatcher or live search host available to open directory".to_owned(),
            ));
        }

        if let Some(host) = self.host_snapshot()
            && !host.bridge().is_headless()
            && let Some(engine) = host.engine()
        {
            open_result_path(host.bridge(), &engine, path, false);
            return Ok(());
        }

        // In headless or microkernel-routed mode, dispatch a typed Files reveal command if a
        // dispatcher is attached, or succeed cleanly after recording frecency when a headless host
        // is attached.
        let parent_or_path = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| decoded.path.clone());
        if ctx
            .emit(AppCommand::OpenWindow(WindowSurfaceKind::Files {
                path: Some(parent_or_path),
            }))
            .is_ok()
        {
            return Ok(());
        }
        if self.host_snapshot().is_some() {
            return Ok(());
        }
        Err(FeatureError::Unavailable(
            "no command dispatcher or live search host available to activate file".to_owned(),
        ))
    }
}

impl DirectorySearchService for SearchFeature {
    fn is_index_ready(&self) -> bool {
        let prefs = self.latest_preferences();
        prefs.enabled && prefs.accelerate_nanofiles_search && self.source_snapshot().is_ready()
    }

    fn search_directory(
        &self,
        req: &DirectorySearchRequest,
    ) -> Result<Vec<DirectorySearchHit>, FeatureError> {
        let is_global = req.scope == DirectorySearchScope::GlobalAllDrives;
        let root_trimmed = req.root_dir.trim();
        if !is_global && root_trimmed.is_empty() {
            return Err(FeatureError::InvalidArgument(
                "directory search root_dir must not be empty".to_owned(),
            ));
        }
        if req.max_results == 0 {
            return Ok(Vec::new());
        }
        if !self.is_index_ready() {
            return Err(FeatureError::Unavailable(
                "NanoSearch index is not ready for scoped directory queries".to_owned(),
            ));
        }
        let engine_req = build_engine_query_request(req, root_trimmed);
        let output = self
            .source_snapshot()
            .query_advanced(&engine_req)
            .ok_or_else(|| {
                if is_global {
                    FeatureError::Unavailable(
                        "global search query is unavailable or timed out".to_owned(),
                    )
                } else {
                    FeatureError::Unavailable(format!(
                        "directory `{root_trimmed}` is not covered by the active search index"
                    ))
                }
            })?;

        Ok(output
            .hits
            .into_iter()
            .take(req.max_results)
            .map(|hit| map_search_hit_to_directory_hit(hit, output.is_similar_fallback))
            .collect())
    }

    fn query_child_dir_sizes(&self, parent_dir: &str) -> Option<Vec<ChildDirSizeSummary>> {
        let trimmed = parent_dir.trim();
        if trimmed.is_empty() || !self.is_index_ready() {
            return None;
        }
        self.source_snapshot()
            .query_child_dir_sizes(Path::new(trimmed))
    }
}

fn build_engine_query_request(
    req: &DirectorySearchRequest,
    root_trimmed: &str,
) -> SearchQueryRequest {
    let (parent_filter, max_depth, timeout_ms) = match req.scope {
        DirectorySearchScope::GlobalAllDrives => (None, None, Some(DEFAULT_GLOBAL_TIMEOUT_MS)),
        DirectorySearchScope::CurrentLevelOnly => (
            Some(PathBuf::from(root_trimmed)),
            Some(SHALLOW_DIR_MAX_DEPTH),
            Some(DEFAULT_DIRECTORY_TIMEOUT_MS),
        ),
        DirectorySearchScope::CurrentFolder => {
            let depth = if req.recursive {
                RECURSIVE_DIR_MAX_DEPTH
            } else {
                SHALLOW_DIR_MAX_DEPTH
            };
            (
                Some(PathBuf::from(root_trimmed)),
                Some(depth),
                Some(DEFAULT_DIRECTORY_TIMEOUT_MS),
            )
        }
    };

    SearchQueryRequest {
        query: req.query.clone(),
        category: map_dir_category(req.category),
        match_case: req.match_case,
        match_path: req.match_path,
        use_regex: req.use_regex,
        fuzzy: req.fuzzy,
        show_hidden: req.show_hidden,
        sort_by: map_dir_sort(req.sort_by),
        sort_asc: req.sort_asc,
        offset: req.offset,
        limit: req.max_results,
        timeout_ms,
        parent_filter,
        max_depth,
    }
}

fn map_dir_category(category: DirectorySearchCategory) -> SearchCategory {
    match category {
        DirectorySearchCategory::All => SearchCategory::All,
        DirectorySearchCategory::Folder => SearchCategory::Folder,
        DirectorySearchCategory::Document => SearchCategory::Document,
        DirectorySearchCategory::Picture => SearchCategory::Picture,
        DirectorySearchCategory::Video => SearchCategory::Video,
        DirectorySearchCategory::Audio => SearchCategory::Audio,
        DirectorySearchCategory::Archive => SearchCategory::Archive,
        DirectorySearchCategory::Application => SearchCategory::Application,
    }
}

fn map_dir_sort(sort: DirectorySearchSort) -> SearchSortColumn {
    match sort {
        DirectorySearchSort::Relevance => SearchSortColumn::Relevance,
        DirectorySearchSort::Name => SearchSortColumn::Name,
        DirectorySearchSort::Path => SearchSortColumn::Path,
        DirectorySearchSort::Size => SearchSortColumn::Size,
        DirectorySearchSort::Modified => SearchSortColumn::Modified,
    }
}

fn map_search_hit_to_directory_hit(
    hit: SearchHit,
    is_similar_fallback: bool,
) -> DirectorySearchHit {
    DirectorySearchHit {
        path: hit.full_path.to_string_lossy().into_owned(),
        name: hit.name,
        is_dir: hit.is_dir,
        size_bytes: if hit.is_dir {
            0
        } else {
            hit.size_bytes.unwrap_or(0)
        },
        modified_unix_secs: hit
            .modified_epoch_secs
            .and_then(|secs| u64::try_from(secs).ok()),
        match_spans: hit
            .name_spans
            .into_iter()
            .map(|sp| DirectorySearchMatchSpan {
                start: sp.start,
                end: sp.end,
            })
            .collect(),
        is_similar_fallback,
    }
}

impl SettingsContributor for SearchFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Productivity
    }

    fn owns_page(&self, page_id: &str) -> bool {
        matches!(
            page_id,
            SEARCH_SETTINGS_PAGE_GENERAL | SEARCH_SETTINGS_PAGE_INDEX
        )
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        build_settings_nav_items(locale)
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        match page_id {
            SEARCH_SETTINGS_PAGE_GENERAL => render_general_settings_page(ctx),
            SEARCH_SETTINGS_PAGE_INDEX => {
                render_index_settings_page(ctx, self.source_snapshot().status_snapshot())
            }
            _ => el().key("feat-search-settings-unknown"),
        }
    }
}

fn compute_spotlight_score(hit: &SearchHit) -> i64 {
    i64::from(hit.score) + i64::from(hit.run_count.min(200)) * 25
}

fn map_search_hit_to_spotlight(hit: SearchHit, locale: UiLocale) -> SpotlightHit {
    let full_path = hit.full_path.to_string_lossy().into_owned();
    let kind_tag = match (hit.is_dir, locale) {
        (true, UiLocale::ZhCn) => "文件夹",
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => "資料夾",
        (true, UiLocale::EnUs) => "Folder",
        (false, UiLocale::ZhCn) => "文件",
        (false, UiLocale::ZhTw | UiLocale::ZhHk) => "檔案",
        (false, UiLocale::EnUs) => "File",
    };
    let subtitle = if hit.parent_path.is_empty() {
        kind_tag.to_owned()
    } else {
        format!("{kind_tag} · {}", hit.parent_path)
    };
    let score = compute_spotlight_score(&hit);
    let payload = serde_json::to_string(&SpotlightFilePayload {
        path: full_path.clone(),
        is_dir: hit.is_dir,
    })
    .unwrap_or_else(|_| full_path.clone());

    SpotlightHit {
        provider_id: SEARCH_SPOTLIGHT_PROVIDER_ID,
        item_id: format!("ns-hit:{}", hit.node_id),
        title: hit.name,
        subtitle: Some(subtitle),
        icon_hint: Some(full_path),
        kind: SpotlightHitKind::File,
        score,
        payload,
    }
}
