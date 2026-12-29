//! Hierarchical semantic UI action enums emitted by NanoFiles views.
//!
//! Splits the legacy 96-variant flat `FilesAction` enum into 8 cohesive domain sub-enums
//! so action routing, pattern matching, and unit testing stay structured and maintainable.

use super::compare_view::FolderCompareEvent;
use super::model::{
    FilesContextCommand, FilesContextMenuState, FilesFilter, FilesRemoteProtocol, FilesSortDir,
    FilesSortField, FilesViewMode,
};
use super::op_toasts::{AclTakeoverEvent, OpToastEvent, UacContinuationEvent};
use super::palette::FilesPaletteMode;
use super::properties_window::PropertiesModalEvent;
use super::quick_look_rich::QlRichAction;
use super::search_bar::{SearchCategoryFilter, SearchScope};

/// Top-level semantic UI action emitted by NanoFiles views for host controller consumption.
///
/// Strictly bounded to 8 domain variants (`Nav`, `Selection`, `FileOp`, `Shelf`, `View`, `Tab`,
/// `Dialog`, `Window`).
#[derive(Clone, Debug, PartialEq)]
pub enum FilesAction {
    /// Directory navigation, tree expansion, search/filter, archive browsing, and sidebar locations.
    Nav(FilesNavAction),
    /// Entry selection, marquee selection, and inline filename editing.
    Selection(FilesSelectionAction),
    /// Filesystem mutations, clipboard/drag-drop transfers, context menus, and shell commands.
    FileOp(FilesFileOpAction),
    /// Sidebar Drop Shelf staging and batch operations.
    Shelf(FilesShelfAction),
    /// Presentation modes, sort order, visibility toggles, Quick Look, menus, and viewport state.
    View(FilesViewAction),
    /// Multi-tab creation, switching, closing, and drag reordering.
    Tab(FilesTabAction),
    /// Modal dialog confirmation, cancellation, and file conflict resolution.
    Dialog(FilesDialogAction),
    /// Window lifecycle, spawning, caption controls, and Settings deep-link.
    Window(FilesWindowAction),
}

/// Navigation, search, filter, archive-view, and sidebar destination/group actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesNavAction {
    Navigate(usize, String),
    GoBack(usize),
    GoForward(usize),
    GoUp(usize),
    Refresh(usize),
    OpenEntry(usize, String),
    ToggleExpand(usize, String),
    TriggerSearch(String),
    ClearSearch,
    SetSearchScope(SearchScope),
    SetSearchCategory(SearchCategoryFilter),
    ToggleSearchRegex,
    ToggleSearchMatchCase,
    InsertQuickFilter(String),
    RemoveSearchToken(String),
    SaveSmartFolder { name: String },
    ActivateSmartFolder(String),
    RemoveSmartFolder(String),
    RevealInFolder(String),
    RunPaletteCommand(String),
    SetFilter(FilesFilter),
    ArchiveOpenCurrent(usize),
    ArchiveExtractCurrent(usize),
    AddSidebarGroup(String),
    CreatePinnedGroup { name: String, paths: Vec<String> },
    AddCurrentFolderToGroup(String),
    RemoveSidebarGroup(String),
    RemoveGroupPath { group: String, path: String },
    PinFolders { group: String, paths: Vec<String> },
    EjectDisk(String),
    RetryOfflineHost {
        pane: usize,
        host: Option<String>,
    },
    UnlockArchive {
        pane: usize,
        archive_path: String,
        inner_path: String,
        password: String,
    },
    SaveRemoteConnection {
        name: String,
        protocol: FilesRemoteProtocol,
        host: String,
        port: u16,
        username: String,
        password: String,
        root_path: String,
        allow_insecure_plaintext: bool,
    },
    RemoveRemoteConnection(String),
}

/// Selection and inline-rename actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesSelectionAction {
    SelectEntry {
        pane: usize,
        index: usize,
        ctrl: bool,
        shift: bool,
    },
    SetSelectionPaths {
        pane: usize,
        paths: Vec<String>,
    },
    SelectAll(usize),
    InvertSelection(usize),
    StartInlineRename(usize, String),
    CommitInlineRename(usize, String, String),
    CancelInlineRename,
}

