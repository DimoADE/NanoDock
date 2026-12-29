//! Module 4 (`QL`) stateful viewport thumbnail scheduler, distance-based LRU, isolated Shell
//! thumbnail fallback, real multi-level Miller Columns builder, and Inspector debounce/skeleton.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rune::Pixels;
use shell_files::fs_listing::list_directory;
use shell_files::{
    ArchiveUri, BrowseLocation, FileEntry, IsolatedThumbHostClient, ThumbHostConfig,
    is_shell_thumbnail_fallback_extension,
};
use shell_win32::{FileIconLookup, is_thumbnail_image_extension};

use crate::ui::{
    FilesCloudState, FilesColumnLevel, FilesEntryIconKind, FilesEntryItem, FilesViewMode,
    NanoFilesState, PhotoEntryMeta, QuickLookPreviewKind,
};

use super::controller::FilesWindowController;
use super::mapping::{map_file_entry, tab_title_for_location};
use super::preview_v4_map::{
    ViewportThumbParams, collect_miller_ancestor_chain, compute_viewport_thumbnail_window,
    pixels_from_rgba_checked, target_thumbnail_px_for_view,
};
use super::routing::to_engine_sort;
use super::workspace::TabMeta;

pub(super) const MAX_UI_THUMB_PIXELS_V4: usize = 256;
const MAX_MILLER_VISIBLE_COLUMNS: usize = 4;
const MAX_MILLER_CACHE_DIRS: usize = 32;
const MAX_CONCURRENT_SHELL_THUMBS: usize = 4;
const INSPECTOR_DEBOUNCE_MS: u64 = 80;
const INSPECTOR_SKELETON_DELAY_MS: u64 = 250;

/// Per-window Module 4 preview, viewport thumbnail, Miller Columns, and Photos Wall state.
#[derive(Default)]
pub(super) struct PreviewV4State {
    pub(super) thumb_last_distance: HashMap<PathBuf, u32>,
    pub(super) active_viewport_paths: HashSet<PathBuf>,
    pub(super) last_thumb_window: Option<(usize, usize, FilesViewMode, u32)>,
    pub(super) shell_thumb_host: Option<Arc<IsolatedThumbHostClient>>,
    pub(super) shell_thumb_inflight: HashSet<PathBuf>,
    pub(super) shell_thumb_failed: HashSet<PathBuf>,

    pub(super) inspector_debounce_gen: u64,
    pub(super) inline_preview_pending: bool,
    pub(super) column_dir_cache: HashMap<PathBuf, Vec<FileEntry>>,
    pub(super) column_scroll_offsets: HashMap<PathBuf, f32>,
    pub(super) column_loading_dirs: HashSet<PathBuf>,

    pub(super) ql_hex_mode: bool,
    pub(super) ql_archive_uri: Option<ArchiveUri>,
    pub(super) ql_image_source: Option<(u32, u32, Vec<u8>)>,
    pub(super) ql_text_next_line: usize,
    pub(super) ql_video_session_id: u64,
    pub(super) ql_video_path: Option<PathBuf>,
    pub(super) ql_video_playing: bool,
    pub(super) ql_video_play_flag: Option<Arc<AtomicBool>>,
    pub(super) ql_video_position_ms: u64,
    pub(super) ql_video_duration_ms: u64,

    pub(super) photo_meta_dir: Option<PathBuf>,
    pub(super) photo_meta_by_path: HashMap<String, PhotoEntryMeta>,
}

impl PreviewV4State {
    pub(super) fn stop_video_playback(&mut self) {
        self.ql_video_playing = false;
        if let Some(flag) = self.ql_video_play_flag.take() {
            flag.store(false, Ordering::Release);
        }
    }

    pub(super) fn reset_on_close(&mut self) {
        self.thumb_last_distance.clear();
        self.active_viewport_paths.clear();
        self.last_thumb_window = None;
        if let Some(host) = self.shell_thumb_host.take() {
            host.shutdown();
        }
        self.shell_thumb_inflight.clear();
        self.shell_thumb_failed.clear();
        self.inspector_debounce_gen = self.inspector_debounce_gen.wrapping_add(1);
        self.inline_preview_pending = false;
        self.column_dir_cache.clear();
        self.column_scroll_offsets.clear();
        self.column_loading_dirs.clear();
        self.ql_hex_mode = false;
        self.ql_archive_uri = None;
        self.ql_image_source = None;
        self.ql_text_next_line = 0;
        self.stop_video_playback();
        self.ql_video_path = None;
        self.photo_meta_dir = None;
        self.photo_meta_by_path.clear();
    }
}

