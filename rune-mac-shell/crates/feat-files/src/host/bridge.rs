//! Host bridge contract decoupling `feat-files` from `shell-app`'s `ShellRuntime`,
//! sibling Layer 3 feature crates (`feat-archive`, `feat-search`), and global window infrastructure.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nano_config::{NanoFilesPreferences, NanoWindowOpenBehavior};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, DirectorySearchCategory, DirectorySearchHit, DirectorySearchRequest,
    DirectorySearchScope, DirectorySearchService, DirectorySearchSort, FeatureError, FeatureId,
    WindowSurfaceKind,
};
use rune::raw_window_handle::RawWindowHandle;
use rune::{App, AppHandle, WindowHandle, WindowOptions};
use serde_json::json;
use shell_files::fs_listing::{
    FolderSizeResult, IndexSearchProvider, IndexedSearchResult, SearchOptions,
};
use shell_files::{
    FileEntry, FileKind, SearchCategoryFilter, SearchScope, SortColumn, SortOrder,
};

use crate::ui::NanoFilesState;

/// Layer 2 feature identifier for NanoArchive commands emitted by NanoFiles without coupling to
/// `feat-archive` or `shell-archive`.
pub const TARGET_ARCHIVE_FEATURE_ID: FeatureId = FeatureId::new("feat.archive");

