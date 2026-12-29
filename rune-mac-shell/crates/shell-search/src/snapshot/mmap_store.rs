//! Zero-copy Win32 memory-mapped columnar index snapshot reader/writer (`SR-P1-04`).
//!
//! Format: `NSIDX02M` (8-byte aligned columnar layout) mapped read-only via Win32
//! `CreateFileMappingW(PAGE_READONLY)` + `MapViewOfFile(FILE_MAP_READ)` with strict CRC32,
//! alignment, UTF-8, and bounds validation.

use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::mem::{align_of, size_of};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::slice;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY,
    UnmapViewOfFile,
};
use windows::core::PCWSTR;

use crate::index::arena::NameSpan;
use crate::index::fid_table::NodeFids;
use crate::index::volume_index::{
    PARENT_ROOT, UNKNOWN_MODIFIED_SECS, UNKNOWN_SIZE_BYTES, VolumeIndex, node_attr,
};
use crate::snapshot::codec::PublishedVolume;
use crate::snapshot::crc32::Crc32Hasher;
use crate::snapshot::store::replace_file_atomic;
use crate::usn::types::{Fid, Usn, VolumeFsKind};

/// 8-byte magic header identifying zero-copy memory-mapped columnar snapshots.
pub const MMAP_SNAPSHOT_MAGIC: &[u8; 8] = b"NSIDX02M";
/// Schema version for the `NSIDX02M` columnar layout.
pub const MMAP_SNAPSHOT_VERSION: u32 = 1;
/// Byte alignment enforced on every columnar section inside `NSIDX02M`.
pub const MMAP_COLUMN_ALIGN: usize = 8;

const MMAP_HEADER_BYTES: usize = 64;
const VOLUME_ENTRY_BYTES: usize = 144;
const MAX_VOLUMES: usize = 64;
const FID_MODE_NONE: u8 = 0;
const FID_MODE_COMPACT64: u8 = 1;
const FID_MODE_FULL128: u8 = 2;
const META_MODE_SPARSE_MTIME: u8 = 0;
const META_MODE_DENSE_FALLBACK: u8 = 1;

#[derive(Debug, Clone, Copy)]
struct ColumnRange {
    offset: usize,
    len: usize,
}

#[derive(Debug, Clone)]
struct MappedVolumeDescriptor {
    volume_id: u8,
    fs_kind: VolumeFsKind,
    node_count: usize,
    usn_journal_id: u64,
    last_usn: Usn,
    mount_point: ColumnRange,
    volume_guid: ColumnRange,
    label: ColumnRange,
    meta_blob: ColumnRange,
    parent_ids: ColumnRange,
    attr_bits: ColumnRange,
    ext_ids: ColumnRange,
    char_masks: ColumnRange,
    name_spans: ColumnRange,
    string_arena_bytes: ColumnRange,
}

/// Safe RAII wrapper owning a read-only Win32 `CreateFileMappingW` + `MapViewOfFile` snapshot.
pub struct MappedSnapshotFile {
    _file: File,
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
    volumes: Vec<MappedVolumeDescriptor>,
}

// SAFETY: The mapped view is strictly read-only (`PAGE_READONLY` / `FILE_MAP_READ`) and immutable.
unsafe impl Send for MappedSnapshotFile {}
// SAFETY: Concurrent read-only access across threads to an immutable memory mapping is safe.
unsafe impl Sync for MappedSnapshotFile {}

impl Drop for MappedSnapshotFile {
    fn drop(&mut self) {
        if !self.view.Value.is_null() {
            // SAFETY: `self.view` was produced by `MapViewOfFile` and is unmapped once.
            let _ = unsafe { UnmapViewOfFile(self.view) };
            self.view = MEMORY_MAPPED_VIEW_ADDRESS { Value: std::ptr::null_mut() };
        }
        if !self.mapping.is_invalid() && self.mapping != INVALID_HANDLE_VALUE {
            // SAFETY: `self.mapping` was produced by `CreateFileMappingW` and is closed once.
            let _ = unsafe { CloseHandle(self.mapping) };
            self.mapping = INVALID_HANDLE_VALUE;
        }
    }
}