fn resolve_thumb_host_exe() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let in_deps = exe
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("deps"));
    (!in_deps).then_some(exe)
}

impl FilesWindowController {
    /// True viewport-distance LRU eviction for UI thumbnail pixels (`QL-P0-01`):
    /// evicts only the farthest off-viewport thumbnails instead of wiping visible entries.
    pub(super) fn insert_ui_thumbnail_lru(
        &mut self,
        path: PathBuf,
        stamp: (i64, Option<u64>),
        px: Pixels,
    ) {
        if self.thumb_pixels.len() >= MAX_UI_THUMB_PIXELS_V4
            && !self.thumb_pixels.contains_key(&path)
        {
            self.prune_stale_thumbnails();
            while self.thumb_pixels.len() >= MAX_UI_THUMB_PIXELS_V4 {
                let victim = self
                    .thumb_pixels
                    .keys()
                    .max_by_key(|candidate| {
                        let off_vp =
                            u8::from(!self.preview_v4.active_viewport_paths.contains(*candidate));
                        let dist = self
                            .preview_v4
                            .thumb_last_distance
                            .get(*candidate)
                            .copied()
                            .unwrap_or(u32::MAX);
                        (off_vp, dist)
                    })
                    .cloned();
                let Some(key) = victim else {
                    break;
                };
                self.thumb_pixels.remove(&key);
                self.preview_v4.thumb_last_distance.remove(&key);
            }
        }
        self.thumb_pixels.insert(path, (stamp.0, stamp.1, px));
    }

    /// Viewport-linked prioritized thumbnail scheduler + isolated Shell thumbnail fallback
    /// (`QL-P0-01`, `QL-P0-04`, `QL-P2-04`).
    ///
    /// When `state` is provided, synchronous thumbnail LRU hits are immediately written back into
    /// the active UI tab so scrolling and zoom changes never stay stuck on placeholder icons.
    pub(super) fn enqueue_thumbnails_for_pane_v4(
        &mut self,
        pane_idx: usize,
        params: ViewportThumbParams,
        state: Option<&mut NanoFilesState>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let Some(tab) = self.panes[pane_idx].current() else {
            return;
        };
        if tab.is_network_path || !self.prefs.show_thumbnails || tab.raw_entries.is_empty() {
            return;
        }
        let target_px = target_thumbnail_px_for_view(params);
        let (vis_start, vis_end, win_start, win_end) =
            compute_viewport_thumbnail_window(tab.raw_entries.len(), params);
        let sig = (win_start, win_end, params.view_mode, target_px);
        if self.preview_v4.last_thumb_window == Some(sig) {
            return;
        }
        self.preview_v4.last_thumb_window = Some(sig);

        let mut active_paths = HashSet::with_capacity(win_end.saturating_sub(win_start));
        let mut scheduled = Vec::new();
        for (idx, entry) in tab.raw_entries[win_start..win_end].iter().enumerate() {
            let abs_idx = win_start + idx;
            if entry.is_dir || entry.cloud_state.is_online_only() {
                continue;
            }
            let dist = if abs_idx < vis_start {
                (vis_start - abs_idx) as u32
            } else if abs_idx >= vis_end {
                (abs_idx - vis_end + 1) as u32
            } else {
                0
            };
            active_paths.insert(entry.path.clone());
            self.preview_v4
                .thumb_last_distance
                .insert(entry.path.clone(), dist);
            scheduled.push((
                entry.path.clone(),
                entry.modified_unix_secs,
                entry.size_bytes,
                dist,
            ));
        }

        self.preview_v4.active_viewport_paths = active_paths.clone();
        if let Some(loader) = self.thumb_loader.as_ref() {
            loader.update_viewport_window(&active_paths);
        }

        let mut hits = Vec::new();
        let mut shell_fallbacks = Vec::new();
        for (path, mtime, size, dist) in scheduled {
            if is_thumbnail_image_extension(&path) {
                if let Some(loader) = self.thumb_loader.as_ref() {
                    let mtime_ns = u128::try_from(mtime.max(0))
                        .unwrap_or(0)
                        .saturating_mul(1_000_000_000);
                    if let FileIconLookup::Hit(rgba) =
                        loader.resolve_or_enqueue_thumbnail_prioritized(&path, mtime_ns, target_px, dist)
                        && rgba.width > 0
                        && rgba.height > 0
                    {
                        let px = Pixels::from_rgba(rgba.width, rgba.height, rgba.pixels);
                        hits.push((path, (mtime, size), px));
                    }
                }
            } else if is_shell_thumbnail_fallback_extension(&path)
                && !self.thumb_pixels.contains_key(&path)
                && !self.preview_v4.shell_thumb_inflight.contains(&path)
                && !self.preview_v4.shell_thumb_failed.contains(&path)
                && self.preview_v4.shell_thumb_inflight.len() + shell_fallbacks.len()
                    < MAX_CONCURRENT_SHELL_THUMBS
            {
                shell_fallbacks.push((path, (mtime, size)));
            }
        }

        let mut ui_hits: Option<HashMap<String, Pixels>> =
            (state.is_some() && !hits.is_empty()).then(|| HashMap::with_capacity(hits.len()));
        for (path, stamp, px) in hits {
            if let Some(map) = ui_hits.as_mut() {
                map.insert(path.to_string_lossy().into_owned(), px.clone());
            }
            self.insert_ui_thumbnail_lru(path, stamp, px);
        }
        if let (Some(st), Some(mut hit_map)) = (state, ui_hits)
            && let Some(ui_tab) = st
                .pane_mut(pane_idx.min(self.panes.len() - 1))
                .current_tab_mut()
        {
            let mut remaining = hit_map.len();
            for entry in &mut ui_tab.entries {
                if let Some(px) = hit_map.remove(&entry.path) {
                    entry.thumbnail = Some(px);
                    remaining -= 1;
                    if remaining == 0 {
                        break;
                    }
                }
            }
        }
        if !self.is_headless {
            for (path, stamp) in shell_fallbacks {
                self.spawn_isolated_shell_thumbnail_fallback(path, stamp, target_px, self_weak);
            }
        }
    }

