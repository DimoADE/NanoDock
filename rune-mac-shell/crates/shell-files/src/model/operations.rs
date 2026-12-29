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

/// Process holding an open lock on a file reported by Windows Restart Manager (`OP-P1-04`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockingProcessInfo {
    pub pid: u32,
    pub name: String,
    #[serde(default)]
    pub app_type: String,
}

/// Detailed failure record for an individual item inside a batch transfer (`OP-P0-02`, `OP-P1-04`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferItemFailure {
    pub path: PathBuf,
    pub reason: String,
    #[serde(default)]
    pub locking_processes: Vec<LockingProcessInfo>,
    #[serde(default)]
    pub needs_elevation: bool,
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
    /// Smoothed transfer throughput in bytes per second (`OP-P0-03`).
    #[serde(default)]
    pub bytes_per_sec: u64,
    /// Estimated remaining seconds based on sliding-window throughput (`OP-P0-03`).
    #[serde(default)]
    pub eta_secs: Option<u64>,
    /// Whether the transfer task is currently paused (`OP-P0-03`).
    #[serde(default)]
    pub paused: bool,
    /// Whether post-copy byte-by-byte verification is enabled (`OP-P2-02`).
    #[serde(default)]
    pub verify_after_copy: bool,
    /// Per-item failure details including locking processes and elevation hints (`OP-P0-02`, `OP-P1-04`).
    #[serde(default)]
    pub failed_items: Vec<TransferItemFailure>,
    /// Subset of paths that failed with `ERROR_ACCESS_DENIED` and can be retried via UAC (`OP-P1-04`).
    #[serde(default)]
    pub elevation_candidates: Vec<PathBuf>,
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
            bytes_per_sec: 0,
            eta_secs: None,
            paused: false,
            verify_after_copy: false,
            failed_items: Vec::new(),
            elevation_candidates: Vec::new(),
        }
    }
}

/// Mapping of an original path to its `$R*`/`$I*` entry inside `$Recycle.Bin` for `Ctrl+Z` restore (`OP-P1-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecycledItemRecord {
    pub original: PathBuf,
    pub recycled_data: PathBuf,
    #[serde(default)]
    pub recycled_meta: Option<PathBuf>,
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
    /// Reversible deletion to the Windows Recycle Bin (`OP-P1-03`).
    Recycle {
        pairs: Vec<RecycledItemRecord>,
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
            Self::Recycle { pairs } => pairs.is_empty(),
            Self::Rename { .. } | Self::CreateDir { .. } | Self::CreateFile { .. } => false,
        }
    }
}

/// Rule specification for batch renaming a set of files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Enables bounded ReDoS-safe regex matching for `find` -> `replace` (`OP-P0-04`).
    #[serde(default)]
    pub use_regex: bool,
    /// When `true` (default), keeps the file extension unchanged; when `false`, operates on full filename.
    #[serde(default = "default_true")]
    pub preserve_extension: bool,
}

impl Default for BatchRenameRule {
    fn default() -> Self {
        Self {
            prefix: String::new(),
            suffix: String::new(),
            find: String::new(),
            replace: String::new(),
            case_sensitive: false,
            sequence_template: None,
            start_index: 0,
            zero_pad_width: 0,
            use_regex: false,
            preserve_extension: true,
        }
    }
}

const fn default_true() -> bool {
    true
}

/// Single planned rename item produced by batch rename preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchRenameItem {
    pub original: PathBuf,
    pub target: PathBuf,
    pub new_name: String,
    pub changed: bool,
    /// True when the planned target collides with another item or an existing disk path (`OP-P0-04`).
    #[serde(default)]
    pub collision: bool,
}

/// Supported streaming cryptographic/fast hash algorithms (`OP-P2-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileHashAlgorithm {
    Sha256,
    Blake3,
    Md5,
}

impl FileHashAlgorithm {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sha256 => "SHA-256",
            Self::Blake3 => "BLAKE3",
            Self::Md5 => "MD5",
        }
    }
}

/// Streaming hash calculation progress update (`OP-P2-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHashProgress {
    pub request_id: u64,
    pub path: PathBuf,
    pub algorithm: FileHashAlgorithm,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

/// Completed streaming hash result (`OP-P2-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHashResult {
    pub request_id: u64,
    pub path: PathBuf,
    pub algorithm: FileHashAlgorithm,
    pub hex_digest: String,
    pub bytes_hashed: u64,
    pub elapsed_ms: u64,
}

/// Aggregated multi-selection properties summary for the Liquid Glass Properties modal (`OP-P2-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePropertiesSummary {
    pub paths: Vec<PathBuf>,
    pub display_name: String,
    pub parent_dir: String,
    pub item_count: usize,
    pub file_count: usize,
    pub dir_count: usize,
    pub total_size_bytes: u64,
    pub size_on_disk_bytes: u64,
    pub created_unix_secs: Option<i64>,
    pub modified_unix_secs: Option<i64>,
    pub accessed_unix_secs: Option<i64>,
    pub is_read_only: bool,
    pub is_hidden: bool,
    pub is_system: bool,
    pub is_online_only: bool,
    pub link_target: Option<String>,
    pub kind_label: String,
}

/// Difference classification between two compared folders (`OP-P2-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FolderCompareDiffKind {
    Identical,
    OnlyLeft,
    OnlyRight,
    NewerLeft,
    NewerRight,
    DifferentSize,
}

/// Single aligned entry in a dual-pane folder comparison (`OP-P2-02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderCompareItem {
    pub relative_name: String,
    pub is_dir: bool,
    pub diff_kind: FolderCompareDiffKind,
    pub left_path: Option<PathBuf>,
    pub right_path: Option<PathBuf>,
    pub left_size: Option<u64>,
    pub right_size: Option<u64>,
    pub left_modified_secs: Option<i64>,
    pub right_modified_secs: Option<i64>,
}

/// Completed dual-pane folder diff summary (`OP-P2-02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderCompareResult {
    pub left_dir: PathBuf,
    pub right_dir: PathBuf,
    pub items: Vec<FolderCompareItem>,
    pub only_left_count: usize,
    pub only_right_count: usize,
    pub newer_left_count: usize,
    pub newer_right_count: usize,
    pub different_size_count: usize,
    pub identical_count: usize,
    pub elapsed_ms: u64,
}

/// User-defined custom external tool command with `{path}`/`{dir}`/`{name}` placeholders (`OP-P2-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomExternalCommand {
    pub id: String,
    pub label: String,
    pub executable: String,
    #[serde(default)]
    pub args_template: Vec<String>,
    /// Empty means match all items; otherwise lowercase extensions without leading dot (e.g. `"rs"`).
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub allow_dirs: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub sort_order: i32,
}

/// Persistent ordering & pinning rules for third-party Shell context menu verbs (`OP-P2-03`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContextMenuPinConfig {
    /// Labels or verb keys promoted directly into the top-level NanoFiles context menu.
    #[serde(default)]
    pub pinned_shell_items: Vec<String>,
    /// Explicit priority ordering for third-party Shell menu items.
    #[serde(default)]
    pub ordered_shell_items: Vec<String>,
}
