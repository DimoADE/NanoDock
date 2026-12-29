//! System volumes, known folders, Quick Look previews, terminals, and shell menus.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    ExifPhotoMeta, FileEntry, HexPreviewData, HighlightedLine, MarkdownBlock, MediaPlaybackMeta,
    OfficeDocPreview, PdfPagePreview, RemoteProtocol, SvgPreviewData,
};

/// Category of mounted storage volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VolumeKind {
    LocalFixed,
    Removable,
    Network,
    CloudDrive,
    Optical,
    WslDistro,
    PortableDevice,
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
    /// Syntax-highlighted source/text preview with line numbers & chunked pagination (`QL-P1-01`).
    HighlightedText {
        lines: Vec<HighlightedLine>,
        encoding: String,
        language_hint: String,
        total_bytes: u64,
        has_more: bool,
    },
    /// Structured Markdown document preview (`QL-P1-01`).
    Markdown {
        blocks: Vec<MarkdownBlock>,
        raw_text: String,
        truncated: bool,
    },
    /// Windows native PDF preview with rendered initial page and page count (`QL-P1-02`).
    Pdf {
        path: PathBuf,
        total_pages: u32,
        first_page: Option<PdfPagePreview>,
    },
    /// Pure-Rust Office (`.docx`/`.xlsx`/`.pptx`) document preview (`QL-P1-03`).
    Office {
        extension: String,
        doc: OfficeDocPreview,
    },
    /// Sanitized vector SVG preview (`QL-P1-04`).
    Svg(SvgPreviewData),
    /// In-memory decoded image / RAW / PSD / archive-entry preview with optional EXIF (`QL-P1-04`, `QL-P2-03`).
    EmbeddedImage {
        width: u32,
        height: u32,
        /// Straight-alpha RGBA8 pixels (`width * height * 4`), or empty when JPEG/raw bytes require host decode.
        rgba: Vec<u8>,
        /// Optional raw JPEG bytes (e.g., extracted from camera RAW / PSD or archive entry) for host WIC decode.
        encoded_bytes: Vec<u8>,
        exif: Option<ExifPhotoMeta>,
        label: String,
    },
    /// Virtualized read-only hexadecimal binary preview (`QL-P2-03`).
    Hex(HexPreviewData),
    /// Process-isolated GPU video/audio preview metadata & poster (`QL-P2-01`).
    VideoAudio(MediaPlaybackMeta),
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

/// Saved remote server connection profile (password/secret stored separately in credential vault).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteConnectionProfile {
    pub id: String,
    pub name: String,
    pub protocol: RemoteProtocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    #[serde(default = "default_remote_root")]
    pub root_path: String,
    /// Explicit user opt-in required to permit non-loopback plaintext FTP/HTTP connections.
    #[serde(default)]
    pub allow_insecure_plaintext: bool,
    /// Optional expected SSH host key fingerprint (`SHA256:...`) for SFTP verification.
    #[serde(default)]
    pub host_fingerprint: Option<String>,
}

fn default_remote_root() -> String {
    "/".to_owned()
}

/// Preset macOS Finder-aligned color palette for file tags (`FS-P2-04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

/// Definition of a user file color tag shown in the sidebar and tag picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTagDef {
    pub id: String,
    pub name: String,
    pub color: TagColor,
}

/// Version control repository kind detected purely from metadata files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VcsKind {
    Git,
    Svn,
}

/// Summary of the enclosing VCS repository for the active directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VcsRepoSummary {
    pub kind: VcsKind,
    pub root: PathBuf,
    pub branch: String,
    pub dirty_count: usize,
}

/// A single incremental directory mutation emitted by the native IOCP watcher (`FS-P1-02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirDeltaOp {
    Upsert(FileEntry),
    Remove { path: PathBuf },
    Rename { from: PathBuf, to: FileEntry },
}

/// Coalesced incremental directory update batch emitted by the IOCP watcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirDeltaBatch {
    pub dir: PathBuf,
    pub ops: Vec<DirDeltaOp>,
    pub requires_rescan: bool,
}
