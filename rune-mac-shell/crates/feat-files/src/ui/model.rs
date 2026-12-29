//! Pure UI data structures and semantic action enum for NanoFiles.
//!
//! Strictly decoupled from `shell-files` and Win32 so `shell-ui` stays `#![forbid(unsafe_code)]`
//! and headless snapshots / unit tests run anywhere.

use rune::Pixels;

/// Default initial window size in DIPs for NanoFiles.
pub const NANOFILES_DEFAULT_SIZE: (f32, f32) = (1060.0, 680.0);

/// Minimum resizable window size in DIPs for NanoFiles.
pub const NANOFILES_MIN_SIZE: (f32, f32) = (760.0, 480.0);

/// Fixed height of the top path-navigation toolbar in DIPs.
pub const NANOFILES_TOOLBAR_HEIGHT_DIP: f32 = 44.0;

/// Fixed height of the second-row action command bar in DIPs.
pub const NANOFILES_COMMAND_BAR_HEIGHT_DIP: f32 = 40.0;

/// Fixed height of the sticky list header in DIPs.
pub const NANOFILES_LIST_HEADER_HEIGHT_DIP: f32 = 28.0;

/// Legacy bottom bar height constant (bottom bar removed in favor of top path & command bars).
pub const NANOFILES_BOTTOM_BAR_HEIGHT_DIP: f32 = 0.0;

/// Fixed height of the top tab strip shown when at least two tabs are open.
pub const NANOFILES_TAB_BAR_HEIGHT_DIP: f32 = 34.0;

/// Per-depth outline indentation in DIPs for expanded directories in List view.
pub const NANOFILES_OUTLINE_INDENT_DIP: f32 = 15.0;

/// Default width in DIPs for a Miller Columns file-list column.
pub const DEFAULT_MILLER_COLUMN_W_DIP: f32 = 380.0;

/// Minimum draggable width in DIPs for a Miller Columns file-list column.
pub const MIN_MILLER_COLUMN_W_DIP: f32 = 200.0;

/// Maximum draggable width in DIPs for a Miller Columns file-list column.
pub const MAX_MILLER_COLUMN_W_DIP: f32 = 760.0;

/// Minimum width in DIPs preserved for the trailing inspector / preview column.
pub const INSPECTOR_MIN_W_DIP: f32 = 230.0;

/// Presentation mode of the file browser content area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesViewMode {
    #[default]
    List,
    Grid,
    Columns,
    Photos,
}

/// Lightweight EXIF & pixel-dimension metadata for Photos Wall Masonry rendering (`QL-P2-02`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhotoEntryMeta {
    pub width: u32,
    pub height: u32,
    pub taken_unix_secs: Option<i64>,
    pub modified_unix_secs: i64,
    pub exif_summary: Option<String>,
}

/// Primary sort key for directory listings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesSortField {
    Name,
    #[default]
    Modified,
    Size,
    Kind,
}

/// Sort ordering direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesSortDir {
    Asc,
    #[default]
    Desc,
}

impl FilesSortDir {
    /// Returns the toggled sort direction.
    #[inline]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

/// Semantic icon category for file/folder rows and grid tiles when no custom thumbnail is loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesEntryIconKind {
    Folder,
    Archive,
    DiskImage,
    Pdf,
    Word,
    Spreadsheet,
    Presentation,
    Markdown,
    Text,
    Config,
    Code,
    Web,
    Script,
    Database,
    Font,
    Vector,
    Image,
    Audio,
    Video,
    Executable,
    Installer,
    Shortcut,
    Book,
    #[default]
    Document,
}

/// Cloud file synchronization placeholder state (`FS-P0-04`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesCloudState {
    #[default]
    Local,
    OnlineOnly,
    LocallyAvailable,
    Pinned,
    Syncing,
    Error,
}

/// Version-control status badge derived from `.git` or `.svn` metadata (`FS-P2-03`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesVcsStatus {
    #[default]
    None,
    Modified,
    Added,
    Untracked,
    Deleted,
    Ignored,
    Conflict,
    Clean,
}

