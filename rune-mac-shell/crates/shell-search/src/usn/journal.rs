//! USN Journal query, creation, overlapped streaming read, and zero-alloc V2/V3 record parser.
//!
//! Adapted from `wangfu91/usn-journal-rs` (MIT License) for workspace `windows` 0.62.

use std::io;
use std::mem::{align_of, size_of};
use std::sync::atomic::AtomicBool;

use windows::Win32::System::Ioctl::{
    CREATE_USN_JOURNAL_DATA, FSCTL_CREATE_USN_JOURNAL, FSCTL_QUERY_USN_JOURNAL,
    FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0, READ_USN_JOURNAL_DATA_V1,
    USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V2,
};

use crate::usn::types::{Fid, RawUsnRecordRef, Usn, UsnJournalInfo, reason};
use crate::usn::volume::VolumeHandle;

const USN_READ_BUF_BYTES: usize = 256 * 1024;
const ERROR_INVALID_FUNCTION: i32 = 1;
const ERROR_INVALID_PARAMETER: i32 = 87;

/// Win32 error codes specific to USN journal lifecycle.
pub mod usn_error {
    pub const JOURNAL_DELETE_IN_PROGRESS: i32 = 1178;
    pub const JOURNAL_NOT_ACTIVE: i32 = 1179;
    pub const JOURNAL_ENTRY_DELETED: i32 = 1181;
}

