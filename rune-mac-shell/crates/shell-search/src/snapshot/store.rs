//! Atomic disk persistence for `NSIDX02` snapshots using Win32 `MoveFileExW`.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::PCWSTR;

use crate::index::volume_index::VolumeIndex;
use crate::snapshot::codec::{PublishedVolume, decode_snapshot, encode_published, encode_snapshot};

/// Atomically writes `volumes` to `path` via a temp file + `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`.
pub fn save_snapshot_atomic(path: &Path, volumes: &[Arc<VolumeIndex>]) -> io::Result<()> {
    save_bytes(path, encode_snapshot(volumes)?)
}

pub(crate) fn save_published(path: &Path, volumes: &[PublishedVolume]) -> io::Result<()> {
    save_bytes(path, encode_published(volumes)?)
}

fn save_bytes(path: &Path, encoded: Vec<u8>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension(format!("nsidx.tmp.{}", std::process::id()));

    {
        let mut file = File::create(&tmp_path)?;
        file.write_all(&encoded)?;
        file.sync_all()?;
    }

    replace_file_atomic(&tmp_path, path)
}

/// Loads an `NSIDX02` snapshot from `path`.
///
/// Missing or corrupted snapshot files safely return `Ok(None)` so the engine triggers a rebuild.
pub fn load_snapshot(path: &Path) -> io::Result<Option<Vec<VolumeIndex>>> {
    match fs::read(path) {
        Ok(bytes) => decode_snapshot(&bytes),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Ok(None),
    }
}

fn replace_file_atomic(src: &Path, dst: &Path) -> io::Result<()> {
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
