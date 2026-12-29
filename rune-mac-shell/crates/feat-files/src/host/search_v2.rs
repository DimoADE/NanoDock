//! Wave 2 Module 2 (Search & Index `SR`) host integration for `FilesWindowController`:
//! - Per-tab search session persistence & dirty auto-rerun (`SR-P2-02`)
//! - Unified streaming, global ("This PC"), archive, and in-memory search dispatch
//!   (`SR-P0-01`, `SR-P0-02`, `SR-P1-01`, `SR-P1-02`, `SR-P1-03`, `SR-P2-03`)
//! - Visual filter token parsing/insertion/removal via `query_dsl` (`SR-P1-02`)
//! - Indexed batch child-directory size aggregation & cache invalidation (`SR-P2-01`)
//! - Smart Folders CRUD & sidebar activation (`SR-P2-02`)
//! - Reveal in Folder from search results (`SR-P0-02`)
//! - Quick Location (`Ctrl+P`) & Command Palette (`Ctrl+Shift+P`) host builder/runner (`SR-P2-03`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};

use rune::TextEdit;
use shell_files::fs_listing::query_dsl::{
    append_search_token, parse_search_tokens, remove_search_token,
};
use shell_files::fs_listing::{FolderSizeResult, SearchOptions, sort_entries};
use shell_files::{
    BrowseLocation, FileEntry, FilesEngine, FilesEvent, FilterSpec, SmartFolderDef,
};
use shell_ui::i18n::files::files_strings;

use crate::ui::{
    FilesDialogState, FilesNavAction, FilesPaletteCategory, FilesPaletteEntry, FilesPaletteMode,
    FilesPalettePayload, FilesSmartFolderItem, FilesSortDir, FilesSortField, FilesTabState,
    FilesViewAction, FilesViewMode, NanoFilesState, SearchCategoryFilter, SearchFilterToken,
    SearchScope, SearchTokenKind,
};

use super::controller::FilesWindowController;
use super::routing::{default_initial_directory, to_engine_sort};
use super::transfer_sync::PendingSelect;
use super::workspace::{TabMeta, normalize_win_path_key};

/// Per-tab persistent search session state stored on [`TabMeta`] (`SR-P2-02`).
#[derive(Clone, Default)]
pub(super) struct TabSearchSession {
    pub(super) active: bool,
    pub(super) query: String,
    pub(super) scope: SearchScope,
    pub(super) category: SearchCategoryFilter,
    pub(super) use_regex: bool,
    pub(super) match_case: bool,
    pub(super) tokens: Vec<SearchFilterToken>,
    pub(super) is_similar: bool,
    pub(super) streaming: bool,
    pub(super) filter_menu_open: bool,
    pub(super) needs_rerun: bool,
    pub(super) base_location: Option<BrowseLocation>,
    pub(super) base_entries: Option<Vec<FileEntry>>,
}

impl TabSearchSession {
    /// Resets the tab back to regular directory browsing.
    pub(super) fn reset_session(&mut self) {
        self.active = false;
        self.query.clear();
        self.tokens.clear();
        self.is_similar = false;
        self.streaming = false;
        self.filter_menu_open = false;
        self.needs_rerun = false;
        self.base_location = None;
        self.base_entries = None;
    }

    /// Updates streaming / similar-fallback flags when a search snapshot chunk or completion arrives.
    pub(super) fn on_snapshot(&mut self, is_partial: bool, is_similar_fallback: bool) {
        self.streaming = is_partial;
        self.is_similar = is_similar_fallback;
        if !is_partial {
            self.needs_rerun = false;
        }
    }

    /// Releases cached in-memory base entries on window close.
    pub(super) fn clear_cached_entries(&mut self) {
        self.base_entries = None;
        self.streaming = false;
    }
}

/// Converts a UI [`SearchScope`] into `shell_files::SearchScope`.
#[must_use]
pub(super) const fn to_engine_scope(scope: SearchScope) -> shell_files::SearchScope {
    match scope {
        SearchScope::CurrentFolder => shell_files::SearchScope::CurrentFolder,
        SearchScope::CurrentLevelOnly => shell_files::SearchScope::CurrentLevelOnly,
        SearchScope::ThisPc => shell_files::SearchScope::Global,
    }
}

