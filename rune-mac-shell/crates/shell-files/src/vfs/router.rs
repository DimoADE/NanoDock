//! VFS router dispatch, OS Shell path-isolation guards, streaming-I/O policy, and built-in
//! `Local` / `Network` / `Wsl` / `Archive` [`VfsBackend`] implementations (`FS-P1-05`).

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use shell_archive::codecs::read_entry_bytes as sa_read_entry_bytes;
use shell_archive::ops::edit::run_edit;
use shell_archive::ops::queue::{
    CancelToken as ArchiveCancelToken, PauseFlag, ProgressReporter,
};
use shell_archive::{Codepage, EditOperation, TaskKind};

use crate::archive::{
    clear_archive_index_cache, detect_archive_format, list_archive_dir, sanitize_archive_rel_path,
};
use crate::fs_listing::list_directory;
use crate::model::{
    ArchiveUri, BrowseLocation, DirSnapshot, FilterSpec, NETWORK_LOCATION_URI, SiteKind, SortSpec,
    TAG_LOCATION_PREFIX, classify_local_path_site,
};
use crate::ops::{CancelToken, permanent_delete, safe_rename};
use crate::win_shell::enumerate_network_root;

use super::wsl::{is_wsl_unc_path, requires_streaming_io};
use super::{VfsBackend, VfsRouteError, VfsRouteInfo, VfsRouteResult};

const VIRTUAL_URI_PREFIXES: [&str; 7] = [
    "nanofiles:",
    "webdav://",
    "ftp://",
    "ftps://",
    "sftp://",
    "mtp://",
    "shell:",
];

impl fmt::Display for VfsRouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OsShellBlocked {
                site_kind,
                location,
            } => write!(
                f,
                "OS Shell access blocked for non-local {:?} location `{location}`",
                site_kind
            ),
            Self::UnsupportedSite(site) => {
                write!(f, "no VFS backend registered for site {:?}", site)
            }
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for VfsRouteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for VfsRouteError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<VfsRouteError> for io::Error {
    fn from(err: VfsRouteError) -> Self {
        match err {
            VfsRouteError::OsShellBlocked { .. } => {
                Self::new(io::ErrorKind::InvalidInput, err.to_string())
            }
            VfsRouteError::UnsupportedSite(_) => {
                Self::new(io::ErrorKind::Unsupported, err.to_string())
            }
            VfsRouteError::Io(io_err) => io_err,
        }
    }
}

/// Classifies `loc` into the owning VFS [`SiteKind`].
#[must_use]
pub fn route_location_site(loc: &BrowseLocation) -> SiteKind {
    loc.site_kind()
}

/// Strictly guards Windows OS Shell APIs (`IFileOperation`, `IContextMenu`, `ShellExecuteExW`)
/// against receiving virtual, archive, remote, portable, or WSL paths (`FS-P1-05`).
///
/// Only `BrowseLocation::Local(path)` whose site classifies as [`SiteKind::Local`] or
/// [`SiteKind::Network`] (and which does not carry a virtual URI prefix or archive inner path)
/// succeeds; every other location (`Archive`, `Remote`, `Portable`, `Wsl`, `Home`, `Network`,
/// `TagFilter`, `SearchResults`) returns `io::ErrorKind::InvalidInput`.
pub fn ensure_os_shell_safe(loc: &BrowseLocation) -> io::Result<&Path> {
    let site = route_location_site(loc);
    match loc {
        BrowseLocation::Local(path) if matches!(site, SiteKind::Local | SiteKind::Network) => {
            ensure_os_shell_safe_path(path.as_path())
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "refusing to pass {:?} location `{loc}` to Windows OS Shell",
                site
            ),
        )),
    }
}

/// Strictly guards a raw [`Path`] before handing it to Windows OS Shell APIs.
///
/// Rejects empty paths, WSL UNC paths (`\\wsl.localhost\...`, `\\wsl$\...`), virtual URI schemes
/// (`nanofiles:`, `webdav://`, `ftp://`, `sftp://`, `mtp://`, `shell:`), and penetrated inner
/// archive paths (`foo.zip\inner\file.txt`).
pub fn ensure_os_shell_safe_path(path: &Path) -> io::Result<&Path> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to pass empty path to Windows OS Shell",
        ));
    }
    if is_wsl_unc_path(path) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("WSL path blocked from Windows OS Shell: {}", path.display()),
        ));
    }
    if has_virtual_uri_prefix(trimmed) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "virtual URI blocked from Windows OS Shell: {}",
                path.display()
            ),
        ));
    }
    if let Some(uri) = ArchiveUri::parse_penetration_path(path)
        && !uri.inner_path.is_empty()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "archive inner path blocked from Windows OS Shell: {}",
                path.display()
            ),
        ));
    }
    Ok(path)
}

