//! Module 4 (`QL`) `FilesEngine` preview and isolated media/thumbnail orchestration:
//! multi-format Quick Look with optional Hex override, zero-disk-write archive entry preview,
//! chunked large-file text paging, native WinRT PDF page rasterization, LAN-safe Photos Wall
//! EXIF metadata batching, and process-isolated video/audio & Shell thumbnail hosting.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::archive::{Codepage, read_archive_entry_bytes};
use crate::fs_listing::is_network_path;
use crate::model::{ArchiveUri, MediaPlaybackMeta, PreviewContent};
use crate::preview::{
    load_preview_with_options, load_text_chunk, parse_exif_meta_from_path,
    preview_entry_bytes_with_options, render_pdf_page_cached,
};
use crate::win_shell::{
    ExtractedShellThumbnail, IsolatedThumbHostClient, IsolatedVideoHostClient, ThumbHostConfig,
    VideoHostConfig, is_online_only_path,
};

use super::engine::{FilesEngine, emit};
use super::events::FilesEvent;

/// Upper bound on archive entry bytes extracted purely in memory for Quick Look (16 MiB).
const MAX_ARCHIVE_ENTRY_PREVIEW_BYTES: usize = 16 * 1024 * 1024;
/// Default poster edge when enriching `PreviewContent::MediaMeta` via the isolated video host.
const DEFAULT_MEDIA_POSTER_EDGE: u32 = 512;
/// Upper bound on local files inspected in a single Photos Wall EXIF metadata batch.
const MAX_PHOTO_METADATA_BATCH: usize = 4_096;

/// Resolves the host binary path for isolated child workers (`--files-video-host` /
/// `--files-thumb-host`), returning `None` under `cargo test` harness executables so test runs
/// safely use the in-process timeout fallback instead of re-spawning the test binary.
fn resolve_isolated_host_exe() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let parent_name = exe
        .parent()
        .and_then(|dir| dir.file_name())
        .and_then(|name| name.to_str());
    let in_cargo_deps = parent_name.is_some_and(|name| name.eq_ignore_ascii_case("deps"));
    let in_cargo_gc_test_out = parent_name.is_some_and(|name| name.eq_ignore_ascii_case("out"))
        && exe.components().any(|comp| {
            comp.as_os_str()
                .to_str()
                .is_some_and(|seg| seg.eq_ignore_ascii_case("build"))
        });
    if in_cargo_deps || in_cargo_gc_test_out {
        return None;
    }
    Some(exe)
}

pub(super) fn create_isolated_video_host() -> Arc<IsolatedVideoHostClient> {
    Arc::new(IsolatedVideoHostClient::new(VideoHostConfig {
        host_exe: resolve_isolated_host_exe(),
        ..VideoHostConfig::default()
    }))
}

pub(super) fn create_isolated_thumb_host() -> Arc<IsolatedThumbHostClient> {
    Arc::new(IsolatedThumbHostClient::new(ThumbHostConfig {
        host_exe: resolve_isolated_host_exe(),
        ..ThumbHostConfig::default()
    }))
}

impl FilesEngine {
    /// Decodes a multi-format Quick Look preview on the local worker pool with optional Hex
    /// override (`force_hex`), emitting `FilesEvent::PreviewReady` or `FilesEvent::PreviewError`.
    ///
    /// For local non-cloud audio/video files (`PreviewContent::MediaMeta`), attempts to enrich
    /// the payload with `PreviewContent::VideoAudio` through the isolated Media Foundation host
    /// when its circuit breaker is closed, gracefully falling back to `MediaMeta` on any error.
    pub fn request_preview_with_hex_async(&self, path: PathBuf, force_hex: bool) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let video_host = Arc::clone(&self.video_host);

