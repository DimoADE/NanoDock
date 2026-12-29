//! High-throughput local directory enumeration via `GetFileInformationByHandleEx` (`FS-P1-01`)
//! and progressive streaming directory snapshots (`FS-P0-01`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::io;
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF, ERROR_INVALID_FUNCTION,
    ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileFullDirectoryInfo, FileFullDirectoryRestartInfo,
    GetFileInformationByHandleEx, OPEN_EXISTING,
};
use windows::core::PCWSTR;

use crate::model::path_ext::encode_wide_extended_path;
use crate::model::{
    BrowseLocation, CloudFileState, DirSnapshot, FileEntry, FilterSpec, SortColumn, SortOrder,
    SortSpec, is_wsl_path,
};
use crate::ops::CancelToken;
use crate::win_shell::cloud::{
    cloud_state_from_attributes_and_tag, is_symlink_or_junction_tag, read_reparse_target,
};

use super::natural_sort::{CompiledFilter, natural_cmp, sort_entries};
use super::win32_enum::{enumerate_raw_dir_stream, is_network_path};

/// Raw kernel read buffer size (64 KiB, 8-byte aligned via `Vec<u64>`).
pub const HANDLE_ENUM_BUFFER_BYTES: usize = 65_536;
const CHUNK_U64_LEN: usize = HANDLE_ENUM_BUFFER_BYTES / std::mem::size_of::<u64>();
const PIPELINE_ACTIVATE_CHUNKS: usize = 4;
const MAX_CONV_WORKERS: usize = 2;
const MAX_IN_FLIGHT_CHUNKS: usize = 8;
const SLOW_READ_THRESHOLD: Duration = Duration::from_millis(5);

const FIRST_CHUNK_ENTRIES: usize = 256;
const FIRST_CHUNK_DELAY: Duration = Duration::from_millis(35);
const PROGRESSIVE_BATCH_ENTRIES: usize = 4_096;
const PROGRESSIVE_BATCH_DELAY: Duration = Duration::from_millis(45);
const PROGRESSIVE_PREVIEW_MAX_ENTRIES: usize = 2_048;
const PARALLEL_SORT_THRESHOLD: usize = 8_192;
const MAX_INLINE_SYMLINK_RESOLVE: usize = 128;

const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
const TICKS_PER_SEC: i64 = 10_000_000;

/// RAII guard for a Win32 directory handle opened via `CreateFileW`.
struct DirHandle(HANDLE);

impl Drop for DirHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was opened by `CreateFileW` and is closed exactly once here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

enum HandleEnumOutcome {
    Completed,
    UnsupportedVolume,
}

/// Returns `true` when `dir` is eligible for direct Win32 handle-based bulk enumeration
/// (`CreateFileW` + `GetFileInformationByHandleEx`). UNC shares, mapped network drives,
/// and WSL paths use the `FindFirstFileExW` path instead.
#[must_use]
pub fn can_use_handle_enum(dir: &Path) -> bool {
    !is_network_path(dir)
        && !crate::win_shell::is_unc_server_root(dir)
        && !is_wsl_path(dir)
}

/// High-throughput synchronous local directory listing using 64 KiB `GetFileInformationByHandleEx`
/// bulk reads, overlapping conversion workers for large directories, and transparent fallback to
/// `FindFirstFileExW` on unsupported volumes.
pub fn list_directory_handle(
    dir: &Path,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
    cancel: Option<&CancelToken>,
) -> io::Result<DirSnapshot> {
    list_directory_impl::<fn(DirSnapshot)>(dir, sort, filter, generation, cancel, None)
}