/// Returns `true` when file I/O on `path` MUST use NanoFiles' streaming I/O engine rather than
/// Windows Shell `IFileOperation`.
///
/// Forces streaming I/O for:
/// - All WSL UNC paths (`\\wsl.localhost\...`, `\\wsl$\...`) to preserve Linux case sensitivity
///   and trailing dot/space filenames.
/// - Penetrated inner archive paths (`archive.zip\sub\file`).
/// - Paths containing a component with trailing dots or trailing spaces that `IFileOperation`
///   would silently strip.
#[must_use]
pub fn should_use_streaming_io_for_path(path: &Path) -> bool {
    if requires_streaming_io(path) {
        return true;
    }
    if let Some(uri) = ArchiveUri::parse_penetration_path(path)
        && !uri.inner_path.is_empty()
    {
        return true;
    }
    has_trailing_dot_or_space_component(path)
}

/// Computes full VFS routing metadata for `loc`.
#[must_use]
pub fn inspect_route(loc: &BrowseLocation) -> VfsRouteInfo {
    let site_kind = route_location_site(loc);
    let os_shell_safe = ensure_os_shell_safe(loc).is_ok();
    let use_streaming_io = match loc {
        BrowseLocation::Local(path) => should_use_streaming_io_for_path(path),
        BrowseLocation::Archive(_) | BrowseLocation::Remote(_) | BrowseLocation::Portable(_) => {
            true
        }
        BrowseLocation::Home
        | BrowseLocation::Network
        | BrowseLocation::TagFilter { .. }
        | BrowseLocation::SearchResults { .. }
        | BrowseLocation::GlobalSearch { .. } => false,
    };
    let supports_write = match loc {
        BrowseLocation::Local(_) => true,
        BrowseLocation::Archive(uri) => is_writable_archive_for_router(&uri.archive_path),
        BrowseLocation::Remote(_) => true,
        BrowseLocation::Home
        | BrowseLocation::Network
        | BrowseLocation::Portable(_)
        | BrowseLocation::TagFilter { .. }
        | BrowseLocation::SearchResults { .. }
        | BrowseLocation::GlobalSearch { .. } => false,
    };
    VfsRouteInfo {
        site_kind,
        os_shell_safe,
        use_streaming_io,
        supports_write,
    }
}

/// Unified router dispatching directory listings, reads, deletes, and renames to the registered
/// [`VfsBackend`] matching `location.site_kind()`.
pub struct VfsRouter {
    backends: HashMap<SiteKind, Arc<dyn VfsBackend>>,
}

impl Default for VfsRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl VfsRouter {
    /// Creates a router pre-populated with built-in `Local`, `Network`, `Wsl`, and `Archive`
    /// backends.
    #[must_use]
    pub fn new() -> Self {
        let mut router = Self {
            backends: HashMap::new(),
        };
        router.register(Arc::new(LocalVfsBackend));
        router.register(Arc::new(NetworkVfsBackend));
        router.register(Arc::new(WslVfsBackend));
        router.register(Arc::new(ArchiveVfsBackend));
        router
    }

    /// Registers or replaces the backend handling `backend.site_kind()`.
    pub fn register(&mut self, backend: Arc<dyn VfsBackend>) {
        self.backends.insert(backend.site_kind(), backend);
    }

    /// Looks up the registered backend for `site`.
    #[must_use]
    pub fn backend_for(&self, site: SiteKind) -> Option<&Arc<dyn VfsBackend>> {
        self.backends.get(&site)
    }

    /// Resolves the backend owning `location`, returning `UnsupportedSite` if none is registered.
    pub fn backend_for_location(
        &self,
        location: &BrowseLocation,
    ) -> VfsRouteResult<&Arc<dyn VfsBackend>> {
        let site = route_location_site(location);
        self.backends
            .get(&site)
            .ok_or(VfsRouteError::UnsupportedSite(site))
    }

    /// Returns `true` when the resolved backend reports write support for `location`.
    #[must_use]
    pub fn supports_write(&self, location: &BrowseLocation) -> bool {
        self.backend_for_location(location)
            .is_ok_and(|backend| backend.supports_write(location))
    }

