//! Module 4 (`QL`) interactive Quick Look orchestration, rich `FilesEvent` consumers
//! (chunks, PDF pager, video frames, zero-disk archive entries), Photos Wall EXIF batching,
//! and Module 4 `FilesViewAction` routing.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rune::Pixels;
use shell_files::{ArchiveUri, BrowseLocation, ExifPhotoMeta, FilesEvent, PreviewContent};
use shell_win32::{
    copy_text_to_clipboard, decode_photo_bytes_rgba, decode_photo_file_rgba,
    is_thumbnail_image_extension,
};

use crate::ui::{
    FilesEntryIconKind, FilesEntryItem, FilesQuickLookState, FilesViewAction, FilesViewMode,
    NanoFilesState, PhotoEntryMeta, QlImageTransform, QlPdfState, QlRichAction,
    QuickLookPreviewKind,
};

use super::controller::FilesWindowController;
use super::preview_v4_map::{
    ViewportThumbParams, extract_quick_look_copy_text, format_exif_summary, map_exif_to_strip,
    map_highlighted_lines_v4, map_preview_content_v4, pixels_from_rgba_checked,
    rotate_rgba_90_steps,
};
use super::workspace::normalize_win_path_key;

const TEXT_CHUNK_PAGE_LINES: usize = 200;
const PDF_RENDER_TARGET_WIDTH_PX: u32 = 1100;
const VIDEO_FRAME_MAX_EDGE_PX: u32 = 960;
const VIDEO_PLAYBACK_STEP_MS: u64 = 200;
const VIDEO_PLAYBACK_POLL_SLICE_MS: u64 = 50;

impl FilesWindowController {
    /// Opens interactive Quick Look for `item`, routing archive entries to zero-disk-write memory
    /// preview (`QL-P2-03`) and local files to multi-format `request_preview_with_hex_async`.
    pub(super) fn show_quick_look_v4(&mut self, item: FilesEntryItem, state: &mut NanoFilesState) {
        let pane = self.active_pane.min(self.panes.len() - 1);
        let (can_prev, can_next) = state
            .pane(pane)
            .current_tab()
            .map(|tab| {
                let pos = tab
                    .entries
                    .iter()
                    .position(|e| e.id == item.id || e.path.eq_ignore_ascii_case(&item.path));
                match pos {
                    Some(idx) => (idx > 0, idx + 1 < tab.entries.len()),
                    None => (false, false),
                }
            })
            .unwrap_or((false, false));

        let archive_uri = self.resolve_archive_entry_uri(pane, &item);
        let path = PathBuf::from(&item.path);
        let force_hex = self.preview_v4.ql_hex_mode;

        let req_id = if let Some(uri) = archive_uri.clone() {
            self.engine
                .as_ref()
                .map_or(0, |eng| eng.request_archive_entry_preview_async(uri, force_hex))
        } else {
            self.engine
                .as_ref()
                .map_or(0, |eng| eng.request_preview_with_hex_async(path.clone(), force_hex))
        };

        self.quick_look_request_id = req_id;
        self.quick_look_stamp = self.entry_stamp_for_path(&path);
        self.quick_look_path = Some(path.clone());
        self.preview_v4.ql_archive_uri = archive_uri.clone();
        self.preview_v4.ql_image_source = None;
        self.preview_v4.ql_text_next_line = 0;
        self.preview_v4.stop_video_playback();
        self.preview_v4.ql_video_path = None;

        let initial_preview = if item.icon_kind == FilesEntryIconKind::Image && !force_hex {
            let cached = self
                .thumb_pixels
                .get(&path)
                .map(|(_, _, px)| px.clone())
                .or(item.thumbnail);
            QuickLookPreviewKind::Image(cached, 0, 0)
        } else {
            QuickLookPreviewKind::default()
        };

        state.quick_look = FilesQuickLookState {
            visible: true,
            title: item.display_name,
            path: item.path,
            kind_label: item.kind_label,
            size_label: item.size_label,
            modified_label: item.modified_label,
            preview_kind: initial_preview,
            transform: QlImageTransform::default(),
            exif: None,
            hex_mode: force_hex,
            can_prev,
            can_next,
            archive_uri,
        };
    }

