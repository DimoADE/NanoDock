//! Reversible quarantine storage for leftover files, directories, and registry backups.
//!
//! Files are moved into `<root>\<batch_id>\files\...` (with cross-volume copy+delete fallback),
//! registry keys are exported to standard UTF-16LE BOM `backup.reg` before removal, and a
//! `manifest.json` records every artifact for lossless one-click restoration.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{
    AppMgrError, AppMgrResult, LeftoverItem, LeftoverKind, QuarantineBatch, QuarantineItemRecord,
    RestoreResult,
};
use crate::uninstall::leftovers::compute_path_size_bounded;
use crate::uninstall::path_guard::is_protected_system_path;
use crate::uninstall::reg_backup::{
    delete_registry_key_safely, export_registry_keys_to_reg_file, is_protected_registry_path,
    restore_reg_backup_file,
};

/// Default retention window (days) before quarantine batches become eligible for pruning.
pub const DEFAULT_QUARANTINE_RETENTION_DAYS: u32 = 30;
const MANIFEST_FILE_NAME: &str = "manifest.json";
const REG_BACKUP_FILE_NAME: &str = "backup.reg";
const SECS_PER_DAY: u64 = 86_400;

static BATCH_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// Returns the default quarantine root directory (`%LOCALAPPDATA%\NanoDock\AppManagerQuarantine`).
pub fn default_quarantine_root() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local)
            .join("NanoDock")
            .join("AppManagerQuarantine")
    } else {
        std::env::temp_dir()
            .join("NanoDock")
            .join("AppManagerQuarantine")
    }
}

/// Quarantines leftover files, directories, shortcuts, and registry keys into `root`.
pub fn quarantine_items_in(
    root: &Path,
    app_id: &str,
    app_name: &str,
    items: &[LeftoverItem],
    retention_days: u32,
) -> AppMgrResult<QuarantineBatch> {
    let actionable: Vec<&LeftoverItem> = items.iter().filter(|i| !i.auto_skipped).collect();
    validate_quarantine_targets(&actionable)?;

    let now_unix_secs = current_unix_secs();
    let batch_id = generate_batch_id(now_unix_secs, app_id);
    let batch_dir = root.join(&batch_id);
    let files_dir = batch_dir.join("files");
    std::fs::create_dir_all(&files_dir)?;

    let mut records = Vec::new();
    let mut reg_paths = Vec::new();
    let mut file_count = 0usize;
    let mut total_size_bytes = 0u64;

    for (idx, item) in actionable.iter().enumerate() {
        match item.kind {
            LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut => {
                let src = Path::new(&item.path);
                if !src.exists() {
                    continue;
                }
                let size = if item.size_bytes > 0 {
                    item.size_bytes
                } else {
                    compute_path_size_bounded(src)
                };
                let leaf = sanitize_leaf_name(
                    src.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("artifact"),
                );
                let rel_path = format!("files/{idx:03}_{leaf}");
                let dest = batch_dir.join(&rel_path);
                move_path_cross_volume(src, &dest)?;
                file_count += 1;
                total_size_bytes = total_size_bytes.saturating_add(size);
                records.push(QuarantineItemRecord {
                    id: item.id.clone(),
                    kind: item.kind,
                    original_path: item.path.clone(),
                    stored_relative_path: rel_path,
                    size_bytes: size,
                    reason: item.reason.clone(),
                });
            }
            LeftoverKind::RegistryKey => {
                reg_paths.push(item.path.clone());
                records.push(QuarantineItemRecord {
                    id: item.id.clone(),
                    kind: item.kind,
                    original_path: item.path.clone(),
                    stored_relative_path: REG_BACKUP_FILE_NAME.to_owned(),
                    size_bytes: 0,
                    reason: item.reason.clone(),
                });
            }
            LeftoverKind::ScheduledTask => {}
        }
    }

    let mut registry_key_count = 0usize;
    let mut reg_backup_file = None;
    if !reg_paths.is_empty() {
        let reg_dest = batch_dir.join(REG_BACKUP_FILE_NAME);
        let exported = export_registry_keys_to_reg_file(&reg_paths, &reg_dest)?;
        if exported > 0 {
            reg_backup_file = Some(REG_BACKUP_FILE_NAME.to_owned());
            for reg_path in &reg_paths {
                delete_registry_key_safely(reg_path)?;
                registry_key_count += 1;
            }
        }
    }

    let batch = QuarantineBatch {
        id: batch_id,
        app_id: app_id.to_owned(),
        app_name: app_name.to_owned(),
        created_unix_secs: now_unix_secs,
        retention_days: retention_days.max(1),
        total_size_bytes,
        file_count,
        registry_key_count,
        reg_backup_file,
        items: records,
    };

    write_manifest_atomic(&batch_dir, &batch)?;
    Ok(batch)
}