    /// Lists entries at `location` via its registered backend.
    pub fn list_dir(
        &self,
        location: &BrowseLocation,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
        cancel: Option<&CancelToken>,
    ) -> VfsRouteResult<DirSnapshot> {
        let backend = self.backend_for_location(location)?;
        Ok(backend.list_dir(location, sort, filter, generation, cancel)?)
    }

    /// Reads bounded bytes of `entry_rel_path` inside `location`.
    pub fn read_file_bytes(
        &self,
        location: &BrowseLocation,
        entry_rel_path: &str,
        max_bytes: usize,
    ) -> VfsRouteResult<Vec<u8>> {
        let backend = self.backend_for_location(location)?;
        Ok(backend.read_file_bytes(location, entry_rel_path, max_bytes)?)
    }

    /// Deletes `entry_paths` inside `location` via its registered backend.
    pub fn delete_entries(
        &self,
        location: &BrowseLocation,
        entry_paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> VfsRouteResult<()> {
        let backend = self.backend_for_location(location)?;
        Ok(backend.delete_entries(location, entry_paths, cancel)?)
    }

    /// Renames `from` to `new_name` inside `location` via its registered backend.
    pub fn rename_entry(
        &self,
        location: &BrowseLocation,
        from: &Path,
        new_name: &str,
        cancel: &CancelToken,
    ) -> VfsRouteResult<PathBuf> {
        let backend = self.backend_for_location(location)?;
        Ok(backend.rename_entry(location, from, new_name, cancel)?)
    }
}

/// Built-in backend for local Windows volumes (`SiteKind::Local`).
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalVfsBackend;

impl VfsBackend for LocalVfsBackend {
    fn site_kind(&self) -> SiteKind {
        SiteKind::Local
    }

    fn supports_write(&self, location: &BrowseLocation) -> bool {
        matches!(location, BrowseLocation::Local(p) if classify_local_path_site(p) == SiteKind::Local)
    }

    fn list_dir(
        &self,
        location: &BrowseLocation,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
        cancel: Option<&CancelToken>,
    ) -> io::Result<DirSnapshot> {
        let dir = expect_local_dir(location, SiteKind::Local)?;
        list_directory(dir, sort, filter, generation, cancel)
    }

    fn read_file_bytes(
        &self,
        location: &BrowseLocation,
        entry_rel_path: &str,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        let dir = expect_local_dir(location, SiteKind::Local)?;
        read_bounded_local_file(&dir.join(entry_rel_path), max_bytes)
    }

    fn delete_entries(
        &self,
        location: &BrowseLocation,
        entry_paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let _ = expect_local_dir(location, SiteKind::Local)?;
        permanent_delete(0, entry_paths, cancel, |_| {}).map(|_| ())
    }

    fn rename_entry(
        &self,
        location: &BrowseLocation,
        from: &Path,
        new_name: &str,
        cancel: &CancelToken,
    ) -> io::Result<PathBuf> {
        let _ = expect_local_dir(location, SiteKind::Local)?;
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "rename cancelled",
            ));
        }
        let (renamed, _) = safe_rename(from, new_name)?;
        Ok(renamed)
    }
}

/// Built-in backend for Windows SMB/UNC shares and LAN Network root (`SiteKind::Network`).
#[derive(Debug, Default, Clone, Copy)]
pub struct NetworkVfsBackend;

impl VfsBackend for NetworkVfsBackend {
    fn site_kind(&self) -> SiteKind {
        SiteKind::Network
    }

    fn supports_write(&self, location: &BrowseLocation) -> bool {
        matches!(location, BrowseLocation::Local(p) if classify_local_path_site(p) == SiteKind::Network)
    }

    fn list_dir(
        &self,
        location: &BrowseLocation,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
        cancel: Option<&CancelToken>,
    ) -> io::Result<DirSnapshot> {
        match location {
            BrowseLocation::Network => enumerate_network_root(sort, filter, generation),
            BrowseLocation::Local(dir) if classify_local_path_site(dir) == SiteKind::Network => {
                list_directory(dir, sort, filter, generation, cancel)
            }
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("expected Network location, got `{location}`"),
            )),
        }
    }

    fn read_file_bytes(
        &self,
        location: &BrowseLocation,
        entry_rel_path: &str,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        let dir = expect_local_dir(location, SiteKind::Network)?;
        read_bounded_local_file(&dir.join(entry_rel_path), max_bytes)
    }

    fn delete_entries(
        &self,
        location: &BrowseLocation,
        entry_paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let _ = expect_local_dir(location, SiteKind::Network)?;
        permanent_delete(0, entry_paths, cancel, |_| {}).map(|_| ())
    }

    fn rename_entry(
        &self,
        location: &BrowseLocation,
        from: &Path,
        new_name: &str,
        cancel: &CancelToken,
    ) -> io::Result<PathBuf> {
        let _ = expect_local_dir(location, SiteKind::Network)?;
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "rename cancelled",
            ));
        }
        let (renamed, _) = safe_rename(from, new_name)?;
        Ok(renamed)
    }
}

