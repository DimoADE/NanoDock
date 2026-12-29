//! Append-only packed segmented disk cache for NanoFiles thumbnails (`QL-P1-05`).
//!
//! Packs straight-alpha thumbnails into bounded append-only segment files (`seg_00000001.pack`,
//! up to `8 MiB` each, at most `16` segments on disk + 1 atomic `index.bin`) so antivirus real-time
//! scanners never face thousands of tiny per-file `.rgba` creations.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
use windows::core::HSTRING;

use crate::icons::StraightIconRgba;
use crate::{Result, ShellWin32Error, is_process_shutting_down};

use super::cache_key::IconCacheKey;
use super::disk_cache::TEMP_FILE_COUNTER;

/// 8-byte segment file header magic (`RNSEG01\0`).
pub const SEGMENT_MAGIC: [u8; 8] = *b"RNSEG01\0";
/// Binary segment format version.
pub const SEGMENT_VERSION: u32 = 1;
/// Fixed segment file header size: `magic(8) + version(4)`.
pub const SEGMENT_HEADER_BYTES: usize = 12;

/// 4-byte record framing magic (`"REC1"` = `0x52454331`).
pub const RECORD_MAGIC: u32 = 0x5245_4331;
/// Fixed record header size:
/// `magic(4) + key(16) + width(4) + height(4) + encoding(1) + payload_len(4) + crc32(4)`.
pub const RECORD_HEADER_BYTES: usize = 37;

/// Record encoding: raw straight-alpha RGBA32 (4 bytes/pixel).
pub const ENCODING_RAW_RGBA: u8 = 0;
/// Record encoding: compact opaque RGB24 (3 bytes/pixel, alpha restored to 255 on read).
pub const ENCODING_OPAQUE_RGB24: u8 = 1;

/// Default maximum number of segment files retained on disk (`16 * 8 MiB = 128 MiB` max).
pub const DEFAULT_MAX_SEGMENTS: usize = 16;
/// Default maximum bytes per segment file (`8 MiB`).
pub const DEFAULT_MAX_SEGMENT_BYTES: u64 = 8 * 1024 * 1024;

const INDEX_MAGIC: [u8; 8] = *b"RNIDX01\0";
const INDEX_VERSION: u32 = 1;
const INDEX_HEADER_BYTES: usize = 36;
const INDEX_SEG_ENTRY_BYTES: usize = 12;
const INDEX_KEY_ENTRY_BYTES: usize = 32;
const MAX_CACHED_THUMB_DIM: u32 = 1024;
const INDEX_FLUSH_EVERY_WRITES: usize = 32;
const STARTUP_LEGACY_RGBA_CLEANUP_CAP: usize = 256;

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

#[inline]
fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc = (crc >> 8) ^ CRC32_TABLE[((crc ^ u32::from(b)) & 0xFF) as usize];
    }
    crc
}

#[inline]
fn crc32_slice(bytes: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, bytes)
}

#[inline]
fn record_crc32(header_meta: &[u8; 29], payload: &[u8]) -> u32 {
    !crc32_update(crc32_update(0xFFFF_FFFF, header_meta), payload)
}

#[inline]
fn rd_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

#[inline]
fn rd_u64(b: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(off..off + 8)?.try_into().ok()?))
}

#[inline]
fn rd_u128(b: &[u8], off: usize) -> Option<u128> {
    Some(u128::from_le_bytes(b.get(off..off + 16)?.try_into().ok()?))
}

#[inline]
fn io_err(ctx: &str, err: impl std::fmt::Display) -> ShellWin32Error {
    ShellWin32Error::InvalidState(format!("{ctx}: {err}"))
}

#[derive(Debug, Clone, Copy)]
struct SegmentMeta {
    id: u32,
    len: u64,
    checkpoint_offset: u64,
}

#[derive(Debug, Clone, Copy)]
struct RecordLoc {
    seg_id: u32,
    offset: u64,
    total_len: u32,
}

struct ParsedRecordHeader {
    meta: [u8; 29],
    key: IconCacheKey,
    width: u32,
    height: u32,
    encoding: u8,
    payload_len: usize,
    crc32: u32,
}

#[derive(Debug)]
struct SegmentedCacheInner {
    dir: PathBuf,
    max_segments: usize,
    max_segment_bytes: u64,
    segments: VecDeque<SegmentMeta>,
    index: HashMap<IconCacheKey, RecordLoc>,
    dirty_writes: usize,
    index_dirty: bool,
}

