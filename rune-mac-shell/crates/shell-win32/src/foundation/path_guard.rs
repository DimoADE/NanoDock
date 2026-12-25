//! Unified Win32 path safety validation blocking UNC, device paths, NUL bytes, traversal,
//! and DOS reserved device names.

use std::path::{Component, Path};

const RESERVED_DOS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Validates that `path` is a clean local Windows filesystem path without NUL/control characters,
/// UNC/device prefixes (`\\server`, `\\.\`, `\\?\`), parent traversal (`..`), or reserved DOS
/// device filenames.
pub fn validate_safe_windows_path(path: &Path) -> Result<(), String> {
    let raw = path
        .to_str()
        .ok_or_else(|| "path contains invalid UTF-8".to_owned())?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("path must not be empty".to_owned());
    }
    if trimmed.bytes().any(|b| b == 0 || b < 0x20) {
        return Err("path contains NUL or ASCII control characters".to_owned());
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err("UNC and Win32 device paths are not allowed".to_owned());
    }

    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                return Err("parent directory traversal (`..`) is not allowed".to_owned());
            }
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                let stem = s.split('.').next().unwrap_or(&s).trim();
                if RESERVED_DOS_NAMES
                    .iter()
                    .any(|&name| stem.eq_ignore_ascii_case(name))
                {
                    return Err(format!("reserved Windows device name `{s}` is not allowed"));
                }
            }
            _ => {}
        }
    }

    Ok(())
}