/// Converts a `shell_files::SearchScope` into a UI [`SearchScope`].
#[must_use]
pub(super) const fn from_engine_scope(scope: shell_files::SearchScope) -> SearchScope {
    match scope {
        shell_files::SearchScope::CurrentFolder => SearchScope::CurrentFolder,
        shell_files::SearchScope::CurrentLevelOnly => SearchScope::CurrentLevelOnly,
        shell_files::SearchScope::Global => SearchScope::ThisPc,
    }
}

/// Converts a UI [`SearchCategoryFilter`] into `shell_files::SearchCategoryFilter`.
#[must_use]
pub(super) const fn to_engine_category(
    cat: SearchCategoryFilter,
) -> shell_files::SearchCategoryFilter {
    match cat {
        SearchCategoryFilter::All => shell_files::SearchCategoryFilter::All,
        SearchCategoryFilter::Folders => shell_files::SearchCategoryFilter::Folder,
        SearchCategoryFilter::Documents => shell_files::SearchCategoryFilter::Document,
        SearchCategoryFilter::Images => shell_files::SearchCategoryFilter::Picture,
        SearchCategoryFilter::Videos => shell_files::SearchCategoryFilter::Video,
        SearchCategoryFilter::Audio => shell_files::SearchCategoryFilter::Audio,
        SearchCategoryFilter::Archives => shell_files::SearchCategoryFilter::Archive,
        SearchCategoryFilter::Apps => shell_files::SearchCategoryFilter::Application,
    }
}

/// Converts a `shell_files::SearchCategoryFilter` into a UI [`SearchCategoryFilter`].
#[must_use]
pub(super) const fn from_engine_category(
    cat: shell_files::SearchCategoryFilter,
) -> SearchCategoryFilter {
    match cat {
        shell_files::SearchCategoryFilter::All => SearchCategoryFilter::All,
        shell_files::SearchCategoryFilter::Folder => SearchCategoryFilter::Folders,
        shell_files::SearchCategoryFilter::Document => SearchCategoryFilter::Documents,
        shell_files::SearchCategoryFilter::Picture => SearchCategoryFilter::Images,
        shell_files::SearchCategoryFilter::Video => SearchCategoryFilter::Videos,
        shell_files::SearchCategoryFilter::Audio => SearchCategoryFilter::Audio,
        shell_files::SearchCategoryFilter::Archive => SearchCategoryFilter::Archives,
        shell_files::SearchCategoryFilter::Application => SearchCategoryFilter::Apps,
    }
}

/// Parses `raw_query` via `shell_files::fs_listing::query_dsl::parse_search_tokens` into UI pills.
#[must_use]
pub(super) fn map_search_tokens(raw_query: &str) -> Vec<SearchFilterToken> {
    parse_search_tokens(raw_query)
        .into_iter()
        .map(|tok| {
            let kind = match tok.kind {
                shell_files::SearchTokenKind::Ext => SearchTokenKind::Extension,
                shell_files::SearchTokenKind::Size => SearchTokenKind::Size,
                shell_files::SearchTokenKind::DateModified => SearchTokenKind::DateModified,
                shell_files::SearchTokenKind::Category => SearchTokenKind::Category,
                shell_files::SearchTokenKind::Content => SearchTokenKind::Content,
                shell_files::SearchTokenKind::Regex => SearchTokenKind::Regex,
                shell_files::SearchTokenKind::Tag | shell_files::SearchTokenKind::Exclude => {
                    SearchTokenKind::Custom
                }
            };
            SearchFilterToken {
                id: tok.raw_fragment.clone(),
                kind,
                label: tok.display_label,
                raw_fragment: tok.raw_fragment,
            }
        })
        .collect()
}

/// Maps persisted `shell_files::SmartFolderDef` entries into UI sidebar items.
#[must_use]
pub(super) fn map_smart_folder_defs(defs: &[SmartFolderDef]) -> Vec<FilesSmartFolderItem> {
    defs.iter()
        .map(|def| FilesSmartFolderItem {
            id: def.id.clone(),
            name: def.name.clone(),
            query: def.query.clone(),
            root: def.root.as_ref().map(|p| p.to_string_lossy().into_owned()),
            scope: from_engine_scope(def.scope),
            category: from_engine_category(def.category),
            use_regex: def.use_regex,
            match_case: def.match_case,
        })
        .collect()
}

