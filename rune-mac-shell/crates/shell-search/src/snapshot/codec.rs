//! NSIDX02 streams live rows through Deflate. NSIDX01 is a cache miss and
//! is replaced by the next successful scan, just like a stale schema.

use std::io::{self, BufReader, BufWriter, Read, Write};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use parking_lot::RwLock;

use crate::index::volume_index::{
    PARENT_ROOT, UNKNOWN_MODIFIED_SECS, UNKNOWN_SIZE_BYTES, VolumeIndex, VolumeRef, node_attr,
};
use crate::snapshot::crc32::crc32_ieee;
use crate::usn::types::{Fid, VolumeFsKind};

pub const SNAPSHOT_MAGIC: &[u8; 8] = b"NSIDX02\0";
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 3;
pub const SNAPSHOT_HEADER_BYTES: usize = 64;
const FLAG_DEFLATE: u32 = 1;
const MAX_UNCOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;

/// Single shared volume index owned jointly by the background USN/watcher writer and concurrent
/// query readers, eliminating full-volume deep clones on every incremental filesystem update.
#[derive(Clone)]
pub(crate) struct PublishedVolume {
    pub inner: Arc<RwLock<VolumeIndex>>,
}

impl PublishedVolume {
    pub fn from_volume(vol: VolumeIndex) -> Self {
        Self {
            inner: Arc::new(RwLock::new(vol)),
        }
    }

    #[cfg(test)]
    pub fn new(writer: &VolumeIndex) -> Self {
        let mut snap = writer.read_snapshot();
        if let Some(fids) = writer.snapshot_fids() {
            snap.attach_snapshot_fids_for_test(fids);
        }
        Self::from_volume(snap)
    }

    #[inline]
    pub fn as_volume_ref(&self) -> VolumeRef {
        VolumeRef::Shared(Arc::clone(&self.inner))
    }
}

pub fn encode_snapshot(volumes: &[Arc<VolumeIndex>]) -> io::Result<Vec<u8>> {
    encode_volumes_iter(volumes.len(), volumes.iter().map(|v| v.as_ref()))
}

pub(crate) fn encode_published(volumes: &[PublishedVolume]) -> io::Result<Vec<u8>> {
    let guards: Vec<_> = volumes.iter().map(|v| v.inner.read()).collect();
    encode_volumes_iter(guards.len(), guards.iter().map(|g| &**g))
}

fn encode_volumes_iter<'a>(
    count: usize,
    volumes: impl Iterator<Item = &'a VolumeIndex>,
) -> io::Result<Vec<u8>> {
    if count > 64 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let header = vec![0; SNAPSHOT_HEADER_BYTES];
    let mut encoder = DeflateEncoder::new(header, Compression::fast());
    {
        let mut out = BufWriter::new(&mut encoder);
        for vol in volumes {
            encode_volume(&mut out, vol)?;
        }
        out.flush()?;
    }
    encoder.try_finish()?;
    let raw_len = encoder.total_in();
    if raw_len > MAX_UNCOMPRESSED_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = encoder.finish()?;
    let crc = crc32_ieee(&bytes[SNAPSHOT_HEADER_BYTES..]);
    let saved = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    bytes[..8].copy_from_slice(SNAPSHOT_MAGIC);
    bytes[8..12].copy_from_slice(&SNAPSHOT_SCHEMA_VERSION.to_le_bytes());
    bytes[12..16].copy_from_slice(&FLAG_DEFLATE.to_le_bytes());
    bytes[16..18].copy_from_slice(&(count as u16).to_le_bytes());
    bytes[20..24].copy_from_slice(&crc.to_le_bytes());
    bytes[24..32].copy_from_slice(&saved.to_le_bytes());
    bytes[32..40].copy_from_slice(&raw_len.to_le_bytes());
    Ok(bytes)
}

