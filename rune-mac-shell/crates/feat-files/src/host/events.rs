//! Asynchronous `FilesEvent` draining, thumbnail backfilling, Quick Look WIC decoding,
//! and UI snapshot synchronization for `FilesWindowController`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};

use nano_config::NanoFilesPreferences;
use nano_i18n::UiLocale;
use rune::Pixels;
use shell_files::fs_listing::{build_expanded_tree, list_directory};
use shell_files::{BrowseLocation, DirSnapshot, FileEntry, FilesEvent, PreviewContent, TransferKind};
use shell_win32::{
    FileIconLookup, FileIconRequest, decode_photo_file_rgba, is_thumbnail_image_extension,
};

use crate::ui::{
    FilesEntryItem, FilesFilter, FilesNewTemplateItem, FilesPaneState, FilesShelfItem,
    FilesSidebarEntry, FilesSortDir, FilesSortField, FilesTabState, FilesTagDef, FilesViewMode,
    NanoFilesState, QuickLookPreviewKind,
};

use super::controller::FilesWindowController;
use super::fs_v2::map_tag_defs;
use super::mapping::{
    build_breadcrumbs, format_file_size, format_status_text, map_file_entry, map_preview_content,
    map_shelf_item, map_transfer_progress, tab_title_for_location,
};
use super::routing::{map_new_file_templates, to_engine_sort};
use super::transfer_sync::PendingSelectOutcome;
use super::workspace::{TabMeta, normalize_win_path_key};

const THUMB_TARGET_LIST_PX: u32 = 48;
const THUMB_TARGET_GRID_PX: u32 = 128;
const THUMB_PREFETCH_LIMIT: usize = 64;
const MAX_UI_THUMB_PIXELS: usize = 256;

pub(super) struct UiSyncSnapshot {
    locale: UiLocale,
    dark: bool,
    reduce_transparency: bool,
    tiled_sidebar: bool,
    view_mode: FilesViewMode,
    sort_field: FilesSortField,
    sort_dir: FilesSortDir,
    folders_first: bool,
    archive_enabled: bool,
    active_pane: usize,
    sidebar_prefs: NanoFilesPreferences,
    quick_access: Vec<String>,
    show_path_bar: bool,
    new_file_templates: Vec<FilesNewTemplateItem>,
    compact_rows: bool,
    sidebar_items: Vec<FilesSidebarEntry>,
    tag_defs: Vec<FilesTagDef>,
    shelf_items: Vec<FilesShelfItem>,
    cut_paths: Vec<String>,
    primary_pane: FilesPaneState,
}

impl UiSyncSnapshot {
    pub(super) fn apply_to(self, state: &mut NanoFilesState) {
        state.locale = self.locale;
        state.dark = self.dark;
        state.reduce_transparency = self.reduce_transparency;
        state.tiled_sidebar = self.tiled_sidebar;
        state.view_mode = self.view_mode;
        state.sort_field = self.sort_field;
        state.sort_dir = self.sort_dir;
        state.folders_first = self.folders_first;
        state.archive_enabled = self.archive_enabled;
        state.active_pane = self.active_pane;
        super::sidebar::sync_sidebar(&self.sidebar_prefs, state);
        state.show_path_bar = self.show_path_bar;
        state.new_file_templates = self.new_file_templates;
        state.compact_rows = self.compact_rows;
        state.sidebar_items = self.sidebar_items;
        state.tag_defs = self.tag_defs;
        state.quick_access = self.quick_access;
        state.shelf_items = self.shelf_items;
        state.cut_paths = self.cut_paths;
        state.primary_pane = self.primary_pane;
    }
}