fn make_smart_folder_id(name: &str, existing: &[SmartFolderDef]) -> String {
    let base: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned();
    let stem = if base.is_empty() {
        "smart".to_owned()
    } else {
        base
    };
    let mut candidate = format!("sf-{stem}");
    let mut suffix = 2usize;
    while existing.iter().any(|d| d.id == candidate) {
        candidate = format!("sf-{stem}-{suffix}");
        suffix += 1;
    }
    candidate
}

impl FilesWindowController {
    /// Loads persisted Smart Folders from a newly started [`FilesEngine`].
    pub(super) fn init_engine_search_v2(&mut self, engine: &FilesEngine) {
        self.smart_folders = engine.smart_folders();
    }

    /// Handles Module 2 (`SR`) asynchronous events emitted by [`FilesEngine`].
    pub(super) fn handle_search_v2_event(
        &mut self,
        event: FilesEvent,
        state: &mut NanoFilesState,
    ) {
        match event {
            FilesEvent::ChildDirSizesComputed { parent, sizes, .. } => {
                self.apply_child_dir_sizes(&parent, &sizes, state);
            }
            FilesEvent::SmartFoldersUpdated(defs) => {
                self.smart_folders = defs;
                state.smart_folders = map_smart_folder_defs(&self.smart_folders);
            }
            _ => {}
        }
    }

    /// Clears streaming indicators and surfaces `error` via a non-blocking toast when
    /// `FilesEvent::SearchError` is received (`SR-P0-02`).
    pub(super) fn handle_search_error_v2(&mut self, error: &str, state: &mut NanoFilesState) {
        if let Some(tab) = self.panes[self.active_pane].current_mut() {
            tab.loading = false;
            tab.search.streaming = false;
        }
        if let Some(ui_tab) = state.active_tab_mut() {
            ui_tab.loading = false;
            ui_tab.search_streaming = false;
        }
        let detail = error.trim();
        let s = files_strings(self.locale);
        let title = format!("{} ({})", s.search_placeholder, s.transfer_failed);
        self.push_op_toast(
            crate::ui::OpToastKind::Error,
            title,
            (!detail.is_empty()).then(|| detail.to_owned()),
            Vec::new(),
            state,
        );
    }

    /// Requests batch indexed/cached child directory sizes for the active local directory (`SR-P2-01`).
    pub(super) fn request_child_dir_sizes_for_tab(&self, pane_idx: usize) {
        if !self.prefs.calculate_folder_sizes && self.sort_field != FilesSortField::Size {
            return;
        }
        let Some((dir, fallback_dirs)) = self
            .panes
            .get(pane_idx)
            .and_then(|p| p.current())
            .and_then(|tab| {
                let BrowseLocation::Local(dir) = &tab.location else {
                    return None;
                };
                if tab.is_network_path {
                    return None;
                }
                let subdirs: Vec<PathBuf> = tab
                    .raw_entries
                    .iter()
                    .filter(|e| e.is_dir && e.size_bytes.is_none())
                    .map(|e| e.path.clone())
                    .collect();
                (!subdirs.is_empty()).then_some((dir.clone(), subdirs))
            })
        else {
            return;
        };
        if let Some(eng) = self.engine.as_ref() {
            let _ = eng.request_child_dir_sizes(dir, fallback_dirs);
        }
    }

    /// Invalidates cached subtree sizes for mutated directories (`SR-P2-01`).
    pub(super) fn invalidate_dir_size_caches(&self, dirs: &[PathBuf]) {
        if let Some(eng) = self.engine.as_ref() {
            for dir in dirs {
                eng.invalidate_dir_size_cache(dir);
            }
        }
    }