        self.worker_pool.submit(move || match load_preview_with_options(&path, force_hex) {
            Ok(mut content) => {
                if !force_hex
                    && matches!(content, PreviewContent::MediaMeta { .. })
                    && !is_network_path(&path)
                    && !is_online_only_path(&path)
                    && !video_host.circuit_state().is_open
                    && let Ok(meta) = video_host.probe_media(&path, DEFAULT_MEDIA_POSTER_EDGE)
                    && (meta.is_video || meta.has_audio || meta.duration_ms.is_some())
                {
                    content = PreviewContent::VideoAudio(meta);
                }
                emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewReady {
                        request_id,
                        path,
                        content,
                    },
                );
            }
            Err(err) => emit(
                &tx,
                &wake,
                FilesEvent::PreviewError {
                    request_id,
                    path,
                    error: err.to_string(),
                },
            ),
        });
        request_id
    }

    /// Reads up to 16 MiB of an archive entry directly into memory and decodes a multi-format
    /// Quick Look preview with **zero disk writes** (`QL-P2-03`), emitting
    /// `FilesEvent::ArchiveEntryPreviewReady` or `FilesEvent::PreviewError`.
    pub fn request_archive_entry_preview_async(&self, uri: ArchiveUri, force_hex: bool) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.worker_pool.submit(move || {
            if is_online_only_path(&uri.archive_path) {
                emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewError {
                        request_id,
                        path: uri.archive_path,
                        error: "cloud online-only placeholder; download required before previewing archive entry"
                            .to_owned(),
                    },
                );
                return;
            }

            match read_archive_entry_bytes(
                &uri.archive_path,
                &uri.inner_path,
                Codepage::Auto,
                MAX_ARCHIVE_ENTRY_PREVIEW_BYTES,
            ) {
                Ok(bytes) => {
                    let file_name = uri
                        .inner_path
                        .rsplit('/')
                        .next()
                        .filter(|segment| !segment.is_empty())
                        .unwrap_or(uri.inner_path.as_str());
                    let content = preview_entry_bytes_with_options(file_name, &bytes, force_hex);
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::ArchiveEntryPreviewReady {
                            request_id,
                            uri,
                            content,
                        },
                    );
                }
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewError {
                        request_id,
                        path: uri.archive_path,
                        error: err.to_string(),
                    },
                ),
            }
        });
        request_id
    }

    /// Streams a syntax-highlighted slice of lines (`start_line..start_line + max_lines`) from a
    /// large text or log file on the local worker pool (`QL-P1-01`), emitting
    /// `FilesEvent::TextChunkReady` or `FilesEvent::PreviewError`.
    pub fn request_text_chunk_async(
        &self,
        path: PathBuf,
        start_line: usize,
        max_lines: usize,
    ) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.worker_pool.submit(move || {
            match load_text_chunk(&path, start_line, max_lines) {
                Ok((lines, has_more, total_bytes)) => emit(
                    &tx,
                    &wake,
                    FilesEvent::TextChunkReady {
                        request_id,
                        path,
                        start_line,
                        lines,
                        has_more,
                        total_bytes,
                    },
                ),
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewError {
                        request_id,
                        path,
                        error: err.to_string(),
                    },
                ),
            }
        });
        request_id
    }

    /// Rasterizes a PDF page via the shared cross-tab WinRT PDF LRU cache on the local worker
    /// pool (`QL-P1-02`), emitting `FilesEvent::PdfPageReady` or `FilesEvent::PreviewError`.
    pub fn request_pdf_page_async(
        &self,
        path: PathBuf,
        page_index: u32,
        target_width_px: u32,
    ) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.worker_pool.submit(move || {
            match render_pdf_page_cached(&path, page_index, target_width_px) {
                Ok(page) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PdfPageReady {
                        request_id,
                        path,
                        page,
                    },
                ),
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewError {
                        request_id,
                        path,
                        error: err.to_string(),
                    },
                ),
            }
        });
        request_id
    }

    /// Batch-parses image dimensions and EXIF capture timestamps for the Photos Wall Masonry view
    /// (`QL-P2-02`).
    ///
    /// Immediately emits an empty `PhotoMetadataBatchReady` for SMB/UNC network directories to
    /// protect LAN bandwidth, and strictly skips `OnlineOnly` cloud placeholders to prevent
    /// accidental file hydration.
    pub fn request_photo_metadata_batch_async(&self, dir: PathBuf, paths: Vec<PathBuf>) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        if is_network_path(&dir) {
            emit(
                &self.event_tx,
                &self.wake_cb,
                FilesEvent::PhotoMetadataBatchReady {
                    dir,
                    items: Vec::new(),
                },
            );
            return request_id;
        }

        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            let mut items = Vec::with_capacity(paths.len().min(MAX_PHOTO_METADATA_BATCH));
            for path in paths.into_iter().take(MAX_PHOTO_METADATA_BATCH) {
                if is_network_path(&path) || is_online_only_path(&path) {
                    continue;
                }
                if let Some(meta) = parse_exif_meta_from_path(&path) {
                    items.push((path, meta));
                }
            }
            emit(&tx, &wake, FilesEvent::PhotoMetadataBatchReady { dir, items });
        });
        request_id
    }

    /// Extracts a system Windows Shell thumbnail via the fault-isolated STA thumbnail host
    /// (`QL-P2-04`), degrading gracefully to `Ok(None)` for cloud placeholders, unsupported types,
    /// or circuit-breaker trips.
    pub fn extract_isolated_shell_thumbnail(
        &self,
        path: &Path,
        target_px: u32,
    ) -> io::Result<Option<ExtractedShellThumbnail>> {
        self.thumb_host.extract_thumbnail(path, target_px)
    }

    /// Probes video/audio metadata and an optional poster frame via the fault-isolated Media
    /// Foundation host (`QL-P2-01`).
    pub fn probe_video_media_isolated(
        &self,
        path: &Path,
        max_poster_edge: u32,
    ) -> io::Result<MediaPlaybackMeta> {
        self.video_host.probe_media(path, max_poster_edge)
    }

    /// Decodes a video frame at `position_ms` via the isolated Media Foundation host on the local
    /// worker pool and emits `FilesEvent::VideoFrameReady` on success (`QL-P2-01`).
    pub fn request_video_frame_async(
        &self,
        session_id: u64,
        path: PathBuf,
        position_ms: u64,
        playing: bool,
        max_edge: u32,
    ) {
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let video_host = Arc::clone(&self.video_host);

        self.worker_pool.submit(move || {
            if let Ok(frame) = video_host.decode_frame_at(&path, position_ms, max_edge) {
                emit(
                    &tx,
                    &wake,
                    FilesEvent::VideoFrameReady {
                        session_id,
                        position_ms: frame.position_ms,
                        duration_ms: frame.duration_ms.unwrap_or(0),
                        playing,
                        width: frame.width,
                        height: frame.height,
                        rgba: frame.rgba,
                    },
                );
            }
        });
    }
}
