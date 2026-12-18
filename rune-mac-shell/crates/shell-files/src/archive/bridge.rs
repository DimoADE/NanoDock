//! Thin bridge delegating archive indexing, browsing, extraction, creation, and preview
//! operations from `shell-files` to the shared `shell-archive` engine.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, SystemTime};

pub use shell_archive::{ArchiveIndex, Codepage, ExtractMode, ExtractSummary};

use shell_archive::codecs::{
    create_archive as sa_create_archive, extract_archive as sa_extract_archive, open_archive,
};
use shell_archive::encoding::redecode_index;
use shell_archive::ops::queue::{
    CancelToken as ArchiveCancelToken, PauseFlag, ProgressReporter,
};
use shell_archive::{
    ArchiveError, ArchiveResult, CompressFormat, CompressLevel, CompressSpec,
    ConflictPolicy as ArchiveConflictPolicy, ExtractOptions, SplitPreset, TaskKind, TaskSnapshot,
    TaskState,
};

use crate::model::{
    ArchivePreviewEntry, ArchiveUri, DirSnapshot, FilterSpec, SortSpec, TransferKind,
    TransferProgress,
};
use crate::ops::CancelToken;

use super::detect::{RawArchiveEntry, aggregate_direct_children};

const DEFAULT_LOCALE: &str = "zh-CN";
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(25);
/// Maximum parsed archive indexes kept in the shared LRU cache.
const MAX_CACHED_ARCHIVES: usize = 8;

struct CachedArchive {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    index: Arc<ArchiveIndex>,
}

fn archive_index_cache() -> &'static Mutex<VecDeque<CachedArchive>> {
    static CACHE: OnceLock<Mutex<VecDeque<CachedArchive>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// Opens an archive via `shell-archive`, reusing a bounded LRU cache keyed by
/// `(path, mtime, len)` so browsing subdirectories or Quick Look previews never re-decompress
/// `.tar.gz`/`.tar.xz`/`.zip` archives on every click.
pub(crate) fn open_archive_index_cached(
    archive_path: &Path,
) -> Result<Arc<ArchiveIndex>, ArchiveError> {
    let meta = match std::fs::metadata(archive_path) {
        Ok(meta) => meta,
        Err(err) => {
            // Let shell-archive produce its canonical error mapping for unreadable paths.
            let _ = err;
            return open_archive(archive_path, None, DEFAULT_LOCALE).map(Arc::new);
        }
    };
    let modified = meta.modified().ok();
    let len = meta.len();

    if let Ok(mut cache) = archive_index_cache().lock() {
        if let Some(pos) = cache.iter().position(|entry| {
            entry.path == archive_path && entry.modified == modified && entry.len == len
        }) {
            let hit = cache.remove(pos).expect("cache position came from position()");
            let index = Arc::clone(&hit.index);
            cache.push_back(hit);
            return Ok(index);
        }
        cache.retain(|entry| entry.path != archive_path);
    }

    let index = Arc::new(open_archive(archive_path, None, DEFAULT_LOCALE)?);
    if let Ok(mut cache) = archive_index_cache().lock() {
        while cache.len() >= MAX_CACHED_ARCHIVES {
            cache.pop_front();
        }
        cache.push_back(CachedArchive {
            path: archive_path.to_path_buf(),
            modified,
            len,
            index: Arc::clone(&index),
        });
    }
    Ok(index)
}

/// Opens an archive via `shell-archive` and returns a shared `Arc<ArchiveIndex>` suitable for
/// zero-reparse handoff between NanoFiles and NanoArchive windows.
pub fn open_shared_archive_index(
    archive_path: &Path,
    password: Option<&str>,
) -> io::Result<Arc<ArchiveIndex>> {
    if password.is_none() {
        return open_archive_index_cached(archive_path).map_err(archive_error_to_io);
    }
    let index = open_archive(archive_path, password, DEFAULT_LOCALE).map_err(archive_error_to_io)?;
    Ok(Arc::new(index))
}

