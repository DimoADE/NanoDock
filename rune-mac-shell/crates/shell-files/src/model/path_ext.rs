//! Extended Win32 path helpers (`\\?\` and `\\?\UNC\`) for paths exceeding MAX_PATH (`FS-P0-02`).

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// UTF-16 code-unit length threshold at or above which Win32 paths should use the `\\?\` prefix
/// (248 matches the Win32 `MAX_PATH - 12` directory limit).
pub const EXTENDED_PATH_THRESHOLD: usize = 248;

const BACKSLASH: u16 = b'\\' as u16;
const SLASH: u16 = b'/' as u16;
const QUESTION: u16 = b'?' as u16;
const DOT: u16 = b'.' as u16;
const SPACE: u16 = b' ' as u16;
const COLON: u16 = b':' as u16;

const RESERVED_DOS_NAMES: &[&[u8]] = &[
    b"CON", b"PRN", b"AUX", b"NUL", b"COM1", b"COM2", b"COM3", b"COM4", b"COM5", b"COM6", b"COM7",
    b"COM8", b"COM9", b"LPT1", b"LPT2", b"LPT3", b"LPT4", b"LPT5", b"LPT6", b"LPT7", b"LPT8",
    b"LPT9",
];

/// Returns `true` when `path` requires the Win32 extended-length prefix (`\\?\` / `\\?\UNC\`) to
/// avoid `MAX_PATH` truncation, trailing space/period stripping, or DOS reserved-device routing.
///
/// Paths that already carry `\\?\` or `\\.\` return `false`.
#[must_use]
pub fn needs_extended_prefix(path: &Path) -> bool {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if is_verbatim_or_device_wide(&wide) {
        return false;
    }
    if wide.len() >= EXTENDED_PATH_THRESHOLD {
        return true;
    }

    for seg in wide.split(|&c| is_sep(c)) {
        if seg.is_empty() || is_dot_segment(seg) || is_drive_segment(seg) {
            continue;
        }
        if seg
            .last()
            .copied()
            .is_some_and(|c| c == SPACE || c == DOT)
        {
            return true;
        }
        if is_reserved_dos_segment(seg) {
            return true;
        }
    }
    false
}

/// Converts an absolute Win32 local or UNC path into its extended-length form (`\\?\X:\...` or
/// `\\?\UNC\server\share\...`) with forward slashes normalized to `\` and `.` / `..` collapsed.
///
/// Paths already prefixed with `\\?\` or `\\.\`, as well as relative paths, are returned as-is.
#[must_use]
pub fn to_extended_win32_path(path: &Path) -> PathBuf {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if is_verbatim_or_device_wide(&wide) {
        return path.to_path_buf();
    }

    // UNC path: `\\server\share...` or `//server/share...`
    if wide.len() >= 2 && is_sep(wide[0]) && is_sep(wide[1]) {
        return normalize_unc_to_extended(&wide, path);
    }

    // Absolute local drive path: `X:\...` or `X:/...`
    if wide.len() >= 3 && is_ascii_alpha_u16(wide[0]) && wide[1] == COLON && is_sep(wide[2]) {
        return normalize_drive_to_extended(wide[0], &wide[3..]);
    }

    path.to_path_buf()
}

/// Strips the Win32 extended-length prefix for UI display and clipboard export:
/// - `\\?\UNC\server\share...` -> `\\server\share...`
/// - `\\?\X:\...` -> `X:\...`
///
/// Non-extended and device (`\\.\`) paths are returned unchanged.
#[must_use]
pub fn strip_extended_prefix(path: &Path) -> PathBuf {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if !starts_with_verbatim_prefix(&wide) {
        return path.to_path_buf();
    }

    let rest = &wide[4..];
    if starts_with_unc_prefix(rest) {
        let mut out = Vec::with_capacity(rest.len().saturating_sub(2));
        out.push(BACKSLASH);
        out.push(BACKSLASH);
        out.extend_from_slice(&rest[4..]);
        return PathBuf::from(OsString::from_wide(&out));
    }

    if rest.len() >= 2 && is_ascii_alpha_u16(rest[0]) && rest[1] == COLON {
        return PathBuf::from(OsString::from_wide(rest));
    }

    path.to_path_buf()
}