impl MappedSnapshotFile {
    /// Returns the raw read-only memory-mapped byte slice of the entire snapshot file.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: `self.view.Value` is valid for `self.len` immutable bytes for `&self`'s lifetime.
        unsafe { slice::from_raw_parts(self.view.Value.cast::<u8>(), self.len) }
    }

    #[inline]
    pub fn volume_count(&self) -> usize {
        self.volumes.len()
    }

    /// Returns a zero-copy columnar view over volume `index`.
    #[inline]
    pub fn volume(&self, index: usize) -> Option<MappedVolumeView<'_>> {
        let desc = self.volumes.get(index)?;
        Some(MappedVolumeView { bytes: self.as_bytes(), desc })
    }

    /// Materializes all mapped volumes into mutable [`VolumeIndex`] instances using bulk copies.
    pub fn to_volume_indexes(&self) -> io::Result<Vec<VolumeIndex>> {
        let mut out = Vec::with_capacity(self.volumes.len());
        for idx in 0..self.volumes.len() {
            if let Some(view) = self.volume(idx) {
                out.push(view.to_volume_index()?);
            }
        }
        Ok(out)
    }
}

/// Zero-copy read-only view over a single volume's 8-byte aligned columns inside a
/// [`MappedSnapshotFile`].
#[derive(Clone, Copy)]
pub struct MappedVolumeView<'a> {
    bytes: &'a [u8],
    desc: &'a MappedVolumeDescriptor,
}

impl<'a> MappedVolumeView<'a> {
    #[inline]
    pub fn volume_id(&self) -> u8 {
        self.desc.volume_id
    }
    #[inline]
    pub fn fs_kind(&self) -> VolumeFsKind {
        self.desc.fs_kind
    }
    #[inline]
    pub fn usn_journal_id(&self) -> u64 {
        self.desc.usn_journal_id
    }
    #[inline]
    pub fn last_usn(&self) -> Usn {
        self.desc.last_usn
    }
    #[inline]
    pub fn node_count(&self) -> usize {
        self.desc.node_count
    }
    #[inline]
    pub fn mount_point(&self) -> &'a str {
        str_range(self.bytes, self.desc.mount_point)
    }
    #[inline]
    pub fn volume_guid(&self) -> &'a str {
        str_range(self.bytes, self.desc.volume_guid)
    }
    #[inline]
    pub fn label(&self) -> &'a str {
        str_range(self.bytes, self.desc.label)
    }
    #[inline]
    pub fn parent_ids(&self) -> &'a [u32] {
        typed_slice(self.bytes, self.desc.parent_ids, self.desc.node_count)
    }
    #[inline]
    pub fn attr_bits(&self) -> &'a [u8] {
        byte_range(self.bytes, self.desc.attr_bits)
    }
    #[inline]
    pub fn ext_ids(&self) -> &'a [u16] {
        typed_slice(self.bytes, self.desc.ext_ids, self.desc.node_count)
    }
    #[inline]
    pub fn char_masks(&self) -> &'a [u32] {
        typed_slice(self.bytes, self.desc.char_masks, self.desc.node_count)
    }
    #[inline]
    pub fn name_spans(&self) -> &'a [NameSpan] {
        typed_slice(self.bytes, self.desc.name_spans, self.desc.node_count)
    }
    #[inline]
    pub fn string_arena_bytes(&self) -> &'a [u8] {
        byte_range(self.bytes, self.desc.string_arena_bytes)
    }

    /// Resolves `local_id`'s filename directly from the memory-mapped string arena (zero copy).
    #[inline]
    pub fn name_of(&self, local_id: u32) -> &'a str {
        let Some(&span) = self.name_spans().get(local_id as usize) else {
            return "";
        };
        let arena = str_range(self.bytes, self.desc.string_arena_bytes);
        let start = span.offset as usize;
        let end = start.saturating_add(span.len as usize);
        arena.get(start..end).unwrap_or_default()
    }

    /// Converts this mapped volume into a live [`VolumeIndex`] via direct bulk column copies.
    pub fn to_volume_index(&self) -> io::Result<VolumeIndex> {
        let meta = parse_volume_meta_blob(
            byte_range(self.bytes, self.desc.meta_blob),
            self.desc.node_count,
        )
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "corrupt NSIDX02M metadata"))?;

        let mut vol = VolumeIndex::from_mapped_columns(
            self.volume_id(),
            meta.mount_point,
            meta.volume_guid,
            meta.label,
            self.fs_kind(),
            self.usn_journal_id(),
            self.last_usn(),
            self.parent_ids(),
            self.attr_bits(),
            self.ext_ids(),
            self.char_masks(),
            self.name_spans(),
            self.string_arena_bytes(),
            meta.ext_entries,
            meta.fids,
        );
        for (id, initials) in meta.pinyin_entries {
            vol.set_mapped_pinyin(id, &initials);
        }
        for (id, usn) in meta.node_usns {
            vol.set_node_usn(id, usn);
        }
        for (id, mtime) in meta.live_mtimes {
            vol.set_node_modified_secs(id, mtime);
        }
        if let Some((mtimes, sizes)) = meta.dense_meta {
            for (idx, (&mtime, &size)) in mtimes.iter().zip(&sizes).enumerate() {
                if mtime != UNKNOWN_MODIFIED_SECS && size != UNKNOWN_SIZE_BYTES {
                    vol.set_node_known_meta(idx as u32, size, mtime);
                } else if mtime != UNKNOWN_MODIFIED_SECS {
                    vol.set_node_modified_secs(idx as u32, mtime);
                }
            }
        }
        vol.finish_bulk_load();
        Ok(vol)
    }
}

