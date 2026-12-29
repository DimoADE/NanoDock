//! Streaming file hashing (SHA-256, BLAKE3, MD5), multi-selection properties aggregation,
//! byte-by-byte post-copy verification, and fast in-memory folder comparison (`OP-P2-01`, `OP-P2-02`).

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FIND_FIRST_EX_LARGE_FETCH, FindClose,
    FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    GetCompressedFileSizeW, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

use crate::model::path_ext::{
    encode_wide_extended_path, strip_extended_prefix, to_extended_win32_path,
};
use crate::model::{
    FileHashAlgorithm, FileHashProgress, FileHashResult, FilePropertiesSummary,
    FolderCompareDiffKind, FolderCompareItem, FolderCompareResult,
};
use crate::win_shell::{is_online_only_path, read_reparse_target};

use super::cancel::CancelToken;

/// Streaming buffer size (128 KiB) for hashing and byte-by-byte verification.
pub const HASH_BUFFER_SIZE: usize = 128 * 1024;

const MAX_PROPERTIES_DEPTH: usize = 64;
const ONLINE_ONLY_ATTR_MASK: u32 =
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_OFFLINE.0;
const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
const MTIME_TOLERANCE_SECS: i64 = 2;

struct FindHandle(HANDLE);
impl Drop for FindHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle came from `FindFirstFileExW` and is owned exclusively by this guard.
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }
}

#[inline]
const fn attrs_are_online_only(attrs: u32) -> bool {
    (attrs & ONLINE_ONLY_ATTR_MASK) != 0
}

fn ensure_not_online_only(path: &Path) -> io::Result<()> {
    let blocked = is_online_only_path(path) || {
        let wide = encode_wide_extended_path(path);
        // SAFETY: `wide` is NUL-terminated UTF-16.
        let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
        attrs != INVALID_FILE_ATTRIBUTES && attrs_are_online_only(attrs)
    };
    if blocked {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to open online-only cloud placeholder without hydrating: {}", path.display()),
        ));
    }
    Ok(())
}

/// Computes a streaming digest (`SHA-256`, `BLAKE3`, or pure-Rust `MD5`) using 128 KiB reads,
/// strictly refusing online-only cloud placeholders before opening (`OP-P2-01`).
pub fn compute_file_hash<F: FnMut(FileHashProgress)>(
    request_id: u64,
    path: &Path,
    algorithm: FileHashAlgorithm,
    cancel: &CancelToken,
    mut on_progress: F,
) -> io::Result<FileHashResult> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "hash cancelled"));
    }
    ensure_not_online_only(path)?;

    let io_target = to_extended_win32_path(path);
    let meta = fs::symlink_metadata(&io_target)?;
    if attrs_are_online_only(meta.file_attributes()) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("online-only cloud placeholder: {}", path.display())));
    }
    if meta.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("cannot hash a directory: {}", path.display())));
    }

    let bytes_total = meta.len();
    let started = Instant::now();
    on_progress(FileHashProgress { request_id, path: path.to_path_buf(), algorithm, bytes_done: 0, bytes_total });

    let mut file = File::open(&io_target)?;
    let mut buf = vec![0u8; HASH_BUFFER_SIZE];
    let mut state = StreamHasher::new(algorithm);
    let mut bytes_done = 0u64;
    let mut last_emit = started;

    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "hash cancelled"));
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        state.update(&buf[..n]);
        bytes_done = bytes_done.saturating_add(n as u64);
        if last_emit.elapsed().as_millis() >= 25 || bytes_done >= bytes_total {
            on_progress(FileHashProgress { request_id, path: path.to_path_buf(), algorithm, bytes_done, bytes_total });
            last_emit = Instant::now();
        }
    }

    on_progress(FileHashProgress { request_id, path: path.to_path_buf(), algorithm, bytes_done, bytes_total });
    Ok(FileHashResult {
        request_id,
        path: path.to_path_buf(),
        algorithm,
        hex_digest: state.finalize_hex(),
        bytes_hashed: bytes_done,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// Aggregates properties across selected paths iteratively without hydrating cloud placeholders (`OP-P2-01`).
pub fn collect_properties_summary(paths: &[PathBuf], cancel: &CancelToken) -> io::Result<FilePropertiesSummary> {
    if paths.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cannot collect properties for empty selection"));
    }
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "properties collection cancelled"));
    }

    let (mut file_count, mut dir_count) = (0usize, 0usize);
    let (mut total_size_bytes, mut size_on_disk_bytes) = (0u64, 0u64);
    let (mut all_readonly, mut all_hidden, mut all_system, mut any_online_only) = (true, true, true, false);

    for root in paths {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "properties collection cancelled"));
        }
        let io_root = to_extended_win32_path(root);
        let meta = fs::symlink_metadata(&io_root)?;
        let attrs = meta.file_attributes();
        all_readonly &= (attrs & FILE_ATTRIBUTE_READONLY.0) != 0;
        all_hidden &= (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
        all_system &= (attrs & FILE_ATTRIBUTE_SYSTEM.0) != 0;
        let online = attrs_are_online_only(attrs) || is_online_only_path(root);
        any_online_only |= online;

        if meta.is_dir() && (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0 {
            dir_count += 1;
            walk_dir_properties(&io_root, cancel, &mut file_count, &mut dir_count, &mut total_size_bytes, &mut size_on_disk_bytes, &mut any_online_only)?;
        } else {
            file_count += 1;
            total_size_bytes = total_size_bytes.saturating_add(meta.len());
            if !online {
                size_on_disk_bytes = size_on_disk_bytes.saturating_add(query_size_on_disk(root, meta.len()));
            }
        }
    }

    build_properties_summary(
        paths, file_count, dir_count, total_size_bytes, size_on_disk_bytes,
        all_readonly, all_hidden, all_system, any_online_only,
    )
}

