#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Pure-Rust asynchronous file management core engine for NanoFiles.

pub mod archive;
pub mod fs_listing;
pub mod model;
pub mod ops;
pub mod portable;
pub mod preview;
pub mod remote;
pub mod service;
pub mod shelf;
pub mod tags;
pub mod vcs;
pub mod vfs;
pub mod watcher;
pub mod win_shell;

pub use archive::{
    ArchiveListResult, ArchiveVolumeSet, add_paths_to_archive, clear_archive_index_cache,
    clear_archive_password, delete_archive_entries, detect_archive_volume_set, is_archive_writable,
    rename_archive_entry, set_archive_password,
};
pub use fs_listing::{IndexSearchProvider, list_directory_handle, list_directory_progressive};
pub use model::{
    ArchivePreviewEntry, ArchiveUri, BatchRenameItem, BatchRenameRule, BrowseLocation,
    CloudFileState, ConflictPolicy, CreatedFileIdentity, DirDeltaBatch, DirDeltaOp, DirSnapshot,
    FileEntry, FileKind, FileTagDef, FilterSpec, KnownFolderInfo, KnownFolderKind,
    NETWORK_LOCATION_URI, OpenWithApp, OverwrittenBackup, PortableUri, PreviewContent,
    RemoteConnectionProfile, RemoteProtocol, RemoteUri, ShelfItem, ShellMenuItem, SiteKind,
    SortColumn, SortOrder, SortSpec, TAG_LOCATION_PREFIX, TagColor, TerminalKind, TransferKind,
    TransferProgress, UndoRecord, VcsFileStatus, VcsKind, VcsRepoSummary, VolumeInfo, VolumeKind,
    classify_local_path_site, is_wsl_path, normalize_remote_path,
};
pub use ops::{CancelToken, UndoStack};
pub use portable::{PortableDeviceInfo, PortableHostClient, PortableHostConfig};
pub use preview::{
    ArchivePreviewMetadata, load_archive_preview_metadata, load_preview, preview_entry_bytes,
};
pub use remote::{
    CallbackCredentialStore, MemoryCredentialStore, RemoteCredentialStore, RemoteProfileStore,
    RemoteSecret,
};
pub use service::{FilesEngine, FilesEvent, FilesWakeCallback};
pub use shelf::{DropShelf, ShelfTransferPlan};
pub use tags::{TagStore, default_tag_defs};
pub use vcs::{VcsDirectoryStatus, VcsThrottle, query_directory_vcs_status};
pub use vfs::{
    VfsBackend, VfsRouteError, VfsRouteInfo, VfsRouter, ensure_os_shell_safe,
    ensure_os_shell_safe_path, inspect_route, route_location_site,
};
pub use watcher::DebouncedDirWatcher;
pub use win_shell::{
    StaShellWorker, create_symlink, invalidate_host, is_unc_server_root, parent_browse_location,
    probe_smb_host, read_reparse_target, unc_server_name,
};
