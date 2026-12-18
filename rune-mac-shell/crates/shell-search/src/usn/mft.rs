//! High-throughput MFT enumeration (`FSCTL_ENUM_USN_DATA`) and `VolumeScanner` trait.
//!
//! Uses a reusable 512 KiB buffer for zero-allocation streaming callback ingestion and
//! provides the `VolumeScanner` abstraction reserving Phase B raw `$MFT` parsing.

use std::io;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::ERROR_HANDLE_EOF;
use windows::Win32::System::Ioctl::{FSCTL_ENUM_USN_DATA, MFT_ENUM_DATA_V0, MFT_ENUM_DATA_V1};

use crate::usn::journal::{alloc_aligned_u64_bytes, parse_usn_record_buffer};
use crate::usn::types::{RawUsnRecordRef, Usn, VolumeDescriptor};
use crate::usn::volume::VolumeHandle;

const MFT_ENUM_BUF_BYTES: usize = 512 * 1024;
const ERROR_INVALID_FUNCTION: i32 = 1;
const ERROR_INVALID_PARAMETER: i32 = 87;

impl VolumeHandle {
    /// Streams all MFT file records on the volume via `FSCTL_ENUM_USN_DATA` using a 512 KiB
    /// reusable buffer and zero-allocation callback visitor.
    ///
    /// Returns the upper USN watermark (`high_usn`) snapshotted for this enumeration pass.
    pub fn for_each_mft_record<F: FnMut(RawUsnRecordRef<'_>)>(
        &self,
        cancel: &AtomicBool,
        mut visitor: F,
    ) -> io::Result<Usn> {
        let high_usn = match self.query_usn_journal() {
            Ok(info) => info.next_usn,
            Err(_) => i64::MAX,
        };

        let mut out_buf = alloc_aligned_u64_bytes(MFT_ENUM_BUF_BYTES);
        let mut start_frn: u64 = 0;
        let mut use_v0 = false;

        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "MFT enumeration cancelled",
                ));
            }

            let bytes_read = self.enum_usn_chunk(
                start_frn,
                high_usn,
                &mut use_v0,
                &mut out_buf,
                cancel,
            )?;

            if bytes_read <= 8 {
                break;
            }

            let (next_cursor, record_count) =
                parse_usn_record_buffer(&out_buf[..bytes_read], &mut visitor)?;
            let next_frn = next_cursor as u64;
            if next_frn == start_frn && record_count == 0 {
                break;
            }
            start_frn = next_frn;
        }

        Ok(if high_usn == i64::MAX { 0 } else { high_usn })
    }

    fn enum_usn_chunk(
        &self,
        start_frn: u64,
        high_usn: Usn,
        use_v0: &mut bool,
        out_buf: &mut [u8],
        cancel: &AtomicBool,
    ) -> io::Result<usize> {
        if !*use_v0 {
            let input_v1 = MFT_ENUM_DATA_V1 {
                StartFileReferenceNumber: start_frn,
                LowUsn: 0,
                HighUsn: high_usn,
                MinMajorVersion: 2,
                MaxMajorVersion: 3,
            };
            let in_bytes = unsafe {
                std::slice::from_raw_parts(
                    (&input_v1 as *const MFT_ENUM_DATA_V1).cast::<u8>(),
                    size_of::<MFT_ENUM_DATA_V1>(),
                )
            };
            match self.device_io_control(FSCTL_ENUM_USN_DATA, Some(in_bytes), out_buf, cancel) {
                Ok(n) => return Ok(n),
                Err(err) if err.raw_os_error() == Some(ERROR_HANDLE_EOF.0 as i32) => return Ok(0),
                Err(err)
                    if matches!(
                        err.raw_os_error(),
                        Some(ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER)
                    ) =>
                {
                    *use_v0 = true;
                }
                Err(err) => return Err(err),
            }
        }

        let input_v0 = MFT_ENUM_DATA_V0 {
            StartFileReferenceNumber: start_frn,
            LowUsn: 0,
            HighUsn: high_usn,
        };
        let in_bytes = unsafe {
            std::slice::from_raw_parts(
                (&input_v0 as *const MFT_ENUM_DATA_V0).cast::<u8>(),
                size_of::<MFT_ENUM_DATA_V0>(),
            )
        };
        match self.device_io_control(FSCTL_ENUM_USN_DATA, Some(in_bytes), out_buf, cancel) {
            Ok(n) => Ok(n),
            Err(err) if err.raw_os_error() == Some(ERROR_HANDLE_EOF.0 as i32) => Ok(0),
            Err(err) => Err(err),
        }
    }
}

/// Pluggable volume scanner abstraction.
///
/// Phase A ships with [`FsctlUsnScanner`] (supporting both NTFS and ReFS via
/// `FSCTL_ENUM_USN_DATA`). Phase B can plug in a raw `$MFT` parser implementing this trait
/// while keeping the index builder and service layer unchanged.
pub trait VolumeScanner: Send + Sync {
    /// Scans all entries on `volume`, invoking `visitor` for each record, and returns
    /// the USN watermark valid at scan completion.
    fn scan_volume(
        &self,
        volume: &VolumeDescriptor,
        cancel: &AtomicBool,
        visitor: &mut dyn FnMut(RawUsnRecordRef<'_>),
    ) -> io::Result<Usn>;
}

/// Default `FSCTL_ENUM_USN_DATA` scanner compatible with both NTFS and ReFS volumes.
#[derive(Debug, Default, Clone, Copy)]
pub struct FsctlUsnScanner;

impl VolumeScanner for FsctlUsnScanner {
    fn scan_volume(
        &self,
        volume: &VolumeDescriptor,
        cancel: &AtomicBool,
        visitor: &mut dyn FnMut(RawUsnRecordRef<'_>),
    ) -> io::Result<Usn> {
        let target = if volume.volume_guid.is_empty() {
            volume.mount_point.as_str()
        } else {
            volume.volume_guid.as_str()
        };
        let handle = VolumeHandle::open_read_only(target)?;
        handle.for_each_mft_record(cancel, visitor)
    }
}