    fn apply_child_dir_sizes(
        &mut self,
        parent: &Path,
        sizes: &[FolderSizeResult],
        state: &mut NanoFilesState,
    ) {
        if sizes.is_empty() {
            return;
        }
        let parent_key = normalize_win_path_key(parent);
        let size_map: std::collections::HashMap<String, u64> = sizes
            .iter()
            .map(|r| (normalize_win_path_key(&r.path), r.total_bytes))
            .collect();
        let sort_spec = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let resort_by_size = self.sort_field == FilesSortField::Size;

        let mut dirty_tabs = Vec::new();
        for (pane_idx, pane) in self.panes.iter_mut().enumerate() {
            for (tab_idx, tab) in pane.tabs.iter_mut().enumerate() {
                let matches_parent = tab
                    .location
                    .local_path()
                    .is_some_and(|p| normalize_win_path_key(p) == parent_key);
                if !matches_parent {
                    continue;
                }
                let mut changed = false;
                for entry in &mut tab.raw_entries {
                    if entry.is_dir
                        && let Some(&bytes) = size_map.get(&normalize_win_path_key(&entry.path))
                        && entry.size_bytes != Some(bytes)
                    {
                        entry.size_bytes = Some(bytes);
                        changed = true;
                    }
                }
                if changed {
                    if resort_by_size {
                        sort_entries(&mut tab.raw_entries, sort_spec);
                    }
                    dirty_tabs.push((pane_idx, tab_idx));
                }
            }
        }
        for (pane_idx, tab_idx) in dirty_tabs {
            self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
        }
    }

    /// Populates Module 2 search session fields and parent-location subtitles onto a built UI tab.
    pub(super) fn apply_tab_search_ui_fields(&self, tab: &TabMeta, ui_tab: &mut FilesTabState) {
        ui_tab.search_active = tab.search.active;
        ui_tab.search_query = tab.search.query.clone();
        ui_tab.search_scope = tab.search.scope;
        ui_tab.search_category = tab.search.category;
        ui_tab.search_use_regex = tab.search.use_regex;
        ui_tab.search_match_case = tab.search.match_case;
        ui_tab.search_tokens = tab.search.tokens.clone();
        ui_tab.search_is_similar = tab.search.is_similar;
        ui_tab.search_streaming = tab.search.streaming;
        ui_tab.search_filter_menu_open = tab.search.filter_menu_open;
        ui_tab.search_needs_rerun = tab.search.needs_rerun;

        if tab.search.active {
            for entry in &mut ui_tab.entries {
                if entry.parent_location.is_none() {
                    entry.parent_location = Path::new(&entry.path)
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .filter(|p| !p.is_empty());
                }
            }
        }
    }

    /// Handles Module 2 [`FilesNavAction`] variants; returns `true` when consumed.
    pub(super) fn handle_search_v2_nav_action(
        &mut self,
        action: &FilesNavAction,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) -> bool {
        let pane = self.active_pane;
        match action {
            FilesNavAction::SetSearchScope(scope) => {
                if let Some(tab) = self.panes[pane].current_mut() {
                    tab.search.scope = *scope;
                }
                self.rerun_if_search_has_criteria(pane, state);
                true
            }
            FilesNavAction::SetSearchCategory(category) => {
                if let Some(tab) = self.panes[pane].current_mut() {
                    tab.search.category = *category;
                    if *category != SearchCategoryFilter::All {
                        tab.search.active = true;
                        state.search_active = true;
                    }
                }
                self.rerun_if_search_has_criteria(pane, state);
                true
            }
            FilesNavAction::ToggleSearchRegex => {
                if let Some(tab) = self.panes[pane].current_mut() {
                    tab.search.use_regex = !tab.search.use_regex;
                }
                self.rerun_if_search_has_criteria(pane, state);
                true
            }
            FilesNavAction::ToggleSearchMatchCase => {
                if let Some(tab) = self.panes[pane].current_mut() {
                    tab.search.match_case = !tab.search.match_case;
                }
                self.rerun_if_search_has_criteria(pane, state);
                true
            }
            FilesNavAction::InsertQuickFilter(snippet) => {
                let next_query = {
                    let cur = self.panes[pane]
                        .current()
                        .map(|t| t.search.query.as_str())
                        .unwrap_or(state.search_query.as_str());
                    append_search_token(cur, snippet)
                };
                if let Some(tab) = self.panes[pane].current_mut() {
                    tab.search.filter_menu_open = false;
                }
                state.search_edit = TextEdit::new(next_query.clone());
                self.trigger_search_v2(&next_query, state);
                true
            }
            FilesNavAction::RemoveSearchToken(raw_fragment) => {
                let next_query = {
                    let cur = self.panes[pane]
                        .current()
                        .map(|t| t.search.query.as_str())
                        .unwrap_or(state.search_query.as_str());
                    remove_search_token(cur, raw_fragment)
                };
                state.search_edit = TextEdit::new(next_query.clone());
                self.trigger_search_v2(&next_query, state);
                true
            }
            FilesNavAction::SaveSmartFolder { name } => {
                self.save_active_search_as_smart_folder(name, state);
                true
            }
            FilesNavAction::ActivateSmartFolder(id) => {
                self.activate_smart_folder(id, state);
                true
            }
            FilesNavAction::RemoveSmartFolder(id) => {
                self.remove_smart_folder(id, state);
                true
            }
            FilesNavAction::RevealInFolder(raw_path) => {
                self.reveal_path_in_folder(pane, raw_path, state);
                true
            }
            FilesNavAction::RunPaletteCommand(cmd_id) => {
                self.run_palette_command(cmd_id, state, self_weak);
                true
            }
            _ => false,
        }
    }

