//! `FilesEngine` VFS orchestration: remote connections (`FS-P2-01`), MTP/WPD portable devices
//! (`FS-P2-02`), encrypted archive unlock & atomic in-place edits (`FS-P1-03`), symlink helpers
//! (`FS-P1-04`), adaptive zero-CLI VCS scanning (`FS-P2-03`), and cross-directory color tags
//! (`FS-P2-04`).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use crate::archive::{
    add_paths_to_archive, delete_archive_entries, rename_archive_entry, set_archive_password,
};
use crate::fs_listing::{is_network_path, list_directory};
use crate::model::{
    ArchiveUri, BrowseLocation, FileEntry, FileTagDef, FilterSpec, RemoteConnectionProfile,
    SortSpec, TransferKind, TransferProgress,
};
use crate::ops::CancelToken;
use crate::portable::portable_devices_to_volumes;
use crate::remote::{RemoteCredentialStore, RemoteSecret};
use crate::tags::{TagStore, default_tag_defs};
use crate::vcs::{
    VcsThrottle, find_git_repo, find_svn_root, is_unsafe_vcs_path, query_directory_vcs_status,
};
use crate::win_shell::net_probe::invalidate_host;
use crate::win_shell::{create_symlink, read_reparse_target};

use super::engine::{FilesEngine, emit};
use super::events::{FilesEvent, FilesWakeCallback};

impl FilesEngine {
    /// Installs a host-provided remote credential store (e.g. DPAPI / Windows Credential Manager).
    pub fn set_remote_credential_store(&mut self, store: Arc<dyn RemoteCredentialStore>) {
        if let Ok(mut guard) = self.remote_credentials.lock() {
            *guard = store;
        }
    }

    /// Invalidates the SMB negative cache for `host` so the next navigation probes fresh (`FS-P0-03`).
    pub fn retry_offline_host(&mut self, host: &str) {
        invalidate_host(host);
    }

    /// Stores the session password for `uri.archive_path` and immediately re-navigates to `uri`
    /// (`FS-P1-03`). Returns the assigned directory generation.
    pub fn unlock_archive(
        &mut self,
        uri: ArchiveUri,
        password: String,
        sort: SortSpec,
        filter: FilterSpec,
    ) -> u64 {
        set_archive_password(&uri.archive_path, password);
        self.navigate(BrowseLocation::Archive(uri), sort, filter)
    }

    /// Atomically adds `local_paths` into `inner_dir` inside `archive_path` on the background
    /// worker pool, emitting `TransferUpdated` (and `ActionError` on failure).
    pub fn add_paths_to_archive_async(
        &mut self,
        archive_path: PathBuf,
        inner_dir: String,
        local_paths: Vec<PathBuf>,
    ) -> u64 {
        let total = local_paths.len().max(1);
        self.spawn_archive_edit_task(
            archive_path,
            total,
            "add_paths_to_archive",
            move |arch, cancel| add_paths_to_archive(arch, &inner_dir, &local_paths, cancel),
        )
    }

    /// Atomically deletes `inner_paths` inside `archive_path` on the background worker pool,
    /// emitting `TransferUpdated` (and `ActionError` on failure).
    pub fn delete_archive_entries_async(
        &mut self,
        archive_path: PathBuf,
        inner_paths: Vec<String>,
    ) -> u64 {
        let total = inner_paths.len().max(1);
        self.spawn_archive_edit_task(
            archive_path,
            total,
            "delete_archive_entries",
            move |arch, cancel| delete_archive_entries(arch, &inner_paths, cancel),
        )
    }

    /// Atomically renames `old_inner` to `new_inner` inside `archive_path` on the background
    /// worker pool, emitting `TransferUpdated` (and `ActionError` on failure).
    pub fn rename_archive_entry_async(
        &mut self,
        archive_path: PathBuf,
        old_inner: String,
        new_inner: String,
    ) -> u64 {
        self.spawn_archive_edit_task(
            archive_path,
            1,
            "rename_archive_entry",
            move |arch, cancel| rename_archive_entry(arch, &old_inner, &new_inner, cancel),
        )
    }

    /// Resolves the target path of a Windows symbolic link or NTFS directory junction (`FS-P1-04`).
    #[must_use]
    pub fn resolve_link_target(&self, path: &Path) -> Option<String> {
        read_reparse_target(path)
    }

    /// Creates a Windows symbolic link at `link_path` pointing to `target_path` (`FS-P1-04`).
    pub fn create_symlink_entry(
        &self,
        link_path: &Path,
        target_path: &Path,
        is_dir: bool,
    ) -> io::Result<()> {
        create_symlink(link_path, target_path, is_dir)?;
        if let Some(parent) = link_path.parent()
            && !parent.as_os_str().is_empty()
        {
            emit(
                &self.event_tx,
                &self.wake_cb,
                FilesEvent::DirectoryChanged(parent.to_path_buf()),
            );
        }
        Ok(())
    }

