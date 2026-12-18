//! Event types and UI wakeup callback emitted by `FilesEngine`.

use std::path::PathBuf;
use std::sync::Arc;

use crate::fs_listing::FolderSizeResult;
use crate::model::{
    BrowseLocation, DirSnapshot, KnownFolderInfo, PreviewContent, TransferProgress, VolumeInfo,
};

/// Optional UI wakeup hook invoked whenever `FilesEngine` enqueues a new `FilesEvent`.
pub type FilesWakeCallback = Arc<dyn Fn() + Send + Sync + 'static>;

/// Asynchronous events pushed by `FilesEngine` for `shell-app` / `shell-ui` consumption.
#[derive(Debug, Clone)]
pub enum FilesEvent {
    DirLoaded(DirSnapshot),
    DirLoadError {
        generation: u64,
        location: BrowseLocation,
        error: String,
    },
    DirectoryChanged(PathBuf),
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
    ActionError {
        action: String,
        error: String,
    },
}
