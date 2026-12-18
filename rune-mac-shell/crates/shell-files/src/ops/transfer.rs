//! High-throughput 256 KiB streaming copy/move, permanent delete, and batch rename.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::model::{
    BatchRenameItem, BatchRenameRule, ConflictPolicy, TransferKind, TransferProgress, UndoRecord,
};

use super::cancel::{
    CancelToken, resolve_conflict_path, split_stem_and_ext, unique_keep_both_path,
    validate_file_name,
};

/// Streaming I/O copy buffer size (256 KiB) for high-throughput disk transfers.
pub const STREAM_BUFFER_SIZE: usize = 256 * 1024;

/// Creates a new empty file of the given type inside `parent`, automatically resolving name
/// collisions with `unique_keep_both_path` (e.g. `新建文本文档.txt`, `新建文本文档 (2).txt`).
pub fn create_new_file(parent: &Path, stem: &str, extension: &str) -> io::Result<PathBuf> {
    let clean_stem = stem.trim();
    if clean_stem.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file stem cannot be empty",
        ));
    }
    let clean_ext = extension.trim().trim_start_matches('.');
    let file_name = if clean_ext.is_empty() {
        clean_stem.to_owned()
    } else {
        format!("{clean_stem}.{clean_ext}")
    };
    validate_file_name(&file_name)?;

    let desired = parent.join(&file_name);
    for _ in 0..16 {
        let candidate = unique_keep_both_path(&desired);
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("unable to allocate unique file name under {}", parent.display()),
    ))
}

// Different windows can reach the same directory through different junctions
// or casing. Check the resolved paths on the transfer worker before any writes.
fn validate_destination(sources: &[PathBuf], dir: &Path, policy: ConflictPolicy) -> io::Result<()> {
    // A caller may request a new destination. Resolve the existing parent so
    // an uncreated child of a junction is checked against its real source.
    let absolute = std::path::absolute(dir)?;
    let mut parent = absolute.as_path();
    let dest = loop {
        match fs::canonicalize(parent) {
            Ok(resolved) => {
                let suffix = absolute.strip_prefix(parent).map_err(io::Error::other)?;
                break resolved.join(suffix);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                parent = parent.parent().ok_or(error)?;
            }
            Err(error) => return Err(error),
        }
    };
    for src in sources {
        let overwrite = policy == ConflictPolicy::Overwrite;
        if !src.is_dir() && !overwrite {
            continue;
        }
        let source = fs::canonicalize(src)?;
        let recursive = dest.ancestors().any(|p| p.as_os_str().eq_ignore_ascii_case(source.as_os_str()));
        let same_target = overwrite && src.file_name().is_some_and(|name| {
            fs::canonicalize(dest.join(name)).is_ok_and(|target| target == source)
        });
        if recursive || same_target {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "destination overlaps source"));
        }
    }
    Ok(())
}