/// Lists direct children of `uri` using an already-parsed [`ArchiveIndex`] with zero disk I/O.
#[must_use]
pub fn list_archive_dir_from_index(
    uri: &ArchiveUri,
    index: &ArchiveIndex,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> DirSnapshot {
    let raw = index.entries.iter().map(|entry| RawArchiveEntry {
        rel_path: entry.path.clone(),
        is_dir: entry.is_dir,
        size_bytes: entry.size_bytes,
        compressed_bytes: entry.compressed_bytes,
        modified_unix_secs: entry.modified_unix_secs,
    });
    aggregate_direct_children(uri, raw, sort, filter, generation)
}

/// Lists direct children of `uri` with an explicit filename [`Codepage`] override (or
/// [`Codepage::Auto`] for automatic GBK/Big5/Shift-JIS/UTF-8 detection).
pub fn list_archive_dir_with_codepage(
    uri: &ArchiveUri,
    codepage: Codepage,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> io::Result<DirSnapshot> {
    let cached = open_archive_index_cached(&uri.archive_path).map_err(archive_error_to_io)?;
    if codepage == Codepage::Auto {
        Ok(list_archive_dir_from_index(
            uri, &cached, sort, filter, generation,
        ))
    } else {
        let mut index = (*cached).clone();
        redecode_index(&mut index, codepage);
        Ok(list_archive_dir_from_index(
            uri, &index, sort, filter, generation,
        ))
    }
}

/// Lists direct children of `uri` across any format supported by `shell-archive` with automatic
/// anti-mojibake filename decoding.
pub fn list_archive_dir(
    uri: &ArchiveUri,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> io::Result<DirSnapshot> {
    list_archive_dir_with_codepage(uri, Codepage::Auto, sort, filter, generation)
}

/// Reads up to `max_entries` archive preview records and returns `(preview_entries, total_entries)`.
pub fn preview_archive_entries(
    archive_path: &Path,
    max_entries: usize,
) -> io::Result<(Vec<ArchivePreviewEntry>, usize)> {
    let index = open_archive_index_cached(archive_path).map_err(archive_error_to_io)?;
    let total = index.entries.len();
    let entries = index
        .entries
        .iter()
        .take(max_entries)
        .map(|entry| ArchivePreviewEntry {
            path: entry.path.clone(),
            is_dir: entry.is_dir,
            size_bytes: entry.size_bytes,
            compressed_bytes: entry.compressed_bytes,
        })
        .collect();
    Ok((entries, total))
}

/// Extracts `archive_path` directly into `dest_dir` via `shell-archive` with 4-layer security
/// (Zip Slip, ADS, Zip Bomb guard, symlink escape protection, and MOTW inheritance).
pub fn extract_archive<F>(
    archive_path: &Path,
    dest_dir: &Path,
    task_id: u64,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<usize>
where
    F: FnMut(TransferProgress),
{
    let options = ExtractOptions {
        mode: ExtractMode::Here,
        dest_parent: dest_dir.to_path_buf(),
        conflict_policy: ArchiveConflictPolicy::OverwriteAll,
        codepage: Codepage::Auto,
        password: None,
        selected_entries: None,
        strip_prefix: None,
        ignore_os_junk: false,
        zip_bomb_guard: true,
        inherit_motw_zone: true,
        external_7z_path: None,
    };
    let summary = run_with_bridged_progress(
        task_id,
        TransferKind::ExtractArchive,
        TaskKind::Extract,
        archive_path.display().to_string(),
        cancel,
        &mut on_progress,
        |sa_cancel, pause, reporter| {
            sa_extract_archive(archive_path, &options, sa_cancel, pause, reporter)
        },
    )?;
    Ok(summary.extracted_files + summary.extracted_dirs)
}

/// Extracts `archive_path` using `shell-archive`'s smart extraction planning (`Smart`, `Here`,
/// `Subfolder`, or `CustomDir`) and returns the full [`ExtractSummary`].
#[allow(clippy::too_many_arguments)]
pub fn smart_extract_archive<F>(
    archive_path: &Path,
    dest_parent: &Path,
    mode: ExtractMode,
    password: Option<&str>,
    task_id: u64,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<ExtractSummary>
where
    F: FnMut(TransferProgress),
{
    let mut options = ExtractOptions::smart(dest_parent);
    options.mode = mode;
    options.password = password.map(str::to_string);
    run_with_bridged_progress(
        task_id,
        TransferKind::ExtractArchive,
        TaskKind::Extract,
        archive_path.display().to_string(),
        cancel,
        &mut on_progress,
        |sa_cancel, pause, reporter| {
            sa_extract_archive(archive_path, &options, sa_cancel, pause, reporter)
        },
    )
}

/// Packages local files and folders into a `.zip` archive via `shell_archive::codecs::create_archive`.
pub fn create_zip_from_paths<F>(
    sources: &[PathBuf],
    output_zip: &Path,
    task_id: u64,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<usize>
where
    F: FnMut(TransferProgress),
{
    let spec = CompressSpec {
        sources: sources.to_vec(),
        output_path: output_zip.to_path_buf(),
        format: CompressFormat::Zip,
        level: CompressLevel::Normal,
        encryption: None,
        split: SplitPreset::None,
        exclude_os_junk: false,
        exclude_dev_build_dirs: false,
        comment: None,
        flatten_roots: false,
    };
    run_with_bridged_progress(
        task_id,
        TransferKind::CreateZip,
        TaskKind::Compress,
        output_zip.display().to_string(),
        cancel,
        &mut on_progress,
        |sa_cancel, pause, reporter| {
            sa_create_archive(&spec, sa_cancel, pause, reporter)?;
            Ok(reporter.snapshot().completed_items)
        },
    )
}

/// Converts a [`shell_archive::ArchiveError`] into a semantically matched [`io::Error`].
#[must_use]
pub(crate) fn archive_error_to_io(err: ArchiveError) -> io::Error {
    match err {
        ArchiveError::Io(io_err) => io_err,
        ArchiveError::UnsupportedFormat(msg) | ArchiveError::ExternalBackendRequired(msg) => {
            io::Error::new(io::ErrorKind::Unsupported, msg)
        }
        ArchiveError::ZipSlipBlocked(msg) => {
            io::Error::new(io::ErrorKind::PermissionDenied, format!("Zip Slip blocked: {msg}"))
        }
        ArchiveError::SecurityBlocked(alert) => {
            io::Error::new(io::ErrorKind::PermissionDenied, alert.reason)
        }
        ArchiveError::PasswordRequired | ArchiveError::WrongPassword => {
            io::Error::new(io::ErrorKind::PermissionDenied, err.to_string())
        }
        ArchiveError::MissingVolume { .. } => {
            io::Error::new(io::ErrorKind::NotFound, err.to_string())
        }
        ArchiveError::Cancelled => {
            io::Error::new(io::ErrorKind::Interrupted, "archive operation cancelled")
        }
        ArchiveError::CorruptArchive(msg) => io::Error::new(io::ErrorKind::InvalidData, msg),
        ArchiveError::Other(msg) => io::Error::other(msg),
    }
}

fn snapshot_to_transfer_progress(
    task_id: u64,
    kind: TransferKind,
    snap: &TaskSnapshot,
) -> TransferProgress {
    let cancelled = snap.state == TaskState::Cancelled;
    let finished = matches!(
        snap.state,
        TaskState::Completed | TaskState::Cancelled | TaskState::Failed
    );
    TransferProgress {
        task_id,
        kind,
        current_item: snap.current_entry.clone(),
        items_done: snap.completed_items,
        items_total: snap.total_items,
        bytes_done: snap.completed_bytes,
        bytes_total: snap.total_bytes,
        finished,
        cancelled,
        error: snap.error_message.clone(),
    }
}

fn run_with_bridged_progress<T, F, Job>(
    task_id: u64,
    transfer_kind: TransferKind,
    archive_kind: TaskKind,
    title: String,
    cancel: &CancelToken,
    on_progress: &mut F,
    job: Job,
) -> io::Result<T>
where
    T: Send,
    F: FnMut(TransferProgress),
    Job: FnOnce(&ArchiveCancelToken, &PauseFlag, &mut ProgressReporter) -> ArchiveResult<T> + Send,
{
    if cancel.is_cancelled() {
        let mut p = TransferProgress::started(task_id, transfer_kind, 0, 0);
        p.cancelled = true;
        p.finished = true;
        on_progress(p);
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "archive operation cancelled",
        ));
    }

    let sa_cancel = ArchiveCancelToken::new();
    let pause = PauseFlag::new();
    let (tx, rx) = mpsc::channel::<TaskSnapshot>();
    let (res_tx, res_rx) = mpsc::sync_channel::<ArchiveResult<T>>(1);

    thread::scope(|scope| {
        let worker_cancel = sa_cancel.clone();
        let worker_pause = pause.clone();
        scope.spawn(move || {
            let mut reporter =
                ProgressReporter::new(task_id, archive_kind, title, String::new(), move |snap| {
                    let _ = tx.send(snap.clone());
                });
            let res = job(&worker_cancel, &worker_pause, &mut reporter);
            match &res {
                Ok(_) => reporter.finish_ok(None),
                Err(ArchiveError::Cancelled) => reporter.finish_cancelled(),
                Err(err) => reporter.finish_err(err.to_string()),
            }
            let _ = res_tx.send(res);
        });

        loop {
            if cancel.is_cancelled() {
                sa_cancel.cancel();
                pause.wake_all();
            }
            match rx.recv_timeout(CANCEL_POLL_INTERVAL) {
                Ok(snap) => {
                    on_progress(snapshot_to_transfer_progress(task_id, transfer_kind, &snap));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    let result = res_rx
        .recv()
        .unwrap_or_else(|_| Err(ArchiveError::Other("archive worker thread panicked".into())));

    result.map_err(archive_error_to_io)
}
