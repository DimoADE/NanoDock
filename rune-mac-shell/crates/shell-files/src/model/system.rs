//! System volumes, known folders, Quick Look previews, terminals, and shell menus.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Category of mounted storage volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VolumeKind {
    LocalFixed,
    Removable,
    Network,
    CloudDrive,
    Optical,
}

/// Metadata for a mounted disk volume, removable drive, network share, or cloud drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeInfo {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    pub kind: VolumeKind,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

/// Standard user sidebar bookmark folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KnownFolderKind {
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    Home,
    RecycleBin,
}

/// Resolved known folder entry for the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownFolderInfo {
    pub id: String,
    pub kind: KnownFolderKind,
    pub path: PathBuf,
}

/// Entry summary displayed inside a Quick Look archive preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivePreviewEntry {
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub compressed_bytes: Option<u64>,
}

/// Decoded lightweight Quick Look preview payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreviewContent {
    Image {
        path: PathBuf,
        width: u32,
        height: u32,
    },
    Text {
        text: String,
        truncated: bool,
        line_count: usize,
        language_hint: String,
    },
    Archive {
        entries: Vec<ArchivePreviewEntry>,
        total_entries: usize,
    },
    Directory {
        item_count: usize,
        total_bytes: u64,
    },
    MediaMeta {
        path: PathBuf,
        extension: String,
        size_bytes: u64,
    },
    Unsupported {
        extension: String,
        size_bytes: u64,
    },
}

/// Supported terminal applications for "Open in Terminal".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TerminalKind {
    #[default]
    WindowsTerminal,
    PowerShell,
    Cmd,
}

/// Associated application discovered via Windows Shell `SHAssocEnumHandlers` for "Open With".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenWithApp {
    /// Stable handler identifier returned by `IAssocHandler::GetName` (executable path or AUMID).
    pub id: String,
    /// User-friendly localized display name returned by `IAssocHandler::GetUIName`.
    pub name: String,
    /// Whether Windows marks this handler as recommended for the file extension.
    pub recommended: bool,
    /// Optional icon resource path or indirect resource string from `IAssocHandler::GetIconLocation`.
    #[serde(default)]
    pub icon_path: Option<String>,
    /// Resource index paired with [`Self::icon_path`].
    #[serde(default)]
    pub icon_index: i32,
}

/// Context menu action item returned by NanoFiles default actions or Windows Shell query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellMenuItem {
    pub id: String,
    pub label: String,
    pub command_id: Option<u32>,
    pub is_separator: bool,
    pub enabled: bool,
    pub is_system_extension: bool,
    /// Ancestor submenu labels from outermost to immediate parent (empty for top-level items).
    #[serde(default)]
    pub submenu_path: Vec<String>,
    /// Nested child items when this entry represents a cascading submenu (e.g. WinRAR, TortoiseSVN).
    #[serde(default)]
    pub children: Vec<ShellMenuItem>,
}
