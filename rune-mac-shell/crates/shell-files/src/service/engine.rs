//! Core `FilesEngine` facade: navigation, generation gating, watcher, search, sizing, preview,
//! volumes, and Drop Shelf accessors.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use crate::archive::list_archive_dir;
use crate::fs_listing::{
    IndexSearchProvider, SearchOptions, calculate_folder_size, list_directory,
    search_directory_with_provider,
};
use crate::model::{BrowseLocation, FilterSpec, SortSpec};
use crate::ops::{CancelToken, UndoStack};
use crate::preview::load_preview;
use crate::shelf::DropShelf;
use crate::watcher::DebouncedDirWatcher;
use crate::win_shell::{StaShellWorker, enumerate_known_folders, enumerate_volumes};

use super::events::{FilesEvent, FilesWakeCallback};

struct PreviewSlotState {
    pending: Option<(u64, PathBuf)>,
    latest_id: u64,
    shutdown: bool,
}

struct PreviewSlot {
    state: Mutex<PreviewSlotState>,
    cv: Condvar,
}

/// Small bounded reusable worker pool replacing per-navigation/search/size/volume `spawn` calls.
/// Jobs share a FIFO queue across a fixed number of named threads and are joined on `Drop`.
const ENGINE_WORKER_THREADS: usize = 4;

type PoolJob = Box<dyn FnOnce() + Send + 'static>;

struct WorkerPoolShared {
    queue: Mutex<VecDeque<PoolJob>>,
    cv: Condvar,
    shutdown: AtomicBool,
}

struct WorkerPool {
    shared: Arc<WorkerPoolShared>,
    workers: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    fn new(threads: usize) -> Self {
        let shared = Arc::new(WorkerPoolShared {
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
        });
        let workers = (0..threads.max(1))
            .filter_map(|idx| {
                let shared = Arc::clone(&shared);
                thread::Builder::new()
                    .name(format!("nanofiles-worker-{idx}"))
                    .spawn(move || worker_pool_loop(&shared))
                    .ok()
            })
            .collect();
        Self { shared, workers }
    }

