//! Core Quick Look preview dispatcher unifying local filesystem paths and zero-disk-write
//! in-memory archive entry bytes across text/code, Markdown, PDF, Office, SVG, EXIF/RAW/PSD,
//! Hex binary dumps, archives, directories, images, and media.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use shell_archive::{ArchiveError, ArchiveFormat, ArchiveIndex, Codepage};

use crate::archive::{detect_archive_format, open_archive_index_cached};
use crate::model::path_ext::to_extended_win32_path;
use crate::model::{
    ArchivePreviewEntry, ExifPhotoMeta, FileKind, PreviewContent, classify_extension,
};
use crate::win_shell::cloud::is_online_only_path;

use super::media_formats::{
    MAX_HEX_PREVIEW_BYTES, extract_raw_or_design_preview_bytes, format_hex_bytes,
    is_raw_or_design_ext, load_and_sanitize_svg, load_and_sanitize_svg_bytes, load_hex_preview,
    load_raw_or_design_preview, parse_exif_meta_from_bytes, probe_image_dimensions,
    probe_image_dimensions_bytes,
};
use super::office::{load_office_preview, parse_office_preview_from_bytes};
use super::pdf::{render_pdf_first_page_from_bytes, render_pdf_page_cached};
use super::text_md::{
    decode_utf8_safe_prefix, detect_and_decode_text, highlight_code_lines, parse_markdown_blocks,
};

/// Maximum bytes read when previewing a text or source code file (64 KiB).
pub const MAX_TEXT_PREVIEW_BYTES: usize = 64 * 1024;
/// Maximum archive entries returned in a Quick Look archive manifest (top 30).
pub const MAX_ARCHIVE_PREVIEW_ENTRIES: usize = 30;
const MAX_DIR_PREVIEW_ITEMS: usize = 4_096;
const MAX_DIR_PREVIEW_DEPTH: usize = 6;
const DEFAULT_PDF_PREVIEW_WIDTH_PX: u32 = 900;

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
            Ok(ArchivePreviewMetadata {
                format: detected,
                summary_line: format!("[{badge} · Encrypted] Password required"),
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
                entries: Vec::new(),
            })
        }
        Err(err) => Err(io::Error::new(io::ErrorKind::InvalidData, err.to_string())),
    }
}

/// Loads a Quick Look `PreviewContent` payload for a local path, preserving backward-compatible
/// `PreviewContent::Text` semantics for legacy `.txt`/`.json`/`.rs` callers while dispatching
/// Markdown, Office, PDF, SVG, RAW/PSD, highlighted code, and binary Hex previews.
///
/// Online-only cloud placeholders (`CloudFileState::OnlineOnly`) are detected via
/// `GetFileAttributesW` before opening any handle and return `PreviewContent::Unsupported`.
pub fn load_preview(path: &Path) -> io::Result<PreviewContent> {
    load_preview_impl(path, false, true)
}

/// Loads a full multi-format Quick Look `PreviewContent` payload for a local path with optional
/// `force_hex` override (enforcing strict `OnlineOnly` cloud hydration protection first).
pub fn load_preview_with_options(path: &Path, force_hex: bool) -> io::Result<PreviewContent> {
    load_preview_impl(path, force_hex, false)
}