/// Progressive streaming directory enumerator (`FS-P0-01` + `FS-P1-01`):
/// - Emits the first partial [`DirSnapshot`] (`is_partial: true`) once 256 entries are collected
///   or after 35 ms if at least one entry is ready.
/// - Emits incremental partial snapshots every 4,096 new entries or 45 ms thereafter.
/// - Sorts all collected entries (using two-thread parallel merge sort above 8,192 items) and
///   emits + returns the final [`DirSnapshot`] (`is_partial: false`).
/// - Transparently falls back to `win32_enum::enumerate_raw_dir_stream` for UNC shares or
///   volumes that do not support `FileFullDirectoryInfo`.
pub fn list_directory_progressive<F>(
    dir: &Path,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
    cancel: Option<&CancelToken>,
    on_chunk: F,
) -> io::Result<DirSnapshot>
where
    F: FnMut(DirSnapshot),
{
    list_directory_impl(dir, sort, filter, generation, cancel, Some(on_chunk))
}

fn list_directory_impl<F>(
    dir: &Path,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
    cancel: Option<&CancelToken>,
    mut on_chunk: Option<F>,
) -> io::Result<DirSnapshot>
where
    F: FnMut(DirSnapshot),
{
    if crate::win_shell::is_unc_server_root(dir) {
        let snap = crate::win_shell::enumerate_unc_server_shares(dir, sort, filter, generation)?;
        if let Some(cb) = on_chunk.as_mut() {
            cb(snap.clone());
        }
        return Ok(snap);
    }

    let compiled = CompiledFilter::new(filter);
    let network = is_network_path(dir);
    let mut acc = ProgressiveAccumulator::new(dir, generation, network, on_chunk);

    let used_handle = if can_use_handle_enum(dir) {
        match enumerate_with_handle(dir, &compiled, cancel, &mut acc)? {
            HandleEnumOutcome::Completed => true,
            HandleEnumOutcome::UnsupportedVolume => false,
        }
    } else {
        false
    };

    if !used_handle {
        enumerate_via_find_fallback(dir, &compiled, !network, cancel, &mut acc)?;
    }

    if cancel.is_some_and(CancelToken::is_cancelled) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "listing cancelled",
        ));
    }

    Ok(acc.finish(sort))
}

struct ProgressiveAccumulator<'a, F> {
    dir: &'a Path,
    generation: u64,
    is_network: bool,
    entries: Vec<FileEntry>,
    total_size_bytes: u64,
    emitted_first: bool,
    last_emit_count: usize,
    started_at: Instant,
    last_emit_at: Instant,
    on_chunk: Option<F>,
}

impl<'a, F> ProgressiveAccumulator<'a, F>
where
    F: FnMut(DirSnapshot),
{
    fn new(dir: &'a Path, generation: u64, is_network: bool, on_chunk: Option<F>) -> Self {
        let now = Instant::now();
        Self {
            dir,
            generation,
            is_network,
            entries: Vec::with_capacity(256),
            total_size_bytes: 0,
            emitted_first: false,
            last_emit_count: 0,
            started_at: now,
            last_emit_at: now,
            on_chunk,
        }
    }

    fn push_batch(&mut self, batch: Vec<FileEntry>) {
        if batch.is_empty() {
            return;
        }
        for entry in &batch {
            if let Some(sz) = entry.size_bytes {
                self.total_size_bytes = self.total_size_bytes.saturating_add(sz);
            }
        }
        self.entries.extend(batch);
        self.maybe_emit_partial();
    }

    fn push_one(&mut self, entry: FileEntry) {
        if let Some(sz) = entry.size_bytes {
            self.total_size_bytes = self.total_size_bytes.saturating_add(sz);
        }
        self.entries.push(entry);
        self.maybe_emit_partial();
    }

    fn maybe_emit_partial(&mut self) {
        let Some(cb) = self.on_chunk.as_mut() else {
            return;
        };
        let count = self.entries.len();
        let should_emit = if !self.emitted_first {
            count >= FIRST_CHUNK_ENTRIES
                || (count > 0 && self.started_at.elapsed() >= FIRST_CHUNK_DELAY)
        } else {
            count.saturating_sub(self.last_emit_count) >= PROGRESSIVE_BATCH_ENTRIES
                || (count > self.last_emit_count
                    && self.last_emit_at.elapsed() >= PROGRESSIVE_BATCH_DELAY)
        };
        if !should_emit {
            return;
        }
        self.emitted_first = true;
        self.last_emit_count = count;
        self.last_emit_at = Instant::now();
        // Cap partial preview payload to the first 2,048 entries so large directories emit
        // instant viewport previews in O(1) per chunk without O(N²) full-Vec cloning (`FS-P0-01`).
        let preview_len = count.min(PROGRESSIVE_PREVIEW_MAX_ENTRIES);
        cb(DirSnapshot {
            generation: self.generation,
            location: BrowseLocation::Local(self.dir.to_path_buf()),
            entries: self.entries[..preview_len].to_vec(),
            total_count: count,
            total_size_bytes: self.total_size_bytes,
            is_network_path: self.is_network,
            truncated: false,
            is_partial: true,
            is_similar_fallback: false,
        });
    }

    fn finish(mut self, sort: SortSpec) -> DirSnapshot {
        sort_entries_adaptive(&mut self.entries, sort);
        let total_count = self.entries.len();
        let snapshot = DirSnapshot {
            generation: self.generation,
            location: BrowseLocation::Local(self.dir.to_path_buf()),
            entries: self.entries,
            total_count,
            total_size_bytes: self.total_size_bytes,
            is_network_path: self.is_network,
            truncated: false,
            is_partial: false,
            is_similar_fallback: false,
        };
        if let Some(mut cb) = self.on_chunk {
            // Emit lightweight completion marker without cloning `snapshot.entries` (callers use
            // the returned `DirSnapshot` for the full sorted entry list).
            cb(DirSnapshot {
                generation: self.generation,
                location: BrowseLocation::Local(self.dir.to_path_buf()),
                entries: Vec::new(),
                total_count,
                total_size_bytes: self.total_size_bytes,
                is_network_path: self.is_network,
                truncated: false,
                is_partial: false,
                is_similar_fallback: false,
            });
        }
        snapshot
    }
}

