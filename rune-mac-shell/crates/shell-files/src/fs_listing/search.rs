//! Cancellable recursive/streaming/global/archive/in-memory search and folder size computation
//! unified on the Everything-style query DSL (`SR-P0-01`, `SR-P1-01`, `SR-P1-02`, `SR-P1-03`, `SR-P2-03`).

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::archive::{is_archive_writable, open_shared_archive_index};
use crate::model::{
    ArchiveUri, BrowseLocation, DirSnapshot, FileEntry, FilterSpec, SearchCategoryFilter,
    SearchMatchSpan, SearchScope, SearchTokenKind, SortSpec,
};
use crate::ops::CancelToken;

use super::content_search::search_file_content;
use super::natural_sort::{natural_cmp, sort_entries};
use super::query_dsl::{
    CompiledQuery, ascii_char_mask, current_unix_secs, fuzzy_score_and_spans, merge_spans,
    parse_search_tokens, remove_search_token,
};
use super::win32_enum::{enumerate_raw_dir_stream, is_network_path};

const STREAM_FIRST_BATCH: usize = 64;
const STREAM_FIRST_DELAY: Duration = Duration::from_millis(60);
const STREAM_NEXT_BATCH: usize = 256;
const STREAM_NEXT_DELAY: Duration = Duration::from_millis(90);
const MAX_FUZZY_CANDIDATES: usize = 512;

/// Configuration for scoped, global, content, or archive search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchOptions {
    pub filter: FilterSpec,
    pub max_results: usize,
    pub max_depth: usize,
    pub sort: SortSpec,
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(default)]
    pub category: SearchCategoryFilter,
    #[serde(default)]
    pub match_case: bool,
    #[serde(default)]
    pub match_path: bool,
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default = "default_fuzzy_enabled")]
    pub fuzzy: bool,
    #[serde(default = "default_content_search_enabled")]
    pub enable_content_search: bool,
}

fn default_fuzzy_enabled() -> bool {
    true
}

fn default_content_search_enabled() -> bool {
    true
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            filter: FilterSpec::default(),
            max_results: 2_000,
            max_depth: 16,
            sort: SortSpec::default(),
            scope: SearchScope::CurrentFolder,
            category: SearchCategoryFilter::All,
            match_case: false,
            match_path: false,
            use_regex: false,
            fuzzy: true,
            enable_content_search: true,
        }
    }
}

/// Aggregated result from an on-demand folder size calculation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSizeResult {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
    pub cancelled: bool,
}

/// Result returned by [`IndexSearchProvider`] metadata-aware search methods (`SR-P1-03`).
#[derive(Debug, Clone, Default)]
pub struct IndexedSearchResult {
    pub entries: Vec<FileEntry>,
    pub is_similar_fallback: bool,
}

/// Optional instant index provider (e.g. NanoSearch) accelerating scoped/global search and
/// subtree folder-size aggregation under indexed local volumes, with transparent BFS fallback.
pub trait IndexSearchProvider: Send + Sync {
    /// Queries the live index under `root`. Returns `None` when `root` is unindexed or disabled,
    /// instructing `shell-files` to fall back to the standard BFS scanner.
    fn search_indexed(&self, root: &Path, options: &SearchOptions) -> Option<Vec<FileEntry>>;

    /// Queries the live index globally across all indexed volumes ("This PC", `SR-P0-02`).
    fn search_global(&self, _options: &SearchOptions) -> Option<Vec<FileEntry>> {
        None
    }

    /// Metadata-aware directory search preserving `is_similar_fallback` from the index (`SR-P1-03`).
    fn search_directory_with_meta(
        &self,
        root: &Path,
        _query: &str,
        opts: &SearchOptions,
        _limit: usize,
    ) -> Option<IndexedSearchResult> {
        self.search_indexed(root, opts)
            .map(|entries| IndexedSearchResult { entries, is_similar_fallback: false })
    }

    /// Metadata-aware global search preserving `is_similar_fallback` from the index (`SR-P1-03`).
    fn search_global_with_meta(
        &self,
        _query: &str,
        opts: &SearchOptions,
        _limit: usize,
    ) -> Option<IndexedSearchResult> {
        self.search_global(opts)
            .map(|entries| IndexedSearchResult { entries, is_similar_fallback: false })
    }