/// File CRUD, clipboard, transfer, drag-and-drop, and shell context menu actions.
#[derive(Clone, Debug, PartialEq)]
pub enum FilesFileOpAction {
    CopySelected(usize),
    CutSelected(usize),
    ClearCut,
    Paste(usize),
    DeleteSelected {
        pane: usize,
        permanent: bool,
    },
    Undo,
    Redo,
    OpenBatchRename(usize),
    SubmitBatchRename {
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
    },
    OpenNewFolder(usize),
    SubmitNewFolder(usize, String),
    CreateNewFile {
        pane: usize,
        label: String,
        extension: String,
    },
    MoveSelectedToDir(usize),
    OpenTerminal(usize),
    ContextCommand {
        pane: usize,
        paths: Vec<String>,
        command: FilesContextCommand,
    },
    OpenContextMenu(FilesContextMenuState),
    CloseContextMenu,
    InvokeContextAction(String),
    InvokeShellMenuCmd(u32),
    ShowNativeContextMenu {
        path: String,
        x_dip: f32,
        y_dip: f32,
    },
    ShowProperties(Vec<String>),
    OpenWith(String),
    OpenWithApp {
        path: String,
        app_id: String,
    },
    CancelTransfer(u64),
    DismissTransfer(u64),
    TogglePauseTransfer(u64),
    ToggleVerifyAfterCopy,
    RetryTransferItem {
        task_id: u64,
        path: String,
    },
    SkipTransferItem {
        task_id: u64,
        path: String,
    },
    PropertiesEvent(PropertiesModalEvent),
    FolderCompareEvent(FolderCompareEvent),
    StartFolderCompare {
        left_dir: String,
        right_dir: String,
    },
    OpToastEvent(OpToastEvent),
    UacContinuationEvent(UacContinuationEvent),
    AclTakeoverEvent(AclTakeoverEvent),
    InvokeCustomCommand {
        command_id: String,
        target_path: String,
    },
    TogglePinShellMenuItem(String),
    SyncShelfToIsland(Vec<String>),
    DropFilesIntoPath {
        target_path: String,
        paths: Vec<String>,
        is_move: bool,
    },
    OutboundDragEnded {
        paths: Vec<String>,
        from_shelf: bool,
        moved: bool,
    },
    ToggleFileTag {
        paths: Vec<String>,
        tag_id: String,
    },
    OpenCreateSymlink {
        parent_dir: String,
        target_hint: Option<String>,
    },
    SubmitCreateSymlink {
        pane: usize,
        parent_dir: String,
        link_name: String,
        target_path: String,
        is_dir: bool,
    },
}

/// Sidebar Drop Shelf staging and batch execution actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesShelfAction {
    AddSelected(usize),
    DropPaths(Vec<String>),
    ReadClipboard,
    Remove(String),
    Clear,
    CopyToActive,
    MoveToActive,
    ZipToActive,
}

/// View mode, sorting, Quick Look, UI toggles, toolbar menus, and viewport geometry actions.
#[derive(Clone, Debug, PartialEq)]
pub enum FilesViewAction {
    SetViewMode(FilesViewMode),
    SetSort(FilesSortField, FilesSortDir),
    ToggleFoldersFirst,
    ToggleQuickLook(usize),
    QuickLookPath(usize, String),
    QuickLookAction(QlRichAction),
    CloseQuickLook,
    SetGridZoom(f32),
    StepPhotosZoom(f32),
    UpdateColumnScrollOffset(String, f32),
    ToggleShowDropShelf,
    ToggleShowBookmarks,
    ToggleQuickAccess,
    ToggleCloud,
    ToggleHiddenFiles,
    ToggleExtensions,
    ToggleCheckboxes,
    ToggleCompactRows,
    ToggleShowLocations,
    ToggleConfirmEjectDisk,
    SetSidebarOnRight(bool),
    ToggleSidebarCollapsed,
    ToggleSidebarMoreMenu,
    ToggleToolbarMoreMenu,
    ToggleSortMenu,
    ToggleInspectorPreview,
    ToggleSearchFilterMenu,
    OpenPalette(FilesPaletteMode),
    ClosePalette,
    UpdateScrollOffset(usize, f32),
    UpdateViewportHeight(f32),
}

/// Multi-tab bar actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesTabAction {
    New(usize),
    Close(usize, usize),
    Switch(usize, usize),
    Reorder { id: u64, target: u64 },
}

/// Modal dialog confirmation, cancellation, and conflict-resolution actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesDialogAction {
    Confirm,
    ConfirmDelete { dont_ask_again: bool },
    Cancel,
    ResolveConflict {
        choice: u32,
        apply_to_all: bool,
    },
}

/// Window lifecycle, caption control, and Settings navigation actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesWindowAction {
    NewWindow,
    OpenSettings,
    Close,
    Minimize,
    Zoom,
}

impl From<FilesNavAction> for FilesAction {
    #[inline]
    fn from(action: FilesNavAction) -> Self {
        Self::Nav(action)
    }
}

impl From<FilesSelectionAction> for FilesAction {
    #[inline]
    fn from(action: FilesSelectionAction) -> Self {
        Self::Selection(action)
    }
}

impl From<FilesFileOpAction> for FilesAction {
    #[inline]
    fn from(action: FilesFileOpAction) -> Self {
        Self::FileOp(action)
    }
}

impl From<FilesShelfAction> for FilesAction {
    #[inline]
    fn from(action: FilesShelfAction) -> Self {
        Self::Shelf(action)
    }
}

impl From<FilesViewAction> for FilesAction {
    #[inline]
    fn from(action: FilesViewAction) -> Self {
        Self::View(action)
    }
}

impl From<FilesTabAction> for FilesAction {
    #[inline]
    fn from(action: FilesTabAction) -> Self {
        Self::Tab(action)
    }
}

impl From<FilesDialogAction> for FilesAction {
    #[inline]
    fn from(action: FilesDialogAction) -> Self {
        Self::Dialog(action)
    }
}

impl From<FilesWindowAction> for FilesAction {
    #[inline]
    fn from(action: FilesWindowAction) -> Self {
        Self::Window(action)
    }
}
