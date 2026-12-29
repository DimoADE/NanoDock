//! Thin bridge delegating archive indexing, browsing, encrypted password sessions, atomic
//! in-place editing, split-volume discovery, extraction with MOTW propagation, creation, and
//! preview operations from `shell-files` to the shared `shell-archive` engine.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub use shell_archive::{ArchiveIndex, Codepage, ExtractMode, ExtractSummary};

use shell_archive::codecs::{
    create_archive as sa_create_archive, extract_archive as sa_extract_archive, open_archive,
    read_entry_bytes as sa_read_entry_bytes,
};
use shell_archive::encoding::redecode_index;
use shell_archive::ops::edit::run_edit;
use shell_archive::ops::queue::{
    CancelToken as ArchiveCancelToken, PauseFlag, ProgressReporter,
};
use shell_archive::volumes::discover_volumes;
use shell_archive::{
    ArchiveError, ArchiveResult, CompressFormat, CompressLevel, CompressSpec,
    ConflictPolicy as ArchiveConflictPolicy, EditOperation, ExtractOptions, SplitPreset, TaskKind,
    TaskSnapshot, TaskState,
};

use crate::model::{
    ArchivePreviewEntry, ArchiveUri, DirSnapshot, FilterSpec, SortSpec, TransferKind,
    TransferProgress,
};
use crate::ops::CancelToken;

use super::detect::{
    RawArchiveEntry, aggregate_direct_children, is_archive_writable as detect_is_archive_writable,
    sanitize_archive_rel_path,
};

const DEFAULT_LOCALE: &str = "zh-CN";
/// Maximum parsed archive indexes kept in the shared LRU cache.
const MAX_CACHED_ARCHIVES: usize = 4;
/// Maximum total entries retained across all cached archive indexes in the shared LRU cache.
const MAX_CACHED_ARCHIVE_TOTAL_ENTRIES: usize = 100_000;

/// Result of listing a virtual archive directory, cleanly distinguishing password prompts from
/// general I/O failures so `FilesEngine` can emit `FilesEvent::ArchivePasswordRequired`.
#[derive(Debug, Clone)]
pub enum ArchiveListResult {
    Ok(DirSnapshot),
    PasswordRequired { reason: String },
}

/// Discovered multi-volume archive set metadata returned by [`detect_archive_volume_set`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveVolumeSet {
    pub first_volume: PathBuf,
    pub volumes: Vec<PathBuf>,
    pub is_multi_volume: bool,
}

struct CachedArchive {
    key: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    password_fingerprint: Option<u64>,
    index: Arc<ArchiveIndex>,
}

fn archive_index_cache() -> &'static Mutex<VecDeque<CachedArchive>> {
    static CACHE: OnceLock<Mutex<VecDeque<CachedArchive>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn archive_password_cache() -> &'static Mutex<HashMap<PathBuf, String>> {
    static PASSWORDS: OnceLock<Mutex<HashMap<PathBuf, String>>> = OnceLock::new();
    PASSWORDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalize_archive_cache_key(archive_path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let normalized = archive_path
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        PathBuf::from(normalized)
    }
    #[cfg(not(windows))]
    {
        archive_path.to_path_buf()
    }
}