    /// Aggregates recursive sizes of direct child directories under `parent` directly from the
    /// in-memory index with zero disk I/O (`SR-P2-01`).
    fn query_child_dir_sizes(&self, _parent: &Path) -> Option<Vec<FolderSizeResult>> {
        None
    }

    /// Returns `true` when the underlying index is ready for instant queries.
    fn is_ready(&self) -> bool {
        true
    }
}

/// Performs a bounded, cancellable breadth-first search under `root` using the unified DSL.
pub fn search_directory(
    root: &Path,
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
) -> io::Result<DirSnapshot> {
    search_directory_with_provider(root, options, generation, cancel, None)
}

/// Performs a bounded, cancellable subdirectory search under `root`, consulting `provider`
/// first when `root` is a local path before falling back to streaming breadth-first traversal.
pub fn search_directory_with_provider(
    root: &Path,
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
    provider: Option<&dyn IndexSearchProvider>,
) -> io::Result<DirSnapshot> {
    search_directory_streaming(root, options, generation, cancel, provider, |_| {})
}

/// Streaming recursive/indexed directory search (`SR-P0-01`, `SR-P1-01`, `SR-P1-02`, `SR-P1-03`):
/// - Uses `provider.search_indexed` first on local volumes (stripping `content:` for index
///   pruning before streaming content verification when `content:` predicates are present).
/// - Falls back to unified-DSL BFS, emitting incremental `DirSnapshot { is_partial: true, .. }`
///   chunks after 64 hits or 60 ms (and every 256 hits or 90 ms thereafter).
/// - Runs a similar/fuzzy fallback pass (`is_similar_fallback: true`) when exact hits are empty
///   and `options.fuzzy && !options.use_regex`.
pub fn search_directory_streaming<F>(
    root: &Path,
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
    provider: Option<&dyn IndexSearchProvider>,
    mut on_chunk: F,
) -> io::Result<DirSnapshot>
where
    F: FnMut(DirSnapshot),
{
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
    }

    let compiled = CompiledQuery::parse_for_search(options);
    let now_unix = current_unix_secs();
    let network = is_network_path(root);
    let limit = options.max_results.max(1);
    let has_content = options.enable_content_search && compiled.has_content_needles();
    let location = BrowseLocation::SearchResults {
        root: root.to_path_buf(),
        query: options.filter.query.clone(),
    };

    if !network
        && let Some(idx) = provider
        && let Some(snap) = try_indexed_directory_search(
            root,
            options,
            &compiled,
            now_unix,
            has_content,
            limit,
            generation,
            &location,
            cancel,
            idx,
            &mut on_chunk,
        )?
    {
        return Ok(snap);
    }

    run_bfs_streaming_search(
        root,
        options,
        &compiled,
        now_unix,
        has_content,
        network,
        limit,
        generation,
        location,
        cancel,
        &mut on_chunk,
    )
}

/// Executes a global all-volume search (`BrowseLocation::GlobalSearch`) via `provider`,
/// applying the unified DSL evaluator and optional `content:` verification (`SR-P0-02`).
pub fn search_global_with_provider(
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
    provider: Option<&dyn IndexSearchProvider>,
) -> io::Result<DirSnapshot> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
    }
    let location = BrowseLocation::GlobalSearch {
        query: options.filter.query.clone(),
    };
    let Some(idx) = provider else {
        return Ok(DirSnapshot::empty(generation, location));
    };

    let compiled = CompiledQuery::parse_for_search(options);
    let now_unix = current_unix_secs();
    let has_content = options.enable_content_search && compiled.has_content_needles();
    let provider_opts = if has_content {
        strip_content_tokens(options)
    } else {
        options.clone()
    };

    let limit = options.max_results.max(1);
    let Some(res) = idx.search_global_with_meta(&provider_opts.filter.query, &provider_opts, limit) else {
        return Ok(DirSnapshot::empty(generation, location));
    };

    let mut matches = Vec::new();
    let mut truncated = false;
    for mut entry in res.entries {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
        }
        if !accept_indexed_entry(&mut entry, &compiled, now_unix, has_content, options.match_case, cancel) {
            continue;
        }
        matches.push(entry);
        if matches.len() >= limit {
            truncated = true;
            break;
        }
    }

    sort_entries(&mut matches, options.sort);
    Ok(finalize_snapshot(generation, location, matches, false, truncated, res.is_similar_fallback))
}

