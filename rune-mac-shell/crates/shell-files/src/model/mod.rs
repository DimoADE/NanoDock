//! Domain data models for NanoFiles.

mod entries;
mod location;
mod operations;
pub mod path_ext;
mod system;

pub use entries::{
    CloudFileState, DirSnapshot, FileEntry, FileKind, FilterSpec, SortColumn, SortOrder, SortSpec,
    VcsFileStatus, classify_extension, extract_lowercase_ext, is_archive_extension,
};
pub use location::{
    ArchiveUri, BrowseLocation, NETWORK_LOCATION_URI, PortableUri, RemoteProtocol, RemoteUri,
    SiteKind, TAG_LOCATION_PREFIX, classify_local_path_site, is_wsl_path, normalize_remote_path,
};
pub use operations::{
    BatchRenameItem, BatchRenameRule, ConflictPolicy, CreatedFileIdentity, OverwrittenBackup,
    ShelfItem, TransferKind, TransferProgress, UndoRecord,
};
pub use path_ext::{
    EXTENDED_PATH_THRESHOLD, encode_wide_extended_path, encode_wide_raw, needs_extended_prefix,
    strip_extended_prefix, to_extended_win32_path,
};
pub use system::{
    ArchivePreviewEntry, DirDeltaBatch, DirDeltaOp, FileTagDef, KnownFolderInfo, KnownFolderKind,
    OpenWithApp, PreviewContent, RemoteConnectionProfile, ShellMenuItem, TagColor, TerminalKind,
    VcsKind, VcsRepoSummary, VolumeInfo, VolumeKind,
};