/// Copies files and directories into `dest_dir` using 256 KiB streaming buffers.
pub fn copy_items<F>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<UndoRecord>
where
    F: FnMut(TransferProgress),
{
    validate_destination(sources, dest_dir, policy)?;
    let (items_total, bytes_total) = measure_sources(sources);
    let mut progress = TransferProgress::started(task_id, TransferKind::Copy, items_total, bytes_total);
    on_progress(progress.clone());

    let mut buf = vec![0u8; STREAM_BUFFER_SIZE];
    let mut created = Vec::new();

    for src in sources {
        if cancel.is_cancelled() {
            progress.cancelled = true;
            progress.finished = true;
            on_progress(progress);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        let Some(name) = src.file_name() else {
            continue;
        };
        let desired = dest_dir.join(name);
        let Some(dest) = resolve_conflict_path(&desired, policy)? else {
            continue;
        };

        if src.is_dir() {
            copy_dir_recursive(src, &dest, policy, cancel, &mut buf, &mut progress, &mut on_progress)?;
        } else {
            copy_file_stream(src, &dest, cancel, &mut buf, &mut progress, &mut on_progress)?;
        }
        created.push(dest);
    }

    progress.finished = true;
    on_progress(progress);
    Ok(UndoRecord::Copy { created })
}

/// Moves files and directories into `dest_dir`, using O(1) `fs::rename` on same-volume moves
/// and falling back to 256 KiB streaming copy + remove across volumes.
///
/// Defers recursive source size measurement so same-volume renames remain strictly O(1).
pub fn move_items<F>(
    task_id: u64,
    sources: &[PathBuf],
    dest_dir: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<UndoRecord>
where
    F: FnMut(TransferProgress),
{
    validate_destination(sources, dest_dir, policy)?;
    let mut progress = TransferProgress::started(task_id, TransferKind::Move, sources.len(), 0);
    on_progress(progress.clone());

    let mut copy_buf: Option<Vec<u8>> = None;
    let mut pairs = Vec::with_capacity(sources.len());

    for src in sources {
        if cancel.is_cancelled() {
            progress.cancelled = true;
            progress.finished = true;
            on_progress(progress);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "move cancelled"));
        }
        let Some(name) = src.file_name() else {
            continue;
        };
        let desired = dest_dir.join(name);
        if desired == *src {
            continue;
        }
        let Some(dest) = resolve_conflict_path(&desired, policy)? else {
            continue;
        };
        if policy == ConflictPolicy::Overwrite && dest.exists() {
            remove_path(&dest)?;
        }

        progress.current_item = name.to_string_lossy().into_owned();
        match fs::rename(src, &dest) {
            Ok(()) => {
                progress.items_done += 1;
                on_progress(progress.clone());
            }
            Err(_) => {
                let (cnt, sz) = measure_single(src);
                progress.items_total = progress
                    .items_total
                    .saturating_sub(1)
                    .saturating_add(cnt.max(1));
                progress.bytes_total = progress.bytes_total.saturating_add(sz);
                on_progress(progress.clone());

                let buf = copy_buf.get_or_insert_with(|| vec![0u8; STREAM_BUFFER_SIZE]);
                if src.is_dir() {
                    copy_dir_recursive(src, &dest, policy, cancel, buf, &mut progress, &mut on_progress)?;
                    fs::remove_dir_all(src)?;
                } else {
                    copy_file_stream(src, &dest, cancel, buf, &mut progress, &mut on_progress)?;
                    fs::remove_file(src)?;
                }
            }
        }
        pairs.push((src.clone(), dest));
    }

    progress.finished = true;
    on_progress(progress);
    Ok(UndoRecord::Move { pairs })
}

/// Permanently deletes the provided files or directories (bypassing Recycle Bin).
pub fn permanent_delete<F>(
    task_id: u64,
    paths: &[PathBuf],
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<usize>
where
    F: FnMut(TransferProgress),
{
    let mut progress = TransferProgress::started(task_id, TransferKind::PermanentDelete, paths.len(), 0);
    on_progress(progress.clone());

    let mut removed = 0usize;
    for path in paths {
        if cancel.is_cancelled() {
            progress.cancelled = true;
            progress.finished = true;
            on_progress(progress);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "delete cancelled"));
        }
        progress.current_item = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        remove_path(path)?;
        removed += 1;
        progress.items_done = removed;
        on_progress(progress.clone());
    }

    progress.finished = true;
    on_progress(progress);
    Ok(removed)
}

/// Computes non-destructive batch rename targets for previewing before applying.
#[must_use]
pub fn preview_batch_rename(paths: &[PathBuf], rule: &BatchRenameRule) -> Vec<BatchRenameItem> {
    let start = if rule.start_index == 0 { 1 } else { rule.start_index };
    paths
        .iter()
        .enumerate()
        .map(|(idx, original)| {
            let file_name = original
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (stem, ext) = split_stem_and_ext(&file_name);

            let mut new_stem = if let Some(template) = rule.sequence_template.as_deref()
                && !template.is_empty()
            {
                let seq = format!("{:0width$}", start + idx, width = rule.zero_pad_width);
                template.replace("{n}", &seq).replace("{name}", stem)
            } else {
                stem.to_string()
            };

            if !rule.find.is_empty() {
                new_stem = replace_text(&new_stem, &rule.find, &rule.replace, rule.case_sensitive);
            }
            new_stem = format!("{}{new_stem}{}", rule.prefix, rule.suffix);

            let new_name = if ext.is_empty() {
                new_stem
            } else {
                format!("{new_stem}.{ext}")
            };
            let target = original
                .parent()
                .map_or_else(|| PathBuf::from(&new_name), |p| p.join(&new_name));
            let changed = target != *original;

            BatchRenameItem {
                original: original.clone(),
                target,
                new_name,
                changed,
            }
        })
        .collect()
}