/// Searches all entries inside a cached archive index (`shell-archive` LRU cache) using the
/// unified DSL and fuzzy fallback (`SR-P2-03`). Avoids materializing `FileEntry` for non-matches
/// so 100k-entry archives complete in milliseconds.
pub fn search_archive_entries(
    uri: &ArchiveUri,
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
) -> io::Result<DirSnapshot> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
    }
    let index = open_shared_archive_index(&uri.archive_path, None)?;
    let compiled = CompiledQuery::parse_for_search(options);
    let now_unix = current_unix_secs();
    let limit = options.max_results.max(1);
    let is_readonly = !is_archive_writable(&uri.archive_path);
    let prefix = if uri.inner_path.is_empty() {
        String::new()
    } else {
        format!("{}/", uri.inner_path)
    };
    let effective_max_depth = if options.scope == SearchScope::CurrentLevelOnly {
        0
    } else {
        options.max_depth
    };
    let fuzzy_enabled =
        options.fuzzy && !options.use_regex && !compiled.fuzzy_terms().is_empty();
    let fuzzy_mask = combined_fuzzy_mask(compiled.fuzzy_terms());

    let mut matches = Vec::new();
    let mut fuzzy_hits: Vec<(i32, FileEntry)> = Vec::new();
    let mut truncated = false;

    for (idx, raw) in index.entries.iter().enumerate() {
        if idx.is_multiple_of(1_024) && cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
        }
        let norm_owned;
        let norm = if raw.path.contains('\\') {
            norm_owned = raw.path.replace('\\', "/");
            norm_owned.trim_matches('/')
        } else {
            raw.path.trim_matches('/')
        };
        if norm.is_empty() {
            continue;
        }
        let rel = if prefix.is_empty() {
            norm
        } else if let Some(rest) = norm.strip_prefix(&prefix) {
            rest
        } else {
            continue;
        };
        if rel.is_empty() {
            continue;
        }
        let depth = rel.bytes().filter(|&b| b == b'/').count();
        if depth > effective_max_depth {
            continue;
        }
        let name = rel.rsplit_once('/').map_or(rel, |(_, leaf)| leaf);
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let is_hidden = name.starts_with('.');
        let size = (!raw.is_dir).then_some(raw.size_bytes);
        if !compiled.can_fast_match_attrs(raw.is_dir, size, is_hidden, false) {
            continue;
        }

        if compiled.quick_prefilter(name, raw.is_dir) {
            let mut entry = materialize_archive_entry(
                &uri.archive_path,
                norm,
                name,
                raw.is_dir,
                size,
                raw.modified_unix_secs,
                is_hidden,
                is_readonly,
                depth,
            );
            if let Some(spans) = compiled.evaluate_entry(&entry, now_unix) {
                entry.match_spans = spans;
                matches.push(entry);
                if matches.len() >= limit {
                    truncated = true;
                    break;
                }
                continue;
            }
        }

        if fuzzy_enabled
            && matches.is_empty()
            && fuzzy_hits.len() < MAX_FUZZY_CANDIDATES
            && (!name.is_ascii() || (ascii_char_mask(name) & fuzzy_mask) == fuzzy_mask)
            && let Some((score, spans)) = fuzzy_score_terms(name, compiled.fuzzy_terms())
        {
            let mut entry = materialize_archive_entry(
                &uri.archive_path,
                norm,
                name,
                raw.is_dir,
                size,
                raw.modified_unix_secs,
                is_hidden,
                is_readonly,
                depth,
            );
            if compiled.evaluate_metadata_only(&entry, now_unix) {
                entry.match_spans = spans;
                fuzzy_hits.push((score, entry));
            }
        }
    }

    let location = BrowseLocation::Archive(uri.clone());
    if matches.is_empty() && !fuzzy_hits.is_empty() {
        let entries = finish_fuzzy_hits(fuzzy_hits, limit);
        return Ok(finalize_snapshot(generation, location, entries, false, false, true));
    }
    sort_entries(&mut matches, options.sort);
    Ok(finalize_snapshot(generation, location, matches, false, truncated, false))
}