/// Lists all quarantine batches stored under `root`, sorted newest-first.
pub fn list_quarantine_batches_in(root: &Path) -> Vec<QuarantineBatch> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut batches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join(MANIFEST_FILE_NAME);
        if let Ok(raw) = std::fs::read_to_string(&manifest_path)
            && let Ok(batch) = serde_json::from_str::<QuarantineBatch>(&raw)
        {
            batches.push(batch);
        }
    }
    batches.sort_by(|a, b| {
        b.created_unix_secs
            .cmp(&a.created_unix_secs)
            .then_with(|| a.id.cmp(&b.id))
    });
    batches
}

/// Restores all quarantined files/directories and registry backups from `batch_id` inside `root`.
/// Removes the quarantine batch directory once restoration succeeds cleanly.
pub fn restore_quarantine_batch_in(root: &Path, batch_id: &str) -> AppMgrResult<RestoreResult> {
    validate_batch_id(batch_id)?;
    let batch_dir = root.join(batch_id);
    if !batch_dir.is_dir() {
        return Err(AppMgrError::NotFound(format!(
            "quarantine batch '{batch_id}' does not exist"
        )));
    }
    let manifest_raw = std::fs::read_to_string(batch_dir.join(MANIFEST_FILE_NAME))?;
    let batch: QuarantineBatch = serde_json::from_str(&manifest_raw)
        .map_err(|e| AppMgrError::InvalidInput(format!("corrupt quarantine manifest: {e}")))?;

    let mut restored_files = 0usize;
    let mut restored_registry_keys = 0usize;
    let mut warnings = Vec::new();

    for item in &batch.items {
        if !matches!(
            item.kind,
            LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut
        ) {
            continue;
        }
        let orig = Path::new(&item.original_path);
        if is_protected_system_path(orig) {
            warnings.push(format!(
                "skipped restoring protected path: {}",
                item.original_path
            ));
            continue;
        }
        let stored = batch_dir.join(&item.stored_relative_path);
        if !stored.exists() {
            warnings.push(format!(
                "missing quarantined artifact for {}",
                item.original_path
            ));
            continue;
        }
        if let Some(parent) = orig.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            warnings.push(format!("failed to create parent for {}: {err}", item.original_path));
            continue;
        }
        if orig.exists() {
            warnings.push(format!(
                "destination already exists, skipped overwrite: {}",
                item.original_path
            ));
            continue;
        }
        match move_path_cross_volume(&stored, orig) {
            Ok(()) => restored_files += 1,
            Err(err) => warnings.push(format!("failed to restore {}: {err}", item.original_path)),
        }
    }

    if let Some(ref reg_name) = batch.reg_backup_file {
        let reg_path = batch_dir.join(reg_name);
        if reg_path.is_file() {
            match restore_reg_backup_file(&reg_path) {
                Ok(count) => restored_registry_keys += count,
                Err(err) => warnings.push(format!("registry backup restore warning: {err}")),
            }
        }
    }

    if warnings.is_empty() {
        let _ = std::fs::remove_dir_all(&batch_dir);
    }

    Ok(RestoreResult {
        batch_id: batch.id,
        restored_files,
        restored_registry_keys,
        warnings,
    })
}

/// Permanently deletes a single quarantine batch directory inside `root`.
pub fn purge_quarantine_batch_in(root: &Path, batch_id: &str) -> AppMgrResult<()> {
    validate_batch_id(batch_id)?;
    let batch_dir = root.join(batch_id);
    if !batch_dir.exists() {
        return Err(AppMgrError::NotFound(format!(
            "quarantine batch '{batch_id}' not found"
        )));
    }
    std::fs::remove_dir_all(&batch_dir)?;
    Ok(())
}

/// Permanently removes all quarantine batches inside `root`, returning the number of batches purged.
pub fn empty_quarantine_in(root: &Path) -> AppMgrResult<usize> {
    if !root.exists() {
        return Ok(0);
    }
    let mut purged = 0usize;
    for entry in std::fs::read_dir(root)? {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if path.is_dir() && path.join(MANIFEST_FILE_NAME).is_file() {
            std::fs::remove_dir_all(&path)?;
            purged += 1;
        }
    }
    Ok(purged)
}

