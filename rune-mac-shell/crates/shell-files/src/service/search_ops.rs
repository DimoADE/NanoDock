//! `FilesEngine` search, index-accelerated child folder sizing, and Smart Folder orchestration
//! (`SR-P0-01`, `SR-P0-02`, `SR-P1-01`, `SR-P1-02`, `SR-P1-03`, `SR-P2-01`, `SR-P2-02`, `SR-P2-03`).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::fs_listing::dir_size_cache::shared_dir_size_cache;
use crate::fs_listing::smart_folders::SmartFolderStore;
use crate::fs_listing::{
    IndexSearchProvider, SearchOptions, search_archive_entries, search_directory_streaming,
    search_entries_in_memory, search_global_with_provider,
};
use crate::model::{
    ArchiveUri, BrowseLocation, DirDeltaOp, DirSnapshot, FileEntry, SearchScope, SmartFolderDef,
};
use crate::ops::CancelToken;
use crate::tags::TagStore;

use super::engine::{FilesEngine, emit};
use super::events::FilesEvent;
use super::vfs_ops::apply_tags_from_store;

impl FilesEngine {
    fn begin_search(&mut self) -> (u64, CancelToken) {
        self.cancel_search();
        let generation = self.search_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let cancel = CancelToken::new();
        self.active_search_cancel = Some(cancel.clone());
        (generation, cancel)
    }

