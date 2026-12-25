//! Four-stage atomic NTFS Directory Junction migration and lossless revert engine.
//!
//! Stages:
//! 1. `Validating` — verify source/target safety, non-overlap, and non-reparse invariants.
//! 2. `CopyingFiles` — recursively copy every directory and file while reporting progress.
//! 3. `VerifyingIntegrity` — verify file count, relative paths, and byte sizes match exactly.
//! 4. `SwitchingJunction` — rename source to `<name>.__nano_migrate_bak`, create NTFS Junction,
//!    roll back atomically on any failure, and delete backup only after junction succeeds.

use std::fs;
use std::path::Path;

use crate::data_mgr::storage::{is_directory_junction_or_reparse, measure_dir_size_safe};
use crate::data_mgr::tree_ops::{
    MAX_COPY_DEPTH, build_sibling_staging_path, copy_and_verify_staging, emit,
    normalize_for_compare, normalize_without_following_leaf, validate_migration_plan,
};
use crate::model::{
    AppMgrError, AppMgrResult, MigrationPlan, MigrationProgress, MigrationResult, MigrationStage,
};

pub use crate::data_mgr::reparse::{
    create_directory_junction, read_directory_junction, remove_directory_junction,
};

/// Executes a four-stage transactional directory migration to another location/volume and
/// replaces the original path with a transparent NTFS Directory Junction.
pub fn migrate_directory_atomic<F>(
    plan: &MigrationPlan,
    on_progress: F,
) -> AppMgrResult<MigrationResult>
where
    F: FnMut(MigrationProgress),
{
    migrate_directory_atomic_with_junction_fn(plan, on_progress, create_directory_junction)
}

/// Reverts a previously migrated NTFS Directory Junction back into a regular local directory
/// at its original path, verifying integrity before removing the junction and target copy.
pub fn revert_migrated_directory<F>(
    junction_dir: &Path,
    mut on_progress: F,
) -> AppMgrResult<MigrationResult>
where
    F: FnMut(MigrationProgress),
{
    emit(
        &mut on_progress,
        MigrationStage::Validating,
        0,
        0,
        "Validating junction target",
    );

    let Some(target_dir) = read_directory_junction(junction_dir)? else {
        return Err(AppMgrError::InvalidInput(format!(
            "path is not a migrated NTFS Directory Junction: {}",
            junction_dir.display()
        )));
    };
    if !target_dir.is_dir() {
        return Err(AppMgrError::NotFound(format!(
            "junction target directory is missing: {}",
            target_dir.display()
        )));
    }
    if crate::uninstall::path_guard::is_protected_system_path(junction_dir)
        || crate::uninstall::path_guard::is_protected_system_path(&target_dir)
    {
        return Err(AppMgrError::InvalidInput(format!(
            "refusing to revert junction involving protected system path: {} -> {}",
            junction_dir.display(),
            target_dir.display()
        )));
    }
    if normalize_without_following_leaf(junction_dir) == normalize_for_compare(&target_dir) {
        return Err(AppMgrError::InvalidInput(
            "junction and target resolve to the same path".into(),
        ));
    }

    let total_bytes = measure_dir_size_safe(&target_dir, MAX_COPY_DEPTH);
    let temp_restore = build_sibling_staging_path(junction_dir, ".__nano_revert_tmp")?;
    let (files_verified, verified_bytes) =
        copy_and_verify_staging(&target_dir, &temp_restore, total_bytes, &mut on_progress)?;

    emit(
        &mut on_progress,
        MigrationStage::SwitchingJunction,
        verified_bytes,
        total_bytes,
        "Replacing junction with local directory",
    );

    remove_directory_junction(junction_dir)?;
    if let Err(rename_err) = fs::rename(&temp_restore, junction_dir) {
        if let Err(restore_err) = create_directory_junction(junction_dir, &target_dir) {
            return Err(AppMgrError::Io(format!(
                "failed to rename restored directory into place ({rename_err}); recreating junction also failed ({restore_err}); data remains preserved at {} and {}",
                temp_restore.display(),
                target_dir.display()
            )));
        }
        let _ = fs::remove_dir_all(&temp_restore);
        emit(
            &mut on_progress,
            MigrationStage::RolledBack,
            verified_bytes,
            total_bytes,
            "Rename failed; junction restored",
        );
        return Err(AppMgrError::Io(format!(
            "failed to rename restored directory into place: {rename_err}"
        )));
    }

    let _ = fs::remove_dir_all(&target_dir);
    emit(
        &mut on_progress,
        MigrationStage::Completed,
        verified_bytes,
        verified_bytes,
        "Reverted to original location",
    );

    Ok(MigrationResult {
        source_dir: target_dir,
        target_dir: junction_dir.to_path_buf(),
        bytes_moved: verified_bytes,
        files_verified,
        rolled_back: false,
    })
}

