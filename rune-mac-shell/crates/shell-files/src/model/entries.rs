//! Core file entry, sorting, filtering, and directory snapshot models.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::BrowseLocation;

/// Semantic category for a filesystem or archive entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FileKind {
    Directory,
    Regular,
    Archive,
    Symlink,
    Image,
    Audio,
    Video,
    Document,
    Code,
    Application,
    Other,
}

impl FileKind {
    /// Stable sort rank for `SortColumn::Kind`.
    #[must_use]
    pub const fn sort_rank(self) -> u8 {
        match self {
            Self::Directory => 0,
            Self::Application => 1,
            Self::Archive => 2,
            Self::Document => 3,
            Self::Code => 4,
            Self::Image => 5,
            Self::Audio => 6,
            Self::Video => 7,
            Self::Symlink => 8,
            Self::Regular => 9,
            Self::Other => 10,
        }
    }
}

/// Synchronization state of a cloud-backed file (OneDrive, iCloud, Dropbox, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CloudFileState {
    #[default]
    Local,
    /// Online-only placeholder; opening file bytes would trigger unexpected hydration download.
    OnlineOnly,
    /// Placeholder whose content is currently cached locally.
    LocallyAvailable,
    /// Always kept on this device (pinned offline).
    Pinned,
    /// Currently uploading or downloading.
    Syncing,
    /// Sync conflict or error reported by the cloud provider.
    Error,
}

impl CloudFileState {
    /// Returns `true` when reading file content bytes could trigger a network hydration download.
    #[inline]
    #[must_use]
    pub const fn is_online_only(self) -> bool {
        matches!(self, Self::OnlineOnly)
    }
}

/// Version control status badge derived from `.git` or `.svn` metadata without spawning external CLI tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum VcsFileStatus {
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

/// UTF-8 byte offset span highlighting a matched substring inside a filename (`SR-P0-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SearchMatchSpan {
    pub start: usize,
    pub end: usize,
}

/// Scope for an in-window NanoFiles search (`SR-P0-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SearchScope {
    #[default]
    CurrentFolder,
    CurrentLevelOnly,
    Global,
}

/// Top-level file category filter chip synchronized with DSL `type:` macros (`SR-P0-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SearchCategoryFilter {
    #[default]
    All,
    Folder,
    Document,
    Picture,
    Video,
    Audio,
    Archive,
    Application,
}

/// Visual search filter token kind extracted from the search input (`SR-P1-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchTokenKind {
    Ext,
    Size,
    DateModified,
    Category,
    Content,
    Tag,
    Exclude,
    Regex,
}

/// A parsed filter chip displayed inside or beneath the search bar (`SR-P1-02`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SearchFilterToken {
    pub kind: SearchTokenKind,
    pub raw_fragment: String,
    pub display_label: String,
}

/// Saved dynamic search pinned to the sidebar as a Smart Folder (`SR-P2-02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartFolderDef {
    pub id: String,
    pub name: String,
    pub query: String,
    #[serde(default)]
    pub root: Option<PathBuf>,
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(default)]
    pub category: SearchCategoryFilter,
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default)]
    pub match_case: bool,
}

/// A single entry displayed in a directory listing, search result, or virtual archive view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub extension: String,
    pub kind: FileKind,
    pub size_bytes: Option<u64>,
    pub modified_unix_secs: i64,
    pub created_unix_secs: i64,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub is_system: bool,
    pub is_readonly: bool,
    pub is_archive: bool,
    pub depth: u8,
    pub expanded: bool,
    pub has_children: bool,
    pub child_count: Option<usize>,
    #[serde(default)]
    pub cloud_state: CloudFileState,
    #[serde(default)]
    pub link_target: Option<String>,
    #[serde(default)]
    pub vcs_status: VcsFileStatus,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub match_spans: Vec<SearchMatchSpan>,
    #[serde(default)]
    pub content_snippet: Option<String>,
}

impl FileEntry {
    /// Builds a normalized `FileEntry` from basic metadata.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        path: PathBuf,
        name: String,
        is_dir: bool,
        is_symlink: bool,
        size_bytes: Option<u64>,
        modified_unix_secs: i64,
        created_unix_secs: i64,
        is_hidden: bool,
        is_system: bool,
        is_readonly: bool,
    ) -> Self {
        let id = path.to_string_lossy().into_owned();
        let extension = if is_dir {
            String::new()
        } else {
            extract_lowercase_ext(&name)
        };
        let is_archive = !is_dir && is_archive_extension(&extension);
        let kind = if is_symlink {
            FileKind::Symlink
        } else if is_dir {
            FileKind::Directory
        } else {
            classify_extension(&extension)
        };
        Self {
            id,
            path,
            name,
            extension,
            kind,
            size_bytes: if is_dir { None } else { size_bytes },
            modified_unix_secs,
            created_unix_secs,
            is_dir,
            is_hidden,
            is_system,
            is_readonly,
            is_archive,
            depth: 0,
            expanded: false,
            has_children: is_dir,
            child_count: None,
            cloud_state: CloudFileState::Local,
            link_target: None,
            vcs_status: VcsFileStatus::None,
            tags: Vec::new(),
            match_spans: Vec::new(),
            content_snippet: None,
        }
    }
}

/// Column used to sort entries in a directory view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SortColumn {
    #[default]
    Name,
    Modified,
    Size,
    Kind,
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SortOrder {
    #[default]
    Asc,
    Desc,
}

/// Directory sorting specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SortSpec {
    pub column: SortColumn,
    pub order: SortOrder,
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            column: SortColumn::Name,
            order: SortOrder::Asc,
            folders_first: true,
        }
    }
}