fn load_preview_impl(path: &Path, force_hex: bool, legacy: bool) -> io::Result<PreviewContent> {
    let io_path = to_extended_win32_path(path);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = extract_ext(&name);

    // FS-P0-04: Guard before any `File::open` / archive probe to prevent cloud hydration.
    if is_online_only_path(&io_path) {
        let size_bytes = fs::symlink_metadata(&io_path).map_or(0, |m| m.len());
        return Ok(PreviewContent::Unsupported { extension: ext, size_bytes });
    }

    let meta = fs::metadata(&io_path)?;
    if meta.is_dir() {
        return Ok(summarize_directory(&io_path));
    }

    let size_bytes = meta.len();
    if force_hex {
        return Ok(PreviewContent::Hex(load_hex_preview(path, 0, MAX_HEX_PREVIEW_BYTES)?));
    }
    if let Some(rich) = try_load_specialized_preview(path, &io_path, &ext, size_bytes)? {
        return Ok(rich);
    }
    if detect_archive_format(path).is_some()
        && let Ok(archive_meta) = load_archive_preview_metadata(path)
    {
        return Ok(archive_meta_to_preview(archive_meta));
    }

    match classify_extension(&ext) {
        FileKind::Image => {
            let (width, height) = probe_image_dimensions(&io_path).unwrap_or((0, 0));
            Ok(PreviewContent::Image { path: path.to_path_buf(), width, height })
        }
        FileKind::Audio | FileKind::Video => Ok(PreviewContent::MediaMeta {
            path: path.to_path_buf(),
            extension: ext,
            size_bytes,
        }),
        FileKind::Code | FileKind::Document if is_plain_text_ext(&ext) => {
            load_text_or_highlighted(&io_path, &ext, size_bytes, legacy)
        }
        FileKind::Regular | FileKind::Other | FileKind::Application => {
            if is_plain_text_ext(&ext) || looks_like_text_file(&io_path, size_bytes) {
                load_text_or_highlighted(&io_path, &ext, size_bytes, legacy)
            } else {
                Ok(PreviewContent::Hex(load_hex_preview(path, 0, MAX_HEX_PREVIEW_BYTES)?))
            }
        }
        _ => Ok(PreviewContent::Unsupported { extension: ext, size_bytes }),
    }
}

fn try_load_specialized_preview(
    path: &Path,
    io_path: &Path,
    ext: &str,
    size_bytes: u64,
) -> io::Result<Option<PreviewContent>> {
    match ext {
        "md" | "markdown" => {
            let buf = read_text_prefix_bytes(io_path, size_bytes)?;
            let truncated = buf.len() > MAX_TEXT_PREVIEW_BYTES;
            let slice = if truncated { &buf[..MAX_TEXT_PREVIEW_BYTES] } else { &buf };
            let raw_text = decode_utf8_safe_prefix(slice, truncated);
            let blocks = parse_markdown_blocks(&raw_text);
            Ok(Some(PreviewContent::Markdown { blocks, raw_text, truncated }))
        }
        "docx" | "xlsx" | "pptx" => Ok(Some(match load_office_preview(path, ext) {
            Ok(doc) => PreviewContent::Office { extension: ext.to_string(), doc },
            Err(_) => PreviewContent::Unsupported { extension: ext.to_string(), size_bytes },
        })),
        "pdf" => Ok(Some(
            match render_pdf_page_cached(path, 0, DEFAULT_PDF_PREVIEW_WIDTH_PX) {
                Ok(first) => PreviewContent::Pdf {
                    path: path.to_path_buf(),
                    total_pages: first.total_pages,
                    first_page: Some(first),
                },
                Err(_) => PreviewContent::Pdf {
                    path: path.to_path_buf(),
                    total_pages: 0,
                    first_page: None,
                },
            },
        )),
        "svg" => Ok(Some(match load_and_sanitize_svg(path) {
            Ok(svg) => PreviewContent::Svg(svg),
            Err(_) => PreviewContent::Unsupported { extension: ext.to_string(), size_bytes },
        })),
        _ if is_raw_or_design_ext(ext) => {
            if let Ok(Some((encoded_bytes, exif))) = load_raw_or_design_preview(path, ext) {
                Ok(Some(build_embedded_image_preview(ext, encoded_bytes, exif)))
            } else {
                Ok(Some(PreviewContent::Unsupported { extension: ext.to_string(), size_bytes }))
            }
        }
        _ => Ok(None),
    }
}

