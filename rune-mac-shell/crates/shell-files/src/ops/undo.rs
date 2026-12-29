//! Bounded undo / redo stack for reversible file operations with persistent JSON history
//! and startup artifact pruning (`OP-P2-04`).

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::model::{OverwrittenBackup, UndoRecord};

use super::fast_recycle::restore_recycled_item;
use super::transfer::{capture_file_identity, restore_backup_best_effort};

const DEFAULT_MAX_HISTORY: usize = 100;
const PERSIST_SCHEMA_VERSION: u32 = 1;

static PERSIST_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Serialize, Deserialize)]
struct PersistedUndoState {
    version: u32,
    max_history: usize,
    #[serde(default)]
    undo_items: Vec<UndoRecord>,
    #[serde(default)]
    redo_items: Vec<UndoRecord>,
}

/// Reversible operation history supporting Rename, CreateDir, CreateFile, Move, Copy,
/// BatchRename, and Recycle.
#[derive(Debug, Default)]
pub struct UndoStack {
    undo_items: Vec<UndoRecord>,
    redo_items: Vec<UndoRecord>,
    max_history: usize,
    persisted: AtomicBool,
}

impl UndoStack {
    /// Creates an empty stack with the default history limit (100 entries).
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_MAX_HISTORY)
    }

    /// Creates an empty stack bounded to `max_history` entries.
    #[must_use]
    pub fn with_capacity(max_history: usize) -> Self {
        Self {
            undo_items: Vec::new(),
            redo_items: Vec::new(),
            max_history: max_history.max(1),
            persisted: AtomicBool::new(false),
        }
    }

    /// Pushes a newly executed reversible record and clears the redo history.
    pub fn push(&mut self, record: UndoRecord) {
        for discarded in self.redo_items.drain(..) {
            cleanup_record_backups(&discarded);
        }
        if self.undo_items.len() >= self.max_history {
            let evicted = self.undo_items.remove(0);
            cleanup_record_backups(&evicted);
        }
        self.undo_items.push(record);
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_items.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_items.is_empty()
    }

    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo_items.len()
    }

    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.redo_items.len()
    }

    pub fn clear(&mut self) {
        for rec in self.undo_items.drain(..) {
            cleanup_record_backups(&rec);
        }
        for rec in self.redo_items.drain(..) {
            cleanup_record_backups(&rec);
        }
    }

    /// Atomically persists the current undo/redo stack to `path` as JSON (`OP-P2-04`).
    pub fn save_to_path(&self, path: &Path) -> io::Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let payload = PersistedUndoState {
            version: PERSIST_SCHEMA_VERSION,
            max_history: self.max_history,
            undo_items: self.undo_items.clone(),
            redo_items: self.redo_items.clone(),
        };
        let json = serde_json::to_vec_pretty(&payload)
            .map_err(|e| io::Error::other(format!("serialize undo history failed: {e}")))?;

        let seq = PERSIST_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = parent.join(format!(
            ".nanofiles-undo-history-{}-{seq}.tmp",
            std::process::id()
        ));

        let write_res: io::Result<()> = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(&json)?;
            file.flush()?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        if let Err(err) = replace_file_atomically(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        self.persisted.store(true, Ordering::Release);
        Ok(())
    }

    /// Loads persisted undo/redo history from `path`, pruning any entries whose disk artifacts
    /// no longer exist so stale history never breaks undo after restart (`OP-P2-04`).
    pub fn load_from_path(path: &Path) -> io::Result<Self> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::new()),
            Err(err) => return Err(err),
        };
        let state: PersistedUndoState = serde_json::from_slice(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid undo JSON: {e}")))?;
        let max_history = state.max_history.max(1);

        let mut undo_items: Vec<UndoRecord> = state
            .undo_items
            .into_iter()
            .filter(undo_record_artifacts_exist)
            .collect();
        if undo_items.len() > max_history {
            let drop_count = undo_items.len() - max_history;
            undo_items.drain(0..drop_count);
        }

        let mut redo_items: Vec<UndoRecord> = state
            .redo_items
            .into_iter()
            .filter(redo_record_artifacts_exist)
            .collect();
        if redo_items.len() > max_history {
            let drop_count = redo_items.len() - max_history;
            redo_items.drain(0..drop_count);
        }

        Ok(Self {
            undo_items,
            redo_items,
            max_history,
            persisted: AtomicBool::new(true),
        })
    }

    /// Undoes the most recent operation and moves it to the redo stack.
    pub fn undo(&mut self) -> io::Result<Option<UndoRecord>> {
        let Some(record) = self.undo_items.pop() else {
            return Ok(None);
        };
        if let Err(err) = execute_undo(&record) {
            self.undo_items.push(record);
            return Err(err);
        }
        let supports_redo = match &record {
            UndoRecord::Copy { .. } | UndoRecord::Recycle { .. } => false,
            UndoRecord::Move { overwritten, .. } => overwritten.is_empty(),
            _ => true,
        };
        if supports_redo {
            self.redo_items.push(record.clone());
        } else {
            cleanup_record_backups(&record);
        }
        Ok(Some(record))
    }

    /// Redoes the most recently undone operation and moves it back to the undo stack.
    pub fn redo(&mut self) -> io::Result<Option<UndoRecord>> {
        let Some(record) = self.redo_items.pop() else {
            return Ok(None);
        };
        if let Err(err) = execute_redo(&record) {
            self.redo_items.push(record);
            return Err(err);
        }
        self.undo_items.push(record.clone());
        Ok(Some(record))
    }
}