    fn spawn_isolated_shell_thumbnail_fallback(
        &mut self,
        path: PathBuf,
        stamp: (i64, Option<u64>),
        target_px: u32,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let host = Arc::clone(self.preview_v4.shell_thumb_host.get_or_insert_with(|| {
            Arc::new(IsolatedThumbHostClient::new(ThumbHostConfig {
                host_exe: resolve_thumb_host_exe(),
                ..ThumbHostConfig::default()
            }))
        }));
        self.preview_v4.shell_thumb_inflight.insert(path.clone());
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        self.bridge.submit_background(Box::new(move || {
            let extracted = host.extract_thumbnail(&path, target_px).ok().flatten();
            handle.update(move |st, _| {
                if let Some(arc) = weak.upgrade()
                    && let Ok(mut ctrl) = arc.lock()
                {
                    ctrl.preview_v4.shell_thumb_inflight.remove(&path);
                    if let Some(thumb) = extracted
                        && let Some(px) =
                            pixels_from_rgba_checked(thumb.width, thumb.height, &thumb.rgba)
                    {
                        let path_str = path.to_string_lossy().into_owned();
                        ctrl.insert_ui_thumbnail_lru(path, stamp, px.clone());
                        if let Some(tab) = st.primary_pane.current_tab_mut()
                            && let Some(entry) = tab.entries.iter_mut().find(|e| e.path == path_str)
                        {
                            entry.thumbnail = Some(px);
                        }
                    } else {
                        ctrl.preview_v4.shell_thumb_failed.insert(path);
                    }
                }
            });
        }));
    }

    /// Direct engine-backed Shell thumbnail extraction helper (`QL-P2-04`).
    #[cfg(test)]
    pub(crate) fn extract_shell_thumbnail_via_engine(
        &self,
        path: &Path,
        target_px: u32,
    ) -> std::io::Result<Option<shell_files::ExtractedShellThumbnail>> {
        match self.engine.as_ref() {
            Some(eng) => eng.extract_isolated_shell_thumbnail(path, target_px),
            None => Ok(None),
        }
    }

    /// Caches a loaded local directory's entries for cascading Miller Columns (`QL-P0-02`).
    pub(super) fn record_miller_dir_cache(&mut self, dir: &Path, entries: &[FileEntry]) {
        if self.preview_v4.column_dir_cache.len() >= MAX_MILLER_CACHE_DIRS
            && !self.preview_v4.column_dir_cache.contains_key(dir)
        {
            self.preview_v4.column_dir_cache.clear();
        }
        self.preview_v4
            .column_dir_cache
            .insert(dir.to_path_buf(), entries.to_vec());
    }