/// Filters and ranks an arbitrary in-memory slice of `FileEntry` items (remote SFTP/WebDAV/FTP,
/// color tags, portable MTP devices, or pre-loaded directories) using the unified DSL and fuzzy
/// fallback (`SR-P2-03`).
#[must_use]
pub fn search_entries_in_memory(
    location: BrowseLocation,
    entries: &[FileEntry],
    options: &SearchOptions,
    generation: u64,
) -> DirSnapshot {
    let compiled = CompiledQuery::parse_for_search(options);
    let now_unix = current_unix_secs();
    let limit = options.max_results.max(1);
    let fuzzy_enabled =
        options.fuzzy && !options.use_regex && !compiled.fuzzy_terms().is_empty();
    let fuzzy_mask = combined_fuzzy_mask(compiled.fuzzy_terms());
    let is_network = matches!(location, BrowseLocation::Remote(_) | BrowseLocation::Network);

    let mut matches = Vec::new();
    let mut fuzzy_hits: Vec<(i32, FileEntry)> = Vec::new();
    let mut truncated = false;

    for entry in entries {
        if !compiled.can_fast_match_attrs(
            entry.is_dir,
            entry.size_bytes,
            entry.is_hidden,
            entry.is_system,
        ) {
            continue;
        }
        if compiled.quick_prefilter(&entry.name, entry.is_dir)
            && let Some(spans) = compiled.evaluate_entry(entry, now_unix)
        {
            let mut matched = entry.clone();
            matched.match_spans = spans;
            matches.push(matched);
            if matches.len() >= limit {
                truncated = true;
                break;
            }
            continue;
        }
        if fuzzy_enabled
            && matches.is_empty()
            && fuzzy_hits.len() < MAX_FUZZY_CANDIDATES
            && (!entry.name.is_ascii()
                || (ascii_char_mask(&entry.name) & fuzzy_mask) == fuzzy_mask)
            && compiled.evaluate_metadata_only(entry, now_unix)
            && let Some((score, spans)) = fuzzy_score_terms(&entry.name, compiled.fuzzy_terms())
        {
            let mut matched = entry.clone();
            matched.match_spans = spans;
            fuzzy_hits.push((score, matched));
        }
    }

    if matches.is_empty() && !fuzzy_hits.is_empty() {
        let out = finish_fuzzy_hits(fuzzy_hits, limit);
        return finalize_snapshot(generation, location, out, is_network, false, true);
    }
    sort_entries(&mut matches, options.sort);
    finalize_snapshot(generation, location, matches, is_network, truncated, false)
}

/// Runs `search_directory` on a dedicated background thread and returns a single-shot receiver.
#[must_use]
pub fn search_directory_async(
    root: PathBuf,
    options: SearchOptions,
    generation: u64,
    cancel: CancelToken,
) -> mpsc::Receiver<io::Result<DirSnapshot>> {
    search_directory_async_with_provider(root, options, generation, cancel, None)
}

/// Runs `search_directory_with_provider` on a dedicated background thread.
#[must_use]
pub fn search_directory_async_with_provider(
    root: PathBuf,
    options: SearchOptions,
    generation: u64,
    cancel: CancelToken,
    provider: Option<Arc<dyn IndexSearchProvider>>,
) -> mpsc::Receiver<io::Result<DirSnapshot>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("nanofiles-search".into())
        .spawn(move || {
            let res = search_directory_with_provider(
                &root,
                &options,
                generation,
                &cancel,
                provider.as_deref(),
            );
            let _ = tx.send(res);
        });
    rx
}

/// Recursively computes total byte size and item counts of `root`, skipping symlink cycles
/// with zero `FileEntry` construction overhead.
pub fn calculate_folder_size(
    root: &Path,
    cancel: &CancelToken,
) -> io::Result<FolderSizeResult> {
    let mut stack = vec![root.to_path_buf()];
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let mut dir_count = 0usize;

    while let Some(dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Ok(FolderSizeResult {
                path: root.to_path_buf(),
                total_bytes,
                file_count,
                dir_count,
                cancelled: true,
            });
        }

        let res = enumerate_raw_dir_stream(&dir, Some(cancel), |item| {
            if item.is_dir() {
                dir_count += 1;
                if !item.is_symlink() {
                    let os_name = OsString::from_wide(item.name_utf16);
                    stack.push(dir.join(os_name));
                }
            } else {
                file_count += 1;
                total_bytes = total_bytes.saturating_add(item.size_bytes);
            }
            ControlFlow::Continue(())
        });

        match res {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                return Ok(FolderSizeResult {
                    path: root.to_path_buf(),
                    total_bytes,
                    file_count,
                    dir_count,
                    cancelled: true,
                });
            }
            Err(_) if dir != root => continue,
            Err(err) => return Err(err),
        }
    }

    Ok(FolderSizeResult {
        path: root.to_path_buf(),
        total_bytes,
        file_count,
        dir_count,
        cancelled: false,
    })
}