impl Drop for UndoStack {
    fn drop(&mut self) {
        if !*self.persisted.get_mut() {
            self.clear();
        }
    }
}

fn replace_file_atomically(tmp_path: &Path, dest_path: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    use windows::core::PCWSTR;
    use crate::model::path_ext::encode_wide_extended_path;

    let src_w = encode_wide_extended_path(tmp_path);
    let dst_w = encode_wide_extended_path(dest_path);
    // SAFETY: Both buffers are NUL-terminated UTF-16 paths.
    unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|e| io::Error::from_raw_os_error(((e.code().0 as u32) & 0xFFFF) as i32))
}

fn undo_record_artifacts_exist(record: &UndoRecord) -> bool {
    match record {
        UndoRecord::Rename { to, .. } => fs::symlink_metadata(to).is_ok(),
        UndoRecord::CreateDir { path } => fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()),
        UndoRecord::CreateFile { path } => fs::symlink_metadata(path).is_ok_and(|m| m.is_file()),
        UndoRecord::Move { pairs, overwritten } => {
            !pairs.is_empty()
                && pairs.iter().all(|(_, to)| fs::symlink_metadata(to).is_ok())
                && overwritten
                    .iter()
                    .all(|b| fs::symlink_metadata(&b.backup).is_ok())
        }
        UndoRecord::Copy {
            created,
            created_files,
            created_dirs,
            overwritten,
        } => {
            let backups_ok = overwritten
                .iter()
                .all(|b| fs::symlink_metadata(&b.backup).is_ok());
            if !backups_ok {
                return false;
            }
            created.iter().any(|p| fs::symlink_metadata(p).is_ok())
                || created_files
                    .iter()
                    .any(|f| fs::symlink_metadata(&f.path).is_ok())
                || created_dirs.iter().any(|d| fs::symlink_metadata(d).is_ok())
                || !overwritten.is_empty()
        }
        UndoRecord::BatchRename { pairs } => {
            !pairs.is_empty() && pairs.iter().all(|(_, to)| fs::symlink_metadata(to).is_ok())
        }
        UndoRecord::Recycle { pairs } => {
            !pairs.is_empty()
                && pairs
                    .iter()
                    .all(|r| fs::symlink_metadata(&r.recycled_data).is_ok())
        }
    }
}

fn redo_record_artifacts_exist(record: &UndoRecord) -> bool {
    match record {
        UndoRecord::Rename { from, .. } => fs::symlink_metadata(from).is_ok(),
        UndoRecord::CreateDir { path } | UndoRecord::CreateFile { path } => {
            fs::symlink_metadata(path).is_err()
        }
        UndoRecord::Move { pairs, overwritten } => {
            overwritten.is_empty()
                && !pairs.is_empty()
                && pairs.iter().all(|(from, _)| fs::symlink_metadata(from).is_ok())
        }
        UndoRecord::BatchRename { pairs } => {
            !pairs.is_empty() && pairs.iter().all(|(from, _)| fs::symlink_metadata(from).is_ok())
        }
        UndoRecord::Copy { .. } | UndoRecord::Recycle { .. } => false,
    }
}

fn cleanup_record_backups(record: &UndoRecord) {
    let backups: &[OverwrittenBackup] = match record {
        UndoRecord::Copy { overwritten, .. } | UndoRecord::Move { overwritten, .. } => overwritten,
        _ => return,
    };
    for entry in backups {
        if let Ok(meta) = fs::symlink_metadata(&entry.backup) {
            if meta.is_dir() {
                let _ = fs::remove_dir_all(&entry.backup);
            } else {
                let _ = fs::remove_file(&entry.backup);
            }
        }
    }
}

fn execute_undo(record: &UndoRecord) -> io::Result<()> {
    match record {
        UndoRecord::Rename { from, to } => fs::rename(to, from),
        UndoRecord::CreateDir { path } => fs::remove_dir(path),
        UndoRecord::CreateFile { path } => {
            let meta = fs::symlink_metadata(path)?;
            if meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "CreateFile undo target is a directory",
                ));
            }
            if meta.len() > 0 {
                return Err(io::Error::other(
                    "cannot undo CreateFile because file is no longer empty",
                ));
            }
            fs::remove_file(path)
        }
        UndoRecord::Move { pairs, overwritten } => {
            for (from, to) in pairs.iter().rev() {
                if let Some(parent) = from.parent() {
                    fs::create_dir_all(parent)?;
                }
                restore_backup_best_effort(to, from)?;
            }
            for entry in overwritten.iter().rev() {
                if !entry.target.exists() && entry.backup.exists() {
                    if let Some(parent) = entry.target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    restore_backup_best_effort(&entry.backup, &entry.target)?;
                }
            }
            Ok(())
        }
        UndoRecord::Copy {
            created,
            created_files,
            created_dirs,
            overwritten,
        } => undo_copy_record(created, created_files, created_dirs, overwritten),
        UndoRecord::BatchRename { pairs } => {
            let reversed: Vec<_> = pairs
                .iter()
                .rev()
                .map(|(from, to)| (to.as_path(), from.as_path()))
                .collect();
            two_phase_rename(&reversed)
        }
        UndoRecord::Recycle { pairs } => {
            for rec in pairs.iter().rev() {
                restore_recycled_item(rec)?;
            }
            Ok(())
        }
    }
}