    /// Builds real cascading multi-level Miller Columns (up to 4 ancestor levels) for `tab`
    /// (`QL-P0-02`).
    pub(super) fn build_miller_column_levels(
        &self,
        tab: &TabMeta,
        active_entries: &[FilesEntryItem],
    ) -> Vec<FilesColumnLevel> {
        if self.view_mode != FilesViewMode::Columns {
            return Vec::new();
        }
        let BrowseLocation::Local(active_dir) = &tab.location else {
            return Vec::new();
        };
        if active_dir.as_os_str().is_empty() {
            return Vec::new();
        }
        let chain = collect_miller_ancestor_chain(active_dir, MAX_MILLER_VISIBLE_COLUMNS);
        if chain.len() <= 1 {
            return Vec::new();
        }
        let mut levels = Vec::with_capacity(chain.len());
        for (idx, dir) in chain.iter().enumerate() {
            let is_last = idx + 1 == chain.len();
            if is_last {
                levels.push(FilesColumnLevel {
                    title: tab_title_for_location(&tab.location, self.locale),
                    path: dir.to_string_lossy().into_owned(),
                    entries: active_entries.to_vec(),
                    selected_path: tab
                        .selected_paths
                        .first()
                        .map(|p| p.to_string_lossy().into_owned()),
                });
            } else if let Some(cached) = self.preview_v4.column_dir_cache.get(dir) {
                let mapped: Vec<FilesEntryItem> = cached
                    .iter()
                    .map(|e| {
                        let thumb = self
                            .thumb_pixels
                            .get(&e.path)
                            .filter(|(m, s, _)| *m == e.modified_unix_secs && *s == e.size_bytes)
                            .map(|(_, _, px)| px.clone());
                        map_file_entry(e, self.locale, self.prefs.show_extensions, thumb)
                    })
                    .collect();
                let next_child = chain[idx + 1].to_string_lossy().into_owned();
                levels.push(FilesColumnLevel {
                    title: tab_title_for_location(&BrowseLocation::Local(dir.clone()), self.locale),
                    path: dir.to_string_lossy().into_owned(),
                    entries: mapped,
                    selected_path: Some(next_child),
                });
            }
        }
        if levels.len() <= 1 {
            Vec::new()
        } else {
            levels
        }
    }

