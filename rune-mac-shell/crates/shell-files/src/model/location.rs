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
/// URI prefix for global all-drive searches (`nanofiles:search/`).
pub const GLOBAL_SEARCH_PREFIX: &str = "nanofiles:search/";
/// URI prefix for saved smart folders (`nanofiles:smart/`).
pub const SMART_FOLDER_PREFIX: &str = "nanofiles:smart/";
/// URI prefix for color-tag aggregate views (`nanofiles:tag/<tag_id>`).
pub const TAG_LOCATION_PREFIX: &str = "nanofiles:tag/";

/// High-level storage/protocol site classification used by the VFS router (`FS-P1-05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SiteKind {
    Local,
    Network,
    Wsl,
    Archive,
    Remote,
    Portable,
    Virtual,
}

/// Supported remote file transfer protocols (`FS-P2-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RemoteProtocol {
    WebDav,
    Ftp,
    Ftps,
    Sftp,
}

impl RemoteProtocol {
    /// Default TCP port for the protocol.
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::WebDav => 443,
            Self::Ftp | Self::Ftps => 21,
            Self::Sftp => 22,
        }
    }

    /// URL scheme prefix used for formatting and parsing.
    #[must_use]
    pub const fn scheme(self) -> &'static str {
        match self {
            Self::WebDav => "webdav",
            Self::Ftp => "ftp",
            Self::Ftps => "ftps",
            Self::Sftp => "sftp",
        }
    }
}

/// Virtual URI addressing a directory or file on a remote server connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RemoteUri {
    pub connection_id: String,
    pub protocol: RemoteProtocol,
    pub host: String,
    pub port: u16,
    /// Normalized forward-slash path starting with `/` (e.g. `/` or `/docs/reports`).
    pub path: String,
}

impl RemoteUri {
    /// Constructs a normalized `RemoteUri`.
    #[must_use]
    pub fn new(
        connection_id: impl Into<String>,
        protocol: RemoteProtocol,
        host: impl Into<String>,
        port: u16,
        path: impl AsRef<str>,
    ) -> Self {
        Self {
            connection_id: connection_id.into(),
            protocol,
            host: host.into(),
            port,
            path: normalize_remote_path(path.as_ref()),
        }
    }

    /// Joins a child name onto this remote directory path.
    #[must_use]
    pub fn join_child(&self, name: &str) -> Self {
        let seg = name.trim_matches(|c| c == '/' || c == '\\');
        let next = if seg.is_empty() {
            self.path.clone()
        } else if self.path == "/" {
            format!("/{seg}")
        } else {
            format!("{}/{seg}", self.path)
        };
        Self {
            connection_id: self.connection_id.clone(),
            protocol: self.protocol,
            host: self.host.clone(),
            port: self.port,
            path: normalize_remote_path(&next),
        }
    }

    /// Returns the parent directory URI, or `None` when already at `/`.
    #[must_use]
    pub fn parent_uri(&self) -> Option<Self> {
        if self.path == "/" {
            return None;
        }
        let trimmed = self.path.trim_end_matches('/');
        let parent = match trimmed.rsplit_once('/') {
            Some(("", _)) | None => "/",
            Some((head, _)) => head,
        };
        Some(Self {
            connection_id: self.connection_id.clone(),
            protocol: self.protocol,
            host: self.host.clone(),
            port: self.port,
            path: parent.to_owned(),
        })
    }

    /// Formats a canonical display URI such as `webdav://nas.local:443/docs`.
    #[must_use]
    pub fn display_uri(&self) -> String {
        format!(
            "{}://{}:{}{}",
            self.protocol.scheme(),
            self.host,
            self.port,
            self.path
        )
    }
}

/// Virtual URI addressing an object/folder on a Windows Portable Device (MTP/WPD, `FS-P2-02`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PortableUri {
    pub device_id: String,
    pub device_name: String,
    /// WPD object ID (`DEVICE` for root storage list).
    pub object_id: String,
    /// Human-readable relative path segments (`/` for device root).
    pub display_path: String,
}

impl PortableUri {
    /// Creates a root URI for an MTP device.
    #[must_use]
    pub fn device_root(device_id: impl Into<String>, device_name: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            device_name: device_name.into(),
            object_id: "DEVICE".to_owned(),
            display_path: "/".to_owned(),
        }
    }

    /// Formats a canonical URI string (`mtp://<device_name><display_path>`).
    #[must_use]
    pub fn display_uri(&self) -> String {
        format!("mtp://{}{}", self.device_name, self.display_path)
    }
}

