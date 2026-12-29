//! Lightweight Quick Look preview decoder (text/code, archives, directories, images, media)
//! supporting both local filesystem paths and zero-disk-write in-memory archive entry bytes.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use shell_archive::{ArchiveError, ArchiveFormat, ArchiveIndex, Codepage};

use crate::archive::detect_archive_format;
use crate::archive::open_archive_index_cached;
use crate::model::path_ext::to_extended_win32_path;
use crate::model::{ArchivePreviewEntry, FileKind, PreviewContent, classify_extension};
use crate::win_shell::cloud::is_online_only_path;

/// Maximum bytes read when previewing a text or source code file (64 KiB).
pub const MAX_TEXT_PREVIEW_BYTES: usize = 64 * 1024;
/// Maximum archive entries returned in a Quick Look archive manifest (top 30).
pub const MAX_ARCHIVE_PREVIEW_ENTRIES: usize = 30;
/// Maximum filesystem items visited during a bounded directory Quick Look summary.
const MAX_DIR_PREVIEW_ITEMS: usize = 4_096;
const MAX_DIR_PREVIEW_DEPTH: usize = 6;

/// Rich archive summary produced from `shell_archive::codecs::open_archive` for Quick Look cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePreviewMetadata {
    pub format: ArchiveFormat,
    pub format_badge: String,
    pub is_encrypted: bool,
    pub encrypted_entries: usize,
    pub has_encrypted_headers: bool,
    pub is_solid: bool,
    pub is_multi_volume: bool,
    pub detected_codepage: Codepage,
    pub total_entries: usize,
    pub file_count: usize,
    pub dir_count: usize,
    pub total_uncompressed_bytes: u64,
    pub total_compressed_bytes: u64,
    pub archive_file_bytes: u64,
    pub savings_percent: u8,
    pub summary_line: String,
    pub entries: Vec<ArchivePreviewEntry>,
}

/// Loads upgraded archive Quick Look metadata (format badge, encryption status, compression
/// savings summary, and top `MAX_ARCHIVE_PREVIEW_ENTRIES` entries) via `shell-archive`.
pub fn load_archive_preview_metadata(path: &Path) -> io::Result<ArchivePreviewMetadata> {
    if is_online_only_path(path) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before previewing archive",
        ));
    }
    let detected = detect_archive_format(path).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            format!("unsupported archive format: {}", path.display()),
        )
    })?;

    let io_path = to_extended_win32_path(path);
    match open_archive_index_cached(&io_path) {
        Ok(index) => Ok(build_archive_preview_metadata(&index)),
        Err(ArchiveError::PasswordRequired) => {
            let archive_file_bytes = fs::metadata(&io_path).map_or(0, |m| m.len());
            let badge = detected.badge().to_string();
            let summary_line = format!("[{badge} · Encrypted] Password required");
            Ok(ArchivePreviewMetadata {
                format: detected,
                format_badge: badge,
                is_encrypted: true,
                encrypted_entries: 0,
                has_encrypted_headers: true,
                is_solid: false,
                is_multi_volume: false,
                detected_codepage: Codepage::Utf8,
                total_entries: 0,
                file_count: 0,
                dir_count: 0,
                total_uncompressed_bytes: 0,
                total_compressed_bytes: archive_file_bytes,
                archive_file_bytes,
                savings_percent: 0,
                summary_line,
                entries: Vec::new(),
            })
        }
        Err(err) => Err(io::Error::new(io::ErrorKind::InvalidData, err.to_string())),
    }
}

