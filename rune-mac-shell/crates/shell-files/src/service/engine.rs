//! Core `FilesEngine` facade: progressive streaming navigation (`FS-P0-01`), isolated local vs.
//! network worker pools (`FS-P0-03`), IOCP incremental delta watching (`FS-P1-02`), search,
//! sizing, preview, volumes, and Drop Shelf accessors.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::archive::{ArchiveListResult, Codepage, list_archive_dir_checked};
use crate::fs_listing::dir_size_cache::shared_dir_size_cache;
use crate::fs_listing::smart_folders::SmartFolderStore;
use crate::fs_listing::{
    IndexSearchProvider, SearchOptions, is_network_path, list_directory_progressive,
    search_directory_streaming,
};
use crate::model::{
    ArchiveUri, BrowseLocation, DirDeltaOp, DirSnapshot, FileEntry, FileKind, FilterSpec,
    PortableUri, RemoteUri, SearchScope, SortSpec,
};
use crate::ops::{CancelToken, PauseFlag, UndoStack};
use crate::portable::PortableHostClient;
use crate::preview::load_preview_with_options;
use crate::remote::{
    MemoryCredentialStore, RemoteCredentialStore, RemoteProfileStore, list_remote_snapshot,
};
use crate::shelf::DropShelf;
use crate::tags::TagStore;
use crate::vcs::VcsThrottle;
use crate::watcher::{DEFAULT_DEBOUNCE_MS, DebouncedDirWatcher};
use crate::win_shell::net_probe::{
    DEFAULT_PROBE_TIMEOUT, extract_unc_host, global_net_probe, probe_smb_host,
};
use crate::win_shell::{
    CustomCommandsStore, IsolatedShellHostClient, IsolatedThumbHostClient, IsolatedVideoHostClient,
    StaShellWorker, detect_onedrive_paths, enumerate_known_folders, enumerate_volumes,
    read_reparse_target,
};

use super::events::{FilesEvent, FilesWakeCallback};
use super::ops_v3::{
    TransferQueue, create_isolated_shell_host, load_custom_commands_store, load_undo_stack,
};
use super::preview_ops::{create_isolated_thumb_host, create_isolated_video_host};
use super::search_ops::{
    invalidate_dir_size_cache_for_event, load_smart_folder_store, run_global_search_checked,
};
use super::vfs_ops::{
    apply_tags_from_store, claim_vcs_scan_slot, create_isolated_portable_host,
    run_claimed_vcs_scan_for_dir,
};

struct PreviewSlotState {
    pending: Option<(u64, PathBuf)>,
    latest_id: u64,
    shutdown: bool,
}

struct PreviewSlot {
    state: Mutex<PreviewSlotState>,
    cv: Condvar,
}

/// Bounded local worker pool for local enumeration, archives, tags, VCS, search, and sizing.
const ENGINE_WORKER_THREADS: usize = 4;
/// Dedicated isolated worker pool for LAN Network, SMB/UNC, and remote protocol I/O (`FS-P0-03`).
const ENGINE_NET_WORKER_THREADS: usize = 2;
/// Upper bound on inline symlink reparse-target lookups per directory snapshot.
const MAX_SYMLINK_TARGETS_PER_DIR: usize = 64;

type PoolJob = Box<dyn FnOnce() + Send + 'static>;

struct WorkerPoolShared {
    queue: Mutex<VecDeque<PoolJob>>,
    cv: Condvar,
    shutdown: AtomicBool,
}

pub(super) struct WorkerPool {
    shared: Arc<WorkerPoolShared>,
    workers: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    fn new(threads: usize, name_prefix: &'static str) -> Self {
        let shared = Arc::new(WorkerPoolShared {
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
        });
        let workers = (0..threads.max(1))
            .filter_map(|idx| {
                let shared = Arc::clone(&shared);
                thread::Builder::new()
                    .name(format!("{name_prefix}-{idx}"))
                    .spawn(move || worker_pool_loop(&shared))
                    .ok()
            })
            .collect();
        Self { shared, workers }
    }

