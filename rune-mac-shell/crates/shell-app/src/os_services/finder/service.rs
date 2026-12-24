use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};
use std::thread;

use shell_ui::{PopoverContent, PopoverMenuItem, menubar::StatusCapsules};
use shell_win32::global_menu::{MenuEntry, MenuReader};

use super::{
    MtaComGuard, ShellRuntime,
    ime::ImeLiveSnapshot,
    status::Options,
};

#[derive(Default)]
pub(crate) struct FinderServices {
    menu_tx: OnceLock<mpsc::Sender<Request>>,
    sample_tx: OnceLock<mpsc::Sender<Options>>,
    menu: Mutex<MenuState>,
    pub(super) status: Mutex<StatusCapsules>,
    pub(super) ime_snapshot: Mutex<ImeLiveSnapshot>,
}

#[derive(Default)]
struct MenuState {
    enabled: bool,
    hwnd: isize,
    revision: u64,
    items: Vec<MenuEntry>,
}

enum Request {
    Read {
        hwnd: isize,
        revision: u64,
    },
    Invoke {
        hwnd: isize,
        revision: u64,
        action: usize,
    },
}

fn menu_worker(runtime: Weak<ShellRuntime>, rx: mpsc::Receiver<Request>) {
    let _com = MtaComGuard::enter();
    let mut reader = MenuReader::default();
    while let Ok(request) = rx.recv() {
        let Some(runtime) = runtime.upgrade() else {
            break;
        };
        let (hwnd, revision) = match request {
            Request::Read { hwnd, revision } | Request::Invoke { hwnd, revision, .. } => {
                (hwnd, revision)
            }
        };
        {
            let menu = runtime
                .finder
                .menu
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !menu.enabled || menu.hwnd != hwnd || menu.revision != revision {
                continue;
            }
        }
        if let Request::Invoke { action, .. } = request {
            reader.invoke(hwnd, action);
        }
        let entries = reader.read(hwnd);
        let target_still_foreground = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize == hwnd
        };
        let mut menu = runtime
            .finder
            .menu
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if menu.enabled && menu.hwnd == hwnd && menu.revision == revision {
            if entries.is_empty() && !target_still_foreground {
                // Target window was not foreground during read (e.g. NanoDock Settings held focus
                // when the user toggled "Application menus"). Clear `menu.hwnd` so focusing that
                // window again immediately triggers a fresh read.
                menu.hwnd = 0;
            }
            menu.items = entries;
            menu.revision = menu.revision.wrapping_add(1);
            runtime.publish_application_labels(menu);
        }
    }
}

