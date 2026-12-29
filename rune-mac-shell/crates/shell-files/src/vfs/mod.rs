//! Unified virtual filesystem routing abstractions and WSL discovery (`FS-P1-05`).
//!
//! This module root strictly declares submodules, the [`VfsBackend`] trait boundary, routing
//! result/error types, and re-exports without inline `fn` bodies or `impl` blocks.

use std::io;
use std::path::{Path, PathBuf};

use crate::model::{BrowseLocation, DirSnapshot, FilterSpec, SiteKind, SortSpec};
use crate::ops::CancelToken;

pub mod router;
pub mod wsl;

/// Routing metadata describing which VFS site handles a [`BrowseLocation`] and which safety
/// policies apply (OS Shell isolation, streaming I/O, and write support).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsRouteInfo {
    pub site_kind: SiteKind,
    pub os_shell_safe: bool,
    pub use_streaming_io: bool,
    pub supports_write: bool,
}

/// Unified VFS routing error distinguishing OS Shell isolation blocks, unregistered sites, and I/O
/// failures.
#[derive(Debug)]
pub enum VfsRouteError {
    /// Attempted to pass a virtual, remote, archive, portable, or WSL location to Windows OS Shell.
    OsShellBlocked {
        site_kind: SiteKind,
        location: String,
    },
    /// No [`VfsBackend`] is registered to handle the requested [`SiteKind`].
    UnsupportedSite(SiteKind),
    /// Underlying filesystem, archive, or protocol I/O error.
    Io(io::Error),
}

/// Convenience result alias for [`VfsRouter`] operations.
pub type VfsRouteResult<T> = Result<T, VfsRouteError>;

/// Unified virtual filesystem backend interface stratified by [`SiteKind`] (`FS-P1-05`).
///
/// Backends encapsulate listing, bounded file reads, deletion, and renaming for a specific site
/// (`Local`, `Network`, `Wsl`, `Archive`, `Remote`, `Portable`, `Virtual`) while preventing
/// non-local paths from leaking into Windows OS Shell APIs.
pub trait VfsBackend: Send + Sync {
    /// Primary storage/protocol site handled by this backend.
    fn site_kind(&self) -> SiteKind;

    /// Returns `true` when `location` permits write mutations (delete/rename/create/upload).
    fn supports_write(&self, location: &BrowseLocation) -> bool;

    /// Lists directory entries at `location` according to `sort` and `filter`.
    fn list_dir(
        &self,
        location: &BrowseLocation,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
        cancel: Option<&CancelToken>,
    ) -> io::Result<DirSnapshot>;

    /// Reads up to `max_bytes` from the entry addressed by `entry_rel_path` relative to `location`.
    fn read_file_bytes(
        &self,
        location: &BrowseLocation,
        entry_rel_path: &str,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>>;

    /// Deletes `entry_paths` within `location` using the backend's native or streaming mechanism.
    fn delete_entries(
        &self,
        location: &BrowseLocation,
        entry_paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> io::Result<()>;

    /// Renames `from` to `new_name` within `location`, returning the updated path.
    fn rename_entry(
        &self,
        location: &BrowseLocation,
        from: &Path,
        new_name: &str,
        cancel: &CancelToken,
    ) -> io::Result<PathBuf>;
}

pub use router::{
    ArchiveVfsBackend, LocalVfsBackend, NetworkVfsBackend, VfsRouter, WslVfsBackend,
    ensure_os_shell_safe, ensure_os_shell_safe_path, inspect_route, route_location_site,
    should_use_streaming_io_for_path,
};
pub use wsl::{
    WslDistroInfo, build_wsl_volume_info, discover_wsl_distros, discover_wsl_volumes,
    extract_wsl_distro_name, is_case_sensitive_wsl_path, is_wsl_unc_path,
    preserves_trailing_dots_and_spaces, requires_streaming_io, resolve_wsl_root_on_demand,
    slugify_wsl_distro_name, wsl_distro_root_path, wsl_legacy_root_path,
};