    pub(super) fn submit(&self, job: impl FnOnce() + Send + 'static) {
        if self.shared.shutdown.load(Ordering::Acquire) {
            return;
        }
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.push_back(Box::new(job));
            self.shared.cv.notify_one();
        }
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        self.shared.cv.notify_all();
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn worker_pool_loop(shared: &WorkerPoolShared) {
    loop {
        let job = {
            let Ok(mut queue) = shared.queue.lock() else {
                return;
            };
            loop {
                if let Some(job) = queue.pop_front() {
                    break Some(job);
                }
                if shared.shutdown.load(Ordering::Acquire) {
                    break None;
                }
                let Ok(next) = shared.cv.wait(queue) else {
                    return;
                };
                queue = next;
            }
        };
        let Some(job) = job else {
            return;
        };
        job();
    }
}

struct NavJobCtx {
    generation: u64,
    sort: SortSpec,
    filter: FilterSpec,
    cancel: CancelToken,
    gen_counter: Arc<AtomicU64>,
    tx: mpsc::Sender<FilesEvent>,
    wake: Option<FilesWakeCallback>,
    index_provider: Option<Arc<dyn IndexSearchProvider>>,
    remote_profiles: Arc<Mutex<RemoteProfileStore>>,
    remote_credentials: Arc<Mutex<Arc<dyn RemoteCredentialStore>>>,
    portable_client: Arc<PortableHostClient>,
    tag_store: Arc<Mutex<TagStore>>,
    vcs_throttle: Arc<Mutex<VcsThrottle>>,
}

/// High-level facade for all NanoFiles background I/O and system integrations.
pub struct FilesEngine {
    pub(super) generation: Arc<AtomicU64>,
    pub(super) search_generation: Arc<AtomicU64>,
    pub(super) next_task_id: Arc<AtomicU64>,
    pub(super) next_preview_id: Arc<AtomicU64>,
    preview_slot: Arc<PreviewSlot>,
    preview_worker: Mutex<Option<JoinHandle<()>>>,
    pub(super) worker_pool: WorkerPool,
    pub(super) net_worker_pool: WorkerPool,
    pub(super) active_list_cancel: Option<CancelToken>,
    pub(super) active_search_cancel: Option<CancelToken>,
    pub(super) task_cancels: Arc<Mutex<HashMap<u64, CancelToken>>>,
    pub(super) task_pauses: Arc<Mutex<HashMap<u64, PauseFlag>>>,
    pub(super) hash_cancels: Arc<Mutex<HashMap<u64, CancelToken>>>,
    pub(super) transfer_queue: TransferQueue,
    pub(super) undo_stack: Arc<Mutex<UndoStack>>,
    pub(super) undo_store_path: Option<PathBuf>,
    pub(super) custom_commands: Arc<Mutex<CustomCommandsStore>>,
    pub(super) shell_host: Arc<IsolatedShellHostClient>,
    pub(super) video_host: Arc<IsolatedVideoHostClient>,
    pub(super) thumb_host: Arc<IsolatedThumbHostClient>,
    pub(super) shelf: DropShelf,
    pub(super) watcher: DebouncedDirWatcher,
    pub(super) sta_worker: Arc<StaShellWorker>,
    pub(super) remote_profiles: Arc<Mutex<RemoteProfileStore>>,
    pub(super) remote_credentials: Arc<Mutex<Arc<dyn RemoteCredentialStore>>>,
    pub(super) portable_client: Arc<PortableHostClient>,
    pub(super) tag_store: Arc<Mutex<TagStore>>,
    pub(super) smart_folders: Arc<Mutex<SmartFolderStore>>,
    pub(super) vcs_throttle: Arc<Mutex<VcsThrottle>>,
    pub(super) event_tx: mpsc::Sender<FilesEvent>,
    pub(super) event_rx: mpsc::Receiver<FilesEvent>,
    pub(super) wake_cb: Option<FilesWakeCallback>,
    pub(super) index_provider: Option<Arc<dyn IndexSearchProvider>>,
}

impl FilesEngine {
    /// Creates a new `FilesEngine` using the default `%LOCALAPPDATA%\NanoDock\nanofiles\` store
    /// directory (falling back to `std::env::temp_dir()`).
    pub fn new(wake_cb: Option<FilesWakeCallback>) -> io::Result<Self> {
        Self::with_data_dir(wake_cb, default_data_dir())
    }