/// Runs `calculate_folder_size` asynchronously on a background thread.
#[must_use]
pub fn calculate_folder_size_async(
    root: PathBuf,
    cancel: CancelToken,
) -> mpsc::Receiver<io::Result<FolderSizeResult>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("nanofiles-folder-size".into())
        .spawn(move || {
            let res = calculate_folder_size(&root, &cancel);
            let _ = tx.send(res);
        });
    rx
}

// ---------------------------------------------------------------------------
// Internal Streaming & Helper Routines
// ---------------------------------------------------------------------------

struct StreamAccumulator<'a, F> {
    generation: u64,
    location: BrowseLocation,
    is_network: bool,
    entries: Vec<FileEntry>,
    total_size_bytes: u64,
    emitted_first: bool,
    last_emit_count: usize,
    started_at: Instant,
    last_emit_at: Instant,
    on_chunk: &'a mut F,
}

impl<'a, F> StreamAccumulator<'a, F>
where
    F: FnMut(DirSnapshot),
{
    fn new(generation: u64, location: BrowseLocation, is_network: bool, on_chunk: &'a mut F) -> Self {
        let now = Instant::now();
        Self {
            generation,
            location,
            is_network,
            entries: Vec::with_capacity(64),
            total_size_bytes: 0,
            emitted_first: false,
            last_emit_count: 0,
            started_at: now,
            last_emit_at: now,
            on_chunk,
        }
    }

    fn push(&mut self, entry: FileEntry) {
        if let Some(sz) = entry.size_bytes {
            self.total_size_bytes = self.total_size_bytes.saturating_add(sz);
        }
        self.entries.push(entry);
        self.maybe_emit_partial();
    }

    fn maybe_emit_partial(&mut self) {
        let count = self.entries.len();
        let due = if !self.emitted_first {
            count >= STREAM_FIRST_BATCH
                || (count > 0 && self.started_at.elapsed() >= STREAM_FIRST_DELAY)
        } else {
            count.saturating_sub(self.last_emit_count) >= STREAM_NEXT_BATCH
                || (count > self.last_emit_count
                    && self.last_emit_at.elapsed() >= STREAM_NEXT_DELAY)
        };
        if !due {
            return;
        }
        self.emitted_first = true;
        self.last_emit_count = count;
        self.last_emit_at = Instant::now();
        (self.on_chunk)(DirSnapshot {
            generation: self.generation,
            location: self.location.clone(),
            entries: self.entries.clone(),
            total_count: count,
            total_size_bytes: self.total_size_bytes,
            is_network_path: self.is_network,
            truncated: false,
            is_partial: true,
            is_similar_fallback: false,
        });
    }

    fn finish(mut self, sort: SortSpec, truncated: bool, is_similar_fallback: bool) -> DirSnapshot {
        sort_entries(&mut self.entries, sort);
        let snap = finalize_snapshot(
            self.generation,
            self.location,
            self.entries,
            self.is_network,
            truncated,
            is_similar_fallback,
        );
        (self.on_chunk)(snap.clone());
        snap
    }
}

