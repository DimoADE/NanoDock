//! Sidebar preferences and removable-drive actions initiated by the files window.

use std::path::Path;
use std::sync::{Arc, Mutex, Weak};

use shell_files::VolumeKind;
use shell_ui::files::{FilesAction, FilesCustomSidebarGroup, FilesDialogState, NanoFilesState};
use shell_win32::{NanoFilesPreferences, NanoFilesSidebarGroup};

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
    state.custom_sidebar_groups = prefs.custom_sidebar_groups.iter().map(|group| {
        FilesCustomSidebarGroup {
            id: group.id.clone(),
            title: group.title.clone(),
            paths: group.paths.clone(),
        }
    }).collect();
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
        if !Path::new(path).is_absolute() { continue; }
        let key = path.trim_end_matches(['/', '\\']).to_lowercase();
        counts.entry(key).or_insert((0usize, index)).0 += 1;
    }
    let mut ranked: Vec<_> = counts.into_values().collect();
    ranked.sort_unstable_by_key(|&(count, index)| (std::cmp::Reverse(count), index));
    ranked.into_iter().take(5).map(|(_, i)| visits[i].clone()).collect()
}

impl FilesWindowController {
    pub(super) fn save_visits(&mut self) {
        let Some(runtime) = self.runtime.upgrade() else { return };
        if let Some(visits) = runtime.files_visits.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            self.visits.clone_from(visits);
        }
        if self.visits == self.prefs.recent_directories { return; }
        let mut store = runtime.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = store.settings().clone();
        cfg.preferences.files.recent_directories.clone_from(&self.visits);
        let result = store.update(cfg);
        drop(store);
        if let Err(error) = result {
            eprintln!("[NanoFiles] Failed to save recent directories: {error}");
        } else {
            self.prefs.recent_directories.clone_from(&self.visits);
            runtime.record_self_settings_write();
        }
    }

    pub(super) fn handle_sidebar_action(
        &mut self,
        action: &FilesAction,
        state: &mut NanoFilesState,
        weak: &Weak<Mutex<Self>>,
    ) -> bool {
        match action {
            FilesAction::EjectDisk(path) => {
                self.eject_disk(Path::new(path), weak);
                return true;
            }
            FilesAction::ToggleCloud | FilesAction::ToggleQuickAccess | FilesAction::ToggleHiddenFiles
            | FilesAction::ToggleExtensions | FilesAction::ToggleCheckboxes
            | FilesAction::ToggleCompactRows | FilesAction::PinFolders { .. }
            | FilesAction::ToggleShowDropShelf | FilesAction::ToggleShowBookmarks
            | FilesAction::ToggleShowLocations | FilesAction::ToggleConfirmEjectDisk
            | FilesAction::SetSidebarOnRight(_) | FilesAction::ToggleSidebarCollapsed
            | FilesAction::AddSidebarGroup(_)
            | FilesAction::CreatePinnedGroup { .. }
            | FilesAction::RemoveSidebarGroup(_) | FilesAction::AddCurrentFolderToGroup(_)
            | FilesAction::RemoveGroupPath { .. } => {}
            _ => return false,
        }

        let current = self.panes[self.active_pane].current().and_then(|tab| tab.location.local_path());
        if let Some(runtime) = self.runtime.upgrade() {
            let mut store = runtime.settings_store.lock().unwrap_or_else(|e| e.into_inner());
            let mut cfg = store.settings().clone();
            update_sidebar(&mut cfg.preferences.files, action, current);
            let saved = cfg != *store.settings() && store.update(cfg).map_err(|error| {
                eprintln!("[NanoFiles] Failed to save sidebar preferences: {error}");
            }).is_ok();
            self.prefs = store.settings().preferences.files.clone();
            drop(store);
            if saved {
                runtime.record_self_settings_write();
            }
            if saved {
                let weak = Arc::downgrade(&runtime);
                runtime.menubar_handle.update_if(move |_, _| {
                    if let Some(runtime) = weak.upgrade()
                        && let Some(sync) = std::sync::OnceLock::get(&runtime.files_prefs_sync_cb)
                    {
                        sync(&runtime.files_preferences());
                    }
                    false
                });
            }
            runtime.refresh_settings_window();
        } else {
            update_sidebar(&mut self.prefs, action, current);
        }
        sync_sidebar(&self.prefs, state);
        if matches!(action, FilesAction::ToggleHiddenFiles) {
            self.refresh_hidden_files();
        }
        if matches!(action, FilesAction::ToggleExtensions | FilesAction::ToggleHiddenFiles) {
            state.primary_pane = self.build_ui_pane();
        }
        true
    }

    fn eject_disk(&self, path: &Path, weak: &Weak<Mutex<Self>>) {
        if !self.volumes.iter().any(|v| v.path == path &&
            matches!(v.kind, VolumeKind::Removable | VolumeKind::Optical)) {
            return;
        }
        let Some(sta) = self.sta_shell.clone() else { return };
        let target = path.to_path_buf();
        let weak = weak.clone();
        let handle = self.handle.clone();
        let _ = std::thread::Builder::new().name("nanofiles-eject".into()).spawn(move || {
            let result = sta.eject_disk(target.clone());
            handle.update(move |state, _| {
                if let Some(ctrl) = weak.upgrade()
                    && let Ok(ctrl) = ctrl.lock()
                    && let Some(engine) = ctrl.engine.as_ref()
                {
                    engine.refresh_volumes();
                    if result.is_err() && state.dialog == FilesDialogState::None {
                        state.dialog = FilesDialogState::EjectFailed(target.to_string_lossy().into_owned());
                    }
                }
            });
        });
    }
}