/// Decodes a Quick Look `PreviewContent` directly from bounded in-memory bytes (e.g. extracted
/// archive entries from `shell_archive::codecs::read_entry_bytes`) with **zero disk writes**.
#[must_use]
pub fn preview_entry_bytes(file_name: &str, bytes: &[u8]) -> PreviewContent {
    preview_entry_bytes_impl(file_name, bytes, false, true)
}

/// Decodes a Quick Look `PreviewContent` directly from bounded in-memory bytes with optional
/// `force_hex` mode and full multi-format dispatch (Markdown, Office, PDF, SVG, RAW/PSD,
/// highlighted code, images, and Hex binary dumps) with **zero disk writes**.
#[must_use]
pub fn preview_entry_bytes_with_options(
    file_name: &str,
    bytes: &[u8],
    force_hex: bool,
) -> PreviewContent {
    preview_entry_bytes_impl(file_name, bytes, force_hex, false)
}

fn preview_entry_bytes_impl(
    file_name: &str,
    bytes: &[u8],
    force_hex: bool,
    legacy: bool,
) -> PreviewContent {
    let ext = extract_ext(file_name);
    let size_bytes = bytes.len() as u64;

    if force_hex {
        return PreviewContent::Hex(format_hex_bytes(bytes, 0, size_bytes));
    }
    if let Some(rich) = try_preview_specialized_bytes(file_name, &ext, bytes, size_bytes) {
        return rich;
    }

    match classify_extension(&ext) {
        FileKind::Image => build_archive_embedded_image_preview(file_name, bytes),
        FileKind::Audio | FileKind::Video => PreviewContent::MediaMeta {
            path: PathBuf::from(file_name),
            extension: ext,
            size_bytes,
        },
        FileKind::Code | FileKind::Document if is_plain_text_ext(&ext) => {
            decode_text_or_highlighted_bytes(bytes, &ext, size_bytes, legacy)
        }
        FileKind::Regular | FileKind::Other | FileKind::Application => {
            if probe_image_dimensions_bytes(bytes).is_some() {
                build_archive_embedded_image_preview(file_name, bytes)
            } else if is_plain_text_ext(&ext) || looks_like_text_bytes(bytes) {
                decode_text_or_highlighted_bytes(bytes, &ext, size_bytes, legacy)
            } else if legacy {
                PreviewContent::Unsupported { extension: ext, size_bytes }
            } else {
                PreviewContent::Hex(format_hex_bytes(bytes, 0, size_bytes))
            }
        }
        _ => PreviewContent::Unsupported { extension: ext, size_bytes },
    }
}

fn build_archive_embedded_image_preview(file_name: &str, bytes: &[u8]) -> PreviewContent {
    let exif = parse_exif_meta_from_bytes(bytes);
    let (width, height) = probe_image_dimensions_bytes(bytes)
        .or_else(|| exif.as_ref().map(|e| (e.width, e.height)))
        .unwrap_or((0, 0));
    PreviewContent::EmbeddedImage {
        width,
        height,
        rgba: Vec::new(),
        encoded_bytes: bytes.to_vec(),
        exif,
        label: file_name.to_owned(),
    }
}