/// Host-side bridge decoupling `feat-files` from `shell-app`'s `ShellRuntime`.
///
/// Every method provides a safe headless/standalone fallback default so unit tests and minimal
/// microkernel hosts can run `feat-files` without implementing unrelated shell services.
pub trait FilesHostBridge: Send + Sync + 'static {
    /// Returns a cloned snapshot of persisted [`NanoFilesPreferences`].
    fn files_preferences(&self) -> NanoFilesPreferences {
        NanoFilesPreferences::default()
    }

    /// Returns `true` when NanoArchive integration is currently enabled.
    fn archive_enabled(&self) -> bool {
        false
    }

    /// Returns `true` when double-clicking an archive in NanoFiles should open NanoArchive
    /// directly instead of browsing inside NanoFiles.
    fn archive_double_click_opens_app(&self) -> bool {
        false
    }

    /// Returns the user-configured open behavior for Nano component windows.
    fn nano_window_open_behavior(&self) -> NanoWindowOpenBehavior {
        NanoWindowOpenBehavior::default()
    }

    /// Atomically mutates and persists [`NanoFilesPreferences`], returning `(saved_prefs, changed)`.
    fn commit_files_preferences(
        &self,
        mutate: Box<dyn FnOnce(&mut NanoFilesPreferences) + Send>,
    ) -> Result<(NanoFilesPreferences, bool), String> {
        let mut prefs = self.files_preferences();
        let before = prefs.clone();
        mutate(&mut prefs);
        prefs.normalize();
        let changed = prefs != before;
        Ok((prefs, changed))
    }

    /// Broadcasts updated [`NanoFilesPreferences`] to all open NanoFiles windows / listeners.
    fn broadcast_files_preferences(&self, _prefs: &NanoFilesPreferences) {}

    /// Refreshes the host Settings window after in-window NanoFiles preference mutations.
    fn refresh_settings_window(&self) {}

    /// Opens the unified Settings window to the NanoFiles General page.
    fn open_files_settings(&self) {
        let _ = self.emit_command(AppCommand::OpenWindow(WindowSurfaceKind::Settings {
            page: Some("files.general".to_owned()),
        }));
    }

    /// Returns the active UI locale.
    fn locale(&self) -> UiLocale {
        UiLocale::ZhCn
    }

    /// Returns whether dark mode is currently effective.
    fn effective_dark_theme(&self) -> bool {
        false
    }

    /// Returns whether Reduce Transparency accessibility mode is currently effective.
    fn effective_reduce_transparency(&self) -> bool {
        false
    }

    /// Returns whether edge-to-edge tiled sidebar presentation is enabled.
    fn tiled_sidebar(&self) -> bool {
        false
    }

    /// Returns `true` when running in headless snapshot or test mode.
    fn is_headless(&self) -> bool {
        false
    }

    /// Returns the primary display DPI scale factor.
    fn dpi_scale(&self) -> f32 {
        1.0
    }

    /// Loads or seeds the shared cross-window directory visit history.
    fn load_or_init_visits(&self, fallback: &[String]) -> Vec<String> {
        fallback.to_vec()
    }

    /// Prepends `path` to the shared cross-window visit history and returns the bounded history.
    fn record_visit(&self, path: String) -> Vec<String> {
        vec![path]
    }

    /// Returns the latest shared cross-window visit history if initialized.
    fn snapshot_visits(&self) -> Option<Vec<String>> {
        None
    }

    /// Builds [`WindowOptions`] for a NanoFiles window with cascade offset `cascade`.
    fn window_options(
        &self,
        logical: (f32, f32),
        minimum: (f32, f32),
        visible: bool,
        cascade: usize,
    ) -> WindowOptions {
        let scale = self.dpi_scale().max(0.5);
        let size = (
            (logical.0 * scale).round() as u32,
            (logical.1 * scale).round() as u32,
        );
        let offset = ((cascade % 6) as f32 * 26.0 * scale).round() as i32;
        let mut opts = WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .always_on_top(false)
            .resizable(true)
            .min_size(minimum)
            .position((120 + offset, 80 + offset))
            .visible(visible)
            .windows(|w| {
                w.tool_window(false)
                    .skip_taskbar(false)
                    .no_activate(false)
                    .composition_topmost(false)
                    .undecorated_shadow(false)
            });
        opts.physical_size = (!self.is_headless()).then_some(size);
        opts
    }

    /// Attaches an optional compositor (e.g. `macos_optical::OpticalCompositor`) to the Rune app.
    fn attach_compositor(&self, app: App<NanoFilesState>) -> App<NanoFilesState> {
        app
    }

    /// Applies host borderless standalone window preparation (icon, DWM borderless frame, resize).
    fn prepare_window(&self, _hwnd: isize) {}

    /// Brings a NanoFiles window to the foreground or opens it if lazily closed.
    fn present_window(&self, handle: &AppHandle<NanoFilesState>, hwnd: isize) {
        present_window_handle(handle, hwnd);
    }

    /// Runs `task` on the Rune UI thread (required for opening dynamic windows via `rune::open_window`).
    fn dispatch_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        task();
    }

    /// Requests an asynchronous WindowTracker / Dock refresh when our HWND mounts or closes.
    fn request_tracker_refresh(&self, _reload_pinned: bool) {}

    /// Notifies Stage Manager that our own-app HWND became visible.
    fn notify_own_app_shown(&self, _hwnd: isize) {}

    /// Notifies Stage Manager that our own-app HWND should join the active stage.
    fn notify_own_app_join_active_stage(&self, _hwnd: isize) {}

    /// Notifies Stage Manager that our own-app HWND closed/released.
    fn notify_own_app_closed(&self, _hwnd: isize) {}

    /// Submits a non-UI background task onto the host MTA thread pool.
    fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new()
            .name("nanofiles-bg".into())
            .spawn(task);
    }

    /// Emits a typed Layer 2 [`AppCommand`] onto the host command bus.
    fn emit_command(&self, _cmd: AppCommand) -> Result<(), FeatureError> {
        Err(FeatureError::Unavailable(
            "command dispatcher is not attached to FilesHostBridge".to_owned(),
        ))
    }

    /// Emits a user-visible toast notification via Layer 2 [`AppCommand::Notify`].
    fn notify_toast(&self, title: String, body: String) {
        let _ = self.emit_command(AppCommand::Notify {
            title,
            body,
            source: Some(crate::FILES_FEATURE_ID),
        });
    }

    /// Opens an archive file inside NanoArchive via Layer 2 [`AppCommand::OpenWindow`].
    fn open_archive_window(&self, archive_path: PathBuf) {
        let _ = self.emit_command(AppCommand::OpenWindow(WindowSurfaceKind::Archive {
            path: Some(archive_path.to_string_lossy().into_owned()),
        }));
    }

    /// Opens NanoArchive's Smart Extract drawer for `archive_path` via Layer 2 [`AppCommand::Custom`].
    fn open_archive_smart_extract(&self, archive_path: PathBuf) {
        let payload = json!({
            "archive": archive_path.to_string_lossy().into_owned(),
        })
        .to_string();
        let _ = self.emit_command(AppCommand::Custom {
            feature: TARGET_ARCHIVE_FEATURE_ID,
            verb: "smart_extract".to_owned(),
            payload,
        });
    }

    /// Opens NanoArchive's Compress Wizard prefilled with `sources` via Layer 2 [`AppCommand::Custom`].
    fn open_archive_compress_wizard(&self, sources: Vec<PathBuf>) {
        let list: Vec<String> = sources
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let payload = json!({
            "sources": list,
            "use_7z": false,
            "wizard": true,
        })
        .to_string();
        let _ = self.emit_command(AppCommand::Custom {
            feature: TARGET_ARCHIVE_FEATURE_ID,
            verb: "compress".to_owned(),
            payload,
        });
    }

    /// Triggers quick ZIP/7z compression via Layer 2 [`AppCommand::Custom`].
    fn trigger_archive_quick_compress(&self, sources: Vec<PathBuf>, use_7z: bool) {
        let list: Vec<String> = sources
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let payload = json!({
            "sources": list,
            "use_7z": use_7z,
            "wizard": false,
        })
        .to_string();
        let _ = self.emit_command(AppCommand::Custom {
            feature: TARGET_ARCHIVE_FEATURE_ID,
            verb: "compress".to_owned(),
            payload,
        });
    }

    /// Triggers subfolder extraction for `archive_path` via Layer 2 [`AppCommand::Custom`].
    fn trigger_archive_extract_subfolder(&self, archive_path: PathBuf) {
        let payload = json!({
            "archive": archive_path.to_string_lossy().into_owned(),
            "mode": "subfolder",
        })
        .to_string();
        let _ = self.emit_command(AppCommand::Custom {
            feature: TARGET_ARCHIVE_FEATURE_ID,
            verb: "extract".to_owned(),
            payload,
        });
    }

    /// Triggers archive integrity test for `archive_path` via Layer 2 [`AppCommand::Custom`].
    fn trigger_archive_test(&self, archive_path: PathBuf) {
        let payload = json!({
            "archive": archive_path.to_string_lossy().into_owned(),
        })
        .to_string();
        let _ = self.emit_command(AppCommand::Custom {
            feature: TARGET_ARCHIVE_FEATURE_ID,
            verb: "test".to_owned(),
            payload,
        });
    }

    /// Optional Layer 2 [`DirectorySearchService`] used to accelerate subdirectory searches
    /// without coupling `feat-files` to `feat-search`.
    fn directory_search_service(&self) -> Option<Arc<dyn DirectorySearchService>> {
        None
    }

    /// Returns a `shell-files` [`IndexSearchProvider`] for instant subdirectory search.
    ///
    /// By default adapts [`Self::directory_search_service`] via [`DirectorySearchServiceAdapter`].
    fn index_search_provider(&self) -> Option<Arc<dyn IndexSearchProvider>> {
        self.directory_search_service()
            .map(|svc| Arc::new(DirectorySearchServiceAdapter::new(svc)) as Arc<dyn IndexSearchProvider>)
    }
}

