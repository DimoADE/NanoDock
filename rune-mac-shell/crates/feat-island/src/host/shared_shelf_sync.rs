//! Bidirectional DropShelf <-> NanoIsland synchronization bridge over Layer 2
//! [`nano_shell_api::SharedShelfHub`] (`OP-P2-03`).
//!
//! - Outbound (`NanoIsland` -> `SharedShelfHub`): pushes current `ShelfService` file list with
//!   `SharedShelfOrigin::NanoIsland` whenever NanoIsland adds, removes, or clears staged files.
//! - Inbound (`SharedShelfHub` -> `NanoIsland`): subscribes to snapshots whose
//!   `origin == SharedShelfOrigin::NanoFiles` and reconciles `ShelfService` without re-emitting
//!   back to the hub (strict zero-feedback-loop guard).

use std::cell::Cell;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use nano_shell_api::{
    SharedShelfHub, SharedShelfItem, SharedShelfOrigin, global_shared_shelf_hub,
};
use shell_island_core::{ShelfAction, ShelfFileEntry};
use shell_island_shelf::ShelfService;

use crate::plugins::ShelfPlugin;

pub(super) enum SharedShelfHubRef {
    Global,
    Custom(Arc<SharedShelfHub>),
}

impl SharedShelfHubRef {
    fn hub(&self) -> &SharedShelfHub {
        match self {
            Self::Global => global_shared_shelf_hub(),
            Self::Custom(arc) => arc.as_ref(),
        }
    }
}

thread_local! {
    static APPLYING_REMOTE: Cell<bool> = const { Cell::new(false) };
}

struct ApplyingRemoteGuard {
    prev: bool,
}

impl ApplyingRemoteGuard {
    fn enter() -> Option<Self> {
        APPLYING_REMOTE.with(|flag| {
            if Cell::get(flag) {
                None
            } else {
                let prev = flag.replace(true);
                Some(Self { prev })
            }
        })
    }

    fn is_active() -> bool {
        APPLYING_REMOTE.with(Cell::get)
    }
}

impl Drop for ApplyingRemoteGuard {
    fn drop(&mut self) {
        APPLYING_REMOTE.with(|flag| flag.set(self.prev));
    }
}

/// Active subscription bridging one [`ShelfService`] instance with a [`SharedShelfHub`].
/// Automatically unsubscribes on [`Drop`].
pub(super) struct SharedShelfSync {
    hub_ref: SharedShelfHubRef,
    token: u64,
}

impl SharedShelfSync {
    pub(super) fn attach(
        hub_ref: SharedShelfHubRef,
        shelf: Arc<ShelfService>,
        shelf_plugin: Arc<ShelfPlugin>,
        on_remote_sync: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let cb_shelf = Arc::clone(&shelf);
        let cb_plugin = Arc::clone(&shelf_plugin);
        let cb_notify = Arc::clone(&on_remote_sync);

        let token = hub_ref.hub().subscribe(Arc::new(move |snap| {
            if snap.origin != SharedShelfOrigin::NanoFiles {
                return;
            }
            let Some(_guard) = ApplyingRemoteGuard::enter() else {
                return;
            };
            if apply_shared_shelf_items(&cb_shelf, &snap.items) {
                let _ = cb_plugin.notify_changed();
                cb_notify();
            }
        }));

        // Initial hydration: pull any already-staged NanoFiles items without re-emitting.
        let initial = hub_ref.hub().snapshot();
        if initial.origin == SharedShelfOrigin::NanoFiles
            && !initial.items.is_empty()
            && let Some(_guard) = ApplyingRemoteGuard::enter()
            && apply_shared_shelf_items(&shelf, &initial.items)
        {
            let _ = shelf_plugin.notify_changed();
            on_remote_sync();
        }

        Self { hub_ref, token }
    }

    /// Publishes `shelf`'s staged files to the shared hub as [`SharedShelfOrigin::NanoIsland`],
    /// skipping publication only on the current thread if currently applying a remote
    /// [`SharedShelfOrigin::NanoFiles`] update.
    pub(super) fn publish_from_shelf(&self, shelf: &ShelfService) -> u64 {
        if ApplyingRemoteGuard::is_active() {
            return self.hub_ref.hub().snapshot().revision;
        }
        let items = shelf_entries_to_shared_items(&shelf.snapshot().files);
        self.hub_ref
            .hub()
            .replace_items(SharedShelfOrigin::NanoIsland, items)
    }
}

impl Drop for SharedShelfSync {
    fn drop(&mut self) {
        self.hub_ref.hub().unsubscribe(self.token);
    }
}