fn try_preview_specialized_bytes(
    file_name: &str,
    ext: &str,
    bytes: &[u8],
    size_bytes: u64,
) -> Option<PreviewContent> {
    match ext {
        "md" | "markdown" => {
            let truncated = bytes.len() > MAX_TEXT_PREVIEW_BYTES;
            let slice = if truncated { &bytes[..MAX_TEXT_PREVIEW_BYTES] } else { bytes };
            let raw_text = decode_utf8_safe_prefix(slice, truncated);
            let blocks = parse_markdown_blocks(&raw_text);
            Some(PreviewContent::Markdown { blocks, raw_text, truncated })
        }
        "docx" | "xlsx" | "pptx" => Some(match parse_office_preview_from_bytes(ext, bytes) {
            Ok(doc) => PreviewContent::Office { extension: ext.to_string(), doc },
            Err(_) => PreviewContent::Unsupported { extension: ext.to_string(), size_bytes },
        }),
        "pdf" => Some(
            match render_pdf_first_page_from_bytes(bytes, DEFAULT_PDF_PREVIEW_WIDTH_PX) {
                Ok((total_pages, first_page)) => PreviewContent::Pdf {
                    path: PathBuf::from(file_name),
                    total_pages,
                    first_page,
                },
                Err(_) => PreviewContent::Pdf {
                    path: PathBuf::from(file_name),
                    total_pages: 0,
                    first_page: None,
                },
            },
        ),
        "svg" => Some(match load_and_sanitize_svg_bytes(bytes) {
            Ok(svg) => PreviewContent::Svg(svg),
            Err(_) => PreviewContent::Unsupported { extension: ext.to_string(), size_bytes },
        }),
        _ if is_raw_or_design_ext(ext) => {
            let (encoded_bytes, exif) = extract_raw_or_design_preview_bytes(ext, bytes)?;
            Some(build_embedded_image_preview(ext, encoded_bytes, exif))
        }
        _ => None,
    }
}

fn build_embedded_image_preview(
    ext: &str,
    encoded_bytes: Vec<u8>,
    exif: Option<ExifPhotoMeta>,
) -> PreviewContent {
    let (width, height) = exif
        .as_ref()
        .map(|e| (e.width, e.height))
        .filter(|&(w, h)| w > 0 && h > 0)
        .or_else(|| probe_image_dimensions_bytes(&encoded_bytes))
        .unwrap_or((0, 0));
    PreviewContent::EmbeddedImage {
        width,
        height,
        rgba: Vec::new(),
        encoded_bytes,
        exif,
        label: ext.to_ascii_uppercase(),
    }
}

fn archive_meta_to_preview(archive_meta: ArchivePreviewMetadata) -> PreviewContent {
    let mut entries = Vec::with_capacity(archive_meta.entries.len() + 1);
    entries.push(ArchivePreviewEntry {
        path: archive_meta.summary_line,
        is_dir: false,
        size_bytes: archive_meta.archive_file_bytes,
        compressed_bytes: Some(archive_meta.total_compressed_bytes),
    });
    entries.extend(archive_meta.entries);
    PreviewContent::Archive { entries, total_entries: archive_meta.total_entries }
}