fn accept_indexed_entry(
    entry: &mut FileEntry,
    compiled: &CompiledQuery,
    now_unix: i64,
    has_content: bool,
    match_case: bool,
    cancel: &CancelToken,
) -> bool {
    if let Some(spans) = compiled.evaluate_entry(entry, now_unix) {
        if !spans.is_empty() {
            entry.match_spans = spans;
        }
    } else if !compiled.evaluate_metadata_only(entry, now_unix) {
        return false;
    } else if entry.match_spans.is_empty()
        && let Some((_, spans)) = fuzzy_score_terms(&entry.name, compiled.fuzzy_terms())
        && !spans.is_empty()
    {
        entry.match_spans = spans;
    }
    if has_content {
        if entry.is_dir {
            return false;
        }
        let Some(hit) = search_file_content(
            &entry.path,
            entry.cloud_state,
            compiled.content_needles(),
            match_case,
            cancel,
        ) else {
            return false;
        };
        entry.content_snippet = Some(format!("L{}: {}", hit.line_number, hit.snippet));
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn try_indexed_directory_search<F>(
    root: &Path,
    options: &SearchOptions,
    compiled: &CompiledQuery,
    now_unix: i64,
    has_content: bool,
    limit: usize,
    generation: u64,
    location: &BrowseLocation,
    cancel: &CancelToken,
    provider: &dyn IndexSearchProvider,
    on_chunk: &mut F,
) -> io::Result<Option<DirSnapshot>>
where
    F: FnMut(DirSnapshot),
{
    let provider_opts = if has_content {
        strip_content_tokens(options)
    } else {
        options.clone()
    };
    let Some(res) =
        provider.search_directory_with_meta(root, &provider_opts.filter.query, &provider_opts, limit)
    else {
        return Ok(None);
    };

    let mut acc = StreamAccumulator::new(generation, location.clone(), false, on_chunk);
    let mut truncated = false;
    for mut entry in res.entries {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
        }
        if !accept_indexed_entry(&mut entry, compiled, now_unix, has_content, options.match_case, cancel) {
            continue;
        }
        acc.push(entry);
        if acc.entries.len() >= limit {
            truncated = true;
            break;
        }
    }
    Ok(Some(acc.finish(options.sort, truncated, res.is_similar_fallback)))
}

#[allow(clippy::too_many_arguments)]
fn run_bfs_streaming_search<F>(
    root: &Path,
    options: &SearchOptions,
    compiled: &CompiledQuery,
    now_unix: i64,
    has_content: bool,
    network: bool,
    limit: usize,
    generation: u64,
    location: BrowseLocation,
    cancel: &CancelToken,
    on_chunk: &mut F,
) -> io::Result<DirSnapshot>
where
    F: FnMut(DirSnapshot),
{
    let effective_max_depth = if options.scope == SearchScope::CurrentLevelOnly {
        0
    } else {
        options.max_depth
    };
    let fuzzy_enabled = options.fuzzy
        && !options.use_regex
        && !has_content
        && !compiled.fuzzy_terms().is_empty();
    let fuzzy_mask = combined_fuzzy_mask(compiled.fuzzy_terms());

    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((root.to_path_buf(), 0));
    let mut acc = StreamAccumulator::new(generation, location.clone(), network, on_chunk);
    let mut fuzzy_hits: Vec<(i32, FileEntry)> = Vec::new();
    let mut truncated = false;

    while let Some((dir, depth)) = queue.pop_front() {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
        }
        let res = enumerate_raw_dir_stream(&dir, Some(cancel), |item| {
            let is_dir = item.is_dir();
            let is_hidden = item.is_hidden();
            let is_system = item.is_system();
            let can_descend = is_dir
                && !item.is_symlink()
                && depth < effective_max_depth
                && (compiled.show_hidden() || (!is_hidden && !is_system));
            let attr_ok =
                compiled.can_fast_match_attrs(is_dir, item.file_size(), is_hidden, is_system);
            if !can_descend && !attr_ok {
                return ControlFlow::Continue(());
            }

            let (os_name, name) = item.decode_name();
            if can_descend {
                queue.push_back((dir.join(&os_name), depth + 1));
            }
            if !attr_ok {
                return ControlFlow::Continue(());
            }

            let quick_ok = compiled.quick_prefilter(&name, is_dir);
            let fuzzy_possible = fuzzy_enabled
                && acc.entries.is_empty()
                && fuzzy_hits.len() < MAX_FUZZY_CANDIDATES
                && (!name.is_ascii() || (ascii_char_mask(&name) & fuzzy_mask) == fuzzy_mask);
            if !quick_ok && !fuzzy_possible {
                return ControlFlow::Continue(());
            }

            let mut entry = item.into_file_entry(&dir, &os_name, name);
            entry.depth = depth.min(usize::from(u8::MAX)) as u8;

            if quick_ok && let Some(spans) = compiled.evaluate_entry(&entry, now_unix) {
                if has_content {
                    if entry.is_dir {
                        return ControlFlow::Continue(());
                    }
                    let Some(hit) = search_file_content(
                        &entry.path,
                        entry.cloud_state,
                        compiled.content_needles(),
                        options.match_case,
                        cancel,
                    ) else {
                        return ControlFlow::Continue(());
                    };
                    entry.content_snippet = Some(format!("L{}: {}", hit.line_number, hit.snippet));
                }
                entry.match_spans = spans;
                acc.push(entry);
                if acc.entries.len() >= limit {
                    truncated = true;
                    return ControlFlow::Break(());
                }
            } else if fuzzy_possible
                && compiled.evaluate_metadata_only(&entry, now_unix)
                && let Some((score, spans)) = fuzzy_score_terms(&entry.name, compiled.fuzzy_terms())
            {
                entry.match_spans = spans;
                fuzzy_hits.push((score, entry));
            }
            ControlFlow::Continue(())
        });

        match res {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => return Err(err),
            Err(_) if depth > 0 => continue,
            Err(err) => return Err(err),
        }
        if truncated {
            break;
        }
    }

    if acc.entries.is_empty() && !fuzzy_hits.is_empty() {
        let entries = finish_fuzzy_hits(fuzzy_hits, limit);
        let snap = finalize_snapshot(generation, location, entries, network, false, true);
        (acc.on_chunk)(snap.clone());
        return Ok(snap);
    }
    Ok(acc.finish(options.sort, truncated, false))
}