    fn resolve_archive_entry_uri(&self, pane: usize, item: &FilesEntryItem) -> Option<ArchiveUri> {
        if item.is_dir {
            return None;
        }
        let BrowseLocation::Archive(dir_uri) = &self.panes[pane].current()?.location else {
            return None;
        };
        let archive_prefix = dir_uri.archive_path.to_string_lossy().replace('/', "\\");
        let item_norm = item.path.replace('/', "\\");
        let inner = item_norm
            .strip_prefix(&archive_prefix)
            .map(|rest| rest.trim_start_matches(['\\', '/']).replace('\\', "/"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if dir_uri.inner_path.is_empty() {
                    item.name.clone()
                } else {
                    format!("{}/{}", dir_uri.inner_path.trim_end_matches('/'), item.name)
                }
            });
        Some(ArchiveUri::new(dir_uri.archive_path.clone(), inner))
    }

    /// Applies any completed `PreviewReady` or `ArchiveEntryPreviewReady` payload to Quick Look
    /// and/or the live Inspector panel.
    pub(super) fn apply_preview_ready_v4(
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
        if matches_inline {
            self.preview_v4.inline_preview_pending = false;
            state.inspector_loading = false;
        }
        let path_str = path.to_string_lossy().into_owned();

        match &content {
            PreviewContent::Image { width, height, .. } => {
                self.apply_image_file_preview(
                    request_id, path, path_str, *width, *height, matches_ql, matches_inline, state,
                    self_weak,
                );
            }
            PreviewContent::EmbeddedImage {
                width,
                height,
                rgba,
                encoded_bytes,
                exif,
                ..
            } => {
                self.apply_embedded_image_preview(
                    request_id,
                    path,
                    path_str,
                    *width,
                    *height,
                    rgba,
                    encoded_bytes,
                    exif.as_ref(),
                    matches_ql,
                    matches_inline,
                    state,
                    self_weak,
                );
            }
            _ => {
                let (kind, exif_strip) = map_preview_content_v4(&content, self.locale, None);
                if matches_ql {
                    if let QuickLookPreviewKind::HighlightedCode { lines, .. } = &kind {
                        self.preview_v4.ql_text_next_line = lines.len();
                    }
                    if let PreviewContent::VideoAudio(meta) = &content {
                        self.preview_v4.stop_video_playback();
                        self.preview_v4.ql_video_session_id =
                            self.preview_v4.ql_video_session_id.wrapping_add(1).max(1);
                        self.preview_v4.ql_video_path = Some(meta.path.clone());
                        self.preview_v4.ql_video_position_ms = 0;
                        self.preview_v4.ql_video_duration_ms = meta.duration_ms.unwrap_or(0);
                    }
                    state.quick_look.preview_kind = kind.clone();
                    state.quick_look.exif = exif_strip.clone();
                    state.quick_look.hex_mode = matches!(kind, QuickLookPreviewKind::Hex(_));
                }
                if matches_inline {
                    state.inline_preview = Some((path_str.clone(), kind));
                    state.inline_exif = exif_strip.map(|ex| (path_str, ex));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_image_file_preview(
        &mut self,
        request_id: u64,
        path: PathBuf,
        path_str: String,
        width: u32,
        height: u32,
        matches_ql: bool,
        matches_inline: bool,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let cached = self.thumb_pixels.get(&path).map(|(_, _, px)| px.clone());
        if matches_ql {
            state.quick_look.preview_kind =
                QuickLookPreviewKind::Image(cached.clone(), width, height);
            state.quick_look.exif = None;
        }
        if matches_inline {
            state.inline_preview = Some((
                path_str.clone(),
                QuickLookPreviewKind::Image(cached, width, height),
            ));
            state.inline_exif = None;
        }
        let is_headless = self.is_headless;
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let decoded_path = path.clone();
        self.bridge.submit_background(Box::new(move || {
            let exif_strip = (!is_headless)
                .then(|| shell_files::parse_exif_meta_from_path(&decoded_path))
                .flatten()
                .map(|ex| map_exif_to_strip(&ex));
            let decoded = decode_photo_file_rgba(&decoded_path, 1440).ok();
            if decoded.is_none() && exif_strip.is_none() {
                return;
            }
            let decoded_payload = decoded.map(|d| {
                let px = Pixels::from_rgba(d.width, d.height, d.rgba.clone());
                (d.width, d.height, d.rgba, px)
            });
            handle.update(move |st, _| {
                let (still_ql, still_inline) = weak
                    .upgrade()
                    .and_then(|arc| {
                        arc.lock().ok().map(|mut c| {
                            let ql_ok = c.quick_look_request_id == request_id;
                            if ql_ok
                                && let Some((dw, dh, ref raw_rgba, _)) = decoded_payload
                            {
                                c.preview_v4.ql_image_source = Some((dw, dh, raw_rgba.clone()));
                            }
                            let inline_ok = c.inline_preview_request_id == request_id
                                || c.inline_preview_path.as_ref() == Some(&decoded_path);
                            (ql_ok, inline_ok)
                        })
                    })
                    .unwrap_or((false, false));
                if still_ql && st.quick_look.visible {
                    if let Some((dw, dh, _, ref px)) = decoded_payload {
                        let (real_w, real_h) = if width > 0 && height > 0 {
                            (width, height)
                        } else {
                            (dw, dh)
                        };
                        st.quick_look.preview_kind =
                            QuickLookPreviewKind::Image(Some(px.clone()), real_w, real_h);
                    }
                    if let Some(ref ex) = exif_strip {
                        st.quick_look.exif = Some(ex.clone());
                    }
                }
                if still_inline
                    && (st.view_mode == FilesViewMode::Columns || st.inspector_visible)
                {
                    if let Some((dw, dh, _, px)) = decoded_payload {
                        let (real_w, real_h) = if width > 0 && height > 0 {
                            (width, height)
                        } else {
                            (dw, dh)
                        };
                        st.inline_preview = Some((
                            path_str.clone(),
                            QuickLookPreviewKind::Image(Some(px), real_w, real_h),
                        ));
                    }
                    if let Some(ex) = exif_strip {
                        st.inline_exif = Some((path_str, ex));
                    }
                }
            });
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_embedded_image_preview(
        &mut self,
        request_id: u64,
        path: PathBuf,
        path_str: String,
        width: u32,
        height: u32,
        rgba: &[u8],
        encoded_bytes: &[u8],
        exif: Option<&ExifPhotoMeta>,
        matches_ql: bool,
        matches_inline: bool,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let exif_strip = exif.map(map_exif_to_strip);
        if let Some(px) = pixels_from_rgba_checked(width, height, rgba) {
            if matches_ql {
                self.preview_v4.ql_image_source = Some((width, height, rgba.to_vec()));
                state.quick_look.preview_kind =
                    QuickLookPreviewKind::Image(Some(px.clone()), width, height);
                state.quick_look.exif = exif_strip.clone();
            }
            if matches_inline {
                state.inline_preview = Some((
                    path_str.clone(),
                    QuickLookPreviewKind::Image(Some(px), width, height),
                ));
                state.inline_exif = exif_strip.map(|ex| (path_str, ex));
            }
            return;
        }
        if matches_ql {
            state.quick_look.preview_kind = QuickLookPreviewKind::Image(None, width, height);
            state.quick_look.exif = exif_strip.clone();
        }
        if matches_inline {
            state.inline_preview = Some((
                path_str.clone(),
                QuickLookPreviewKind::Image(None, width, height),
            ));
            state.inline_exif = exif_strip.map(|ex| (path_str.clone(), ex));
        }
        if encoded_bytes.is_empty() {
            return;
        }
        let bytes = encoded_bytes.to_vec();
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let decoded_path = path;
        self.bridge.submit_background(Box::new(move || {
            if let Ok(decoded) = decode_photo_bytes_rgba(&bytes, 1440) {
                let raw = decoded.rgba;
                let px = Pixels::from_rgba(decoded.width, decoded.height, raw.clone());
                handle.update(move |st, _| {
                    let (still_ql, still_inline) = weak
                        .upgrade()
                        .and_then(|arc| {
                            arc.lock().ok().map(|mut c| {
                                let ql_ok = c.quick_look_request_id == request_id;
                                if ql_ok {
                                    c.preview_v4.ql_image_source =
                                        Some((decoded.width, decoded.height, raw.clone()));
                                }
                                let inline_ok = c.inline_preview_request_id == request_id
                                    || c.inline_preview_path.as_ref() == Some(&decoded_path);
                                (ql_ok, inline_ok)
                            })
                        })
                        .unwrap_or((false, false));
                    let (rw, rh) = if width > 0 && height > 0 {
                        (width, height)
                    } else {
                        (decoded.width, decoded.height)
                    };
                    if still_ql && st.quick_look.visible {
                        st.quick_look.preview_kind =
                            QuickLookPreviewKind::Image(Some(px.clone()), rw, rh);
                    }
                    if still_inline
                        && (st.view_mode == FilesViewMode::Columns || st.inspector_visible)
                    {
                        st.inline_preview = Some((
                            path_str,
                            QuickLookPreviewKind::Image(Some(px), rw, rh),
                        ));
                    }
                });
            }
        }));
    }

    /// Handles Module 4 async `FilesEvent` variants (`TextChunkReady`, `PdfPageReady`,
    /// `PhotoMetadataBatchReady`, `VideoFrameReady`, `ArchiveEntryPreviewReady`).
    pub(super) fn handle_preview_v4_event(
        &mut self,
        ev: FilesEvent,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match ev {
            FilesEvent::TextChunkReady {
                request_id,
                lines,
                has_more,
                total_bytes,
                ..
            } => {
                if request_id != self.quick_look_request_id && !state.quick_look.visible {
                    return;
                }
                let mapped = map_highlighted_lines_v4(&lines);
                if let QuickLookPreviewKind::HighlightedCode {
                    lines: existing,
                    has_more: more,
                    total_bytes: total,
                    ..
                } = &mut state.quick_look.preview_kind
                {
                    existing.extend(mapped);
                    *more = has_more;
                    *total = total_bytes;
                    self.preview_v4.ql_text_next_line = existing.len();
                }
            }
            FilesEvent::PdfPageReady { page, .. } => {
                if !state.quick_look.visible {
                    return;
                }
                let px = pixels_from_rgba_checked(page.width, page.height, &page.rgba);
                state.quick_look.preview_kind = QuickLookPreviewKind::Pdf(QlPdfState {
                    page_index: page.page_index as usize,
                    total_pages: page.total_pages.max(1) as usize,
                    pixels: px,
                    width: page.width,
                    height: page.height,
                });
            }
            FilesEvent::PhotoMetadataBatchReady { dir, items } => {
                self.apply_photo_metadata_batch(dir, items, state);
            }
            FilesEvent::VideoFrameReady {
                session_id,
                position_ms,
                duration_ms,
                playing,
                width,
                height,
                rgba,
            } => {
                if session_id != self.preview_v4.ql_video_session_id || !state.quick_look.visible {
                    return;
                }
                self.preview_v4.ql_video_position_ms = position_ms;
                if duration_ms > 0 {
                    self.preview_v4.ql_video_duration_ms = duration_ms;
                }
                self.preview_v4.ql_video_playing = playing;
                if let QuickLookPreviewKind::VideoAudio(player) = &mut state.quick_look.preview_kind
                {
                    player.position_ms = position_ms;
                    if duration_ms > 0 {
                        player.duration_ms = duration_ms;
                    }
                    player.playing = playing;
                    if let Some(px) = pixels_from_rgba_checked(width, height, &rgba) {
                        player.frame_pixels = Some(px);
                        player.frame_w = width;
                        player.frame_h = height;
                    }
                }
            }
            FilesEvent::ArchiveEntryPreviewReady {
                request_id,
                uri,
                content,
            } => {
                let synthetic = uri.archive_path.join(uri.inner_path.replace('/', "\\"));
                self.apply_preview_ready_v4(request_id, synthetic, content, state, self_weak);
            }
            _ => {}
        }
    }

    fn apply_photo_metadata_batch(
        &mut self,
        dir: PathBuf,
        items: Vec<(PathBuf, ExifPhotoMeta)>,
        state: &mut NanoFilesState,
    ) {
        let dir_key = normalize_win_path_key(&dir);
        let active_key = self.panes[self.active_pane]
            .current()
            .and_then(|t| t.location.local_path())
            .map(normalize_win_path_key)
            .unwrap_or_default();
        if !active_key.is_empty() && dir_key != active_key {
            return;
        }
        self.preview_v4.photo_meta_dir = Some(dir);
        for (path, exif) in items {
            let key = path.to_string_lossy().to_ascii_lowercase();
            let modified_unix_secs = self
                .entry_stamp_for_path(&path)
                .map_or(0, |(mtime, _)| mtime);
            let meta = PhotoEntryMeta {
                width: exif.width,
                height: exif.height,
                taken_unix_secs: exif.date_taken_unix_secs,
                modified_unix_secs,
                exif_summary: format_exif_summary(&exif),
            };
            self.preview_v4
                .photo_meta_by_path
                .insert(key.clone(), meta.clone());
            state.photo_meta.insert(key, meta);
        }
    }

    /// Triggers asynchronous Photos Wall EXIF metadata hydration for the active local directory
    /// (`QL-P2-02`).
    pub(super) fn request_photo_metadata_for_active_tab(
        &mut self,
        pane_idx: usize,
        state: &mut NanoFilesState,
    ) {
        if self.view_mode != FilesViewMode::Photos {
            return;
        }
        let Some(tab) = self.panes.get(pane_idx).and_then(|p| p.current()) else {
            return;
        };
        let BrowseLocation::Local(dir) = &tab.location else {
            return;
        };
        if tab.is_network_path || dir.as_os_str().is_empty() {
            return;
        }
        let mut photo_paths = Vec::new();
        for entry in &tab.raw_entries {
            if entry.is_dir || entry.cloud_state.is_online_only() {
                continue;
            }
            let key = entry.path.to_string_lossy().to_ascii_lowercase();
            state
                .photo_meta
                .entry(key)
                .or_insert_with(|| PhotoEntryMeta {
                    width: 0,
                    height: 0,
                    taken_unix_secs: None,
                    modified_unix_secs: entry.modified_unix_secs,
                    exif_summary: None,
                });
            if is_thumbnail_image_extension(&entry.path)
                || shell_files::is_raw_or_design_ext(&entry.extension)
            {
                photo_paths.push(entry.path.clone());
            }
        }
        if !photo_paths.is_empty()
            && let Some(eng) = self.engine.as_ref()
        {
            eng.request_photo_metadata_batch_async(dir.clone(), photo_paths);
        }
    }

    /// Handles Module 4 [`FilesViewAction`] variants; returns `true` when fully handled.
    pub(super) fn handle_preview_v4_view_action(
        &mut self,
        action: &FilesViewAction,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) -> bool {
        match action {
            FilesViewAction::SetViewMode(mode) => {
                self.view_mode = *mode;
                state.view_mode = *mode;
                self.preview_v4.last_thumb_window = None;
                let pane = self.active_pane;
                if *mode == FilesViewMode::Columns {
                    self.ensure_miller_ancestors_loaded(pane, self_weak);
                    self.sync_pane_into_ui(pane, state);
                } else if *mode == FilesViewMode::Photos {
                    self.request_photo_metadata_for_active_tab(pane, state);
                }
                let params =
                    ViewportThumbParams::from_ui(state, self.window_size_dip.0, self.window_scale);
                self.enqueue_thumbnails_for_pane_v4(pane, params, Some(state), self_weak);
                self.sync_inline_preview_v4(state, self_weak);
                true
            }
            FilesViewAction::ToggleInspectorPreview => {
                state.inspector_visible = !state.inspector_visible;
                self.sync_inline_preview_v4(state, self_weak);
                true
            }
            FilesViewAction::QuickLookPath(pane, raw_path) => {
                let target_pane = (*pane).min(self.panes.len() - 1);
                if let Some(item) = state
                    .pane(target_pane)
                    .current_tab()
                    .and_then(|t| t.entries.iter().find(|e| e.path.eq_ignore_ascii_case(raw_path)))
                    .cloned()
                {
                    self.show_quick_look_v4(item, state);
                }
                true
            }
            FilesViewAction::QuickLookAction(ql_action) => {
                self.handle_quick_look_action_v4(*ql_action, state, self_weak);
                true
            }
            FilesViewAction::SetGridZoom(zoom_px) => {
                state.set_grid_zoom(*zoom_px);
                self.preview_v4.last_thumb_window = None;
                let params =
                    ViewportThumbParams::from_ui(state, self.window_size_dip.0, self.window_scale);
                self.enqueue_thumbnails_for_pane_v4(
                    self.active_pane,
                    params,
                    Some(state),
                    self_weak,
                );
                true
            }
            FilesViewAction::StepPhotosZoom(row_h) => {
                state.set_photos_row_height(*row_h);
                self.preview_v4.last_thumb_window = None;
                let params =
                    ViewportThumbParams::from_ui(state, self.window_size_dip.0, self.window_scale);
                self.enqueue_thumbnails_for_pane_v4(
                    self.active_pane,
                    params,
                    Some(state),
                    self_weak,
                );
                true
            }
            FilesViewAction::UpdateColumnScrollOffset(col_path, offset) => {
                self.preview_v4
                    .column_scroll_offsets
                    .insert(PathBuf::from(col_path), offset.max(0.0));
                true
            }
            FilesViewAction::UpdateScrollOffset(pane, offset) => {
                let p = (*pane).min(self.panes.len() - 1);
                if let Some(tab) = state.pane_mut(p).current_tab_mut() {
                    tab.scroll_offset = offset.max(0.0);
                }
                let params =
                    ViewportThumbParams::from_ui(state, self.window_size_dip.0, self.window_scale);
                self.enqueue_thumbnails_for_pane_v4(p, params, Some(state), self_weak);
                true
            }
            _ => false,
        }
    }

    fn handle_quick_look_action_v4(
        &mut self,
        action: QlRichAction,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match action {
            QlRichAction::PrevItem => self.step_quick_look_item(-1, state),
            QlRichAction::NextItem => self.step_quick_look_item(1, state),
            QlRichAction::RotateLeft | QlRichAction::RotateRight => {
                let deg = state.quick_look.transform.rotation_deg;
                if let Some((w, h, rgba)) = self.preview_v4.ql_image_source.as_ref() {
                    let (rw, rh, rotated) = rotate_rgba_90_steps(*w, *h, rgba, deg);
                    let px = Pixels::from_rgba(rw, rh, rotated);
                    state.quick_look.preview_kind = QuickLookPreviewKind::Image(Some(px), rw, rh);
                }
            }
            QlRichAction::OpenDefault => {
                let path = state.quick_look.path.clone();
                if !path.is_empty() && state.quick_look.archive_uri.is_none() {
                    let p = PathBuf::from(&path);
                    if self.is_path_os_shell_safe(&p)
                        && let Some(sta) = self.sta_shell.clone()
                    {
                        let _ = std::thread::Builder::new()
                            .name("nanofiles-ql-open".into())
                            .spawn(move || {
                                let _ = sta.open_file(p);
                            });
                    }
                }
            }
            QlRichAction::CopyPath => {
                if !state.quick_look.path.is_empty() {
                    let _ = copy_text_to_clipboard(&state.quick_look.path);
                }
            }
            QlRichAction::CopyContent => {
                if let Some(txt) = extract_quick_look_copy_text(&state.quick_look.preview_kind) {
                    let _ = copy_text_to_clipboard(&txt);
                }
            }
            QlRichAction::ToggleHexMode => {
                self.preview_v4.ql_hex_mode = state.quick_look.hex_mode;
                let force_hex = self.preview_v4.ql_hex_mode;
                if let Some(uri) = self.preview_v4.ql_archive_uri.clone() {
                    if let Some(eng) = self.engine.as_ref() {
                        self.quick_look_request_id =
                            eng.request_archive_entry_preview_async(uri, force_hex);
                    }
                } else if let Some(path) = self.quick_look_path.clone()
                    && let Some(eng) = self.engine.as_ref()
                {
                    self.quick_look_request_id =
                        eng.request_preview_with_hex_async(path, force_hex);
                }
            }
            QlRichAction::LoadMoreTextLines => {
                if let Some(path) = self.quick_look_path.clone()
                    && let Some(eng) = self.engine.as_ref()
                {
                    let start = self.preview_v4.ql_text_next_line;
                    self.quick_look_request_id =
                        eng.request_text_chunk_async(path, start, TEXT_CHUNK_PAGE_LINES);
                }
            }
            QlRichAction::PdfPrevPage | QlRichAction::PdfNextPage => {
                self.step_quick_look_pdf_page(matches!(action, QlRichAction::PdfNextPage), state);
            }
            QlRichAction::MediaTogglePlay => self.toggle_quick_look_media_play(state, self_weak),
            QlRichAction::MediaSeekDelta(delta_ms) => self.seek_quick_look_media(delta_ms, state),
            QlRichAction::Close => {
                state.quick_look.visible = false;
                self.quick_look_path = None;
                self.quick_look_stamp = None;
                self.preview_v4.stop_video_playback();
            }
            QlRichAction::ZoomIn
            | QlRichAction::ZoomOut
            | QlRichAction::ZoomFit
            | QlRichAction::ZoomActual
            | QlRichAction::OfficeSelectSheet(_)
            | QlRichAction::MediaToggleMute
            | QlRichAction::MediaToggleFullscreen => {}
        }
    }

    fn step_quick_look_item(&mut self, delta: isize, state: &mut NanoFilesState) {
        let pane = self.active_pane.min(self.panes.len() - 1);
        let next_item = state.pane(pane).current_tab().and_then(|tab| {
            if tab.entries.is_empty() {
                return None;
            }
            let cur_idx = tab
                .entries
                .iter()
                .position(|e| e.path.eq_ignore_ascii_case(&state.quick_look.path))
                .or(tab.focused_index)
                .unwrap_or(0);
            let target_idx = cur_idx.checked_add_signed(delta)?;
            tab.entries.get(target_idx).cloned().map(|e| (target_idx, e))
        });
        let Some((target_idx, item)) = next_item else {
            return;
        };
        if let Some(meta_tab) = self.panes[pane].current_mut() {
            meta_tab.selected_paths = vec![PathBuf::from(&item.path)];
            meta_tab.last_anchor_index = Some(target_idx);
        }
        if let Some(ui_tab) = state.pane_mut(pane).current_tab_mut() {
            ui_tab.selected_ids = vec![item.id.clone()];
            ui_tab.focused_index = Some(target_idx);
        }
        self.show_quick_look_v4(item, state);
    }

    fn step_quick_look_pdf_page(&mut self, forward: bool, state: &mut NanoFilesState) {
        let QuickLookPreviewKind::Pdf(pdf) = &mut state.quick_look.preview_kind else {
            return;
        };
        let next_page = if forward {
            (pdf.page_index + 1).min(pdf.total_pages.saturating_sub(1))
        } else {
            pdf.page_index.saturating_sub(1)
        };
        if next_page == pdf.page_index {
            return;
        }
        pdf.page_index = next_page;
        if let Some(path) = self.quick_look_path.clone()
            && let Some(eng) = self.engine.as_ref()
        {
            self.quick_look_request_id =
                eng.request_pdf_page_async(path, next_page as u32, PDF_RENDER_TARGET_WIDTH_PX);
        }
    }

    fn toggle_quick_look_media_play(
        &mut self,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let QuickLookPreviewKind::VideoAudio(player) = &mut state.quick_look.preview_kind else {
            return;
        };
        let next_playing = !player.playing;
        player.playing = next_playing;
        let pos = player.position_ms;
        let duration = player.duration_ms.max(self.preview_v4.ql_video_duration_ms);
        self.preview_v4.ql_video_position_ms = pos;
        if duration > 0 {
            self.preview_v4.ql_video_duration_ms = duration;
        }
        let session = self.preview_v4.ql_video_session_id.max(1);
        self.preview_v4.ql_video_session_id = session;
        self.preview_v4.stop_video_playback();

        let target_path = self
            .preview_v4
            .ql_video_path
            .clone()
            .or_else(|| self.quick_look_path.clone());

        if !next_playing {
            if let (Some(path), Some(eng)) = (target_path, self.engine.as_ref()) {
                eng.request_video_frame_async(session, path, pos, false, VIDEO_FRAME_MAX_EDGE_PX);
            }
            return;
        }

        self.preview_v4.ql_video_playing = true;
        let play_flag = Arc::new(AtomicBool::new(true));
        self.preview_v4.ql_video_play_flag = Some(Arc::clone(&play_flag));

        let Some(path) = target_path else {
            return;
        };
        if let Some(eng) = self.engine.as_ref() {
            eng.request_video_frame_async(session, path.clone(), pos, true, VIDEO_FRAME_MAX_EDGE_PX);
        }
        if !self.is_headless {
            self.spawn_video_playback_stepper(session, path, play_flag, self_weak);
        }
    }

    fn spawn_video_playback_stepper(
        &self,
        session: u64,
        path: PathBuf,
        play_flag: Arc<AtomicBool>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let handle = self.handle.clone();
        let weak = Weak::clone(self_weak);
        let _ = std::thread::Builder::new()
            .name("nanofiles-ql-video-step".into())
            .spawn(move || {
                let slices = (VIDEO_PLAYBACK_STEP_MS / VIDEO_PLAYBACK_POLL_SLICE_MS).max(1);
                loop {
                    for _ in 0..slices {
                        if !play_flag.load(Ordering::Acquire) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(VIDEO_PLAYBACK_POLL_SLICE_MS));
                    }
                    if !play_flag.load(Ordering::Acquire) {
                        return;
                    }
                    let Some(arc) = weak.upgrade() else {
                        return;
                    };
                    let reached_end = match arc.lock() {
                        Ok(mut ctrl) => {
                            if !ctrl.preview_v4.ql_video_playing
                                || ctrl.preview_v4.ql_video_session_id != session
                                || !play_flag.load(Ordering::Acquire)
                            {
                                return;
                            }
                            let next_pos = ctrl
                                .preview_v4
                                .ql_video_position_ms
                                .saturating_add(VIDEO_PLAYBACK_STEP_MS);
                            let duration = ctrl.preview_v4.ql_video_duration_ms;
                            if duration > 0 && next_pos >= duration {
                                ctrl.preview_v4.ql_video_position_ms = duration;
                                ctrl.preview_v4.stop_video_playback();
                                if let Some(eng) = ctrl.engine.as_ref() {
                                    eng.request_video_frame_async(
                                        session,
                                        path.clone(),
                                        duration,
                                        false,
                                        VIDEO_FRAME_MAX_EDGE_PX,
                                    );
                                }
                                Some(duration)
                            } else {
                                ctrl.preview_v4.ql_video_position_ms = next_pos;
                                if let Some(eng) = ctrl.engine.as_ref() {
                                    eng.request_video_frame_async(
                                        session,
                                        path.clone(),
                                        next_pos,
                                        true,
                                        VIDEO_FRAME_MAX_EDGE_PX,
                                    );
                                } else {
                                    return;
                                }
                                None
                            }
                        }
                        Err(_) => return,
                    };
                    if let Some(end_ms) = reached_end {
                        handle.update(move |st, _| {
                            if st.quick_look.visible
                                && let QuickLookPreviewKind::VideoAudio(player) =
                                    &mut st.quick_look.preview_kind
                            {
                                player.playing = false;
                                player.position_ms = end_ms;
                            }
                        });
                        return;
                    }
                }
            });
    }

    fn seek_quick_look_media(&mut self, delta_ms: i64, state: &mut NanoFilesState) {
        let QuickLookPreviewKind::VideoAudio(player) = &mut state.quick_look.preview_kind else {
            return;
        };
        let duration = player.duration_ms.max(self.preview_v4.ql_video_duration_ms);
        let next_pos = if delta_ms >= 0 {
            player.position_ms.saturating_add(delta_ms as u64)
        } else {
            player.position_ms.saturating_sub(delta_ms.unsigned_abs())
        };
        player.position_ms = if duration > 0 {
            next_pos.min(duration)
        } else {
            next_pos
        };
        self.preview_v4.ql_video_position_ms = player.position_ms;
        let session = self.preview_v4.ql_video_session_id.max(1);
        self.preview_v4.ql_video_session_id = session;
        if let Some(path) = self
            .preview_v4
            .ql_video_path
            .clone()
            .or_else(|| self.quick_look_path.clone())
            && let Some(eng) = self.engine.as_ref()
        {
            eng.request_video_frame_async(
                session,
                path,
                player.position_ms,
                player.playing,
                VIDEO_FRAME_MAX_EDGE_PX,
            );
        }
    }
}