impl FilesWindowController {
    pub(super) fn drain_engine_events(
        &mut self,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let events = match self.engine.as_ref() {
            Some(eng) => eng.poll_events(),
            None => return,
        };
        let mut changed_dirs = Vec::new();
        let mut completed_transfers: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        let mut transfer_finished = false;
        for ev in events {
            match ev {
                FilesEvent::DirSnapshotChunk(snap) => self.apply_dir_snapshot(snap, false, state),
                FilesEvent::DirLoaded(snap) => self.apply_dir_snapshot(snap, false, state),
                FilesEvent::SearchCompleted(snap) => self.apply_dir_snapshot(snap, true, state),
                FilesEvent::DirLoadError {
                    generation,
                    location,
                    error,
                } => {
                    self.record_dir_load_error(generation, location, error, state);
                }
                FilesEvent::SearchError { .. } => {
                    if let Some(tab) = state.active_tab_mut() {
                        tab.loading = false;
                    }
                }
                FilesEvent::DirectoryChanged(dir) => changed_dirs.push(dir),
                FilesEvent::FolderSizeComputed(res) => {
                    self.apply_folder_size(&res.path, res.total_bytes, state);
                }
                FilesEvent::PreviewReady {
                    request_id,
                    path,
                    content,
                } => {
                    self.apply_preview_ready(request_id, path, content, state, self_weak);
                }
                FilesEvent::PreviewError {
                    request_id, error, ..
                } => {
                    if request_id == self.quick_look_request_id {
                        state.quick_look.preview_kind = QuickLookPreviewKind::Meta { detail: error };
                    }
                    if request_id == self.inline_preview_request_id {
                        state.inline_preview = None;
                    }
                }
                FilesEvent::TransferUpdated(progress) => {
                    let status = map_transfer_progress(&progress, self.locale);
                    if let Some(existing) = state
                        .transfers
                        .iter_mut()
                        .find(|t| t.task_id == status.task_id)
                    {
                        *existing = status.clone();
                    } else {
                        state.transfers.push(status.clone());
                    }
                    if status.finished {
                        transfer_finished = true;
                        for dir in &progress.source_dirs {
                            changed_dirs.push(dir.clone());
                        }
                        if let Some(dest) = &progress.dest_dir {
                            changed_dirs.push(dest.clone());
                        }
                        if matches!(progress.kind, TransferKind::Copy | TransferKind::Move)
                            && let Some(dest) = progress.dest_dir.clone()
                        {
                            if progress.kind == TransferKind::Move
                                && progress.source_dirs.len() == 1
                                && let Some(eng) = self.engine.as_ref()
                            {
                                let src_dir = &progress.source_dirs[0];
                                let moved: Vec<(PathBuf, PathBuf)> = progress
                                    .created_paths
                                    .iter()
                                    .filter_map(|dst| {
                                        dst.file_name()
                                            .map(|n| (src_dir.join(n), dst.clone()))
                                    })
                                    .collect();
                                if !moved.is_empty() {
                                    eng.notify_paths_moved_for_tags(&moved);
                                }
                            }
                            completed_transfers.push((dest, progress.created_paths.clone()));
                        }
                    }
                }
                FilesEvent::VolumesRefreshed {
                    volumes,
                    known_folders,
                } => {
                    self.volumes = volumes;
                    if !known_folders.is_empty() {
                        self.known_folders = known_folders;
                    }
                    state.sidebar_items = self.build_full_sidebar_entries();
                }
                ev @ (FilesEvent::DirDeltaApplied(_)
                | FilesEvent::ArchivePasswordRequired { .. }
                | FilesEvent::VcsStatusesUpdated { .. }
                | FilesEvent::TagsUpdated { .. }
                | FilesEvent::RemoteConnectionsUpdated(_)
                | FilesEvent::PortableDevicesUpdated(_)) => {
                    self.handle_fs_v2_event(ev, state, self_weak);
                }
                FilesEvent::UndoStackChanged { .. } | FilesEvent::ActionError { .. } => {}
            }
        }
        if !completed_transfers.is_empty() {
            self.handle_completed_transfers(completed_transfers, state, self_weak);
        }
        if transfer_finished || !changed_dirs.is_empty() {
            self.apply_directory_changes(
                &changed_dirs,
                transfer_finished,
                state,
                self_weak,
                true,
            );
        }
    }

    pub(super) fn on_external_dirs_changed(
        &mut self,
        dirs: &[PathBuf],
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if self.is_open && !dirs.is_empty() {
            self.apply_directory_changes(dirs, false, state, self_weak, false);
        }
    }

