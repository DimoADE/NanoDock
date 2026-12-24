use crate::state::ShellRuntime;
use Label::*;
use shell_ui::settings_window::{Change, Control, Label};
use shell_win32::{
    DOCK_ICON_SIZE, PinStore,
    drop_target::{DroppedPin, resolve_dropped_pin},
    load_custom_icon_from_path, pick_icon_file,
};

impl ShellRuntime {
    pub(super) fn append_dock_preferences(&self, rows: &mut Vec<(Label, Control)>) {
        let pins = self
            .stores.pin_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pins()
            .to_vec();
        let mut append = |id: String, title: String, mut actions: Vec<Label>| {
            actions.push(ChangeIcon);
            if self.has_custom_icon_override(&id) {
                actions.push(RestoreIcon);
            }
            rows.push((DockItems, Control::DockApp { id, title, actions }));
        };
        for (i, pin) in pins.iter().enumerate() {
            let mut actions = Vec::new();
            if i > 0 {
                actions.push(MoveUp);
            }
            if i + 1 < pins.len() {
                actions.push(MoveDown);
            }
            if !shell_ui::is_virtual_apps_launcher_id(&pin.app_id) {
                actions.push(Remove);
            }
            append(pin.app_id.clone(), pin.title.clone(), actions);
        }
        let running = self
            .dock_entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|e| e.is_running && !e.is_pinned && !e.app_id.starts_with("rune:"))
            .map(|e| {
                (
                    e.app_id.clone(),
                    e.title.clone(),
                    e.launch_path.is_some() || e.exe_path.is_some(),
                )
            })
            .collect::<Vec<_>>();
        for (id, title, launchable) in running {
            append(id, title, if launchable { vec![Keep] } else { vec![] });
        }
        for (id, label) in [("rune:downloads", Downloads), ("rune:trash", Trash)] {
            append(
                id.to_owned(),
                label.text(self.locale()).to_owned(),
                Vec::new(),
            );
        }
    }

    pub(super) fn edit_dock_preference(&self, change: Change) -> Result<(), String> {
        let failed = || Failed.text(self.locale()).to_owned();
        match change {
            Change::DockAction(id, action @ (ChangeIcon | RestoreIcon)) => {
                let saved = if action == ChangeIcon {
                    let Some(path) = pick_icon_file(0) else {
                        return Ok(());
                    };
                    load_custom_icon_from_path(&path, DOCK_ICON_SIZE).map_err(|e| e.to_string())?;
                    self.apply_custom_icon_override(&id, path)
                } else {
                    self.reset_custom_icon_override(&id)
                };
                if !saved {
                    return Err(failed());
                }
                if matches!(id.as_str(), "rune:trash" | "rune:downloads") {
                    let overrides = self
                        .stores.icon_override_store
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    self.icon_store.set_utility_icons(&overrides);
                    let downloads = self.build_current_downloads_stack_view();
                    let status = *self
                        .telemetry.last_recycle_status
                        .read()
                        .unwrap_or_else(|e| e.into_inner());
                    let trash = self
                        .icon_store
                        .build_recycle_bin_view(status, self.locale());
                    self.windows.dock_handle.update(move |s, _| {
                        s.set_downloads_stack(downloads);
                        s.set_recycle_bin(trash);
                    });
                    self.wake_dock_surface();
                }
            }
            Change::DockAction(id, Remove) if id.starts_with("rune:stack:") => {
                self.edit_stack_action(&format!("remove:{}", &id["rune:stack:".len()..]));
            }
            Change::DockAction(id, Keep) => {
                if !self.pin_dock_app_from_drag(&id, usize::MAX) {
                    return Err(failed());
                }
            }
            other => {
                // Resolve COM shortcuts and native dialogs outside the pin lock.
                let additions = match other {
                    Change::Command(AddApp) => {
                        let Some(path) = shell_win32::icons::pick_application_file(0) else {
                            return Ok(());
                        };
                        let Some(DroppedPin::App(app)) = resolve_dropped_pin(&path) else {
                            return Err(failed());
                        };
                        vec![app]
                    }
                    Change::Command(ImportTaskbar) => PinStore::taskbar_pinned_apps(),
                    Change::Command(ImportDesktop) => PinStore::desktop_apps(),
                    _ => Vec::new(),
                };
                let mut store = self.stores.pin_store.lock().unwrap_or_else(|e| e.into_inner());
                let changed = match other {
                    Change::DockAction(id, Remove) => store.unpin_app(&id),
                    Change::DockAction(id, direction @ (MoveUp | MoveDown)) => {
                        let Some(index) = store.pins().iter().position(|p| p.app_id == id) else {
                            return Ok(());
                        };
                        let to = if direction == MoveUp {
                            index.saturating_sub(1)
                        } else {
                            (index + 1).min(store.pins().len() - 1)
                        };
                        store.move_pin(index, to)
                    }
                    _ => store.import_desktop_apps(additions),
                }
                .map_err(|err| err.to_string())?;
                drop(store);
                if changed {
                    self.prune_recents_matching_pins();
                    self.sync_raw_apps_from_pins();
                    self.rebuild_and_push_dock_items();
                    self.request_tracker_refresh(true);
                }
            }
        }
        self.refresh_settings_window();
        Ok(())
    }

    /// Rebuilds the persisted Dock pin list when the user switches "显示应用图标来源" (`dock_source`),
    /// keeping the `rune:apps` Launchpad tile synchronized and refreshing both Dock and Launchpad.
    pub(super) fn rebuild_dock_pins_for_source(
        &self,
        dock_source: u32,
        show_apps_launcher: bool,
    ) -> Result<(), String> {
        let seeded = PinStore::seed_for_source(dock_source);
        let mut store = self.stores.pin_store.lock().unwrap_or_else(|e| e.into_inner());
        let replaced = store
            .replace_pins(seeded)
            .map_err(|err| err.to_string())?;
        let synced_launcher = crate::state::sync_apps_launcher_pin(
            &mut store,
            show_apps_launcher,
            self.locale(),
        );
        drop(store);
        if replaced || synced_launcher {
            self.prune_recents_matching_pins();
            self.sync_raw_apps_from_pins();
            self.rebuild_and_push_dock_items();
            self.request_tracker_refresh(true);
            self.refresh_apps_launcher();
        }
        self.refresh_settings_window();
        Ok(())
    }
}