/// Internal transactional migration entry point allowing unit tests to inject a failing junction
/// creator and prove atomic backup rollback.
pub(crate) fn migrate_directory_atomic_with_junction_fn<F, J>(
    plan: &MigrationPlan,
    mut on_progress: F,
    mut create_junction_fn: J,
) -> AppMgrResult<MigrationResult>
where
    F: FnMut(MigrationProgress),
    J: FnMut(&Path, &Path) -> AppMgrResult<()>,
{
    emit(
        &mut on_progress,
        MigrationStage::Validating,
        0,
        plan.estimated_bytes,
        "Validating source and target directories",
    );
    validate_migration_plan(plan)?;

    let total_bytes = measure_dir_size_safe(&plan.source_dir, MAX_COPY_DEPTH);
    let (files_verified, verified_bytes) = copy_and_verify_staging(
        &plan.source_dir,
        &plan.target_dir,
        total_bytes,
        &mut on_progress,
    )?;

    emit(
        &mut on_progress,
        MigrationStage::SwitchingJunction,
        verified_bytes,
        total_bytes,
        "Switching source directory to NTFS Junction",
    );

    let backup_dir = build_sibling_staging_path(&plan.source_dir, ".__nano_migrate_bak")?;
    if let Err(rename_err) = fs::rename(&plan.source_dir, &backup_dir) {
        let _ = fs::remove_dir_all(&plan.target_dir);
        emit(
            &mut on_progress,
            MigrationStage::RolledBack,
            verified_bytes,
            total_bytes,
            "Could not rename source directory (files may be in use); rolled back",
        );
        return Err(AppMgrError::Io(format!(
            "failed to rename source directory for junction switch: {rename_err}"
        )));
    }

    if let Err(junc_err) = create_junction_fn(&plan.source_dir, &plan.target_dir) {
        if plan.source_dir.exists() && !is_directory_junction_or_reparse(&plan.source_dir) {
            let _ = fs::remove_dir(&plan.source_dir);
        }
        if let Err(restore_err) = fs::rename(&backup_dir, &plan.source_dir) {
            // Preserve both `backup_dir` and `plan.target_dir` so no data is lost, and do NOT
            // report `RolledBack` when restoration did not succeed.
            return Err(AppMgrError::Io(format!(
                "junction creation failed ({junc_err}); restoring original directory from {} failed ({restore_err}); backup preserved at {}",
                backup_dir.display(),
                backup_dir.display()
            )));
        }
        let _ = fs::remove_dir_all(&plan.target_dir);
        emit(
            &mut on_progress,
            MigrationStage::RolledBack,
            verified_bytes,
            total_bytes,
            "Junction creation failed; original directory atomically restored",
        );
        return Err(junc_err);
    }

    let _ = fs::remove_dir_all(&backup_dir);
    emit(
        &mut on_progress,
        MigrationStage::Completed,
        verified_bytes,
        verified_bytes,
        "Migration completed successfully",
    );

    Ok(MigrationResult {
        source_dir: plan.source_dir.clone(),
        target_dir: plan.target_dir.clone(),
        bytes_moved: verified_bytes,
        files_verified,
        rolled_back: false,
    })
}