    pub(super) fn refresh_on_window_focus(
        &mut self,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.is_open || self.is_headless {
            return;
        }
        let pane = self.active_pane;
        let should_reload = self.panes[pane]
            .current()
            .is_some_and(|t| !t.loading && t.location.local_path().is_some());
        if should_reload {
            if state.search_active && !state.search_query.trim().is_empty() {
                let query = state.search_query.clone();
                self.trigger_search(&query, state);
            } else {
                self.reload_active_pane(pane);
                self.refresh_expanded_dirs(pane, None, self_weak);
            }
        } else if self.panes[pane]
            .current()
            .is_some_and(|t| t.location == BrowseLocation::Home)
        {
            super::windows::load_recent(&self.handle);
        }
    }

    pub(super) fn apply_directory_changes(
        &mut self,
        changed_dirs: &[PathBuf],
        force_active_reload: bool,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
        broadcast_to_siblings: bool,
    ) {
        let mut unique_dirs = Vec::new();
        let mut changed_keys = HashSet::new();
        for dir in changed_dirs {
            let key = normalize_win_path_key(dir);
            if !key.is_empty() && changed_keys.insert(key) {
                unique_dirs.push(dir.clone());
            }
        }

        for pane_idx in 0..self.panes.len() {
            let active_idx = self.panes[pane_idx]
                .active_tab
                .min(self.panes[pane_idx].tabs.len().saturating_sub(1));
            for (tab_idx, tab) in self.panes[pane_idx].tabs.iter_mut().enumerate() {
                if tab_idx == active_idx {
                    continue;
                }
                if tab
                    .location
                    .local_path()
                    .is_some_and(|p| changed_keys.contains(&normalize_win_path_key(p)))
                {
                    tab.listing_stale = true;
                }
            }

            let active_is_home = self.panes[pane_idx]
                .current()
                .is_some_and(|t| t.location == BrowseLocation::Home);
            if active_is_home {
                super::windows::load_recent(&self.handle);
                continue;
            }

            let active_local_key = self.panes[pane_idx]
                .current()
                .and_then(|t| t.location.local_path())
                .map(normalize_win_path_key);
            let active_matches = active_local_key.as_ref().is_some_and(|key| {
                changed_keys.contains(key)
                    || (state.search_active
                        && changed_keys.iter().any(|changed| {
                            changed == key
                                || if key.ends_with('\\') {
                                    changed.starts_with(key.as_str())
                                } else {
                                    changed
                                        .strip_prefix(key.as_str())
                                        .is_some_and(|rest| rest.starts_with('\\'))
                                }
                        }))
            });

            if (force_active_reload && pane_idx == self.active_pane) || active_matches {
                if state.search_active && !state.search_query.trim().is_empty() {
                    let query = state.search_query.clone();
                    self.trigger_search(&query, state);
                } else {
                    self.reload_active_pane(pane_idx);
                    self.refresh_expanded_dirs(pane_idx, None, self_weak);
                }
            } else if !changed_keys.is_empty() {
                self.refresh_expanded_dirs(pane_idx, Some(&changed_keys), self_weak);
            }
        }

        if broadcast_to_siblings && !unique_dirs.is_empty() {
            super::instances::broadcast_dirs_changed(self_weak, unique_dirs);
        }
    }