    /// Creates a new `FilesEngine` whose persistent remote profiles and color tag journal live
    /// under `data_dir` (non-blocking and fault-tolerant if store files are missing or corrupt).
    pub fn with_data_dir(
        wake_cb: Option<FilesWakeCallback>,
        data_dir: PathBuf,
    ) -> io::Result<Self> {
        let (event_tx, event_rx) = mpsc::channel();
        let sta_worker = Arc::new(StaShellWorker::spawn()?);

        let profiles_path = data_dir.join("remote_profiles.json");
        let remote_store = match RemoteProfileStore::load(profiles_path.clone()) {
            Ok(store) => store,
            Err(err) => {
                eprintln!(
                    "[shell-files] remote profile store load failed at '{}': {err}; falling back to empty",
                    profiles_path.display()
                );
                RemoteProfileStore::empty(profiles_path)
            }
        };

        let tags_path = data_dir.join("tags.jsonl");
        let mut tags = match TagStore::open(tags_path.clone()) {
            Ok(store) => store,
            Err(err) => {
                eprintln!(
                    "[shell-files] tag store load failed at '{}': {err}; falling back to in-memory",
                    tags_path.display()
                );
                TagStore::in_memory()
            }
        };
        let cloud_roots: Vec<PathBuf> = detect_onedrive_paths()
            .into_iter()
            .map(|(_, path)| path)
            .collect();
        tags.set_cloud_roots(cloud_roots);

        let tag_store = Arc::new(Mutex::new(tags));
        let smart_folders = Arc::new(Mutex::new(load_smart_folder_store(&data_dir)));
        let custom_commands = Arc::new(Mutex::new(load_custom_commands_store(&data_dir)));
        let (loaded_undo, undo_path) = load_undo_stack(&data_dir);
        let shell_host = create_isolated_shell_host();
        let video_host = create_isolated_video_host();
        let thumb_host = create_isolated_thumb_host();
        let remote_profiles = Arc::new(Mutex::new(remote_store));
        let default_creds: Arc<dyn RemoteCredentialStore> = Arc::new(MemoryCredentialStore::new());
        let remote_credentials = Arc::new(Mutex::new(default_creds));
        let portable_client = create_isolated_portable_host();
        let vcs_throttle = Arc::new(Mutex::new(VcsThrottle::default()));

        let change_tx = event_tx.clone();
        let change_wake = wake_cb.clone();
        let delta_tx = event_tx.clone();
        let delta_wake = wake_cb.clone();
        let delta_tags = Arc::clone(&tag_store);
        let watcher = DebouncedDirWatcher::with_delta_callback(
            Box::new(move |dir| {
                emit(&change_tx, &change_wake, FilesEvent::DirectoryChanged(dir));
            }),
            Box::new(move |mut batch| {
                if let Ok(store) = delta_tags.lock() {
                    for op in &mut batch.ops {
                        match op {
                            DirDeltaOp::Upsert(entry) | DirDeltaOp::Rename { to: entry, .. } => {
                                entry.tags = store.tags_for_path(&entry.path);
                            }
                            DirDeltaOp::Remove { .. } => {}
                        }
                    }
                }
                emit(&delta_tx, &delta_wake, FilesEvent::DirDeltaApplied(batch));
            }),
            Duration::from_millis(DEFAULT_DEBOUNCE_MS),
        );

        Ok(Self {
            generation: Arc::new(AtomicU64::new(0)),
            search_generation: Arc::new(AtomicU64::new(0)),
            next_task_id: Arc::new(AtomicU64::new(1)),
            next_preview_id: Arc::new(AtomicU64::new(1)),
            preview_slot: Arc::new(PreviewSlot {
                state: Mutex::new(PreviewSlotState {
                    pending: None,
                    latest_id: 0,
                    shutdown: false,
                }),
                cv: Condvar::new(),
            }),
            preview_worker: Mutex::new(None),
            worker_pool: WorkerPool::new(ENGINE_WORKER_THREADS, "nanofiles-worker"),
            net_worker_pool: WorkerPool::new(ENGINE_NET_WORKER_THREADS, "nanofiles-net-worker"),
            active_list_cancel: None,
            active_search_cancel: None,
            task_cancels: Arc::new(Mutex::new(HashMap::new())),
            task_pauses: Arc::new(Mutex::new(HashMap::new())),
            hash_cancels: Arc::new(Mutex::new(HashMap::new())),
            transfer_queue: TransferQueue::new(),
            undo_stack: Arc::new(Mutex::new(loaded_undo)),
            undo_store_path: Some(undo_path),
            custom_commands,
            shell_host,
            video_host,
            thumb_host,
            shelf: DropShelf::new(),
            watcher,
            sta_worker,
            remote_profiles,
            remote_credentials,
            portable_client,
            tag_store,
            smart_folders,
            vcs_throttle,
            event_tx,
            event_rx,
            wake_cb,
            index_provider: None,
        })
    }

