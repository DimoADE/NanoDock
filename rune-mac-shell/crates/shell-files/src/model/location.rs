//! Browsing location and virtual archive URI representations.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Supported browsable archive extensions for transparent path splitting.
/// Compound `.tar.*` suffixes MUST precede `.tar` so longest suffix matches first.
const BROWSABLE_ARCHIVE_EXTS: &[&str] = &[
    ".tar.gz",
    ".tar.xz",
    ".tar.zst",
    ".tar.bz2",
    ".tgz",
    ".txz",
    ".tzst",
    ".tbz2",
    ".zip",
    ".zipx",
    ".cbz",
    ".7z",
    ".cb7",
    ".tar",
    ".rar",
    ".cbr",
];

/// URI pointing to an archive file and an optional normalized inner path (`foo/bar`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ArchiveUri {
    pub archive_path: PathBuf,
    /// Forward-slash separated relative path inside the archive; empty string means archive root.
    pub inner_path: String,
}

impl ArchiveUri {
    /// Constructs a normalized `ArchiveUri`.
    #[must_use]
    pub fn new(archive_path: PathBuf, inner_path: impl AsRef<str>) -> Self {
        Self {
            archive_path,
            inner_path: normalize_inner_path(inner_path.as_ref()),
        }
    }

    /// Parses a path such as `C:\dir\foo.zip\sub\bar` or `C:\dir\foo.tar.gz` into an `ArchiveUri`.
    #[must_use]
    pub fn parse_penetration_path(raw: &Path) -> Option<Self> {
        let text = raw.to_string_lossy();
        let lower = text.to_ascii_lowercase();

        for ext in BROWSABLE_ARCHIVE_EXTS {
            let mut search_start = 0usize;
            while let Some(rel_pos) = lower[search_start..].find(ext) {
                let end = search_start + rel_pos + ext.len();
                let next_byte = text.as_bytes().get(end).copied();
                let at_boundary = matches!(next_byte, None | Some(b'\\') | Some(b'/'));
                if at_boundary {
                    let archive_part = &text[..end];
                    let inner_part = text.get(end..).unwrap_or("");
                    return Some(Self::new(PathBuf::from(archive_part), inner_part));
                }
                search_start = end;
            }
        }
        None
    }

    /// Joins a child segment onto `inner_path`.
    #[must_use]
    pub fn join_child(&self, name: &str) -> Self {
        let child = name.trim_matches(|c| c == '/' || c == '\\');
        let next = if self.inner_path.is_empty() {
            child.to_string()
        } else if child.is_empty() {
            self.inner_path.clone()
        } else {
            format!("{}/{child}", self.inner_path)
        };
        Self {
            archive_path: self.archive_path.clone(),
            inner_path: normalize_inner_path(&next),
        }
    }

    /// Returns the parent location inside the archive, or the local parent directory if at root.
    #[must_use]
    pub fn parent_location(&self) -> BrowseLocation {
        if self.inner_path.is_empty() {
            let parent = self
                .archive_path
                .parent()
                .map_or_else(|| self.archive_path.clone(), Path::to_path_buf);
            BrowseLocation::Local(parent)
        } else if let Some((parent, _)) = self.inner_path.rsplit_once('/') {
            BrowseLocation::Archive(Self::new(self.archive_path.clone(), parent))
        } else {
            BrowseLocation::Archive(Self::new(self.archive_path.clone(), ""))
        }
    }

    /// Formats a combined display path like `C:\foo.zip\bar\baz`.
    #[must_use]
    pub fn display_path(&self) -> PathBuf {
        if self.inner_path.is_empty() {
            self.archive_path.clone()
        } else {
            self.archive_path.join(self.inner_path.replace('/', "\\"))
        }
    }
}

/// Virtual URI identifying the NanoFiles LAN Network root ("网络").
pub const NETWORK_LOCATION_URI: &str = "nanofiles:network";

/// Active browsing location in a NanoFiles tab or pane.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BrowseLocation {
    Home,
    Network,
    Local(PathBuf),
    Archive(ArchiveUri),
    SearchResults { root: PathBuf, query: String },
}

impl BrowseLocation {
    /// Parses a user-entered path, automatically turning network roots into `BrowseLocation::Network`
    /// and archive paths into `BrowseLocation::Archive` when `browse_archives` is enabled.
    #[must_use]
    pub fn from_user_path(path: PathBuf, browse_archives: bool) -> Self {
        let raw = path.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case(NETWORK_LOCATION_URI)
            || trimmed.eq_ignore_ascii_case("shell:NetworkPlacesFolder")
            || trimmed == r"\\"
        {
            return Self::Network;
        }
        if browse_archives && let Some(uri) = ArchiveUri::parse_penetration_path(&path) {
            return Self::Archive(uri);
        }
        Self::Local(path)
    }

    /// Returns the backing local directory path if this location has a direct local root.
    #[must_use]
    pub fn local_path(&self) -> Option<&Path> {
        match self {
            Self::Home | Self::Network => None,
            Self::Local(p) => Some(p.as_path()),
            Self::Archive(uri) => uri.archive_path.parent(),
            Self::SearchResults { root, .. } => Some(root.as_path()),
        }
    }
}

impl fmt::Display for BrowseLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home => f.write_str("nanofiles:home"),
            Self::Network => f.write_str(NETWORK_LOCATION_URI),
            Self::Local(p) => write!(f, "{}", p.display()),
            Self::Archive(uri) => write!(f, "{}", uri.display_path().display()),
            Self::SearchResults { root, query } => {
                write!(f, "search:{query} in {}", root.display())
            }
        }
    }
}

/// Normalizes an archive-internal relative path to forward slashes without leading/trailing `/`.
#[must_use]
pub fn normalize_inner_path(raw: &str) -> String {
    raw.replace('\\', "/")
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/")
}
