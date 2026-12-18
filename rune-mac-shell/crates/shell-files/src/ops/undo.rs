//! Bounded undo / redo stack for reversible file operations.

use std::fs;
use std::io;
use std::path::Path;

use crate::model::UndoRecord;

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
        self.redo_items.clear();
        if self.undo_items.len() >= self.max_history {
            self.undo_items.remove(0);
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
        self.undo_items.clear();
        self.redo_items.clear();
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
        if !matches!(record, UndoRecord::Copy { .. }) {
            self.redo_items.push(record.clone());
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
        UndoRecord::Move { pairs } => {
            for (from, to) in pairs.iter().rev() {
                if let Some(parent) = from.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(to, from)?;
            }
            Ok(())
        }
        UndoRecord::Copy { created } => {
            for path in created.iter().rev() {
                if !path.exists() {
                    continue;
                }
                let meta = fs::symlink_metadata(path)?;
                if meta.is_dir() {
                    fs::remove_dir_all(path)?;
                } else {
                    fs::remove_file(path)?;
                }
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
        UndoRecord::Move { pairs } => {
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