    /// Returns all saved remote server connection profiles (`FS-P2-01`).
    #[must_use]
    pub fn remote_connections(&self) -> Vec<RemoteConnectionProfile> {
        self.remote_profiles
            .lock()
            .map_or_else(|_| Vec::new(), |store| store.profiles().to_vec())
    }

    /// Persists a remote connection profile and optional secret, then broadcasts
    /// `FilesEvent::RemoteConnectionsUpdated`.
    pub fn save_remote_connection(
        &mut self,
        profile: RemoteConnectionProfile,
        secret: Option<RemoteSecret>,
    ) -> io::Result<()> {
        if let Some(sec) = secret {
            let cred_store = {
                let guard = self
                    .remote_credentials
                    .lock()
                    .map_err(|_| io::Error::other("remote credential store lock poisoned"))?;
                Arc::clone(&*guard)
            };
            cred_store.store_secret(&profile.id, &sec)?;
        }
        let updated = {
            let mut store = self
                .remote_profiles
                .lock()
                .map_err(|_| io::Error::other("remote profile store lock poisoned"))?;
            store.upsert(profile)?;
            store.profiles().to_vec()
        };
        emit(
            &self.event_tx,
            &self.wake_cb,
            FilesEvent::RemoteConnectionsUpdated(updated),
        );
        Ok(())
    }

    /// Deletes a saved remote connection profile and its stored secret, then broadcasts
    /// `FilesEvent::RemoteConnectionsUpdated`.
    pub fn remove_remote_connection(&mut self, connection_id: &str) -> io::Result<()> {
        let updated = {
            let mut store = self
                .remote_profiles
                .lock()
                .map_err(|_| io::Error::other("remote profile store lock poisoned"))?;
            let _ = store.remove(connection_id)?;
            store.profiles().to_vec()
        };
        let cred_store = self
            .remote_credentials
            .lock()
            .ok()
            .map(|guard| Arc::clone(&*guard));
        if let Some(cred_store) = cred_store
            && let Err(err) = cred_store.delete_secret(connection_id)
        {
            eprintln!(
                "[shell-files] failed to delete remote credential for '{connection_id}': {err}"
            );
        }
        emit(
            &self.event_tx,
            &self.wake_cb,
            FilesEvent::RemoteConnectionsUpdated(updated),
        );
        Ok(())
    }

    /// Enumerates attached MTP/WPD portable devices asynchronously and emits
    /// `FilesEvent::PortableDevicesUpdated` (`FS-P2-02`).
    pub fn refresh_portable_devices(&self) {
        let client = Arc::clone(&self.portable_client);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            let volumes = match client.list_devices() {
                Ok(devices) => portable_devices_to_volumes(&devices),
                Err(err) => {
                    eprintln!("[shell-files] portable device enumeration failed: {err}");
                    Vec::new()
                }
            };
            emit(&tx, &wake, FilesEvent::PortableDevicesUpdated(volumes));
        });
    }

    /// Returns all defined file color tags (`FS-P2-04`).
    #[must_use]
    pub fn tag_defs(&self) -> Vec<FileTagDef> {
        self.tag_store
            .lock()
            .map_or_else(|_| default_tag_defs(), |store| store.tag_defs().to_vec())
    }

    /// Attaches `tag_id` to `path`, persisting to the JSONL journal and syncing NTFS ADS, then
    /// emits `FilesEvent::TagsUpdated`.
    pub fn add_file_tag(&self, path: &Path, tag_id: &str) -> io::Result<()> {
        let defs = {
            let mut store = self
                .tag_store
                .lock()
                .map_err(|_| io::Error::other("tag store lock poisoned"))?;
            store.add_tag(path, tag_id)?;
            store.tag_defs().to_vec()
        };
        emit(&self.event_tx, &self.wake_cb, FilesEvent::TagsUpdated { tags: defs });
        Ok(())
    }

    /// Detaches `tag_id` from `path`, persisting to the JSONL journal and syncing NTFS ADS, then
    /// emits `FilesEvent::TagsUpdated`.
    pub fn remove_file_tag(&self, path: &Path, tag_id: &str) -> io::Result<()> {
        let defs = {
            let mut store = self
                .tag_store
                .lock()
                .map_err(|_| io::Error::other("tag store lock poisoned"))?;
            store.remove_tag(path, tag_id)?;
            store.tag_defs().to_vec()
        };
        emit(&self.event_tx, &self.wake_cb, FilesEvent::TagsUpdated { tags: defs });
        Ok(())
    }

    /// $O(1)$ lookup of all color tag IDs currently attached to `path`.
    #[must_use]
    pub fn file_tags_for_path(&self, path: &Path) -> Vec<String> {
        self.tag_store
            .lock()
            .map_or_else(|_| Vec::new(), |store| store.tags_for_path(path))
    }

    /// Migrates persisted tags after files or folders have been moved or renamed.
    pub fn notify_paths_moved_for_tags(&self, moved: &[(PathBuf, PathBuf)]) {
        sync_moved_tags(&self.tag_store, moved, &self.event_tx, &self.wake_cb);
    }

    /// Schedules a non-blocking adaptive background VCS scan for local directory `dir` (`FS-P2-03`).
    /// UNC, network, and WSL paths are rejected immediately.
    pub fn trigger_vcs_scan(&self, dir: PathBuf) {
        if is_unsafe_vcs_path(&dir) || is_network_path(&dir) {
            return;
        }
        let throttle = Arc::clone(&self.vcs_throttle);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            run_vcs_scan_for_dir(dir, None, &throttle, &tx, &wake);
        });
    }

    fn spawn_archive_edit_task<F>(
        &mut self,
        archive_path: PathBuf,
        items_total: usize,
        action_name: &'static str,
        op: F,
    ) -> u64
    where
        F: FnOnce(&Path, &CancelToken) -> io::Result<()> + Send + 'static,
    {
        let (task_id, cancel) = self.register_task();
        let dest_dir = archive_path.parent().map(Path::to_path_buf);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let cancels = Arc::clone(&self.task_cancels);

        self.worker_pool.submit(move || {
            let mut progress =
                TransferProgress::started(task_id, TransferKind::CreateZip, items_total, 0);
            progress.current_item = archive_path.display().to_string();
            progress.dest_dir = dest_dir.clone();
            emit(&tx, &wake, FilesEvent::TransferUpdated(progress.clone()));

            match op(&archive_path, &cancel) {
                Ok(()) => {
                    progress.items_done = items_total;
                    progress.finished = true;
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    if let Some(parent) = dest_dir
                        && !parent.as_os_str().is_empty()
                    {
                        emit(&tx, &wake, FilesEvent::DirectoryChanged(parent));
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                    progress.finished = true;
                    progress.cancelled = true;
                    progress.failed_or_skipped = true;
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                }
                Err(err) => {
                    let msg = err.to_string();
                    progress.finished = true;
                    progress.failed_or_skipped = true;
                    progress.error = Some(msg.clone());
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::ActionError {
                            action: action_name.to_owned(),
                            error: msg,
                        },
                    );
                }
            }

            if let Ok(mut map) = cancels.lock() {
                map.remove(&task_id);
            }
        });
        task_id
    }
}