/// In-view or search filtering criteria.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FilterSpec {
    pub query: String,
    pub show_hidden: bool,
    pub extension: Option<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
}

impl FilterSpec {
    /// Returns `true` when no query, extension, or size bounds are active (only `show_hidden` applies).
    #[must_use]
    pub fn is_unfiltered_query(&self) -> bool {
        self.query.trim().is_empty()
            && self.extension.as_deref().is_none_or(|e| e.trim().is_empty())
            && self.min_size.is_none()
            && self.max_size.is_none()
    }
}

/// Immutable snapshot of a directory, archive folder, or search result set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirSnapshot {
    pub generation: u64,
    pub location: BrowseLocation,
    pub entries: Vec<FileEntry>,
    pub total_count: usize,
    pub total_size_bytes: u64,
    pub is_network_path: bool,
    pub truncated: bool,
    /// `true` when emitted mid-enumeration by progressive streaming (`FS-P0-01`).
    #[serde(default)]
    pub is_partial: bool,
    /// `true` when results came from fuzzy/similar fallback after zero exact hits (`SR-P1-03`).
    #[serde(default)]
    pub is_similar_fallback: bool,
}

impl DirSnapshot {
    /// Creates an empty snapshot for a location and generation.
    #[must_use]
    pub fn empty(generation: u64, location: BrowseLocation) -> Self {
        Self {
            generation,
            location,
            entries: Vec::new(),
            total_count: 0,
            total_size_bytes: 0,
            is_network_path: false,
            truncated: false,
            is_partial: false,
            is_similar_fallback: false,
        }
    }
}

/// Extracts the lowercase extension without a leading dot, preserving compound `.tar.gz` etc.
#[must_use]
pub fn extract_lowercase_ext(name: &str) -> String {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return String::new();
    };
    if ext.is_empty() {
        return String::new();
    }
    if let Some(prev_stem) = stem.strip_suffix(".tar").or_else(|| {
        (stem.len() >= 4 && stem.is_char_boundary(stem.len() - 4)
            && stem[stem.len() - 4..].eq_ignore_ascii_case(".tar"))
            .then(|| &stem[..stem.len() - 4])
    }) {
        let _ = prev_stem;
        if ext.eq_ignore_ascii_case("gz") {
            return "tar.gz".to_string();
        }
        if ext.eq_ignore_ascii_case("bz2") {
            return "tar.bz2".to_string();
        }
        if ext.eq_ignore_ascii_case("xz") {
            return "tar.xz".to_string();
        }
        if ext.eq_ignore_ascii_case("zst") {
            return "tar.zst".to_string();
        }
    }
    if stem.is_empty() {
        return String::new();
    }
    ext.to_ascii_lowercase()
}

#[inline]
fn ascii_lower_ext_stack<'a>(ext: &'a str, buf: &'a mut [u8; 16]) -> Option<&'a str> {
    let bytes = ext.as_bytes();
    if bytes.iter().all(|b| !b.is_ascii_uppercase()) {
        return Some(ext);
    }
    if bytes.len() > buf.len() || !bytes.is_ascii() {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(bytes.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..bytes.len()]).ok()
}

/// Returns `true` if `ext` (lowercase, no leading dot) represents a recognized archive format.
#[must_use]
pub fn is_archive_extension(ext: &str) -> bool {
    let mut buf = [0u8; 16];
    let Some(lower) = ascii_lower_ext_stack(ext, &mut buf) else {
        return false;
    };
    matches!(
        lower,
        "zip"
            | "zipx"
            | "cbz"
            | "tar"
            | "tgz"
            | "txz"
            | "tzst"
            | "tbz2"
            | "tar.gz"
            | "tar.bz2"
            | "tar.xz"
            | "tar.zst"
            | "7z"
            | "cb7"
            | "rar"
            | "cbr"
            | "gz"
            | "bz2"
            | "xz"
            | "zst"
            | "iso"
            | "cab"
    )
}

/// Maps a lowercase extension (without leading dot) to a semantic `FileKind`.
#[must_use]
pub fn classify_extension(ext: &str) -> FileKind {
    let mut buf = [0u8; 16];
    let Some(lower) = ascii_lower_ext_stack(ext, &mut buf) else {
        return FileKind::Other;
    };
    match lower {
        "zip" | "zipx" | "cbz" | "tar" | "tgz" | "txz" | "tzst" | "tbz2" | "tar.gz"
        | "tar.bz2" | "tar.xz" | "tar.zst" | "7z" | "cb7" | "rar" | "cbr" | "gz" | "bz2"
        | "xz" | "zst" | "iso" | "cab" => FileKind::Archive,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" | "tif" | "tiff"
        | "avif" | "heic" | "psd" => FileKind::Image,
        "mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "wma" | "opus" => FileKind::Audio,
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "flv" => FileKind::Video,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf"
        | "odt" | "csv" | "epub" | "pages" => FileKind::Document,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "cc" | "cpp" | "h" | "hpp"
        | "cs" | "java" | "kt" | "swift" | "rb" | "php" | "html" | "css" | "scss" | "json"
        | "yaml" | "yml" | "toml" | "xml" | "sql" | "sh" | "ps1" | "bat" | "cmd" | "lua"
        | "zig" | "wgsl" | "hlsl" | "glsl" => FileKind::Code,
        "exe" | "msi" | "msix" | "appx" | "lnk" | "com" | "dll" => FileKind::Application,
        "" => FileKind::Regular,
        _ => FileKind::Other,
    }
}