fn fnv1a_fingerprint(secret: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in secret.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn insert_into_cache(
    cache: &mut VecDeque<CachedArchive>,
    item: CachedArchive,
    max_archives: usize,
    max_total_entries: usize,
) {
    cache.retain(|entry| entry.key != item.key);
    let new_entries = item.index.entries.len();
    if max_archives == 0 || new_entries > max_total_entries {
        return;
    }
    let mut current_entries: usize = cache.iter().map(|entry| entry.index.entries.len()).sum();
    while !cache.is_empty()
        && (cache.len() >= max_archives
            || current_entries.saturating_add(new_entries) > max_total_entries)
    {
        if let Some(evicted) = cache.pop_front() {
            current_entries = current_entries.saturating_sub(evicted.index.entries.len());
        }
    }
    cache.push_back(item);
}

/// Clears all cached parsed archive indexes from the shared process-wide LRU cache.
pub fn clear_archive_index_cache() {
    if let Ok(mut cache) = archive_index_cache().lock() {
        cache.clear();
    }
}

/// Evicts any cached parsed index for `archive_path` from the shared LRU cache.
pub fn invalidate_archive_index_cache(archive_path: &Path) {
    let key = normalize_archive_cache_key(archive_path);
    if let Ok(mut cache) = archive_index_cache().lock() {
        cache.retain(|entry| entry.key != key);
    }
}

/// Stores a session-scoped password for `archive_path` and invalidates its cached index so the
/// next open/list/extract uses the newly provided credential.
pub fn set_archive_password(archive_path: &Path, password: impl Into<String>) {
    let key = normalize_archive_cache_key(archive_path);
    if let Ok(mut map) = archive_password_cache().lock() {
        map.insert(key, password.into());
    }
    invalidate_archive_index_cache(archive_path);
}

/// Clears the cached session password for `archive_path` and invalidates its cached index.
pub fn clear_archive_password(archive_path: &Path) {
    let key = normalize_archive_cache_key(archive_path);
    if let Ok(mut map) = archive_password_cache().lock() {
        map.remove(&key);
    }
    invalidate_archive_index_cache(archive_path);
}

/// Returns the session-cached password for `archive_path`, if any.
#[must_use]
pub fn cached_archive_password(archive_path: &Path) -> Option<String> {
    let key = normalize_archive_cache_key(archive_path);
    archive_password_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&key).cloned())
}

/// Clears all session-cached archive passwords across the process.
pub fn clear_all_archive_passwords() {
    if let Ok(mut map) = archive_password_cache().lock() {
        map.clear();
    }
    clear_archive_index_cache();
}

/// Returns `true` when `err` represents a missing or incorrect archive password (`FS-P1-03`).
#[must_use]
pub fn is_password_required_error(err: &io::Error) -> bool {
    if err.kind() != io::ErrorKind::PermissionDenied {
        return false;
    }
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("requires a password")
        || msg.contains("incorrect archive password")
        || msg.contains("password required")
        || msg.contains("wrong password")
}

/// Returns `true` when `archive_path` supports atomic in-place editing (`add`/`delete`/`rename`).
#[must_use]
pub fn is_archive_writable(archive_path: &Path) -> bool {
    detect_is_archive_writable(archive_path)
}

/// Discovers the ordered volume sequence belonging to `path` via `shell_archive::volumes`.
///
/// Returns `io::ErrorKind::NotFound` if a multi-volume sequence is missing an intermediate part.
pub fn detect_archive_volume_set(path: &Path) -> io::Result<ArchiveVolumeSet> {
    let volumes = discover_volumes(path).map_err(archive_error_to_io)?;
    let first_volume = volumes
        .first()
        .cloned()
        .unwrap_or_else(|| path.to_path_buf());
    let is_multi_volume = volumes.len() > 1;
    Ok(ArchiveVolumeSet {
        first_volume,
        volumes,
        is_multi_volume,
    })
}