    /// Handles Module 2 [`FilesViewAction`] variants; returns `true` when consumed.
    pub(super) fn handle_search_v2_view_action(
        &mut self,
        action: &FilesViewAction,
        state: &mut NanoFilesState,
    ) -> bool {
        let pane = self.active_pane;
        match action {
            FilesViewAction::ToggleSearchFilterMenu => {
                if let Some(tab) = self.panes[pane].current_mut() {
                    tab.search.filter_menu_open = !tab.search.filter_menu_open;
                }
                self.sync_pane_into_ui(pane, state);
                true
            }
            FilesViewAction::OpenPalette(mode) => {
                self.open_palette_for_mode(*mode, state);
                true
            }
            FilesViewAction::ClosePalette => {
                state.palette.close();
                true
            }
            _ => false,
        }
    }

    /// Triggers unified search across local streaming, global index, archive, or in-memory VFS.
    pub(super) fn trigger_search_v2(&mut self, query: &str, state: &mut NanoFilesState) {
        let pane = self.active_pane;
        let trimmed = query.trim().to_owned();
        let tokens = map_search_tokens(&trimmed);
        state.search_query = trimmed.clone();

        let has_category = self.panes[pane]
            .current()
            .is_some_and(|t| t.search.category != SearchCategoryFilter::All);
        if let Some(tab) = self.panes[pane].current_mut() {
            tab.search.query = trimmed.clone();
            tab.search.tokens = tokens;
        }
        if trimmed.is_empty() && !has_category {
            self.clear_active_search(state);
            return;
        }
        self.run_tab_search(pane, state);
    }

    fn rerun_if_search_has_criteria(&mut self, pane: usize, state: &mut NanoFilesState) {
        let has_criteria = self.panes[pane].current().is_some_and(|t| {
            !t.search.query.trim().is_empty() || t.search.category != SearchCategoryFilter::All
        });
        if has_criteria {
            self.run_tab_search(pane, state);
        } else {
            self.sync_pane_into_ui(pane, state);
        }
    }

    /// Executes the active tab's configured search session on [`FilesEngine`].
    pub(super) fn run_tab_search(&mut self, pane: usize, state: &mut NanoFilesState) {
        let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let show_hidden = self.prefs.show_hidden_files;

        let (base_loc, base_entries, scope, opts) = {
            let Some(tab) = self.panes[pane].current_mut() else {
                return;
            };
            if tab.search.base_location.is_none() {
                tab.search.base_location = Some(tab.location.clone());
                if matches!(
                    tab.location,
                    BrowseLocation::Remote(_)
                        | BrowseLocation::Portable(_)
                        | BrowseLocation::TagFilter { .. }
                ) {
                    tab.search.base_entries = Some(tab.raw_entries.clone());
                }
            }
            tab.search.active = true;
            tab.search.needs_rerun = false;
            tab.search.is_similar = false;

            let opts = SearchOptions {
                filter: FilterSpec {
                    query: tab.search.query.clone(),
                    show_hidden,
                    ..FilterSpec::default()
                },
                sort,
                scope: to_engine_scope(tab.search.scope),
                category: to_engine_category(tab.search.category),
                match_case: tab.search.match_case,
                match_path: false,
                use_regex: tab.search.use_regex,
                fuzzy: !tab.search.use_regex,
                enable_content_search: true,
                ..SearchOptions::default()
            };
            let base_loc = tab
                .search
                .base_location
                .clone()
                .unwrap_or_else(|| tab.location.clone());
            let base_entries = tab
                .search
                .base_entries
                .clone()
                .unwrap_or_else(|| tab.raw_entries.clone());
            (base_loc, base_entries, tab.search.scope, opts)
        };

        state.search_active = true;
        if let Some(eng) = self.engine.as_mut() {
            let gen_id = match (scope, base_loc) {
                (SearchScope::ThisPc, _) => eng.search_global(opts),
                (_, BrowseLocation::Archive(uri)) => eng.search_archive(uri, opts),
                (
                    _,
                    loc @ (BrowseLocation::Remote(_)
                    | BrowseLocation::Portable(_)
                    | BrowseLocation::TagFilter { .. }),
                ) => eng.search_in_memory(loc, base_entries, opts),
                (_, loc) => {
                    let root = loc
                        .local_path()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(default_initial_directory);
                    eng.search_streaming(root, opts)
                }
            };
            if let Some(tab) = self.panes[pane].current_mut() {
                tab.search_generation = gen_id;
                tab.loading = true;
                tab.search.streaming = true;
            }
        }
        self.sync_pane_into_ui(pane, state);
        self.sync_inline_preview(state);
    }