fn strip_content_tokens(options: &SearchOptions) -> SearchOptions {
    let mut cleaned = options.filter.query.clone();
    for tok in parse_search_tokens(&options.filter.query) {
        if tok.kind == SearchTokenKind::Content {
            cleaned = remove_search_token(&cleaned, &tok.raw_fragment);
        }
    }
    let mut cloned = options.clone();
    cloned.filter.query = cleaned;
    cloned
}

fn combined_fuzzy_mask(terms: &[String]) -> u32 {
    let mut mask = 0u32;
    for t in terms {
        mask |= ascii_char_mask(t);
    }
    mask
}

fn fuzzy_score_terms(name: &str, terms: &[String]) -> Option<(i32, Vec<SearchMatchSpan>)> {
    if terms.is_empty() {
        return None;
    }
    let mut total_score = 0i32;
    let mut all_spans = Vec::new();
    for term in terms {
        let (sc, spans) = fuzzy_score_and_spans(name, term)?;
        total_score = total_score.saturating_add(sc);
        all_spans.extend(spans);
    }
    merge_spans(&mut all_spans);
    Some((total_score / terms.len() as i32, all_spans))
}

fn finish_fuzzy_hits(mut hits: Vec<(i32, FileEntry)>, limit: usize) -> Vec<FileEntry> {
    hits.sort_unstable_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| natural_cmp(&a.1.name, &b.1.name))
    });
    hits.truncate(limit);
    hits.into_iter().map(|(_, entry)| entry).collect()
}

#[allow(clippy::too_many_arguments)]
fn materialize_archive_entry(
    archive_path: &Path,
    norm_inner: &str,
    name: &str,
    is_dir: bool,
    size_bytes: Option<u64>,
    modified_unix_secs: i64,
    is_hidden: bool,
    is_readonly: bool,
    depth: usize,
) -> FileEntry {
    let entry_uri = ArchiveUri::new(archive_path.to_path_buf(), norm_inner);
    let mut entry = FileEntry::new(
        entry_uri.display_path(),
        name.to_string(),
        is_dir,
        false,
        size_bytes,
        modified_unix_secs,
        modified_unix_secs,
        is_hidden,
        false,
        is_readonly,
    );
    entry.depth = depth.min(usize::from(u8::MAX)) as u8;
    entry
}

fn finalize_snapshot(
    generation: u64,
    location: BrowseLocation,
    entries: Vec<FileEntry>,
    is_network_path: bool,
    truncated: bool,
    is_similar_fallback: bool,
) -> DirSnapshot {
    let total_count = entries.len();
    let total_size_bytes = entries.iter().filter_map(|e| e.size_bytes).sum();
    DirSnapshot {
        generation,
        location,
        entries,
        total_count,
        total_size_bytes,
        is_network_path,
        truncated,
        is_partial: false,
        is_similar_fallback,
    }
}