    /// Attaches or clears an optional instant index provider (e.g. NanoSearch) for directory search.
    pub fn set_index_search_provider(&mut self, provider: Option<Arc<dyn IndexSearchProvider>>) {
        self.index_provider = provider;
    }

    /// Drains all currently queued `FilesEvent`s without blocking.
    #[must_use]
    pub fn poll_events(&self) -> Vec<FilesEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Non-blocking receive of the next queued `FilesEvent`.
    #[must_use]
    pub fn try_recv_event(&self) -> Option<FilesEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Returns the most recently requested directory generation.
    #[must_use]
    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Returns a shared handle to the engine's private STA Windows Shell worker so hosts
    /// can reuse the single STA apartment instead of spawning a second COM thread.
    #[must_use]
    pub fn sta_worker(&self) -> Arc<StaShellWorker> {
        Arc::clone(&self.sta_worker)
    }

    /// Navigates asynchronously to `location`, cancelling any stale in-flight listing and
    /// updating the debounced directory watcher. Returns the assigned `generation`.
    pub fn navigate(
        &mut self,
        location: BrowseLocation,
        sort: SortSpec,
        filter: FilterSpec,
    ) -> u64 {
        self.navigate_with_options(location, sort, filter, false)
    }

    /// Forces a fresh directory enumeration and re-arms the OS directory watcher for `location`.
    pub fn refresh(
        &mut self,
        location: BrowseLocation,
        sort: SortSpec,
        filter: FilterSpec,
    ) -> u64 {
        self.navigate_with_options(location, sort, filter, true)
    }

    fn navigate_with_options(
        &mut self,
        location: BrowseLocation,
        sort: SortSpec,
        filter: FilterSpec,
        force_rewatch: bool,
    ) -> u64 {
        if let Some(prev) = self.active_list_cancel.take() {
            prev.cancel();
        }
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let cancel = CancelToken::new();
        self.active_list_cancel = Some(cancel.clone());

        self.configure_watcher_for_location(&location, force_rewatch);

        // Fast-fail hosts already known to be offline without waiting behind slow net_worker_pool jobs.
        if let BrowseLocation::Local(dir) = &location
            && let Some(host) = extract_unc_host(dir)
            && global_net_probe().is_cached_offline(&host)
            && let Err(err) = probe_smb_host(&host, DEFAULT_PROBE_TIMEOUT)
        {
            emit(
                &self.event_tx,
                &self.wake_cb,
                FilesEvent::DirLoadError {
                    generation,
                    location,
                    error: err.to_string(),
                },
            );
            return generation;
        }

        let use_net_pool = match &location {
            BrowseLocation::Network | BrowseLocation::Remote(_) => true,
            BrowseLocation::Local(dir) => is_network_path(dir),
            _ => false,
        };

        let ctx = NavJobCtx {
            generation,
            sort,
            filter,
            cancel,
            gen_counter: Arc::clone(&self.generation),
            tx: self.event_tx.clone(),
            wake: self.wake_cb.clone(),
            index_provider: self.index_provider.clone(),
            remote_profiles: Arc::clone(&self.remote_profiles),
            remote_credentials: Arc::clone(&self.remote_credentials),
            portable_client: Arc::clone(&self.portable_client),
            tag_store: Arc::clone(&self.tag_store),
            vcs_throttle: Arc::clone(&self.vcs_throttle),
        };

        let pool = if use_net_pool {
            &self.net_worker_pool
        } else {
            &self.worker_pool
        };
        pool.submit(move || execute_navigation(location, &ctx));
        generation
    }