/// Thread-safe, append-only packed segmented disk cache for NanoFiles thumbnails.
#[derive(Debug, Clone)]
pub struct SegmentedDiskCache {
    dir: Arc<PathBuf>,
    inner: Arc<Mutex<SegmentedCacheInner>>,
}

impl SegmentedDiskCache {
    /// Opens a segmented disk cache rooted at `dir` with default limits (`16` x `8 MiB`).
    pub fn open(dir: PathBuf) -> Self {
        Self::open_with_config(dir, DEFAULT_MAX_SEGMENTS, DEFAULT_MAX_SEGMENT_BYTES)
    }

    /// Opens a segmented disk cache with explicit segment count and per-segment size caps.
    pub fn open_with_config(dir: PathBuf, max_segments: usize, max_segment_bytes: u64) -> Self {
        let min_seg = (SEGMENT_HEADER_BYTES + RECORD_HEADER_BYTES + 64) as u64;
        let mut inner = SegmentedCacheInner {
            dir: dir.clone(),
            max_segments: max_segments.max(1),
            max_segment_bytes: max_segment_bytes.max(min_seg),
            segments: VecDeque::new(),
            index: HashMap::new(),
            dirty_writes: 0,
            index_dirty: false,
        };
        if dir.is_dir() {
            load_and_replay(&mut inner);
            let _ = cleanup_legacy_rgba_files_in_dir(&dir, STARTUP_LEGACY_RGBA_CLEANUP_CAP);
        }
        Self {
            dir: Arc::new(dir),
            inner: Arc::new(Mutex::new(inner)),
        }
    }

    /// Returns the root cache directory.
    pub fn dir(&self) -> &Path {
        self.dir.as_path()
    }