/// Opens an archive via `shell-archive`, reusing a bounded LRU cache keyed by
/// `(normalized_path, mtime, len, password_fingerprint)` so browsing subdirectories or Quick Look
/// previews never re-decompress `.tar.gz`/`.tar.xz`/`.zip` archives on every click.
pub(crate) fn open_archive_index_cached(
    archive_path: &Path,
) -> Result<Arc<ArchiveIndex>, ArchiveError> {
    if crate::win_shell::is_online_only_path(archive_path) {
        return Err(ArchiveError::Io(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before opening archive",
        )));
    }
    let cached_pw = cached_archive_password(archive_path);
    let pw_fp = cached_pw.as_deref().map(fnv1a_fingerprint);
    let key = normalize_archive_cache_key(archive_path);

    let meta = match fs::metadata(archive_path) {
        Ok(meta) => meta,
        Err(_) => {
            // Let shell-archive produce its canonical error mapping for unreadable paths.
            return open_archive(archive_path, cached_pw.as_deref(), DEFAULT_LOCALE).map(Arc::new);
        }
    };
    let modified = meta.modified().ok();
    let len = meta.len();

    if let Ok(mut cache) = archive_index_cache().lock() {
        if let Some(pos) = cache.iter().position(|entry| {
            entry.key == key
                && entry.modified == modified
                && entry.len == len
                && entry.password_fingerprint == pw_fp
        }) {
            let hit = cache.remove(pos).expect("cache position came from position()");
            let index = Arc::clone(&hit.index);
            cache.push_back(hit);
            return Ok(index);
        }
        cache.retain(|entry| entry.key != key);
    }

    let index = Arc::new(open_archive(
        archive_path,
        cached_pw.as_deref(),
        DEFAULT_LOCALE,
    )?);
    if let Ok(mut cache) = archive_index_cache().lock() {
        insert_into_cache(
            &mut cache,
            CachedArchive {
                key,
                modified,
                len,
                password_fingerprint: pw_fp,
                index: Arc::clone(&index),
            },
            MAX_CACHED_ARCHIVES,
            MAX_CACHED_ARCHIVE_TOTAL_ENTRIES,
        );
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
    if crate::win_shell::is_online_only_path(archive_path) {
        return Err(io::Error::new(io::ErrorKind::WouldBlock, "cloud online-only placeholder"));
    }
    let index =
        open_archive(archive_path, password, DEFAULT_LOCALE).map_err(archive_error_to_io)?;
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

/// Lists direct children of `uri`, explicitly surfacing encrypted-archive password requirements
/// via [`ArchiveListResult::PasswordRequired`] so callers can emit `ArchivePasswordRequired`.
pub fn list_archive_dir_checked(
    uri: &ArchiveUri,
    codepage: Codepage,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> io::Result<ArchiveListResult> {
    let cached = match open_archive_index_cached(&uri.archive_path) {
        Ok(idx) => idx,
        Err(err @ (ArchiveError::PasswordRequired | ArchiveError::WrongPassword)) => {
            return Ok(ArchiveListResult::PasswordRequired {
                reason: err.to_string(),
            });
        }
        Err(err) => return Err(archive_error_to_io(err)),
    };

    let snapshot = if codepage == Codepage::Auto {
        list_archive_dir_from_index(uri, &cached, sort, filter, generation)
    } else {
        let mut index = (*cached).clone();
        redecode_index(&mut index, codepage);
        list_archive_dir_from_index(uri, &index, sort, filter, generation)
    };
    Ok(ArchiveListResult::Ok(snapshot))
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

/// Reads up to `max_bytes` of a single archive entry into memory using the cached session password
/// when available (returning an error matched by [`is_password_required_error`] when locked).
pub fn read_archive_entry_bytes(
    archive_path: &Path,
    entry_path: &str,
    codepage: Codepage,
    max_bytes: usize,
) -> io::Result<Vec<u8>> {
    let cached_pw = cached_archive_password(archive_path);
    sa_read_entry_bytes(
        archive_path,
        entry_path,
        codepage,
        cached_pw.as_deref(),
        max_bytes,
    )
    .map_err(archive_error_to_io)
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

/// Atomically adds `local_paths` into `inner_dir` inside a writable archive and invalidates the
/// cached archive index upon success.
pub fn add_paths_to_archive(
    archive_path: &Path,
    inner_dir: &str,
    local_paths: &[PathBuf],
    cancel: &CancelToken,
) -> io::Result<()> {
    ensure_archive_writable(archive_path)?;
    if local_paths.is_empty() {
        return Ok(());
    }
    for src in local_paths {
        if !src.exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("source path does not exist: {}", src.display()),
            ));
        }
    }
    let trimmed_dir = inner_dir.trim_matches(|c| c == '/' || c == '\\');
    if !trimmed_dir.is_empty() {
        let _ = sanitize_archive_rel_path(trimmed_dir)?;
    }
    let ops = [EditOperation::AddFiles {
        sources: local_paths.to_vec(),
        target_dir: trimmed_dir.to_string(),
    }];
    run_archive_edit_ops(archive_path, &ops, cancel)
}

/// Atomically deletes `inner_paths` from a writable archive and invalidates the cached archive
/// index upon success.
pub fn delete_archive_entries(
    archive_path: &Path,
    inner_paths: &[String],
    cancel: &CancelToken,
) -> io::Result<()> {
    ensure_archive_writable(archive_path)?;
    if inner_paths.is_empty() {
        return Ok(());
    }
    let ops = [EditOperation::DeleteEntries {
        entry_paths: inner_paths.to_vec(),
    }];
    run_archive_edit_ops(archive_path, &ops, cancel)
}

/// Atomically renames `old_inner` to `new_inner` inside a writable archive and invalidates the
/// cached archive index upon success.
pub fn rename_archive_entry(
    archive_path: &Path,
    old_inner: &str,
    new_inner: &str,
    cancel: &CancelToken,
) -> io::Result<()> {
    ensure_archive_writable(archive_path)?;
    let old_norm = old_inner.trim_matches(|c| c == '/' || c == '\\');
    let new_norm = new_inner.trim_matches(|c| c == '/' || c == '\\');
    if old_norm.is_empty() || new_norm.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "archive entry rename paths cannot be empty",
        ));
    }
    let _ = sanitize_archive_rel_path(new_norm)?;
    let ops = [EditOperation::RenameEntry {
        old_path: old_norm.to_string(),
        new_path: new_norm.to_string(),
    }];
    run_archive_edit_ops(archive_path, &ops, cancel)
}

