//! Compact length-prefixed binary protocol between `shell-search` and `nanosearch-svc`.
//!
//! Wire format: `[u32 le payload_len][u8 opcode][payload bytes...]`.
//! Strictly read-only filesystem metadata protocol; exposes zero file-content or write operations.

use std::io::{self, Read, Write};

use crate::usn::types::{Fid, Usn, VolumeFsKind};

/// Local-only Named Pipe endpoint name.
pub const PIPE_NAME: &str = r"\\.\pipe\NanoDock.NanoSearch.v1";

/// Windows Service registered name.
pub const SERVICE_NAME: &str = "NanoSearchService";

/// Strict SDDL DACL: LocalSystem (SY) full, Administrators (BA) full, local INTERACTIVE (IU) RW.
pub const PIPE_SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";

/// Current binary framing protocol version (v2 adds MFT `usn` and USN `timestamp_100ns`).
pub const PROTOCOL_VERSION: u16 = 2;

/// Maximum accepted single frame size (16 MiB) to guard against malformed payloads.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Volume entry transmitted over IPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcVolumeInfo {
    pub mount_point: String,
    pub volume_guid: String,
    pub label: String,
    pub fs_kind: VolumeFsKind,
    pub is_removable: bool,
    pub usn_journal_id: u64,
    pub lowest_valid_usn: Usn,
    pub next_usn: Usn,
}

/// Compact MFT record sent in batched `MftChunk` frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedMftRecord {
    pub fid: Fid,
    pub parent_fid: Fid,
    pub usn: Usn,
    pub file_attributes: u32,
    pub name: String,
}

/// Compact USN journal delta record sent in `UsnBatch` frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedUsnRecord {
    pub fid: Fid,
    pub parent_fid: Fid,
    pub usn: Usn,
    pub timestamp_100ns: i64,
    pub reason: u32,
    pub file_attributes: u32,
    pub name: String,
}

/// Client-to-service read-only commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientFrame {
    Hello {
        version: u16,
    },
    ListVolumes {
        include_removable: bool,
    },
    EnumMft {
        volume_guid: String,
    },
    SubscribeUsn {
        volume_guid: String,
        journal_id: u64,
        start_usn: Usn,
    },
    Unsubscribe {
        volume_guid: String,
    },
}

/// Service-to-client streaming responses and notifications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerFrame {
    HelloAck {
        version: u16,
        service_pid: u32,
    },
    VolumeList(Vec<IpcVolumeInfo>),
    MftChunk {
        volume_guid: String,
        records: Vec<PackedMftRecord>,
    },
    MftDone {
        volume_guid: String,
        journal_id: u64,
        next_usn: Usn,
    },
    UsnBatch {
        volume_guid: String,
        next_usn: Usn,
        records: Vec<PackedUsnRecord>,
    },
    JournalInvalidated {
        volume_guid: String,
        reason: String,
    },
    VolumeRemoved {
        volume_guid: String,
    },
    Error {
        code: u32,
        message: String,
    },
}

const OP_C_HELLO: u8 = 0x01;
const OP_C_LIST_VOLUMES: u8 = 0x02;
const OP_C_ENUM_MFT: u8 = 0x03;
const OP_C_SUBSCRIBE_USN: u8 = 0x04;
const OP_C_UNSUBSCRIBE: u8 = 0x05;

const OP_S_HELLO_ACK: u8 = 0x81;
const OP_S_VOLUME_LIST: u8 = 0x82;
const OP_S_MFT_CHUNK: u8 = 0x83;
const OP_S_MFT_DONE: u8 = 0x84;
const OP_S_USN_BATCH: u8 = 0x85;
const OP_S_JOURNAL_INVALIDATED: u8 = 0x86;
const OP_S_VOLUME_REMOVED: u8 = 0x87;
const OP_S_ERROR: u8 = 0xFF;

