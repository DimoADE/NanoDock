//! `FilesEngine` VFS orchestration: remote connections (`FS-P2-01`), MTP/WPD portable devices
//! (`FS-P2-02`), encrypted archive unlock & atomic in-place edits (`FS-P1-03`), symlink helpers
//! (`FS-P1-04`), adaptive zero-CLI VCS scanning (`FS-P2-03`), and cross-directory color tags
//! (`FS-P2-04`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::archive::{
    add_paths_to_archive, delete_archive_entries, rename_archive_entry, set_archive_password,
};
use crate::fs_listing::{is_network_path, list_directory};
use crate::model::path_ext::to_extended_win32_path;
use crate::model::{
    ArchiveUri, BrowseLocation, FileEntry, FileTagDef, FilterSpec, PortableUri,
    RemoteConnectionProfile, RemoteProtocol, RemoteUri, SortSpec, TransferKind, TransferProgress,
};
use crate::ops::CancelToken;
use crate::portable::{
    FILES_PORTABLE_HOST_FLAG, PortableHostClient, PortableHostConfig, portable_devices_to_volumes,
};
use crate::preview::preview_entry_bytes_with_options;
use crate::remote::{
    FtpClient, RemoteCredentialStore, RemoteFilesystem, RemoteProfileStore, RemoteSecret,
    SftpClient, WebDavClient,
};
use crate::tags::{TagStore, default_tag_defs};
use crate::vcs::{
    VcsThrottle, find_git_repo, find_svn_root, is_unsafe_vcs_path, query_directory_vcs_status,
};
use crate::win_shell::net_probe::invalidate_host;
use crate::win_shell::{create_symlink, read_reparse_target};

use super::engine::{FilesEngine, emit};
use super::events::{FilesEvent, FilesWakeCallback};

const MAX_PORTABLE_PREVIEW_BYTES: u64 = 16 * 1024 * 1024;
const MAX_REMOTE_PREVIEW_BYTES: usize = 16 * 1024 * 1024;
const MAX_REMOTE_TRANSFER_BYTES: usize = 256 * 1024 * 1024;
static PORTABLE_PREVIEW_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempFileCleanupGuard(PathBuf);

impl Drop for TempFileCleanupGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn resolve_portable_host_exe() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let parent_name = exe
        .parent()
        .and_then(|dir| dir.file_name())
        .and_then(|name| name.to_str());
    let in_cargo_deps = parent_name.is_some_and(|name| name.eq_ignore_ascii_case("deps"));
    let in_cargo_gc_test_out = parent_name.is_some_and(|name| name.eq_ignore_ascii_case("out"))
        && exe.components().any(|comp| {
            comp.as_os_str()
                .to_str()
                .is_some_and(|seg| seg.eq_ignore_ascii_case("build"))
        });
    if in_cargo_deps || in_cargo_gc_test_out {
        return None;
    }
    Some(exe)
}