pub(super) fn apply_tags_from_store(tag_store: &Arc<Mutex<TagStore>>, entries: &mut [FileEntry]) {
    if let Ok(store) = tag_store.lock() {
        store.apply_tags_to_entries(entries);
    }
}

pub(super) fn sync_moved_tags(
    tag_store: &Arc<Mutex<TagStore>>,
    moved: &[(PathBuf, PathBuf)],
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    if moved.is_empty() {
        return;
    }
    let updated_defs = {
        let Ok(mut store) = tag_store.lock() else {
            return;
        };
        let mut any_moved = false;
        for (from, to) in moved {
            match store.notify_path_moved(from, to) {
                Ok(count) if count > 0 => any_moved = true,
                Ok(_) => {}
                Err(err) => {
                    eprintln!(
                        "[shell-files] failed to migrate tags '{}' -> '{}': {err}",
                        from.display(),
                        to.display()
                    );
                }
            }
        }
        any_moved.then(|| store.tag_defs().to_vec())
    };
    if let Some(tags) = updated_defs {
        emit(tx, wake, FilesEvent::TagsUpdated { tags });
    }
}

pub(super) fn has_enclosing_vcs_repo(dir: &Path) -> bool {
    !is_unsafe_vcs_path(dir) && (find_git_repo(dir).is_some() || find_svn_root(dir).is_some())
}

pub(super) fn run_vcs_scan_for_dir(
    dir: PathBuf,
    prelisted_entries: Option<Vec<FileEntry>>,
    vcs_throttle: &Arc<Mutex<VcsThrottle>>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    if is_unsafe_vcs_path(&dir) || is_network_path(&dir) {
        return;
    }
    let Some(repo_root) = find_git_repo(&dir)
        .map(|(root, _)| root)
        .or_else(|| find_svn_root(&dir).map(|(root, _)| root))
    else {
        return;
    };

    let now = Instant::now();
    let allowed = vcs_throttle
        .lock()
        .ok()
        .is_some_and(|throttle| throttle.should_refresh(&repo_root, now));
    if !allowed {
        return;
    }

    let entries = match prelisted_entries {
        Some(entries) => entries,
        None => {
            let filter = FilterSpec {
                show_hidden: true,
                ..FilterSpec::default()
            };
            match list_directory(&dir, SortSpec::default(), &filter, 0, None) {
                Ok(snap) => snap.entries,
                Err(_) => return,
            }
        }
    };

    let scan_start = Instant::now();
    let result = query_directory_vcs_status(&dir, &entries);
    let elapsed = scan_start.elapsed();
    if let Ok(mut throttle) = vcs_throttle.lock() {
        let _ = throttle.record_scan(&repo_root, elapsed, Instant::now());
    }

    if let Some(vcs_status) = result {
        emit(
            tx,
            wake,
            FilesEvent::VcsStatusesUpdated {
                dir,
                statuses: vcs_status.statuses,
                summary: Some(vcs_status.summary),
            },
        );
    }
}
