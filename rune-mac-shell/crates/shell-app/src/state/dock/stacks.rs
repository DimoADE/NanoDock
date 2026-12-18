use std::path::{Path, PathBuf};
use std::sync::Arc;

use shell_win32::DockAppEntry;
use shell_win32::dock_store::{FolderStackSettings, StackSort, StackView};
use shell_win32::drop_target::{DroppedPin, resolve_dropped_pin};
use crate::state::ShellRuntime;

impl ShellRuntime {
    pub fn stack_settings(&self, path: &str) -> Option<FolderStackSettings> {
        let store = self.settings_store.lock().ok()?;
        store.settings().folder_stacks.iter().find(|item| item.path == path).cloned()
    }

    fn edit_stacks(&self, edit: impl FnOnce(&mut Vec<FolderStackSettings>)) -> bool {
        let mut store = self.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let before = store.settings().clone();
        let mut next = before.clone();
        edit(&mut next.folder_stacks);
        let next = next.normalized();
        if next == before { return false; }
        if self.is_headless {
            *store.settings_mut() = next;
        } else if let Err(err) = store.update(next) {
            *store.settings_mut() = before;
            eprintln!("[shell-app] could not persist folder stacks: {err}");
            return false;
        }
        drop(store);
        self.record_self_settings_write();
        true
    }

    pub fn edit_stack_action(&self, action: &str) {
        let Some((command, path)) = action.split_once(':') else { return };
        let changed = self.edit_stacks(|stacks| {
            let Some(index) = stacks.iter().position(|s| s.path == path) else { return };
            match command {
                "remove" => { stacks.remove(index); }
                "list" => stacks[index].view = StackView::List,
                "grid" => stacks[index].view = StackView::Grid,
                "fan" => stacks[index].view = StackView::Fan,
                "name" => stacks[index].sort = StackSort::Name,
                "modified" => stacks[index].sort = StackSort::Modified,
                "added" => stacks[index].sort = StackSort::Added,
                _ => (),
            }
        });
        if changed { self.rebuild_and_push_dock_items(); }
    }

    pub fn pin_external_files(self: &Arc<Self>, files: Vec<PathBuf>, mut index: usize) {
        let rt = Arc::clone(self);
        crate::os_services::thread_pool::submit_mta(move || {
            let mut folders = Vec::new();
            let mut pinned = false;
            for path in files {
                match resolve_dropped_pin(&path) {
                    Some(DroppedPin::App(pin)) => {
                        let mut store = rt.pin_store.lock().unwrap_or_else(|e| e.into_inner());
                        match store.pin_app_at(pin, index) {
                            Ok(true) => {
                                index = index.saturating_add(1);
                                pinned = true;
                            }
                            Ok(false) => (),
                            Err(err) => eprintln!("[shell-app] failed to pin external app: {err}"),
                        }
                    }
                    Some(DroppedPin::Folder(dir)) => folders.push(FolderStackSettings {
                        path: dir.to_string_lossy().into_owned(),
                        view: StackView::List,
                        sort: StackSort::Modified,
                    }),
                    None => (),
                }
            }
            let added = !folders.is_empty() && rt.edit_stacks(|stacks| stacks.extend(folders));
            if pinned {
                rt.prune_recents_matching_pins();
                rt.sync_raw_apps_from_pins();
                rt.request_tracker_refresh(true);
            }
            if pinned || added { rt.rebuild_and_push_dock_items(); }
        });
    }

    pub(super) fn apply_dock_filters(&self, entries: &mut Vec<DockAppEntry>, ids: &mut Vec<String>) {
        let store = self.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let settings = store.settings();
        if !settings.excluded_processes.is_empty() {
            entries.retain(|entry| entry.is_pinned || !entry.exe_path.as_deref().is_some_and(|path|
                shell_win32::window_tracker::dock_status::excluded_process(path, &settings.excluded_processes)));
            ids.retain(|id| entries.iter().any(|e| e.app_id == *id));
        }
        let prefs=&settings.preferences;
        entries.retain(|entry| {
            (prefs.show_running || entry.is_pinned || entry.app_id.starts_with("rune:"))
                && !entry.exe_path.as_deref().or(entry.launch_path.as_deref()).is_some_and(|path|
                    shell_win32::window_tracker::dock_status::excluded_process(path, &prefs.dock_block))
        });
        ids.retain(|id| entries.iter().any(|e|e.app_id==*id));
        if settings.dock_separate_minimized {
            self.append_minimized_and_closed_windows(entries, prefs.group_minimized);
        }
        for stack in &settings.folder_stacks {
            let path = Path::new(&stack.path);
            entries.push(DockAppEntry {
                app_id: format!("rune:stack:{}", stack.path),
                title: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
                launch_path: Some(path.to_owned()),
                exe_path: None,
                hwnds: vec![],
                windows: vec![],
                is_pinned: false,
                is_running: false,
                is_active: false,
                is_flashing: false,
                unread_count: 0,
                first_seen_seq: 0,
            });
        }
    }
}