fn write_str(buf: &mut Vec<u8>, s: &str) -> io::Result<()> {
    let len = u32::try_from(s.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "string too long"))?;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame offset overflow"))?;
        if end > self.bytes.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated IPC frame",
            ));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> io::Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> io::Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u64(&mut self) -> io::Result<u64> {
        let b = self.take(8)?;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(b);
        Ok(u64::from_le_bytes(arr))
    }

    fn read_i64(&mut self) -> io::Result<i64> {
        let b = self.take(8)?;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(b);
        Ok(i64::from_le_bytes(arr))
    }

    fn read_u128(&mut self) -> io::Result<u128> {
        let b = self.take(16)?;
        let mut arr = [0u8; 16];
        arr.copy_from_slice(b);
        Ok(u128::from_le_bytes(arr))
    }

    fn read_str(&mut self) -> io::Result<String> {
        let len = self.read_u32()? as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf-8 in IPC frame"))
    }
}

/// Encodes a [`ClientFrame`] into a length-prefixed byte buffer.
pub fn encode_client_frame(frame: &ClientFrame) -> io::Result<Vec<u8>> {
    let mut body = Vec::with_capacity(64);
    match frame {
        ClientFrame::Hello { version } => {
            body.push(OP_C_HELLO);
            body.extend_from_slice(&version.to_le_bytes());
        }
        ClientFrame::ListVolumes { include_removable } => {
            body.push(OP_C_LIST_VOLUMES);
            body.push(u8::from(*include_removable));
        }
        ClientFrame::EnumMft { volume_guid } => {
            body.push(OP_C_ENUM_MFT);
            write_str(&mut body, volume_guid)?;
        }
        ClientFrame::SubscribeUsn {
            volume_guid,
            journal_id,
            start_usn,
        } => {
            body.push(OP_C_SUBSCRIBE_USN);
            write_str(&mut body, volume_guid)?;
            body.extend_from_slice(&journal_id.to_le_bytes());
            body.extend_from_slice(&start_usn.to_le_bytes());
        }
        ClientFrame::Unsubscribe { volume_guid } => {
            body.push(OP_C_UNSUBSCRIBE);
            write_str(&mut body, volume_guid)?;
        }
    }
    wrap_frame(&body)
}

/// Decodes a [`ClientFrame`] from its raw body bytes (without the 4-byte length prefix).
pub fn decode_client_body(body: &[u8]) -> io::Result<ClientFrame> {
    let mut c = Cursor::new(body);
    match c.read_u8()? {
        OP_C_HELLO => Ok(ClientFrame::Hello {
            version: c.read_u16()?,
        }),
        OP_C_LIST_VOLUMES => Ok(ClientFrame::ListVolumes {
            include_removable: c.read_u8()? != 0,
        }),
        OP_C_ENUM_MFT => Ok(ClientFrame::EnumMft {
            volume_guid: c.read_str()?,
        }),
        OP_C_SUBSCRIBE_USN => Ok(ClientFrame::SubscribeUsn {
            volume_guid: c.read_str()?,
            journal_id: c.read_u64()?,
            start_usn: c.read_i64()?,
        }),
        OP_C_UNSUBSCRIBE => Ok(ClientFrame::Unsubscribe {
            volume_guid: c.read_str()?,
        }),
        op => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown client opcode 0x{op:02x}"),
        )),
    }
}