fn update_sidebar(prefs: &mut NanoFilesPreferences, action: &FilesAction, current: Option<&Path>) {
    let groups = &mut prefs.custom_sidebar_groups;
    match action {
        FilesAction::ToggleCloud => prefs.show_cloud = !prefs.show_cloud,
        FilesAction::ToggleQuickAccess => prefs.show_quick_access = !prefs.show_quick_access,
        FilesAction::ToggleHiddenFiles => prefs.show_hidden_files = !prefs.show_hidden_files,
        FilesAction::ToggleExtensions => prefs.show_extensions = !prefs.show_extensions,
        FilesAction::ToggleCheckboxes => prefs.item_checkboxes = !prefs.item_checkboxes,
        FilesAction::ToggleCompactRows => prefs.compact_rows = !prefs.compact_rows,
        FilesAction::PinFolders { group, paths } => {
            if let Some(target) = groups.iter_mut().find(|g| &g.id == group) {
                target.paths.extend(paths.iter().filter(|path| Path::new(path).is_absolute()).cloned());
            }
        }
        FilesAction::ToggleShowDropShelf => prefs.show_drop_shelf = !prefs.show_drop_shelf,
        FilesAction::ToggleShowBookmarks => prefs.show_bookmarks_section = !prefs.show_bookmarks_section,
        FilesAction::ToggleShowLocations => prefs.show_locations_section = !prefs.show_locations_section,
        FilesAction::ToggleConfirmEjectDisk => prefs.confirm_eject_disk = !prefs.confirm_eject_disk,
        FilesAction::SetSidebarOnRight(right) => prefs.sidebar_on_right = *right,
        FilesAction::ToggleSidebarCollapsed => prefs.sidebar_collapsed = !prefs.sidebar_collapsed,
        FilesAction::AddSidebarGroup(name) | FilesAction::CreatePinnedGroup { name, .. } => {
            let id = (1..).map(|i| format!("group-{i}"))
                .find(|id| groups.iter().all(|group| group.id != *id)).unwrap();
            groups.push(NanoFilesSidebarGroup {
                id,
                title: name.trim().to_owned(),
                paths: match action {
                    FilesAction::CreatePinnedGroup { paths, .. } => paths.clone(),
                    _ => Vec::new(),
                },
            });
        }
        FilesAction::RemoveSidebarGroup(id) => groups.retain(|g| &g.id != id),
        FilesAction::AddCurrentFolderToGroup(id) => {
            if let Some(group) = groups.iter_mut().find(|g| &g.id == id)
                && let Some(path) = current.filter(|p| p.is_absolute())
            {
                group.paths.push(path.to_string_lossy().into_owned());
            }
        }
        FilesAction::RemoveGroupPath { group, path } => {
            if let Some(group) = groups.iter_mut().find(|g| &g.id == group) {
                group.paths.retain(|p| p != path);
            }
        }
        _ => return,
    }
    prefs.normalize();
}
