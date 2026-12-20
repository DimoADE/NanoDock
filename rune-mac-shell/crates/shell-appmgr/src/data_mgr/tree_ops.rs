//! Migration plan validation, cycle-safe directory tree copying, and integrity verification.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::data_mgr::storage::is_directory_junction_or_reparse;
use crate::model::{AppMgrError, AppMgrResult, MigrationPlan, MigrationProgress, MigrationStage};

pub(crate) const MAX_COPY_DEPTH: usize = 64;

pub(crate) fn emit<F: FnMut(MigrationProgress)>(
    on_progress: &mut F,
    stage: MigrationStage,
    bytes_copied: u64,
    total_bytes: u64,
    message: &str,
) {
    on_progress(MigrationProgress {
        stage,
        bytes_copied,
        total_bytes,
        message: message.to_string(),
    });
}

pub(crate) fn copy_and_verify_staging<F>(
    src: &Path,
    dst: &Path,
    total_bytes: u64,
    on_progress: &mut F,
) -> AppMgrResult<(usize, u64)>
where
    F: FnMut(MigrationProgress),
{
    emit(
        on_progress,
        MigrationStage::CopyingFiles,
        0,
        total_bytes,
        "Copying files to target location",
    );

    let mut copied_bytes = 0u64;
    if let Err(err) =
        copy_tree_recursive(src, dst, 0, total_bytes, &mut copied_bytes, on_progress)
    {
        let _ = fs::remove_dir_all(dst);
        emit(
            on_progress,
            MigrationStage::RolledBack,
            copied_bytes,
            total_bytes,
            "Copy failed; source directory untouched",
        );
        return Err(err);
    }

    emit(
        on_progress,
        MigrationStage::VerifyingIntegrity,
        copied_bytes,
        total_bytes,
        "Verifying file count and byte integrity",
    );

    match verify_tree_integrity(src, dst) {
        Ok(stats) => Ok(stats),
        Err(err) => {
            let _ = fs::remove_dir_all(dst);
            emit(
                on_progress,
                MigrationStage::RolledBack,
                copied_bytes,
                total_bytes,
                "Integrity mismatch; staging cleaned and source untouched",
            );
            Err(err)
        }
    }
}

pub(crate) fn validate_migration_plan(plan: &MigrationPlan) -> AppMgrResult<()> {
    if plan.source_dir.as_os_str().is_empty() || plan.target_dir.as_os_str().is_empty() {
        return Err(AppMgrError::InvalidInput(
            "source_dir and target_dir must not be empty".into(),
        ));
    }
    if !plan.source_dir.exists() {
        return Err(AppMgrError::NotFound(format!(
            "source directory does not exist: {}",
            plan.source_dir.display()
        )));
    }
    if is_directory_junction_or_reparse(&plan.source_dir) {
        return Err(AppMgrError::InvalidInput(format!(
            "source directory is already a junction or reparse point: {}",
            plan.source_dir.display()
        )));
    }
    if !plan.source_dir.is_dir() {
        return Err(AppMgrError::InvalidInput(format!(
            "source path is not a directory: {}",
            plan.source_dir.display()
        )));
    }
    if is_protected_migration_path(&plan.source_dir) {
        return Err(AppMgrError::ProtectedTarget(format!(
            "refusing to migrate protected system directory: {}",
            plan.source_dir.display()
        )));
    }
    if is_protected_migration_path(&plan.target_dir) {
        return Err(AppMgrError::ProtectedTarget(format!(
            "refusing to migrate into protected system directory: {}",
            plan.target_dir.display()
        )));
    }

    let norm_src = normalize_for_compare(&plan.source_dir);
    let norm_dst = normalize_for_compare(&plan.target_dir);
    if norm_src == norm_dst || is_subpath(&norm_dst, &norm_src) || is_subpath(&norm_src, &norm_dst)
    {
        return Err(AppMgrError::InvalidInput(
            "source_dir and target_dir must not overlap or nest inside each other".into(),
        ));
    }

    if plan.target_dir.exists() {
        let mut entries = fs::read_dir(&plan.target_dir)?;
        if entries.next().is_some() {
            return Err(AppMgrError::InvalidInput(format!(
                "target directory already exists and is not empty: {}",
                plan.target_dir.display()
            )));
        }
    }

    scan_for_unsupported_links(&plan.source_dir, 0)?;

    Ok(())
}

fn scan_for_unsupported_links(dir: &Path, depth: usize) -> AppMgrResult<()> {
    if depth > MAX_COPY_DEPTH {
        return Err(AppMgrError::InvalidInput(format!(
            "source directory nesting exceeded maximum safe migration depth ({MAX_COPY_DEPTH}): {}",
            dir.display()
        )));
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if is_directory_junction_or_reparse(&path) || meta.file_type().is_symlink() {
            return Err(AppMgrError::InvalidInput(format!(
                "source directory contains unsupported nested link or junction: {}",
                path.display()
            )));
        }
        if meta.is_dir() {
            scan_for_unsupported_links(&path, depth + 1)?;
        }
    }
    Ok(())
}

