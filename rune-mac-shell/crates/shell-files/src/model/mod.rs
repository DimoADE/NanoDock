//! Domain data models for NanoFiles.

mod entries;
mod location;
mod operations;
mod system;

pub use entries::{
    DirSnapshot, FileEntry, FileKind, FilterSpec, SortColumn, SortOrder, SortSpec,
    classify_extension, extract_lowercase_ext, is_archive_extension,
};
pub use location::{ArchiveUri, BrowseLocation, NETWORK_LOCATION_URI};
pub use operations::{
    BatchRenameItem, BatchRenameRule, ConflictPolicy, CreatedFileIdentity, OverwrittenBackup,
    ShelfItem, TransferKind, TransferProgress, UndoRecord,
};
pub use system::{
    ArchivePreviewEntry, KnownFolderInfo, KnownFolderKind, OpenWithApp, PreviewContent,
    ShellMenuItem, TerminalKind, VolumeInfo, VolumeKind,
};