/// Encodes a [`ServerFrame`] into a length-prefixed byte buffer.
pub fn encode_server_frame(frame: &ServerFrame) -> io::Result<Vec<u8>> {
    let mut body = Vec::with_capacity(256);
    match frame {
        ServerFrame::HelloAck {
            version,
            service_pid,
        } => {
            body.push(OP_S_HELLO_ACK);
            body.extend_from_slice(&version.to_le_bytes());
            body.extend_from_slice(&service_pid.to_le_bytes());
        }
        ServerFrame::VolumeList(vols) => {
            body.push(OP_S_VOLUME_LIST);
            let count = u32::try_from(vols.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many volumes"))?;
            body.extend_from_slice(&count.to_le_bytes());
            for v in vols {
                write_str(&mut body, &v.mount_point)?;
                write_str(&mut body, &v.volume_guid)?;
                write_str(&mut body, &v.label)?;
                body.push(v.fs_kind.to_u8());
                body.push(u8::from(v.is_removable));
                body.extend_from_slice(&v.usn_journal_id.to_le_bytes());
                body.extend_from_slice(&v.lowest_valid_usn.to_le_bytes());
                body.extend_from_slice(&v.next_usn.to_le_bytes());
            }
        }
        ServerFrame::MftChunk {
            volume_guid,
            records,
        } => {
            body.push(OP_S_MFT_CHUNK);
            write_str(&mut body, volume_guid)?;
            let count = u32::try_from(records.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "chunk too large"))?;
            body.extend_from_slice(&count.to_le_bytes());
            for r in records {
                body.extend_from_slice(&r.fid.raw().to_le_bytes());
                body.extend_from_slice(&r.parent_fid.raw().to_le_bytes());
                body.extend_from_slice(&r.usn.to_le_bytes());
                body.extend_from_slice(&r.file_attributes.to_le_bytes());
                write_str(&mut body, &r.name)?;
            }
        }
        ServerFrame::MftDone {
            volume_guid,
            journal_id,
            next_usn,
        } => {
            body.push(OP_S_MFT_DONE);
            write_str(&mut body, volume_guid)?;
            body.extend_from_slice(&journal_id.to_le_bytes());
            body.extend_from_slice(&next_usn.to_le_bytes());
        }
        ServerFrame::UsnBatch {
            volume_guid,
            next_usn,
            records,
        } => {
            body.push(OP_S_USN_BATCH);
            write_str(&mut body, volume_guid)?;
            body.extend_from_slice(&next_usn.to_le_bytes());
            let count = u32::try_from(records.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "batch too large"))?;
            body.extend_from_slice(&count.to_le_bytes());
            for r in records {
                body.extend_from_slice(&r.fid.raw().to_le_bytes());
                body.extend_from_slice(&r.parent_fid.raw().to_le_bytes());
                body.extend_from_slice(&r.usn.to_le_bytes());
                body.extend_from_slice(&r.timestamp_100ns.to_le_bytes());
                body.extend_from_slice(&r.reason.to_le_bytes());
                body.extend_from_slice(&r.file_attributes.to_le_bytes());
                write_str(&mut body, &r.name)?;
            }
        }
        ServerFrame::JournalInvalidated {
            volume_guid,
            reason,
        } => {
            body.push(OP_S_JOURNAL_INVALIDATED);
            write_str(&mut body, volume_guid)?;
            write_str(&mut body, reason)?;
        }
        ServerFrame::VolumeRemoved { volume_guid } => {
            body.push(OP_S_VOLUME_REMOVED);
            write_str(&mut body, volume_guid)?;
        }
        ServerFrame::Error { code, message } => {
            body.push(OP_S_ERROR);
            body.extend_from_slice(&code.to_le_bytes());
            write_str(&mut body, message)?;
        }
    }
    wrap_frame(&body)
}

/// Decodes a [`ServerFrame`] from its raw body bytes (without the 4-byte length prefix).
pub fn decode_server_body(body: &[u8]) -> io::Result<ServerFrame> {
    let mut c = Cursor::new(body);
    match c.read_u8()? {
        OP_S_HELLO_ACK => Ok(ServerFrame::HelloAck {
            version: c.read_u16()?,
            service_pid: c.read_u32()?,
        }),
        OP_S_VOLUME_LIST => decode_volume_list(&mut c),
        OP_S_MFT_CHUNK => decode_mft_chunk(&mut c),
        OP_S_MFT_DONE => Ok(ServerFrame::MftDone {
            volume_guid: c.read_str()?,
            journal_id: c.read_u64()?,
            next_usn: c.read_i64()?,
        }),
        OP_S_USN_BATCH => decode_usn_batch(&mut c),
        OP_S_JOURNAL_INVALIDATED => Ok(ServerFrame::JournalInvalidated {
            volume_guid: c.read_str()?,
            reason: c.read_str()?,
        }),
        OP_S_VOLUME_REMOVED => Ok(ServerFrame::VolumeRemoved {
            volume_guid: c.read_str()?,
        }),
        OP_S_ERROR => Ok(ServerFrame::Error {
            code: c.read_u32()?,
            message: c.read_str()?,
        }),
        op => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown server opcode 0x{op:02x}"),
        )),
    }
}