/// Zero-dependency headless [`FilesHostBridge`] used by unit tests and offline embedding.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeadlessFilesHostBridge;

impl FilesHostBridge for HeadlessFilesHostBridge {
    fn is_headless(&self) -> bool {
        true
    }
}

/// Adapts a Layer 2 [`DirectorySearchService`] into `shell-files`'s [`IndexSearchProvider`]
/// so `feat-files` consumes instant index search with zero direct dependency on `feat-search`.
#[derive(Clone)]
pub struct DirectorySearchServiceAdapter {
    service: Arc<dyn DirectorySearchService>,
}

impl DirectorySearchServiceAdapter {
    /// Wraps a Layer 2 [`DirectorySearchService`] handle.
    #[must_use]
    pub fn new(service: Arc<dyn DirectorySearchService>) -> Self {
        Self { service }
    }
}

fn map_search_scope(scope: SearchScope) -> DirectorySearchScope {
    match scope {
        SearchScope::CurrentFolder => DirectorySearchScope::CurrentFolder,
        SearchScope::CurrentLevelOnly => DirectorySearchScope::CurrentLevelOnly,
        SearchScope::Global => DirectorySearchScope::GlobalAllDrives,
    }
}

fn map_search_category(category: SearchCategoryFilter) -> DirectorySearchCategory {
    match category {
        SearchCategoryFilter::All => DirectorySearchCategory::All,
        SearchCategoryFilter::Folder => DirectorySearchCategory::Folder,
        SearchCategoryFilter::Document => DirectorySearchCategory::Document,
        SearchCategoryFilter::Picture => DirectorySearchCategory::Picture,
        SearchCategoryFilter::Video => DirectorySearchCategory::Video,
        SearchCategoryFilter::Audio => DirectorySearchCategory::Audio,
        SearchCategoryFilter::Archive => DirectorySearchCategory::Archive,
        SearchCategoryFilter::Application => DirectorySearchCategory::Application,
    }
}