/// Preset macOS Finder-aligned color palette for file tags (`FS-P2-04`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilesTagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

/// User-visible color tag definition shown in the sidebar and context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesTagDef {
    pub id: String,
    pub name: String,
    pub color: FilesTagColor,
}

/// Supported remote server protocols for the Connect to Server dialog (`FS-P2-01`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesRemoteProtocol {
    #[default]
    WebDav,
    Ftp,
    Ftps,
    Sftp,
}

impl FilesRemoteProtocol {
    /// Returns the default TCP port for this protocol.
    #[inline]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::WebDav => 443,
            Self::Ftp | Self::Ftps => 21,
            Self::Sftp => 22,
        }
    }

    /// Short uppercase display label for protocol selector pills.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WebDav => "WebDAV",
            Self::Ftp => "FTP",
            Self::Ftps => "FTPS",
            Self::Sftp => "SFTP",
        }
    }
}

/// Readable directory load error / offline SMB banner payload (`FS-P0-03`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesLoadErrorBanner {
    pub location: String,
    pub host: Option<String>,
    pub message: String,
    pub is_network_offline: bool,
}

/// Single visible file or folder row/tile presented by the UI.
#[derive(Clone)]
pub struct FilesEntryItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub display_name: String,
    pub kind_label: String,
    pub size_label: String,
    pub modified_label: String,
    pub is_dir: bool,
    pub is_archive: bool,
    pub is_hidden: bool,
    pub depth: u8,
    pub expanded: bool,
    pub has_children: bool,
    pub icon_kind: FilesEntryIconKind,
    pub thumbnail: Option<Pixels>,
    pub cloud_state: FilesCloudState,
    pub link_target: Option<String>,
    pub vcs_status: FilesVcsStatus,
    pub tag_ids: Vec<String>,
    pub match_spans: Vec<(usize, usize)>,
    pub content_snippet: Option<String>,
    pub parent_location: Option<String>,
}

/// Saved dynamic Smart Folder pinned to the sidebar (`SR-P2-02`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesSmartFolderItem {
    pub id: String,
    pub name: String,
    pub query: String,
    pub root: Option<String>,
    pub scope: super::search_bar::SearchScope,
    pub category: super::search_bar::SearchCategoryFilter,
    pub use_regex: bool,
    pub match_case: bool,
}

/// Semantic sidebar icon mapping onto `macos-kit` pure vector `MacIcon` glyphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesSidebarIcon {
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    Home,
    Trash,
    Cloud,
    HardDrive,
    RemovableDrive,
    WslLinux,
    PortableDevice,
    Network,
    RemoteServer,
    #[default]
    Folder,
    Applications,
}

/// Sidebar grouping sections matching Windows + macOS Finder layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilesSidebarSectionKind {
    Bookmarks,
    Cloud,
    Locations,
    Network,
}

/// Capacity and usage proportion metadata for a storage disk in Sidebar "Locations".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesDiskUsage {
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// Formatted used/total summary (e.g. `"已用 312.5 GB / 500.0 GB"`).
    pub summary_label: String,
    /// Formatted free-space label (e.g. `"可用 187.5 GB"`).
    pub free_label: String,
}

impl FilesDiskUsage {
    /// Bytes currently occupied on this volume.
    #[inline]
    pub const fn used_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.free_bytes)
    }

    /// Fraction of disk capacity currently occupied (`0.0..=1.0`).
    #[inline]
    pub fn used_ratio(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.used_bytes() as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
    }

    /// Integer percentage (`0..=100`) of disk capacity currently occupied.
    #[inline]
    pub fn used_percent(&self) -> u8 {
        (self.used_ratio() * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

/// Single navigation destination inside the NanoFiles sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesSidebarEntry {
    pub id: String,
    pub path: String,
    pub label: String,
    pub icon: FilesSidebarIcon,
    pub section: FilesSidebarSectionKind,
    pub badge: Option<String>,
    pub disk_usage: Option<FilesDiskUsage>,
}

/// Clickable path segment inside the bottom breadcrumb bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesBreadcrumbItem {
    pub label: String,
    pub path: String,
    pub is_archive_root: bool,
}

