//! Bounded undo / redo stack for reversible file operations.

use std::fs;
use std::io;
use std::path::Path;

use crate::model::{OverwrittenBackup, UndoRecord};

use super::transfer::{capture_file_identity, restore_backup_best_effort};

const DEFAULT_MAX_HISTORY: usize = 100;

/// Reversible operation history supporting Rename, CreateDir, CreateFile, Move, Copy, and BatchRename.
#[derive(Debug, Default)]
pub struct UndoStack {
    undo_items: Vec<UndoRecord>,
    redo_items: Vec<UndoRecord>,
    max_history: usize,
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
            UndoRecord::Copy { .. } => false,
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
        self.clear();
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
        } => {
            if created_files.is_empty() && created_dirs.is_empty() && overwritten.is_empty() {
                // Legacy fallback: never recursively remove non-empty directories.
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

            // 1. Remove only newly created files whose current identity still matches our copy.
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

            // 2. Remove newly created directories bottom-up when empty so overwritten targets
            //    that were replaced by a nested directory tree become removable/restorable.
            for dir in created_dirs.iter().rev() {
                if !dir.exists() {
                    continue;
                }
                ignore_dir_not_empty(fs::remove_dir(dir))?;
            }

            // 3. Restore overwritten targets from backups when unmodified since the copy.
            for entry in overwritten.iter().rev() {
                restore_overwritten_copy_target(entry)?;
            }
            Ok(())
        }
        UndoRecord::BatchRename { pairs } => {
            let reversed: Vec<_> = pairs
                .iter()
                .rev()
                .map(|(from, to)| (to.as_path(), from.as_path()))
                .collect();
            two_phase_rename(&reversed)
        }
    }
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
        Ok(meta) if meta.is_dir() => {
            // Only replace the directory if it is now empty after removing newly copied files.
            match fs::remove_dir(&entry.target) {
                Ok(()) => restore_backup_best_effort(&entry.backup, &entry.target),
                Err(err) if is_dir_not_empty(&err) => Ok(()),
                Err(err) => Err(err),
            }
        }
        Ok(_) => {
            let (cur_len, cur_mod) = capture_file_identity(&entry.target)?;
            if cur_len != entry.replaced_len || cur_mod != entry.replaced_modified_nanos {
                // Target was modified after the copy; keep the user's newer edits.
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
            fs::OpenOptions::new()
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
        UndoRecord::Copy { .. } => Ok(()),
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
