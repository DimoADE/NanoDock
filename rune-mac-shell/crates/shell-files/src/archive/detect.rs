//! Archive format detection, split-volume entry recognition, writability checks, path
//! sanitization delegation to `shell-archive`, and virtual direct-child directory aggregation.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub use shell_archive::ArchiveFormat;

use crate::fs_listing::{matches_filter, sort_entries};
use crate::model::{ArchiveUri, BrowseLocation, DirSnapshot, FileEntry, FilterSpec, SortSpec};

use super::bridge::archive_error_to_io;

/// Split-volume first-part compound suffixes recognized during archive penetration parsing.
/// Longer compound `.tar.*` suffixes MUST precede shorter suffixes so longest suffix matches first.
const SPLIT_FIRST_VOLUME_SUFFIXES: &[&str] = &[
    ".tar.gz.001",
    ".tar.xz.001",
    ".tar.zst.001",
    ".tar.bz2.001",
    ".tar.001",
    ".zip.001",
    ".zipx.001",
    ".cbz.001",
    ".7z.001",
    ".cb7.001",
    ".rar.001",
    ".part1.rar",
    ".part01.rar",
    ".part001.rar",
];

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

/// Returns `true` when `path` is the entry-point first volume of a split archive
/// (such as `.zip.001`, `.7z.001`, `.tar.001`, `.part1.rar`, `.part01.rar`, or `.z01`).
#[must_use]
pub fn is_split_archive_first_volume(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if let Some((stem, num)) = parse_numeric_volume(&lower) {
        return num == 1 && shell_archive::detect::detect_format_from_path(Path::new(stem)).is_some();
    }
    if let Some(num) = parse_part_rar_number(&lower) {
        return num == 1;
    }
    if let Some(num) = parse_z_split_number(&lower) {
        return num == 1;
    }
    false
}

/// Returns `true` when `path` belongs to any multi-volume split archive sequence
/// (`.001`/`.002`..., `.part1.rar`/`.part2.rar`..., `.z01`/`.z02`..., or `.zip` paired with `.z01`).
#[must_use]
pub fn is_split_archive_member(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if let Some((stem, _)) = parse_numeric_volume(&lower)
        && shell_archive::detect::detect_format_from_path(Path::new(stem)).is_some()
    {
        return true;
    }
    if parse_part_rar_number(&lower).is_some() || parse_z_split_number(&lower).is_some() {
        return true;
    }
    if let Some(base) = lower.strip_suffix(".zip")
        && let Some(parent) = path.parent()
    {
        let sibling_len = base.len();
        let raw_stem = name.get(..sibling_len).unwrap_or(base);
        if parent.join(format!("{raw_stem}.z01")).is_file() {
            return true;
        }
    }
    false
}

/// Returns `true` when `archive_path` supports atomic in-place editing (`add`/`delete`/`rename`)
/// via `shell-archive`.
///
/// Formats without pure-Rust in-place writers (such as `.rar`, `.tar.zst`, `.tar.bz2`, and
/// single-file streams), split multi-volume archives, and OS read-only archive files return `false`.
#[must_use]
pub fn is_archive_writable(archive_path: &Path) -> bool {
    if is_split_archive_member(archive_path) {
        return false;
    }
    if let Ok(meta) = std::fs::metadata(archive_path)
        && meta.permissions().readonly()
    {
        return false;
    }
    detect_archive_format(archive_path).is_some_and(ArchiveFormat::supports_in_place_edit)
}

/// Parses a transparent archive penetration path into an [`ArchiveUri`], supporting both
/// standard archives (`C:\dir\foo.zip\sub`) and split first-volume entry points
/// (`C:\dir\backup.zip.001\sub`, `C:\dir\pack.7z.001`).
#[must_use]
pub fn parse_archive_penetration_path(raw: &Path) -> Option<ArchiveUri> {
    let text = raw.to_string_lossy();
    let lower = text.to_ascii_lowercase();

    for suffix in SPLIT_FIRST_VOLUME_SUFFIXES {
        let mut search_start = 0usize;
        while let Some(rel_pos) = lower[search_start..].find(suffix) {
            let end = search_start + rel_pos + suffix.len();
            let next_byte = text.as_bytes().get(end).copied();
            if matches!(next_byte, None | Some(b'\\') | Some(b'/')) {
                let archive_part = &text[..end];
                let inner_part = text.get(end..).unwrap_or("");
                return Some(ArchiveUri::new(PathBuf::from(archive_part), inner_part));
            }
            search_start = end;
        }
    }

    ArchiveUri::parse_penetration_path(raw)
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
///
/// Entries inherit writability from `is_archive_writable(&uri.archive_path)`: writable archives
/// (e.g. `.zip`, `.cbz`, `.7z`, `.tar`, `.tar.gz`, `.tar.xz`) expose `is_readonly = false`, while
/// read-only formats (e.g. `.rar`, split volumes, OS read-only files) preserve `is_readonly = true`.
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
    let is_readonly = !is_archive_writable(&uri.archive_path);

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
                    is_readonly,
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
                is_readonly,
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
        is_partial: false,
        is_similar_fallback: false,
    }
}

fn parse_numeric_volume(lower: &str) -> Option<(&str, u32)> {
    let dot = lower.rfind('.')?;
    let ext = &lower[dot + 1..];
    if ext.len() >= 3 && ext.bytes().all(|b| b.is_ascii_digit()) {
        let num = ext.parse::<u32>().ok()?;
        (num >= 1).then_some((&lower[..dot], num))
    } else {
        None
    }
}

fn parse_part_rar_number(lower: &str) -> Option<u32> {
    let without_rar = lower.strip_suffix(".rar")?;
    let idx = without_rar.rfind(".part")?;
    let digits = &without_rar[idx + 5..];
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        let num = digits.parse::<u32>().ok()?;
        (num >= 1).then_some(num)
    } else {
        None
    }
}

fn parse_z_split_number(lower: &str) -> Option<u32> {
    let dot = lower.rfind('.')?;
    let ext = &lower[dot + 1..];
    if ext.len() >= 3 && ext.starts_with('z') && ext[1..].bytes().all(|b| b.is_ascii_digit()) {
        let num = ext[1..].parse::<u32>().ok()?;
        (num >= 1).then_some(num)
    } else {
        None
    }
}