fn walk_dir_properties(
    root: &Path,
    cancel: &CancelToken,
    file_count: &mut usize,
    dir_count: &mut usize,
    total_size_bytes: &mut u64,
    size_on_disk_bytes: &mut u64,
    any_online_only: &mut bool,
) -> io::Result<()> {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "properties collection cancelled"));
        }
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            if cancel.is_cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "properties collection cancelled"));
            }
            let child = entry.path();
            let Ok(meta) = fs::symlink_metadata(&child) else { continue };
            let attrs = meta.file_attributes();
            let online = attrs_are_online_only(attrs);
            *any_online_only |= online;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;

            if meta.is_dir() && !is_reparse {
                *dir_count += 1;
                if depth < MAX_PROPERTIES_DEPTH {
                    stack.push((child, depth + 1));
                }
            } else {
                *file_count += 1;
                *total_size_bytes = total_size_bytes.saturating_add(meta.len());
                if !online {
                    *size_on_disk_bytes = size_on_disk_bytes.saturating_add(query_size_on_disk(&child, meta.len()));
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_properties_summary(
    paths: &[PathBuf],
    file_count: usize,
    dir_count: usize,
    total_size_bytes: u64,
    size_on_disk_bytes: u64,
    is_read_only: bool,
    is_hidden: bool,
    is_system: bool,
    is_online_only: bool,
) -> io::Result<FilePropertiesSummary> {
    if paths.len() == 1 {
        let single = &paths[0];
        let clean = strip_extended_prefix(single);
        let meta = fs::symlink_metadata(to_extended_win32_path(single))?;
        let is_reparse = (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
        let link_target = is_reparse.then(|| read_reparse_target(single)).flatten();
        let display_name = clean.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| clean.to_string_lossy().into_owned());
        let parent_dir = clean.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();

        Ok(FilePropertiesSummary {
            paths: paths.to_vec(),
            display_name,
            parent_dir,
            item_count: 1,
            file_count,
            dir_count,
            total_size_bytes,
            size_on_disk_bytes,
            created_unix_secs: system_time_to_unix_secs(meta.created().ok()),
            modified_unix_secs: system_time_to_unix_secs(meta.modified().ok()),
            accessed_unix_secs: system_time_to_unix_secs(meta.accessed().ok()),
            is_read_only,
            is_hidden,
            is_system,
            is_online_only,
            link_target,
            kind_label: classify_kind_label(&clean, meta.is_dir(), is_reparse),
        })
    } else {
        let first_parent = strip_extended_prefix(&paths[0]).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let all_same_parent = paths.iter().skip(1).all(|p| {
            strip_extended_prefix(p).parent().is_some_and(|par| par.to_string_lossy().eq_ignore_ascii_case(&first_parent))
        });
        Ok(FilePropertiesSummary {
            paths: paths.to_vec(),
            display_name: format!("{} items", paths.len()),
            parent_dir: if all_same_parent { first_parent } else { String::new() },
            item_count: paths.len(),
            file_count,
            dir_count,
            total_size_bytes,
            size_on_disk_bytes,
            created_unix_secs: None,
            modified_unix_secs: None,
            accessed_unix_secs: None,
            is_read_only,
            is_hidden,
            is_system,
            is_online_only,
            link_target: None,
            kind_label: "Multiple items".to_string(),
        })
    }
}

fn classify_kind_label(path: &Path, is_dir: bool, is_reparse: bool) -> String {
    if is_reparse {
        return if is_dir { "Folder Link" } else { "Symbolic Link" }.to_string();
    }
    if is_dir {
        return "Folder".to_string();
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.is_empty() => format!("{} File", ext.to_ascii_uppercase()),
        _ => "File".to_string(),
    }
}

fn query_size_on_disk(path: &Path, logical_len: u64) -> u64 {
    if logical_len == 0 {
        return 0;
    }
    let wide = encode_wide_extended_path(path);
    let mut high: u32 = 0;
    // SAFETY: `wide` is NUL-terminated UTF-16 and `high` is valid writable storage.
    let low = unsafe { GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high)) };
    if low != INVALID_FILE_ATTRIBUTES {
        return (u64::from(high) << 32) | u64::from(low);
    }
    logical_len.div_ceil(4096).saturating_mul(4096)
}

