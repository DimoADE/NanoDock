//! Unified atomic file writes (`MoveFileExW`) and NanoDock application data directory resolution.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
use windows::core::HSTRING;

use crate::{Result, ShellWin32Error};

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Resolves the canonical per-user NanoDock data root (`%LOCALAPPDATA%\NanoDock` or fallback).
pub fn app_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return PathBuf::from(local).join("NanoDock");
    }
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.trim().is_empty()
    {
        return PathBuf::from(profile)
            .join("AppData")
            .join("Local")
            .join("NanoDock");
    }
    std::env::temp_dir().join("NanoDock")
}

/// Atomically writes raw `bytes` to `path` by writing a unique sibling temp file and replacing
/// the destination via `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)`.
pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            ShellWin32Error::InvalidState(format!(
                "create parent dir {}: {e}",
                parent.display()
            ))
        })?;
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("nanodock.dat");
    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!("{file_name}.tmp.{}.{seq}", std::process::id());
    let tmp_path = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };

    if let Err(e) = std::fs::write(&tmp_path, bytes) {
        if let Err(rm_err) = std::fs::remove_file(&tmp_path) {
            eprintln!(
                "[shell-win32::foundation] cleanup temp {} failed: {rm_err}",
                tmp_path.display()
            );
        }
        return Err(ShellWin32Error::InvalidState(format!(
            "write temp {}: {e}",
            tmp_path.display()
        )));
    }

    let wide_src = HSTRING::from(tmp_path.as_os_str());
    let wide_dst = HSTRING::from(path.as_os_str());
    // SAFETY: `wide_src` and `wide_dst` are valid NUL-terminated UTF-16 `HSTRING`s.
    if let Err(e) = unsafe { MoveFileExW(&wide_src, &wide_dst, MOVEFILE_REPLACE_EXISTING) } {
        if let Err(rm_err) = std::fs::remove_file(&tmp_path) {
            eprintln!(
                "[shell-win32::foundation] cleanup temp {} after MoveFileExW failed: {rm_err}",
                tmp_path.display()
            );
        }
        return Err(ShellWin32Error::win32("MoveFileExW(atomic_write_bytes)", e));
    }

    Ok(())
}

/// Serializes `value` as pretty JSON and writes it atomically to `path`.
pub fn atomic_write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let payload = serde_json::to_vec_pretty(value).map_err(|e| {
        ShellWin32Error::InvalidState(format!(
            "serialize json for {}: {e}",
            path.display()
        ))
    })?;
    atomic_write_bytes(path, &payload)
}