/// Atomically writes `volumes` in the 8-byte aligned zero-copy `NSIDX02M` columnar format.
pub fn save_mapped_snapshot_atomic(path: &Path, volumes: &[Arc<VolumeIndex>]) -> io::Result<()> {
    if volumes.len() > MAX_VOLUMES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too many volumes"));
    }
    let prepared = volumes.iter().map(|v| prepare_volume(v)).collect::<io::Result<Vec<_>>>()?;
    save_prepared_mapped_atomic(path, &prepared)
}

pub(crate) fn save_mapped_published_atomic(path: &Path, volumes: &[PublishedVolume]) -> io::Result<()> {
    if volumes.len() > MAX_VOLUMES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too many volumes"));
    }
    let prepared = volumes.iter().map(|v| prepare_volume(&v.inner.read())).collect::<io::Result<Vec<_>>>()?;
    save_prepared_mapped_atomic(path, &prepared)
}

fn save_prepared_mapped_atomic(path: &Path, prepared: &[PreparedVolume]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension(format!("nsidxm.tmp.{}", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        write_prepared_snapshot_to_file(&mut file, prepared)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    replace_file_atomic(&tmp_path, path)
}

/// Opens and validates an `NSIDX02M` snapshot via Win32 `CreateFileMappingW` + `MapViewOfFile`.
/// Missing, truncated, wrong-magic, or CRC-corrupted files safely return `Ok(None)`.
pub fn open_mapped_snapshot(path: &Path) -> io::Result<Option<MappedSnapshotFile>> {
    let Ok(file) = File::open(path) else {
        return Ok(None);
    };
    let file_len_u64 = file.metadata()?.len();
    if file_len_u64 < MMAP_HEADER_BYTES as u64 {
        return Ok(None);
    }
    let Ok(file_len) = usize::try_from(file_len_u64) else {
        return Ok(None);
    };

    // SAFETY: `file` stays open while creating and mapping the read-only kernel section.
    let mapping = unsafe {
        CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, PCWSTR::null())
    }
    .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;

    // SAFETY: `mapping` is a valid read-only file mapping of length `file_len`.
    let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, file_len) };
    if view.Value.is_null() {
        let err = io::Error::last_os_error();
        let _ = unsafe { CloseHandle(mapping) };
        return Err(err);
    }

    let mut mapped = MappedSnapshotFile {
        _file: file,
        mapping,
        view,
        len: file_len,
        volumes: Vec::new(),
    };
    let Some(descriptors) = validate_mapped_bytes(mapped.as_bytes()) else {
        return Ok(None);
    };
    mapped.volumes = descriptors;
    Ok(Some(mapped))
}

/// Opens an `NSIDX02M` mapped snapshot and materializes all `VolumeIndex`es.
pub fn load_mapped_snapshot(path: &Path) -> io::Result<Option<Vec<VolumeIndex>>> {
    let Some(mapped) = open_mapped_snapshot(path)? else {
        return Ok(None);
    };
    Ok(Some(mapped.to_volume_indexes()?))
}

// ---------------------------------------------------------------------------
// Writer helpers
// ---------------------------------------------------------------------------

struct PreparedVolume {
    volume_id: u8,
    fs_kind: u8,
    node_count: u32,
    usn_journal_id: u64,
    last_usn: i64,
    meta_blob: Vec<u8>,
    parent_ids: Vec<u32>,
    attr_bits: Vec<u8>,
    ext_ids: Vec<u16>,
    char_masks: Vec<u32>,
    name_spans: Vec<NameSpan>,
    arena_bytes: Vec<u8>,
}

impl PreparedVolume {
    fn section_slices(&self) -> [&[u8]; 7] {
        [
            &self.meta_blob,
            slice_as_bytes(&self.parent_ids),
            &self.attr_bits,
            slice_as_bytes(&self.ext_ids),
            slice_as_bytes(&self.char_masks),
            slice_as_bytes(&self.name_spans),
            &self.arena_bytes,
        ]
    }
}