/// Encodes `path` (after [`to_extended_win32_path`] normalization) as a NUL-terminated UTF-16
/// buffer ready for direct Win32 `W`-suffix API calls.
#[must_use]
pub fn encode_wide_extended_path(path: &Path) -> Vec<u16> {
    let extended = to_extended_win32_path(path);
    extended
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Encodes `path` directly as a NUL-terminated UTF-16 buffer without modifying its prefix.
#[must_use]
pub fn encode_wide_raw(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[inline]
const fn is_sep(c: u16) -> bool {
    c == BACKSLASH || c == SLASH
}

#[inline]
const fn is_ascii_alpha_u16(c: u16) -> bool {
    matches!(c, 0x0041..=0x005A | 0x0061..=0x007A)
}

#[inline]
fn starts_with_verbatim_prefix(wide: &[u16]) -> bool {
    wide.len() >= 4
        && wide[0] == BACKSLASH
        && wide[1] == BACKSLASH
        && wide[2] == QUESTION
        && wide[3] == BACKSLASH
}

#[inline]
fn is_verbatim_or_device_wide(wide: &[u16]) -> bool {
    wide.len() >= 4
        && wide[0] == BACKSLASH
        && wide[1] == BACKSLASH
        && (wide[2] == QUESTION || wide[2] == DOT)
        && wide[3] == BACKSLASH
}

#[inline]
fn starts_with_unc_prefix(rest: &[u16]) -> bool {
    rest.len() >= 4
        && (rest[0] == b'U' as u16 || rest[0] == b'u' as u16)
        && (rest[1] == b'N' as u16 || rest[1] == b'n' as u16)
        && (rest[2] == b'C' as u16 || rest[2] == b'c' as u16)
        && rest[3] == BACKSLASH
}

#[inline]
fn is_dot_segment(seg: &[u16]) -> bool {
    seg == [DOT] || seg == [DOT, DOT]
}

#[inline]
fn is_drive_segment(seg: &[u16]) -> bool {
    seg.len() == 2 && is_ascii_alpha_u16(seg[0]) && seg[1] == COLON
}

fn is_reserved_dos_segment(seg: &[u16]) -> bool {
    let dot_pos = seg.iter().position(|&c| c == DOT).unwrap_or(seg.len());
    let mut stem = &seg[..dot_pos];
    while let Some(&last) = stem.last() {
        if last == SPACE {
            stem = &stem[..stem.len() - 1];
        } else {
            break;
        }
    }
    if !(3..=4).contains(&stem.len()) {
        return false;
    }
    let mut ascii = [0u8; 4];
    for (dst, &src) in ascii.iter_mut().zip(stem.iter()) {
        if src > 0x7F {
            return false;
        }
        *dst = (src as u8).to_ascii_uppercase();
    }
    let upper = &ascii[..stem.len()];
    RESERVED_DOS_NAMES.contains(&upper)
}

fn normalize_drive_to_extended(drive: u16, tail: &[u16]) -> PathBuf {
    let mut segments: Vec<&[u16]> = Vec::new();
    for seg in tail.split(|&c| is_sep(c)) {
        if seg.is_empty() || seg == [DOT] {
            continue;
        }
        if seg == [DOT, DOT] {
            segments.pop();
            continue;
        }
        segments.push(seg);
    }

    let mut out = Vec::with_capacity(7 + tail.len());
    out.extend_from_slice(&[BACKSLASH, BACKSLASH, QUESTION, BACKSLASH, drive, COLON, BACKSLASH]);
    for (idx, seg) in segments.iter().enumerate() {
        if idx > 0 {
            out.push(BACKSLASH);
        }
        out.extend_from_slice(seg);
    }
    PathBuf::from(OsString::from_wide(&out))
}

fn normalize_unc_to_extended(wide: &[u16], original: &Path) -> PathBuf {
    let trimmed = wide
        .iter()
        .position(|&c| !is_sep(c))
        .map_or(&[][..], |idx| &wide[idx..]);
    let mut parts = trimmed.split(|&c| is_sep(c)).filter(|s| !s.is_empty());
    let Some(server) = parts.next() else {
        return original.to_path_buf();
    };
    let share = parts.next();

    let mut tail_segments: Vec<&[u16]> = Vec::new();
    for seg in parts {
        if seg == [DOT] {
            continue;
        }
        if seg == [DOT, DOT] {
            tail_segments.pop();
            continue;
        }
        tail_segments.push(seg);
    }

    let mut out = Vec::with_capacity(8 + trimmed.len());
    out.extend_from_slice(&[
        BACKSLASH,
        BACKSLASH,
        QUESTION,
        BACKSLASH,
        b'U' as u16,
        b'N' as u16,
        b'C' as u16,
        BACKSLASH,
    ]);
    out.extend_from_slice(server);
    if let Some(share_seg) = share {
        out.push(BACKSLASH);
        out.extend_from_slice(share_seg);
        for seg in tail_segments {
            out.push(BACKSLASH);
            out.extend_from_slice(seg);
        }
    }
    PathBuf::from(OsString::from_wide(&out))
}