/// File or folder staged in the sidebar Drop Shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesShelfItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub icon: FilesEntryIconKind,
}

/// User-created custom sidebar section group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesCustomSidebarGroup {
    pub id: String,
    pub title: String,
    pub paths: Vec<String>,
}

/// Transient rubber-band marquee multi-selection state in window DIP coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilesMarqueeState {
    pub pane: usize,
    pub start_x: f32,
    pub start_y: f32,
    pub curr_x: f32,
    pub curr_y: f32,
    pub active: bool,
    pub additive: bool,
}

/// Transient in-window drag state for dragging files into or out of the Drop Shelf.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilesInternalDrag {
    pub paths: Vec<String>,
    pub from_shelf: bool,
    pub is_dir: bool,
    pub pointer_x: f32,
    pub pointer_y: f32,
}

/// Individual failed file inside a batch transfer (`OP-P0-02`, `OP-P1-04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesTransferFailureItem {
    pub path: String,
    pub name: String,
    pub reason: String,
    pub locking_processes: Vec<super::op_toasts::LockingProcessInfo>,
    pub needs_elevation: bool,
}

/// Progress snapshot for an active or recently finished file transfer task.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilesTransferStatus {
    pub task_id: u64,
    pub label: String,
    pub current_item: String,
    pub items_done: usize,
    pub items_total: usize,
    pub progress: f32,
    pub finished: bool,
    pub error: Option<String>,
    pub bytes_per_sec: u64,
    pub eta_secs: Option<u64>,
    pub paused: bool,
    pub verify_after_copy: bool,
    pub failed_items: Vec<FilesTransferFailureItem>,
}

/// Live before/after preview row rendered inside the Batch Rename dialog (`OP-P0-04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchRenamePreviewRow {
    pub original: String,
    pub target: String,
    pub changed: bool,
    pub collision: bool,
}

/// One cascading column level in macOS Miller Columns view.
#[derive(Clone, Default)]
pub struct FilesColumnLevel {
    pub title: String,
    pub path: String,
    pub entries: Vec<FilesEntryItem>,
    pub selected_path: Option<String>,
}

/// Trailing metadata preview card for Columns view and right inspector sidebar.
#[derive(Clone, Default)]
pub struct FilesColumnPreview {
    pub title: String,
    pub path: String,
    pub kind_label: String,
    pub size_label: String,
    pub modified_label: String,
    pub icon_kind: FilesEntryIconKind,
    pub thumbnail: Option<Pixels>,
    pub detail_note: Option<String>,
    pub link_target: Option<String>,
    pub preview_kind: Option<QuickLookPreviewKind>,
    pub exif: Option<super::quick_look_rich::QlExifStrip>,
    pub loading: bool,
}

/// Content variant displayed inside the Quick Look floating glass panel.
#[derive(Clone)]
pub enum QuickLookPreviewKind {
    Image(Option<Pixels>, u32, u32),
    Text {
        content: String,
        language: String,
        truncated: bool,
    },
    HighlightedCode {
        lines: Vec<super::quick_look_rich::QlHighlightedLine>,
        language: String,
        encoding: String,
        has_more: bool,
        total_bytes: u64,
    },
    Markdown {
        blocks: Vec<super::quick_look_rich::QlMarkdownBlock>,
        raw_text: String,
        truncated: bool,
    },
    Pdf(super::quick_look_rich::QlPdfState),
    Office(super::quick_look_rich::QlOfficeDoc),
    Svg {
        svg_markup: String,
        width: u32,
        height: u32,
    },
    Hex(super::quick_look_rich::QlHexView),
    VideoAudio(super::quick_look_rich::QlVideoPlayerState),
    Archive {
        items: Vec<(String, String)>,
        total: usize,
    },
    Directory {
        item_count: usize,
        total_size: String,
    },
    Meta {
        detail: String,
    },
}

