//! Cancellable recursive subdirectory search and on-demand folder size computation.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use serde::{Deserialize, Serialize};

use crate::model::{BrowseLocation, DirSnapshot, FileEntry, FilterSpec, SortSpec};
use crate::ops::CancelToken;

use super::natural_sort::{CompiledFilter, sort_entries};
use super::win32_enum::{enumerate_raw_dir_stream, is_network_path};

/// Configuration for recursive directory search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchOptions {
    pub filter: FilterSpec,
    pub max_results: usize,
    pub max_depth: usize,
    pub sort: SortSpec,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            filter: FilterSpec::default(),
            max_results: 2_000,
            max_depth: 16,
            sort: SortSpec::default(),
        }
    }
}

/// Aggregated result from an on-demand folder size calculation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSizeResult {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
    pub cancelled: bool,
}

/// Optional instant index provider (e.g. NanoSearch) accelerating subdirectory search under
/// indexed local volumes, with transparent fallback to filesystem BFS traversal.
pub trait IndexSearchProvider: Send + Sync {
    /// Queries the live index under `root`. Returns `None` when `root` is unindexed or disabled,
    /// instructing `shell-files` to fall back to the standard BFS scanner.
    fn search_indexed(&self, root: &Path, options: &SearchOptions) -> Option<Vec<FileEntry>>;
}

/// Performs a bounded, cancellable breadth-first search under `root`, filtering raw Win32 entries
/// before materializing `FileEntry` instances.
pub fn search_directory(
    root: &Path,
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
) -> io::Result<DirSnapshot> {
    search_directory_with_provider(root, options, generation, cancel, None)
}

/// Performs a bounded, cancellable subdirectory search under `root`, consulting `provider`
/// first when `root` is a local path before falling back to streaming breadth-first traversal.
pub fn search_directory_with_provider(
    root: &Path,
    options: &SearchOptions,
    generation: u64,
    cancel: &CancelToken,
    provider: Option<&dyn IndexSearchProvider>,
) -> io::Result<DirSnapshot> {
    let compiled = CompiledFilter::new(&options.filter);
    let network = is_network_path(root);
    let limit = options.max_results.max(1);
    if !network
        && let Some(idx) = provider
        && !cancel.is_cancelled()
        && let Some(mut indexed) = idx.search_indexed(root, options)
    {
        indexed.retain(|entry| compiled.matches_entry(entry));
        let truncated = indexed.len() >= limit;
        indexed.truncate(limit);
        sort_entries(&mut indexed, options.sort);
        let total_count = indexed.len();
        let total_size_bytes = indexed.iter().filter_map(|e| e.size_bytes).sum();
        return Ok(DirSnapshot {
            generation,
            location: BrowseLocation::SearchResults {
                root: root.to_path_buf(),
                query: options.filter.query.clone(),
            },
            entries: indexed,
            total_count,
            total_size_bytes,
            is_network_path: false,
            truncated,
            is_partial: false,
        });
    }
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((root.to_path_buf(), 0));

    let mut matches = Vec::new();
    let mut truncated = false;

    while let Some((dir, depth)) = queue.pop_front() {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "search cancelled"));
        }
        let res = enumerate_raw_dir_stream(&dir, Some(cancel), |item| {
            let is_dir = item.is_dir();
            let is_hidden = item.is_hidden();
            let is_system = item.is_system();
            let can_descend = is_dir
                && !item.is_symlink()
                && depth < options.max_depth
                && (compiled.show_hidden() || (!is_hidden && !is_system));
            let attr_ok = compiled.matches_attrs_and_size(
                is_dir,
                item.file_size(),
                is_hidden,
                is_system,
            );
            if !can_descend && !attr_ok {
                return ControlFlow::Continue(());
            }

            let (os_name, name) = item.decode_name();
            if can_descend {
                queue.push_back((dir.join(&os_name), depth + 1));
            }
            if attr_ok && compiled.matches_name_and_ext(&name, is_dir) {
                matches.push(item.into_file_entry(&dir, &os_name, name));
                if matches.len() >= limit {
                    truncated = true;
                    return ControlFlow::Break(());
                }
            }
            ControlFlow::Continue(())
        });

        match res {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => return Err(err),
            // Skip unreadable subdirectories gracefully during recursive search.
            Err(_) if depth > 0 => continue,
            Err(err) => return Err(err),
        }
        if truncated {
            break;
        }
    }

    sort_entries(&mut matches, options.sort);
    let total_count = matches.len();
    let total_size_bytes = matches.iter().filter_map(|e| e.size_bytes).sum();

    Ok(DirSnapshot {
        generation,
        location: BrowseLocation::SearchResults {
            root: root.to_path_buf(),
            query: options.filter.query.clone(),
        },
        entries: matches,
        total_count,
        total_size_bytes,
        is_network_path: network,
        truncated,
        is_partial: false,
    })
}

/// Runs `search_directory` on a dedicated background thread and returns a single-shot receiver.
#[must_use]
pub fn search_directory_async(
    root: PathBuf,
    options: SearchOptions,
    generation: u64,
    cancel: CancelToken,
) -> mpsc::Receiver<io::Result<DirSnapshot>> {
    search_directory_async_with_provider(root, options, generation, cancel, None)
}

/// Runs `search_directory_with_provider` on a dedicated background thread.
#[must_use]
pub fn search_directory_async_with_provider(
    root: PathBuf,
    options: SearchOptions,
    generation: u64,
    cancel: CancelToken,
    provider: Option<Arc<dyn IndexSearchProvider>>,
) -> mpsc::Receiver<io::Result<DirSnapshot>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("nanofiles-search".into())
        .spawn(move || {
            let res = search_directory_with_provider(
                &root,
                &options,
                generation,
                &cancel,
                provider.as_deref(),
            );
            let _ = tx.send(res);
        });
    rx
}

/// Recursively computes total byte size and item counts of `root`, skipping symlink cycles
/// with zero `FileEntry` construction overhead.
pub fn calculate_folder_size(
    root: &Path,
    cancel: &CancelToken,
) -> io::Result<FolderSizeResult> {
    let mut stack = vec![root.to_path_buf()];
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let mut dir_count = 0usize;

    while let Some(dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Ok(FolderSizeResult {
                path: root.to_path_buf(),
                total_bytes,
                file_count,
                dir_count,
                cancelled: true,
            });
        }

        let res = enumerate_raw_dir_stream(&dir, Some(cancel), |item| {
            if item.is_dir() {
                dir_count += 1;
                if !item.is_symlink() {
                    let os_name = OsString::from_wide(item.name_utf16);
                    stack.push(dir.join(os_name));
                }
            } else {
                file_count += 1;
                total_bytes = total_bytes.saturating_add(item.size_bytes);
            }
            ControlFlow::Continue(())
        });

        match res {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                return Ok(FolderSizeResult {
                    path: root.to_path_buf(),
                    total_bytes,
                    file_count,
                    dir_count,
                    cancelled: true,
                });
            }
            Err(_) if dir != root => continue,
            Err(err) => return Err(err),
        }
    }

    Ok(FolderSizeResult {
        path: root.to_path_buf(),
        total_bytes,
        file_count,
        dir_count,
        cancelled: false,
    })
}

/// Runs `calculate_folder_size` asynchronously on a background thread.
#[must_use]
pub fn calculate_folder_size_async(
    root: PathBuf,
    cancel: CancelToken,
) -> mpsc::Receiver<io::Result<FolderSizeResult>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("nanofiles-folder-size".into())
        .spawn(move || {
            let res = calculate_folder_size(&root, &cancel);
            let _ = tx.send(res);
        });
    rx
}