struct ConvQueueState {
    jobs: VecDeque<(usize, Vec<u64>)>,
    closed: bool,
}

struct ConvPipeline {
    shared: Arc<(Mutex<ConvQueueState>, Condvar)>,
    recycle: Arc<Mutex<Vec<Vec<u64>>>>,
    out_rx: mpsc::Receiver<(usize, Vec<FileEntry>)>,
    workers: Vec<JoinHandle<()>>,
    next_emit_seq: usize,
    pending: BTreeMap<usize, Vec<FileEntry>>,
    in_flight: usize,
}

impl ConvPipeline {
    fn spawn(
        worker_count: usize,
        dir: PathBuf,
        compiled: CompiledFilter,
        start_seq: usize,
    ) -> Option<Self> {
        let shared = Arc::new((
            Mutex::new(ConvQueueState {
                jobs: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let recycle = Arc::new(Mutex::new(Vec::<Vec<u64>>::new()));
        let (out_tx, out_rx) = mpsc::channel();
        let dir = Arc::new(dir);
        let compiled = Arc::new(compiled);

        let mut workers = Vec::with_capacity(worker_count);
        for idx in 0..worker_count {
            let shared_ref = Arc::clone(&shared);
            let recycle_ref = Arc::clone(&recycle);
            let dir_ref = Arc::clone(&dir);
            let compiled_ref = Arc::clone(&compiled);
            let tx = out_tx.clone();
            if let Ok(handle) = thread::Builder::new()
                .name(format!("nanofiles-enum-conv-{idx}"))
                .spawn(move || {
                    conv_worker_loop(&shared_ref, &recycle_ref, &dir_ref, &compiled_ref, tx);
                })
            {
                workers.push(handle);
            }
        }
        drop(out_tx);
        if workers.is_empty() {
            return None;
        }

        Some(Self {
            shared,
            recycle,
            out_rx,
            workers,
            next_emit_seq: start_seq,
            pending: BTreeMap::new(),
            in_flight: 0,
        })
    }

    fn acquire_buf(&self) -> Vec<u64> {
        if let Ok(mut pool) = self.recycle.lock()
            && let Some(buf) = pool.pop()
        {
            return buf;
        }
        vec![0u64; CHUNK_U64_LEN]
    }

    fn submit(&mut self, seq: usize, buf: Vec<u64>) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.jobs.push_back((seq, buf));
            self.in_flight += 1;
            cv.notify_one();
        }
    }

    fn drain_ready<F>(&mut self, acc: &mut ProgressiveAccumulator<'_, F>, block_one: bool)
    where
        F: FnMut(DirSnapshot),
    {
        if block_one && self.in_flight > 0
            && let Ok((seq, batch)) = self.out_rx.recv()
        {
            self.in_flight = self.in_flight.saturating_sub(1);
            self.pending.insert(seq, batch);
        }
        while let Ok((seq, batch)) = self.out_rx.try_recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            self.pending.insert(seq, batch);
        }
        self.flush_ordered(acc);
    }

    fn finish_and_drain<F>(&mut self, acc: &mut ProgressiveAccumulator<'_, F>)
    where
        F: FnMut(DirSnapshot),
    {
        self.close_queue();
        while self.in_flight > 0 {
            match self.out_rx.recv() {
                Ok((seq, batch)) => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    self.pending.insert(seq, batch);
                    self.flush_ordered(acc);
                }
                Err(_) => break,
            }
        }
        self.flush_ordered(acc);
    }

    fn flush_ordered<F>(&mut self, acc: &mut ProgressiveAccumulator<'_, F>)
    where
        F: FnMut(DirSnapshot),
    {
        while let Some(batch) = self.pending.remove(&self.next_emit_seq) {
            self.next_emit_seq += 1;
            acc.push_batch(batch);
        }
    }

    fn close_queue(&self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.closed = true;
            cv.notify_all();
        }
    }
}

impl Drop for ConvPipeline {
    fn drop(&mut self) {
        self.close_queue();
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn conv_worker_loop(
    shared: &(Mutex<ConvQueueState>, Condvar),
    recycle: &Mutex<Vec<Vec<u64>>>,
    dir: &Path,
    compiled: &CompiledFilter,
    tx: mpsc::Sender<(usize, Vec<FileEntry>)>,
) {
    let (lock, cv) = shared;
    loop {
        let job = {
            let Ok(mut state) = lock.lock() else {
                return;
            };
            loop {
                if let Some(item) = state.jobs.pop_front() {
                    break Some(item);
                }
                if state.closed {
                    break None;
                }
                let Ok(next) = cv.wait(state) else {
                    return;
                };
                state = next;
            }
        };
        let Some((seq, buf)) = job else {
            return;
        };
        let mut resolved_links = 0usize;
        let entries = parse_full_dir_info_chunk(&buf, dir, compiled, &mut resolved_links);
        if let Ok(mut pool) = recycle.lock()
            && pool.len() < MAX_IN_FLIGHT_CHUNKS
        {
            pool.push(buf);
        }
        if tx.send((seq, entries)).is_err() {
            return;
        }
    }
}

fn enumerate_with_handle<F>(
    dir: &Path,
    compiled: &CompiledFilter,
    cancel: Option<&CancelToken>,
    acc: &mut ProgressiveAccumulator<'_, F>,
) -> io::Result<HandleEnumOutcome>
where
    F: FnMut(DirSnapshot),
{
    let wide = encode_wide_extended_path(dir);
    // SAFETY: `wide` is a NUL-terminated UTF-16 path; `FILE_FLAG_BACKUP_SEMANTICS` is required to
    // open a directory handle for `GetFileInformationByHandleEx`.
    let dir_handle = match unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    } {
        Ok(h) => DirHandle(h),
        Err(err) => {
            if is_unsupported_handle_error(err.code()) {
                return Ok(HandleEnumOutcome::UnsupportedVolume);
            }
            return Err(io::Error::from_raw_os_error(err.code().0));
        }
    };

    let cpu_count = thread::available_parallelism().map_or(1, usize::from);
    let mut inline_buf = vec![0u64; CHUNK_U64_LEN];
    let mut pipeline: Option<ConvPipeline> = None;
    let mut slow_disk = false;
    let mut chunk_idx = 0usize;
    let mut resolved_links = 0usize;

    loop {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "listing cancelled",
            ));
        }

        let info_class = if chunk_idx == 0 {
            FileFullDirectoryRestartInfo
        } else {
            FileFullDirectoryInfo
        };

        let mut work_buf = if let Some(pipe) = pipeline.as_mut() {
            if pipe.in_flight >= MAX_IN_FLIGHT_CHUNKS {
                pipe.drain_ready(acc, true);
            }
            pipe.acquire_buf()
        } else {
            std::mem::take(&mut inline_buf)
        };
        if work_buf.len() < CHUNK_U64_LEN {
            work_buf.resize(CHUNK_U64_LEN, 0);
        }

        let t0 = Instant::now();
        // SAFETY: `dir_handle.0` is an open directory handle; `work_buf` is 8-byte aligned
        // writable memory of `HANDLE_ENUM_BUFFER_BYTES` bytes.
        let read_res = unsafe {
            GetFileInformationByHandleEx(
                dir_handle.0,
                info_class,
                work_buf.as_mut_ptr().cast(),
                HANDLE_ENUM_BUFFER_BYTES as u32,
            )
        };
        let read_elapsed = t0.elapsed();

        if let Err(err) = read_res {
            let code = err.code();
            if code == ERROR_NO_MORE_FILES.to_hresult()
                || code == ERROR_FILE_NOT_FOUND.to_hresult()
                || code == ERROR_HANDLE_EOF.to_hresult()
            {
                break;
            }
            if chunk_idx == 0 && is_unsupported_handle_error(code) {
                return Ok(HandleEnumOutcome::UnsupportedVolume);
            }
            return Err(io::Error::from_raw_os_error(code.0));
        }

        if read_elapsed > SLOW_READ_THRESHOLD {
            slow_disk = true;
        }

        if pipeline.is_none()
            && chunk_idx >= PIPELINE_ACTIVATE_CHUNKS
            && !slow_disk
            && cpu_count >= 4
        {
            pipeline = ConvPipeline::spawn(
                MAX_CONV_WORKERS,
                dir.to_path_buf(),
                compiled.clone(),
                chunk_idx,
            );
        }

        if let Some(pipe) = pipeline.as_mut() {
            if slow_disk {
                // Slow disk: flush immediately rather than hoarding buffered chunks.
                pipe.drain_ready(acc, false);
                pipe.submit(chunk_idx, work_buf);
                pipe.drain_ready(acc, true);
            } else {
                pipe.submit(chunk_idx, work_buf);
                pipe.drain_ready(acc, false);
            }
        } else {
            let batch = parse_full_dir_info_chunk(&work_buf, dir, compiled, &mut resolved_links);
            acc.push_batch(batch);
            inline_buf = work_buf;
        }

        chunk_idx += 1;
    }