fn system_time_to_unix_secs(time: Option<SystemTime>) -> Option<i64> {
    match time?.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(err) => i64::try_from(err.duration().as_secs()).ok().map(|s| -s),
    }
}

/// Streaming 128 KiB byte-by-byte file comparison detecting even a 1-byte difference (`OP-P2-02`).
pub fn verify_copied_file_bytes(src: &Path, dst: &Path, cancel: &CancelToken) -> io::Result<bool> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "verification cancelled"));
    }
    ensure_not_online_only(src)?;
    ensure_not_online_only(dst)?;

    let (src_io, dst_io) = (to_extended_win32_path(src), to_extended_win32_path(dst));
    if fs::metadata(&src_io)?.len() != fs::metadata(&dst_io)?.len() {
        return Ok(false);
    }

    let (mut left, mut right) = (File::open(&src_io)?, File::open(&dst_io)?);
    let (mut buf_l, mut buf_r) = (vec![0u8; HASH_BUFFER_SIZE], vec![0u8; HASH_BUFFER_SIZE]);
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "verification cancelled"));
        }
        let n_l = read_full_chunk(&mut left, &mut buf_l)?;
        let n_r = read_full_chunk(&mut right, &mut buf_r)?;
        if n_l != n_r {
            return Ok(false);
        }
        if n_l == 0 {
            return Ok(true);
        }
        if buf_l[..n_l] != buf_r[..n_r] {
            return Ok(false);
        }
    }
}

fn read_full_chunk(file: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(filled)
}

#[derive(Debug, Clone)]
struct DirEntryRecord {
    name: String,
    is_dir: bool,
    size: u64,
    modified_secs: i64,
}

