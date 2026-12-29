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
    clear_archive_password, create_zip_from_paths_with_pause, delete_archive_entries,
    detect_archive_volume_set, extract_archive_with_pause, is_archive_writable,
    rename_archive_entry, set_archive_password,
};
pub use fs_listing::content_search::{ContentSearchMatch, search_file_content};
pub use fs_listing::dir_size_cache::{
    DirSizeCache, MAX_DIR_SIZE_CACHE_ENTRIES, shared_dir_size_cache, volume_has_seek_penalty,
};
pub use fs_listing::query_dsl::{
    CompiledQuery, QueryCompileOptions, append_search_token, extract_pinyin_initials,
    fuzzy_score_and_spans, parse_search_tokens, remove_search_token,
};
pub use fs_listing::smart_folders::SmartFolderStore;
pub use fs_listing::{
    FolderSizeResult, IndexSearchProvider, SearchOptions, list_directory_handle,
    list_directory_progressive, search_archive_entries, search_directory_streaming,
    search_entries_in_memory, search_global_with_provider,
};
pub use model::{
    ArchivePreviewEntry, ArchiveUri, BatchRenameItem, BatchRenameRule, BrowseLocation,
    CloudFileState, CodeTokenKind, ConflictPolicy, ContextMenuPinConfig, CreatedFileIdentity,
    CustomExternalCommand, DirDeltaBatch, DirDeltaOp, DirSnapshot, ExifPhotoMeta, FileEntry,
    FileHashAlgorithm, FileHashProgress, FileHashResult, FileKind, FilePropertiesSummary,
    FileTagDef, FilterSpec, FolderCompareDiffKind, FolderCompareItem, FolderCompareResult,
    GLOBAL_SEARCH_PREFIX, HexLine, HexPreviewData, HighlightedLine, HighlightedSpan,
    KnownFolderInfo, KnownFolderKind, LockingProcessInfo, MarkdownBlock, MediaPlaybackMeta,
    NETWORK_LOCATION_URI, OfficeDocPreview, OfficeSheetPreview, OfficeSlidePreview, OpenWithApp,
    OverwrittenBackup, PdfPagePreview, PortableUri, PreviewContent, RecycledItemRecord,
    RemoteConnectionProfile, RemoteProtocol, RemoteUri, SMART_FOLDER_PREFIX, SearchCategoryFilter,
    SearchFilterToken, SearchMatchSpan, SearchScope, SearchTokenKind, ShelfItem, ShellMenuItem,
    SiteKind, SmartFolderDef, SortColumn, SortOrder, SortSpec, SvgPreviewData, TAG_LOCATION_PREFIX,
    TagColor, TerminalKind, TransferItemFailure, TransferKind, TransferProgress, UndoRecord,
    VcsFileStatus, VcsKind, VcsRepoSummary, VolumeInfo, VolumeKind, classify_local_path_site,
    is_wsl_path, normalize_remote_path,
};
pub use ops::{
    CancelToken, DiskConcurrencyPlan, PauseFlag, SpeedMeter, TransferMediaKind,
    TransferRunOptions, UndoStack, apply_batch_rename, can_use_fast_recycle,
    collect_properties_summary, compare_folders, compute_file_hash, decode_recycle_info_v2,
    encode_recycle_info_v2, fast_copy_items, fast_permanent_delete, fast_recycle_items,
    preview_batch_rename, probe_transfer_concurrency, restore_recycled_item,
    validate_batch_rename_regex, verify_copied_file_bytes,
};
pub use portable::{
    FILES_PORTABLE_HOST_FLAG, PortableDeviceInfo, PortableHostClient, PortableHostConfig,
    dispatch_files_portable_host_cli,
};
pub use preview::{
    ArchivePreviewMetadata, extract_raw_or_design_preview_bytes, format_hex_bytes,
    highlight_code_lines, is_raw_or_design_ext, load_and_sanitize_svg, load_and_sanitize_svg_bytes,
    load_archive_preview_metadata, load_hex_preview, load_office_preview, load_preview,
    load_preview_with_options, load_raw_or_design_preview, load_text_chunk,
    parse_exif_meta_from_bytes, parse_exif_meta_from_path, parse_markdown_blocks,
    parse_office_preview_from_bytes, preview_entry_bytes, preview_entry_bytes_with_options,
    render_pdf_first_page_from_bytes, render_pdf_page_cached, shared_pdf_page_cache,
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
    CustomCommandsStore, DecodedVideoFrame, ElevatedOpRequest, ElevatedOpResponse,
    ExtractedShellThumbnail, FILES_ELEVATED_FLAG, FILES_SHELL_HOST_FLAG, FILES_THUMB_HOST_FLAG,
    FILES_VIDEO_HOST_FLAG, IsolatedShellHostClient, IsolatedThumbHostClient,
    IsolatedVideoHostClient, ShellHostConfig, StaShellWorker, StaWorkerStats, TaskbarProgressState,
    ThumbHostConfig, VideoHostConfig, apply_shell_menu_pins_and_order, apply_taskbar_progress,
    create_symlink, dispatch_files_elevated_cli, dispatch_files_shell_host_cli,
    dispatch_files_thumb_host_cli, dispatch_files_video_host_cli, expand_command_args,
    invalidate_host, is_access_denied, is_sharing_or_lock_violation,
    is_shell_thumbnail_fallback_extension, is_unc_server_root, matching_commands_for_entry,
    parent_browse_location, probe_smb_host, query_locking_processes, read_reparse_target,
    unc_server_name, validate_acl_takeover_target,
};