    if let Some(mut pipe) = pipeline {
        pipe.finish_and_drain(acc);
    }

    Ok(HandleEnumOutcome::Completed)
}

fn is_unsupported_handle_error(code: windows::core::HRESULT) -> bool {
    code == ERROR_INVALID_FUNCTION.to_hresult()
        || code == ERROR_NOT_SUPPORTED.to_hresult()
        || code == ERROR_INVALID_PARAMETER.to_hresult()
}

fn enumerate_via_find_fallback<F>(
    dir: &Path,
    compiled: &CompiledFilter,
    resolve_local_symlinks: bool,
    cancel: Option<&CancelToken>,
    acc: &mut ProgressiveAccumulator<'_, F>,
) -> io::Result<()>
where
    F: FnMut(DirSnapshot),
{
    let mut resolved_links = 0usize;
    enumerate_raw_dir_stream(dir, cancel, |item| {
        if !compiled.matches_attrs_and_size(
            item.is_dir(),
            item.file_size(),
            item.is_hidden(),
            item.is_system(),
        ) {
            return ControlFlow::Continue(());
        }
        let (os_name, name) = item.decode_name();
        if compiled.matches_name_and_ext(&name, item.is_dir()) {
            let mut entry = item.into_file_entry(dir, &os_name, name);
            if resolve_local_symlinks
                && item.is_symlink()
                && resolved_links < MAX_INLINE_SYMLINK_RESOLVE
            {
                entry.link_target = read_reparse_target(&entry.path);
                resolved_links += 1;
            }
            acc.push_one(entry);
        }
        ControlFlow::Continue(())
    })
}