/// Loads a lightweight `PreviewContent` payload for Quick Look without heavy external decoders.
///
/// Online-only cloud placeholders (`CloudFileState::OnlineOnly`) are detected via
/// `GetFileAttributesW` before opening any handle and immediately return
/// `PreviewContent::Unsupported` so Quick Look never triggers silent cloud hydration downloads.
pub fn load_preview(path: &Path) -> io::Result<PreviewContent> {
    let io_path = to_extended_win32_path(path);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = extract_ext(&name);

    // FS-P0-04: Guard before any `File::open` / archive probe to prevent cloud placeholder hydration.
    if is_online_only_path(&io_path) {
        let size_bytes = fs::symlink_metadata(&io_path).map_or(0, |m| m.len());
        return Ok(PreviewContent::Unsupported {
            extension: ext,
            size_bytes,
        });
    }

    let meta = fs::metadata(&io_path)?;
    if meta.is_dir() {
        return Ok(summarize_directory(&io_path));
    }

    let size_bytes = meta.len();

    if detect_archive_format(path).is_some()
        && let Ok(archive_meta) = load_archive_preview_metadata(path)
    {
        let mut entries = Vec::with_capacity(archive_meta.entries.len() + 1);
        entries.push(ArchivePreviewEntry {
            path: archive_meta.summary_line,
            is_dir: false,
            size_bytes: archive_meta.archive_file_bytes,
            compressed_bytes: Some(archive_meta.total_compressed_bytes),
        });
        entries.extend(archive_meta.entries);
        return Ok(PreviewContent::Archive {
            entries,
            total_entries: archive_meta.total_entries,
        });
    }

    let kind = classify_extension(&ext);
    match kind {
        FileKind::Image => {
            let (width, height) = probe_image_dimensions(&io_path).unwrap_or((0, 0));
            Ok(PreviewContent::Image {
                path: path.to_path_buf(),
                width,
                height,
            })
        }
        FileKind::Audio | FileKind::Video => Ok(PreviewContent::MediaMeta {
            path: path.to_path_buf(),
            extension: ext,
            size_bytes,
        }),
        FileKind::Code | FileKind::Document if is_plain_text_ext(&ext) => {
            load_text_preview(&io_path, &ext, size_bytes)
        }
        FileKind::Regular | FileKind::Other => {
            if is_plain_text_ext(&ext) || looks_like_text_file(&io_path, size_bytes) {
                load_text_preview(&io_path, &ext, size_bytes)
            } else {
                Ok(PreviewContent::Unsupported {
                    extension: ext,
                    size_bytes,
                })
            }
        }
        _ => Ok(PreviewContent::Unsupported {
            extension: ext,
            size_bytes,
        }),
    }
}

/// Decodes a Quick Look `PreviewContent` directly from bounded in-memory bytes (e.g. extracted
/// archive entries from `shell_archive::codecs::read_entry_bytes`) with **zero disk writes**.
#[must_use]
pub fn preview_entry_bytes(file_name: &str, bytes: &[u8]) -> PreviewContent {
    let ext = extract_ext(file_name);
    let size_bytes = bytes.len() as u64;
    let kind = classify_extension(&ext);

    match kind {
        FileKind::Image => {
            let (width, height) = probe_image_dimensions_bytes(bytes).unwrap_or((0, 0));
            PreviewContent::Image {
                path: PathBuf::from(file_name),
                width,
                height,
            }
        }
        FileKind::Audio | FileKind::Video => PreviewContent::MediaMeta {
            path: PathBuf::from(file_name),
            extension: ext,
            size_bytes,
        },
        FileKind::Code | FileKind::Document if is_plain_text_ext(&ext) => {
            decode_text_preview_bytes(bytes, &ext, size_bytes)
        }
        FileKind::Regular | FileKind::Other => {
            if let Some((width, height)) = probe_image_dimensions_bytes(bytes) {
                PreviewContent::Image {
                    path: PathBuf::from(file_name),
                    width,
                    height,
                }
            } else if is_plain_text_ext(&ext) || looks_like_text_bytes(bytes) {
                decode_text_preview_bytes(bytes, &ext, size_bytes)
            } else {
                PreviewContent::Unsupported {
                    extension: ext,
                    size_bytes,
                }
            }
        }
        _ => PreviewContent::Unsupported {
            extension: ext,
            size_bytes,
        },
    }
}

