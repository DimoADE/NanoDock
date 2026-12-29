//! Lazy NanoFiles window controller: manages `FilesEngine`, `FileThumbnailLoader`,
//! `StaShellWorker`, `OleDropTargetGuard`, and preference/theme sync.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nano_config::NanoFilesPreferences;
use nano_i18n::UiLocale;
use rune::{AppHandle, Pixels, WindowHandle};
use shell_files::archive::{clear_archive_index_cache, is_supported_archive};
use shell_files::{
    BrowseLocation, FileTagDef, FilesEngine, FilterSpec, KnownFolderInfo, RemoteConnectionProfile,
    SmartFolderDef, StaShellWorker, VolumeInfo,
};
use shell_win32::{FileThumbnailLoader, OleDropTargetGuard};

use crate::ui::{
    FilesContextMenuState, FilesDialogState, FilesDropBounds, FilesQuickLookState, FilesSortDir,
    FilesSortField, FilesViewMode, NANOFILES_COMMAND_BAR_HEIGHT_DIP, NANOFILES_DEFAULT_SIZE,
    NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP, NanoFilesState,
};

use super::bridge::FilesHostBridge;
use super::fs_v2::map_tag_defs;
use super::routing::{
    default_initial_directory, map_new_file_templates, map_sort_field, map_view_mode,
    to_engine_sort,
};
use super::transfer_sync::PendingSelect;
use super::workspace::{PaneMeta, PendingConflict, PendingOpen, TabMeta};

pub(super) struct PendingFilesPrefCommit {
    pub(super) mutate: Box<dyn FnOnce(&mut NanoFilesPreferences) + Send>,
    pub(super) broadcast: bool,
    pub(super) refresh_settings: bool,
    pub(super) error_context: &'static str,
}

/// Strictly lazy host controller for a NanoFiles window.
///
/// Before `open_window()` is called for the first time, `engine`, `thumb_loader`, `sta_shell`,
/// and `drop_target` are all `None` (zero background threads, zero watchers, zero GPU).
pub struct FilesWindowController {
    pub(super) handle: AppHandle<NanoFilesState>,
    pub(super) self_weak: Weak<Mutex<Self>>,
    pub(super) bridge: Arc<dyn FilesHostBridge>,
    pub(super) is_headless: bool,
    pub(crate) is_open: bool,
    pub(super) hwnd: isize,
    pub(super) window_handle: Option<WindowHandle>,
    pub(super) drop_target: Option<OleDropTargetGuard>,
    pub(super) engine: Option<FilesEngine>,
    pub(super) thumb_loader: Option<FileThumbnailLoader>,
    pub(super) sta_shell: Option<Arc<StaShellWorker>>,
    pub(super) event_drain_scheduled: Arc<AtomicBool>,
    pub(super) thumb_drain_scheduled: Arc<AtomicBool>,
    pub(crate) prefs: NanoFilesPreferences,
    pub(crate) archive_enabled: bool,
    pub(crate) locale: UiLocale,
    pub(crate) dark: bool,
    pub(crate) reduce_transparency: bool,
    pub(crate) tiled_sidebar: bool,
    pub(super) view_mode: FilesViewMode,
    pub(super) sort_field: FilesSortField,
    pub(super) sort_dir: FilesSortDir,
    pub(super) folders_first: bool,
    pub(super) active_pane: usize,
    pub(super) panes: [PaneMeta; 1],
    pub(super) next_tab_id: u64,
    pub(super) volumes: Vec<VolumeInfo>,
    pub(super) portable_devices: Vec<VolumeInfo>,
    pub(super) remote_connections: Vec<RemoteConnectionProfile>,
    pub(super) smart_folders: Vec<SmartFolderDef>,
    pub(super) tag_defs: Vec<FileTagDef>,
    pub(super) known_folders: Vec<KnownFolderInfo>,
    pub(super) clipboard_paths: Vec<PathBuf>,
    pub(super) clipboard_cut: bool,
    pub(super) clipboard_sequence: u32,
    pub(super) pending_conflict: Option<PendingConflict>,
    pub(crate) pending_delete: Option<(Vec<PathBuf>, bool)>,
    pub(super) pending_select: Option<PendingSelect>,
    pub(super) next_scroll_nonce: u64,
    pub(super) pending_open: Option<PendingOpen>,
    pub(super) join_active_stage_on_present: bool,
    pub(super) last_shell_open: Option<std::time::Instant>,
    pub(super) quick_look_request_id: u64,
    pub(super) quick_look_path: Option<PathBuf>,
    pub(super) quick_look_stamp: Option<(i64, Option<u64>)>,
    pub(super) inline_preview_request_id: u64,
    pub(super) inline_preview_path: Option<PathBuf>,
    pub(super) inline_preview_stamp: Option<(i64, Option<u64>)>,
    pub(super) context_menu_target: Option<PathBuf>,
    pub(super) window_size_dip: (f32, f32),
    pub(super) window_scale: f32,
    pub(crate) visits: Vec<String>,
    pub(super) drop_bounds: FilesDropBounds,
    pub(super) shelf_hover: bool,
    pub(super) sidebar_drop_hover_path: Option<String>,
    pub(super) group_hover: Option<String>,
    pub(super) thumb_pixels: HashMap<PathBuf, (i64, Option<u64>, Pixels)>,
    pub(super) pending_pref_commits: Vec<PendingFilesPrefCommit>,
    pub(super) ops_v3: super::ops_v3::OpsV3ControllerState,
    pub(super) preview_v4: super::preview_v4::PreviewV4State,
}