pub(super) fn create_isolated_portable_host() -> Arc<PortableHostClient> {
    let host_exe = resolve_portable_host_exe();
    let host_args = if host_exe.is_some() {
        vec![FILES_PORTABLE_HOST_FLAG.to_owned()]
    } else {
        Vec::new()
    };
    Arc::new(PortableHostClient::new(PortableHostConfig {
        host_exe,
        host_args,
        ..PortableHostConfig::default()
    }))
}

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

    /// Streams an MTP/WPD portable device object into a local file via the isolated WPD host,
    /// emitting `TransferUpdated`, `DirectoryChanged`, or `ActionError` (`FS-P2-02`).
    pub fn copy_portable_object_to_local_async(
        &self,
        uri: PortableUri,
        dest_path: PathBuf,
    ) -> u64 {
        let task_id = self.next_task_id.fetch_add(1, Ordering::AcqRel);
        let client = Arc::clone(&self.portable_client);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let dest_dir = dest_path.parent().map(Path::to_path_buf);

        self.worker_pool.submit(move || {
            let mut progress = TransferProgress::started(task_id, TransferKind::Copy, 1, 0);
            progress.current_item = uri.display_uri();
            progress.dest_dir = dest_dir.clone();
            emit(&tx, &wake, FilesEvent::TransferUpdated(progress.clone()));

            let io_dest = to_extended_win32_path(&dest_path);
            match client.read_object_to_file(&uri.device_id, &uri.object_id, &io_dest, None) {
                Ok(bytes_written) => {
                    progress.items_done = 1;
                    progress.bytes_done = bytes_written;
                    progress.bytes_total = bytes_written;
                    progress.finished = true;
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    if let Some(parent) = dest_dir
                        && !parent.as_os_str().is_empty()
                    {
                        emit(&tx, &wake, FilesEvent::DirectoryChanged(parent));
                    }
                }
                Err(err) => {
                    emit_transfer_action_error(
                        progress,
                        "copy_portable_object",
                        err.to_string(),
                        &tx,
                        &wake,
                    );
                }
            }
        });
        task_id
    }

    /// Streams up to 16 MiB of an MTP/WPD portable device object for Quick Look preview via the
    /// isolated WPD host, emitting `PreviewReady` or `PreviewError` (`FS-P2-02`).
    pub fn preview_portable_object_async(&self, uri: PortableUri) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        let client = Arc::clone(&self.portable_client);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.worker_pool.submit(move || {
            let display_path = PathBuf::from(uri.display_uri());
            let file_name = uri
                .display_path
                .rsplit('/')
                .next()
                .filter(|seg| !seg.is_empty())
                .unwrap_or(&uri.object_id)
                .to_owned();
            let seq = PORTABLE_PREVIEW_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp_path = std::env::temp_dir().join(format!(
                "nanofiles-mtp-preview-{}-{seq}.bin",
                std::process::id()
            ));
            let _cleanup = TempFileCleanupGuard(tmp_path.clone());

            let outcome = client
                .read_object_to_file(
                    &uri.device_id,
                    &uri.object_id,
                    &tmp_path,
                    Some(MAX_PORTABLE_PREVIEW_BYTES),
                )
                .and_then(|_| fs::read(&tmp_path))
                .map(|bytes| preview_entry_bytes_with_options(&file_name, &bytes, false));

            match outcome {
                Ok(content) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewReady {
                        request_id,
                        path: display_path,
                        content,
                    },
                ),
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewError {
                        request_id,
                        path: display_path,
                        error: err.to_string(),
                    },
                ),
            }
        });
        request_id
    }

    /// Creates a remote subdirectory `name` inside `uri` on the isolated network worker pool,
    /// emitting `DirectoryChanged` or `ActionError` (`FS-P2-01`).
    pub fn remote_create_dir_async(&self, uri: RemoteUri, name: String) {
        let profiles = Arc::clone(&self.remote_profiles);
        let credentials = Arc::clone(&self.remote_credentials);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.net_worker_pool.submit(move || {
            let res = validate_remote_child_name(&name).and_then(|clean| {
                let (profile, creds, client) =
                    resolve_remote_context(&profiles, &credentials, &uri.connection_id)?;
                let target = uri.join_child(clean);
                client.create_dir(&target, &profile, creds.as_ref())
            });
            match res {
                Ok(()) => emit(
                    &tx,
                    &wake,
                    FilesEvent::DirectoryChanged(PathBuf::from(uri.display_uri())),
                ),
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::ActionError {
                        action: "remote_create_dir".to_owned(),
                        error: err.to_string(),
                    },
                ),
            }
        });
    }

    /// Deletes a remote file or directory at `uri` on the isolated network worker pool, emitting
    /// `DirectoryChanged` or `ActionError` (`FS-P2-01`).
    pub fn remote_delete_async(&self, uri: RemoteUri) {
        let profiles = Arc::clone(&self.remote_profiles);
        let credentials = Arc::clone(&self.remote_credentials);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.net_worker_pool.submit(move || {
            let res = resolve_remote_context(&profiles, &credentials, &uri.connection_id)
                .and_then(|(profile, creds, client)| {
                    client
                        .remove(&uri, false, &profile, creds.as_ref())
                        .or_else(|_| client.remove(&uri, true, &profile, creds.as_ref()))
                });
            match res {
                Ok(()) => {
                    let parent = uri.parent_uri().unwrap_or(uri);
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::DirectoryChanged(PathBuf::from(parent.display_uri())),
                    );
                }
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::ActionError {
                        action: "remote_delete".to_owned(),
                        error: err.to_string(),
                    },
                ),
            }
        });
    }

    /// Renames a remote file or directory at `uri` to `new_name` on the isolated network worker
    /// pool, emitting `DirectoryChanged` or `ActionError` (`FS-P2-01`).
    pub fn remote_rename_async(&self, uri: RemoteUri, new_name: String) {
        let profiles = Arc::clone(&self.remote_profiles);
        let credentials = Arc::clone(&self.remote_credentials);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.net_worker_pool.submit(move || {
            let res = validate_remote_child_name(&new_name).and_then(|clean| {
                let parent = uri.parent_uri().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "cannot rename remote root '/'")
                })?;
                let (profile, creds, client) =
                    resolve_remote_context(&profiles, &credentials, &uri.connection_id)?;
                let target = parent.join_child(clean);
                client.rename(&uri, &target, &profile, creds.as_ref())?;
                Ok(parent)
            });
            match res {
                Ok(parent) => emit(
                    &tx,
                    &wake,
                    FilesEvent::DirectoryChanged(PathBuf::from(parent.display_uri())),
                ),
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::ActionError {
                        action: "remote_rename".to_owned(),
                        error: err.to_string(),
                    },
                ),
            }
        });
    }

    /// Downloads a remote file at `uri` to `dest_path` on the isolated network worker pool,
    /// emitting `TransferUpdated`, `DirectoryChanged`, or `ActionError` (`FS-P2-01`).
    pub fn remote_download_async(&self, uri: RemoteUri, dest_path: PathBuf) -> u64 {
        let task_id = self.next_task_id.fetch_add(1, Ordering::AcqRel);
        let profiles = Arc::clone(&self.remote_profiles);
        let credentials = Arc::clone(&self.remote_credentials);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let dest_dir = dest_path.parent().map(Path::to_path_buf);

        self.net_worker_pool.submit(move || {
            let mut progress = TransferProgress::started(task_id, TransferKind::Copy, 1, 0);
            progress.current_item = uri.display_uri();
            progress.dest_dir = dest_dir.clone();
            emit(&tx, &wake, FilesEvent::TransferUpdated(progress.clone()));

            let outcome = resolve_remote_context(&profiles, &credentials, &uri.connection_id)
                .and_then(|(profile, creds, client)| {
                    let bytes =
                        client.read_bytes(&uri, &profile, creds.as_ref(), MAX_REMOTE_TRANSFER_BYTES)?;
                    let io_dest = to_extended_win32_path(&dest_path);
                    if let Some(parent) = io_dest.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&io_dest, &bytes)?;
                    Ok(bytes.len() as u64)
                });

            match outcome {
                Ok(bytes_written) => {
                    progress.items_done = 1;
                    progress.bytes_done = bytes_written;
                    progress.bytes_total = bytes_written;
                    progress.finished = true;
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    if let Some(parent) = dest_dir
                        && !parent.as_os_str().is_empty()
                    {
                        emit(&tx, &wake, FilesEvent::DirectoryChanged(parent));
                    }
                }
                Err(err) => {
                    emit_transfer_action_error(
                        progress,
                        "remote_download",
                        err.to_string(),
                        &tx,
                        &wake,
                    );
                }
            }
        });
        task_id
    }

    /// Uploads a local file at `local_path` into remote directory `dest_dir` on the isolated
    /// network worker pool, emitting `TransferUpdated`, `DirectoryChanged`, or `ActionError`
    /// (`FS-P2-01`).
    pub fn remote_upload_async(&self, local_path: PathBuf, dest_dir: RemoteUri) -> u64 {
        let task_id = self.next_task_id.fetch_add(1, Ordering::AcqRel);
        let profiles = Arc::clone(&self.remote_profiles);
        let credentials = Arc::clone(&self.remote_credentials);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.net_worker_pool.submit(move || {
            let mut progress = TransferProgress::started(task_id, TransferKind::Copy, 1, 0);
            progress.current_item = local_path.display().to_string();
            emit(&tx, &wake, FilesEvent::TransferUpdated(progress.clone()));

            let outcome = (|| -> io::Result<u64> {
                let name = local_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "upload path has no file name")
                    })?;
                let bytes = fs::read(to_extended_win32_path(&local_path))?;
                let (profile, creds, client) =
                    resolve_remote_context(&profiles, &credentials, &dest_dir.connection_id)?;
                let target = dest_dir.join_child(name);
                client.write_bytes(&target, &profile, creds.as_ref(), &bytes)?;
                Ok(bytes.len() as u64)
            })();

            match outcome {
                Ok(bytes_sent) => {
                    progress.items_done = 1;
                    progress.bytes_done = bytes_sent;
                    progress.bytes_total = bytes_sent;
                    progress.finished = true;
                    emit(&tx, &wake, FilesEvent::TransferUpdated(progress));
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::DirectoryChanged(PathBuf::from(dest_dir.display_uri())),
                    );
                }
                Err(err) => {
                    emit_transfer_action_error(
                        progress,
                        "remote_upload",
                        err.to_string(),
                        &tx,
                        &wake,
                    );
                }
            }
        });
        task_id
    }

    /// Reads up to 16 MiB of a remote file at `uri` on the isolated network worker pool and
    /// decodes a Quick Look preview, emitting `PreviewReady` or `PreviewError` (`FS-P2-01`).
    pub fn remote_preview_async(&self, uri: RemoteUri) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        let profiles = Arc::clone(&self.remote_profiles);
        let credentials = Arc::clone(&self.remote_credentials);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.net_worker_pool.submit(move || {
            let display_path = PathBuf::from(uri.display_uri());
            let file_name = uri
                .path
                .rsplit('/')
                .next()
                .filter(|seg| !seg.is_empty())
                .unwrap_or("remote")
                .to_owned();
            let outcome = resolve_remote_context(&profiles, &credentials, &uri.connection_id)
                .and_then(|(profile, creds, client)| {
                    client.read_bytes(&uri, &profile, creds.as_ref(), MAX_REMOTE_PREVIEW_BYTES)
                })
                .map(|bytes| preview_entry_bytes_with_options(&file_name, &bytes, false));

            match outcome {
                Ok(content) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewReady {
                        request_id,
                        path: display_path,
                        content,
                    },
                ),
                Err(err) => emit(
                    &tx,
                    &wake,
                    FilesEvent::PreviewError {
                        request_id,
                        path: display_path,
                        error: err.to_string(),
                    },
                ),
            }
        });
        request_id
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