/// Built-in backend for WSL UNC filesystems (`SiteKind::Wsl`).
///
/// Strictly avoids Windows OS Shell APIs and preserves Linux case-sensitivity and trailing-dot
/// filenames during rename and streaming I/O operations.
#[derive(Debug, Default, Clone, Copy)]
pub struct WslVfsBackend;

impl VfsBackend for WslVfsBackend {
    fn site_kind(&self) -> SiteKind {
        SiteKind::Wsl
    }

    fn supports_write(&self, location: &BrowseLocation) -> bool {
        matches!(location, BrowseLocation::Local(p) if is_wsl_unc_path(p))
    }

    fn list_dir(
        &self,
        location: &BrowseLocation,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
        cancel: Option<&CancelToken>,
    ) -> io::Result<DirSnapshot> {
        let dir = expect_local_dir(location, SiteKind::Wsl)?;
        list_directory(dir, sort, filter, generation, cancel)
    }

    fn read_file_bytes(
        &self,
        location: &BrowseLocation,
        entry_rel_path: &str,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        let dir = expect_local_dir(location, SiteKind::Wsl)?;
        read_bounded_local_file(&dir.join(entry_rel_path), max_bytes)
    }

    fn delete_entries(
        &self,
        location: &BrowseLocation,
        entry_paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let _ = expect_local_dir(location, SiteKind::Wsl)?;
        permanent_delete(0, entry_paths, cancel, |_| {}).map(|_| ())
    }

    fn rename_entry(
        &self,
        location: &BrowseLocation,
        from: &Path,
        new_name: &str,
        cancel: &CancelToken,
    ) -> io::Result<PathBuf> {
        let _ = expect_local_dir(location, SiteKind::Wsl)?;
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "WSL rename cancelled",
            ));
        }
        validate_posix_file_name(new_name)?;
        let parent = from
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "WSL path has no parent"))?;
        let target = parent.join(new_name);
        fs::rename(from, &target)?;
        Ok(target)
    }
}

/// Built-in backend for virtual archive browsing and atomic in-place archive mutations
/// (`SiteKind::Archive`).
#[derive(Debug, Default, Clone, Copy)]
pub struct ArchiveVfsBackend;

impl VfsBackend for ArchiveVfsBackend {
    fn site_kind(&self) -> SiteKind {
        SiteKind::Archive
    }

    fn supports_write(&self, location: &BrowseLocation) -> bool {
        match location {
            BrowseLocation::Archive(uri) => is_writable_archive_for_router(&uri.archive_path),
            _ => false,
        }
    }

    fn list_dir(
        &self,
        location: &BrowseLocation,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
        cancel: Option<&CancelToken>,
    ) -> io::Result<DirSnapshot> {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "archive listing cancelled",
            ));
        }
        let uri = expect_archive_uri(location)?;
        list_archive_dir(uri, sort, filter, generation)
    }

    fn read_file_bytes(
        &self,
        location: &BrowseLocation,
        entry_rel_path: &str,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        let uri = expect_archive_uri(location)?;
        let full_entry = uri.join_child(entry_rel_path).inner_path;
        sa_read_entry_bytes(&uri.archive_path, &full_entry, Codepage::Auto, None, max_bytes)
            .map_err(|err| io::Error::other(err.to_string()))
    }

    fn delete_entries(
        &self,
        location: &BrowseLocation,
        entry_paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let uri = expect_archive_uri(location)?;
        if !is_writable_archive_for_router(&uri.archive_path) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("archive is read-only: {}", uri.archive_path.display()),
            ));
        }
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "archive delete cancelled",
            ));
        }
        let inner_paths: Vec<String> = entry_paths
            .iter()
            .filter_map(|p| extract_archive_inner_entry(uri, p))
            .collect();
        if inner_paths.is_empty() {
            return Ok(());
        }
        let sa_cancel = ArchiveCancelToken::new();
        let pause = PauseFlag::new();
        let mut reporter = ProgressReporter::noop(TaskKind::Edit);
        let ops = [EditOperation::DeleteEntries {
            entry_paths: inner_paths,
        }];
        run_edit(&uri.archive_path, &ops, None, &sa_cancel, &pause, &mut reporter)
            .map_err(|err| io::Error::other(err.to_string()))?;
        clear_archive_index_cache();
        Ok(())
    }

    fn rename_entry(
        &self,
        location: &BrowseLocation,
        from: &Path,
        new_name: &str,
        cancel: &CancelToken,
    ) -> io::Result<PathBuf> {
        let uri = expect_archive_uri(location)?;
        if !is_writable_archive_for_router(&uri.archive_path) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("archive is read-only: {}", uri.archive_path.display()),
            ));
        }
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "archive rename cancelled",
            ));
        }
        let old_inner = extract_archive_inner_entry(uri, from).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("cannot resolve archive inner path from `{}`", from.display()),
            )
        })?;
        let new_inner = match old_inner.rsplit_once('/') {
            Some((parent, _)) => format!("{parent}/{new_name}"),
            None => new_name.to_string(),
        };
        let _ = sanitize_archive_rel_path(&new_inner)?;
        let sa_cancel = ArchiveCancelToken::new();
        let pause = PauseFlag::new();
        let mut reporter = ProgressReporter::noop(TaskKind::Edit);
        let ops = [EditOperation::RenameEntry {
            old_path: old_inner,
            new_path: new_inner.clone(),
        }];
        run_edit(&uri.archive_path, &ops, None, &sa_cancel, &pause, &mut reporter)
            .map_err(|err| io::Error::other(err.to_string()))?;
        clear_archive_index_cache();
        Ok(ArchiveUri::new(uri.archive_path.clone(), new_inner).display_path())
    }
}