impl ShellRuntime {
    pub(crate) fn start_finder_services(self: &Arc<Self>) {
        if self.is_headless {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let weak = Arc::downgrade(self);
        if self.finder.menu_tx.set(tx).is_ok() {
            let _ = thread::Builder::new()
                .name("foreground-menu".into())
                .spawn(move || menu_worker(weak, rx));
        }
        let (tx, rx) = mpsc::channel();
        let weak = Arc::downgrade(self);
        if self.finder.sample_tx.set(tx).is_ok() {
            let _ = thread::Builder::new()
                .name("menubar-status".into())
                .spawn(move || super::status::worker(weak, rx));
        }
        self.refresh_finder_services();
    }

    pub(crate) fn refresh_finder_services(&self) {
        let (enabled, options) = {
            let settings = self
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            (
                settings.settings().global_menu,
                Options::from(settings.settings()),
            )
        };
        if let Some(tx) = OnceLock::get(&self.finder.sample_tx) {
            let _ = tx.send(options);
        }
        let mut menu = self.finder.menu.lock().unwrap_or_else(|e| e.into_inner());
        if menu.enabled != enabled {
            menu.enabled = enabled;
            menu.hwnd = 0;
            menu.revision = menu.revision.wrapping_add(1);
            menu.items.clear();
            self.publish_application_labels(menu);
        } else {
            drop(menu);
        }
        if enabled {
            self.update_application_menu(self.active_foreground_target_hwnd().unwrap_or_default());
        }
    }

    pub(crate) fn cached_ime_snapshot(&self) -> ImeLiveSnapshot {
        self.finder
            .ime_snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn publish_ime_snapshot(&self, snap: ImeLiveSnapshot) {
        let capsule = snap.capsule_label.clone();
        {
            let mut guard = self
                .finder
                .ime_snapshot
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = snap;
        }
        let show_ime = self
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .show_ime;
        if !show_ime {
            return;
        }
        let updated = {
            let mut status = self
                .finder
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if status.ime == capsule {
                None
            } else {
                status.ime = capsule;
                Some(status.clone())
            }
        };
        if let Some(current) = updated {
            self.broadcast_to_all_menubars_if(move |state| {
                if state.status_capsules == current {
                    false
                } else {
                    state.status_capsules.clone_from(&current);
                    true
                }
            });
            self.wake_all_menubar_surfaces();
        }
    }

    pub(crate) fn finder_snapshot(&self) -> (u64, Vec<String>, StatusCapsules) {
        let menu = self.finder.menu.lock().unwrap_or_else(|e| e.into_inner());
        let status = self.finder.status.lock().unwrap_or_else(|e| e.into_inner());
        (
            menu.revision,
            menu.items.iter().map(|item| item.label.clone()).collect(),
            status.clone(),
        )
    }

    pub(crate) fn update_application_menu(&self, hwnd: isize) {
        let Some(tx) = OnceLock::get(&self.finder.menu_tx) else {
            return;
        };
        let mut menu = self.finder.menu.lock().unwrap_or_else(|e| e.into_inner());
        if !menu.enabled || menu.hwnd == hwnd {
            return;
        }
        menu.hwnd = hwnd;
        menu.revision = menu.revision.wrapping_add(1);
        if hwnd != 0 {
            let _ = tx.send(Request::Read {
                hwnd,
                revision: menu.revision,
            });
        }
        menu.items.clear();
        self.publish_application_labels(menu);
    }

    fn publish_application_labels(&self, menu: std::sync::MutexGuard<'_, MenuState>) {
        let revision = menu.revision;
        let labels: Vec<_> = menu.items.iter().map(|item| item.label.clone()).collect();
        drop(menu);
        self.broadcast_to_all_menubars_if(move |state| {
            if revision < state.application_menu_revision {
                return false;
            }
            state.application_menu_revision = revision;
            if state.application_menus == labels {
                return false;
            }
            state.application_menus.clone_from(&labels);
            true
        });
        self.wake_all_menubar_surfaces();
    }

    pub(crate) fn application_menu(&self, index: usize, overflow: bool) -> PopoverContent {
        let menu = self.finder.menu.lock().unwrap_or_else(|e| e.into_inner());
        let visible = match menu.items.get(index) {
            Some(_) if overflow => &menu.items[index..],
            Some(item) if !item.children.is_empty() => &item.children[..],
            Some(item) => std::slice::from_ref(item),
            None => &[],
        };
        let items = popover_items(visible, menu.revision, "root");
        PopoverContent::Menu { title: None, items }
    }

    pub(crate) fn invoke_application_menu(&self, command: &str) {
        let Some(tx) = OnceLock::get(&self.finder.menu_tx) else {
            return;
        };
        let Some((revision, action)) = command.split_once(':') else {
            return;
        };
        let (Ok(revision), Ok(action)) = (revision.parse::<u64>(), action.parse::<usize>()) else {
            return;
        };
        let menu = self.finder.menu.lock().unwrap_or_else(|e| e.into_inner());
        if menu.enabled && menu.revision == revision {
            let _ = tx.send(Request::Invoke {
                hwnd: menu.hwnd,
                revision,
                action,
            });
        }
    }
}

fn popover_items(entries: &[MenuEntry], revision: u64, path: &str) -> Vec<PopoverMenuItem> {
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            if entry.separator {
                return PopoverMenuItem::Separator;
            }
            if !entry.children.is_empty() {
                let id = format!("{path}-{index}");
                let items = popover_items(&entry.children, revision, &id);
                return PopoverMenuItem::submenu(id, entry.label.clone(), items)
                    .enabled(entry.enabled);
            }
            let action = entry.action.map_or_else(
                || format!("disabled-{path}-{index}"),
                |id| format!("foreground-menu:{revision}:{id}"),
            );
            let mut item = PopoverMenuItem::action(action, entry.label.clone())
                .enabled(entry.enabled && entry.action.is_some())
                .checked(entry.checked);
            if let Some(shortcut) = &entry.shortcut {
                item = item.shortcut(shortcut);
            }
            item
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_actions_are_revision_bound_and_preserve_disabled_items() {
        let entries = [
            MenuEntry {
                label: "Save".into(),
                enabled: true,
                checked: true,
                action: Some(9),
                ..Default::default()
            },
            MenuEntry {
                label: "Print".into(),
                ..Default::default()
            },
        ];
        let items = popover_items(&entries, 7, "root");
        assert_eq!(items[0].effective_id(false), Some("foreground-menu:7:9"));
        assert!(matches!(
            items[1],
            PopoverMenuItem::Action { enabled: false, .. }
        ));
    }
}