fn prepare_volume(vol: &VolumeIndex) -> io::Result<PreparedVolume> {
    let live = vol.live_count;
    let remap = (live != vol.len()).then(|| {
        let mut next = 0u32;
        vol.attr_bits
            .iter()
            .map(|&b| if b & node_attr::DELETED != 0 { PARENT_ROOT } else { let id = next; next += 1; id })
            .collect::<Vec<_>>()
    });

    let mut parent_ids = Vec::with_capacity(live);
    let mut attr_bits = Vec::with_capacity(live);
    let mut ext_ids = Vec::with_capacity(live);
    let mut char_masks = Vec::with_capacity(live);
    let mut name_spans = Vec::with_capacity(live);
    let mut arena_bytes = Vec::with_capacity(vol.arena.len_bytes());
    let mut pinyin = Vec::new();
    let mut node_usns = Vec::new();
    let mut live_mtimes = Vec::new();
    let persist_dense = vol.fs_kind == VolumeFsKind::FallbackWalk;
    let mut dense = Vec::with_capacity(if persist_dense { live } else { 0 });

    let fids_lock = vol.snapshot_fids();
    let fids_guard = fids_lock.as_ref().map(|l| l.read());
    let (fid_mode, mut fids64, mut fids128) = match fids_guard.as_deref() {
        Some(NodeFids::Compact64(_)) => (FID_MODE_COMPACT64, Vec::with_capacity(live), Vec::new()),
        Some(NodeFids::Full128(_)) => (FID_MODE_FULL128, Vec::new(), Vec::with_capacity(live)),
        None => (FID_MODE_NONE, Vec::new(), Vec::new()),
    };

    let mut new_id = 0u32;
    for i in 0..vol.len() {
        let old_id = i as u32;
        if vol.is_deleted(old_id) {
            continue;
        }
        let mut parent = vol.parent_ids[i];
        if let Some(ids) = &remap {
            parent = ids.get(parent as usize).copied().unwrap_or(PARENT_ROOT);
        }
        parent_ids.push(parent);
        attr_bits.push(vol.attr_bits[i]);
        ext_ids.push(vol.ext_ids[i]);
        char_masks.push(vol.char_mask_of(old_id));

        let name = vol.name_of(old_id);
        let offset = u32::try_from(arena_bytes.len()).map_err(|_| io::ErrorKind::InvalidData)?;
        let len = u16::try_from(name.len()).map_err(|_| io::ErrorKind::InvalidData)?;
        arena_bytes.extend_from_slice(name.as_bytes());
        name_spans.push(NameSpan::new(offset, len, 0));

        if let Some(g) = fids_guard.as_deref() {
            match g {
                NodeFids::Compact64(v) => fids64.push(v.get(i).copied().unwrap_or(0)),
                NodeFids::Full128(v) => fids128.push(v.get(i).copied().map_or(0, Fid::raw)),
            }
        }
        if let Some(py) = vol.pinyin_of(old_id).filter(|s| !s.is_empty()) {
            pinyin.push((new_id, py.to_string()));
        }
        let usn = vol.node_usn_of(old_id);
        if usn != 0 {
            node_usns.push((new_id, usn));
        }
        if persist_dense {
            dense.push((
                vol.modified_epoch_of(old_id).unwrap_or(UNKNOWN_MODIFIED_SECS),
                vol.size_bytes_of(old_id).unwrap_or(UNKNOWN_SIZE_BYTES),
            ));
        } else if let Some(mtime) = vol.live_modified_secs_of(old_id) {
            live_mtimes.push((new_id, mtime));
        }
        new_id += 1;
    }

    let meta_blob = encode_meta_blob(
        vol,
        fid_mode,
        &fids64,
        &fids128,
        &pinyin,
        &node_usns,
        persist_dense,
        &live_mtimes,
        &dense,
    )?;

    Ok(PreparedVolume {
        volume_id: vol.volume_id,
        fs_kind: vol.fs_kind.to_u8(),
        node_count: new_id,
        usn_journal_id: vol.usn_journal_id,
        last_usn: vol.last_usn,
        meta_blob,
        parent_ids,
        attr_bits,
        ext_ids,
        char_masks,
        name_spans,
        arena_bytes,
    })
}

