//! Domain data models for NanoFiles.

mod entries;
mod location;
mod operations;
pub mod path_ext;
mod preview_types;
mod system;

pub use entries::{
    CloudFileState, DirSnapshot, FileEntry, FileKind, FilterSpec, SearchCategoryFilter,
    SearchFilterToken, SearchMatchSpan, SearchScope, SearchTokenKind, SmartFolderDef, SortColumn,
    SortOrder, SortSpec, VcsFileStatus, classify_extension, extract_lowercase_ext,
    is_archive_extension,
};
pub use location::{
    ArchiveUri, BrowseLocation, GLOBAL_SEARCH_PREFIX, NETWORK_LOCATION_URI, PortableUri,
    RemoteProtocol, RemoteUri, SMART_FOLDER_PREFIX, SiteKind, TAG_LOCATION_PREFIX,
    classify_local_path_site, is_wsl_path, normalize_remote_path,
};
pub use operations::{
    BatchRenameItem, BatchRenameRule, ConflictPolicy, ContextMenuPinConfig, CreatedFileIdentity,
    CustomExternalCommand, FileHashAlgorithm, FileHashProgress, FileHashResult,
    FilePropertiesSummary, FolderCompareDiffKind, FolderCompareItem, FolderCompareResult,
    LockingProcessInfo, OverwrittenBackup, RecycledItemRecord, ShelfItem, TransferItemFailure,
    TransferKind, TransferProgress, UndoRecord,
};
pub use path_ext::{
    EXTENDED_PATH_THRESHOLD, encode_wide_extended_path, encode_wide_raw, needs_extended_prefix,
    strip_extended_prefix, to_extended_win32_path,
};
pub use preview_types::{
    CodeTokenKind, ExifPhotoMeta, HexLine, HexPreviewData, HighlightedLine, HighlightedSpan,
    MarkdownBlock, MediaPlaybackMeta, OfficeDocPreview, OfficeSheetPreview, OfficeSlidePreview,
    PdfPagePreview, SvgPreviewData,
};
pub use system::{
    ArchivePreviewEntry, DirDeltaBatch, DirDeltaOp, FileTagDef, KnownFolderInfo, KnownFolderKind,
    OpenWithApp, PreviewContent, RemoteConnectionProfile, ShellMenuItem, TagColor, TerminalKind,
    VcsKind, VcsRepoSummary, VolumeInfo, VolumeKind,
};
