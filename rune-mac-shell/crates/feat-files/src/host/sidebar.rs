//! Sidebar preferences and removable-drive actions initiated by the files window.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};

use nano_config::{NanoFilesPreferences, NanoFilesSidebarGroup};
use shell_files::VolumeKind;

use crate::ui::{
    FilesAction, FilesCustomSidebarGroup, FilesDialogState, FilesNavAction, FilesViewAction,
    NanoFilesState,
};

use super::controller::FilesWindowController;

pub(super) fn sync_sidebar(prefs: &NanoFilesPreferences, state: &mut NanoFilesState) {
    state.show_drop_shelf = prefs.show_drop_shelf;
    state.show_cloud = prefs.show_cloud;
    state.show_quick_access = prefs.show_quick_access;
    state.show_hidden_files = prefs.show_hidden_files;
    state.show_extensions = prefs.show_extensions;
    state.compact_rows = prefs.compact_rows;
    state.item_checkboxes = prefs.item_checkboxes;
    state.show_bookmarks_section = prefs.show_bookmarks_section;
    state.show_locations_section = prefs.show_locations_section;
    state.confirm_eject_disk = prefs.confirm_eject_disk;
    state.sidebar_on_right = prefs.sidebar_on_right;
    state.sidebar_collapsed = prefs.sidebar_collapsed;
    state.custom_sidebar_groups = prefs
        .custom_sidebar_groups
        .iter()
        .map(|group| FilesCustomSidebarGroup {
            id: group.id.clone(),
            title: group.title.clone(),
            paths: group.paths.clone(),
        })
        .collect();
    state.drop_bounds.retain_groups(&state.custom_sidebar_groups);
    if !state.show_drop_shelf {
        state.shelf_drag_hover = false;
        state.internal_drag = None;
    }
}

/// Count the bounded visit history. Break ties by the most recent visit.
pub(super) fn frequent_directories(visits: &[String]) -> Vec<String> {
    let mut counts = std::collections::HashMap::new();
    for (index, path) in visits.iter().enumerate() {
        if !Path::new(path).is_absolute() {
            continue;
        }
        let key = path.trim_end_matches(['/', '\\']).to_lowercase();
        counts.entry(key).or_insert((0usize, index)).0 += 1;
    }
    let mut ranked: Vec<_> = counts.into_values().collect();
    ranked.sort_unstable_by_key(|&(count, index)| (std::cmp::Reverse(count), index));
    ranked
        .into_iter()
        .take(5)
        .map(|(_, i)| visits[i].clone())
        .collect()
}

impl FilesWindowController {
    pub(super) fn save_visits(&mut self) {
        if let Some(visits) = self.bridge.snapshot_visits() {
            self.visits = visits;
        }
        if self.visits == self.prefs.recent_directories {
            return;
        }
        let visits = self.visits.clone();
        match self.bridge.commit_files_preferences(Box::new(move |prefs| {
            prefs.recent_directories = visits;
        })) {
            Ok(_) => {
                self.prefs.recent_directories.clone_from(&self.visits);
            }
            Err(error) => {
                eprintln!("[NanoFiles] Failed to save recent directories: {error}");
            }
        }
    }

    pub(super) fn handle_sidebar_action(
        &mut self,
        action: &FilesAction,
        state: &mut NanoFilesState,
        weak: &Weak<Mutex<Self>>,
    ) -> bool {
        match action {
            FilesAction::Nav(FilesNavAction::EjectDisk(path)) => {
                self.eject_disk(Path::new(path), weak);
                return true;
            }
            FilesAction::View(
                FilesViewAction::ToggleCloud
                | FilesViewAction::ToggleQuickAccess
                | FilesViewAction::ToggleHiddenFiles
                | FilesViewAction::ToggleExtensions
                | FilesViewAction::ToggleCheckboxes
                | FilesViewAction::ToggleCompactRows
                | FilesViewAction::ToggleShowDropShelf
                | FilesViewAction::ToggleShowBookmarks
                | FilesViewAction::ToggleShowLocations
                | FilesViewAction::ToggleConfirmEjectDisk
                | FilesViewAction::SetSidebarOnRight(_)
                | FilesViewAction::ToggleSidebarCollapsed,
            )
            | FilesAction::Nav(
                FilesNavAction::PinFolders { .. }
                | FilesNavAction::AddSidebarGroup(_)
                | FilesNavAction::CreatePinnedGroup { .. }
                | FilesNavAction::RemoveSidebarGroup(_)
                | FilesNavAction::AddCurrentFolderToGroup(_)
                | FilesNavAction::RemoveGroupPath { .. },
            ) => {}
            _ => return false,
        }

        let current: Option<PathBuf> = self.panes[self.active_pane]
            .current()
            .and_then(|tab| tab.location.local_path().map(Path::to_path_buf));
        let action_clone = action.clone();
        let current_clone = current.clone();
        if self.is_headless {
            update_sidebar(&mut self.prefs, &action_clone, current_clone.as_deref());
        } else {
            let saved = match self.bridge.commit_files_preferences(Box::new(move |prefs| {
                update_sidebar(prefs, &action_clone, current_clone.as_deref());
            })) {
                Ok((saved_prefs, changed)) => {
                    self.prefs = saved_prefs;
                    changed
                }
                Err(error) => {
                    eprintln!("[NanoFiles] Failed to save sidebar preferences: {error}");
                    self.prefs = self.bridge.files_preferences();
                    false
                }
            };
            if saved {
                self.bridge.broadcast_files_preferences(&self.prefs);
            }
            self.bridge.refresh_settings_window();
        }
        sync_sidebar(&self.prefs, state);
        if matches!(action, FilesAction::View(FilesViewAction::ToggleHiddenFiles)) {
            self.refresh_hidden_files();
        }
        if matches!(
            action,
            FilesAction::View(
                FilesViewAction::ToggleExtensions | FilesViewAction::ToggleHiddenFiles
            )
        ) {
            state.primary_pane = self.build_ui_pane();
        }
        true
    }