impl Default for QuickLookPreviewKind {
    fn default() -> Self {
        Self::Meta {
            detail: String::new(),
        }
    }
}

/// State of the Space-key Quick Look floating preview overlay.
#[derive(Clone, Default)]
pub struct FilesQuickLookState {
    pub visible: bool,
    pub title: String,
    pub path: String,
    pub kind_label: String,
    pub size_label: String,
    pub modified_label: String,
    pub preview_kind: QuickLookPreviewKind,
    pub transform: super::quick_look_rich::QlImageTransform,
    pub exif: Option<super::quick_look_rich::QlExifStrip>,
    pub hex_mode: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub archive_uri: Option<shell_files::ArchiveUri>,
}

/// Associated application shown inside the "Open With" context submenu.
#[derive(Clone)]
pub struct FilesOpenWithApp {
    pub id: String,
    pub name: String,
    pub icon: Option<Pixels>,
}

impl std::fmt::Debug for FilesOpenWithApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FilesOpenWithApp")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("has_icon", &self.icon.is_some())
            .finish()
    }
}

impl PartialEq for FilesOpenWithApp {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.name == other.name && self.icon.is_some() == other.icon.is_some()
    }
}

/// Single Windows Shell extension command, separator, or cascading submenu in NanoFiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesShellMenuEntry {
    pub label: String,
    pub command_id: Option<u32>,
    pub enabled: bool,
    pub is_separator: bool,
    pub children: Vec<FilesShellMenuEntry>,
}

/// State of the right-click context menu anchored in window DIP coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilesContextMenuState {
    pub open: bool,
    pub x_dip: f32,
    pub y_dip: f32,
    pub target_paths: Vec<String>,
    pub is_background: bool,
    pub is_shelf_background: bool,
    pub from_shelf: bool,
    pub extra_shell_items: Vec<(u32, String)>,
    /// Third-party Shell verbs pinned to top-level of the NanoFiles context menu (`OP-P2-03`).
    pub pinned_shell_extensions: Vec<FilesShellMenuEntry>,
    /// Hierarchical Windows Shell context menu entries (including cascading submenus).
    pub shell_extensions: Vec<FilesShellMenuEntry>,
    /// Associated applications queried asynchronously for "Open With" (with extracted app icons).
    pub open_with_apps: Vec<FilesOpenWithApp>,
}

/// Active modal dialog or sheet hosted in `DualPlaneOverlayHost`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FilesDialogState {
    #[default]
    None,
    ConfirmEject(String),
    EjectFailed(String),
    Rename { pane: usize, path: String },
    ConfirmDelete {
        paths: Vec<String>,
        permanent: bool,
        dont_ask_again: bool,
    },
    BatchRename {
        paths: Vec<String>,
        prefix: String,
        suffix: String,
        find: String,
        replace: String,
        sequence_template: String,
        start_index: u32,
        zero_pad_width: u8,
        case_sensitive: bool,
        use_regex: bool,
        preserve_extension: bool,
        regex_error: Option<String>,
        preview_rows: Vec<BatchRenamePreviewRow>,
    },
    Conflict {
        source_name: String,
        dest_path: String,
        source_size: String,
        source_modified: String,
        dest_size: String,
        dest_modified: String,
        remaining_conflicts: usize,
        apply_to_all: bool,
    },
    NewFolder {
        name: String,
    },
    AddSidebarGroup {
        name: String,
        paths: Vec<String>,
    },
    ArchivePassword {
        archive_path: String,
        inner_path: String,
        reason: String,
    },
    AddRemoteConnection {
        protocol: FilesRemoteProtocol,
        allow_insecure_plaintext: bool,
    },
    CreateSymlink {
        parent_dir: String,
        is_dir: bool,
    },
    SaveSmartFolder {
        name: String,
        query: String,
    },
}

/// Pure-UI mirror of a customizable "New" file template item (zero Win32 dependencies).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesNewTemplateItem {
    pub label: String,
    pub extension: String,
}