    fn submit(&self, job: impl FnOnce() + Send + 'static) {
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

/// High-level facade for all NanoFiles background I/O and system integrations.
pub struct FilesEngine {
    pub(super) generation: Arc<AtomicU64>,
    pub(super) search_generation: Arc<AtomicU64>,
    pub(super) next_task_id: Arc<AtomicU64>,
    pub(super) next_preview_id: Arc<AtomicU64>,
    preview_slot: Arc<PreviewSlot>,
    preview_worker: Mutex<Option<JoinHandle<()>>>,
    worker_pool: WorkerPool,
    pub(super) active_list_cancel: Option<CancelToken>,
    pub(super) active_search_cancel: Option<CancelToken>,
    pub(super) task_cancels: Arc<Mutex<HashMap<u64, CancelToken>>>,
    pub(super) undo_stack: Arc<Mutex<UndoStack>>,
    pub(super) shelf: DropShelf,
    pub(super) watcher: DebouncedDirWatcher,
    pub(super) sta_worker: Arc<StaShellWorker>,
    pub(super) event_tx: mpsc::Sender<FilesEvent>,
    pub(super) event_rx: mpsc::Receiver<FilesEvent>,
    pub(super) wake_cb: Option<FilesWakeCallback>,
    pub(super) index_provider: Option<Arc<dyn IndexSearchProvider>>,
}

impl FilesEngine {
    /// Creates a new `FilesEngine` with its private STA Shell worker and inactive watcher.
    pub fn new(wake_cb: Option<FilesWakeCallback>) -> io::Result<Self> {
        let (event_tx, event_rx) = mpsc::channel();
        let watch_tx = event_tx.clone();
        let watch_wake = wake_cb.clone();
        let watcher = DebouncedDirWatcher::new(Box::new(move |dir| {
            emit(&watch_tx, &watch_wake, FilesEvent::DirectoryChanged(dir));
        }));
        let sta_worker = Arc::new(StaShellWorker::spawn()?);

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
            worker_pool: WorkerPool::new(ENGINE_WORKER_THREADS),
            active_list_cancel: None,
            active_search_cancel: None,
            task_cancels: Arc::new(Mutex::new(HashMap::new())),
            undo_stack: Arc::new(Mutex::new(UndoStack::new())),
            shelf: DropShelf::new(),
            watcher,
            sta_worker,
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

        match &location {
            BrowseLocation::Local(dir) if !crate::win_shell::is_unc_server_root(dir) => {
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
            | BrowseLocation::SearchResults { .. } => {
                self.watcher.stop();
            }
        }

        let gen_counter = Arc::clone(&self.generation);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let provider = self.index_provider.clone();
        self.worker_pool.submit(move || {
                let result = match &location {
                    BrowseLocation::Home => Ok(crate::model::DirSnapshot::empty(generation, BrowseLocation::Home)),
                    BrowseLocation::Network => {
                        crate::win_shell::enumerate_network_root(sort, &filter, generation)
                    }
                    BrowseLocation::Local(dir) => {
                        list_directory(dir, sort, &filter, generation, Some(&cancel))
                    }
                    BrowseLocation::Archive(uri) => {
                        list_archive_dir(uri, sort, &filter, generation)
                    }
                    BrowseLocation::SearchResults { root, query } => {
                        let mut opts = SearchOptions {
                            filter: filter.clone(),
                            sort,
                            ..SearchOptions::default()
                        };
                        opts.filter.query = query.clone();
                        search_directory_with_provider(
                            root,
                            &opts,
                            generation,
                            &cancel,
                            provider.as_deref(),
                        )
                    }
                };
                if gen_counter.load(Ordering::Acquire) != generation {
                    return;
                }
                match result {
                    Ok(snapshot) => emit(&tx, &wake, FilesEvent::DirLoaded(snapshot)),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => emit(
                        &tx,
                        &wake,
                        FilesEvent::DirLoadError {
                            generation,
                            location,
                            error: err.to_string(),
                        },
                    ),
                }
            });

        generation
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

    /// Launches an asynchronous cancellable subdirectory search.
    pub fn search(&mut self, root: PathBuf, options: SearchOptions) -> u64 {
        self.cancel_search();
        let generation = self.search_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let cancel = CancelToken::new();
        self.active_search_cancel = Some(cancel.clone());

        let gen_counter = Arc::clone(&self.search_generation);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let provider = self.index_provider.clone();
        self.worker_pool.submit(move || {
                let res = search_directory_with_provider(
                    &root,
                    &options,
                    generation,
                    &cancel,
                    provider.as_deref(),
                );
                if gen_counter.load(Ordering::Acquire) != generation {
                    return;
                }
                match res {
                    Ok(snapshot) => emit(&tx, &wake, FilesEvent::SearchCompleted(snapshot)),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => emit(
                        &tx,
                        &wake,
                        FilesEvent::SearchError {
                            generation,
                            error: err.to_string(),
                        },
                    ),
                }
            });
        generation
    }

    /// Cancels any active asynchronous search.
    pub fn cancel_search(&mut self) {
        if let Some(tok) = self.active_search_cancel.take() {
            tok.cancel();
        }
    }

    /// Computes folder size asynchronously on a background thread and emits `FolderSizeComputed`.
    pub fn request_folder_size(&self, path: PathBuf) -> CancelToken {
        let cancel = CancelToken::new();
        let worker_cancel = cancel.clone();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        self.worker_pool.submit(move || {
                if let Ok(result) = calculate_folder_size(&path, &worker_cancel) {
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

    /// Refreshes mounted volumes, OneDrive roots, and Known Folders asynchronously.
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

        let result = load_preview(&path);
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
    let _ = tx.send(event);
    if let Some(cb) = wake {
        cb();
    }
}