    /// Cancels search on the active tab and restores its underlying directory view.
    pub(super) fn clear_active_search(&mut self, state: &mut NanoFilesState) {
        let pane = self.active_pane;
        state.search_query.clear();
        state.search_active = false;
        state.search_edit = TextEdit::default();
        if let Some(eng) = self.engine.as_mut() {
            eng.cancel_search();
        }
        let restore_loc = self.panes[pane].current_mut().and_then(|tab| {
            let base = tab.search.base_location.take();
            tab.search.reset_session();
            tab.search.category = SearchCategoryFilter::All;
            tab.search_generation = 0;
            base
        });
        if let Some(loc) = restore_loc {
            self.navigate_pane_internal(pane, loc, false);
        } else {
            self.reload_active_pane(pane);
        }
        self.sync_pane_into_ui(pane, state);
    }

    /// Restores the newly active tab's search session into window UI state and automatically
    /// re-runs dirty background search tabs (`SR-P2-02`). Returns `true` when the tab owns an
    /// active search session and normal directory reloading should be skipped.
    pub(super) fn on_tab_switched_search_sync(
        &mut self,
        pane: usize,
        state: &mut NanoFilesState,
    ) -> bool {
        state.dismiss_popups();
        state.inline_rename_path = None;
        state.quick_look.visible = false;

        let Some((active, query, needs_rerun)) = self.panes[pane]
            .current()
            .map(|t| (t.search.active, t.search.query.clone(), t.search.needs_rerun))
        else {
            return false;
        };
        state.search_active = active;
        state.search_query = query.clone();
        state.search_edit = TextEdit::new(query);

        if active {
            if needs_rerun {
                self.run_tab_search(pane, state);
            } else {
                self.sync_pane_into_ui(pane, state);
                self.sync_inline_preview(state);
            }
            return true;
        }
        false
    }

    fn save_active_search_as_smart_folder(&mut self, name: &str, state: &mut NanoFilesState) {
        let pane = self.active_pane;
        let trimmed_name = name.trim();
        let Some(tab) = self.panes[pane].current() else {
            return;
        };
        let query = tab.search.query.trim().to_owned();
        if trimmed_name.is_empty() || query.is_empty() {
            return;
        }
        let root = if tab.search.scope == SearchScope::ThisPc {
            None
        } else {
            tab.search
                .base_location
                .as_ref()
                .unwrap_or(&tab.location)
                .local_path()
                .map(Path::to_path_buf)
        };
        let def = SmartFolderDef {
            id: make_smart_folder_id(trimmed_name, &self.smart_folders),
            name: trimmed_name.to_owned(),
            query,
            root,
            scope: to_engine_scope(tab.search.scope),
            category: to_engine_category(tab.search.category),
            use_regex: tab.search.use_regex,
            match_case: tab.search.match_case,
        };
        if let Some(eng) = self.engine.as_mut() {
            if let Err(err) = eng.save_smart_folder(def.clone()) {
                eprintln!("[feat-files] save_smart_folder failed: {err}");
                return;
            }
            self.smart_folders = eng.smart_folders();
        } else {
            self.smart_folders.retain(|f| f.id != def.id);
            self.smart_folders.push(def);
        }
        state.smart_folders = map_smart_folder_defs(&self.smart_folders);
    }

