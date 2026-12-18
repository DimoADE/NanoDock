//! Archive format detection, path sanitization delegation to `shell-archive`, and virtual
//! direct-child directory aggregation for NanoFiles.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub use shell_archive::ArchiveFormat;

use crate::fs_listing::{matches_filter, sort_entries};
use crate::model::{ArchiveUri, BrowseLocation, DirSnapshot, FileEntry, FilterSpec, SortSpec};

use super::bridge::archive_error_to_io;

/// Format-agnostic metadata record extracted from an archive index.
#[derive(Debug, Clone)]
pub struct RawArchiveEntry {
    pub rel_path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub compressed_bytes: Option<u64>,
    pub modified_unix_secs: i64,
}

/// Detects the archive format preferring magic bytes on disk and falling back to extension analysis.
#[must_use]
pub fn detect_archive_format(path: &Path) -> Option<ArchiveFormat> {
    shell_archive::detect::detect_archive_format(path)
}

/// Returns `true` when `path` is recognized as a supported archive or compressed stream.
#[must_use]
pub fn is_supported_archive(path: &Path) -> bool {
    shell_archive::detect::is_supported_archive(path)
}

/// Sanitizes an archive entry path via `shell-archive`'s 4-layer security guard (Zip Slip, UNC,
/// drive prefix, ADS, NUL bytes, and reserved Windows device names).
pub fn sanitize_archive_rel_path(raw: &str) -> io::Result<PathBuf> {
    shell_archive::security::sanitize_archive_rel_path(raw).map_err(archive_error_to_io)
}

/// Resolves a safe extraction target path strictly contained within `dest_dir`.
pub fn resolve_safe_extract_path(dest_dir: &Path, raw_entry_name: &str) -> io::Result<PathBuf> {
    shell_archive::security::resolve_safe_extract_path(dest_dir, raw_entry_name)
        .map_err(archive_error_to_io)
}

/// Aggregates flat archive entries into a virtual `DirSnapshot` containing ONLY the direct
/// children of `uri.inner_path` (synthesizing missing parent folders on the fly to prevent OOM).
#[must_use]
pub fn aggregate_direct_children(
    uri: &ArchiveUri,
    raw_entries: impl IntoIterator<Item = RawArchiveEntry>,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> DirSnapshot {
    let prefix = if uri.inner_path.is_empty() {
        String::new()
    } else {
        format!("{}/", uri.inner_path)
    };

    // Map child name -> FileEntry so duplicate/implicit subdirectories collapse cleanly.
    let mut children: BTreeMap<String, FileEntry> = BTreeMap::new();

    for raw in raw_entries {
        let norm = raw
            .rel_path
            .replace('\\', "/")
            .trim_matches('/')
            .to_string();
        if norm.is_empty() {
            continue;
        }
        let Some(rest) = norm.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }

        if let Some((child_dir, _tail)) = rest.split_once('/') {
            if child_dir.is_empty() || child_dir == "." || child_dir == ".." {
                continue;
            }
            children.entry(child_dir.to_string()).or_insert_with(|| {
                let child_uri = uri.join_child(child_dir);
                FileEntry::new(
                    child_uri.display_path(),
                    child_dir.to_string(),
                    true,
                    false,
                    None,
                    raw.modified_unix_secs,
                    raw.modified_unix_secs,
                    child_dir.starts_with('.'),
                    false,
                    true,
                )
            });
        } else {
            if rest == "." || rest == ".." {
                continue;
            }
            let child_uri = uri.join_child(rest);
            let entry = FileEntry::new(
                child_uri.display_path(),
                rest.to_string(),
                raw.is_dir,
                false,
                if raw.is_dir { None } else { Some(raw.size_bytes) },
                raw.modified_unix_secs,
                raw.modified_unix_secs,
                rest.starts_with('.'),
                false,
                true,
            );
            children.insert(rest.to_string(), entry);
        }
    }

    let mut entries: Vec<FileEntry> = children
        .into_values()
        .filter(|e| matches_filter(e, filter))
        .collect();
    sort_entries(&mut entries, sort);

    let total_count = entries.len();
    let total_size_bytes = entries.iter().filter_map(|e| e.size_bytes).sum();

    DirSnapshot {
        generation,
        location: BrowseLocation::Archive(uri.clone()),
        entries,
        total_count,
        total_size_bytes,
        is_network_path: false,
        truncated: false,
    }
}