    /// Returns the number of active segment files currently tracked.
    pub fn segment_count(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).segments.len()
    }

    /// Returns the number of indexed thumbnail entries currently resident on disk.
    pub fn entry_count(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).index.len()
    }

    /// Reads a straight-alpha RGBA8 thumbnail by `key` directly from its packed segment.
    /// Returns `None` on cache miss, truncated file, or CRC32 mismatch.
    pub fn read_straight(&self, key: IconCacheKey) -> Option<StraightIconRgba> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let loc = *inner.index.get(&key)?;
        let mut file = File::open(segment_file_path(&inner.dir, loc.seg_id)).ok()?;
        file.seek(SeekFrom::Start(loc.offset)).ok()?;
        let mut buf = vec![0u8; loc.total_len as usize];
        if file.read_exact(&mut buf).is_err() {
            inner.index.remove(&key);
            return None;
        }
        match decode_record(&buf, Some(key)) {
            Some((_k, icon)) => Some(icon),
            None => {
                inner.index.remove(&key);
                None
            }
        }
    }

    /// Appends a straight-alpha RGBA8 thumbnail to the active packed segment, rolling and
    /// whole-segment evicting oldest segments when capacity is exceeded.
    pub fn write_straight(&self, key: IconCacheKey, icon: &StraightIconRgba) -> Result<()> {
        let expected = (icon.width as usize)
            .checked_mul(icon.height as usize)
            .and_then(|n| n.checked_mul(4));
        if icon.width == 0
            || icon.height == 0
            || icon.width > MAX_CACHED_THUMB_DIM
            || icon.height > MAX_CACHED_THUMB_DIM
            || expected != Some(icon.pixels.len())
        {
            return Err(io_err(
                "invalid thumbnail dimensions for segmented cache",
                format!("{}x{} ({} bytes)", icon.width, icon.height, icon.pixels.len()),
            ));
        }

        let (encoding, payload) = encode_pixels(&icon.pixels);
        let total_len_u32 = RECORD_HEADER_BYTES
            .checked_add(payload.len())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| ShellWin32Error::InvalidState("record length overflow".into()))?;
        let header = build_record_header(key, icon.width, icon.height, encoding, &payload);

        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&inner.dir)
            .map_err(|e| io_err("create segmented cache dir", e))?;

        let rec_len_u64 = u64::from(total_len_u32);
        let needs_new_seg = inner.segments.back().is_none_or(|active| {
            active.len > SEGMENT_HEADER_BYTES as u64
                && active.len.saturating_add(rec_len_u64) > inner.max_segment_bytes
        });

        let mut rolled = false;
        if needs_new_seg {
            create_next_segment(&mut inner)?;
            evict_excess_segments(&mut inner);
            rolled = true;
        }

        let (seg_id, write_offset) = inner
            .segments
            .back()
            .map(|a| (a.id, a.len))
            .ok_or_else(|| ShellWin32Error::InvalidState("missing active cache segment".into()))?;

        let seg_path = segment_file_path(&inner.dir, seg_id);
        let mut file = OpenOptions::new()
            .write(true)
            .open(&seg_path)
            .map_err(|e| io_err("open segment", e))?;
        file.seek(SeekFrom::Start(write_offset))
            .map_err(|e| io_err("seek segment", e))?;
        file.write_all(&header)
            .map_err(|e| io_err("write segment header", e))?;
        file.write_all(&payload)
            .map_err(|e| io_err("write segment payload", e))?;

        if let Some(active) = inner.segments.back_mut() {
            active.len = write_offset.saturating_add(rec_len_u64);
        }
        inner.index.insert(
            key,
            RecordLoc {
                seg_id,
                offset: write_offset,
                total_len: total_len_u32,
            },
        );
        inner.dirty_writes = inner.dirty_writes.saturating_add(1);
        inner.index_dirty = true;
        if rolled || inner.dirty_writes >= INDEX_FLUSH_EVERY_WRITES {
            let _ = flush_index_locked(&mut inner);
        }
        Ok(())
    }

    /// Atomically checkpoints the in-memory index to `index.bin`.
    pub fn flush_index(&self) -> Result<()> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        flush_index_locked(&mut inner)
    }

    /// Deletes all segment files, `index.bin`, temp files, and legacy `.rgba` files in this cache
    /// directory and resets in-memory state.
    pub fn clear_all(&self) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.segments.clear();
        inner.index.clear();
        inner.dirty_writes = 0;
        inner.index_dirty = false;

        let Ok(entries) = fs::read_dir(&inner.dir) else {
            return 0;
        };
        let mut removed = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let is_cache_file = name.ends_with(".pack")
                || name == "index.bin"
                || name.ends_with(".rgba")
                || name.contains(".tmp.");
            if is_cache_file && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    /// Best-effort cleanup of legacy scattered `*.rgba` individual cache files (up to `max_files`).
    pub fn cleanup_legacy_rgba_files(&self, max_files: usize) -> usize {
        cleanup_legacy_rgba_files_in_dir(&self.dir, max_files)
    }

    /// Returns the filesystem path of segment `seg_id` (`seg_XXXXXXXX.pack`).
    pub fn segment_path(&self, seg_id: u32) -> PathBuf {
        segment_file_path(&self.dir, seg_id)
    }
}

impl Drop for SegmentedCacheInner {
    fn drop(&mut self) {
        if self.index_dirty && !is_process_shutting_down() && self.dir.is_dir() {
            let _ = flush_index_locked(self);
        }
    }
}

fn segment_file_path(dir: &Path, seg_id: u32) -> PathBuf {
    dir.join(format!("seg_{seg_id:08}.pack"))
}

fn index_file_path(dir: &Path) -> PathBuf {
    dir.join("index.bin")
}

fn parse_segment_id(file_name: &str) -> Option<u32> {
    let lower = file_name.to_ascii_lowercase();
    let stem = lower.strip_prefix("seg_")?.strip_suffix(".pack")?;
    (stem.len() == 8 && stem.bytes().all(|b| b.is_ascii_digit()))
        .then(|| stem.parse::<u32>().ok())
        .flatten()
        .filter(|&id| id > 0)
}