fn emit_transfer_action_error(
    mut progress: TransferProgress,
    action: &str,
    msg: String,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    progress.finished = true;
    progress.failed_or_skipped = true;
    progress.error = Some(msg.clone());
    emit(tx, wake, FilesEvent::TransferUpdated(progress));
    emit(
        tx,
        wake,
        FilesEvent::ActionError {
            action: action.to_owned(),
            error: msg,
        },
    );
}

fn validate_remote_child_name(name: &str) -> io::Result<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid remote entry name: '{name}'"),
        ));
    }
    Ok(trimmed)
}

fn build_remote_client(protocol: RemoteProtocol) -> Box<dyn RemoteFilesystem> {
    match protocol {
        RemoteProtocol::WebDav => Box::new(WebDavClient::new()),
        RemoteProtocol::Ftp | RemoteProtocol::Ftps => Box::new(FtpClient::new()),
        RemoteProtocol::Sftp => Box::new(SftpClient::new()),
    }
}

type RemoteOpContext = (
    RemoteConnectionProfile,
    Arc<dyn RemoteCredentialStore>,
    Box<dyn RemoteFilesystem>,
);

fn resolve_remote_context(
    profiles: &Arc<Mutex<RemoteProfileStore>>,
    credentials: &Arc<Mutex<Arc<dyn RemoteCredentialStore>>>,
    connection_id: &str,
) -> io::Result<RemoteOpContext> {
    let profile = profiles
        .lock()
        .map_err(|_| io::Error::other("remote profile store lock poisoned"))?
        .find(connection_id)
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("remote connection '{connection_id}' not found"),
            )
        })?;
    let creds = credentials
        .lock()
        .map_err(|_| io::Error::other("remote credential store lock poisoned"))
        .map(|guard| Arc::clone(&*guard))?;
    let client = build_remote_client(profile.protocol);
    Ok((profile, creds, client))
}

