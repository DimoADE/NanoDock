//! Smart extraction planner, OS/dev junk filtering, and file conflict resolution.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::detect::strip_archive_stem;
use crate::model::{ArchiveEntry, ConflictPolicy, ExtractMode, ExtractPlan};

/// Outcome of resolving a destination path collision against a [`ConflictPolicy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictResolution {
    Write(PathBuf),
    Skip,
    AskUser,
}

/// Returns `true` when `rel_path` is macOS/Windows desktop metadata junk (`__MACOSX/`,
/// `.DS_Store`, `Thumbs.db`, `desktop.ini`).
#[must_use]
pub fn is_os_junk_entry(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/");
    let trimmed = norm.trim_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    for seg in trimmed.split('/') {
        if seg.eq_ignore_ascii_case("__MACOSX") {
            return true;
        }
    }
    let leaf = trimmed.rsplit('/').next().unwrap_or(trimmed);
    leaf.eq_ignore_ascii_case(".DS_Store")
        || leaf.eq_ignore_ascii_case("Thumbs.db")
        || leaf.eq_ignore_ascii_case("desktop.ini")
}

/// Returns `true` when `rel_path` belongs to common development build/cache directories
/// (`target/`, `node_modules/`, `.git/`, `__pycache__/`).
#[must_use]
pub fn is_dev_build_entry(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/");
    let trimmed = norm.trim_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    trimmed.split('/').any(|seg| {
        seg.eq_ignore_ascii_case("target")
            || seg.eq_ignore_ascii_case("node_modules")
            || seg.eq_ignore_ascii_case(".git")
            || seg.eq_ignore_ascii_case("__pycache__")
    })
}

/// Computes a zero-I/O extraction plan that avoids directory bombs and double-nested folders.
#[must_use]
pub fn plan_smart_extract(
    archive_path: &Path,
    entries: &[ArchiveEntry],
    mode: ExtractMode,
    dest_parent: &Path,
    ignore_os_junk: bool,
) -> ExtractPlan {
    let mut ignored_junk_count = 0usize;
    let mut top_levels: BTreeSet<String> = BTreeSet::new();

    for entry in entries {
        let norm = entry.path.replace('\\', "/");
        let trimmed = norm.trim_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if ignore_os_junk && is_os_junk_entry(trimmed) {
            ignored_junk_count += 1;
            continue;
        }
        if let Some(root) = trimmed.split('/').next()
            && !root.is_empty()
            && root != "."
        {
            top_levels.insert(root.to_string());
        }
    }

    let effective_top_level_count = top_levels.len();
    let stem = strip_archive_stem(archive_path);

    match mode {
        ExtractMode::Here | ExtractMode::CustomDir => ExtractPlan {
            mode,
            target_dir: dest_parent.to_path_buf(),
            creates_subfolder: false,
            subfolder_name: None,
            effective_top_level_count,
            ignored_junk_count,
        },
        ExtractMode::Subfolder => ExtractPlan {
            mode,
            target_dir: dest_parent.join(&stem),
            creates_subfolder: true,
            subfolder_name: Some(stem),
            effective_top_level_count,
            ignored_junk_count,
        },
        ExtractMode::Smart => {
            if effective_top_level_count >= 2 {
                ExtractPlan {
                    mode,
                    target_dir: dest_parent.join(&stem),
                    creates_subfolder: true,
                    subfolder_name: Some(stem),
                    effective_top_level_count,
                    ignored_junk_count,
                }
            } else {
                ExtractPlan {
                    mode,
                    target_dir: dest_parent.to_path_buf(),
                    creates_subfolder: false,
                    subfolder_name: None,
                    effective_top_level_count,
                    ignored_junk_count,
                }
            }
        }
    }
}

/// Resolves how to handle an extraction target path according to `policy`.
#[must_use]
pub fn resolve_conflict_path(
    target: &Path,
    policy: ConflictPolicy,
    entry_mtime_secs: i64,
) -> ConflictResolution {
    if !target.exists() {
        return ConflictResolution::Write(target.to_path_buf());
    }
    match policy {
        ConflictPolicy::OverwriteAll => ConflictResolution::Write(target.to_path_buf()),
        ConflictPolicy::SkipExisting => ConflictResolution::Skip,
        ConflictPolicy::Ask => ConflictResolution::AskUser,
        ConflictPolicy::OverwriteOlder => {
            let existing_secs = existing_mtime_unix_secs(target).unwrap_or(0);
            if entry_mtime_secs > existing_secs {
                ConflictResolution::Write(target.to_path_buf())
            } else {
                ConflictResolution::Skip
            }
        }
        ConflictPolicy::AutoRename => ConflictResolution::Write(next_non_colliding_path(target)),
    }
}

fn existing_mtime_unix_secs(path: &Path) -> Option<i64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let dur = modified.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(dur.as_secs()).ok()
}

fn next_non_colliding_path(target: &Path) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let ext = target.extension().map(|e| e.to_string_lossy().into_owned());

    for n in 2u32..=99_999 {
        let name = match &ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem} (copy)"))
}