fn write_str(out: &mut impl Write, value: &str) -> io::Result<()> {
    let len = u16::try_from(value.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    out.write_all(&len.to_le_bytes())?;
    out.write_all(value.as_bytes())
}

fn encode_volume(out: &mut impl Write, vol: &VolumeIndex) -> io::Result<()> {
    out.write_all(&[vol.volume_id, vol.fs_kind.to_u8()])?;
    write_str(out, &vol.mount_point)?;
    write_str(out, &vol.volume_guid)?;
    write_str(out, &vol.label)?;
    out.write_all(&vol.usn_journal_id.to_le_bytes())?;
    out.write_all(&vol.last_usn.to_le_bytes())?;
    out.write_all(&(vol.live_count as u32).to_le_bytes())?;
    let remap = (vol.live_count != vol.len()).then(|| {
        let mut next = 0;
        vol.attr_bits
            .iter()
            .map(|bits| {
                if bits & node_attr::DELETED != 0 {
                    return PARENT_ROOT;
                }
                let id = next;
                next += 1;
                id
            })
            .collect::<Vec<_>>()
    });
    let fids_lock = vol.snapshot_fids().ok_or(io::ErrorKind::InvalidInput)?;
    let fids = fids_lock.read();
    let prefix = fids.get(..vol.len()).ok_or(io::ErrorKind::InvalidData)?;
    for (i, fid) in prefix.iter().enumerate() {
        let id = i as u32;
        if vol.is_deleted(id) {
            continue;
        }
        let mut parent = vol.parent_ids[i];
        if let Some(ids) = &remap {
            parent = ids.get(parent as usize).copied().unwrap_or(PARENT_ROOT);
        }
        out.write_all(&fid.raw().to_le_bytes())?;
        out.write_all(&parent.to_le_bytes())?;
        out.write_all(&vol.attr_bits[i].to_le_bytes())?;
        out.write_all(&vol.node_usn_of(id).to_le_bytes())?;
        let modified_secs = vol.modified_epoch_of(id).unwrap_or(UNKNOWN_MODIFIED_SECS);
        let size_bytes = vol.size_bytes_of(id).unwrap_or(UNKNOWN_SIZE_BYTES);
        out.write_all(&modified_secs.to_le_bytes())?;
        out.write_all(&size_bytes.to_le_bytes())?;
        write_str(out, vol.name_of(id))?;
        write_str(out, vol.pinyin_of(id).unwrap_or_default())?;
    }
    Ok(())
}

pub fn decode_snapshot(bytes: &[u8]) -> io::Result<Option<Vec<VolumeIndex>>> {
    if bytes.len() < SNAPSHOT_HEADER_BYTES
        || &bytes[..8] != SNAPSHOT_MAGIC
        || read_u32(bytes, 8) != SNAPSHOT_SCHEMA_VERSION
        || read_u32(bytes, 12) != FLAG_DEFLATE
    {
        return Ok(None);
    }
    let count = read_u16(bytes, 16) as usize;
    let raw_len = read_u64(bytes, 32);
    let payload = &bytes[SNAPSHOT_HEADER_BYTES..];
    if count > 64 || raw_len > MAX_UNCOMPRESSED_BYTES || crc32_ieee(payload) != read_u32(bytes, 20)
    {
        return Ok(None);
    }

    let mut reader = BufReader::new(DeflateDecoder::new(payload)).take(raw_len);
    let mut volumes = Vec::with_capacity(count);
    for _ in 0..count {
        let Some(volume) = decode_volume(&mut reader) else {
            return Ok(None);
        };
        volumes.push(volume);
    }
    let mut extra = [0];
    if reader.limit() != 0 || !matches!(reader.into_inner().read(&mut extra), Ok(0)) {
        return Ok(None);
    }
    Ok(Some(volumes))
}

fn read_array<const N: usize>(r: &mut impl Read) -> Option<[u8; N]> {
    let mut buf = [0; N];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn read_str<'a>(r: &mut impl Read, buf: &'a mut Vec<u8>) -> Option<&'a str> {
    let len = u16::from_le_bytes(read_array(r)?) as usize;
    buf.resize(len, 0);
    r.read_exact(buf).ok()?;
    std::str::from_utf8(buf).ok()
}

fn decode_volume(r: &mut io::Take<impl Read>) -> Option<VolumeIndex> {
    let [volume_id, kind] = read_array(r)?;
    if volume_id >= 64 {
        return None;
    }
    let mut name = Vec::new();
    let mut py = Vec::new();
    let mut vol = VolumeIndex::new(
        volume_id,
        read_str(r, &mut name)?.to_owned(),
        read_str(r, &mut name)?.to_owned(),
        read_str(r, &mut name)?.to_owned(),
        VolumeFsKind::from_u8(kind)?,
    );
    vol.usn_journal_id = u64::from_le_bytes(read_array(r)?);
    vol.last_usn = i64::from_le_bytes(read_array(r)?);
    let count = u32::from_le_bytes(read_array(r)?);
    // Every row has at least 16 + 4 + 2 + 8 + 8 + 8 + 2 + 2 = 50 bytes.
    if u64::from(count) * 50 > r.limit() {
        return None;
    }
    vol.reserve((count as usize).min(16_000_000));
    for _ in 0..count {
        let fid = Fid(u128::from_le_bytes(read_array(r)?));
        let parent = u32::from_le_bytes(read_array(r)?);
        let bits = u16::from_le_bytes(read_array(r)?);
        let node_usn = i64::from_le_bytes(read_array(r)?);
        let modified_secs = i64::from_le_bytes(read_array(r)?);
        let size_bytes = u64::from_le_bytes(read_array(r)?);
        let text = read_str(r, &mut name)?;
        let initials = read_str(r, &mut py)?;
        if (parent != PARENT_ROOT && parent >= count)
            || bits & node_attr::DELETED != 0
            || (bits & node_attr::NON_ASCII != 0) == text.is_ascii()
        {
            return None;
        }
        let id = vol.push_encoded(fid, parent, text, bits, Some(initials));
        if node_usn != 0 {
            vol.set_node_usn(id, node_usn);
        }
        if modified_secs != UNKNOWN_MODIFIED_SECS && size_bytes != UNKNOWN_SIZE_BYTES {
            vol.set_node_known_meta(id, size_bytes, modified_secs);
        } else if modified_secs != UNKNOWN_MODIFIED_SECS {
            vol.set_node_modified_secs(id, modified_secs);
        }
    }
    vol.shrink_to_fit();
    Some(vol)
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