/// Atomically checks `VcsThrottle` for `dir`'s enclosing repo and records a scan reservation
/// timestamp when eligible, preventing concurrent/back-to-back duplicate VCS scans (`A4-MEDIUM-3`).
pub(super) fn claim_vcs_scan_slot(
    dir: &Path,
    vcs_throttle: &Arc<Mutex<VcsThrottle>>,
) -> Option<PathBuf> {
    if is_unsafe_vcs_path(dir) || is_network_path(dir) {
        return None;
    }
    let repo_root = find_git_repo(dir)
        .map(|(root, _)| root)
        .or_else(|| find_svn_root(dir).map(|(root, _)| root))?;
    let now = Instant::now();
    let mut throttle = vcs_throttle.lock().ok()?;
    if !throttle.should_refresh(&repo_root, now) {
        return None;
    }
    let _ = throttle.record_scan(&repo_root, Duration::ZERO, now);
    Some(repo_root)
}

pub(super) fn run_claimed_vcs_scan_for_dir(
    dir: PathBuf,
    repo_root: PathBuf,
    prelisted_entries: Option<Vec<FileEntry>>,
    vcs_throttle: &Arc<Mutex<VcsThrottle>>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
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

pub(super) fn run_vcs_scan_for_dir(
    dir: PathBuf,
    prelisted_entries: Option<Vec<FileEntry>>,
    vcs_throttle: &Arc<Mutex<VcsThrottle>>,
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
) {
    let Some(repo_root) = claim_vcs_scan_slot(&dir, vcs_throttle) else {
        return;
    };
    run_claimed_vcs_scan_for_dir(dir, repo_root, prelisted_entries, vcs_throttle, tx, wake);
}