fn build_archive_preview_metadata(index: &ArchiveIndex) -> ArchivePreviewMetadata {
    let badge = index.format.badge().to_string();
    let is_encrypted = index.stats.encrypted_count > 0 || index.stats.has_encrypted_headers;
    let savings_percent = (index.stats.savings_ratio() * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8;
    let total_entries = index.entries.len();

    let badge_part = if is_encrypted {
        format!("[{badge} · Encrypted]")
    } else {
        format!("[{badge}]")
    };
    let summary_line = format!(
        "{badge_part} {savings_percent}% saved · {total_entries} entries"
    );

    let entries = index
        .entries
        .iter()
        .take(MAX_ARCHIVE_PREVIEW_ENTRIES)
        .map(|entry| ArchivePreviewEntry {
            path: entry.path.clone(),
            is_dir: entry.is_dir,
            size_bytes: entry.size_bytes,
            compressed_bytes: entry.compressed_bytes,
        })
        .collect();

    ArchivePreviewMetadata {
        format: index.format,
        format_badge: badge,
        is_encrypted,
        encrypted_entries: index.stats.encrypted_count,
        has_encrypted_headers: index.stats.has_encrypted_headers,
        is_solid: index.stats.is_solid,
        is_multi_volume: index.stats.is_multi_volume,
        detected_codepage: index.detected_codepage,
        total_entries,
        file_count: index.stats.file_count,
        dir_count: index.stats.dir_count,
        total_uncompressed_bytes: index.stats.total_uncompressed_bytes,
        total_compressed_bytes: index.stats.total_compressed_bytes,
        archive_file_bytes: index.stats.archive_file_bytes,
        savings_percent,
        summary_line,
        entries,
    }
}

/// Reads up to 64 KiB of UTF-8 text safely without splitting multi-byte UTF-8 sequences.
fn load_text_preview(path: &Path, ext: &str, file_size: u64) -> io::Result<PreviewContent> {
    let mut file = File::open(path)?;
    let read_cap = MAX_TEXT_PREVIEW_BYTES + 1;
    let mut buf = Vec::with_capacity((file_size as usize).min(read_cap));
    file.by_ref().take(read_cap as u64).read_to_end(&mut buf)?;
    Ok(decode_text_preview_bytes(&buf, ext, file_size))
}

fn decode_text_preview_bytes(raw: &[u8], ext: &str, total_size: u64) -> PreviewContent {
    let truncated = raw.len() > MAX_TEXT_PREVIEW_BYTES;
    let slice = if truncated {
        &raw[..MAX_TEXT_PREVIEW_BYTES]
    } else {
        raw
    };

    // Reject binary payloads containing NUL bytes.
    if slice.iter().take(4096).any(|&b| b == 0) {
        return PreviewContent::Unsupported {
            extension: ext.to_string(),
            size_bytes: total_size,
        };
    }

    let text = decode_utf8_safe_prefix(slice, truncated);
    let line_count = if text.is_empty() {
        0
    } else {
        text.lines().count()
    };

    PreviewContent::Text {
        text,
        truncated,
        line_count,
        language_hint: language_hint_for_ext(ext).to_string(),
    }
}

/// Decodes a byte slice to UTF-8, trimming an incomplete trailing multi-byte sequence when
/// truncated at the 64 KiB boundary and falling back to lossy UTF-8 for legacy encodings.
#[must_use]
pub fn decode_utf8_safe_prefix(bytes: &[u8], truncated: bool) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(err) => {
            let valid_len = err.valid_up_to();
            if truncated && err.error_len().is_none() {
                // Cleanly drop the incomplete trailing UTF-8 sequence split by the byte limit.
                std::str::from_utf8(&bytes[..valid_len])
                    .unwrap_or_default()
                    .to_string()
            } else {
                String::from_utf8_lossy(bytes).into_owned()
            }
        }
    }
}

fn summarize_directory(root: &Path) -> PreviewContent {
    let mut queue = VecDeque::new();
    queue.push_back((root.to_path_buf(), 0usize));
    let mut item_count = 0usize;
    let mut total_bytes = 0u64;

    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(iter) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in iter.flatten() {
            item_count += 1;
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    if depth < MAX_DIR_PREVIEW_DEPTH && !meta.file_type().is_symlink() {
                        queue.push_back((entry.path(), depth + 1));
                    }
                } else {
                    total_bytes = total_bytes.saturating_add(meta.len());
                }
            }
            if item_count >= MAX_DIR_PREVIEW_ITEMS {
                return PreviewContent::Directory {
                    item_count,
                    total_bytes,
                };
            }
        }
    }

    PreviewContent::Directory {
        item_count,
        total_bytes,
    }
}

fn looks_like_text_file(path: &Path, file_size: u64) -> bool {
    if file_size == 0 {
        return true;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut sample = [0u8; 1024];
    let Ok(n) = file.read(&mut sample) else {
        return false;
    };
    looks_like_text_bytes(&sample[..n])
}

fn looks_like_text_bytes(bytes: &[u8]) -> bool {
    let sample_len = bytes.len().min(1024);
    !bytes[..sample_len].contains(&0)
}

fn is_plain_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt"
            | "md"
            | "csv"
            | "log"
            | "ini"
            | "cfg"
            | "conf"
            | "env"
            | "gitignore"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "py"
            | "go"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "java"
            | "kt"
            | "swift"
            | "rb"
            | "php"
            | "html"
            | "css"
            | "scss"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "sql"
            | "sh"
            | "ps1"
            | "bat"
            | "cmd"
            | "lua"
            | "zig"
            | "wgsl"
            | "hlsl"
            | "glsl"
    )
}

/// Maps a lowercase extension to a syntax-highlighting language hint.
#[must_use]
pub fn language_hint_for_ext(ext: &str) -> &'static str {
    match ext {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" => "javascript",
        "py" => "python",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "hpp" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "kt" => "kotlin",
        "swift" => "swift",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" => "xml",
        "html" => "html",
        "css" | "scss" => "css",
        "md" => "markdown",
        "sql" => "sql",
        "ps1" => "powershell",
        "sh" => "shell",
        "bat" | "cmd" => "batch",
        "wgsl" | "hlsl" | "glsl" => "shader",
        _ => "plaintext",
    }
}