impl VolumeHandle {
    /// Queries `FSCTL_QUERY_USN_JOURNAL` returning full `USN_JOURNAL_DATA_V2` metadata
    /// (falling back to V0 on older NTFS volumes that do not return V2).
    pub fn query_usn_journal(&self) -> io::Result<UsnJournalInfo> {
        let never_cancel = AtomicBool::new(false);
        let mut out = vec![0u8; size_of::<USN_JOURNAL_DATA_V2>()];
        let n = self.device_io_control(FSCTL_QUERY_USN_JOURNAL, None, &mut out, &never_cancel)?;

        if n >= size_of::<USN_JOURNAL_DATA_V2>() {
            let data = unsafe { std::ptr::read_unaligned(out.as_ptr().cast::<USN_JOURNAL_DATA_V2>()) };
            return Ok(UsnJournalInfo {
                usn_journal_id: data.UsnJournalID,
                first_usn: data.FirstUsn,
                next_usn: data.NextUsn,
                lowest_valid_usn: data.LowestValidUsn,
                max_usn: data.MaxUsn,
                min_supported_major_version: data.MinSupportedMajorVersion,
                max_supported_major_version: data.MaxSupportedMajorVersion,
            });
        }

        if n >= size_of::<USN_JOURNAL_DATA_V0>() {
            let data = unsafe { std::ptr::read_unaligned(out.as_ptr().cast::<USN_JOURNAL_DATA_V0>()) };
            return Ok(UsnJournalInfo {
                usn_journal_id: data.UsnJournalID,
                first_usn: data.FirstUsn,
                next_usn: data.NextUsn,
                lowest_valid_usn: data.LowestValidUsn,
                max_usn: data.MaxUsn,
                min_supported_major_version: 2,
                max_supported_major_version: 2,
            });
        }

        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("short FSCTL_QUERY_USN_JOURNAL response ({n} bytes)"),
        ))
    }

    /// Creates or resizes the USN journal on the volume (`FSCTL_CREATE_USN_JOURNAL`).
    pub fn create_usn_journal(&self, max_size: u64, alloc_delta: u64) -> io::Result<()> {
        let input = CREATE_USN_JOURNAL_DATA {
            MaximumSize: max_size,
            AllocationDelta: alloc_delta,
        };
        let in_bytes = unsafe {
            std::slice::from_raw_parts(
                (&input as *const CREATE_USN_JOURNAL_DATA).cast::<u8>(),
                size_of::<CREATE_USN_JOURNAL_DATA>(),
            )
        };
        let never_cancel = AtomicBool::new(false);
        let mut empty_out = [];
        self.device_io_control(
            FSCTL_CREATE_USN_JOURNAL,
            Some(in_bytes),
            &mut empty_out,
            &never_cancel,
        )?;
        Ok(())
    }

    /// Reads one batch of USN journal records starting at `start_usn` using overlapped I/O.
    ///
    /// When `wait_for_data` is `true`, blocks in the kernel (`BytesToWaitFor = 1, Timeout = 0`)
    /// until at least one record arrives or `cancel_io()` / `cancel` interrupts the wait.
    /// Returns the next USN cursor returned in the first 8 bytes of the output buffer.
    pub fn read_usn_journal_batch<F: FnMut(RawUsnRecordRef<'_>)>(
        &self,
        journal_id: u64,
        start_usn: Usn,
        wait_for_data: bool,
        cancel: &AtomicBool,
        mut visitor: F,
    ) -> io::Result<Usn> {
        let mut out_buf = alloc_aligned_u64_bytes(USN_READ_BUF_BYTES);
        let bytes_to_wait = if wait_for_data { 1 } else { 0 };

        let input_v1 = READ_USN_JOURNAL_DATA_V1 {
            StartUsn: start_usn,
            ReasonMask: reason::WATCH_MASK,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: bytes_to_wait,
            UsnJournalID: journal_id,
            MinMajorVersion: 2,
            MaxMajorVersion: 3,
        };
        let in_v1 = unsafe {
            std::slice::from_raw_parts(
                (&input_v1 as *const READ_USN_JOURNAL_DATA_V1).cast::<u8>(),
                size_of::<READ_USN_JOURNAL_DATA_V1>(),
            )
        };

        let bytes_read = match self.device_io_control(
            FSCTL_READ_USN_JOURNAL,
            Some(in_v1),
            &mut out_buf,
            cancel,
        ) {
            Ok(n) => n,
            Err(err)
                if matches!(
                    err.raw_os_error(),
                    Some(ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER)
                ) =>
            {
                let input_v0 = READ_USN_JOURNAL_DATA_V0 {
                    StartUsn: start_usn,
                    ReasonMask: reason::WATCH_MASK,
                    ReturnOnlyOnClose: 0,
                    Timeout: 0,
                    BytesToWaitFor: bytes_to_wait,
                    UsnJournalID: journal_id,
                };
                let in_v0 = unsafe {
                    std::slice::from_raw_parts(
                        (&input_v0 as *const READ_USN_JOURNAL_DATA_V0).cast::<u8>(),
                        size_of::<READ_USN_JOURNAL_DATA_V0>(),
                    )
                };
                self.device_io_control(FSCTL_READ_USN_JOURNAL, Some(in_v0), &mut out_buf, cancel)?
            }
            Err(err) => return Err(err),
        };

        let (next_cursor, _) = parse_usn_record_buffer(&out_buf[..bytes_read], &mut visitor)?;
        Ok(next_cursor)
    }
}

/// Allocates a zeroed byte vector whose length is a multiple of 8 bytes.
pub(crate) fn alloc_aligned_u64_bytes(size: usize) -> Vec<u8> {
    let aligned = (size + 7) & !7;
    vec![0u8; aligned]
}

/// Parses a kernel output buffer returned by `FSCTL_READ_USN_JOURNAL` or `FSCTL_ENUM_USN_DATA`.
///
/// The first 8 bytes contain the 64-bit continuation cursor (`next_usn` for journal reads,
/// or `next_file_reference_number` for MFT enumeration), followed by packed `USN_RECORD_V2`
/// or `USN_RECORD_V3` entries.
///
/// Returns `(cursor_i64, parsed_record_count)`.
pub(crate) fn parse_usn_record_buffer<F: FnMut(RawUsnRecordRef<'_>)>(
    buf: &[u8],
    visitor: &mut F,
) -> io::Result<(i64, usize)> {
    if buf.len() < 8 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "USN output buffer shorter than 8-byte cursor header",
        ));
    }

    let cursor = i64::from_le_bytes([
        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
    ]);

    let mut offset = 8usize;
    let mut count = 0usize;
    let mut scratch_utf16: Vec<u16> = Vec::new();

    while offset + 8 <= buf.len() {
        let rec_len = read_u32_le(buf, offset) as usize;
        if rec_len < 8 || offset + rec_len > buf.len() {
            break;
        }
        let major_ver = read_u16_le(buf, offset + 4);
        let slice = &buf[offset..offset + rec_len];

        match major_ver {
            2 => {
                if let Some(parsed) = parse_v2_record(slice, &mut scratch_utf16) {
                    visitor(parsed);
                    count += 1;
                }
            }
            3 => {
                if let Some(parsed) = parse_v3_record(slice, &mut scratch_utf16) {
                    visitor(parsed);
                    count += 1;
                }
            }
            _ => {}
        }

        offset += rec_len;
    }

    Ok((cursor, count))
}

