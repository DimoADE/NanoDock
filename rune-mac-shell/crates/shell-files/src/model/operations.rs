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
        }
    }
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
    },
    Copy {
        created: Vec<PathBuf>,
    },
    BatchRename {
        pairs: Vec<(PathBuf, PathBuf)>,
    },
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