fn ensure_archive_writable(archive_path: &Path) -> io::Result<()> {
    if !is_archive_writable(archive_path) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "archive is read-only or does not support in-place editing: {}",
                archive_path.display()
            ),
        ));
    }
    Ok(())
}

fn run_archive_edit_ops(
    archive_path: &Path,
    ops: &[EditOperation],
    cancel: &CancelToken,
) -> io::Result<()> {
    let cached_pw = cached_archive_password(archive_path);
    let mut sink = |_progress: TransferProgress| {};
    run_with_bridged_progress(
        0,
        TransferKind::CreateZip,
        TaskKind::Edit,
        archive_path.display().to_string(),
        cancel,
        &mut sink,
        |sa_cancel, pause, reporter| {
            run_edit(
                archive_path,
                ops,
                cached_pw.as_deref(),
                sa_cancel,
                pause,
                reporter,
            )
        },
    )?;
    invalidate_archive_index_cache(archive_path);
    Ok(())
}

/// Reads the Windows NTFS Mark-of-the-Web (`:Zone.Identifier`) Alternate Data Stream from `path`,
/// returning `None` on non-Windows platforms or when no MOTW stream is present.
#[must_use]
pub fn read_motw_zone_identifier(path: &Path) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        let ads_path = motw_ads_path(path);
        fs::read(&ads_path).ok().filter(|bytes| !bytes.is_empty())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// Propagates the source archive's `:Zone.Identifier` ADS onto `extracted_file`.
/// Returns `true` if a MOTW stream was copied; errors are logged without failing extraction.
pub fn propagate_motw_to_file(archive_path: &Path, extracted_file: &Path) -> bool {
    let Some(motw_bytes) = read_motw_zone_identifier(archive_path) else {
        return false;
    };
    write_motw_bytes_best_effort(extracted_file, &motw_bytes)
}

#[cfg(windows)]
fn motw_ads_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(":Zone.Identifier");
    PathBuf::from(os)
}

fn write_motw_bytes_best_effort(target_file: &Path, motw_bytes: &[u8]) -> bool {
    #[cfg(windows)]
    {
        let ads_path = motw_ads_path(target_file);
        match fs::write(&ads_path, motw_bytes) {
            Ok(()) => true,
            Err(err) => {
                eprintln!(
                    "[shell-files] MOTW Zone.Identifier write failed for '{}': {err}",
                    target_file.display()
                );
                false
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (target_file, motw_bytes);
        false
    }
}

pub(super) fn snapshot_existing_files_if_motw(root: &Path, has_motw: bool) -> HashSet<PathBuf> {
    if !has_motw || !root.is_dir() {
        return HashSet::new();
    }
    let mut existing = HashSet::new();
    collect_regular_files_non_symlink(root, &mut existing);
    existing
}

pub(super) fn propagate_motw_to_extracted_tree(
    output_dir: &Path,
    preexisting: &HashSet<PathBuf>,
    motw_bytes: Option<&[u8]>,
) {
    let Some(bytes) = motw_bytes else {
        return;
    };
    if !output_dir.is_dir() {
        return;
    }
    let mut after = HashSet::new();
    collect_regular_files_non_symlink(output_dir, &mut after);
    for file in after {
        if preexisting.contains(&file) {
            continue;
        }
        let _ = write_motw_bytes_best_effort(&file, bytes);
    }
}

fn collect_regular_files_non_symlink(root: &Path, out: &mut HashSet<PathBuf>) {
    let mut queue = VecDeque::new();
    queue.push_back(root.to_path_buf());
    while let Some(dir) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                queue.push_back(path);
            } else if ft.is_file() {
                out.insert(path);
            }
        }
    }
}