fn parse_v2_record<'a>(
    slice: &'a [u8],
    scratch: &'a mut Vec<u16>,
) -> Option<RawUsnRecordRef<'a>> {
    // USN_RECORD_V2 fixed header is 60 bytes up to FileName[1].
    if slice.len() < 60 {
        return None;
    }
    let fid = Fid::from_ntfs(read_u64_le(slice, 8));
    let parent_fid = Fid::from_ntfs(read_u64_le(slice, 16));
    let usn = read_i64_le(slice, 24);
    let timestamp_100ns = read_i64_le(slice, 32);
    let reason = read_u32_le(slice, 40);
    let file_attributes = read_u32_le(slice, 52);
    let name_len = read_u16_le(slice, 56) as usize;
    let name_offset = read_u16_le(slice, 58) as usize;

    let name_utf16 = extract_utf16_slice(slice, name_offset, name_len, scratch)?;
    Some(RawUsnRecordRef {
        fid,
        parent_fid,
        usn,
        timestamp_100ns,
        reason,
        file_attributes,
        name_utf16,
    })
}

fn parse_v3_record<'a>(
    slice: &'a [u8],
    scratch: &'a mut Vec<u16>,
) -> Option<RawUsnRecordRef<'a>> {
    // USN_RECORD_V3 fixed header is 76 bytes up to FileName[1].
    if slice.len() < 76 {
        return None;
    }
    let mut fid_bytes = [0u8; 16];
    fid_bytes.copy_from_slice(&slice[8..24]);
    let mut parent_bytes = [0u8; 16];
    parent_bytes.copy_from_slice(&slice[24..40]);

    let fid = Fid::from_refs_bytes(fid_bytes);
    let parent_fid = Fid::from_refs_bytes(parent_bytes);
    let usn = read_i64_le(slice, 40);
    let timestamp_100ns = read_i64_le(slice, 48);
    let reason = read_u32_le(slice, 56);
    let file_attributes = read_u32_le(slice, 68);
    let name_len = read_u16_le(slice, 72) as usize;
    let name_offset = read_u16_le(slice, 74) as usize;

    let name_utf16 = extract_utf16_slice(slice, name_offset, name_len, scratch)?;
    Some(RawUsnRecordRef {
        fid,
        parent_fid,
        usn,
        timestamp_100ns,
        reason,
        file_attributes,
        name_utf16,
    })
}

fn extract_utf16_slice<'a>(
    record: &'a [u8],
    name_offset: usize,
    name_len_bytes: usize,
    scratch: &'a mut Vec<u16>,
) -> Option<&'a [u16]> {
    let end = name_offset.checked_add(name_len_bytes)?;
    if end > record.len() || !name_len_bytes.is_multiple_of(2) {
        return None;
    }
    let raw = &record[name_offset..end];
    let u16_len = name_len_bytes / 2;
    if raw.as_ptr().align_offset(align_of::<u16>()) == 0 {
        Some(unsafe { std::slice::from_raw_parts(raw.as_ptr().cast::<u16>(), u16_len) })
    } else {
        scratch.clear();
        scratch.reserve(u16_len);
        let (chunks, _) = raw.as_chunks::<2>();
        for &chunk in chunks {
            scratch.push(u16::from_le_bytes(chunk));
        }
        Some(scratch.as_slice())
    }
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_u64_le(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}

#[inline]
fn read_i64_le(buf: &[u8], off: usize) -> i64 {
    i64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}
