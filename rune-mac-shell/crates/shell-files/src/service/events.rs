//! Event types and UI wakeup callback emitted by `FilesEngine`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::fs_listing::FolderSizeResult;
use crate::model::{
    ArchiveUri, BrowseLocation, ContextMenuPinConfig, CustomExternalCommand, DirDeltaBatch,
    DirSnapshot, ExifPhotoMeta, FileHashProgress, FileHashResult, FilePropertiesSummary,
    FileTagDef, FolderCompareResult, HighlightedLine, KnownFolderInfo, PdfPagePreview,
    PreviewContent, RemoteConnectionProfile, SmartFolderDef, TransferKind, TransferProgress,
    VcsFileStatus, VcsRepoSummary, VolumeInfo,
};

/// Optional UI wakeup hook invoked whenever `FilesEngine` enqueues a new `FilesEvent`.
pub type FilesWakeCallback = Arc<dyn Fn() + Send + Sync + 'static>;

/// Asynchronous events pushed by `FilesEngine` for `shell-app` / `shell-ui` consumption.
#[derive(Debug, Clone)]
pub enum FilesEvent {
    /// Progressive mid-enumeration snapshot emitted before the final sorted `DirLoaded` (`FS-P0-01`).
    DirSnapshotChunk(DirSnapshot),
    DirLoaded(DirSnapshot),
    DirLoadError {
        generation: u64,
        location: BrowseLocation,
        error: String,
    },
    DirectoryChanged(PathBuf),
    /// Incremental single-entry add/update/remove/rename batch from the IOCP watcher (`FS-P1-02`).
    DirDeltaApplied(DirDeltaBatch),
    /// Streaming partial search result batch emitted while BFS/content search runs (`SR-P1-02`).
    SearchSnapshotChunk(DirSnapshot),
    SearchCompleted(DirSnapshot),
    SearchError {
        generation: u64,
        error: String,
    },
    FolderSizeComputed(FolderSizeResult),
    /// Batch subtree folder sizes aggregated from the memory index or volume LRU cache (`SR-P2-01`).
    ChildDirSizesComputed {
        parent: PathBuf,
        sizes: Vec<FolderSizeResult>,
        from_index: bool,
    },
    /// Emitted when saved Smart Folders change (`SR-P2-02`).
    SmartFoldersUpdated(Vec<SmartFolderDef>),
    PreviewReady {
        request_id: u64,
        path: PathBuf,
        content: PreviewContent,
    },
    PreviewError {
        request_id: u64,
        path: PathBuf,
        error: String,
    },
    /// Lazily loaded chunk of lines for large text/log Quick Look scrolling (`QL-P1-01`).
    TextChunkReady {
        request_id: u64,
        path: PathBuf,
        start_line: usize,
        lines: Vec<HighlightedLine>,
        has_more: bool,
        total_bytes: u64,
    },
    /// Rasterized PDF page bitmap ready for Quick Look / Inspector virtualized pager (`QL-P1-02`).
    PdfPageReady {
        request_id: u64,
        path: PathBuf,
        page: PdfPagePreview,
    },
    /// Batch of image dimensions + EXIF timestamps for the Photos Wall Masonry view (`QL-P2-02`).
    PhotoMetadataBatchReady {
        dir: PathBuf,
        items: Vec<(PathBuf, ExifPhotoMeta)>,
    },
    /// Decoded video/audio frame & playback position from the isolated media host (`QL-P2-01`).
    VideoFrameReady {
        session_id: u64,
        position_ms: u64,
        duration_ms: u64,
        playing: bool,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// Zero-disk-write preview decoded directly from an archive entry (`QL-P2-03`).
    ArchiveEntryPreviewReady {
        request_id: u64,
        uri: ArchiveUri,
        content: PreviewContent,
    },
    TransferUpdated(TransferProgress),
    /// Aggregated multi-selection properties summary ready for the Properties modal (`OP-P2-01`).
    FilePropertiesReady {
        request_id: u64,
        summary: FilePropertiesSummary,
    },
    /// Streaming cryptographic hash progress update (`OP-P2-01`).
    FileHashProgress(FileHashProgress),
    /// Completed cryptographic hash result (`OP-P2-01`).
    FileHashReady(FileHashResult),
    /// Completed dual-pane folder comparison result (`OP-P2-02`).
    FolderCompareReady {
        request_id: u64,
        result: FolderCompareResult,
    },
    /// Partial UAC elevation continuation needed for the `paths` that hit `ERROR_ACCESS_DENIED` (`OP-P1-04`).
    ElevatedOpNeeded {
        task_id: u64,
        kind: TransferKind,
        paths: Vec<PathBuf>,
        dest_dir: Option<PathBuf>,
        reason: String,
    },
    /// Result of an elevated directory ACL/ownership takeover request (`OP-P2-04`).
    AclTakeoverFinished {
        dir: PathBuf,
        succeeded: bool,
        error: Option<String>,
    },
    /// Updated custom external tool commands and pinned Shell menu config (`OP-P2-03`).
    CustomCommandsUpdated {
        commands: Vec<CustomExternalCommand>,
        pins: ContextMenuPinConfig,
    },
    UndoStackChanged {
        can_undo: bool,
        can_redo: bool,
    },
    VolumesRefreshed {
        volumes: Vec<VolumeInfo>,
        known_folders: Vec<KnownFolderInfo>,
    },
    /// Prompted when opening an encrypted archive without a cached valid password (`FS-P1-03`).
    ArchivePasswordRequired {
        generation: u64,
        uri: ArchiveUri,
        reason: String,
    },
    /// Asynchronous zero-CLI Git/SVN status map for a local directory (`FS-P2-03`).
    VcsStatusesUpdated {
        dir: PathBuf,
        statuses: HashMap<PathBuf, VcsFileStatus>,
        summary: Option<VcsRepoSummary>,
    },
    /// Emitted when tag definitions or tag assignments change (`FS-P2-04`).
    TagsUpdated {
        tags: Vec<FileTagDef>,
    },
    /// Emitted when saved remote server connections change (`FS-P2-01`).
    RemoteConnectionsUpdated(Vec<RemoteConnectionProfile>),
    /// Emitted when MTP/WPD portable devices are enumerated or refreshed (`FS-P2-02`).
    PortableDevicesUpdated(Vec<VolumeInfo>),
    ActionError {
        action: String,
        error: String,
    },
}
