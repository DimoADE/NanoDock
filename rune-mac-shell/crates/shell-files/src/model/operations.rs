//! File operation, drop shelf, batch rename, progress, and undo models.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// An item staged in the sidebar Drop Shelf.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub normalized_key: String,
}

/// Resolution policy when a target path already exists during copy/move/extract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ConflictPolicy {
    #[default]
    Ask,
    Overwrite,
    Skip,
    KeepBoth,
}

/// Kind of asynchronous file transfer or mutation task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransferKind {
    Copy,
    Move,
    DeleteToTrash,
    PermanentDelete,
    ExtractArchive,
    CreateZip,
}

/// Real-time progress snapshot emitted for background file operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferProgress {
    pub task_id: u64,
    pub kind: TransferKind,
    pub current_item: String,
    pub items_done: usize,
    pub items_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub finished: bool,
    pub cancelled: bool,
    pub error: Option<String>,
    /// Source parent directories affected by this transfer (populated for moves/deletes).
    #[serde(default)]
    pub source_dirs: Vec<PathBuf>,
    /// Target directory of this transfer (populated for copies/moves/extracts).
    #[serde(default)]
    pub dest_dir: Option<PathBuf>,
    /// Actual destination paths written on disk (including `KeepBoth` renamed outputs).
    #[serde(default)]
    pub created_paths: Vec<PathBuf>,
    /// True if any item failed, was skipped due to conflict policy, or the task was cancelled.
    #[serde(default)]
    pub failed_or_skipped: bool,
}

impl TransferProgress {
    /// Creates an initial progress record for a newly started task.
    #[must_use]
    pub fn started(task_id: u64, kind: TransferKind, items_total: usize, bytes_total: u64) -> Self {
        Self {
            task_id,
            kind,
            current_item: String::new(),
            items_done: 0,
            items_total,
            bytes_done: 0,
            bytes_total,
            finished: false,
            cancelled: false,
            error: None,
            source_dirs: Vec::new(),
            dest_dir: None,
            created_paths: Vec::new(),
            failed_or_skipped: false,
        }
    }
}

/// Identity snapshot of a file created during a copy operation, used to verify
/// before undo deletes it so user-edited or replaced files are never lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedFileIdentity {
    pub path: PathBuf,
    pub len: u64,
    pub modified_nanos: Option<u128>,
}

/// Recoverable backup of an existing path overwritten by a copy or move operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverwrittenBackup {
    pub target: PathBuf,
    pub backup: PathBuf,
    pub replaced_len: u64,
    pub replaced_modified_nanos: Option<u128>,
}

/// Reversible mutation record stored in `UndoStack`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoRecord {
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    CreateDir {
        path: PathBuf,
    },
    CreateFile {
        path: PathBuf,
    },
    Move {
        pairs: Vec<(PathBuf, PathBuf)>,
        #[serde(default)]
        overwritten: Vec<OverwrittenBackup>,
    },
    Copy {
        created: Vec<PathBuf>,
        #[serde(default)]
        created_files: Vec<CreatedFileIdentity>,
        #[serde(default)]
        created_dirs: Vec<PathBuf>,
        #[serde(default)]
        overwritten: Vec<OverwrittenBackup>,
    },
    BatchRename {
        pairs: Vec<(PathBuf, PathBuf)>,
    },
}

impl UndoRecord {
    /// Returns `true` when the record has no reversible filesystem changes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Move { pairs, overwritten } => pairs.is_empty() && overwritten.is_empty(),
            Self::Copy {
                created,
                created_files,
                created_dirs,
                overwritten,
            } => {
                created.is_empty()
                    && created_files.is_empty()
                    && created_dirs.is_empty()
                    && overwritten.is_empty()
            }
            Self::BatchRename { pairs } => pairs.is_empty(),
            Self::Rename { .. } | Self::CreateDir { .. } | Self::CreateFile { .. } => false,
        }
    }
}

/// Rule specification for batch renaming a set of files.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BatchRenameRule {
    pub prefix: String,
    pub suffix: String,
    pub find: String,
    pub replace: String,
    pub case_sensitive: bool,
    /// Optional format template containing `{n}` (1-based index) or `{name}` (original stem).
    pub sequence_template: Option<String>,
    pub start_index: usize,
    pub zero_pad_width: usize,
}

/// Single planned rename item produced by batch rename preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchRenameItem {
    pub original: PathBuf,
    pub target: PathBuf,
    pub new_name: String,
    pub changed: bool,
}