    fn activate_smart_folder(&mut self, id: &str, state: &mut NanoFilesState) {
        let Some(def) = self.smart_folders.iter().find(|f| f.id == id).cloned() else {
            return;
        };
        let pane = self.active_pane;
        let scope = from_engine_scope(def.scope);
        let category = from_engine_category(def.category);
        if let Some(tab) = self.panes[pane].current_mut() {
            tab.search.active = true;
            tab.search.query = def.query.clone();
            tab.search.scope = scope;
            tab.search.category = category;
            tab.search.use_regex = def.use_regex;
            tab.search.match_case = def.match_case;
            tab.search.tokens = map_search_tokens(&def.query);
            tab.search.base_location = def.root.clone().map(BrowseLocation::Local);
            tab.search.base_entries = None;
            tab.search.needs_rerun = false;
        }
        state.search_active = true;
        state.search_query = def.query.clone();
        state.search_edit = TextEdit::new(def.query);
        self.run_tab_search(pane, state);
    }

    fn remove_smart_folder(&mut self, id: &str, state: &mut NanoFilesState) {
        if let Some(eng) = self.engine.as_mut() {
            if let Err(err) = eng.remove_smart_folder(id) {
                eprintln!("[feat-files] remove_smart_folder failed: {err}");
                return;
            }
            self.smart_folders = eng.smart_folders();
        } else {
            self.smart_folders.retain(|f| f.id != id);
        }
        state.smart_folders = map_smart_folder_defs(&self.smart_folders);
    }

    /// Navigates to the enclosing parent directory of `raw_path` and highlights/scrolls to it.
    pub(super) fn reveal_path_in_folder(
        &mut self,
        pane_idx: usize,
        raw_path: &str,
        state: &mut NanoFilesState,
    ) {
        let target = PathBuf::from(raw_path.trim());
        let Some(parent) = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
        else {
            return;
        };
        let pane = pane_idx.min(self.panes.len() - 1);
        state.search_active = false;
        state.search_query.clear();
        state.search_edit = TextEdit::default();
        if let Some(eng) = self.engine.as_mut() {
            eng.cancel_search();
        }
        if let Some(tab) = self.panes[pane].current_mut() {
            tab.search.reset_session();
            tab.search.category = SearchCategoryFilter::All;
        }
        self.pending_select = Some(PendingSelect::single(target));
        self.navigate_pane_internal(pane, BrowseLocation::Local(parent), true);
        self.sync_pane_into_ui(pane, state);
    }

    /// Populates and opens the Quick Location / Command Palette (`SR-P2-03`).
    pub(super) fn open_palette_for_mode(
        &mut self,
        mode: FilesPaletteMode,
        state: &mut NanoFilesState,
    ) {
        let s = files_strings(self.locale);
        let mut entries = Vec::new();
        let mut seen_paths = HashSet::new();

        for (tab_index, tab) in self.panes[0].tabs.iter().enumerate() {
            let path = tab.location.to_string();
            let title = super::mapping::tab_title_for_location(&tab.location, self.locale);
            entries.push(FilesPaletteEntry {
                id: format!("tab-{}", tab.id),
                title,
                subtitle: path,
                category_badge: s.palette_badge_tab.to_owned(),
                shortcut_hint: (tab_index < 9).then(|| format!("Ctrl+{}", tab_index + 1)),
                category: FilesPaletteCategory::OpenTab,
                payload: FilesPalettePayload::SwitchTab { pane: 0, tab_index },
            });
        }

        for folder in &self.smart_folders {
            entries.push(FilesPaletteEntry {
                id: format!("smart-{}", folder.id),
                title: folder.name.clone(),
                subtitle: folder.query.clone(),
                category_badge: s.palette_badge_smart.to_owned(),
                shortcut_hint: None,
                category: FilesPaletteCategory::SmartFolder,
                payload: FilesPalettePayload::ActivateSmartFolder(folder.id.clone()),
            });
        }

        for item in &state.sidebar_items {
            if matches!(
                item.section,
                crate::ui::FilesSidebarSectionKind::Bookmarks
                    | crate::ui::FilesSidebarSectionKind::Locations
            ) && seen_paths.insert(item.path.to_ascii_lowercase())
            {
                entries.push(FilesPaletteEntry {
                    id: format!("bm-{}", item.id),
                    title: item.label.clone(),
                    subtitle: item.path.clone(),
                    category_badge: s.palette_badge_bookmark.to_owned(),
                    shortcut_hint: None,
                    category: FilesPaletteCategory::Bookmark,
                    payload: FilesPalettePayload::NavigatePath(item.path.clone()),
                });
            }
        }

        for (idx, path) in self.visits.iter().take(20).enumerate() {
            if !seen_paths.insert(path.to_ascii_lowercase()) {
                continue;
            }
            let title = Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| path.clone());
            entries.push(FilesPaletteEntry {
                id: format!("recent-{idx}"),
                title,
                subtitle: path.clone(),
                category_badge: s.palette_badge_recent.to_owned(),
                shortcut_hint: None,
                category: FilesPaletteCategory::Recent,
                payload: FilesPalettePayload::NavigatePath(path.clone()),
            });
        }

