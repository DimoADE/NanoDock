#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Pure-Rust asynchronous file management core engine for NanoFiles.

pub mod archive;
pub mod fs_listing;
pub mod model;
pub mod ops;
pub mod preview;
pub mod service;
pub mod shelf;
pub mod watcher;
pub mod win_shell;

pub use archive::clear_archive_index_cache;
pub use fs_listing::IndexSearchProvider;
pub use model::{
    ArchivePreviewEntry, ArchiveUri, BatchRenameItem, BatchRenameRule, BrowseLocation,
    ConflictPolicy, CreatedFileIdentity, DirSnapshot, FileEntry, FileKind, FilterSpec,
    KnownFolderInfo, KnownFolderKind, NETWORK_LOCATION_URI, OpenWithApp, OverwrittenBackup,
    PreviewContent, ShelfItem, ShellMenuItem, SortColumn, SortOrder, SortSpec, TerminalKind,
    TransferKind, TransferProgress, UndoRecord, VolumeInfo, VolumeKind,
};
pub use ops::{CancelToken, UndoStack};
pub use preview::{
    ArchivePreviewMetadata, load_archive_preview_metadata, load_preview, preview_entry_bytes,
};
pub use service::{FilesEngine, FilesEvent, FilesWakeCallback};
pub use shelf::{DropShelf, ShelfTransferPlan};
pub use watcher::DebouncedDirWatcher;
pub use win_shell::{
    StaShellWorker, is_unc_server_root, parent_browse_location, unc_server_name,
};