fn cleanup_legacy_rgba_files_in_dir(dir: &Path, max_files: usize) -> usize {
    if max_files == 0 {
        return 0;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        if removed >= max_files {
            break;
        }
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if (name.ends_with(".rgba") || name.contains(".tmp.")) && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn encode_pixels(rgba: &[u8]) -> (u8, Vec<u8>) {
    let pixels = rgba.as_chunks::<4>().0;
    if pixels.iter().all(|px| px[3] == 255) {
        let mut rgb = Vec::with_capacity(pixels.len() * 3);
        for px in pixels {
            rgb.extend_from_slice(&px[0..3]);
        }
        (ENCODING_OPAQUE_RGB24, rgb)
    } else {
        (ENCODING_RAW_RGBA, rgba.to_vec())
    }
}

fn build_record_header(
    key: IconCacheKey,
    width: u32,
    height: u32,
    encoding: u8,
    payload: &[u8],
) -> [u8; RECORD_HEADER_BYTES] {
    let mut meta = [0u8; 29];
    meta[0..16].copy_from_slice(&key.0.to_le_bytes());
    meta[16..20].copy_from_slice(&width.to_le_bytes());
    meta[20..24].copy_from_slice(&height.to_le_bytes());
    meta[24] = encoding;
    meta[25..29].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    let crc = record_crc32(&meta, payload);

    let mut header = [0u8; RECORD_HEADER_BYTES];
    header[0..4].copy_from_slice(&RECORD_MAGIC.to_le_bytes());
    header[4..33].copy_from_slice(&meta);
    header[33..37].copy_from_slice(&crc.to_le_bytes());
    header
}

fn parse_record_header(buf: &[u8]) -> Option<ParsedRecordHeader> {
    if buf.len() < RECORD_HEADER_BYTES || rd_u32(buf, 0)? != RECORD_MAGIC {
        return None;
    }
    let meta: [u8; 29] = buf[4..33].try_into().ok()?;
    let key = IconCacheKey(rd_u128(&meta, 0)?);
    let width = rd_u32(&meta, 16)?;
    let height = rd_u32(&meta, 20)?;
    let encoding = meta[24];
    let payload_len = rd_u32(&meta, 25)? as usize;
    let crc32 = rd_u32(buf, 33)?;
    let bpp: usize = match encoding {
        ENCODING_RAW_RGBA => 4,
        ENCODING_OPAQUE_RGB24 => 3,
        _ => return None,
    };
    if width == 0 || height == 0 || width > MAX_CACHED_THUMB_DIM || height > MAX_CACHED_THUMB_DIM {
        return None;
    }
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(bpp)?;
    (expected == payload_len).then_some(ParsedRecordHeader {
        meta,
        key,
        width,
        height,
        encoding,
        payload_len,
        crc32,
    })
}

fn decode_record(
    buf: &[u8],
    expected_key: Option<IconCacheKey>,
) -> Option<(IconCacheKey, StraightIconRgba)> {
    let hdr = parse_record_header(buf)?;
    if expected_key.is_some_and(|want| want != hdr.key) {
        return None;
    }
    let payload = buf.get(RECORD_HEADER_BYTES..RECORD_HEADER_BYTES.checked_add(hdr.payload_len)?)?;
    if record_crc32(&hdr.meta, payload) != hdr.crc32 {
        return None;
    }
    let pixels = match hdr.encoding {
        ENCODING_RAW_RGBA => payload.to_vec(),
        ENCODING_OPAQUE_RGB24 => {
            let mut rgba = Vec::with_capacity((hdr.width as usize) * (hdr.height as usize) * 4);
            for &[r, g, b] in payload.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
            rgba
        }
        _ => return None,
    };
    Some((
        hdr.key,
        StraightIconRgba {
            width: hdr.width,
            height: hdr.height,
            pixels,
        },
    ))
}

fn create_next_segment(inner: &mut SegmentedCacheInner) -> Result<()> {
    let next_id = inner.segments.back().map_or(1, |s| s.id.saturating_add(1));
    let path = segment_file_path(&inner.dir, next_id);
    let mut header = [0u8; SEGMENT_HEADER_BYTES];
    header[0..8].copy_from_slice(&SEGMENT_MAGIC);
    header[8..12].copy_from_slice(&SEGMENT_VERSION.to_le_bytes());

    let mut file = File::create(&path).map_err(|e| io_err("create segment", e))?;
    file.write_all(&header)
        .map_err(|e| io_err("write segment header", e))?;
    inner.segments.push_back(SegmentMeta {
        id: next_id,
        len: SEGMENT_HEADER_BYTES as u64,
        checkpoint_offset: SEGMENT_HEADER_BYTES as u64,
    });
    Ok(())
}

fn evict_excess_segments(inner: &mut SegmentedCacheInner) {
    while inner.segments.len() > inner.max_segments {
        let Some(cold) = inner.segments.pop_front() else {
            break;
        };
        let _ = fs::remove_file(segment_file_path(&inner.dir, cold.id));
        inner.index.retain(|_, loc| loc.seg_id != cold.id);
        inner.index_dirty = true;
    }
}

fn load_and_replay(inner: &mut SegmentedCacheInner) {
    let Ok(entries) = fs::read_dir(&inner.dir) else { return };
    let mut disk_segs: Vec<(u32, u64)> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| Some((parse_segment_id(&e.file_name().to_string_lossy())?, e.metadata().ok()?.len())))
        .collect();
    disk_segs.sort_unstable_by_key(|&(id, _)| id);

    let disk_map: HashMap<u32, u64> = disk_segs.iter().copied().collect();
    let (checkpoints, loaded_entries) = read_index_file(&inner.dir, &disk_map);
    inner.index = loaded_entries;

    let mut replayed_any = false;
    for (seg_id, file_len) in disk_segs {
        let path = segment_file_path(&inner.dir, seg_id);
        if !verify_segment_header(&path) {
            let _ = fs::remove_file(&path);
            inner.index.retain(|_, loc| loc.seg_id != seg_id);
            replayed_any = true;
            continue;
        }
        let cp = checkpoints.get(&seg_id).copied().unwrap_or(SEGMENT_HEADER_BYTES as u64)
            .clamp(SEGMENT_HEADER_BYTES as u64, file_len);
        let valid_end = if file_len > cp {
            replayed_any = true;
            replay_segment_tail(&path, seg_id, cp, file_len, &mut inner.index)
        } else {
            file_len
        };
        if valid_end < file_len && let Ok(f) = OpenOptions::new().write(true).open(&path) {
            let _ = f.set_len(valid_end);
        }
        inner.segments.push_back(SegmentMeta { id: seg_id, len: valid_end, checkpoint_offset: valid_end });
    }

    let before_evict = inner.segments.len();
    evict_excess_segments(inner);
    if replayed_any || inner.segments.len() != before_evict {
        let _ = flush_index_locked(inner);
    }
}

fn verify_segment_header(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else { return false };
    let mut header = [0u8; SEGMENT_HEADER_BYTES];
    file.read_exact(&mut header).is_ok()
        && header[0..8] == SEGMENT_MAGIC
        && rd_u32(&header, 8) == Some(SEGMENT_VERSION)
}

fn replay_segment_tail(
    path: &Path,
    seg_id: u32,
    start_offset: u64,
    file_len: u64,
    index: &mut HashMap<IconCacheKey, RecordLoc>,
) -> u64 {
    let Ok(mut file) = File::open(path) else { return start_offset };
    let mut offset = start_offset;
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return start_offset;
    }
    let mut hdr_buf = [0u8; RECORD_HEADER_BYTES];
    while offset.saturating_add(RECORD_HEADER_BYTES as u64) <= file_len {
        if file.read_exact(&mut hdr_buf).is_err() { break; }
        let Some(hdr) = parse_record_header(&hdr_buf) else { break };
        let Some(total_len) = RECORD_HEADER_BYTES.checked_add(hdr.payload_len) else { break };
        let Some(next_offset) = offset.checked_add(total_len as u64) else { break };
        if next_offset > file_len { break; }
        let mut payload = vec![0u8; hdr.payload_len];
        if file.read_exact(&mut payload).is_err() || record_crc32(&hdr.meta, &payload) != hdr.crc32 {
            break;
        }
        if let Ok(total_u32) = u32::try_from(total_len) {
            index.insert(hdr.key, RecordLoc { seg_id, offset, total_len: total_u32 });
        }
        offset = next_offset;
    }
    offset
}