#[allow(clippy::too_many_arguments)]
fn encode_meta_blob(
    vol: &VolumeIndex,
    fid_mode: u8,
    fids64: &[u64],
    fids128: &[u128],
    pinyin: &[(u32, String)],
    node_usns: &[(u32, i64)],
    persist_dense: bool,
    live_mtimes: &[(u32, i64)],
    dense: &[(i64, u64)],
) -> io::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(256);
    push_str_u16(&mut buf, &vol.mount_point)?;
    push_str_u16(&mut buf, &vol.volume_guid)?;
    push_str_u16(&mut buf, &vol.label)?;

    let exts = vol.ext_table.entries();
    buf.extend_from_slice(&(exts.len() as u32).to_le_bytes());
    for ext in exts {
        push_str_u16(&mut buf, ext)?;
    }

    buf.push(fid_mode);
    match fid_mode {
        FID_MODE_COMPACT64 => fids64.iter().for_each(|f| buf.extend_from_slice(&f.to_le_bytes())),
        FID_MODE_FULL128 => fids128.iter().for_each(|f| buf.extend_from_slice(&f.to_le_bytes())),
        _ => {}
    }

    buf.extend_from_slice(&(pinyin.len() as u32).to_le_bytes());
    for (id, py) in pinyin {
        buf.extend_from_slice(&id.to_le_bytes());
        push_str_u16(&mut buf, py)?;
    }

    buf.extend_from_slice(&(node_usns.len() as u32).to_le_bytes());
    for &(id, usn) in node_usns {
        buf.extend_from_slice(&id.to_le_bytes());
        buf.extend_from_slice(&usn.to_le_bytes());
    }

    if persist_dense {
        buf.push(META_MODE_DENSE_FALLBACK);
        for &(mtime, size) in dense {
            buf.extend_from_slice(&mtime.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
        }
    } else {
        buf.push(META_MODE_SPARSE_MTIME);
        buf.extend_from_slice(&(live_mtimes.len() as u32).to_le_bytes());
        for &(id, mtime) in live_mtimes {
            buf.extend_from_slice(&id.to_le_bytes());
            buf.extend_from_slice(&mtime.to_le_bytes());
        }
    }
    Ok(buf)
}

fn write_prepared_snapshot_to_file(file: &mut File, prepared: &[PreparedVolume]) -> io::Result<()> {
    let vol_count = prepared.len();
    let table_offset = MMAP_HEADER_BYTES;
    let mut cursor = align_up(table_offset + vol_count * VOLUME_ENTRY_BYTES);
    let mut table_bytes = Vec::with_capacity(vol_count * VOLUME_ENTRY_BYTES);
    let mut section_offsets: Vec<[usize; 7]> = Vec::with_capacity(vol_count);

    for p in prepared {
        let slices = p.section_slices();
        let mut entry = [0u8; VOLUME_ENTRY_BYTES];
        entry[0] = p.volume_id;
        entry[1] = p.fs_kind;
        entry[4..8].copy_from_slice(&p.node_count.to_le_bytes());
        entry[8..16].copy_from_slice(&p.usn_journal_id.to_le_bytes());
        entry[16..24].copy_from_slice(&p.last_usn.to_le_bytes());
        let mut offs = [0usize; 7];
        for (k, data) in slices.iter().enumerate() {
            offs[k] = cursor;
            write_range(&mut entry, 24 + k * 16, cursor, data.len());
            cursor = align_up(cursor + data.len());
        }
        table_bytes.extend_from_slice(&entry);
        section_offsets.push(offs);
    }

    let total_file_bytes = cursor;
    let mut crc = Crc32Hasher::new();
    let mut out = BufWriter::with_capacity(64 * 1024, file);
    out.write_all(&[0u8; MMAP_HEADER_BYTES])?;

    let mut pos = MMAP_HEADER_BYTES;
    write_hashed(&mut out, &mut crc, &table_bytes, &mut pos)?;
    write_pad_to(&mut out, &mut crc, align_up(pos), &mut pos)?;

    for (p, offs) in prepared.iter().zip(section_offsets) {
        for (data, off) in p.section_slices().into_iter().zip(offs) {
            write_pad_to(&mut out, &mut crc, off, &mut pos)?;
            write_hashed(&mut out, &mut crc, data, &mut pos)?;
        }
        write_pad_to(&mut out, &mut crc, align_up(pos), &mut pos)?;
    }

    debug_assert_eq!(pos, total_file_bytes);
    let saved_secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let mut header = [0u8; MMAP_HEADER_BYTES];
    header[..8].copy_from_slice(MMAP_SNAPSHOT_MAGIC);
    header[8..12].copy_from_slice(&MMAP_SNAPSHOT_VERSION.to_le_bytes());
    header[16..20].copy_from_slice(&(vol_count as u32).to_le_bytes());
    header[20..24].copy_from_slice(&crc.finalize().to_le_bytes());
    header[24..32].copy_from_slice(&saved_secs.to_le_bytes());
    header[32..40].copy_from_slice(&(total_file_bytes as u64).to_le_bytes());
    header[40..48].copy_from_slice(&(table_offset as u64).to_le_bytes());

    out.flush()?;
    let inner = out.into_inner().map_err(io::IntoInnerError::into_error)?;
    inner.seek(SeekFrom::Start(0))?;
    inner.write_all(&header)?;
    inner.flush()
}