    fn configure_watcher_for_location(&mut self, location: &BrowseLocation, force_rewatch: bool) {
        match location {
            BrowseLocation::Local(dir) if !crate::win_shell::is_unc_server_root(dir) => {
                if let Some(host) = extract_unc_host(dir)
                    && global_net_probe().is_cached_offline(&host)
                {
                    self.watcher.stop();
                    return;
                }
                let res = if force_rewatch {
                    self.watcher.rewatch(dir.clone())
                } else {
                    self.watcher.watch(dir.clone())
                };
                if let Err(err) = res {
                    eprintln!(
                        "[shell-files] watcher failed for '{}': {err}",
                        dir.display()
                    );
                }
            }
            BrowseLocation::Local(_)
            | BrowseLocation::Home
            | BrowseLocation::Network
            | BrowseLocation::Archive(_)
            | BrowseLocation::Remote(_)
            | BrowseLocation::Portable(_)
            | BrowseLocation::TagFilter { .. }
            | BrowseLocation::SearchResults { .. }
            | BrowseLocation::GlobalSearch { .. } => {
                self.watcher.stop();
            }
        }
    }

    /// Immediately stops directory watching and cancels active listing/search tasks.
    pub fn stop_watching(&mut self) {
        self.watcher.stop();
        if let Some(tok) = self.active_list_cancel.take() {
            tok.cancel();
        }
        if let Some(tok) = self.active_search_cancel.take() {
            tok.cancel();
        }
    }

    /// Updates the set of expanded subdirectories watched alongside the active directory.
    pub fn set_extra_watched_dirs(&mut self, dirs: Vec<PathBuf>) {
        self.watcher.set_extra_dirs(dirs);
    }

    /// Launches an asynchronous cancellable streaming subdirectory search (`SR-P1-02`).
    pub fn search(&mut self, root: PathBuf, options: SearchOptions) -> u64 {
        self.search_streaming(root, options)
    }

    /// Cancels any active asynchronous search.
    pub fn cancel_search(&mut self) {
        if let Some(tok) = self.active_search_cancel.take() {
            tok.cancel();
        }
    }

    /// Computes folder size asynchronously on a background thread (via the shared volume-scoped
    /// LRU cache) and emits `FolderSizeComputed`.
    pub fn request_folder_size(&self, path: PathBuf) -> CancelToken {
        let cancel = CancelToken::new();
        let worker_cancel = cancel.clone();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            if let Ok(result) =
                shared_dir_size_cache().calculate_folder_size_cached(&path, &worker_cancel)
            {
                emit(&tx, &wake, FilesEvent::FolderSizeComputed(result));
            }
        });
        cancel
    }

    /// Decodes a Quick Look preview off the UI thread on a single latest-wins worker slot,
    /// overwriting stale queued requests and skipping superseded results to prevent thread storms.
    pub fn request_preview(&self, path: PathBuf) -> u64 {
        let request_id = self.next_preview_id.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut worker_guard) = self.preview_worker.lock()
            && worker_guard.is_none()
        {
            let slot = Arc::clone(&self.preview_slot);
            let tx = self.event_tx.clone();
            let wake = self.wake_cb.clone();
            if let Ok(handle) = thread::Builder::new()
                .name("nanofiles-preview".into())
                .spawn(move || run_preview_worker(slot, tx, wake))
            {
                *worker_guard = Some(handle);
            }
        }
        if let Ok(mut state) = self.preview_slot.state.lock() {
            state.latest_id = request_id;
            state.pending = Some((request_id, path));
            self.preview_slot.cv.notify_one();
        }
        request_id
    }

    /// Refreshes mounted volumes, OneDrive roots, WSL distros, and Known Folders asynchronously.
    pub fn refresh_volumes(&self) {
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
            let volumes = enumerate_volumes();
            let known_folders = enumerate_known_folders();
            emit(
                &tx,
                &wake,
                FilesEvent::VolumesRefreshed {
                    volumes,
                    known_folders,
                },
            );
        });
    }

    #[must_use]
    pub fn shelf(&self) -> &DropShelf {
        &self.shelf
    }

    pub fn shelf_mut(&mut self) -> &mut DropShelf {
        &mut self.shelf
    }
}