fn map_search_sort(column: SortColumn) -> DirectorySearchSort {
    match column {
        SortColumn::Name => DirectorySearchSort::Name,
        SortColumn::Modified => DirectorySearchSort::Modified,
        SortColumn::Size => DirectorySearchSort::Size,
        SortColumn::Kind => DirectorySearchSort::Relevance,
    }
}

fn build_directory_search_request(
    root_dir: String,
    query_override: Option<&str>,
    options: &SearchOptions,
    limit_override: Option<usize>,
    force_global: bool,
) -> DirectorySearchRequest {
    let scope = if force_global {
        DirectorySearchScope::GlobalAllDrives
    } else {
        map_search_scope(options.scope)
    };
    let query = query_override
        .filter(|q| !q.is_empty())
        .map_or_else(|| options.filter.query.clone(), str::to_owned);
    let max_results = limit_override.unwrap_or(options.max_results).max(1);
    let mut req = DirectorySearchRequest::new(root_dir, query, max_results);
    req.scope = scope;
    req.recursive = !matches!(scope, DirectorySearchScope::CurrentLevelOnly) && options.max_depth > 0;
    req.category = map_search_category(options.category);
    req.match_case = options.match_case;
    req.match_path = options.match_path;
    req.use_regex = options.use_regex;
    req.fuzzy = options.fuzzy;
    req.show_hidden = options.filter.show_hidden;
    req.sort_by = map_search_sort(options.sort.column);
    req.sort_asc = options.sort.order == SortOrder::Asc;
    req
}