/// Which toolbar or sidebar dropdown menu is currently open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilesToolbarMenu {
    NewItem,
    Sort,
    Actions,
    ViewMore,
    SidebarMore,
    PathLevels,
    Filter,
    BottomMore,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HomeSection {
    #[default]
    Recent,
    Favorites,
    Shared,
}

#[derive(Clone)]
pub struct HomeItem {
    pub name: String,
    pub path: String,
    pub accessed: String,
    pub icon: FilesEntryIconKind,
}

/// State of a single directory browsing tab inside a pane.
#[derive(Clone, Default)]
pub struct FilesTabState {
    pub id: u64,
    pub title: String,
    pub path: String,
    pub breadcrumbs: Vec<FilesBreadcrumbItem>,
    pub entries: Vec<FilesEntryItem>,
    pub selected_ids: Vec<String>,
    pub filter: FilesFilter,
    pub focused_index: Option<usize>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub can_go_up: bool,
    pub scroll_offset: f32,
    /// One-shot acknowledgement for an external folder request, keyed by navigation.
    pub pending_reveal: Option<(u64, std::sync::mpsc::SyncSender<bool>)>,
    /// One-shot scroll-into-view request `(nonce, entry_index)` after moving/pasting/creating items.
    pub pending_scroll_to: Option<(u64, usize)>,
    pub loading: bool,
    pub status_text: String,
    pub is_home: bool,
    pub is_archive_view: bool,
    pub is_archive_writable: bool,
    pub is_streaming_partial: bool,
    pub load_error: Option<FilesLoadErrorBanner>,
    pub vcs_branch: Option<String>,
    pub search_active: bool,
    pub search_query: String,
    pub search_scope: super::search_bar::SearchScope,
    pub search_category: super::search_bar::SearchCategoryFilter,
    pub search_use_regex: bool,
    pub search_match_case: bool,
    pub search_tokens: Vec<super::search_bar::SearchFilterToken>,
    pub search_is_similar: bool,
    pub search_streaming: bool,
    pub search_filter_menu_open: bool,
    pub search_needs_rerun: bool,
    pub column_levels: Vec<FilesColumnLevel>,
    pub column_preview: Option<FilesColumnPreview>,
}

/// State of a single workspace pane (containing 1+ tabs).
#[derive(Clone, Default)]
pub struct FilesPaneState {
    pub tabs: Vec<FilesTabState>,
    pub active_tab: usize,
}

impl FilesPaneState {
    /// Returns the currently active tab in this pane, clamped to valid bounds.
    pub fn current_tab(&self) -> Option<&FilesTabState> {
        if self.tabs.is_empty() {
            None
        } else {
            self.tabs.get(self.active_tab.min(self.tabs.len() - 1))
        }
    }

    /// Returns a mutable reference to the currently active tab in this pane.
    pub fn current_tab_mut(&mut self) -> Option<&mut FilesTabState> {
        if self.tabs.is_empty() {
            None
        } else {
            let idx = self.active_tab.min(self.tabs.len() - 1);
            self.tabs.get_mut(idx)
        }
    }
}

/// A menu command applies to the paths captured when the user opened the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesContextCommand {
    QuickLook,
    Copy,
    CopyPath,
    Cut,
    Paste,
    BatchRename,
    Compress,
    Compress7z,
    CompressWizard,
    ExtractSmart,
    ExtractQuick,
    OpenInNanoArchive,
    TestArchive,
    Delete { permanent: bool },
    Rename,
    Terminal,
    OpenLinkTarget,
    RevealInFolder,
}

/// Restrict the active directory listing without changing its sort order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilesFilter {
    #[default]
    All,
    Files,
    Folders,
}

pub use super::action::{
    FilesAction, FilesDialogAction, FilesFileOpAction, FilesNavAction, FilesSelectionAction,
    FilesShelfAction, FilesTabAction, FilesViewAction, FilesWindowAction,
};