fn read_index_file(
    dir: &Path,
    disk_segs: &HashMap<u32, u64>,
) -> (HashMap<u32, u64>, HashMap<IconCacheKey, RecordLoc>) {
    let (mut checkpoints, mut entries) = (HashMap::new(), HashMap::new());
    let Ok(bytes) = fs::read(index_file_path(dir)) else { return (checkpoints, entries) };
    if bytes.len() < INDEX_HEADER_BYTES || bytes[0..8] != INDEX_MAGIC || rd_u32(&bytes, 8) != Some(INDEX_VERSION) {
        return (checkpoints, entries);
    }
    let (Some(seg_count), Some(entry_count), Some(stored_crc)) =
        (rd_u32(&bytes, 24), rd_u32(&bytes, 28), rd_u32(&bytes, 32))
    else { return (checkpoints, entries) };
    let body = &bytes[INDEX_HEADER_BYTES..];
    let expected_body = (seg_count as usize).checked_mul(INDEX_SEG_ENTRY_BYTES)
        .and_then(|s| (entry_count as usize).checked_mul(INDEX_KEY_ENTRY_BYTES)?.checked_add(s));
    if expected_body != Some(body.len()) || crc32_slice(body) != stored_crc {
        return (checkpoints, entries);
    }

    let mut pos = 0usize;
    for _ in 0..seg_count {
        if let (Some(seg_id), Some(cp)) = (rd_u32(body, pos), rd_u64(body, pos + 4))
            && let Some(&file_len) = disk_segs.get(&seg_id)
        {
            checkpoints.insert(seg_id, cp.min(file_len));
        }
        pos += INDEX_SEG_ENTRY_BYTES;
    }
    for _ in 0..entry_count {
        if let (Some(k), Some(seg_id), Some(offset), Some(total_len)) =
            (rd_u128(body, pos), rd_u32(body, pos + 16), rd_u64(body, pos + 20), rd_u32(body, pos + 28))
            && let Some(&file_len) = disk_segs.get(&seg_id)
            && offset >= SEGMENT_HEADER_BYTES as u64
            && total_len >= RECORD_HEADER_BYTES as u32
            && offset.saturating_add(u64::from(total_len)) <= file_len
        {
            entries.insert(IconCacheKey(k), RecordLoc { seg_id, offset, total_len });
        }
        pos += INDEX_KEY_ENTRY_BYTES;
    }
    (checkpoints, entries)
}