/// Active browsing location in a NanoFiles tab or pane.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BrowseLocation {
    Home,
    Network,
    Local(PathBuf),
    Archive(ArchiveUri),
    Remote(RemoteUri),
    Portable(PortableUri),
    TagFilter { tag_id: String },
    SearchResults { root: PathBuf, query: String },
    GlobalSearch { query: String },
}

impl BrowseLocation {
    /// Parses a user-entered path, automatically turning network roots into `BrowseLocation::Network`,
    /// tag URIs into `BrowseLocation::TagFilter`, and archive paths into `BrowseLocation::Archive`
    /// when `browse_archives` is enabled.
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
        if let Some(tag_id) = trimmed
            .get(..TAG_LOCATION_PREFIX.len())
            .filter(|p| p.eq_ignore_ascii_case(TAG_LOCATION_PREFIX))
            .map(|_| trimmed[TAG_LOCATION_PREFIX.len()..].trim())
            && !tag_id.is_empty()
        {
            return Self::TagFilter {
                tag_id: tag_id.to_owned(),
            };
        }
        if browse_archives && let Some(uri) = ArchiveUri::parse_penetration_path(&path) {
            return Self::Archive(uri);
        }
        Self::Local(path)
    }

    /// Classifies which VFS site handles this location.
    #[must_use]
    pub fn site_kind(&self) -> SiteKind {
        match self {
            Self::Home
            | Self::TagFilter { .. }
            | Self::SearchResults { .. }
            | Self::GlobalSearch { .. } => SiteKind::Virtual,
            Self::Network => SiteKind::Network,
            Self::Archive(_) => SiteKind::Archive,
            Self::Remote(_) => SiteKind::Remote,
            Self::Portable(_) => SiteKind::Portable,
            Self::Local(p) => classify_local_path_site(p),
        }
    }

    /// Returns `true` ONLY when this location maps directly to a Windows filesystem path that is
    /// safe to pass to native OS Shell APIs (`IFileOperation`, `IContextMenu`, `ShellExecuteExW`).
    /// Non-local virtual/remote/archive/portable/WSL paths return `false` to prevent path leakage.
    #[must_use]
    pub fn is_os_shell_safe(&self) -> bool {
        matches!(self.site_kind(), SiteKind::Local | SiteKind::Network)
            && matches!(self, Self::Local(_))
    }

    /// Returns the backing local directory path if this location has a direct local root.
    #[must_use]
    pub fn local_path(&self) -> Option<&Path> {
        match self {
            Self::Home
            | Self::Network
            | Self::Remote(_)
            | Self::Portable(_)
            | Self::TagFilter { .. }
            | Self::GlobalSearch { .. } => None,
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
            Self::Remote(uri) => f.write_str(&uri.display_uri()),
            Self::Portable(uri) => f.write_str(&uri.display_uri()),
            Self::TagFilter { tag_id } => write!(f, "{TAG_LOCATION_PREFIX}{tag_id}"),
            Self::SearchResults { root, query } => {
                write!(f, "search:{query} in {}", root.display())
            }
            Self::GlobalSearch { query } => write!(f, "{GLOBAL_SEARCH_PREFIX}{query}"),
        }
    }
}

/// Returns `true` when `path` addresses a Windows Subsystem for Linux UNC namespace
/// (`\\wsl$\...` or `\\wsl.localhost\...`).
#[must_use]
pub fn is_wsl_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let norm = raw.trim().replace('/', "\\");
    let rest = norm
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case(r"\\?\unc\"))
        .map_or(norm.as_str(), |_| &norm[8..]);
    let trimmed = rest.trim_start_matches('\\');
    trimmed
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("wsl$\\"))
        || trimmed.eq_ignore_ascii_case("wsl$")
        || trimmed
            .get(..14)
            .is_some_and(|p| p.eq_ignore_ascii_case("wsl.localhost\\"))
        || trimmed.eq_ignore_ascii_case("wsl.localhost")
}

/// Classifies a `Local(PathBuf)` into `Wsl`, `Network`, or `Local`.
#[must_use]
pub fn classify_local_path_site(path: &Path) -> SiteKind {
    if is_wsl_path(path) {
        return SiteKind::Wsl;
    }
    let raw = path.to_string_lossy();
    if raw.starts_with(r"\\")
        && !raw.starts_with(r"\\?\")
        && !raw.starts_with(r"\\.\")
    {
        return SiteKind::Network;
    }
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\unc\"))
    {
        return SiteKind::Network;
    }
    SiteKind::Local
}

/// Normalizes a remote POSIX path to always start with `/` and omit trailing `/` (except root).
#[must_use]
pub fn normalize_remote_path(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let segs: Vec<&str> = replaced
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if segs.is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", segs.join("/"))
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