fn parse_full_dir_info_chunk(
    buf: &[u64],
    dir: &Path,
    compiled: &CompiledFilter,
    resolved_links: &mut usize,
) -> Vec<FileEntry> {
    // SAFETY: `buf` is initialized `u64` memory of `size_of_val(buf)` bytes.
    let bytes = unsafe {
        std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), std::mem::size_of_val(buf))
    };
    let header_size = std::mem::size_of::<FILE_FULL_DIR_INFO>();
    let name_field_offset = std::mem::offset_of!(FILE_FULL_DIR_INFO, FileName);

    let mut entries = Vec::with_capacity(128);
    let mut offset = 0usize;

    while offset + header_size <= bytes.len() {
        // SAFETY: Bounds verified (`offset + header_size <= bytes.len()`); `read_unaligned` avoids
        // any alignment requirement if a third-party FS driver emits 4-byte-aligned `NextEntryOffset`.
        let header = unsafe {
            std::ptr::read_unaligned(bytes.as_ptr().add(offset).cast::<FILE_FULL_DIR_INFO>())
        };

        let name_bytes = header.FileNameLength as usize;
        let name_start = offset + name_field_offset;
        if name_bytes > 0
            && name_bytes.is_multiple_of(2)
            && name_start
                .checked_add(name_bytes)
                .is_some_and(|end| end <= bytes.len())
            && let Some(entry) = materialize_dir_info_entry(
                &bytes[name_start..name_start + name_bytes],
                &header,
                dir,
                compiled,
                resolved_links,
            )
        {
            entries.push(entry);
        }

        let step = header.NextEntryOffset as usize;
        if step == 0 {
            break;
        }
        let Some(next) = offset.checked_add(step) else {
            break;
        };
        if next <= offset || next >= bytes.len() {
            break;
        }
        offset = next;
    }

    entries
}