        crate::ui::build_default_palette_entries(state)
            .into_iter()
            .filter(|e| e.category == FilesPaletteCategory::Command)
            .for_each(|cmd| entries.push(cmd));

        state.palette.open_with(mode, entries);
    }

    fn run_palette_command(
        &mut self,
        cmd_id: &str,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let pane = self.active_pane;
        match cmd_id {
            "tab.new" => {
                self.handle_action(
                    crate::ui::FilesAction::Tab(crate::ui::FilesTabAction::New(pane)),
                    state,
                    self_weak,
                );
            }
            "window.new" => {
                self.handle_action(
                    crate::ui::FilesAction::Window(crate::ui::FilesWindowAction::NewWindow),
                    state,
                    self_weak,
                );
            }
            "view.list" => self.set_view_mode_from_palette(FilesViewMode::List, state, self_weak),
            "view.grid" => self.set_view_mode_from_palette(FilesViewMode::Grid, state, self_weak),
            "view.columns" => self.set_view_mode_from_palette(FilesViewMode::Columns, state, self_weak),
            "view.photos" => self.set_view_mode_from_palette(FilesViewMode::Photos, state, self_weak),
            "sort.name" => self.set_sort_from_palette(FilesSortField::Name, FilesSortDir::Asc, state),
            "sort.modified" => {
                self.set_sort_from_palette(FilesSortField::Modified, FilesSortDir::Desc, state);
            }
            "sort.size" => self.set_sort_from_palette(FilesSortField::Size, FilesSortDir::Desc, state),
            "nav.refresh" => self.refresh_active_pane(pane, state, self_weak),
            "view.toggle_preview" => {
                state.inspector_visible = !state.inspector_visible;
                self.sync_inline_preview(state);
            }
            "search.global" => {
                if let Some(tab) = self.panes[pane].current_mut() {
                    tab.search.scope = SearchScope::ThisPc;
                    tab.search.active = true;
                }
                state.search_active = true;
                self.sync_pane_into_ui(pane, state);
            }
            "file.new_folder" => {
                state.dialog = FilesDialogState::NewFolder {
                    name: String::new(),
                };
                state.sync_dialog_edits();
            }
            "folder.compare" => {
                self.trigger_palette_folder_compare(state);
            }
            "remote.add" => {
                state.dialog = FilesDialogState::AddRemoteConnection {
                    protocol: crate::ui::FilesRemoteProtocol::WebDav,
                    allow_insecure_plaintext: false,
                };
                state.sync_dialog_edits();
            }
            "window.settings" => self.bridge.open_files_settings(),
            _ => {}
        }
    }

    fn set_view_mode_from_palette(
        &mut self,
        mode: FilesViewMode,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let _ = self.handle_preview_v4_view_action(
            &FilesViewAction::SetViewMode(mode),
            state,
            self_weak,
        );
    }

    fn set_sort_from_palette(
        &mut self,
        field: FilesSortField,
        dir: FilesSortDir,
        state: &mut NanoFilesState,
    ) {
        self.sort_field = field;
        self.sort_dir = dir;
        state.sort_field = field;
        state.sort_dir = dir;
        let pane = self.active_pane;
        if self.panes[pane].current().is_some_and(|t| t.search.active) {
            self.run_tab_search(pane, state);
        } else {
            self.reload_active_pane(pane);
            self.sync_pane_into_ui(pane, state);
        }
    }
}