    fn eject_disk(&self, path: &Path, weak: &Weak<Mutex<Self>>) {
        if !self.volumes.iter().any(|v| {
            v.path == path && matches!(v.kind, VolumeKind::Removable | VolumeKind::Optical)
        }) {
            return;
        }
        let Some(sta) = self.sta_shell.clone() else {
            return;
        };
        let target = path.to_path_buf();
        let weak = weak.clone();
        let handle = self.handle.clone();
        let _ = std::thread::Builder::new()
            .name("nanofiles-eject".into())
            .spawn(move || {
                let result = sta.eject_disk(target.clone());
                handle.update(move |state, _| {
                    if let Some(ctrl) = weak.upgrade()
                        && let Ok(ctrl) = ctrl.lock()
                        && let Some(engine) = ctrl.engine.as_ref()
                    {
                        engine.refresh_volumes();
                        if result.is_err() && state.dialog == FilesDialogState::None {
                            state.dialog =
                                FilesDialogState::EjectFailed(target.to_string_lossy().into_owned());
                        }
                    }
                });
            });
    }
}

fn update_sidebar(prefs: &mut NanoFilesPreferences, action: &FilesAction, current: Option<&Path>) {
    let groups = &mut prefs.custom_sidebar_groups;
    match action {
        FilesAction::View(FilesViewAction::ToggleCloud) => prefs.show_cloud = !prefs.show_cloud,
        FilesAction::View(FilesViewAction::ToggleQuickAccess) => {
            prefs.show_quick_access = !prefs.show_quick_access
        }
        FilesAction::View(FilesViewAction::ToggleHiddenFiles) => {
            prefs.show_hidden_files = !prefs.show_hidden_files
        }
        FilesAction::View(FilesViewAction::ToggleExtensions) => {
            prefs.show_extensions = !prefs.show_extensions
        }
        FilesAction::View(FilesViewAction::ToggleCheckboxes) => {
            prefs.item_checkboxes = !prefs.item_checkboxes
        }
        FilesAction::View(FilesViewAction::ToggleCompactRows) => {
            prefs.compact_rows = !prefs.compact_rows
        }
        FilesAction::Nav(FilesNavAction::PinFolders { group, paths }) => {
            if let Some(target) = groups.iter_mut().find(|g| &g.id == group) {
                target.paths.extend(
                    paths
                        .iter()
                        .filter(|path| Path::new(path).is_absolute())
                        .cloned(),
                );
            }
        }
        FilesAction::View(FilesViewAction::ToggleShowDropShelf) => {
            prefs.show_drop_shelf = !prefs.show_drop_shelf
        }
        FilesAction::View(FilesViewAction::ToggleShowBookmarks) => {
            prefs.show_bookmarks_section = !prefs.show_bookmarks_section
        }
        FilesAction::View(FilesViewAction::ToggleShowLocations) => {
            prefs.show_locations_section = !prefs.show_locations_section
        }
        FilesAction::View(FilesViewAction::ToggleConfirmEjectDisk) => {
            prefs.confirm_eject_disk = !prefs.confirm_eject_disk
        }
        FilesAction::View(FilesViewAction::SetSidebarOnRight(right)) => {
            prefs.sidebar_on_right = *right
        }
        FilesAction::View(FilesViewAction::ToggleSidebarCollapsed) => {
            prefs.sidebar_collapsed = !prefs.sidebar_collapsed
        }
        FilesAction::Nav(
            FilesNavAction::AddSidebarGroup(name)
            | FilesNavAction::CreatePinnedGroup { name, .. },
        ) => {
            let id = (1..)
                .map(|i| format!("group-{i}"))
                .find(|id| groups.iter().all(|group| group.id != *id))
                .unwrap_or_else(|| "group-1".to_owned());
            groups.push(NanoFilesSidebarGroup {
                id,
                title: name.trim().to_owned(),
                paths: match action {
                    FilesAction::Nav(FilesNavAction::CreatePinnedGroup { paths, .. }) => {
                        paths.clone()
                    }
                    _ => Vec::new(),
                },
            });
        }
        FilesAction::Nav(FilesNavAction::RemoveSidebarGroup(id)) => {
            groups.retain(|g| &g.id != id)
        }
        FilesAction::Nav(FilesNavAction::AddCurrentFolderToGroup(id)) => {
            if let Some(group) = groups.iter_mut().find(|g| &g.id == id)
                && let Some(path) = current.filter(|p| p.is_absolute())
            {
                group.paths.push(path.to_string_lossy().into_owned());
            }
        }
        FilesAction::Nav(FilesNavAction::RemoveGroupPath { group, path }) => {
            if let Some(group) = groups.iter_mut().find(|g| &g.id == group) {
                group.paths.retain(|p| p != path);
            }
        }
        _ => return,
    }
    prefs.normalize();
}