fn map_hit_to_file_entry(hit: DirectorySearchHit) -> FileEntry {
    let path = PathBuf::from(&hit.path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = if hit.is_dir {
        FileKind::Directory
    } else {
        shell_files::model::classify_extension(&ext)
    };
    let is_archive = kind == FileKind::Archive;
    let modified = hit
        .modified_unix_secs
        .and_then(|s| i64::try_from(s).ok())
        .unwrap_or(0);
    let cloud_state = if shell_files::fs_listing::is_network_path(&path) {
        shell_files::CloudFileState::Local
    } else {
        shell_files::win_shell::cloud::probe_path_cloud_state_no_open(&path)
    };
    FileEntry {
        id: hit.path,
        path,
        name: hit.name,
        extension: ext,
        kind,
        size_bytes: (!hit.is_dir).then_some(hit.size_bytes),
        modified_unix_secs: modified,
        created_unix_secs: modified,
        is_dir: hit.is_dir,
        is_hidden: false,
        is_system: false,
        is_readonly: false,
        is_archive,
        depth: 0,
        expanded: false,
        has_children: hit.is_dir,
        child_count: None,
        cloud_state,
        link_target: None,
        vcs_status: shell_files::VcsFileStatus::None,
        tags: Vec::new(),
        match_spans: hit
            .match_spans
            .into_iter()
            .map(|sp| shell_files::SearchMatchSpan {
                start: sp.start,
                end: sp.end,
            })
            .collect(),
        content_snippet: None,
    }
}

impl DirectorySearchServiceAdapter {
    fn run_search_with_meta(
        &self,
        root_dir: String,
        query_override: Option<&str>,
        options: &SearchOptions,
        limit_override: Option<usize>,
        force_global: bool,
    ) -> Option<IndexedSearchResult> {
        if !self.service.is_index_ready() {
            return None;
        }
        let req = build_directory_search_request(
            root_dir,
            query_override,
            options,
            limit_override,
            force_global,
        );
        let hits = self.service.search_directory(&req).ok()?;
        let is_similar_fallback = hits.iter().any(|h| h.is_similar_fallback);
        let entries = hits.into_iter().map(map_hit_to_file_entry).collect();
        Some(IndexedSearchResult {
            entries,
            is_similar_fallback,
        })
    }
}

impl IndexSearchProvider for DirectorySearchServiceAdapter {
    fn search_indexed(&self, root: &Path, options: &SearchOptions) -> Option<Vec<FileEntry>> {
        self.run_search_with_meta(
            root.to_string_lossy().into_owned(),
            None,
            options,
            None,
            false,
        )
        .map(|res| res.entries)
    }

    fn search_global(&self, options: &SearchOptions) -> Option<Vec<FileEntry>> {
        self.run_search_with_meta(String::new(), None, options, None, true)
            .map(|res| res.entries)
    }

    fn search_directory_with_meta(
        &self,
        root: &Path,
        query: &str,
        opts: &SearchOptions,
        limit: usize,
    ) -> Option<IndexedSearchResult> {
        self.run_search_with_meta(
            root.to_string_lossy().into_owned(),
            Some(query),
            opts,
            Some(limit),
            false,
        )
    }

    fn search_global_with_meta(
        &self,
        query: &str,
        opts: &SearchOptions,
        limit: usize,
    ) -> Option<IndexedSearchResult> {
        self.run_search_with_meta(String::new(), Some(query), opts, Some(limit), true)
    }

    fn query_child_dir_sizes(&self, parent: &Path) -> Option<Vec<FolderSizeResult>> {
        if !self.service.is_index_ready() {
            return None;
        }
        let parent_str = parent.to_string_lossy();
        let summaries = self.service.query_child_dir_sizes(parent_str.as_ref())?;
        Some(
            summaries
                .into_iter()
                .map(|summary| FolderSizeResult {
                    path: PathBuf::from(summary.path),
                    total_bytes: summary.total_bytes,
                    file_count: summary.file_count,
                    dir_count: summary.dir_count,
                    cancelled: false,
                })
                .collect(),
        )
    }

    fn is_ready(&self) -> bool {
        self.service.is_index_ready()
    }
}

/// Extracts the underlying Win32 `HWND` (`isize`) from a Rune [`WindowHandle`].
pub fn extract_win32_hwnd(handle: &WindowHandle) -> Option<isize> {
    handle
        .with_raw_handle(|raw| match raw.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Brings an existing NanoFiles window to the foreground, restoring it if minimized, or opens a
/// new lazy Rune window when no live HWND exists.
pub fn present_window_handle<S: 'static>(handle: &AppHandle<S>, hwnd: isize) {
    if hwnd != 0 && shell_win32::is_live_window(hwnd) {
        let _ = shell_win32::restore_window_preserve_others(hwnd);
        handle.show();
        return;
    }
    handle.open();
    handle.show();
}