fn expect_local_dir(location: &BrowseLocation, expected: SiteKind) -> io::Result<&Path> {
    match location {
        BrowseLocation::Local(dir) if classify_local_path_site(dir) == expected => {
            Ok(dir.as_path())
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("expected {:?} directory, got `{location}`", expected),
        )),
    }
}

fn expect_archive_uri(location: &BrowseLocation) -> io::Result<&ArchiveUri> {
    match location {
        BrowseLocation::Archive(uri) => Ok(uri),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("expected Archive location, got `{location}`"),
        )),
    }
}

fn read_bounded_local_file(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut out = Vec::with_capacity(max_bytes.min(64 * 1024));
    file.by_ref().take(max_bytes as u64).read_to_end(&mut out)?;
    Ok(out)
}

fn validate_posix_file_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid POSIX filename for WSL: `{name}`"),
        ));
    }
    Ok(())
}

fn extract_archive_inner_entry(uri: &ArchiveUri, candidate: &Path) -> Option<String> {
    if let Some(parsed) = ArchiveUri::parse_penetration_path(candidate)
        && !parsed.inner_path.is_empty()
    {
        return Some(parsed.inner_path);
    }
    let raw = candidate
        .to_string_lossy()
        .replace('\\', "/")
        .trim_matches('/')
        .to_owned();
    if raw.is_empty() {
        return None;
    }
    let joined = uri.join_child(&raw).inner_path;
    (!joined.is_empty()).then_some(joined)
}

fn is_writable_archive_for_router(archive_path: &Path) -> bool {
    if let Some(name) = archive_path.file_name().and_then(|n| n.to_str()) {
        let lower = name.to_ascii_lowercase();
        if let Some(dot) = lower.rfind('.') {
            let ext = &lower[dot + 1..];
            let is_numeric_vol = ext.len() >= 3 && ext.bytes().all(|b| b.is_ascii_digit());
            let is_z_vol = ext.len() >= 3
                && ext.starts_with('z')
                && ext[1..].bytes().all(|b| b.is_ascii_digit());
            if is_numeric_vol || is_z_vol {
                return false;
            }
        }
    }
    if let Ok(meta) = fs::metadata(archive_path)
        && meta.permissions().readonly()
    {
        return false;
    }
    detect_archive_format(archive_path).is_some_and(|fmt| fmt.supports_in_place_edit())
}

fn has_virtual_uri_prefix(raw: &str) -> bool {
    if raw.eq_ignore_ascii_case(NETWORK_LOCATION_URI)
        || raw
            .get(..TAG_LOCATION_PREFIX.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(TAG_LOCATION_PREFIX))
    {
        return true;
    }
    VIRTUAL_URI_PREFIXES.iter().any(|prefix| {
        raw.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

fn has_trailing_dot_or_space_component(path: &Path) -> bool {
    path.components().any(|comp| {
        if let std::path::Component::Normal(seg) = comp {
            let text = seg.to_string_lossy();
            text.ends_with('.') || text.ends_with(' ')
        } else {
            false
        }
    })
}