impl FilesWindowController {
    /// Constructs a completely dormant controller with zero threads, watchers, or OS handles.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        handle: AppHandle<NanoFilesState>,
        bridge: Arc<dyn FilesHostBridge>,
        prefs: NanoFilesPreferences,
        locale: UiLocale,
        dark: bool,
        reduce_transparency: bool,
        tiled_sidebar: bool,
        is_headless: bool,
    ) -> Self {
        let placeholder = BrowseLocation::Local(PathBuf::new());
        let view_mode = map_view_mode(prefs.default_view);
        let sort_field = map_sort_field(prefs.default_sort);
        let folders_first = prefs.folders_first;
        let archive_enabled = bridge.archive_enabled();
        Self {
            handle,
            self_weak: Weak::new(),
            bridge,
            is_headless,
            is_open: false,
            hwnd: 0,
            window_handle: None,
            drop_target: None,
            engine: None,
            thumb_loader: None,
            sta_shell: None,
            event_drain_scheduled: Arc::new(AtomicBool::new(false)),
            thumb_drain_scheduled: Arc::new(AtomicBool::new(false)),
            visits: prefs.recent_directories.clone(),
            prefs,
            archive_enabled,
            locale,
            dark,
            reduce_transparency,
            tiled_sidebar,
            view_mode,
            sort_field,
            sort_dir: FilesSortDir::Desc,
            folders_first,
            active_pane: 0,
            panes: [PaneMeta::new(TabMeta::new(1, placeholder))],
            next_tab_id: 2,
            volumes: Vec::new(),
            portable_devices: Vec::new(),
            remote_connections: Vec::new(),
            smart_folders: Vec::new(),
            tag_defs: shell_files::tags::default_tag_defs(),
            known_folders: Vec::new(),
            clipboard_paths: Vec::new(),
            clipboard_cut: false,
            clipboard_sequence: 0,
            pending_conflict: None,
            pending_delete: None,
            pending_select: None,
            next_scroll_nonce: 0,
            pending_open: None,
            join_active_stage_on_present: false,
            last_shell_open: None,
            quick_look_request_id: 0,
            quick_look_path: None,
            quick_look_stamp: None,
            inline_preview_request_id: 0,
            inline_preview_path: None,
            inline_preview_stamp: None,
            context_menu_target: None,
            window_size_dip: NANOFILES_DEFAULT_SIZE,
            window_scale: 1.0,
            drop_bounds: FilesDropBounds::default(),
            shelf_hover: false,
            sidebar_drop_hover_path: None,
            group_hover: None,
            thumb_pixels: HashMap::new(),
            pending_pref_commits: Vec::new(),
            ops_v3: super::ops_v3::OpsV3ControllerState::default(),
            preview_v4: super::preview_v4::PreviewV4State::default(),
        }
    }

    pub(super) fn queue_pref_commit(
        &mut self,
        mutate: Box<dyn FnOnce(&mut NanoFilesPreferences) + Send>,
        broadcast: bool,
        refresh_settings: bool,
        error_context: &'static str,
    ) {
        self.pending_pref_commits.push(PendingFilesPrefCommit {
            mutate,
            broadcast,
            refresh_settings,
            error_context,
        });
    }

    pub(super) fn take_pending_pref_commits(
        &mut self,
    ) -> Option<(Arc<dyn FilesHostBridge>, Vec<PendingFilesPrefCommit>)> {
        if self.pending_pref_commits.is_empty() {
            return None;
        }
        let commits = std::mem::take(&mut self.pending_pref_commits);
        Some((Arc::clone(&self.bridge), commits))
    }

    /// Dispatches a UI action under the controller lock and flushes any queued preference
    /// commits strictly **after** releasing the mutex so synchronous settings broadcasts never
    /// re-enter a held lock.
    pub(crate) fn dispatch_action_and_flush(
        arc: &Arc<Mutex<Self>>,
        action: crate::ui::FilesAction,
        state: &mut NanoFilesState,
    ) {
        let weak = Arc::downgrade(arc);
        let pending = if let Ok(mut ctrl) = arc.lock() {
            ctrl.handle_action(action, state, &weak);
            ctrl.take_pending_pref_commits()
        } else {
            None
        };
        if let Some((bridge, commits)) = pending {
            Self::flush_pending_pref_commits(&weak, &bridge, commits);
        }
    }

    /// Flushes queued preference commits **after** releasing the [`FilesWindowController`] mutex.
    pub(super) fn flush_pending_pref_commits(
        weak: &Weak<Mutex<Self>>,
        bridge: &Arc<dyn FilesHostBridge>,
        commits: Vec<PendingFilesPrefCommit>,
    ) {
        for commit in commits {
            match bridge.commit_files_preferences(commit.mutate) {
                Ok((saved_prefs, changed)) => {
                    if let Some(arc) = weak.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        ctrl.prefs = saved_prefs.clone();
                    }
                    if commit.broadcast && changed {
                        bridge.broadcast_files_preferences(&saved_prefs);
                    }
                    if commit.refresh_settings {
                        bridge.refresh_settings_window();
                    }
                }
                Err(error) => {
                    eprintln!(
                        "[NanoFiles] Failed to save {}: {error}",
                        commit.error_context
                    );
                    let latest = bridge.files_preferences();
                    if let Some(arc) = weak.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        ctrl.apply_preferences(&latest);
                    }
                    if commit.refresh_settings {
                        bridge.refresh_settings_window();
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn has_live_engine(&self) -> bool {
        self.engine.is_some() || self.thumb_loader.is_some() || self.sta_shell.is_some()
    }

    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.is_open
    }

    /// Lazily boots `FilesEngine`, `FileThumbnailLoader`, and `StaShellWorker` on first open.
    pub(super) fn ensure_services_started(&mut self, self_weak: &Weak<Mutex<Self>>) {
        if self.is_headless {
            return;
        }
        if self.engine.is_none() {
            let weak_ev = Weak::clone(self_weak);
            let flag = Arc::new(AtomicBool::new(false));
            self.event_drain_scheduled = Arc::clone(&flag);
            let handle = self.handle.clone();
            let wake_cb: shell_files::FilesWakeCallback = Arc::new(move || {
                if flag.swap(true, Ordering::AcqRel) {
                    return;
                }
                let weak_ui = Weak::clone(&weak_ev);
                let flag_ui = Arc::clone(&flag);
                handle.update(move |state, _| {
                    flag_ui.store(false, Ordering::Release);
                    if let Some(arc) = weak_ui.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        ctrl.drain_engine_events(state, &weak_ui);
                    }
                });
            });
            match FilesEngine::new(Some(wake_cb)) {
                Ok(mut engine) => {
                    if let Some(provider) = self.bridge.index_search_provider() {
                        engine.set_index_search_provider(Some(provider));
                    }
                    self.init_engine_fs_v2(&mut engine);
                    self.init_engine_search_v2(&engine);
                    self.init_engine_op_v3(&engine, self_weak);
                    engine.refresh_volumes();
                    self.sta_shell = Some(engine.sta_worker());
                    self.engine = Some(engine);
                }
                Err(err) => eprintln!("[feat-files] NanoFiles FilesEngine::new failed: {err}"),
            }
        }
        if self.thumb_loader.is_none() {
            let loader = FileThumbnailLoader::start_default();
            let weak_th = Weak::clone(self_weak);
            let flag = Arc::new(AtomicBool::new(false));
            self.thumb_drain_scheduled = Arc::clone(&flag);
            let handle = self.handle.clone();
            loader.set_on_ready_wake(Arc::new(move || {
                if flag.swap(true, Ordering::AcqRel) {
                    return;
                }
                let weak_ui = Weak::clone(&weak_th);
                let flag_ui = Arc::clone(&flag);
                handle.update(move |state, _| {
                    flag_ui.store(false, Ordering::Release);
                    if let Some(arc) = weak_ui.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        ctrl.drain_ready_thumbnails(state);
                    }
                });
            }));
            self.thumb_loader = Some(loader);
        }
        if self.sta_shell.is_none() {
            if let Some(engine) = self.engine.as_ref() {
                self.sta_shell = Some(engine.sta_worker());
            } else if let Ok(worker) = StaShellWorker::spawn() {
                self.sta_shell = Some(Arc::new(worker));
            }
        }
    }

    fn prepare_open(&mut self, self_weak: &Weak<Mutex<Self>>) {
        if self.is_headless {
            return;
        }
        self.prefs = self.bridge.files_preferences();
        self.archive_enabled = self.bridge.archive_enabled();
        self.visits = self.bridge.load_or_init_visits(&self.prefs.recent_directories);
        self.dark = self.bridge.effective_dark_theme();
        self.reduce_transparency = self.bridge.effective_reduce_transparency();
        self.locale = self.bridge.locale();
        self.tiled_sidebar = self.bridge.tiled_sidebar();

        if self.known_folders.is_empty() {
            self.known_folders = shell_files::win_shell::enumerate_known_folders();
        }
        self.ensure_services_started(self_weak);
    }

    /// Enumerate first. A rejected or expired handoff must not create a window or tab.
    pub(super) fn prepare_shell_folder(
        &mut self,
        weak: &Weak<Mutex<Self>>,
        mut request: PendingOpen,
    ) {
        self.prepare_open(weak);
        self.join_active_stage_on_present = true;
        let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let filter = self.current_filter();
        if let Some(engine) = self.engine.as_mut() {
            request.generation = engine.navigate(request.location.clone(), sort, filter);
            self.pending_open = Some(request);
        }
    }

    pub fn open_window(&mut self, self_weak: &Weak<Mutex<Self>>, initial_path: Option<PathBuf>) {
        if self.is_headless {
            return;
        }
        let was_open = self.is_open;
        let has_initial_path = initial_path.is_some();
        let (target_loc, pending_select) = if let Some(path) = initial_path {
            let browse_archives = self.archive_enabled && self.prefs.browse_archives_as_folders;
            let is_browsable_archive = browse_archives && is_supported_archive(&path);
            if path.is_file() && !is_browsable_archive {
                let parent = path
                    .parent()
                    .map(Path::to_path_buf)
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(default_initial_directory);
                (Some(BrowseLocation::Local(parent)), Some(path))
            } else {
                (
                    Some(BrowseLocation::from_user_path(path, browse_archives)),
                    None,
                )
            }
        } else if !was_open
            || self.panes[0]
                .current()
                .is_none_or(|t| t.location.local_path().is_some_and(|p| p.as_os_str().is_empty()))
        {
            (
                Some(super::routing::startup_location(self.prefs.startup_location)),
                None,
            )
        } else {
            (None, None)
        };
        let open_new_tab = was_open && self.prefs.open_in_new_tab && has_initial_path;
        self.open_location_internal(self_weak, target_loc, pending_select, open_new_tab);
    }

    /// Opens or focuses NanoFiles directly at local directory `dir` and highlights `select`
    /// once enumeration completes, without entering archives or blocking on a shell ACK.
    pub fn reveal_in_window(
        &mut self,
        self_weak: &Weak<Mutex<Self>>,
        dir: PathBuf,
        select: Option<PathBuf>,
    ) {
        if self.is_headless {
            return;
        }
        let open_new_tab = self.is_open && self.prefs.open_in_new_tab;
        self.open_location_internal(
            self_weak,
            Some(BrowseLocation::Local(dir)),
            select,
            open_new_tab,
        );
    }

    fn open_location_internal(
        &mut self,
        self_weak: &Weak<Mutex<Self>>,
        target_loc: Option<BrowseLocation>,
        pending_select: Option<PathBuf>,
        new_tab: bool,
    ) {
        self.prepare_open(self_weak);
        if !self.is_open {
            self.panes[0] = PaneMeta::new(TabMeta::new(
                self.next_tab_id,
                BrowseLocation::Local(PathBuf::new()),
            ));
            self.next_tab_id += 1;
        }
        self.is_open = true;
        self.pending_select = pending_select.map(PendingSelect::single);

        let pane = self.active_pane;
        let navigating = target_loc.is_some();
        if let Some(loc) = target_loc {
            if new_tab {
                self.append_tab(pane, loc);
            } else {
                self.navigate_pane_internal(pane, loc, true);
            }
        } else {
            self.reload_active_pane(pane);
        }

        let weak_ui = Weak::clone(self_weak);
        self.handle.update(move |state, _| {
            if let Some(arc) = weak_ui.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.drain_engine_events(state, &weak_ui);
                ctrl.build_ui_sync_snapshot().apply_to(state);
                if navigating {
                    Self::reset_navigation_ui(state);
                }
                ctrl.sync_viewport_height(state);
            }
        });
        self.present_window();
    }

    pub(super) fn reset_navigation_ui(state: &mut NanoFilesState) {
        state.dismiss_popups();
        state.inline_rename_path = None;
        state.quick_look.visible = false;
        state.acl_takeover_banner = None;
        state.search_active = false;
        state.search_query.clear();
        state.search_edit = rune::TextEdit::default();
    }

    pub(super) fn present_window(&mut self) {
        if self.join_active_stage_on_present
            && self.hwnd != 0
            && shell_win32::is_live_window(self.hwnd)
        {
            self.join_active_stage_on_present = false;
            self.bridge.notify_own_app_join_active_stage(self.hwnd);
        }
        self.bridge.present_window(&self.handle, self.hwnd);
    }

    /// Stops watcher, cancels tasks, and releases transient engine & thumbnail cache memory.
    pub fn on_window_closed(&mut self) {
        self.save_visits();
        self.is_open = false;
        self.join_active_stage_on_present = false;
        self.shelf_hover = false;
        self.sidebar_drop_hover_path = None;
        self.group_hover = None;
        self.drop_bounds.clear_outbound_drag();
        self.pending_conflict = None;
        self.pending_delete = None;
        self.pending_open = None;
        self.last_shell_open = None;
        self.pending_select = None;
        self.quick_look_request_id = 0;
        self.quick_look_path = None;
        self.quick_look_stamp = None;
        self.inline_preview_request_id = 0;
        self.inline_preview_path = None;
        self.inline_preview_stamp = None;
        self.context_menu_target = None;
        self.reset_ops_v3_on_close();
        self.preview_v4.reset_on_close();
        self.thumb_pixels.clear();
        clear_archive_index_cache();
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                tab.raw_entries = Vec::new();
                tab.expanded_dirs.clear();
                tab.expanded_children.clear();
                tab.selected_paths.clear();
                tab.last_anchor_index = None;
                tab.generation = 0;
                tab.search_generation = 0;
                tab.search.clear_cached_entries();
            }
        }
        self.handle.update_if(|state, _| {
            for tab in &mut state.primary_pane.tabs {
                tab.entries = Vec::new();
                tab.selected_ids.clear();
                tab.focused_index = None;
                tab.column_levels = Vec::new();
                tab.column_preview = None;
                tab.pending_reveal = None;
                tab.pending_scroll_to = None;
                tab.loading = false;
            }
            state.shelf_items.clear();
            state.shelf_drag_hover = false;
            state.sidebar_drop_hover_path = None;
            state.group_hover = None;
            state.quick_look = FilesQuickLookState::default();
            state.inline_preview = None;
            state.inline_exif = None;
            state.inspector_loading = false;
            state.photo_meta.clear();
            state.recent_files.clear();
            state.transfers.clear();
            state.op_toasts.clear();
            state.uac_continuation = None;
            state.acl_takeover_banner = None;
            state.properties_modal = None;
            state.folder_compare = None;
            state.dismiss_popups();
            state.context_menu = FilesContextMenuState::default();
            state.dialog = FilesDialogState::None;
            state.marquee = None;
            state.marquee_base_ids.clear();
            state.internal_drag = None;
            state.outbound_drag_paths.clear();
            false
        });
        self.event_drain_scheduled = Arc::new(AtomicBool::new(false));
        self.thumb_drain_scheduled = Arc::new(AtomicBool::new(false));
        if let Some(mut engine) = self.engine.take() {
            engine.stop_watching();
            let loader = self.thumb_loader.take();
            let sta = self.sta_shell.take();
            let _ = std::thread::Builder::new()
                .name("nanofiles-teardown".into())
                .spawn(move || {
                    drop(loader);
                    drop(sta);
                    drop(engine);
                });
        } else {
            self.thumb_loader = None;
            self.sta_shell = None;
        }
    }

    pub fn apply_preferences(&mut self, prefs: &NanoFilesPreferences) {
        let prev_hidden = self.prefs.show_hidden_files;
        let prev_ext = self.prefs.show_extensions;
        let bookmarks_changed = self.prefs.custom_bookmarks != prefs.custom_bookmarks;
        self.prefs = prefs.clone();
        self.folders_first = prefs.folders_first;
        if !self.is_open {
            self.view_mode = map_view_mode(prefs.default_view);
            self.sort_field = map_sort_field(prefs.default_sort);
            return;
        }
        if prev_hidden != prefs.show_hidden_files {
            self.refresh_hidden_files();
        }
        let sidebar_prefs = prefs.clone();
        let (show_path_bar, compact_rows, folders_first) = (
            prefs.show_path_bar,
            prefs.compact_rows,
            prefs.folders_first,
        );
        let new_file_templates = map_new_file_templates(&prefs.new_file_templates);
        let sidebar = bookmarks_changed.then(|| self.build_full_sidebar_entries());
        let rebuilt_panes = (prev_ext != prefs.show_extensions).then(|| self.build_ui_pane());
        self.handle.update(move |state, _| {
            super::sidebar::sync_sidebar(&sidebar_prefs, state);
            state.show_path_bar = show_path_bar;
            state.compact_rows = compact_rows;
            state.folders_first = folders_first;
            state.new_file_templates = new_file_templates;
            if let Some(sb) = sidebar {
                state.sidebar_items = sb;
            }
            if let Some(pane) = rebuilt_panes {
                state.primary_pane = pane;
            }
        });
    }

    pub fn apply_archive_enabled(&mut self, enabled: bool) {
        self.archive_enabled = enabled;
        self.handle.update(move |state, _| {
            state.archive_enabled = enabled;
        });
    }

    pub fn sync_appearance(
        &mut self,
        dark: bool,
        reduce_transparency: bool,
        locale: UiLocale,
        tiled_sidebar: bool,
    ) {
        let locale_changed = self.locale != locale;
        self.dark = dark;
        self.reduce_transparency = reduce_transparency;
        self.locale = locale;
        self.tiled_sidebar = tiled_sidebar;
        if !self.is_open {
            return;
        }
        let sidebar = locale_changed.then(|| self.build_full_sidebar_entries());
        let tag_defs = locale_changed.then(|| map_tag_defs(&self.tag_defs, locale));
        let panes = locale_changed.then(|| self.build_ui_pane());
        self.handle.update(move |state, _| {
            state.dark = dark;
            state.reduce_transparency = reduce_transparency;
            state.locale = locale;
            state.tiled_sidebar = tiled_sidebar;
            if let Some(sb) = sidebar {
                state.sidebar_items = sb;
            }
            if let Some(tags) = tag_defs {
                state.tag_defs = tags;
            }
            if let Some(pane) = panes {
                state.primary_pane = pane;
            }
        });
    }

    pub(super) fn refresh_hidden_files(&mut self) {
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                tab.listing_stale = true;
                tab.expanded_dirs.clear();
                tab.expanded_children.clear();
            }
        }
        self.reload_active_pane(self.active_pane);
    }

    pub(super) fn current_filter(&self) -> FilterSpec {
        FilterSpec {
            query: String::new(),
            show_hidden: self.prefs.show_hidden_files,
            extension: None,
            min_size: None,
            max_size: None,
        }
    }

    pub(super) fn navigate_pane_internal(
        &mut self,
        pane_idx: usize,
        loc: BrowseLocation,
        record_history: bool,
    ) {
        let pane = pane_idx.min(self.panes.len() - 1);
        self.pending_open = None;
        let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let filter = self.current_filter();
        if loc == BrowseLocation::Home {
            super::windows::load_recent(&self.handle);
        }
        let gen_id = self
            .engine
            .as_mut()
            .map_or(0, |eng| eng.navigate(loc.clone(), sort, filter));
        if let Some(tab) = self.panes[pane].current_mut() {
            if tab.location != loc || record_history {
                tab.visit_pending = true;
                tab.filter = Default::default();
            }
            if record_history {
                tab.push_location(loc);
            } else {
                let same_location = tab.location == loc;
                tab.location = loc;
                if !same_location {
                    tab.expanded_dirs.clear();
                    tab.expanded_children.clear();
                    tab.selected_paths.clear();
                    tab.last_anchor_index = None;
                }
                tab.loading = true;
            }
            if tab.location == BrowseLocation::Home || gen_id == 0 {
                if tab.location == BrowseLocation::Home {
                    tab.raw_entries.clear();
                }
                tab.loading = false;
            }
            tab.search_generation = 0;
            tab.generation = gen_id;
            tab.listing_stale = false;
            tab.is_streaming_partial = false;
            tab.load_error = None;
            tab.vcs_branch = None;
        }
        self.sync_extra_watched_dirs(pane);
    }

    pub(super) fn sync_extra_watched_dirs(&mut self, pane_idx: usize) {
        let dirs: Vec<PathBuf> = self
            .panes
            .get(pane_idx)
            .and_then(|p| p.current())
            .map(|tab| tab.expanded_dirs.iter().cloned().collect())
            .unwrap_or_default();
        if let Some(eng) = self.engine.as_mut() {
            eng.set_extra_watched_dirs(dirs);
        }
    }

    pub(super) fn entry_stamp_for_path(&self, path: &Path) -> Option<(i64, Option<u64>)> {
        let key = super::workspace::normalize_win_path_key(path);
        for pane in &self.panes {
            for tab in &pane.tabs {
                if let Some(e) = tab
                    .raw_entries
                    .iter()
                    .find(|e| super::workspace::normalize_win_path_key(&e.path) == key)
                {
                    return Some((e.modified_unix_secs, e.size_bytes));
                }
                for children in tab.expanded_children.values() {
                    if let Some(e) = children
                        .iter()
                        .find(|e| super::workspace::normalize_win_path_key(&e.path) == key)
                    {
                        return Some((e.modified_unix_secs, e.size_bytes));
                    }
                }
            }
        }
        None
    }

    pub(super) fn clear_local_cut_state(&mut self, state: &mut NanoFilesState) {
        if self.clipboard_cut {
            self.clipboard_cut = false;
            self.clipboard_paths.clear();
        }
        state.cut_paths.clear();
    }

    pub(super) fn sync_viewport_height(&self, state: &mut NanoFilesState) {
        Self::update_viewport_height(self.window_size_dip.1, state);
    }

    fn update_viewport_height(height: f32, state: &mut NanoFilesState) {
        let top_tabs_h = if state.primary_pane.tabs.len() >= 2 {
            NANOFILES_TAB_BAR_HEIGHT_DIP
        } else {
            0.0
        };
        let header_h =
            top_tabs_h + NANOFILES_TOOLBAR_HEIGHT_DIP + NANOFILES_COMMAND_BAR_HEIGHT_DIP;
        state.viewport_height = (height - header_h).max(160.0);
    }

    pub(super) fn reload_active_pane(&mut self, pane_idx: usize) {
        let pane = pane_idx.min(self.panes.len() - 1);
        let loc = self.panes[pane].current().map(|t| t.location.clone());
        if let Some(loc) = loc {
            self.navigate_pane_internal(pane, loc, false);
        }
    }

    /// Forces an immediate fresh reload of the active pane (F5 / Ctrl+R / Refresh button):
    /// re-registers the OS directory watcher, clears stale thumbnails and archive caches,
    /// refreshes sidebar volumes, and reloads expanded outline folders or active search results.
    pub(super) fn refresh_active_pane(
        &mut self,
        pane_idx: usize,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let pane = pane_idx.min(self.panes.len() - 1);
        self.pending_open = None;
        let Some(loc) = self.panes[pane].current().map(|t| t.location.clone()) else {
            return;
        };

        if let Some(dir) = loc.local_path() {
            let dir_key = super::workspace::normalize_win_path_key(dir);
            self.thumb_pixels.retain(|path, _| {
                path.parent().is_none_or(|parent| {
                    super::workspace::normalize_win_path_key(parent) != dir_key
                })
            });
        }
        if matches!(loc, BrowseLocation::Archive(_)) {
            clear_archive_index_cache();
        }
        if let Some(eng) = self.engine.as_ref() {
            eng.refresh_volumes();
        }
        if loc == BrowseLocation::Home {
            super::windows::load_recent(&self.handle);
            self.sync_pane_into_ui(pane, state);
            return;
        }
        if state.search_active && !state.search_query.trim().is_empty() {
            let query = state.search_query.clone();
            self.trigger_search(&query, state);
            return;
        }

        let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let filter = self.current_filter();
        let gen_id = self
            .engine
            .as_mut()
            .map_or(0, |eng| eng.refresh(loc.clone(), sort, filter));
        if let Some(tab) = self.panes[pane].current_mut() {
            tab.search_generation = 0;
            tab.generation = gen_id;
            tab.listing_stale = false;
            tab.loading = gen_id != 0;
        }
        self.sync_extra_watched_dirs(pane);
        self.refresh_expanded_dirs(pane, None, self_weak);
        self.sync_pane_into_ui(pane, state);
    }
}