// ---------------------------------------------------------------------------
// Validation & decoding helpers
// ---------------------------------------------------------------------------

fn validate_mapped_bytes(bytes: &[u8]) -> Option<Vec<MappedVolumeDescriptor>> {
    if bytes.len() < MMAP_HEADER_BYTES
        || &bytes[..8] != MMAP_SNAPSHOT_MAGIC
        || read_u32(bytes, 8) != MMAP_SNAPSHOT_VERSION
        || read_u32(bytes, 12) != 0
    {
        return None;
    }
    let vol_count = read_u32(bytes, 16) as usize;
    let expected_crc = read_u32(bytes, 20);
    let total_file_bytes = read_u64(bytes, 32) as usize;
    let table_offset = read_u64(bytes, 40) as usize;
    if vol_count > MAX_VOLUMES || total_file_bytes != bytes.len() || table_offset != MMAP_HEADER_BYTES {
        return None;
    }

    let mut hasher = Crc32Hasher::new();
    hasher.update(&bytes[MMAP_HEADER_BYTES..]);
    if hasher.finalize() != expected_crc {
        return None;
    }

    let table_end = table_offset.checked_add(vol_count.checked_mul(VOLUME_ENTRY_BYTES)?)?;
    if table_end > bytes.len() {
        return None;
    }
    (0..vol_count)
        .map(|i| validate_volume_entry(bytes, table_offset + i * VOLUME_ENTRY_BYTES, table_end))
        .collect()
}

fn validate_volume_entry(
    bytes: &[u8],
    base: usize,
    min_off: usize,
) -> Option<MappedVolumeDescriptor> {
    let volume_id = bytes[base];
    if volume_id >= MAX_VOLUMES as u8 {
        return None;
    }
    let fs_kind = VolumeFsKind::from_u8(bytes[base + 1])?;
    let n = read_u32(bytes, base + 4) as usize;
    let usn_journal_id = read_u64(bytes, base + 8);
    let last_usn = read_i64(bytes, base + 16);

    let meta_blob = checked_range(bytes, base + 24, min_off, None)?;
    let parent_ids = checked_range(bytes, base + 40, min_off, Some(n.checked_mul(size_of::<u32>())?))?;
    let attr_bits = checked_range(bytes, base + 56, min_off, Some(n))?;
    let ext_ids = checked_range(bytes, base + 72, min_off, Some(n.checked_mul(size_of::<u16>())?))?;
    let char_masks = checked_range(bytes, base + 88, min_off, Some(n.checked_mul(size_of::<u32>())?))?;
    let name_spans = checked_range(bytes, base + 104, min_off, Some(n.checked_mul(size_of::<NameSpan>())?))?;
    let string_arena_bytes = checked_range(bytes, base + 120, min_off, None)?;

    let base_ptr = bytes.as_ptr() as usize;
    if !(base_ptr + parent_ids.offset).is_multiple_of(align_of::<u32>())
        || !(base_ptr + ext_ids.offset).is_multiple_of(align_of::<u16>())
        || !(base_ptr + char_masks.offset).is_multiple_of(align_of::<u32>())
        || !(base_ptr + name_spans.offset).is_multiple_of(align_of::<NameSpan>())
    {
        return None;
    }

    let arena_str = std::str::from_utf8(byte_range(bytes, string_arena_bytes)).ok()?;
    for span in typed_slice::<NameSpan>(bytes, name_spans, n) {
        let start = span.offset as usize;
        let end = start.checked_add(span.len as usize)?;
        if end > arena_str.len() || !arena_str.is_char_boundary(start) || !arena_str.is_char_boundary(end) {
            return None;
        }
    }
    if typed_slice::<u32>(bytes, parent_ids, n)
        .iter()
        .any(|&p| p != PARENT_ROOT && (p as usize) >= n)
        || byte_range(bytes, attr_bits).iter().any(|&b| (b & node_attr::DELETED) != 0)
    {
        return None;
    }

    let (mount_point, volume_guid, label) = parse_leading_meta_strings(bytes, meta_blob)?;

    Some(MappedVolumeDescriptor {
        volume_id,
        fs_kind,
        node_count: n,
        usn_journal_id,
        last_usn,
        mount_point,
        volume_guid,
        label,
        meta_blob,
        parent_ids,
        attr_bits,
        ext_ids,
        char_masks,
        name_spans,
        string_arena_bytes,
    })
}