fn extract_ext(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Lightweight header-only dimension probe for PNG, GIF, BMP, and JPEG files on disk.
/// Uses a 32-byte stack buffer for PNG/GIF/BMP and only reads a larger buffer for JPEG markers.
fn probe_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 32];
    let n = file.read(&mut head).ok()?;
    let b = &head[..n];
    if b.len() >= 4 && b[0] == 0xFF && b[1] == 0xD8 {
        let mut buf = vec![0u8; 64 * 1024];
        buf[..n].copy_from_slice(b);
        let extra = file.read(&mut buf[n..]).unwrap_or(0);
        return probe_image_dimensions_bytes(&buf[..n + extra]);
    }
    probe_image_dimensions_bytes(b)
}

/// Lightweight header-only dimension probe for PNG, GIF, BMP, and JPEG byte slices.
fn probe_image_dimensions_bytes(b: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + IHDR length/type + width(4 BE) + height(4 BE) at offset 16..24.
    if b.len() >= 24 && b.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
        let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
        return Some((w, h));
    }

    // GIF: GIF87a / GIF89a + width(2 LE) + height(2 LE) at offset 6..10.
    if b.len() >= 10 && (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) {
        let w = u32::from(u16::from_le_bytes([b[6], b[7]]));
        let h = u32::from(u16::from_le_bytes([b[8], b[9]]));
        return Some((w, h));
    }

    // BMP: "BM" + DIB header width(4 LE) at 18..22, height(4 LE signed) at 22..26.
    if b.len() >= 26 && b.starts_with(b"BM") {
        let w = i32::from_le_bytes([b[18], b[19], b[20], b[21]]).unsigned_abs();
        let h = i32::from_le_bytes([b[22], b[23], b[24], b[25]]).unsigned_abs();
        return Some((w, h));
    }

    // JPEG: scan SOF0..SOF2 markers inside provided byte slice.
    if b.len() >= 4 && b[0] == 0xFF && b[1] == 0xD8 {
        let mut i = 2usize;
        while i + 9 < b.len() {
            if b[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = b[i + 1];
            if matches!(marker, 0xC0..=0xC2) {
                let h = u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]]));
                let w = u32::from(u16::from_be_bytes([b[i + 7], b[i + 8]]));
                return Some((w, h));
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            let seg_len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
            if seg_len < 2 {
                break;
            }
            i += 2 + seg_len;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_image_dimensions_parses_png_gif_bmp_and_jpeg() {
        let dir = std::env::temp_dir().join(format!("nanofiles_img_probe_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // GIF89a 640x480
        let gif = dir.join("a.gif");
        let mut gif_bytes = b"GIF89a".to_vec();
        gif_bytes.extend_from_slice(&640u16.to_le_bytes());
        gif_bytes.extend_from_slice(&480u16.to_le_bytes());
        fs::write(&gif, &gif_bytes).unwrap();
        assert_eq!(probe_image_dimensions(&gif), Some((640, 480)));

        // BMP 128x96 (negative height top-down DIB)
        let bmp = dir.join("b.bmp");
        let mut bmp_bytes = vec![0u8; 26];
        bmp_bytes[0] = b'B';
        bmp_bytes[1] = b'M';
        bmp_bytes[18..22].copy_from_slice(&128i32.to_le_bytes());
        bmp_bytes[22..26].copy_from_slice(&(-96i32).to_le_bytes());
        fs::write(&bmp, &bmp_bytes).unwrap();
        assert_eq!(probe_image_dimensions(&bmp), Some((128, 96)));

        // Minimal JPEG SOI + APP0(len=40) + SOF0(width=1024, height=768)
        let jpg = dir.join("c.jpg");
        let mut jpg_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpg_bytes.extend_from_slice(&40u16.to_be_bytes());
        jpg_bytes.resize(jpg_bytes.len() + 38, 0);
        jpg_bytes.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 8]);
        jpg_bytes.extend_from_slice(&768u16.to_be_bytes());
        jpg_bytes.extend_from_slice(&1024u16.to_be_bytes());
        jpg_bytes.extend_from_slice(&[3, 1, 0x11, 0]);
        fs::write(&jpg, &jpg_bytes).unwrap();
        assert_eq!(probe_image_dimensions(&jpg), Some((1024, 768)));

        let _ = fs::remove_dir_all(&dir);
    }
}