fn flush_index_locked(inner: &mut SegmentedCacheInner) -> Result<()> {
    fs::create_dir_all(&inner.dir).map_err(|e| io_err("create segmented cache dir", e))?;
    let mut body = Vec::with_capacity(
        inner.segments.len() * INDEX_SEG_ENTRY_BYTES + inner.index.len() * INDEX_KEY_ENTRY_BYTES,
    );
    for seg in &mut inner.segments {
        seg.checkpoint_offset = seg.len;
        body.extend_from_slice(&seg.id.to_le_bytes());
        body.extend_from_slice(&seg.checkpoint_offset.to_le_bytes());
    }
    for (&key, &loc) in &inner.index {
        body.extend_from_slice(&key.0.to_le_bytes());
        body.extend_from_slice(&loc.seg_id.to_le_bytes());
        body.extend_from_slice(&loc.offset.to_le_bytes());
        body.extend_from_slice(&loc.total_len.to_le_bytes());
    }

    let (active_id, active_off) = inner.segments.back().map_or((0u32, 0u64), |s| (s.id, s.checkpoint_offset));
    let mut header = [0u8; INDEX_HEADER_BYTES];
    header[0..8].copy_from_slice(&INDEX_MAGIC);
    header[8..12].copy_from_slice(&INDEX_VERSION.to_le_bytes());
    header[12..16].copy_from_slice(&active_id.to_le_bytes());
    header[16..24].copy_from_slice(&active_off.to_le_bytes());
    header[24..28].copy_from_slice(&(inner.segments.len() as u32).to_le_bytes());
    header[28..32].copy_from_slice(&(inner.index.len() as u32).to_le_bytes());
    header[32..36].copy_from_slice(&crc32_slice(&body).to_le_bytes());

    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = inner.dir.join(format!("index.tmp.{}.{seq}", std::process::id()));
    let dst_path = index_file_path(&inner.dir);
    let write_res = File::create(&tmp_path).and_then(|mut f| {
        f.write_all(&header)?;
        f.write_all(&body)
    });
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(io_err("write segmented index temp", e));
    }
    let wide_src = HSTRING::from(tmp_path.as_os_str());
    let wide_dst = HSTRING::from(dst_path.as_os_str());
    if let Err(e) = unsafe { MoveFileExW(&wide_src, &wide_dst, MOVEFILE_REPLACE_EXISTING) } {
        let _ = fs::remove_file(&tmp_path);
        return Err(ShellWin32Error::win32("MoveFileExW(segmented_index)", e));
    }
    inner.dirty_writes = 0;
    inner.index_dirty = false;
    Ok(())
}