fn parse_leading_meta_strings(
    bytes: &[u8],
    meta_blob: ColumnRange,
) -> Option<(ColumnRange, ColumnRange, ColumnRange)> {
    let mut pos = meta_blob.offset;
    let end = meta_blob.offset + meta_blob.len;
    let mut next_str = || -> Option<ColumnRange> {
        if pos.checked_add(2)? > end {
            return None;
        }
        let len = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos += 2;
        let next = pos.checked_add(len)?;
        if next > end {
            return None;
        }
        let range = ColumnRange { offset: pos, len };
        std::str::from_utf8(byte_range(bytes, range)).ok()?;
        pos = next;
        Some(range)
    };
    Some((next_str()?, next_str()?, next_str()?))
}

struct ParsedVolumeMeta {
    mount_point: String,
    volume_guid: String,
    label: String,
    ext_entries: Vec<String>,
    fids: Option<Vec<Fid>>,
    pinyin_entries: Vec<(u32, String)>,
    node_usns: Vec<(u32, i64)>,
    live_mtimes: Vec<(u32, i64)>,
    dense_meta: Option<(Vec<i64>, Vec<u64>)>,
}

struct ByteCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.pos.checked_add(N)?;
        let slice = self.buf.get(self.pos..end)?;
        self.pos = end;
        slice.try_into().ok()
    }
    fn read_u8(&mut self) -> Option<u8> {
        Some(self.take::<1>()?[0])
    }
    fn read_u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take::<4>()?))
    }
    fn read_u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take::<8>()?))
    }
    fn read_i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take::<8>()?))
    }
    fn read_u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.take::<16>()?))
    }
    fn read_str(&mut self) -> Option<String> {
        let len = u16::from_le_bytes(self.take::<2>()?) as usize;
        let end = self.pos.checked_add(len)?;
        let s = std::str::from_utf8(self.buf.get(self.pos..end)?).ok()?.to_owned();
        self.pos = end;
        Some(s)
    }
}

fn parse_volume_meta_blob(blob: &[u8], node_count: usize) -> Option<ParsedVolumeMeta> {
    let mut c = ByteCursor::new(blob);
    let mount_point = c.read_str()?;
    let volume_guid = c.read_str()?;
    let label = c.read_str()?;

    let ext_count = c.read_u32()? as usize;
    if ext_count > 65_536 {
        return None;
    }
    let mut ext_entries = Vec::with_capacity(ext_count);
    for _ in 0..ext_count {
        ext_entries.push(c.read_str()?);
    }

    let fids = match c.read_u8()? {
        FID_MODE_NONE => None,
        FID_MODE_COMPACT64 => {
            let mut list = Vec::with_capacity(node_count);
            for _ in 0..node_count {
                list.push(Fid::from_ntfs(c.read_u64()?));
            }
            Some(list)
        }
        FID_MODE_FULL128 => {
            let mut list = Vec::with_capacity(node_count);
            for _ in 0..node_count {
                list.push(Fid(c.read_u128()?));
            }
            Some(list)
        }
        _ => return None,
    };

    let py_count = c.read_u32()? as usize;
    if py_count > node_count {
        return None;
    }
    let mut pinyin_entries = Vec::with_capacity(py_count);
    for _ in 0..py_count {
        let id = c.read_u32()?;
        let initials = c.read_str()?;
        if (id as usize) >= node_count {
            return None;
        }
        pinyin_entries.push((id, initials));
    }

    let usn_count = c.read_u32()? as usize;
    if usn_count > node_count {
        return None;
    }
    let mut node_usns = Vec::with_capacity(usn_count);
    for _ in 0..usn_count {
        let id = c.read_u32()?;
        let usn = c.read_i64()?;
        if (id as usize) >= node_count {
            return None;
        }
        node_usns.push((id, usn));
    }

    let mut live_mtimes = Vec::new();
    let mut dense_meta = None;
    match c.read_u8()? {
        META_MODE_SPARSE_MTIME => {
            let count = c.read_u32()? as usize;
            if count > node_count {
                return None;
            }
            live_mtimes.reserve(count);
            for _ in 0..count {
                let id = c.read_u32()?;
                let mtime = c.read_i64()?;
                if (id as usize) >= node_count {
                    return None;
                }
                live_mtimes.push((id, mtime));
            }
        }
        META_MODE_DENSE_FALLBACK => {
            let mut mtimes = Vec::with_capacity(node_count);
            let mut sizes = Vec::with_capacity(node_count);
            for _ in 0..node_count {
                mtimes.push(c.read_i64()?);
                sizes.push(c.read_u64()?);
            }
            dense_meta = Some((mtimes, sizes));
        }
        _ => return None,
    }

    (c.pos == blob.len()).then_some(ParsedVolumeMeta {
        mount_point,
        volume_guid,
        label,
        ext_entries,
        fids,
        pinyin_entries,
        node_usns,
        live_mtimes,
        dense_meta,
    })
}

