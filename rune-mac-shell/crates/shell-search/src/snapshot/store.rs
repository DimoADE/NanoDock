//! Atomic disk persistence for `NSIDX02` snapshots using Win32 `MoveFileExW`.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::PCWSTR;

use crate::index::volume_index::VolumeIndex;
use crate::snapshot::codec::{
    PublishedVolume, decode_snapshot_reader, encode_published_to_writer, encode_snapshot_to_writer,
};
use crate::snapshot::mmap_store::{MMAP_SNAPSHOT_MAGIC, load_mapped_snapshot};

/// Atomically writes `volumes` to `path` via streaming Deflate into a temp file + `MoveFileExW`.
pub fn save_snapshot_atomic(path: &Path, volumes: &[Arc<VolumeIndex>]) -> io::Result<()> {
    save_streaming(path, |file| encode_snapshot_to_writer(file, volumes))
}

pub(crate) fn save_published(path: &Path, volumes: &[PublishedVolume]) -> io::Result<()> {
    save_streaming(path, |file| encode_published_to_writer(file, volumes))
}

fn save_streaming<F>(path: &Path, encode_fn: F) -> io::Result<()>
where
    F: FnOnce(&mut File) -> io::Result<()>,
{
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension(format!("nsidx.tmp.{}", std::process::id()));

    let write_res = (|| -> io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        encode_fn(&mut file)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    replace_file_atomic(&tmp_path, path)
}

/// Loads an `NSIDX02` or zero-copy `NSIDX02M` snapshot from `path`.
///
/// Missing, legacy (`NSIDX01`), or corrupted snapshot files safely return `Ok(None)` so the
/// engine triggers a clean rebuild.
pub fn load_snapshot(path: &Path) -> io::Result<Option<Vec<VolumeIndex>>> {
    let Ok(mut file) = File::open(path) else {
        return Ok(None);
    };
    let mut magic = [0u8; 8];
    if file.read_exact(&mut magic).is_err() {
        return Ok(None);
    }
    if &magic == MMAP_SNAPSHOT_MAGIC {
        drop(file);
        return Ok(load_mapped_snapshot(path).ok().flatten());
    }
    if file.seek(SeekFrom::Start(0)).is_err() {
        return Ok(None);
    }
    Ok(decode_snapshot_reader(file).ok().flatten())
}

pub(crate) fn replace_file_atomic(src: &Path, dst: &Path) -> io::Result<()> {
    let src_w: Vec<u16> = src
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst_w: Vec<u16> = dst
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let res = unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if res.is_ok() {
        return Ok(());
    }
    // Fallback if MoveFileExW fails on unusual virtual filesystems.
    let _ = fs::remove_file(dst);
    fs::rename(src, dst)
}