/// Extracts `archive_path` directly into `dest_dir` via `shell-archive` with 4-layer security
/// (Zip Slip, ADS, Zip Bomb guard, symlink escape protection, and full MOTW inheritance).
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
    let motw_bytes = read_motw_zone_identifier(archive_path);
    let preexisting = snapshot_existing_files_if_motw(dest_dir, motw_bytes.is_some());
    let options = ExtractOptions {
        mode: ExtractMode::Here,
        dest_parent: dest_dir.to_path_buf(),
        conflict_policy: ArchiveConflictPolicy::OverwriteAll,
        codepage: Codepage::Auto,
        password: cached_archive_password(archive_path),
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
    propagate_motw_to_extracted_tree(&summary.output_dir, &preexisting, motw_bytes.as_deref());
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
    let motw_bytes = read_motw_zone_identifier(archive_path);
    let preexisting = snapshot_existing_files_if_motw(dest_parent, motw_bytes.is_some());
    let mut options = ExtractOptions::smart(dest_parent);
    options.mode = mode;
    options.password = password
        .map(str::to_string)
        .or_else(|| cached_archive_password(archive_path));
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
    propagate_motw_to_extracted_tree(&summary.output_dir, &preexisting, motw_bytes.as_deref());
    Ok(summary)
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

pub(super) fn snapshot_to_transfer_progress(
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
        source_dirs: Vec::new(),
        dest_dir: None,
        created_paths: Vec::new(),
        failed_or_skipped: cancelled || snap.state == TaskState::Failed,
        bytes_per_sec: snap.speed_bytes_per_sec,
        eta_secs: snap.eta_secs,
        paused: snap.state == TaskState::Paused,
        verify_after_copy: false,
        failed_items: Vec::new(),
        elevation_candidates: Vec::new(),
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
    super::pause_bridge::run_with_bridged_progress_opt_pause(
        task_id,
        transfer_kind,
        archive_kind,
        title,
        cancel,
        None,
        on_progress,
        job,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_archive::{ArchiveEntry, ArchiveFormat, ArchiveStats};

    fn synthetic_cached_archive(name: &str, entry_count: usize) -> CachedArchive {
        let path = PathBuf::from(format!(r"C:\Synthetic\{name}.zip"));
        let key = normalize_archive_cache_key(&path);
        let entries: Vec<ArchiveEntry> = (0..entry_count)
            .map(|i| ArchiveEntry {
                index: i,
                path: format!("file_{i}.txt"),
                raw_name_bytes: Vec::new(),
                name_is_utf8: true,
                is_dir: false,
                is_symlink: false,
                symlink_target: None,
                size_bytes: 64,
                compressed_bytes: Some(32),
                modified_unix_secs: 0,
                is_encrypted: false,
                crc32: None,
                method: "Store".into(),
            })
            .collect();
        let index = Arc::new(ArchiveIndex {
            archive_path: path.clone(),
            format: ArchiveFormat::Zip,
            detected_codepage: Codepage::Utf8,
            active_codepage: Codepage::Utf8,
            comment: None,
            volume_paths: Vec::new(),
            stats: ArchiveStats::default(),
            entries,
        });
        CachedArchive {
            key,
            modified: None,
            len: entry_count as u64,
            password_fingerprint: None,
            index,
        }
    }

    #[test]
    fn cache_evicts_oldest_entries_to_satisfy_archive_count_and_entry_budget() {
        let mut cache = VecDeque::new();
        for i in 0..5 {
            insert_into_cache(
                &mut cache,
                synthetic_cached_archive(&format!("small_{i}"), 10),
                MAX_CACHED_ARCHIVES,
                MAX_CACHED_ARCHIVE_TOTAL_ENTRIES,
            );
        }
        assert_eq!(cache.len(), MAX_CACHED_ARCHIVES);
        assert_eq!(
            cache[0].index.archive_path,
            PathBuf::from(r"C:\Synthetic\small_1.zip")
        );
        assert_eq!(
            cache[3].index.archive_path,
            PathBuf::from(r"C:\Synthetic\small_4.zip")
        );

        let mut budgeted = VecDeque::new();
        insert_into_cache(&mut budgeted, synthetic_cached_archive("a", 40_000), 4, 100_000);
        insert_into_cache(&mut budgeted, synthetic_cached_archive("b", 40_000), 4, 100_000);
        insert_into_cache(&mut budgeted, synthetic_cached_archive("c", 50_000), 4, 100_000);
        assert_eq!(budgeted.len(), 2);
        assert_eq!(
            budgeted[0].index.archive_path,
            PathBuf::from(r"C:\Synthetic\b.zip")
        );
        assert_eq!(
            budgeted[1].index.archive_path,
            PathBuf::from(r"C:\Synthetic\c.zip")
        );

        insert_into_cache(&mut budgeted, synthetic_cached_archive("huge", 120_000), 4, 100_000);
        let total_after: usize = budgeted.iter().map(|e| e.index.entries.len()).sum();
        assert!(total_after <= 100_000);
    }

    #[test]
    fn clear_archive_index_cache_releases_all_global_entries() {
        {
            let mut cache = archive_index_cache().lock().unwrap_or_else(|e| e.into_inner());
            insert_into_cache(
                &mut cache,
                synthetic_cached_archive("global_clear_probe", 8),
                MAX_CACHED_ARCHIVES,
                MAX_CACHED_ARCHIVE_TOTAL_ENTRIES,
            );
            assert!(!cache.is_empty());
        }
        clear_archive_index_cache();
        let cache = archive_index_cache().lock().unwrap_or_else(|e| e.into_inner());
        assert!(cache.is_empty());
    }

    #[test]
    fn pause_bridge_compress_and_extract_supports_pause_resume_and_cancel() {
        use crate::archive::{create_zip_from_paths_with_pause, extract_archive_with_pause};
        use crate::ops::PauseFlag as FilesPauseFlag;
        use std::sync::atomic::{AtomicBool, Ordering};

        let root = std::env::temp_dir().join(format!("nanofiles-pause-bridge-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src_dir = root.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        for i in 0..20 {
            fs::write(src_dir.join(format!("f_{i:02}.bin")), vec![(i as u8).wrapping_mul(13); 4096]).unwrap();
        }
        let (zip_path, cancel, pause) = (root.join("pack.zip"), CancelToken::new(), FilesPauseFlag::new());
        pause.pause();
        let p_res = pause.clone();
        let handle = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(50)); p_res.resume(); });
        let mut saw_finished = false;
        let created = create_zip_from_paths_with_pause(&[src_dir], &zip_path, 7, &cancel, &pause, |p| { saw_finished |= p.finished; }).unwrap();
        let _ = handle.join();
        assert!(created >= 20 && saw_finished);

        let (pause2, saw_paused) = (FilesPauseFlag::new(), Arc::new(AtomicBool::new(false)));
        pause2.pause();
        let p2_res = pause2.clone();
        let join_handle = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(50)); p2_res.resume(); });
        let saw_cb = Arc::clone(&saw_paused);
        let extracted = extract_archive_with_pause(&zip_path, &root.join("out"), 8, &cancel, &pause2, move |p| {
            if p.paused { saw_cb.store(true, Ordering::Release); }
        }).unwrap();
        let _ = join_handle.join();
        assert!(extracted >= 20 && saw_paused.load(Ordering::Acquire));

        let (cancel3, pause3) = (CancelToken::new(), FilesPauseFlag::new());
        pause3.pause();
        let c3 = cancel3.clone();
        let h = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(40)); c3.cancel(); });
        let err = extract_archive_with_pause(&zip_path, &root.join("out_c"), 9, &cancel3, &pause3, |_| {}).unwrap_err();
        let _ = h.join();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        let _ = fs::remove_dir_all(&root);
    }
}