// ---------------------------------------------------------------------------
// Low-level alignment & byte slice primitives
// ---------------------------------------------------------------------------

#[inline]
const fn align_up(offset: usize) -> usize {
    (offset + (MMAP_COLUMN_ALIGN - 1)) & !(MMAP_COLUMN_ALIGN - 1)
}

#[inline]
fn write_range(buf: &mut [u8], pos: usize, offset: usize, len: usize) {
    buf[pos..pos + 8].copy_from_slice(&(offset as u64).to_le_bytes());
    buf[pos + 8..pos + 16].copy_from_slice(&(len as u64).to_le_bytes());
}

fn push_str_u16(buf: &mut Vec<u8>, s: &str) -> io::Result<()> {
    let len = u16::try_from(s.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    Ok(())
}

fn write_hashed<W: Write>(out: &mut W, crc: &mut Crc32Hasher, bytes: &[u8], pos: &mut usize) -> io::Result<()> {
    if !bytes.is_empty() {
        out.write_all(bytes)?;
        crc.update(bytes);
        *pos += bytes.len();
    }
    Ok(())
}

fn write_pad_to<W: Write>(out: &mut W, crc: &mut Crc32Hasher, target: usize, pos: &mut usize) -> io::Result<()> {
    const ZEROS: [u8; MMAP_COLUMN_ALIGN] = [0u8; MMAP_COLUMN_ALIGN];
    while *pos < target {
        let step = (target - *pos).min(ZEROS.len());
        write_hashed(out, crc, &ZEROS[..step], pos)?;
    }
    Ok(())
}

#[inline]
fn slice_as_bytes<T: Copy>(slice: &[T]) -> &[u8] {
    // SAFETY: `T` is a plain-old-data `#[repr(C)]` or primitive integer type with no padding.
    unsafe { slice::from_raw_parts(slice.as_ptr().cast::<u8>(), std::mem::size_of_val(slice)) }
}

#[inline]
fn checked_range(bytes: &[u8], pos: usize, min_off: usize, expected_len: Option<usize>) -> Option<ColumnRange> {
    let offset = usize::try_from(read_u64(bytes, pos)).ok()?;
    let len = usize::try_from(read_u64(bytes, pos + 8)).ok()?;
    if !offset.is_multiple_of(MMAP_COLUMN_ALIGN)
        || offset < min_off
        || expected_len.is_some_and(|exp| len != exp)
        || offset.checked_add(len)? > bytes.len()
    {
        return None;
    }
    Some(ColumnRange { offset, len })
}

#[inline]
fn byte_range(bytes: &[u8], r: ColumnRange) -> &[u8] {
    &bytes[r.offset..r.offset + r.len]
}

#[inline]
fn str_range(bytes: &[u8], r: ColumnRange) -> &str {
    std::str::from_utf8(byte_range(bytes, r)).unwrap_or_default()
}

#[inline]
fn typed_slice<T: Copy>(bytes: &[u8], r: ColumnRange, count: usize) -> &[T] {
    if count == 0 {
        return &[];
    }
    let ptr = bytes[r.offset..r.offset + r.len].as_ptr().cast::<T>();
    debug_assert!((ptr as usize).is_multiple_of(align_of::<T>()));
    debug_assert_eq!(r.len, count * size_of::<T>());
    // SAFETY: Alignment, exact byte length, bounds, and POD representation were verified on open.
    unsafe { slice::from_raw_parts(ptr, count) }
}

#[inline]
fn read_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

#[inline]
fn read_u64(b: &[u8], o: usize) -> u64 {
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(arr)
}

#[inline]
fn read_i64(b: &[u8], o: usize) -> i64 {
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&b[o..o + 8]);
    i64::from_le_bytes(arr)
}