    /// Launches a streaming subdirectory search under `root`, emitting incremental
    /// `FilesEvent::SearchSnapshotChunk` batches (with attached color tags) before the final
    /// `FilesEvent::SearchCompleted` snapshot (`SR-P0-01`, `SR-P1-01`, `SR-P1-02`, `SR-P1-03`).
    pub fn search_streaming(&mut self, root: PathBuf, options: SearchOptions) -> u64 {
        let (generation, cancel) = self.begin_search();
        let gen_counter = Arc::clone(&self.search_generation);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let provider = self.index_provider.clone();
        let tag_store = Arc::clone(&self.tag_store);

        self.worker_pool.submit(move || {
            let res = search_directory_streaming(
                &root,
                &options,
                generation,
                &cancel,
                provider.as_deref(),
                |mut chunk| {
                    if !chunk.is_partial || gen_counter.load(Ordering::Acquire) != generation {
                        return;
                    }
                    apply_tags_from_store(&tag_store, &mut chunk.entries);
                    emit(&tx, &wake, FilesEvent::SearchSnapshotChunk(chunk));
                },
            );
            if gen_counter.load(Ordering::Acquire) != generation {
                return;
            }
            match res {
                Ok(mut snapshot) => {
                    apply_tags_from_store(&tag_store, &mut snapshot.entries);
                    emit(&tx, &wake, FilesEvent::SearchCompleted(snapshot));
                }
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

    /// Executes an asynchronous all-volume ("This PC") search via the attached
    /// [`IndexSearchProvider`], emitting `FilesEvent::SearchError` if the index is unavailable or
    /// not yet ready (`SR-P0-02`).
    pub fn search_global(&mut self, mut options: SearchOptions) -> u64 {
        let (generation, cancel) = self.begin_search();
        options.scope = SearchScope::Global;

        let gen_counter = Arc::clone(&self.search_generation);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let provider = self.index_provider.clone();
        let tag_store = Arc::clone(&self.tag_store);

        self.worker_pool.submit(move || {
            let res = run_global_search_checked(
                &options,
                generation,
                &cancel,
                provider.as_deref(),
                &tag_store,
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

    /// Searches entries inside a mounted archive (`uri`) off the UI thread using the unified query
    /// DSL and fuzzy fallback (`SR-P2-03`).
    pub fn search_archive(&mut self, uri: ArchiveUri, options: SearchOptions) -> u64 {
        let (generation, cancel) = self.begin_search();
        let gen_counter = Arc::clone(&self.search_generation);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.worker_pool.submit(move || {
            let res = search_archive_entries(&uri, &options, generation, &cancel);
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

    /// Filters and ranks an in-memory entry list (remote SFTP/WebDAV/FTP, portable MTP, or tag
    /// views) off the UI thread using the unified query DSL and fuzzy fallback (`SR-P2-03`).
    pub fn search_in_memory(
        &mut self,
        location: BrowseLocation,
        entries: Vec<FileEntry>,
        options: SearchOptions,
    ) -> u64 {
        let (generation, cancel) = self.begin_search();
        let gen_counter = Arc::clone(&self.search_generation);
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();

        self.worker_pool.submit(move || {
            if cancel.is_cancelled() || gen_counter.load(Ordering::Acquire) != generation {
                return;
            }
            let snapshot = search_entries_in_memory(location, &entries, &options, generation);
            if cancel.is_cancelled() || gen_counter.load(Ordering::Acquire) != generation {
                return;
            }
            emit(&tx, &wake, FilesEvent::SearchCompleted(snapshot));
        });
        generation
    }

    /// Computes recursive sizes for direct child directories under `parent` (`SR-P2-01`).
    ///
    /// - Fast path: queries the attached `IndexSearchProvider` with zero disk I/O and emits
    ///   `FilesEvent::ChildDirSizesComputed { parent, sizes, from_index: true }`.
    /// - Fallback path: evaluates `fallback_dirs` through `shared_dir_size_cache()` (LRU hit or
    ///   HDD-fair serialized walk) and emits `ChildDirSizesComputed { .., from_index: false }`.
    pub fn request_child_dir_sizes(
        &self,
        parent: PathBuf,
        fallback_dirs: Vec<PathBuf>,
    ) -> CancelToken {
        let cancel = CancelToken::new();
        let worker_cancel = cancel.clone();
        let tx = self.event_tx.clone();
        let wake = self.wake_cb.clone();
        let provider = self.index_provider.clone();

        self.worker_pool.submit(move || {
            if worker_cancel.is_cancelled() {
                return;
            }
            if let Some(idx) = provider.as_deref()
                && idx.is_ready()
                && let Some(sizes) = idx.query_child_dir_sizes(&parent)
            {
                if !worker_cancel.is_cancelled() {
                    emit(
                        &tx,
                        &wake,
                        FilesEvent::ChildDirSizesComputed {
                            parent,
                            sizes,
                            from_index: true,
                        },
                    );
                }
                return;
            }

            let cache = shared_dir_size_cache();
            let mut sizes = Vec::with_capacity(fallback_dirs.len());
            for dir in fallback_dirs {
                if worker_cancel.is_cancelled() {
                    return;
                }
                match cache.calculate_folder_size_cached(&dir, &worker_cancel) {
                    Ok(res) if !res.cancelled => sizes.push(res),
                    Ok(_) => return,
                    Err(_) => {}
                }
            }
            if !worker_cancel.is_cancelled() {
                emit(
                    &tx,
                    &wake,
                    FilesEvent::ChildDirSizesComputed {
                        parent,
                        sizes,
                        from_index: false,
                    },
                );
            }
        });
        cancel
    }

    /// Invalidates cached folder sizes for `path` and all of its ancestor directories (`SR-P2-01`).
    pub fn invalidate_dir_size_cache(&self, path: &Path) {
        shared_dir_size_cache().invalidate_path_and_ancestors(path);
    }

    /// Returns all persisted dynamic Smart Folders (`SR-P2-02`).
    #[must_use]
    pub fn smart_folders(&self) -> Vec<SmartFolderDef> {
        self.smart_folders
            .lock()
            .map_or_else(|_| Vec::new(), |store| store.list().to_vec())
    }

    /// Inserts or updates a Smart Folder, atomically persists `smart_folders.json`, and emits
    /// `FilesEvent::SmartFoldersUpdated` (`SR-P2-02`).
    pub fn save_smart_folder(&mut self, def: SmartFolderDef) -> io::Result<()> {
        let updated = {
            let mut store = self
                .smart_folders
                .lock()
                .map_err(|_| io::Error::other("smart folder store lock poisoned"))?;
            store.upsert(def)?;
            store.list().to_vec()
        };
        emit(
            &self.event_tx,
            &self.wake_cb,
            FilesEvent::SmartFoldersUpdated(updated),
        );
        Ok(())
    }

    /// Removes the Smart Folder identified by `id`, persists the change, and emits
    /// `FilesEvent::SmartFoldersUpdated` if an entry was removed (`SR-P2-02`).
    pub fn remove_smart_folder(&mut self, id: &str) -> io::Result<bool> {
        let (removed, updated) = {
            let mut store = self
                .smart_folders
                .lock()
                .map_err(|_| io::Error::other("smart folder store lock poisoned"))?;
            let removed = store.remove(id)?;
            (removed, store.list().to_vec())
        };
        if removed {
            emit(
                &self.event_tx,
                &self.wake_cb,
                FilesEvent::SmartFoldersUpdated(updated),
            );
        }
        Ok(removed)
    }
}

pub(super) fn load_smart_folder_store(data_dir: &Path) -> SmartFolderStore {
    let path = data_dir.join("smart_folders.json");
    match SmartFolderStore::load(path.clone()) {
        Ok(store) => store,
        Err(err) => {
            eprintln!(
                "[shell-files] smart folder store load failed at '{}': {err}; falling back to empty",
                path.display()
            );
            SmartFolderStore::empty(path)
        }
    }
}

pub(super) fn run_global_search_checked(
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
    provider: Option<&dyn IndexSearchProvider>,
    tag_store: &Arc<Mutex<TagStore>>,
) -> io::Result<DirSnapshot> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "search cancelled",
        ));
    }
    let Some(idx) = provider.filter(|p| p.is_ready()) else {
        return Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "global search index is not ready",
        ));
    };
    let mut snapshot = search_global_with_provider(options, generation, cancel, Some(idx))?;
    apply_tags_from_store(tag_store, &mut snapshot.entries);
    Ok(snapshot)
}

pub(super) fn invalidate_dir_size_cache_for_event(event: &FilesEvent) {
    match event {
        FilesEvent::DirectoryChanged(dir) => {
            shared_dir_size_cache().invalidate_path_and_ancestors(dir);
        }
        FilesEvent::DirDeltaApplied(batch) => {
            let cache = shared_dir_size_cache();
            cache.invalidate_path_and_ancestors(&batch.dir);
            for op in &batch.ops {
                match op {
                    DirDeltaOp::Upsert(entry) => {
                        cache.invalidate_path_and_ancestors(&entry.path);
                    }
                    DirDeltaOp::Remove { path } => {
                        cache.invalidate_path_and_ancestors(path);
                    }
                    DirDeltaOp::Rename { from, to } => {
                        cache.invalidate_path_and_ancestors(from);
                        cache.invalidate_path_and_ancestors(&to.path);
                    }
                }
            }
        }
        _ => {}
    }
}
