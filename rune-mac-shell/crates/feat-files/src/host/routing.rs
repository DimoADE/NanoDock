//! Ecosystem entry routing predicates, preference enum converters, default directory
//! resolution, and OLE drop-effect mapping for NanoFiles.

use std::path::PathBuf;

use nano_config::{NanoFilesNewItemTemplate, NanoFilesPreferences};
use shell_files::{SortColumn, SortOrder, SortSpec, TerminalKind};
use shell_win32::{DropKeyState, FilesDropEffect};

use crate::ui::{FilesNewTemplateItem, FilesSortDir, FilesSortField, FilesViewMode};

const DROPEFFECT_COPY_BIT: u32 = 1;
const DROPEFFECT_MOVE_BIT: u32 = 2;
const DROPEFFECT_LINK_BIT: u32 = 4;

/// Returns `true` when Dock Finder, Downloads stack folder, and Apple menu Explorer should open
/// NanoFiles instead of Windows File Explorer.
#[inline]
#[must_use]
pub fn should_route_dock_finder_to_files(prefs: &NanoFilesPreferences) -> bool {
    prefs.enabled && prefs.intercept_dock_finder
}

/// Returns `true` when the radial quick-menu `builtin:explorer` action should open NanoFiles.
#[inline]
#[must_use]
pub fn should_route_radial_explorer_to_files(prefs: &NanoFilesPreferences) -> bool {
    prefs.enabled && prefs.intercept_radial_explorer
}

/// Returns `true` when Spotlight should query user folders and reveal directories in NanoFiles.
#[inline]
#[must_use]
pub fn should_route_spotlight_to_files(prefs: &NanoFilesPreferences) -> bool {
    prefs.enabled && prefs.index_for_spotlight
}

#[inline]
#[must_use]
pub fn map_view_mode(raw: u32) -> FilesViewMode {
    match raw {
        1 => FilesViewMode::Grid,
        2 => FilesViewMode::Columns,
        3 => FilesViewMode::Photos,
        _ => FilesViewMode::List,
    }
}

#[inline]
#[must_use]
pub fn map_sort_field(raw: u32) -> FilesSortField {
    match raw {
        0 => FilesSortField::Name,
        2 => FilesSortField::Size,
        3 => FilesSortField::Kind,
        _ => FilesSortField::Modified,
    }
}

#[inline]
#[must_use]
pub fn map_terminal_kind(raw: u32) -> TerminalKind {
    match raw {
        1 => TerminalKind::PowerShell,
        2 => TerminalKind::Cmd,
        _ => TerminalKind::WindowsTerminal,
    }
}

#[inline]
#[must_use]
pub fn to_engine_sort(field: FilesSortField, dir: FilesSortDir, folders_first: bool) -> SortSpec {
    let column = match field {
        FilesSortField::Name => SortColumn::Name,
        FilesSortField::Modified => SortColumn::Modified,
        FilesSortField::Size => SortColumn::Size,
        FilesSortField::Kind => SortColumn::Kind,
    };
    let order = match dir {
        FilesSortDir::Asc => SortOrder::Asc,
        FilesSortDir::Desc => SortOrder::Desc,
    };
    SortSpec {
        column,
        order,
        folders_first,
    }
}

pub(super) fn startup_location(index: u32) -> shell_files::BrowseLocation {
    use shell_files::{BrowseLocation, KnownFolderKind};
    let kind = match index {
        1 => KnownFolderKind::Home,
        2 => KnownFolderKind::Downloads,
        3 => KnownFolderKind::Documents,
        _ => return BrowseLocation::Home,
    };
    shell_files::win_shell::enumerate_known_folders()
        .into_iter()
        .find(|folder| folder.kind == kind && folder.path.is_dir())
        .map_or(BrowseLocation::Home, |folder| BrowseLocation::Local(folder.path))
}

/// Fallback directory for commands requiring a physical filesystem location.
#[must_use]
pub fn default_initial_directory() -> PathBuf {
    if let Some(dl) = shell_win32::known_user_dir("downloads")
        && dl.is_dir()
    {
        return dl;
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile);
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from(r"C:\")
}

/// Resolves the Win32 OLE drop effect for NanoFiles Drop Shelf vs main content pane.
#[must_use]
pub fn compute_drop_effect(
    keys: DropKeyState,
    allowed_effects: u32,
    over_shelf: bool,
) -> FilesDropEffect {
    let can_move = (allowed_effects & DROPEFFECT_MOVE_BIT) != 0;
    let can_copy = (allowed_effects & DROPEFFECT_COPY_BIT) != 0;
    if over_shelf {
        // Staging references must never tell a move-only source to delete its files.
        return if can_copy {
            FilesDropEffect::Copy
        } else if allowed_effects & DROPEFFECT_LINK_BIT != 0 {
            FilesDropEffect::Link
        } else {
            FilesDropEffect::None
        };
    }
    if keys.shift && !keys.ctrl && can_move {
        FilesDropEffect::OptimizedMove
    } else if can_copy {
        FilesDropEffect::Copy
    } else if can_move {
        FilesDropEffect::OptimizedMove
    } else {
        FilesDropEffect::None
    }
}

/// Converts persisted `NanoFilesNewItemTemplate` records into pure-UI `FilesNewTemplateItem` values.
#[must_use]
pub fn map_new_file_templates(templates: &[NanoFilesNewItemTemplate]) -> Vec<FilesNewTemplateItem> {
    templates
        .iter()
        .map(|t| FilesNewTemplateItem {
            label: t.label.clone(),
            extension: t.extension.clone(),
        })
        .collect()
}

/// Allocates a collision-free `Archive.zip` path inside `dir`.
pub(super) fn unique_archive_name(dir: &std::path::Path) -> PathBuf {
    let base = dir.join("Archive.zip");
    if !base.exists() {
        return base;
    }
    for n in 2..=999 {
        let candidate = dir.join(format!("Archive ({n}).zip"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join("Archive-new.zip")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_rejects_move_only_sources_and_accepts_link_only_sources() {
        let keys = DropKeyState {
            shift: true,
            ..DropKeyState::default()
        };
        assert_eq!(
            compute_drop_effect(keys, DROPEFFECT_MOVE_BIT, true),
            FilesDropEffect::None
        );
        assert_eq!(
            compute_drop_effect(keys, DROPEFFECT_LINK_BIT, true),
            FilesDropEffect::Link
        );
        assert_eq!(
            compute_drop_effect(keys, DROPEFFECT_COPY_BIT | DROPEFFECT_MOVE_BIT, true),
            FilesDropEffect::Copy
        );
    }
}