fn materialize_dir_info_entry(
    name_raw_bytes: &[u8],
    header: &FILE_FULL_DIR_INFO,
    dir: &Path,
    compiled: &CompiledFilter,
    resolved_links: &mut usize,
) -> Option<FileEntry> {
    let u16_len = name_raw_bytes.len() / 2;
    let mut fallback_wide = Vec::new();
    let name_slice: &[u16] = if name_raw_bytes.as_ptr().cast::<u16>().is_aligned() {
        // SAFETY: Pointer is 2-byte aligned and covers `u16_len` initialized `u16` elements.
        unsafe { std::slice::from_raw_parts(name_raw_bytes.as_ptr().cast::<u16>(), u16_len) }
    } else {
        fallback_wide.reserve(u16_len);
        for pair in name_raw_bytes.as_chunks::<2>().0 {
            fallback_wide.push(u16::from_le_bytes(*pair));
        }
        &fallback_wide
    };

    if is_dot_wide(name_slice) {
        return None;
    }

    let attrs = header.FileAttributes;
    let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
    let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
    let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM.0) != 0;
    let is_readonly = (attrs & FILE_ATTRIBUTE_READONLY.0) != 0;
    let size_bytes = if is_dir {
        None
    } else {
        Some(header.EndOfFile.max(0) as u64)
    };

    if !compiled.matches_attrs_and_size(is_dir, size_bytes, is_hidden, is_system) {
        return None;
    }

    let os_name = OsString::from_wide(name_slice);
    let name = os_name.to_string_lossy().into_owned();
    if !compiled.matches_name_and_ext(&name, is_dir) {
        return None;
    }

    let has_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
    let reparse_tag = if has_reparse { header.EaSize } else { 0 };
    let cloud_state = cloud_state_from_attributes_and_tag(attrs, reparse_tag);
    let is_symlink = has_reparse
        && if reparse_tag != 0 {
            is_symlink_or_junction_tag(reparse_tag)
        } else {
            cloud_state == CloudFileState::Local
        };

    let mut entry = FileEntry::new(
        dir.join(&os_name),
        name,
        is_dir,
        is_symlink,
        size_bytes,
        nt_time_to_unix_secs(header.LastWriteTime),
        nt_time_to_unix_secs(header.CreationTime),
        is_hidden,
        is_system,
        is_readonly,
    );
    entry.cloud_state = cloud_state;
    if is_symlink && *resolved_links < MAX_INLINE_SYMLINK_RESOLVE {
        entry.link_target = read_reparse_target(&entry.path);
        *resolved_links += 1;
    }
    Some(entry)
}