/// Applies a batch rename rule atomically (two-phase staging to avoid intra-batch collisions).
pub fn apply_batch_rename(
    paths: &[PathBuf],
    rule: &BatchRenameRule,
) -> io::Result<(Vec<BatchRenameItem>, UndoRecord)> {
    let plan = preview_batch_rename(paths, rule);
    let mut seen_targets = HashSet::new();
    let sources_lower: HashSet<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
        .collect();

    for item in &plan {
        if !item.changed {
            continue;
        }
        validate_file_name(&item.new_name)?;
        let key = item.target.to_string_lossy().to_ascii_lowercase();
        if !seen_targets.insert(key.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("batch rename collision on {}", item.new_name),
            ));
        }
        if item.target.exists() && !sources_lower.contains(&key) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("target already exists: {}", item.target.display()),
            ));
        }
    }

    // Two-phase rename via unique temporary names to handle swaps/shifts cleanly.
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    let pid = std::process::id();
    for (idx, item) in plan.iter().enumerate() {
        if !item.changed {
            continue;
        }
        let parent = item.original.parent().unwrap_or_else(|| Path::new(""));
        let tmp = parent.join(format!(".nanofiles-rename-{pid}-{idx}.tmp"));
        fs::rename(&item.original, &tmp)?;
        staged.push((item.original.clone(), tmp, item.target.clone()));
    }

    let mut pairs = Vec::with_capacity(staged.len());
    for (orig, tmp, target) in staged {
        fs::rename(&tmp, &target)?;
        pairs.push((orig, target));
    }

    Ok((plan, UndoRecord::BatchRename { pairs }))
}

fn copy_dir_recursive<F>(
    src: &Path,
    dest: &Path,
    policy: ConflictPolicy,
    cancel: &CancelToken,
    buf: &mut [u8],
    progress: &mut TransferProgress,
    on_progress: &mut F,
) -> io::Result<()>
where
    F: FnMut(TransferProgress),
{
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        let entry = entry?;
        let child_src = entry.path();
        let desired = dest.join(entry.file_name());
        let Some(child_dest) = resolve_conflict_path(&desired, policy)? else {
            continue;
        };
        if child_src.is_dir() {
            copy_dir_recursive(&child_src, &child_dest, policy, cancel, buf, progress, on_progress)?;
        } else {
            copy_file_stream(&child_src, &child_dest, cancel, buf, progress, on_progress)?;
        }
    }
    Ok(())
}

fn copy_file_stream<F>(
    src: &Path,
    dest: &Path,
    cancel: &CancelToken,
    buf: &mut [u8],
    progress: &mut TransferProgress,
    on_progress: &mut F,
) -> io::Result<()>
where
    F: FnMut(TransferProgress),
{
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    progress.current_item = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut reader = File::open(src)?;
    let mut writer = File::create(dest)?;
    loop {
        if cancel.is_cancelled() {
            drop(writer);
            let _ = fs::remove_file(dest);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "copy cancelled"));
        }
        let n = reader.read(buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        progress.bytes_done = progress.bytes_done.saturating_add(n as u64);
        on_progress(progress.clone());
    }
    writer.flush()?;
    progress.items_done += 1;
    on_progress(progress.clone());
    Ok(())
}

fn measure_sources(sources: &[PathBuf]) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    for src in sources {
        let (c, b) = measure_single(src);
        count += c;
        bytes = bytes.saturating_add(b);
    }
    (count, bytes)
}

fn measure_single(path: &Path) -> (usize, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if !meta.is_dir() {
        return (1, meta.len());
    }
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(iter) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in iter.flatten() {
            let Ok(m) = entry.metadata() else {
                continue;
            };
            if m.is_dir() {
                stack.push(entry.path());
            } else {
                count += 1;
                bytes = bytes.saturating_add(m.len());
            }
        }
    }
    (count.max(1), bytes)
}

fn remove_path(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn replace_text(input: &str, find: &str, replace: &str, case_sensitive: bool) -> String {
    if case_sensitive {
        return input.replace(find, replace);
    }
    let lower_input = input.to_lowercase();
    let lower_find = find.to_lowercase();
    if lower_find.is_empty() || lower_input.len() != input.len() {
        return input.replace(find, replace);
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = lower_input[cursor..].find(&lower_find) {
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        out.push_str(replace);
        cursor = start + lower_find.len();
    }
    out.push_str(&input[cursor..]);
    out
}