    pub(super) fn refresh_expanded_dirs(
        &mut self,
        pane_idx: usize,
        filter_keys: Option<&HashSet<String>>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let pane = pane_idx.min(self.panes.len() - 1);
        let Some(tab) = self.panes[pane].current_mut() else {
            return;
        };
        if tab.expanded_dirs.is_empty() {
            return;
        }
        let dirs: Vec<PathBuf> = tab
            .expanded_dirs
            .iter()
            .filter(|dir| {
                filter_keys.is_none_or(|keys| keys.contains(&normalize_win_path_key(dir)))
            })
            .cloned()
            .collect();
        if dirs.is_empty() {
            return;
        }
        let expected_gen = tab.generation;
        let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let filter = self.current_filter();
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let _ = std::thread::Builder::new()
            .name("nanofiles-refresh-expanded".into())
            .spawn(move || {
                let mut updates = Vec::with_capacity(dirs.len());
                for dir in dirs {
                    let entries = list_directory(&dir, sort, &filter, expected_gen, None)
                        .ok()
                        .map(|snap| snap.entries);
                    updates.push((dir, entries));
                }
                handle.update(move |st, _| {
                    if let Some(arc) = weak.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        let mut changed = false;
                        if let Some(tab) = ctrl.panes[pane].current_mut()
                            && tab.generation == expected_gen
                        {
                            for (dir, entries) in updates {
                                if !tab.expanded_dirs.contains(&dir) {
                                    continue;
                                }
                                match entries {
                                    Some(items) => {
                                        tab.expanded_children.insert(dir, items);
                                    }
                                    None => {
                                        tab.expanded_dirs.remove(&dir);
                                        tab.expanded_children.remove(&dir);
                                    }
                                }
                                changed = true;
                            }
                        }
                        if changed {
                            ctrl.sync_extra_watched_dirs(pane);
                            ctrl.sync_pane_into_ui(pane, st);
                            ctrl.sync_inline_preview(st);
                        }
                    }
                });
            });
    }

    pub(super) fn reject_shell_folder(&mut self) {
        self.pending_open = None;
        self.join_active_stage_on_present = false;
        if self.is_open {
            self.reload_active_pane(self.active_pane);
        } else {
            self.on_window_closed();
        }
    }

    fn commit_shell_folder(
        &mut self,
        snap: &DirSnapshot,
        request: super::workspace::PendingOpen,
    ) -> Option<std::sync::mpsc::SyncSender<bool>> {
        if request.location != snap.location || std::time::Instant::now() >= request.deadline {
            return None;
        }
        let (selected, anchor) = TabMeta::external_selection(&snap.entries, &request.selection)?;
        let pane = self.active_pane;
        if self.is_open && self.prefs.open_in_new_tab {
            self.insert_tab(pane, snap.location.clone());
        } else {
            self.panes[pane].current_mut()?.push_location(snap.location.clone());
        }
        let tab = self.panes[pane].current_mut()?;
        tab.generation = snap.generation;
        tab.search_generation = 0;
        tab.listing_stale = false;
        tab.visit_pending = true;
        tab.filter = Default::default();
        tab.selected_paths = selected;
        tab.last_anchor_index = anchor;
        self.is_open = true;
        self.last_shell_open = Some(request.deadline);
        self.pending_select = None;
        Some(request.reply)
    }

    pub(super) fn apply_dir_snapshot(
        &mut self,
        snap: DirSnapshot,
        is_search: bool,
        state: &mut NanoFilesState,
    ) {
        let mut completion = None;
        if !is_search
            && self.pending_open.as_ref().is_some_and(|r| r.generation == snap.generation)
            && let Some(request) = self.pending_open.take()
        {
            completion = self.commit_shell_folder(&snap, request);
            if completion.is_none() {
                self.reject_shell_folder();
                return;
            }
        }
        let mut matched = None;
        let is_network = snap.is_network_path;
        let is_partial = snap.is_partial;
        let mut entries_opt = Some(snap.entries);
        let pending_sel = self.pending_select.clone();
        let mut pending_outcome = PendingSelectOutcome::Untouched;
        for (pane_idx, pane) in self.panes.iter_mut().enumerate() {
            for (tab_idx, tab) in pane.tabs.iter_mut().enumerate() {
                let gen_ok = if is_search {
                    tab.search_generation == snap.generation
                } else {
                    tab.generation == snap.generation && tab.location == snap.location
                };
                if gen_ok {
                    if let Some(moved) = entries_opt.take() {
                        tab.raw_entries = moved;
                    }
                    if !is_partial
                        && !is_search
                        && tab.location == snap.location
                        && std::mem::take(&mut tab.visit_pending)
                        && let BrowseLocation::Local(path) = &tab.location
                        && path.is_absolute()
                    {
                        let path = path.to_string_lossy().into_owned();
                        if self.is_headless {
                            self.visits.insert(0, path);
                            self.visits.truncate(64);
                        } else {
                            self.visits = super::windows::record_visit(self.bridge.as_ref(), path);
                        }
                        state.quick_access = super::sidebar::frequent_directories(&self.visits);
                    }
                    tab.is_network_path = is_network;
                    tab.loading = is_partial;
                    tab.is_streaming_partial = is_partial;
                    tab.load_error = None;
                    if completion.is_none() && !is_partial {
                        pending_outcome = tab.reconcile_selection(pending_sel.as_ref(), is_search);
                    }
                    matched = Some((pane_idx, tab_idx));
                    break;
                }
            }
            if matched.is_some() {
                break;
            }
        }
        if !is_partial
            && matches!(
                pending_outcome,
                PendingSelectOutcome::Matched | PendingSelectOutcome::ConsumedEmpty
            )
        {
            self.pending_select = None;
        }
        let Some((pane_idx, tab_idx)) = matched else {
            return;
        };
        if is_partial {
            self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
            return;
        }
        self.prune_stale_thumbnails();
        if !is_network && self.prefs.show_thumbnails {
            self.enqueue_thumbnails_for_pane(pane_idx);
        }
        if !is_network
            && !is_search
            && let Some(eng) = self.engine.as_ref()
            && let Some(tab) = self.panes[pane_idx].current()
        {
            if let BrowseLocation::Local(dir) = &tab.location
                && tab.location.is_os_shell_safe()
            {
                eng.trigger_vcs_scan(dir.clone());
            }
            if self.prefs.calculate_folder_sizes {
                for entry in tab.raw_entries.iter().filter(|e| e.is_dir).take(16) {
                    let _ = eng.request_folder_size(entry.path.clone());
                }
            }
        }
        if let Some(reply) = completion {
            // Commit the loaded directory and its mount callback in a single UI update.
            // A previously queued loading snapshot can otherwise erase the reply.
            self.build_ui_sync_snapshot().apply_to(state);
            Self::reset_navigation_ui(state);
            self.sync_viewport_height(state);
            if let Some(tab) = state.active_tab_mut() {
                tab.pending_reveal = Some((snap.generation, reply));
                self.present_window();
            }
        } else {
            self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
            if pending_outcome == PendingSelectOutcome::Matched {
                self.trigger_scroll_to_selection(pane_idx, tab_idx, state);
            }
        }
        self.sync_quick_look_after_reload(state);
        self.sync_inline_preview(state);
    }

    pub(super) fn sync_quick_look_after_reload(&mut self, state: &mut NanoFilesState) {
        if !state.quick_look.visible {
            return;
        }
        let Some(path) = self.quick_look_path.clone() else {
            return;
        };
        if !path.exists() {
            state.quick_look.visible = false;
            self.quick_look_path = None;
            self.quick_look_stamp = None;
            return;
        }
        let new_stamp = self.entry_stamp_for_path(&path);
        if new_stamp.is_some() && new_stamp != self.quick_look_stamp {
            let path_key = normalize_win_path_key(&path);
            let updated_item = state.active_tab().and_then(|tab| {
                tab.entries
                    .iter()
                    .find(|e| normalize_win_path_key(Path::new(&e.path)) == path_key)
                    .cloned()
            });
            if let Some(item) = updated_item {
                self.show_quick_look(item, state);
            }
        }
    }

    pub(super) fn clear_loading_for_generation(&mut self, generation: u64, state: &mut NanoFilesState) {
        if self
            .pending_open
            .as_ref()
            .is_some_and(|r| r.generation == generation)
        {
            self.reject_shell_folder();
            return;
        }
        for pane_idx in 0..self.panes.len() {
            if let Some(tab) = self.panes[pane_idx].current_mut()
                && tab.generation == generation
            {
                tab.loading = false;
                self.sync_pane_into_ui(pane_idx, state);
            }
        }
    }

    fn apply_folder_size(&mut self, path: &Path, total_bytes: u64, state: &mut NanoFilesState) {
        let path_str = path.to_string_lossy().into_owned();
        let label = format_file_size(Some(total_bytes));
        if let Some(tab) = state.primary_pane.current_tab_mut()
            && let Some(entry) = tab.entries.iter_mut().find(|e| e.path == path_str)
        {
            entry.size_label = label;
        }
    }

    fn apply_preview_ready(
        &mut self,
        request_id: u64,
        path: PathBuf,
        content: PreviewContent,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let matches_ql = request_id == self.quick_look_request_id && state.quick_look.visible;
        let matches_inline = request_id == self.inline_preview_request_id
            || (self.inline_preview_path.as_ref() == Some(&path)
                && (self.view_mode == FilesViewMode::Columns || state.inspector_visible));
        if !matches_ql && !matches_inline {
            return;
        }
        let path_str = path.to_string_lossy().into_owned();
        if let PreviewContent::Image { width, height, .. } = &content {
            let cached = self.thumb_pixels.get(&path).map(|(_, _, px)| px.clone());
            if matches_ql {
                state.quick_look.preview_kind =
                    QuickLookPreviewKind::Image(cached.clone(), *width, *height);
            }
            if matches_inline {
                state.inline_preview = Some((
                    path_str.clone(),
                    QuickLookPreviewKind::Image(cached, *width, *height),
                ));
            }
            let handle = self.handle.clone();
            let weak = Weak::clone(self_weak);
            let w = *width;
            let h = *height;
            let decoded_path = path.clone();
            self.bridge.submit_background(Box::new(move || {
                if let Ok(decoded) = decode_photo_file_rgba(&decoded_path, 960) {
                    let px = Pixels::from_rgba(decoded.width, decoded.height, decoded.rgba);
                    handle.update(move |st, _| {
                        let (still_ql, still_inline) = weak
                            .upgrade()
                            .and_then(|arc| {
                                arc.lock().ok().map(|c| {
                                    let ql_ok = c.quick_look_request_id == request_id;
                                    let inline_ok = c.inline_preview_request_id == request_id
                                        || c.inline_preview_path.as_ref() == Some(&decoded_path);
                                    (ql_ok, inline_ok)
                                })
                            })
                            .unwrap_or((false, false));
                        let (real_w, real_h) = if w > 0 && h > 0 {
                            (w, h)
                        } else {
                            (decoded.width, decoded.height)
                        };
                        if still_ql && st.quick_look.visible {
                            st.quick_look.preview_kind =
                                QuickLookPreviewKind::Image(Some(px.clone()), real_w, real_h);
                        }
                        if still_inline
                            && (st.view_mode == FilesViewMode::Columns || st.inspector_visible)
                        {
                            st.inline_preview = Some((
                                path_str,
                                QuickLookPreviewKind::Image(Some(px), real_w, real_h),
                            ));
                        }
                    });
                }
            }));
        } else {
            let kind = map_preview_content(&content, self.locale, None);
            if matches_ql {
                state.quick_look.preview_kind = kind.clone();
            }
            if matches_inline {
                state.inline_preview = Some((path_str, kind));
            }
        }
    }

    fn insert_ui_thumbnail(&mut self, path: PathBuf, stamp: (i64, Option<u64>), px: Pixels) {
        if self.thumb_pixels.len() >= MAX_UI_THUMB_PIXELS && !self.thumb_pixels.contains_key(&path)
        {
            self.prune_stale_thumbnails();
            if self.thumb_pixels.len() >= MAX_UI_THUMB_PIXELS {
                self.thumb_pixels.clear();
            }
        }
        self.thumb_pixels.insert(path, (stamp.0, stamp.1, px));
    }

    fn prune_stale_thumbnails(&mut self) {
        if self.thumb_pixels.is_empty() {
            return;
        }
        let mut live_stamps: HashMap<&Path, (i64, Option<u64>)> = HashMap::new();
        for pane in &self.panes {
            for tab in &pane.tabs {
                for entry in &tab.raw_entries {
                    if !entry.is_dir {
                        live_stamps.insert(
                            entry.path.as_path(),
                            (entry.modified_unix_secs, entry.size_bytes),
                        );
                    }
                }
                for children in tab.expanded_children.values() {
                    for entry in children {
                        if !entry.is_dir {
                            live_stamps.insert(
                                entry.path.as_path(),
                                (entry.modified_unix_secs, entry.size_bytes),
                            );
                        }
                    }
                }
            }
        }
        self.thumb_pixels.retain(|path, (mtime, size, _)| {
            live_stamps
                .get(path.as_path())
                .is_some_and(|&(cur_m, cur_s)| cur_m == *mtime && cur_s == *size)
        });
    }

    fn enqueue_thumbnails_for_pane(&mut self, pane_idx: usize) {
        let Some(loader) = self.thumb_loader.as_ref() else {
            return;
        };
        let target_px = match self.view_mode {
            FilesViewMode::Grid => THUMB_TARGET_GRID_PX,
            FilesViewMode::List | FilesViewMode::Columns => THUMB_TARGET_LIST_PX,
        };
        let mut hits = Vec::new();
        if let Some(tab) = self.panes[pane_idx].current() {
            for entry in tab
                .raw_entries
                .iter()
                .filter(|e| !e.is_dir && !e.cloud_state.is_online_only())
                .take(THUMB_PREFETCH_LIMIT)
            {
                if !is_thumbnail_image_extension(&entry.path) {
                    continue;
                }
                let mtime_ns = u128::try_from(entry.modified_unix_secs.max(0))
                    .unwrap_or(0)
                    .saturating_mul(1_000_000_000);
                if let FileIconLookup::Hit(rgba) =
                    loader.resolve_or_enqueue_thumbnail(&entry.path, mtime_ns, target_px)
                    && rgba.width > 0
                    && rgba.height > 0
                {
                    let px = Pixels::from_rgba(rgba.width, rgba.height, rgba.pixels);
                    hits.push((
                        entry.path.clone(),
                        (entry.modified_unix_secs, entry.size_bytes),
                        px,
                    ));
                }
            }
        }
        for (path, stamp, px) in hits {
            self.insert_ui_thumbnail(path, stamp, px);
        }
    }

    pub(super) fn drain_ready_thumbnails(&mut self, state: &mut NanoFilesState) {
        let ready = match self.thumb_loader.as_ref() {
            Some(loader) => loader.drain_ready(),
            None => return,
        };
        if ready.is_empty() {
            return;
        }
        let mut updated_paths = HashMap::<String, Pixels>::new();
        for item in ready {
            if let (FileIconRequest::Thumbnail { path, .. }, Some(rgba)) = (item.request, item.icon)
                && rgba.width > 0
                && rgba.height > 0
            {
                let px = Pixels::from_rgba(rgba.width, rgba.height, rgba.pixels);
                let stamp = self.entry_stamp_for_path(&path).unwrap_or((0, None));
                updated_paths.insert(path.to_string_lossy().into_owned(), px.clone());
                self.insert_ui_thumbnail(path, stamp, px);
            }
        }
        if updated_paths.is_empty() {
            return;
        }
        if let Some(tab) = state.primary_pane.current_tab_mut() {
            for entry in &mut tab.entries {
                if let Some(px) = updated_paths.get(&entry.path) {
                    entry.thumbnail = Some(px.clone());
                }
            }
        }
    }

    pub(super) fn build_ui_tab(&self, tab: &TabMeta) -> FilesTabState {
        let flat: Cow<'_, [FileEntry]> = if tab.expanded_dirs.is_empty() {
            Cow::Borrowed(&tab.raw_entries)
        } else {
            Cow::Owned(build_expanded_tree(
                &tab.raw_entries,
                &tab.expanded_children,
                6,
            ))
        };
        let entries: Vec<FilesEntryItem> = flat
            .iter()
            .filter(|entry| match tab.filter {
                FilesFilter::All => true,
                FilesFilter::Files => !entry.is_dir,
                FilesFilter::Folders => entry.is_dir,
            })
            .map(|e| {
                let thumb = self
                    .thumb_pixels
                    .get(&e.path)
                    .filter(|(m, s, _)| *m == e.modified_unix_secs && *s == e.size_bytes)
                    .map(|(_, _, px)| px.clone());
                map_file_entry(e, self.locale, self.prefs.show_extensions, thumb)
            })
            .collect();
        let selected_ids: Vec<String> = tab
            .selected_paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let title = tab_title_for_location(&tab.location, self.locale);
        let path_str = tab.location.to_string();
        FilesTabState {
            id: tab.id,
            title,
            path: path_str,
            breadcrumbs: build_breadcrumbs(&tab.location, self.locale),
            status_text: format_status_text(entries.len(), selected_ids.len(), self.locale),
            entries,
            selected_ids,
            filter: tab.filter,
            focused_index: tab.last_anchor_index,
            can_go_back: tab.can_go_back(),
            can_go_forward: tab.can_go_forward(),
            can_go_up: tab.can_go_up(),
            scroll_offset: 0.0,
            pending_reveal: None,
            pending_scroll_to: None,
            loading: tab.loading,
            is_home: tab.location == BrowseLocation::Home,
            is_archive_view: matches!(tab.location, BrowseLocation::Archive(_)),
            is_archive_writable: matches!(
                &tab.location,
                BrowseLocation::Archive(uri)
                    if shell_files::archive::is_archive_writable(&uri.archive_path)
            ),
            is_streaming_partial: tab.is_streaming_partial,
            load_error: tab.load_error.clone(),
            vcs_branch: tab.vcs_branch.clone(),
            column_levels: Vec::new(),
            column_preview: None,
        }
    }

    pub(super) fn build_ui_pane(&self) -> FilesPaneState {
        let pane = &self.panes[0];
        FilesPaneState {
            tabs: pane.tabs.iter().map(|t| self.build_ui_tab(t)).collect(),
            active_tab: pane.active_tab.min(pane.tabs.len().saturating_sub(1)),
        }
    }

    pub(super) fn sync_pane_into_ui(&self, pane_idx: usize, state: &mut NanoFilesState) {
        let active_idx = self.panes[0]
            .active_tab
            .min(self.panes[0].tabs.len().saturating_sub(1));
        self.sync_pane_tab_into_ui(pane_idx, active_idx, state);
    }

    pub(super) fn sync_pane_tab_into_ui(
        &self,
        _pane_idx: usize,
        dirty_tab_idx: usize,
        state: &mut NanoFilesState,
    ) {
        let p = &self.panes[0];
        let active_tab = p.active_tab.min(p.tabs.len().saturating_sub(1));
        let target_pane = &mut state.primary_pane;
        let same_tab_ids = target_pane.tabs.len() == p.tabs.len()
            && target_pane
                .tabs
                .iter()
                .zip(&p.tabs)
                .all(|(ui_tab, meta)| ui_tab.id == meta.id);
        if same_tab_ids {
            if let Some(meta) = p.tabs.get(dirty_tab_idx) {
                let prev = target_pane.tabs.get(dirty_tab_idx).map(|prev| {
                    (
                        prev.path.clone(),
                        prev.scroll_offset,
                        prev.pending_scroll_to,
                    )
                });
                let mut next = self.build_ui_tab(meta);
                if let Some((prev_path, offset, pending_scroll)) = prev
                    && prev_path.eq_ignore_ascii_case(&next.path)
                {
                    next.scroll_offset = offset;
                    next.pending_scroll_to = pending_scroll;
                }
                target_pane.tabs[dirty_tab_idx] = next;
            }
            target_pane.active_tab = active_tab;
            return;
        }
        let mut old_tabs = std::mem::take(&mut target_pane.tabs);
        let mut next_tabs = Vec::with_capacity(p.tabs.len());
        for (idx, meta) in p.tabs.iter().enumerate() {
            if idx != dirty_tab_idx
                && let Some(pos) = old_tabs.iter().position(|t| t.id == meta.id)
            {
                next_tabs.push(old_tabs.swap_remove(pos));
            } else {
                next_tabs.push(self.build_ui_tab(meta));
            }
        }
        target_pane.tabs = next_tabs;
        target_pane.active_tab = active_tab;
    }

    pub(super) fn build_ui_sync_snapshot(&self) -> UiSyncSnapshot {
        let p0 = self.build_ui_pane();
        let shelf = self
            .engine
            .as_ref()
            .map(|e| e.shelf().items().iter().map(map_shelf_item).collect())
            .unwrap_or_default();
        UiSyncSnapshot {
            locale: self.locale,
            dark: self.dark,
            reduce_transparency: self.reduce_transparency,
            tiled_sidebar: self.tiled_sidebar,
            view_mode: self.view_mode,
            sort_field: self.sort_field,
            sort_dir: self.sort_dir,
            folders_first: self.folders_first,
            archive_enabled: self.archive_enabled,
            active_pane: self.active_pane,
            sidebar_prefs: self.prefs.clone(),
            quick_access: super::sidebar::frequent_directories(&self.visits),
            show_path_bar: self.prefs.show_path_bar,
            new_file_templates: map_new_file_templates(&self.prefs.new_file_templates),
            compact_rows: self.prefs.compact_rows,
            sidebar_items: self.build_full_sidebar_entries(),
            tag_defs: map_tag_defs(&self.tag_defs, self.locale),
            shelf_items: shelf,
            cut_paths: if self.clipboard_cut {
                self.clipboard_paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect()
            } else {
                Vec::new()
            },
            primary_pane: p0,
        }
    }
}
