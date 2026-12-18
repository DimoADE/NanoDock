//! `NSIDX01\0` binary snapshot encoder & decoder with Deflate compression and CRC32 validation.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

use crate::index::arena::{NameSpan, StringArena};
use crate::index::ext_table::ExtTable;
use crate::index::volume_index::{VolumeIndex, node_attr};
use crate::snapshot::crc32::crc32_ieee;
use crate::usn::types::{Fid, VolumeFsKind};

pub const SNAPSHOT_MAGIC: &[u8; 8] = b"NSIDX01\0";
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 1;
pub const SNAPSHOT_HEADER_BYTES: usize = 64;
const FLAG_DEFLATE: u32 = 1 << 0;
const MAX_UNCOMPRESSED_BYTES: usize = 512 * 1024 * 1024;

/// Encodes all volumes into an `NSIDX01\0` compressed binary snapshot with IEEE CRC32.
pub fn encode_snapshot(volumes: &[Arc<VolumeIndex>]) -> io::Result<Vec<u8>> {
    let mut raw_payload = Vec::with_capacity(64 * 1024);
    for vol in volumes {
        encode_volume(&mut raw_payload, vol)?;
    }

    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&raw_payload)?;
    let compressed = encoder.finish()?;

    let payload_crc = crc32_ieee(&compressed);
    let saved_utc = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);

    let mut out = Vec::with_capacity(SNAPSHOT_HEADER_BYTES + compressed.len());
    out.extend_from_slice(SNAPSHOT_MAGIC);
    out.extend_from_slice(&SNAPSHOT_SCHEMA_VERSION.to_le_bytes());
    out.extend_from_slice(&FLAG_DEFLATE.to_le_bytes());
    out.extend_from_slice(&(volumes.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&payload_crc.to_le_bytes());
    out.extend_from_slice(&saved_utc.to_le_bytes());
    out.extend_from_slice(&(raw_payload.len() as u64).to_le_bytes());
    out.resize(SNAPSHOT_HEADER_BYTES, 0);
    out.extend_from_slice(&compressed);
    Ok(out)
}

/// Decodes an `NSIDX01\0` snapshot. Returns `Ok(None)` safely on magic mismatch, schema mismatch,
/// CRC32 mismatch, truncation, or corrupt payload so callers seamlessly rebuild.
pub fn decode_snapshot(bytes: &[u8]) -> io::Result<Option<Vec<VolumeIndex>>> {
    if bytes.len() < SNAPSHOT_HEADER_BYTES {
        return Ok(None);
    }
    if &bytes[0..8] != SNAPSHOT_MAGIC {
        return Ok(None);
    }
    let schema_ver = read_u32(bytes, 8);
    if schema_ver != SNAPSHOT_SCHEMA_VERSION {
        return Ok(None);
    }
    let flags = read_u32(bytes, 12);
    let volume_count = read_u16(bytes, 16) as usize;
    let expected_crc = read_u32(bytes, 20);
    let uncompressed_len = read_u64(bytes, 32) as usize;
    if uncompressed_len > MAX_UNCOMPRESSED_BYTES {
        return Ok(None);
    }

    let payload = &bytes[SNAPSHOT_HEADER_BYTES..];
    if crc32_ieee(payload) != expected_crc {
        return Ok(None);
    }

    let raw = if (flags & FLAG_DEFLATE) != 0 {
        let mut decoder = DeflateDecoder::new(payload);
        let mut buf = Vec::with_capacity(uncompressed_len.min(8 * 1024 * 1024));
        if decoder.read_to_end(&mut buf).is_err() {
            return Ok(None);
        }
        buf
    } else {
        payload.to_vec()
    };

    let mut cur = Reader::new(&raw);
    let mut volumes = Vec::with_capacity(volume_count.min(64));
    for _ in 0..volume_count {
        match decode_volume(&mut cur) {
            Some(vol) => volumes.push(vol),
            None => return Ok(None),
        }
    }
    Ok(Some(volumes))
}

fn encode_volume(out: &mut Vec<u8>, vol: &VolumeIndex) -> io::Result<()> {
    out.push(vol.volume_id);
    write_str(out, &vol.mount_point);
    write_str(out, &vol.volume_guid);
    write_str(out, &vol.label);
    out.push(vol.fs_kind.to_u8());
    out.extend_from_slice(&vol.usn_journal_id.to_le_bytes());
    out.extend_from_slice(&vol.last_usn.to_le_bytes());

    let node_count = vol.len() as u32;
    out.extend_from_slice(&node_count.to_le_bytes());

    write_bytes(out, vol.arena.as_bytes());
    write_bytes(out, vol.lower_arena.as_bytes());

    for span in &vol.name_spans {
        out.extend_from_slice(&span.offset.to_le_bytes());
        out.extend_from_slice(&span.len.to_le_bytes());
        out.extend_from_slice(&span.flags.to_le_bytes());
    }
    for span in &vol.lower_spans {
        out.extend_from_slice(&span.offset.to_le_bytes());
        out.extend_from_slice(&span.len.to_le_bytes());
        out.extend_from_slice(&span.flags.to_le_bytes());
    }
    for &p in &vol.parent_ids {
        out.extend_from_slice(&p.to_le_bytes());
    }

    let exts = vol.ext_table.entries();
    out.extend_from_slice(&(exts.len() as u32).to_le_bytes());
    for e in exts {
        write_str(out, e);
    }

    for &eid in &vol.ext_ids {
        out.extend_from_slice(&eid.to_le_bytes());
    }
    for &bits in &vol.attr_bits {
        out.extend_from_slice(&bits.to_le_bytes());
    }
    for &fid in &vol.node_fids {
        out.extend_from_slice(&fid.raw().to_le_bytes());
    }

    write_bytes(out, vol.pinyin_arena.as_bytes());
    out.extend_from_slice(&(vol.pinyin_spans.len() as u32).to_le_bytes());
    for (&local_id, &span) in &vol.pinyin_spans {
        out.extend_from_slice(&local_id.to_le_bytes());
        out.extend_from_slice(&span.offset.to_le_bytes());
        out.extend_from_slice(&span.len.to_le_bytes());
        out.extend_from_slice(&span.flags.to_le_bytes());
    }
    Ok(())
}