/// Fast in-memory directory comparison using `FindFirstFileExW(FIND_FIRST_EX_LARGE_FETCH)` and
/// a 2-second mtime tolerance window (`OP-P2-02`).
pub fn compare_folders(left_dir: &Path, right_dir: &Path, cancel: &CancelToken) -> io::Result<FolderCompareResult> {
    let started = Instant::now();
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "folder compare cancelled"));
    }

    let left_entries = scan_dir_entries_fast(left_dir, cancel)?;
    let right_entries = scan_dir_entries_fast(right_dir, cancel)?;
    let mut right_map: HashMap<String, DirEntryRecord> = HashMap::with_capacity(right_entries.len());
    for rec in right_entries {
        right_map.insert(rec.name.to_ascii_lowercase(), rec);
    }

    let mut items = Vec::with_capacity(left_entries.len() + right_map.len());
    let (mut only_left_count, mut only_right_count, mut newer_left_count, mut newer_right_count, mut different_size_count, mut identical_count) = (0, 0, 0, 0, 0, 0);

    for left in left_entries {
        let key = left.name.to_ascii_lowercase();
        let left_path = left_dir.join(&left.name);
        if let Some(right) = right_map.remove(&key) {
            let right_path = right_dir.join(&right.name);
            let diff_kind = classify_pair_diff(&left, &right);
            match diff_kind {
                FolderCompareDiffKind::Identical => identical_count += 1,
                FolderCompareDiffKind::NewerLeft => newer_left_count += 1,
                FolderCompareDiffKind::NewerRight => newer_right_count += 1,
                FolderCompareDiffKind::DifferentSize => different_size_count += 1,
                FolderCompareDiffKind::OnlyLeft => only_left_count += 1,
                FolderCompareDiffKind::OnlyRight => only_right_count += 1,
            }
            items.push(FolderCompareItem {
                relative_name: left.name,
                is_dir: left.is_dir && right.is_dir,
                diff_kind,
                left_path: Some(left_path),
                right_path: Some(right_path),
                left_size: (!left.is_dir).then_some(left.size),
                right_size: (!right.is_dir).then_some(right.size),
                left_modified_secs: Some(left.modified_secs),
                right_modified_secs: Some(right.modified_secs),
            });
        } else {
            only_left_count += 1;
            items.push(FolderCompareItem {
                relative_name: left.name,
                is_dir: left.is_dir,
                diff_kind: FolderCompareDiffKind::OnlyLeft,
                left_path: Some(left_path),
                right_path: None,
                left_size: (!left.is_dir).then_some(left.size),
                right_size: None,
                left_modified_secs: Some(left.modified_secs),
                right_modified_secs: None,
            });
        }
    }

    for (_, right) in right_map {
        only_right_count += 1;
        items.push(FolderCompareItem {
            relative_name: right.name.clone(),
            is_dir: right.is_dir,
            diff_kind: FolderCompareDiffKind::OnlyRight,
            left_path: None,
            right_path: Some(right_dir.join(&right.name)),
            left_size: None,
            right_size: (!right.is_dir).then_some(right.size),
            left_modified_secs: None,
            right_modified_secs: Some(right.modified_secs),
        });
    }

    items.sort_unstable_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| cmp_ascii_ci(&a.relative_name, &b.relative_name))
            .then_with(|| a.relative_name.cmp(&b.relative_name))
    });

    Ok(FolderCompareResult {
        left_dir: left_dir.to_path_buf(),
        right_dir: right_dir.to_path_buf(),
        items,
        only_left_count,
        only_right_count,
        newer_left_count,
        newer_right_count,
        different_size_count,
        identical_count,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[inline]
fn cmp_ascii_ci(a: &str, b: &str) -> std::cmp::Ordering {
    for (ba, bb) in a.bytes().zip(b.bytes()) {
        let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn classify_pair_diff(left: &DirEntryRecord, right: &DirEntryRecord) -> FolderCompareDiffKind {
    if left.is_dir && right.is_dir {
        return FolderCompareDiffKind::Identical;
    }
    if left.is_dir != right.is_dir {
        return FolderCompareDiffKind::DifferentSize;
    }
    let delta = left.modified_secs.saturating_sub(right.modified_secs);
    if delta > MTIME_TOLERANCE_SECS {
        FolderCompareDiffKind::NewerLeft
    } else if delta < -MTIME_TOLERANCE_SECS {
        FolderCompareDiffKind::NewerRight
    } else if left.size != right.size {
        FolderCompareDiffKind::DifferentSize
    } else {
        FolderCompareDiffKind::Identical
    }
}

fn scan_dir_entries_fast(dir: &Path, cancel: &CancelToken) -> io::Result<Vec<DirEntryRecord>> {
    if !fs::metadata(to_extended_win32_path(dir))?.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a directory: {}", dir.display())));
    }
    let wide = encode_wide_extended_path(&dir.join("*"));
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: `wide` is NUL-terminated UTF-16 and `data` is valid writable memory.
    let handle = match unsafe {
        FindFirstFileExW(PCWSTR(wide.as_ptr()), FindExInfoBasic, std::ptr::from_mut(&mut data).cast(), FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH)
    } {
        Ok(h) => h,
        Err(err) => {
            let code = (err.code().0 as u32) & 0xFFFF;
            return if code == 2 || code == 18 { Ok(Vec::new()) } else { Err(io::Error::from_raw_os_error(code as i32)) };
        }
    };
    let guard = FindHandle(handle);
    let mut out = Vec::new();
    let mut counter = 0usize;

    loop {
        if (counter & 0x3FF) == 0 && cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "folder compare cancelled"));
        }
        counter += 1;

        let nul = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
        let slice = &data.cFileName[..nul];
        let is_dots = (slice.len() == 1 && slice[0] == b'.' as u16)
            || (slice.len() == 2 && slice[0] == b'.' as u16 && slice[1] == b'.' as u16);
        if !is_dots && !slice.is_empty() {
            out.push(DirEntryRecord {
                name: OsString::from_wide(slice).to_string_lossy().into_owned(),
                is_dir: (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0,
                size: (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow),
                modified_secs: filetime_to_unix_secs(data.ftLastWriteTime),
            });
        }
        // SAFETY: `guard.0` is an open find handle and `data` is valid writable memory.
        if unsafe { FindNextFileW(guard.0, &mut data) }.is_err() {
            break;
        }
    }
    Ok(out)
}

#[inline]
fn filetime_to_unix_secs(ft: FILETIME) -> i64 {
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    (ticks / 10_000_000) as i64 - WINDOWS_TO_UNIX_EPOCH_SECS
}

enum StreamHasher {
    Sha256(Sha256),
    Blake3(Box<blake3::Hasher>),
    Md5(Md5Hasher),
}

impl StreamHasher {
    fn new(algorithm: FileHashAlgorithm) -> Self {
        match algorithm {
            FileHashAlgorithm::Sha256 => Self::Sha256(Sha256::new()),
            FileHashAlgorithm::Blake3 => Self::Blake3(Box::new(blake3::Hasher::new())),
            FileHashAlgorithm::Md5 => Self::Md5(Md5Hasher::new()),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha256(h) => h.update(data),
            Self::Blake3(h) => { h.update(data); }
            Self::Md5(h) => h.update(data),
        }
    }

    fn finalize_hex(self) -> String {
        match self {
            Self::Sha256(h) => bytes_to_lower_hex(&h.finalize()),
            Self::Blake3(h) => h.finalize().to_hex().to_string(),
            Self::Md5(h) => bytes_to_lower_hex(&h.finalize()),
        }
    }
}

fn bytes_to_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Pure-Rust RFC 1321 MD5 streaming digest (zero external crate dependencies).
struct Md5Hasher {
    state: [u32; 4],
    total_bytes: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Md5Hasher {
    const fn new() -> Self {
        Self { state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476], total_bytes: 0, buf: [0u8; 64], buf_len: 0 }
    }

    fn update(&mut self, mut input: &[u8]) {
        self.total_bytes = self.total_bytes.saturating_add(input.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while input.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&input[..64]);
            self.compress(&block);
            input = &input[64..];
        }
        if !input.is_empty() {
            self.buf[..input.len()].copy_from_slice(input);
            self.buf_len = input.len();
        }
    }

    fn finalize(mut self) -> [u8; 16] {
        let bit_len = self.total_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf.fill(0);
            self.buf_len = 0;
        } else {
            self.buf[self.buf_len..56].fill(0);
        }
        self.buf[56..64].copy_from_slice(&bit_len.to_le_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut digest = [0u8; 16];
        for (idx, word) in self.state.iter().enumerate() {
            digest[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_le_bytes());
        }
        digest
    }

    fn compress(&mut self, block: &[u8; 64]) {
        const S: [u32; 64] = [
            7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
            5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
            4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
            6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
        ];
        const K: [u32; 64] = [
            0xd76a_a478, 0xe8c7_b756, 0x2420_70db, 0xc1bd_ceee, 0xf57c_0faf, 0x4787_c62a, 0xa830_4613, 0xfd46_9501,
            0x6980_98d8, 0x8b44_f7af, 0xffff_5bb1, 0x895c_d7be, 0x6b90_1122, 0xfd98_7193, 0xa679_438e, 0x49b4_0821,
            0xf61e_2562, 0xc040_b340, 0x265e_5a51, 0xe9b6_c7aa, 0xd62f_105d, 0x0244_1453, 0xd8a1_e681, 0xe7d3_fbc8,
            0x21e1_cde6, 0xc337_07d6, 0xf4d5_0d87, 0x455a_14ed, 0xa9e3_e905, 0xfcef_a3f8, 0x676f_02d9, 0x8d2a_4c8a,
            0xfffa_3942, 0x8771_f681, 0x6d9d_6122, 0xfde5_380c, 0xa4be_ea44, 0x4bde_cfa9, 0xf6bb_4b60, 0xbebf_bc70,
            0x289b_7ec6, 0xeaa1_27fa, 0xd4ef_3085, 0x0488_1d05, 0xd9d4_d039, 0xe6db_99e5, 0x1fa2_7cf8, 0xc4ac_5665,
            0xf429_2244, 0x432a_ff97, 0xab94_23a7, 0xfc93_a039, 0x655b_59c3, 0x8f0c_cc92, 0xffef_f47d, 0x8584_5dd1,
            0x6fa8_7e4f, 0xfe2c_e6e0, 0xa301_4314, 0x4e08_11a1, 0xf753_7e82, 0xbd3a_f235, 0x2ad7_d2bb, 0xeb86_d391,
        ];

        let mut m = [0u32; 16];
        for (i, &chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            m[i] = u32::from_le_bytes(chunk);
        }
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) & 15),
                32..=47 => (b ^ c ^ d, (3 * i + 5) & 15),
                _ => (c ^ (b | (!d)), (7 * i) & 15),
            };
            let temp = d;
            d = c;
            c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = temp;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
    }
}
