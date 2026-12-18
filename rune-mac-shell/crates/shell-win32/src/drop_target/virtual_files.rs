//! Some chat clients offer attachments as file descriptors and delayed content streams.
//! Keep the receiver's copies alive with the NanoFiles drop target, including after a rename.

use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

use tempfile::TempDir;
use windows::Win32::Foundation::{HGLOBAL, S_FALSE};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::{FORMATETC, IDataObject, TYMED_HGLOBAL, TYMED_ISTREAM};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Shell::{FD_FILESIZE, FILEDESCRIPTORW};
use windows::core::w;

use super::dock_inbound::cf_hdrop_format;
use crate::raii::OwnedStgMedium;

pub(super) fn descriptor_format() -> FORMATETC {
    FORMATETC {
        cfFormat: unsafe { RegisterClipboardFormatW(w!("FileGroupDescriptorW")) } as u16,
        ..cf_hdrop_format()
    }
}

struct LockedBytes(HGLOBAL);

impl Drop for LockedBytes {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalUnlock(self.0);
        }
    }
}

fn with_bytes<T>(medium: &OwnedStgMedium, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
    if medium.0.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    // SAFETY: the medium owns this HGLOBAL, and the slice cannot outlive the lock.
    unsafe {
        let handle = medium.0.u.hGlobal;
        let size = GlobalSize(handle);
        if size > isize::MAX as usize {
            return None;
        }
        let ptr = GlobalLock(handle).cast::<u8>();
        if ptr.is_null() {
            return None;
        }
        let _lock = LockedBytes(handle);
        read(std::slice::from_raw_parts(ptr, size))
    }
}

fn descriptors(data: &IDataObject) -> Option<Vec<FILEDESCRIPTORW>> {
    let medium = OwnedStgMedium(unsafe { data.GetData(&descriptor_format()) }.ok()?);
    with_bytes(&medium, |bytes| {
        let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        if !(1..=4096).contains(&count) {
            return None;
        }
        let records = bytes.get(4..4 + count * size_of::<FILEDESCRIPTORW>())?;
        // SAFETY: each complete packed Windows descriptor is plain data, possibly unaligned.
        let (records, _) = records.as_chunks::<{ size_of::<FILEDESCRIPTORW>() }>();
        Some(
            records
                .iter()
                .map(|record| unsafe { record.as_ptr().cast::<FILEDESCRIPTORW>().read_unaligned() })
                .collect(),
        )
    })
}

fn write_contents(data: &IDataObject, index: i32, mut file: File, size: Option<u64>) -> Option<()> {
    let mut fmt = FORMATETC {
        cfFormat: unsafe { RegisterClipboardFormatW(w!("FileContents")) } as u16,
        lindex: index,
        tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32,
        ..cf_hdrop_format()
    };
    // Some providers accept only one TYMED at a time.
    let formats = [fmt.tymed, TYMED_ISTREAM.0 as u32, TYMED_HGLOBAL.0 as u32];
    let medium = formats.into_iter().find_map(|tymed| {
        fmt.tymed = tymed;
        unsafe { data.GetData(&fmt) }.ok().map(OwnedStgMedium)
    })?;
    if medium.0.tymed != TYMED_ISTREAM.0 as u32 {
        return with_bytes(&medium, |bytes| {
            // GlobalSize may include padding beyond the descriptor's logical file size.
            let len = usize::try_from(size.unwrap_or(bytes.len() as u64)).ok()?;
            file.write_all(bytes.get(..len)?).ok()
        });
    }
    // SAFETY: borrow the stream only for the lifetime of its owning STGMEDIUM.
    let stream = unsafe { medium.0.u.pstm.as_ref() }?;
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let mut read = 0;
        // SAFETY: the buffer has exactly the capacity passed to IStream::Read.
        let hr = unsafe {
            stream.Read(
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                Some(&mut read),
            )
        };
        hr.ok().ok()?;
        total = total.checked_add(u64::from(read))?;
        if size.is_some_and(|expected| total > expected) {
            return None;
        }
        file.write_all(buffer.get(..read as usize)?).ok()?;
        if read == 0 || hr == S_FALSE {
            return size.is_none_or(|expected| total == expected).then_some(());
        }
    }
}

pub(super) fn receive(data: &IDataObject) -> Option<(TempDir, Vec<PathBuf>)> {
    let group = descriptors(data)?;
    let dir = tempfile::Builder::new()
        .prefix("NanoFiles-")
        .tempdir()
        .ok()?;
    let mut paths = Vec::with_capacity(group.len());
    for (index, descriptor) in group.into_iter().enumerate() {
        if descriptor.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
            continue;
        }
        let wide = descriptor.cFileName;
        let len = wide.iter().position(|&ch| ch == 0).unwrap_or(wide.len());
        let name = String::from_utf16(&wide[..len]).ok()?;
        // Only a leaf is permitted. Reject device paths, alternate streams and traversal.
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.ends_with(['.', ' ']) {
            return None;
        }
        let size = (descriptor.dwFlags & FD_FILESIZE.0 as u32 != 0).then(|| {
            (u64::from(descriptor.nFileSizeHigh) << 32) | u64::from(descriptor.nFileSizeLow)
        });
        // Separate directories retain the original names even for duplicate attachments.
        let parent = dir.path().join(index.to_string());
        std::fs::create_dir(&parent).ok()?;
        let path = parent.join(name);
        write_contents(data, index as i32, File::create_new(&path).ok()?, size)?;
        paths.push(path);
    }
    (!paths.is_empty()).then_some((dir, paths))
}