#[inline]
pub(super) fn is_shelf_files_mutation(action: &ShelfAction) -> bool {
    matches!(
        action,
        ShelfAction::AddFiles(_)
            | ShelfAction::RemoveFile(_)
            | ShelfAction::ClearFiles
            | ShelfAction::SyncToNanoFilesShelf
    )
}

pub(super) fn shelf_entries_to_shared_items(entries: &[ShelfFileEntry]) -> Vec<SharedShelfItem> {
    entries
        .iter()
        .map(|entry| SharedShelfItem {
            path: entry.path.clone(),
            name: entry.display_name.clone(),
            is_dir: entry.is_dir,
            size_bytes: (!entry.is_dir).then_some(entry.size_bytes),
        })
        .collect()
}

pub(super) fn paths_to_shared_shelf_items(paths: &[String]) -> Vec<SharedShelfItem> {
    paths
        .iter()
        .filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            let p = Path::new(trimmed);
            let meta = std::fs::metadata(p).ok();
            let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
            let size_bytes = meta.and_then(|m| (!m.is_dir()).then_some(m.len()));
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| trimmed.to_owned());
            Some(SharedShelfItem {
                path: trimmed.to_owned(),
                name,
                is_dir,
                size_bytes,
            })
        })
        .collect()
}

fn normalize_path_key(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Reconciles `shelf`'s staged file list to match `desired` without re-emitting to the hub.
/// Returns `true` when `shelf` was actually mutated.
pub(super) fn apply_shared_shelf_items(
    shelf: &ShelfService,
    desired: &[SharedShelfItem],
) -> bool {
    let mut desired_keys = HashSet::with_capacity(desired.len());
    let mut desired_paths = Vec::with_capacity(desired.len());
    for item in desired {
        let key = normalize_path_key(&item.path);
        if !key.is_empty() && desired_keys.insert(key) {
            desired_paths.push(item.path.trim().to_owned());
        }
    }

    let current_files = shelf.snapshot().files;
    let current_keys: HashSet<String> = current_files
        .iter()
        .map(|e| normalize_path_key(&e.path))
        .collect();

    if current_keys == desired_keys {
        return false;
    }

    if desired_paths.is_empty() {
        return shelf.clear_files() > 0;
    }

    let mut mutated = false;
    for existing in &current_files {
        if !desired_keys.contains(&normalize_path_key(&existing.path))
            && shelf.remove_file(&existing.id)
        {
            mutated = true;
        }
    }

    let to_add: Vec<String> = desired_paths
        .into_iter()
        .filter(|p| !current_keys.contains(&normalize_path_key(p)))
        .collect();
    if !to_add.is_empty() && shelf.add_files(to_add) > 0 {
        mutated = true;
    }
    mutated
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use nano_config::NanoIslandPreferences;
    use nano_shell_api::{SharedShelfHub, SharedShelfItem, SharedShelfOrigin};
    use shell_island_core::{IslandAction, ShelfAction};

    use crate::host::module_hub::IslandModuleHub;

    fn sample_item(path: &str, name: &str) -> SharedShelfItem {
        SharedShelfItem {
            path: path.to_owned(),
            name: name.to_owned(),
            is_dir: false,
            size_bytes: Some(128),
        }
    }

    fn build_enabled_headless_hub(shared: Arc<SharedShelfHub>) -> Arc<IslandModuleHub> {
        let hub = Arc::new(IslandModuleHub::new(true));
        let mut prefs = NanoIslandPreferences {
            enabled: true,
            enable_shelf: true,
            ..Default::default()
        };
        prefs.sync_derived_switches();
        hub.sync_preferences(&prefs);
        hub.attach_shared_shelf_hub(shared);
        hub
    }

    #[test]
    fn bidirectional_sync_between_nano_files_and_nano_island_with_zero_feedback_loop() {
        let shared = Arc::new(SharedShelfHub::new());
        let events = Arc::new(AtomicUsize::new(0));
        let events_cb = Arc::clone(&events);
        let probe_token = shared.subscribe(Arc::new(move |_| {
            events_cb.fetch_add(1, Ordering::AcqRel);
        }));

        let hub = build_enabled_headless_hub(Arc::clone(&shared));

        // 1. NanoFiles -> NanoIsland: pushing 2 items updates ShelfService without re-emitting.
        let rev1 = shared.replace_items(
            SharedShelfOrigin::NanoFiles,
            vec![
                sample_item(r"C:\Temp\alpha.txt", "alpha.txt"),
                sample_item(r"C:\Temp\beta.txt", "beta.txt"),
            ],
        );
        assert_eq!(rev1, 1);
        assert_eq!(events.load(Ordering::Acquire), 1, "must not bounce back to SharedShelfHub");
        let snap1 = hub.snapshot();
        assert_eq!(snap1.shelf.files.len(), 2);

        // 2. NanoIsland -> NanoFiles: adding a dropped file publishes origin == NanoIsland once.
        let added = hub.add_dropped_files(vec![r"C:\Temp\gamma.txt".to_owned()]);
        assert_eq!(added, 1);
        let shared_snap = shared.snapshot();
        assert_eq!(shared_snap.origin, SharedShelfOrigin::NanoIsland);
        assert_eq!(shared_snap.items.len(), 3);
        assert_eq!(shared_snap.revision, 2);
        assert_eq!(events.load(Ordering::Acquire), 2);

        // 3. NanoIsland removes one file -> SharedShelfHub reflects 2 items.
        assert!(hub.dispatch_action(IslandAction::Shelf(ShelfAction::RemoveFile(
            r"C:\Temp\alpha.txt".to_owned(),
        ))));
        let shared_after_rm = shared.snapshot();
        assert_eq!(shared_after_rm.origin, SharedShelfOrigin::NanoIsland);
        assert_eq!(shared_after_rm.items.len(), 2);
        assert_eq!(shared_after_rm.revision, 3);
        assert_eq!(events.load(Ordering::Acquire), 3);

        // 4. NanoFiles removes another file -> NanoIsland drops to 1 item with zero loop.
        let rev4 = shared.remove_path(SharedShelfOrigin::NanoFiles, r"C:\Temp\beta.txt");
        assert_eq!(rev4, 4);
        assert_eq!(events.load(Ordering::Acquire), 4);
        let snap4 = hub.snapshot();
        assert_eq!(snap4.shelf.files.len(), 1);
        assert_eq!(snap4.shelf.files[0].path, r"C:\Temp\gamma.txt");

        // 5. NanoIsland clears all files -> SharedShelfHub becomes empty.
        assert!(hub.dispatch_action(IslandAction::Shelf(ShelfAction::ClearFiles)));
        let shared_cleared = shared.snapshot();
        assert_eq!(shared_cleared.origin, SharedShelfOrigin::NanoIsland);
        assert!(shared_cleared.items.is_empty());
        assert_eq!(shared_cleared.revision, 5);
        assert_eq!(events.load(Ordering::Acquire), 5);

        // 6. Shutdown unsubscribes cleanly so subsequent NanoFiles updates do not mutate shelf.
        hub.shutdown();
        let rev6 = shared.push_items(
            SharedShelfOrigin::NanoFiles,
            vec![sample_item(r"C:\Temp\after_shutdown.txt", "after_shutdown.txt")],
        );
        assert_eq!(rev6, 6);
        assert!(hub.shelf_files_for_test().is_empty());

        shared.unsubscribe(probe_token);
    }

    #[test]
    fn initial_hydration_pulls_existing_nano_files_items_without_re_emitting() {
        let shared = Arc::new(SharedShelfHub::new());
        let rev = shared.replace_items(
            SharedShelfOrigin::NanoFiles,
            vec![sample_item(r"C:\Temp\preloaded.md", "preloaded.md")],
        );
        assert_eq!(rev, 1);

        let hub = build_enabled_headless_hub(Arc::clone(&shared));
        let snap = hub.snapshot();
        assert_eq!(snap.shelf.files.len(), 1);
        assert_eq!(snap.shelf.files[0].path, r"C:\Temp\preloaded.md");
        assert_eq!(
            shared.snapshot().revision,
            1,
            "initial hydration must not emit a redundant revision back to the hub"
        );
    }

    #[test]
    fn thread_local_applying_remote_guard_does_not_suppress_other_threads() {
        let shared = Arc::new(SharedShelfHub::new());
        let hub = build_enabled_headless_hub(Arc::clone(&shared));

        let _guard = super::ApplyingRemoteGuard::enter().expect("enter TLS guard on main thread");
        assert!(super::ApplyingRemoteGuard::is_active());
        // Same-thread re-entry is suppressed.
        assert!(super::ApplyingRemoteGuard::enter().is_none());

        // Another thread performing a local NanoIsland edit MUST still publish to the hub.
        let hub_other = Arc::clone(&hub);
        let handle = std::thread::spawn(move || {
            assert!(!super::ApplyingRemoteGuard::is_active());
            hub_other.add_dropped_files(vec![r"C:\Temp\cross_thread.txt".to_owned()])
        });
        assert_eq!(handle.join().expect("cross-thread edit"), 1);
        let snap = shared.snapshot();
        assert_eq!(snap.origin, SharedShelfOrigin::NanoIsland);
        assert_eq!(snap.items.len(), 1);
        assert_eq!(snap.items[0].path, r"C:\Temp\cross_thread.txt");
    }
}
