//! Event types and UI wakeup callback emitted by `FilesEngine`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::fs_listing::FolderSizeResult;
use crate::model::{
    ArchiveUri, BrowseLocation, DirDeltaBatch, DirSnapshot, FileTagDef, KnownFolderInfo,
    PreviewContent, RemoteConnectionProfile, TransferProgress, VcsFileStatus, VcsRepoSummary,
    VolumeInfo,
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
    SearchCompleted(DirSnapshot),
    SearchError {
        generation: u64,
        error: String,
    },
    FolderSizeComputed(FolderSizeResult),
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
    TransferUpdated(TransferProgress),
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