pub(crate) fn build_sibling_staging_path(original: &Path, suffix: &str) -> AppMgrResult<PathBuf> {
    let parent = original.parent().ok_or_else(|| {
        AppMgrError::InvalidInput(format!(
            "cannot determine parent directory for {}",
            original.display()
        ))
    })?;
    let name = original
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            AppMgrError::InvalidInput(format!(
                "cannot determine directory name for {}",
                original.display()
            ))
        })?;

    let direct = parent.join(format!("{name}{suffix}"));
    if !direct.exists() {
        return Ok(direct);
    }
    let pid = std::process::id();
    for n in 0u32..64 {
        let candidate = parent.join(format!("{name}{suffix}_{pid}_{n}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(AppMgrError::Io(
        "could not allocate unique staging backup directory".into(),
    ))
}

pub(crate) fn normalize_for_compare(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    strip_and_lower(&resolved)
}

/// Normalizes a path without following a reparse point at the leaf component itself.
pub(crate) fn normalize_without_following_leaf(path: &Path) -> String {
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canon_parent) = fs::canonicalize(parent)
    {
        return strip_and_lower(&canon_parent.join(name));
    }
    strip_and_lower(path)
}

fn strip_and_lower(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.trim_end_matches('\\').to_ascii_lowercase()
}

fn is_protected_migration_path(path: &Path) -> bool {
    let mut normals: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(s) => normals.push(s.to_string_lossy().to_ascii_lowercase()),
            Component::ParentDir => return true,
            _ => {}
        }
    }
    if normals.is_empty() {
        return true;
    }

    let first = normals[0].as_str();
    if matches!(
        first,
        "windows" | "system volume information" | "$recycle.bin" | "recovery"
    ) {
        return true;
    }
    if normals.len() == 1
        && matches!(
            first,
            "program files" | "program files (x86)" | "programdata" | "users"
        )
    {
        return true;
    }
    first == "users" && normals.len() == 2
}

fn copy_tree_recursive<F>(
    src: &Path,
    dst: &Path,
    depth: usize,
    total_bytes: u64,
    copied_bytes: &mut u64,
    on_progress: &mut F,
) -> AppMgrResult<()>
where
    F: FnMut(MigrationProgress),
{
    if depth > MAX_COPY_DEPTH {
        return Err(AppMgrError::Io(
            "directory nesting exceeded maximum safe migration depth".into(),
        ));
    }

    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let meta = fs::symlink_metadata(&src_path)?;
        if is_directory_junction_or_reparse(&src_path) || meta.file_type().is_symlink() {
            return Err(AppMgrError::InvalidInput(format!(
                "refusing to silently skip nested link or junction during copy: {}",
                src_path.display()
            )));
        }
        let dst_path = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_tree_recursive(
                &src_path,
                &dst_path,
                depth + 1,
                total_bytes,
                copied_bytes,
                on_progress,
            )?;
        } else if meta.is_file() {
            let written = fs::copy(&src_path, &dst_path)?;
            *copied_bytes = copied_bytes.saturating_add(written);
            emit(
                on_progress,
                MigrationStage::CopyingFiles,
                *copied_bytes,
                total_bytes,
                &format!("Copied {}", entry.file_name().to_string_lossy()),
            );
        }
    }
    Ok(())
}

pub(crate) fn verify_tree_integrity(src: &Path, dst: &Path) -> AppMgrResult<(usize, u64)> {
    let mut src_manifest = BTreeMap::new();
    let mut dst_manifest = BTreeMap::new();
    collect_file_manifest(src, src, 0, &mut src_manifest)?;
    collect_file_manifest(dst, dst, 0, &mut dst_manifest)?;

    if src_manifest.len() != dst_manifest.len() {
        return Err(AppMgrError::Io(format!(
            "integrity check failed: source has {} files, target has {} files",
            src_manifest.len(),
            dst_manifest.len()
        )));
    }

    let mut total_bytes = 0u64;
    for (rel_path, src_len) in &src_manifest {
        match dst_manifest.get(rel_path) {
            Some(dst_len) if dst_len == src_len => {
                total_bytes = total_bytes.saturating_add(*src_len);
            }
            Some(dst_len) => {
                return Err(AppMgrError::Io(format!(
                    "integrity check failed for {rel_path}: expected {src_len} bytes, got {dst_len}"
                )));
            }
            None => {
                return Err(AppMgrError::Io(format!(
                    "integrity check failed: missing file in target: {rel_path}"
                )));
            }
        }
    }

    Ok((src_manifest.len(), total_bytes))
}

fn collect_file_manifest(
    root: &Path,
    current: &Path,
    depth: usize,
    out: &mut BTreeMap<String, u64>,
) -> AppMgrResult<()> {
    if depth > MAX_COPY_DEPTH {
        return Err(AppMgrError::Io(format!(
            "integrity check exceeded maximum directory depth ({MAX_COPY_DEPTH}): {}",
            current.display()
        )));
    }
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if is_directory_junction_or_reparse(&path) || meta.file_type().is_symlink() {
            return Err(AppMgrError::InvalidInput(format!(
                "integrity check encountered unsupported nested link or junction: {}",
                path.display()
            )));
        }
        if meta.is_dir() {
            collect_file_manifest(root, &path, depth + 1, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('/', "\\")
                .to_ascii_lowercase();
            out.insert(rel, meta.len());
        }
    }
    Ok(())
}

fn is_subpath(candidate: &str, ancestor: &str) -> bool {
    candidate
        .strip_prefix(ancestor)
        .is_some_and(|rest| rest.starts_with('\\'))
}