    /// Asynchronously populates missing ancestor directory listings for Miller Columns (`QL-P0-02`).
    pub(super) fn ensure_miller_ancestors_loaded(
        &mut self,
        pane_idx: usize,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if self.view_mode != FilesViewMode::Columns || self.is_headless {
            return;
        }
        let Some(BrowseLocation::Local(active_dir)) = self
            .panes
            .get(pane_idx)
            .and_then(|p| p.current())
            .map(|t| t.location.clone())
        else {
            return;
        };
        let chain = collect_miller_ancestor_chain(&active_dir, MAX_MILLER_VISIBLE_COLUMNS);
        let missing: Vec<PathBuf> = chain
            .into_iter()
            .filter(|dir| {
                *dir != active_dir
                    && !self.preview_v4.column_dir_cache.contains_key(dir)
                    && self.preview_v4.column_loading_dirs.insert(dir.clone())
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let filter = self.current_filter();
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        self.bridge.submit_background(Box::new(move || {
            let loaded: Vec<(PathBuf, Option<Vec<FileEntry>>)> = missing
                .into_iter()
                .map(|dir| {
                    let entries = list_directory(&dir, sort, &filter, 0, None)
                        .ok()
                        .map(|snap| snap.entries);
                    (dir, entries)
                })
                .collect();
            handle.update(move |st, _| {
                if let Some(arc) = weak.upgrade()
                    && let Ok(mut ctrl) = arc.lock()
                {
                    let mut updated = false;
                    for (dir, entries) in loaded {
                        ctrl.preview_v4.column_loading_dirs.remove(&dir);
                        if let Some(items) = entries {
                            ctrl.record_miller_dir_cache(&dir, &items);
                            updated = true;
                        }
                    }
                    if updated && ctrl.view_mode == FilesViewMode::Columns {
                        ctrl.sync_pane_into_ui(pane_idx, st);
                    }
                }
            });
        }));
    }

    /// Debounced (80ms) Inspector / Columns inline preview loader with 250ms skeleton threshold
    /// (`QL-P0-02`).
    pub(super) fn sync_inline_preview_v4(
        &mut self,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let needs_preview = self.view_mode == FilesViewMode::Columns || state.inspector_visible;
        if !needs_preview {
            self.clear_inline_preview_state(state);
            return;
        }
        let selected_item = state.active_tab().and_then(|tab| {
            let first_id = tab.selected_ids.first()?;
            tab.entries
                .iter()
                .find(|e| e.id == *first_id || e.path == *first_id)
                .cloned()
        });
        let Some(item) = selected_item else {
            self.clear_inline_preview_state(state);
            return;
        };

        let path = PathBuf::from(&item.path);
        let entry_stamp = self.entry_stamp_for_path(&path);
        if self.inline_preview_path.as_ref() == Some(&path)
            && self.inline_preview_stamp == entry_stamp
            && state
                .inline_preview
                .as_ref()
                .is_some_and(|(p, _)| p.eq_ignore_ascii_case(&item.path))
        {
            state.inspector_loading = false;
            return;
        }

        if state.quick_look.visible
            && state.quick_look.path.eq_ignore_ascii_case(&item.path)
            && self.quick_look_stamp == entry_stamp
        {
            self.inline_preview_path = Some(path);
            self.inline_preview_stamp = entry_stamp;
            self.inline_preview_request_id = self.quick_look_request_id;
            self.preview_v4.inline_preview_pending = false;
            state.inspector_loading = false;
            state.inline_preview = Some((item.path.clone(), state.quick_look.preview_kind.clone()));
            state.inline_exif = state.quick_look.exif.clone().map(|ex| (item.path, ex));
            return;
        }

        if item.cloud_state == FilesCloudState::OnlineOnly {
            let detail = shell_ui::i18n::files::files_strings(self.locale)
                .cloud_online_only
                .to_owned();
            self.inline_preview_path = Some(path);
            self.inline_preview_stamp = entry_stamp;
            self.inline_preview_request_id = 0;
            self.preview_v4.inline_preview_pending = false;
            state.inspector_loading = false;
            state.inline_exif = None;
            state.inline_preview = Some((item.path, QuickLookPreviewKind::Meta { detail }));
            return;
        }

        state.inline_exif = None;
        state.inspector_loading = false;
        if item.icon_kind == FilesEntryIconKind::Image {
            let cached = self
                .thumb_pixels
                .get(&path)
                .map(|(_, _, px)| px.clone())
                .or(item.thumbnail);
            state.inline_preview =
                cached.map(|px| (item.path.clone(), QuickLookPreviewKind::Image(Some(px), 0, 0)));
        } else {
            state.inline_preview = None;
        }

        self.inline_preview_path = Some(path.clone());
        self.inline_preview_stamp = entry_stamp;
        self.preview_v4.inspector_debounce_gen =
            self.preview_v4.inspector_debounce_gen.wrapping_add(1);
        let debounce_gen = self.preview_v4.inspector_debounce_gen;
        self.preview_v4.inline_preview_pending = true;

        if self.is_headless {
            self.inline_preview_request_id = self
                .engine
                .as_ref()
                .map_or(0, |eng| eng.request_preview_with_hex_async(path, false));
            return;
        }

        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let target = path;
        self.bridge.submit_background(Box::new(move || {
            std::thread::sleep(Duration::from_millis(INSPECTOR_DEBOUNCE_MS));
            let still_current = weak
                .upgrade()
                .and_then(|arc| {
                    arc.lock().ok().map(|mut ctrl| {
                        if ctrl.preview_v4.inspector_debounce_gen != debounce_gen {
                            return false;
                        }
                        if let Some(eng) = ctrl.engine.as_ref() {
                            ctrl.inline_preview_request_id =
                                eng.request_preview_with_hex_async(target.clone(), false);
                        }
                        true
                    })
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }
            std::thread::sleep(Duration::from_millis(
                INSPECTOR_SKELETON_DELAY_MS.saturating_sub(INSPECTOR_DEBOUNCE_MS),
            ));
            let show_skeleton = weak
                .upgrade()
                .and_then(|arc| {
                    arc.lock().ok().map(|ctrl| {
                        ctrl.preview_v4.inspector_debounce_gen == debounce_gen
                            && ctrl.preview_v4.inline_preview_pending
                    })
                })
                .unwrap_or(false);
            if show_skeleton {
                handle.update(move |st, _| {
                    if st.inspector_visible || st.view_mode == FilesViewMode::Columns {
                        st.inspector_loading = true;
                    }
                });
            }
        }));
    }

    fn clear_inline_preview_state(&mut self, state: &mut NanoFilesState) {
        self.inline_preview_path = None;
        self.inline_preview_stamp = None;
        self.inline_preview_request_id = 0;
        self.preview_v4.inline_preview_pending = false;
        state.inspector_loading = false;
        state.inline_preview = None;
        state.inline_exif = None;
    }
}