fn undo_copy_record(
    created: &[std::path::PathBuf],
    created_files: &[crate::model::CreatedFileIdentity],
    created_dirs: &[std::path::PathBuf],
    overwritten: &[OverwrittenBackup],
) -> io::Result<()> {
    if created_files.is_empty() && created_dirs.is_empty() && overwritten.is_empty() {
        for path in created.iter().rev() {
            if !path.exists() {
                continue;
            }
            let meta = fs::symlink_metadata(path)?;
            if meta.is_dir() {
                ignore_dir_not_empty(fs::remove_dir(path))?;
            } else {
                fs::remove_file(path)?;
            }
        }
        return Ok(());
    }

    for file in created_files.iter().rev() {
        let Ok(meta) = fs::symlink_metadata(&file.path) else {
            continue;
        };
        if meta.is_dir() {
            continue;
        }
        if let Ok((len, modified_nanos)) = capture_file_identity(&file.path)
            && len == file.len
            && modified_nanos == file.modified_nanos
        {
            fs::remove_file(&file.path)?;
        }
    }

    for dir in created_dirs.iter().rev() {
        if !dir.exists() {
            continue;
        }
        ignore_dir_not_empty(fs::remove_dir(dir))?;
    }

    for entry in overwritten.iter().rev() {
        restore_overwritten_copy_target(entry)?;
    }
    Ok(())
}

fn restore_overwritten_copy_target(entry: &OverwrittenBackup) -> io::Result<()> {
    if !entry.backup.exists() {
        return Ok(());
    }
    match fs::symlink_metadata(&entry.target) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = entry.target.parent() {
                fs::create_dir_all(parent)?;
            }
            restore_backup_best_effort(&entry.backup, &entry.target)
        }
        Err(err) => Err(err),
        Ok(meta) if meta.is_dir() => match fs::remove_dir(&entry.target) {
            Ok(()) => restore_backup_best_effort(&entry.backup, &entry.target),
            Err(err) if is_dir_not_empty(&err) => Ok(()),
            Err(err) => Err(err),
        },
        Ok(_) => {
            let (cur_len, cur_mod) = capture_file_identity(&entry.target)?;
            if cur_len != entry.replaced_len || cur_mod != entry.replaced_modified_nanos {
                return Ok(());
            }
            fs::remove_file(&entry.target)?;
            restore_backup_best_effort(&entry.backup, &entry.target)
        }
    }
}

fn ignore_dir_not_empty(res: io::Result<()>) -> io::Result<()> {
    match res {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound || is_dir_not_empty(&err) => Ok(()),
        Err(err) => Err(err),
    }
}

fn is_dir_not_empty(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::DirectoryNotEmpty {
        return true;
    }
    #[cfg(windows)]
    if err.raw_os_error() == Some(145) {
        return true;
    }
    false
}

fn execute_redo(record: &UndoRecord) -> io::Result<()> {
    match record {
        UndoRecord::Rename { from, to } => fs::rename(from, to),
        UndoRecord::CreateDir { path } => fs::create_dir_all(path),
        UndoRecord::CreateFile { path } => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
            Ok(())
        }
        UndoRecord::Move { pairs, .. } => {
            for (from, to) in pairs {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(from, to)?;
            }
            Ok(())
        }
        UndoRecord::Copy { .. } | UndoRecord::Recycle { .. } => Ok(()),
        UndoRecord::BatchRename { pairs } => {
            let forward: Vec<_> = pairs
                .iter()
                .map(|(from, to)| (from.as_path(), to.as_path()))
                .collect();
            two_phase_rename(&forward)
        }
    }
}

fn two_phase_rename(pairs: &[(&Path, &Path)]) -> io::Result<()> {
    let pid = std::process::id();
    let mut staged = Vec::with_capacity(pairs.len());
    for (idx, (src, dst)) in pairs.iter().enumerate() {
        let parent = src.parent().unwrap_or_else(|| Path::new(""));
        let tmp = parent.join(format!(".nanofiles-undo-{pid}-{idx}.tmp"));
        fs::rename(src, &tmp)?;
        staged.push((tmp, *dst));
    }
    for (tmp, dst) in staged {
        fs::rename(&tmp, dst)?;
    }
    Ok(())
}