impl Drop for FilesEngine {
    fn drop(&mut self) {
        self.stop_watching();
        if let Ok(map) = self.task_cancels.lock() {
            for tok in map.values() {
                tok.cancel();
            }
        }
        if let Ok(map) = self.task_pauses.lock() {
            for flag in map.values() {
                flag.resume();
            }
        }
        if let Ok(map) = self.hash_cancels.lock() {
            for tok in map.values() {
                tok.cancel();
            }
        }
        self.shell_host.shutdown();
        self.video_host.shutdown();
        self.thumb_host.shutdown();
        self.portable_client.shutdown();
        if let Ok(mut state) = self.preview_slot.state.lock() {
            state.shutdown = true;
            state.pending = None;
            self.preview_slot.cv.notify_one();
        }
        if let Ok(mut guard) = self.preview_worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

fn default_data_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && !local.is_empty()
    {
        return PathBuf::from(local).join("NanoDock").join("nanofiles");
    }
    std::env::temp_dir().join("NanoDock").join("nanofiles")
}

fn execute_navigation(location: BrowseLocation, ctx: &NavJobCtx) {
    match location {
        BrowseLocation::Home => {
            emit_dir_result(
                ctx,
                BrowseLocation::Home,
                Ok(DirSnapshot::empty(ctx.generation, BrowseLocation::Home)),
            );
        }
        BrowseLocation::Network => {
            let res = crate::win_shell::enumerate_network_root(
                ctx.sort,
                &ctx.filter,
                ctx.generation,
            );
            emit_dir_result(ctx, BrowseLocation::Network, res);
        }
        BrowseLocation::Local(dir) => execute_local_navigation(dir, ctx),
        BrowseLocation::Archive(uri) => execute_archive_navigation(uri, ctx),
        BrowseLocation::Remote(uri) => execute_remote_navigation(uri, ctx),
        BrowseLocation::Portable(uri) => execute_portable_navigation(uri, ctx),
        BrowseLocation::TagFilter { tag_id } => execute_tag_filter_navigation(tag_id, ctx),
        BrowseLocation::SearchResults { root, query } => {
            let mut opts = SearchOptions {
                filter: ctx.filter.clone(),
                sort: ctx.sort,
                ..SearchOptions::default()
            };
            opts.filter.query = query.clone();
            let res = search_directory_streaming(
                &root,
                &opts,
                ctx.generation,
                &ctx.cancel,
                ctx.index_provider.as_deref(),
                |mut chunk| {
                    if !chunk.is_partial
                        || ctx.gen_counter.load(Ordering::Acquire) != ctx.generation
                    {
                        return;
                    }
                    apply_tags_from_store(&ctx.tag_store, &mut chunk.entries);
                    emit(&ctx.tx, &ctx.wake, FilesEvent::DirSnapshotChunk(chunk));
                },
            )
            .map(|mut snap| {
                apply_tags_from_store(&ctx.tag_store, &mut snap.entries);
                snap
            });
            emit_dir_result(ctx, BrowseLocation::SearchResults { root, query }, res);
        }
        BrowseLocation::GlobalSearch { query } => {
            let mut opts = SearchOptions {
                filter: ctx.filter.clone(),
                sort: ctx.sort,
                scope: SearchScope::Global,
                ..SearchOptions::default()
            };
            opts.filter.query = query.clone();
            let res = run_global_search_checked(
                &opts,
                ctx.generation,
                &ctx.cancel,
                ctx.index_provider.as_deref(),
                &ctx.tag_store,
            );
            emit_dir_result(ctx, BrowseLocation::GlobalSearch { query }, res);
        }
    }
}

fn execute_local_navigation(dir: PathBuf, ctx: &NavJobCtx) {
    if let Some(host) = extract_unc_host(&dir)
        && let Err(err) = probe_smb_host(&host, DEFAULT_PROBE_TIMEOUT)
    {
        emit_dir_result(ctx, BrowseLocation::Local(dir), Err(err));
        return;
    }

    let result = list_directory_progressive(
        &dir,
        ctx.sort,
        &ctx.filter,
        ctx.generation,
        Some(&ctx.cancel),
        |mut chunk| {
            if !chunk.is_partial || ctx.gen_counter.load(Ordering::Acquire) != ctx.generation {
                return;
            }
            apply_tags_from_store(&ctx.tag_store, &mut chunk.entries);
            emit(&ctx.tx, &ctx.wake, FilesEvent::DirSnapshotChunk(chunk));
        },
    );

    if ctx.gen_counter.load(Ordering::Acquire) != ctx.generation {
        return;
    }

    match result {
        Ok(mut snapshot) => {
            if !snapshot.is_network_path {
                populate_symlink_targets(&mut snapshot.entries, MAX_SYMLINK_TARGETS_PER_DIR);
            }
            apply_tags_from_store(&ctx.tag_store, &mut snapshot.entries);

            let vcs_claim = (!snapshot.is_network_path)
                .then(|| {
                    claim_vcs_scan_slot(&dir, &ctx.vcs_throttle)
                        .map(|repo_root| (repo_root, snapshot.entries.clone()))
                })
                .flatten();

            emit(&ctx.tx, &ctx.wake, FilesEvent::DirLoaded(snapshot));

            if let Some((repo_root, entries)) = vcs_claim
                && ctx.gen_counter.load(Ordering::Acquire) == ctx.generation
            {
                run_claimed_vcs_scan_for_dir(
                    dir,
                    repo_root,
                    Some(entries),
                    &ctx.vcs_throttle,
                    &ctx.tx,
                    &ctx.wake,
                );
            }
        }
        Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
        Err(err) => emit(
            &ctx.tx,
            &ctx.wake,
            FilesEvent::DirLoadError {
                generation: ctx.generation,
                location: BrowseLocation::Local(dir),
                error: err.to_string(),
            },
        ),
    }
}

fn execute_archive_navigation(uri: ArchiveUri, ctx: &NavJobCtx) {
    let res = list_archive_dir_checked(
        &uri,
        Codepage::Auto,
        ctx.sort,
        &ctx.filter,
        ctx.generation,
    );
    if ctx.gen_counter.load(Ordering::Acquire) != ctx.generation {
        return;
    }
    match res {
        Ok(ArchiveListResult::Ok(snapshot)) => {
            emit(&ctx.tx, &ctx.wake, FilesEvent::DirLoaded(snapshot));
        }
        Ok(ArchiveListResult::PasswordRequired { reason }) => {
            emit(
                &ctx.tx,
                &ctx.wake,
                FilesEvent::ArchivePasswordRequired {
                    generation: ctx.generation,
                    uri,
                    reason,
                },
            );
        }
        Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
        Err(err) => emit(
            &ctx.tx,
            &ctx.wake,
            FilesEvent::DirLoadError {
                generation: ctx.generation,
                location: BrowseLocation::Archive(uri),
                error: err.to_string(),
            },
        ),
    }
}

fn execute_remote_navigation(uri: RemoteUri, ctx: &NavJobCtx) {
    let profile = ctx
        .remote_profiles
        .lock()
        .ok()
        .and_then(|store| store.find(&uri.connection_id).cloned());
    let Some(profile) = profile else {
        let err = io::Error::new(
            io::ErrorKind::NotFound,
            format!("remote connection '{}' not found", uri.connection_id),
        );
        emit_dir_result(ctx, BrowseLocation::Remote(uri), Err(err));
        return;
    };
    let cred_store = match ctx.remote_credentials.lock() {
        Ok(guard) => Arc::clone(&*guard),
        Err(_) => {
            let err = io::Error::other("remote credential store lock poisoned");
            emit_dir_result(ctx, BrowseLocation::Remote(uri), Err(err));
            return;
        }
    };
    let res = list_remote_snapshot(
        &uri,
        &profile,
        cred_store.as_ref(),
        ctx.sort,
        &ctx.filter,
        ctx.generation,
    );
    emit_dir_result(ctx, BrowseLocation::Remote(uri), res);
}

fn execute_portable_navigation(uri: PortableUri, ctx: &NavJobCtx) {
    let res = ctx
        .portable_client
        .list_snapshot(&uri, ctx.sort, &ctx.filter, ctx.generation);
    emit_dir_result(ctx, BrowseLocation::Portable(uri), res);
}

fn execute_tag_filter_navigation(tag_id: String, ctx: &NavJobCtx) {
    let store_copy = ctx.tag_store.lock().ok().map(|guard| guard.clone());
    let snapshot = match store_copy {
        Some(store) => store.build_tag_snapshot(&tag_id, ctx.sort, &ctx.filter, ctx.generation),
        None => DirSnapshot::empty(ctx.generation, BrowseLocation::TagFilter { tag_id }),
    };
    if ctx.gen_counter.load(Ordering::Acquire) == ctx.generation {
        emit(&ctx.tx, &ctx.wake, FilesEvent::DirLoaded(snapshot));
    }
}

fn emit_dir_result(ctx: &NavJobCtx, location: BrowseLocation, result: io::Result<DirSnapshot>) {
    if ctx.gen_counter.load(Ordering::Acquire) != ctx.generation {
        return;
    }
    match result {
        Ok(snapshot) => emit(&ctx.tx, &ctx.wake, FilesEvent::DirLoaded(snapshot)),
        Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
        Err(err) => emit(
            &ctx.tx,
            &ctx.wake,
            FilesEvent::DirLoadError {
                generation: ctx.generation,
                location,
                error: err.to_string(),
            },
        ),
    }
}

fn populate_symlink_targets(entries: &mut [FileEntry], max_count: usize) {
    let mut resolved = 0usize;
    for entry in entries {
        if entry.kind == FileKind::Symlink && entry.link_target.is_none() {
            if resolved >= max_count {
                break;
            }
            entry.link_target = read_reparse_target(&entry.path);
            resolved += 1;
        }
    }
}

fn run_preview_worker(
    slot: Arc<PreviewSlot>,
    tx: mpsc::Sender<FilesEvent>,
    wake: Option<FilesWakeCallback>,
) {
    loop {
        let (request_id, path) = {
            let Ok(mut state) = slot.state.lock() else {
                break;
            };
            while state.pending.is_none() && !state.shutdown {
                match slot.cv.wait(state) {
                    Ok(g) => state = g,
                    Err(_) => return,
                }
            }
            if state.shutdown {
                break;
            }
            let Some(job) = state.pending.take() else {
                continue;
            };
            job
        };

        let result = load_preview_with_options(&path, false);
        let is_still_latest = slot
            .state
            .lock()
            .ok()
            .is_some_and(|s| !s.shutdown && s.latest_id == request_id);
        if !is_still_latest {
            continue;
        }
        match result {
            Ok(content) => emit(
                &tx,
                &wake,
                FilesEvent::PreviewReady {
                    request_id,
                    path,
                    content,
                },
            ),
            Err(err) => emit(
                &tx,
                &wake,
                FilesEvent::PreviewError {
                    request_id,
                    path,
                    error: err.to_string(),
                },
            ),
        }
    }
}

pub(super) fn emit(
    tx: &mpsc::Sender<FilesEvent>,
    wake: &Option<FilesWakeCallback>,
    event: FilesEvent,
) {
    invalidate_dir_size_cache_for_event(&event);
    let _ = tx.send(event);
    if let Some(cb) = wake {
        cb();
    }
}
