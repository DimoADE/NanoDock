//! Data contracts for the File Drop Shelf & Rich Clipboard History module.

use serde::{Deserialize, Serialize};

/// Active sub-tab inside the Shelf & Clipboard page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfSubTab {
    #[default]
    Shelf,
    Clipboard,
}

/// A single file or directory staged on the NanoIsland shelf (removing never deletes source).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfFileEntry {
    pub id: String,
    pub path: String,
    pub display_name: String,
    pub extension: String,
    pub is_dir: bool,
    pub is_image: bool,
    pub size_bytes: u64,
    pub added_unix_secs: i64,
}

/// Kind of a captured clipboard history entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardKind {
    #[default]
    Text,
    ImageThumb,
}

/// A single clipboard history item (up to 30 recent items + pinned items).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardItem {
    pub id: String,
    pub kind: ClipboardKind,
    /// Truncated single/two-line preview text or image dimension caption (e.g. `1920x1080 PNG`).
    pub preview: String,
    /// Full text payload when `kind == Text`; cached PNG path when `kind == ImageThumb`.
    pub payload: String,
    pub source_app: String,
    pub pinned: bool,
    pub captured_unix_secs: i64,
}

/// Read-only UI snapshot emitted by `shell-island-shelf`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfClipSnapshot {
    pub active_tab: ShelfSubTab,
    pub files: Vec<ShelfFileEntry>,
    pub clipboard_items: Vec<ClipboardItem>,
    pub clipboard_enabled: bool,
    pub last_feedback: Option<String>,
}

/// User actions emitted by the Shelf & Clipboard UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "payload", rename_all = "snake_case")]
pub enum ShelfAction {
    SwitchTab(ShelfSubTab),
    AddFiles(Vec<String>),
    OpenFile(String),
    RevealInNanoFiles(String),
    CopyFilePath(String),
    RemoveFile(String),
    ClearFiles,
    /// Ecosystem bridge: pack staged files via `shell-archive` (NanoArchive).
    PackFilesArchive { format: String },
    /// Ecosystem bridge: push staged files into NanoFiles left Drop Shelf.
    SyncToNanoFilesShelf,
    /// Ecosystem bridge: run WinRT offline OCR (`shell-capture`) on an image file or clipboard image.
    OcrExtractText { path_or_clip_id: String },
    /// Ecosystem bridge: pin an image onto desktop via NanoShot Pin-on-Top.
    PinImageToDesktop { path_or_clip_id: String },
    CopyClipItem(String),
    TogglePinClipItem(String),
    DeleteClipItem(String),
    ClearUnpinnedClips,
}