#[inline]
fn is_dot_wide(slice: &[u16]) -> bool {
    (slice.len() == 1 && slice[0] == u16::from(b'.'))
        || (slice.len() == 2 && slice[0] == u16::from(b'.') && slice[1] == u16::from(b'.'))
}

#[inline]
const fn nt_time_to_unix_secs(ticks: i64) -> i64 {
    if ticks <= 0 {
        return 0;
    }
    (ticks / TICKS_PER_SEC) - WINDOWS_TO_UNIX_EPOCH_SECS
}

/// Sorts `entries` according to `sort`, automatically switching to a two-thread parallel merge
/// sort above `8,192` items when multiple CPU cores are available.
pub fn sort_entries_adaptive(entries: &mut Vec<FileEntry>, sort: SortSpec) {
    let cpus = thread::available_parallelism().map_or(1, usize::from);
    if entries.len() <= PARALLEL_SORT_THRESHOLD || cpus < 2 {
        sort_entries(entries, sort);
        return;
    }

    let mid = entries.len() / 2;
    let mut right = entries.split_off(mid);
    let mut left = std::mem::take(entries);

    let mut left_sorted = false;
    thread::scope(|scope| {
        if let Ok(handle) = thread::Builder::new()
            .name("nanofiles-sort".into())
            .spawn_scoped(scope, || sort_entries(&mut left, sort))
        {
            sort_entries(&mut right, sort);
            let _ = handle.join();
            left_sorted = true;
        } else {
            sort_entries(&mut right, sort);
        }
    });
    if !left_sorted {
        sort_entries(&mut left, sort);
    }

    *entries = merge_sorted_halves(left, right, sort);
}

fn merge_sorted_halves(
    left: Vec<FileEntry>,
    right: Vec<FileEntry>,
    spec: SortSpec,
) -> Vec<FileEntry> {
    let mut merged = Vec::with_capacity(left.len() + right.len());
    let mut li = left.into_iter().peekable();
    let mut ri = right.into_iter().peekable();

    while let (Some(a), Some(b)) = (li.peek(), ri.peek()) {
        if cmp_file_entries(a, b, spec) != Ordering::Greater {
            if let Some(item) = li.next() {
                merged.push(item);
            }
        } else if let Some(item) = ri.next() {
            merged.push(item);
        }
    }
    merged.extend(li);
    merged.extend(ri);
    merged
}

#[inline]
fn cmp_file_entries(a: &FileEntry, b: &FileEntry, spec: SortSpec) -> Ordering {
    if spec.folders_first && a.is_dir != b.is_dir {
        return if a.is_dir {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }

    let primary = match spec.column {
        SortColumn::Name => natural_cmp(&a.name, &b.name),
        SortColumn::Modified => a
            .modified_unix_secs
            .cmp(&b.modified_unix_secs)
            .then_with(|| natural_cmp(&a.name, &b.name)),
        SortColumn::Size => a
            .size_bytes
            .unwrap_or(0)
            .cmp(&b.size_bytes.unwrap_or(0))
            .then_with(|| natural_cmp(&a.name, &b.name)),
        SortColumn::Kind => a
            .kind
            .sort_rank()
            .cmp(&b.kind.sort_rank())
            .then_with(|| a.extension.cmp(&b.extension))
            .then_with(|| natural_cmp(&a.name, &b.name)),
    };

    match spec.order {
        SortOrder::Asc => primary,
        SortOrder::Desc => primary.reverse(),
    }
}