fn decode_volume(r: &mut Reader<'_>) -> Option<VolumeIndex> {
    let volume_id = r.u8()?;
    let mount_point = r.string()?;
    let volume_guid = r.string()?;
    let label = r.string()?;
    let fs_kind = VolumeFsKind::from_u8(r.u8()?)?;
    let usn_journal_id = r.u64()?;
    let last_usn = r.i64()?;
    let node_count = r.u32()? as usize;

    let arena_bytes = r.bytes()?;
    let lower_arena_bytes = r.bytes()?;
    if std::str::from_utf8(&arena_bytes).is_err() || std::str::from_utf8(&lower_arena_bytes).is_err()
    {
        return None;
    }

    let mut name_spans = Vec::with_capacity(node_count.min(65_536));
    for _ in 0..node_count {
        name_spans.push(NameSpan::new(r.u32()?, r.u16()?, r.u16()?));
    }
    let mut lower_spans = Vec::with_capacity(node_count.min(65_536));
    for _ in 0..node_count {
        lower_spans.push(NameSpan::new(r.u32()?, r.u16()?, r.u16()?));
    }
    let mut parent_ids = Vec::with_capacity(node_count.min(65_536));
    for _ in 0..node_count {
        parent_ids.push(r.u32()?);
    }

    let ext_count = r.u32()? as usize;
    let mut ext_entries = Vec::with_capacity(ext_count.min(4096));
    for _ in 0..ext_count {
        ext_entries.push(r.string()?);
    }
    let ext_table = ExtTable::from_entries(ext_entries);

    let mut ext_ids = Vec::with_capacity(node_count.min(65_536));
    for _ in 0..node_count {
        ext_ids.push(r.u16()?);
    }
    let mut attr_bits = Vec::with_capacity(node_count.min(65_536));
    let mut live_count = 0usize;
    for _ in 0..node_count {
        let bits = r.u16()?;
        if (bits & node_attr::DELETED) == 0 {
            live_count += 1;
        }
        attr_bits.push(bits);
    }

    let mut node_fids = Vec::with_capacity(node_count.min(65_536));
    let mut vol = VolumeIndex::new(volume_id, mount_point, volume_guid, label, fs_kind);
    vol.fid_to_node.reserve(node_count);
    for (idx, &bits) in attr_bits.iter().enumerate().take(node_count) {
        let fid = Fid(r.u128()?);
        node_fids.push(fid);
        if (bits & node_attr::DELETED) == 0 {
            vol.fid_to_node.insert(fid, idx as u32);
        }
    }

    let py_arena_bytes = r.bytes()?;
    if std::str::from_utf8(&py_arena_bytes).is_err() {
        return None;
    }
    let py_count = r.u32()? as usize;
    vol.pinyin_spans.reserve(py_count);
    for _ in 0..py_count {
        let local_id = r.u32()?;
        let span = NameSpan::new(r.u32()?, r.u16()?, r.u16()?);
        vol.pinyin_spans.insert(local_id, span);
    }

    vol.usn_journal_id = usn_journal_id;
    vol.last_usn = last_usn;
    vol.arena = StringArena::from_raw(arena_bytes);
    vol.lower_arena = StringArena::from_raw(lower_arena_bytes);
    vol.name_spans = name_spans;
    vol.lower_spans = lower_spans;
    vol.parent_ids = parent_ids;
    vol.ext_table = ext_table;
    vol.ext_ids = ext_ids;
    vol.attr_bits = attr_bits;
    vol.node_fids = node_fids;
    vol.pinyin_arena = StringArena::from_raw(py_arena_bytes);
    vol.live_count = live_count;
    Some(vol)
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn write_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

#[inline]
fn read_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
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

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        if end > self.data.len() {
            return None;
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Some(s)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        let b = self.take(2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Option<u64> {
        let b = self.take(8)?;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(b);
        Some(u64::from_le_bytes(arr))
    }

    fn i64(&mut self) -> Option<i64> {
        let b = self.take(8)?;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(b);
        Some(i64::from_le_bytes(arr))
    }

    fn u128(&mut self) -> Option<u128> {
        let b = self.take(16)?;
        let mut arr = [0u8; 16];
        arr.copy_from_slice(b);
        Some(u128::from_le_bytes(arr))
    }

    fn bytes(&mut self) -> Option<Vec<u8>> {
        let len = self.u32()? as usize;
        Some(self.take(len)?.to_vec())
    }

    fn string(&mut self) -> Option<String> {
        let raw = self.bytes()?;
        String::from_utf8(raw).ok()
    }
}