/// Removes quarantine batches whose retention period has elapsed relative to `now_unix_secs`.
pub fn prune_expired_batches_in(root: &Path, now_unix_secs: u64) -> usize {
    let mut pruned = 0usize;
    for batch in list_quarantine_batches_in(root) {
        let ttl_secs = u64::from(batch.retention_days).saturating_mul(SECS_PER_DAY);
        let expires_at = batch.created_unix_secs.saturating_add(ttl_secs);
        if now_unix_secs >= expires_at && purge_quarantine_batch_in(root, &batch.id).is_ok() {
            pruned += 1;
        }
    }
    pruned
}

/// Convenience wrapper using [`default_quarantine_root`].
pub fn quarantine_items(
    app_id: &str,
    app_name: &str,
    items: &[LeftoverItem],
    retention_days: u32,
) -> AppMgrResult<QuarantineBatch> {
    quarantine_items_in(&default_quarantine_root(), app_id, app_name, items, retention_days)
}

/// Convenience wrapper using [`default_quarantine_root`].
pub fn list_quarantine_batches() -> Vec<QuarantineBatch> {
    list_quarantine_batches_in(&default_quarantine_root())
}

/// Convenience wrapper using [`default_quarantine_root`].
pub fn restore_quarantine_batch(batch_id: &str) -> AppMgrResult<RestoreResult> {
    restore_quarantine_batch_in(&default_quarantine_root(), batch_id)
}

/// Convenience wrapper using [`default_quarantine_root`].
pub fn purge_quarantine_batch(batch_id: &str) -> AppMgrResult<()> {
    purge_quarantine_batch_in(&default_quarantine_root(), batch_id)
}

/// Convenience wrapper using [`default_quarantine_root`].
pub fn empty_quarantine() -> AppMgrResult<usize> {
    empty_quarantine_in(&default_quarantine_root())
}

/// Convenience wrapper using [`default_quarantine_root`].
pub fn prune_expired_batches(now_unix_secs: u64) -> usize {
    prune_expired_batches_in(&default_quarantine_root(), now_unix_secs)
}

fn validate_quarantine_targets(items: &[&LeftoverItem]) -> AppMgrResult<()> {
    for item in items {
        match item.kind {
            LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut => {
                if is_protected_system_path(Path::new(&item.path)) {
                    return Err(AppMgrError::ProtectedTarget(format!(
                        "refusing to quarantine protected system path: {}",
                        item.path
                    )));
                }
            }
            LeftoverKind::RegistryKey => {
                if is_protected_registry_path(&item.path) {
                    return Err(AppMgrError::ProtectedTarget(format!(
                        "refusing to quarantine protected registry key: {}",
                        item.path
                    )));
                }
            }
            LeftoverKind::ScheduledTask => {}
        }
    }
    Ok(())
}

fn validate_batch_id(batch_id: &str) -> AppMgrResult<()> {
    if batch_id.is_empty()
        || batch_id.contains(['/', '\\', ':', '\0'])
        || batch_id.contains("..")
    {
        return Err(AppMgrError::InvalidInput(format!(
            "invalid quarantine batch id: {batch_id}"
        )));
    }
    Ok(())
}

fn write_manifest_atomic(batch_dir: &Path, batch: &QuarantineBatch) -> AppMgrResult<()> {
    let json = serde_json::to_string_pretty(batch)
        .map_err(|e| AppMgrError::Io(format!("serialize quarantine manifest: {e}")))?;
    let staging = batch_dir.join("manifest.json.staging");
    let final_path = batch_dir.join(MANIFEST_FILE_NAME);
    std::fs::write(&staging, json)?;
    std::fs::rename(&staging, &final_path)?;
    Ok(())
}

fn move_path_cross_volume(src: &Path, dest: &Path) -> AppMgrResult<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    let meta = std::fs::symlink_metadata(src)?;
    if meta.is_dir() {
        copy_dir_recursive(src, dest)?;
        std::fs::remove_dir_all(src)?;
    } else {
        std::fs::copy(src, dest)?;
        std::fs::remove_file(src)?;
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dest: &Path) -> AppMgrResult<()> {
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let child_src = entry.path();
        let child_dest = dest.join(entry.file_name());
        let meta = std::fs::symlink_metadata(&child_src)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copy_dir_recursive(&child_src, &child_dest)?;
        } else {
            std::fs::copy(&child_src, &child_dest)?;
        }
    }
    Ok(())
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn generate_batch_id(now_unix_secs: u64, app_id: &str) -> String {
    let seq = BATCH_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let slug: String = app_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(32)
        .collect();
    let slug = if slug.is_empty() { "app" } else { &slug };
    format!("{now_unix_secs}_{seq}_{slug}")
}

fn sanitize_leaf_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "artifact".into()
    } else {
        cleaned
    }
}