fn decode_volume_list(c: &mut Cursor<'_>) -> io::Result<ServerFrame> {
    let count = c.read_u32()? as usize;
    let mut vols = Vec::with_capacity(count.min(128));
    for _ in 0..count {
        let mount_point = c.read_str()?;
        let volume_guid = c.read_str()?;
        let label = c.read_str()?;
        let fs_kind = VolumeFsKind::from_u8(c.read_u8()?).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "invalid volume fs_kind byte")
        })?;
        let is_removable = c.read_u8()? != 0;
        let usn_journal_id = c.read_u64()?;
        let lowest_valid_usn = c.read_i64()?;
        let next_usn = c.read_i64()?;
        vols.push(IpcVolumeInfo {
            mount_point,
            volume_guid,
            label,
            fs_kind,
            is_removable,
            usn_journal_id,
            lowest_valid_usn,
            next_usn,
        });
    }
    Ok(ServerFrame::VolumeList(vols))
}

fn decode_mft_chunk(c: &mut Cursor<'_>) -> io::Result<ServerFrame> {
    let volume_guid = c.read_str()?;
    let count = c.read_u32()? as usize;
    let mut records = Vec::with_capacity(count.min(8192));
    for _ in 0..count {
        let fid = Fid(c.read_u128()?);
        let parent_fid = Fid(c.read_u128()?);
        let usn = c.read_i64()?;
        let file_attributes = c.read_u32()?;
        let name = c.read_str()?;
        records.push(PackedMftRecord {
            fid,
            parent_fid,
            usn,
            file_attributes,
            name,
        });
    }
    Ok(ServerFrame::MftChunk {
        volume_guid,
        records,
    })
}

fn decode_usn_batch(c: &mut Cursor<'_>) -> io::Result<ServerFrame> {
    let volume_guid = c.read_str()?;
    let next_usn = c.read_i64()?;
    let count = c.read_u32()? as usize;
    let mut records = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let fid = Fid(c.read_u128()?);
        let parent_fid = Fid(c.read_u128()?);
        let usn = c.read_i64()?;
        let timestamp_100ns = c.read_i64()?;
        let reason = c.read_u32()?;
        let file_attributes = c.read_u32()?;
        let name = c.read_str()?;
        records.push(PackedUsnRecord {
            fid,
            parent_fid,
            usn,
            timestamp_100ns,
            reason,
            file_attributes,
            name,
        });
    }
    Ok(ServerFrame::UsnBatch {
        volume_guid,
        next_usn,
        records,
    })
}

fn wrap_frame(body: &[u8]) -> io::Result<Vec<u8>> {
    if body.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPC frame exceeds MAX_FRAME_BYTES",
        ));
    }
    let len = u32::try_from(body.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame len overflow"))?;
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(body);
    Ok(out)
}

/// Writes a length-prefixed client frame to any `Write` sink.
pub fn write_client_frame<W: Write>(writer: &mut W, frame: &ClientFrame) -> io::Result<()> {
    let raw = encode_client_frame(frame)?;
    writer.write_all(&raw)?;
    writer.flush()
}

/// Writes a length-prefixed server frame to any `Write` sink.
pub fn write_server_frame<W: Write>(writer: &mut W, frame: &ServerFrame) -> io::Result<()> {
    let raw = encode_server_frame(frame)?;
    writer.write_all(&raw)?;
    writer.flush()
}

/// Reads a single raw frame body from any `Read` source.
pub fn read_frame_body<R: Read>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid IPC frame length {len}"),
        ));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    Ok(body)
}

/// Reads and decodes a [`ClientFrame`].
pub fn read_client_frame<R: Read>(reader: &mut R) -> io::Result<ClientFrame> {
    let body = read_frame_body(reader)?;
    decode_client_body(&body)
}

/// Reads and decodes a [`ServerFrame`].
pub fn read_server_frame<R: Read>(reader: &mut R) -> io::Result<ServerFrame> {
    let body = read_frame_body(reader)?;
    decode_server_body(&body)
}