fn build_archive_preview_metadata(index: &ArchiveIndex) -> ArchivePreviewMetadata {
    let badge = index.format.badge().to_string();
    let is_encrypted = index.stats.encrypted_count > 0 || index.stats.has_encrypted_headers;
    let savings_percent = (index.stats.savings_ratio() * 100.0).round().clamp(0.0, 100.0) as u8;
    let total_entries = index.entries.len();
    let badge_part = if is_encrypted { format!("[{badge} · Encrypted]") } else { format!("[{badge}]") };
    let summary_line = format!("{badge_part} {savings_percent}% saved · {total_entries} entries");
    let entries = index
        .entries
        .iter()
        .take(MAX_ARCHIVE_PREVIEW_ENTRIES)
        .map(|e| ArchivePreviewEntry {
            path: e.path.clone(),
            is_dir: e.is_dir,
            size_bytes: e.size_bytes,
            compressed_bytes: e.compressed_bytes,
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

fn read_text_prefix_bytes(path: &Path, file_size: u64) -> io::Result<Vec<u8>> {
    let read_cap = MAX_TEXT_PREVIEW_BYTES + 1;
    let mut buf = Vec::with_capacity((file_size as usize).min(read_cap));
    File::open(path)?.take(read_cap as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

fn load_text_or_highlighted(
    path: &Path,
    ext: &str,
    file_size: u64,
    legacy: bool,
) -> io::Result<PreviewContent> {
    let buf = read_text_prefix_bytes(path, file_size)?;
    Ok(decode_text_or_highlighted_bytes(&buf, ext, file_size, legacy))
}

fn decode_text_or_highlighted_bytes(
    raw: &[u8],
    ext: &str,
    total_size: u64,
    legacy: bool,
) -> PreviewContent {
    let truncated = raw.len() > MAX_TEXT_PREVIEW_BYTES || total_size > MAX_TEXT_PREVIEW_BYTES as u64;
    let slice = if raw.len() > MAX_TEXT_PREVIEW_BYTES { &raw[..MAX_TEXT_PREVIEW_BYTES] } else { raw };
    let has_utf16_bom = slice.starts_with(&[0xFF, 0xFE]) || slice.starts_with(&[0xFE, 0xFF]);

    if !has_utf16_bom && slice.iter().take(4096).any(|&b| b == 0) {
        return if legacy {
            PreviewContent::Unsupported { extension: ext.to_string(), size_bytes: total_size }
        } else {
            PreviewContent::Hex(format_hex_bytes(slice, 0, total_size))
        };
    }

    let is_streamable_log_or_large_txt =
        ext == "log" || (ext == "txt" && total_size > MAX_TEXT_PREVIEW_BYTES as u64);
    let should_highlight = if legacy {
        (is_rich_code_ext(ext) && !matches!(ext, "rs" | "json")) || is_streamable_log_or_large_txt
    } else {
        is_rich_code_ext(ext) || is_streamable_log_or_large_txt
    };
    if should_highlight {
        let (text, encoding) = if truncated && !has_utf16_bom && std::str::from_utf8(slice).is_err()
        {
            (decode_utf8_safe_prefix(slice, true), "UTF-8")
        } else {
            detect_and_decode_text(slice)
        };
        let lang = language_hint_for_ext(ext);
        let lines = highlight_code_lines(&text, lang, 0);
        return PreviewContent::HighlightedText {
            lines,
            encoding: encoding.to_string(),
            language_hint: lang.to_string(),
            total_bytes: total_size,
            has_more: truncated,
        };
    }

    let text = decode_utf8_safe_prefix(slice, truncated);
    let line_count = if text.is_empty() { 0 } else { text.lines().count() };
    PreviewContent::Text {
        text,
        truncated,
        line_count,
        language_hint: language_hint_for_ext(ext).to_string(),
    }
}

fn is_rich_code_ext(ext: &str) -> bool {
    matches!(
        ext,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "cc" | "cpp" | "h" | "hpp"
            | "cs" | "java" | "kt" | "swift" | "rb" | "php" | "html" | "css" | "scss" | "json"
            | "yaml" | "yml" | "toml" | "xml" | "sql" | "sh" | "ps1" | "bat" | "cmd" | "lua"
            | "zig" | "wgsl" | "hlsl" | "glsl"
    )
}

fn summarize_directory(root: &Path) -> PreviewContent {
    let mut queue = VecDeque::from([(root.to_path_buf(), 0usize)]);
    let (mut item_count, mut total_bytes) = (0usize, 0u64);
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(iter) = fs::read_dir(&dir) else { continue };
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
                return PreviewContent::Directory { item_count, total_bytes };
            }
        }
    }
    PreviewContent::Directory { item_count, total_bytes }
}

fn looks_like_text_file(path: &Path, file_size: u64) -> bool {
    if file_size == 0 {
        return true;
    }
    let Ok(mut file) = File::open(path) else { return false };
    let mut sample = [0u8; 1024];
    file.read(&mut sample).is_ok_and(|n| looks_like_text_bytes(&sample[..n]))
}

fn looks_like_text_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
        || !bytes[..bytes.len().min(1024)].contains(&0)
}

fn is_plain_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "markdown" | "csv" | "log" | "ini" | "cfg" | "conf" | "env" | "gitignore"
    ) || is_rich_code_ext(ext)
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
        "rb" => "ruby",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" => "xml",
        "html" => "html",
        "css" | "scss" => "css",
        "md" | "markdown" => "markdown",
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
