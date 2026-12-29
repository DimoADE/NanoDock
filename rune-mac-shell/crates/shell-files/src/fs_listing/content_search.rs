//! Streaming content search across UTF-8/UTF-16 text, OOXML (.docx/.xlsx/.pptx), and PDF streams (`SR-P1-01`).

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::{Duration, Instant};

use flate2::read::ZlibDecoder;
use zip::ZipArchive;

use crate::model::CloudFileState;
use crate::model::path_ext::to_extended_win32_path;
use crate::ops::CancelToken;
use crate::win_shell::cloud::is_online_only_path;

/// Reusable streaming read buffer size (64 KiB, never mmap).
const TEXT_BUF_BYTES: usize = 64 * 1024;
/// Leading bytes inspected for NUL to skip binary files quickly.
const BINARY_SNIFF_BYTES: usize = 8 * 1024;
/// Maximum plain-text file size scanned per file (64 MiB).
const MAX_TEXT_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum uncompressed size of a single OOXML XML part or PDF stream (8 MiB, zip-bomb guard).
const MAX_DECOMPRESSED_PART_BYTES: usize = 8 * 1024 * 1024;
/// Maximum raw PDF file size loaded for stream scanning (32 MiB).
const MAX_PDF_FILE_BYTES: usize = 32 * 1024 * 1024;
/// Per-document time budget for PDF stream decompression and text extraction.
const PDF_SEARCH_TIMEOUT: Duration = Duration::from_secs(3);
/// Maximum character length of a returned context snippet.
const MAX_SNIPPET_CHARS: usize = 140;

thread_local! {
    static REUSABLE_BUF: RefCell<Vec<u8>> = RefCell::new(vec![0u8; TEXT_BUF_BYTES]);
}

/// First matched content location and surrounding single-line context excerpt (`SR-P1-01`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentSearchMatch {
    pub line_number: usize,
    pub snippet: String,
}

/// Searches `path` for all `needles` without ever using `mmap` and **strictly refusing to open
/// `CloudFileState::OnlineOnly` placeholders** so cloud files are never silently hydrated.
#[must_use]
pub fn search_file_content(
    path: &Path,
    cloud_state: CloudFileState,
    needles: &[String],
    match_case: bool,
    cancel: &CancelToken,
) -> Option<ContentSearchMatch> {
    if needles.is_empty() || cancel.is_cancelled() {
        return None;
    }
    // Hard safety guard: never open OnlineOnly cloud placeholders.
    if cloud_state.is_online_only() || is_online_only_path(path) {
        return None;
    }

    let prepared = PreparedNeedles::new(needles, match_case)?;
    let io_path = to_extended_win32_path(path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    match ext.as_str() {
        "docx" | "xlsx" | "pptx" => search_ooxml(&io_path, &ext, &prepared, cancel),
        "pdf" => catch_unwind(AssertUnwindSafe(|| search_pdf(&io_path, &prepared, cancel)))
            .ok()
            .flatten(),
        _ => search_plain_text(&io_path, &prepared, cancel),
    }
}

// ---------------------------------------------------------------------------
// Multi-Needle Matcher & Context Snippet Builder
// ---------------------------------------------------------------------------

struct PreparedNeedle {
    raw: String,
    lower: String,
    ascii_lower: Option<Vec<u8>>,
}

struct PreparedNeedles {
    items: Vec<PreparedNeedle>,
    match_case: bool,
}

impl PreparedNeedles {
    fn new(needles: &[String], match_case: bool) -> Option<Self> {
        let mut items = Vec::with_capacity(needles.len());
        for raw in needles {
            if raw.is_empty() {
                continue;
            }
            let lower = raw.to_lowercase();
            let ascii_lower = (!match_case && lower.is_ascii()).then(|| lower.as_bytes().to_vec());
            items.push(PreparedNeedle {
                raw: raw.clone(),
                lower,
                ascii_lower,
            });
        }
        (!items.is_empty()).then_some(Self { items, match_case })
    }
}

struct MatchTracker<'a> {
    needles: &'a PreparedNeedles,
    found: Vec<bool>,
    remaining: usize,
    first_hit: Option<ContentSearchMatch>,
}

impl<'a> MatchTracker<'a> {
    fn new(needles: &'a PreparedNeedles) -> Self {
        let count = needles.items.len();
        Self {
            needles,
            found: vec![false; count],
            remaining: count,
            first_hit: None,
        }
    }

    /// Scans `line` (1-based `line_number`). Returns `true` once all needles have matched.
    fn feed_line(&mut self, line_number: usize, line: &str) -> bool {
        if self.remaining == 0 || line.is_empty() {
            return self.remaining == 0;
        }
        let mut cached_lower: Option<String> = None;
        for (idx, ndl) in self.needles.items.iter().enumerate() {
            if self.found[idx] {
                continue;
            }
            let hit_byte = find_needle_pos(line, ndl, self.needles.match_case, &mut cached_lower);
            if let Some((byte_pos, byte_len)) = hit_byte {
                self.found[idx] = true;
                self.remaining -= 1;
                if self.first_hit.is_none() {
                    self.first_hit = Some(ContentSearchMatch {
                        line_number,
                        snippet: build_snippet(line, byte_pos, byte_len),
                    });
                }
                if self.remaining == 0 {
                    return true;
                }
            }
        }
        false
    }

    fn finish(self) -> Option<ContentSearchMatch> {
        (self.remaining == 0).then_some(self.first_hit).flatten()
    }
}

fn find_needle_pos(
    line: &str,
    ndl: &PreparedNeedle,
    match_case: bool,
    cached_lower: &mut Option<String>,
) -> Option<(usize, usize)> {
    if match_case {
        let pos = line.find(&ndl.raw)?;
        return Some((pos, ndl.raw.len()));
    }
    if let Some(ascii) = ndl.ascii_lower.as_deref()
        && line.is_ascii()
    {
        let pos = find_ascii_icase(line.as_bytes(), ascii)?;
        return Some((pos, ascii.len()));
    }
    let lower_line = cached_lower.get_or_insert_with(|| line.to_lowercase());
    let pos = lower_line.find(&ndl.lower)?;
    let raw_pos = map_lower_byte_pos(line, lower_line, pos);
    Some((raw_pos, ndl.raw.len().min(line.len().saturating_sub(raw_pos))))
}

#[inline]
fn find_ascii_icase(hay: &[u8], needle_lower: &[u8]) -> Option<usize> {
    if needle_lower.is_empty() || needle_lower.len() > hay.len() {
        return None;
    }
    let first = needle_lower[0];
    hay.windows(needle_lower.len()).position(|w| {
        w[0].to_ascii_lowercase() == first && w.eq_ignore_ascii_case(needle_lower)
    })
}

fn map_lower_byte_pos(raw: &str, lower: &str, lower_pos: usize) -> usize {
    if raw.len() == lower.len() && raw.is_char_boundary(lower_pos) {
        return lower_pos;
    }
    let char_idx = lower[..lower_pos.min(lower.len())].chars().count();
    raw.char_indices()
        .nth(char_idx)
        .map_or(0, |(byte_idx, _)| byte_idx)
}

fn build_snippet(line: &str, match_byte: usize, match_len: usize) -> String {
    let cleaned: String = line
        .chars()
        .map(|c| if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= MAX_SNIPPET_CHARS {
        return trimmed.to_string();
    }
    let leading_ws = cleaned.len().saturating_sub(cleaned.trim_start().len());
    let approx_byte = match_byte.saturating_sub(leading_ws).min(trimmed.len());
    let match_char = trimmed[..floor_char_boundary(trimmed, approx_byte)]
        .chars()
        .count();
    let match_chars = match_len.clamp(1, MAX_SNIPPET_CHARS / 2);
    let half = MAX_SNIPPET_CHARS.saturating_sub(match_chars) / 2;
    let start = match_char.saturating_sub(half);
    let end = (start + MAX_SNIPPET_CHARS).min(chars.len());
    let start = end.saturating_sub(MAX_SNIPPET_CHARS);

    let mut out = String::with_capacity(MAX_SNIPPET_CHARS + 6);
    if start > 0 {
        out.push('…');
    }
    let body_budget = MAX_SNIPPET_CHARS
        .saturating_sub(usize::from(start > 0))
        .saturating_sub(usize::from(end < chars.len()));
    for &ch in chars[start..].iter().take(body_budget) {
        out.push(ch);
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

// ---------------------------------------------------------------------------
// Plain Text / Code Streaming Search (64 KiB Reusable Buffer, UTF-8 & UTF-16)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum TextEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

fn search_plain_text(
    path: &Path,
    needles: &PreparedNeedles,
    cancel: &CancelToken,
) -> Option<ContentSearchMatch> {
    let mut file = File::open(path).ok()?;
    REUSABLE_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        if buf.len() < TEXT_BUF_BYTES {
            buf.resize(TEXT_BUF_BYTES, 0);
        }
        scan_plain_text_stream(&mut file, &mut buf, needles, cancel)
    })
}

fn scan_plain_text_stream(
    file: &mut File,
    buf: &mut [u8],
    needles: &PreparedNeedles,
    cancel: &CancelToken,
) -> Option<ContentSearchMatch> {
    let first_n = read_chunk(file, buf)?;
    if first_n == 0 {
        return None;
    }

    let (encoding, start_offset) = detect_encoding_and_skip_binary(&buf[..first_n])?;
    let mut tracker = MatchTracker::new(needles);
    let mut line_number = 1usize;
    let mut line_buf = String::with_capacity(512);
    let mut total_read = first_n as u64;

    match encoding {
        TextEncoding::Utf8 => {
            let mut utf8_tail: Vec<u8> = Vec::with_capacity(8);
            if process_utf8_chunk(
                &buf[start_offset..first_n],
                &mut utf8_tail,
                &mut line_buf,
                &mut line_number,
                &mut tracker,
            ) {
                return tracker.finish();
            }
            while total_read < MAX_TEXT_FILE_BYTES && !cancel.is_cancelled() {
                let n = read_chunk(file, buf)?;
                if n == 0 {
                    break;
                }
                total_read += n as u64;
                if process_utf8_chunk(
                    &buf[..n],
                    &mut utf8_tail,
                    &mut line_buf,
                    &mut line_number,
                    &mut tracker,
                ) {
                    return tracker.finish();
                }
            }
            if !utf8_tail.is_empty() {
                line_buf.push_str(&String::from_utf8_lossy(&utf8_tail));
            }
            if !line_buf.is_empty() {
                tracker.feed_line(line_number, &line_buf);
            }
        }
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            let is_be = matches!(encoding, TextEncoding::Utf16Be);
            let mut odd_byte: Option<u8> = None;
            let mut pending_surrogate: Option<u16> = None;
            if process_utf16_chunk(
                &buf[start_offset..first_n],
                is_be,
                &mut odd_byte,
                &mut pending_surrogate,
                &mut line_buf,
                &mut line_number,
                &mut tracker,
            ) {
                return tracker.finish();
            }
            while total_read < MAX_TEXT_FILE_BYTES && !cancel.is_cancelled() {
                let n = read_chunk(file, buf)?;
                if n == 0 {
                    break;
                }
                total_read += n as u64;
                if process_utf16_chunk(
                    &buf[..n],
                    is_be,
                    &mut odd_byte,
                    &mut pending_surrogate,
                    &mut line_buf,
                    &mut line_number,
                    &mut tracker,
                ) {
                    return tracker.finish();
                }
            }
            if !line_buf.is_empty() {
                tracker.feed_line(line_number, &line_buf);
            }
        }
    }

    tracker.finish()
}

fn read_chunk(file: &mut File, buf: &mut [u8]) -> Option<usize> {
    loop {
        match file.read(buf) {
            Ok(n) => return Some(n),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
}

fn detect_encoding_and_skip_binary(head: &[u8]) -> Option<(TextEncoding, usize)> {
    if head.len() >= 2 && head[0] == 0xFF && head[1] == 0xFE {
        return Some((TextEncoding::Utf16Le, 2));
    }
    if head.len() >= 2 && head[0] == 0xFE && head[1] == 0xFF {
        return Some((TextEncoding::Utf16Be, 2));
    }
    let start = if head.len() >= 3 && head[0] == 0xEF && head[1] == 0xBB && head[2] == 0xBF {
        3
    } else {
        0
    };
    let sniff_end = head.len().min(BINARY_SNIFF_BYTES);
    if head[start..sniff_end].contains(&0) {
        return None;
    }
    Some((TextEncoding::Utf8, start))
}

fn process_utf8_chunk(
    chunk: &[u8],
    tail: &mut Vec<u8>,
    line_buf: &mut String,
    line_number: &mut usize,
    tracker: &mut MatchTracker<'_>,
) -> bool {
    let owned;
    let data: &[u8] = if tail.is_empty() {
        chunk
    } else {
        let mut combined = Vec::with_capacity(tail.len() + chunk.len());
        combined.extend_from_slice(tail);
        combined.extend_from_slice(chunk);
        tail.clear();
        owned = combined;
        &owned
    };

    let valid_end = utf8_complete_prefix_len(data);
    if valid_end < data.len() {
        tail.extend_from_slice(&data[valid_end..]);
    }
    let slice = &data[..valid_end];
    let text = String::from_utf8_lossy(slice);
    feed_decoded_text(&text, line_buf, line_number, tracker)
}

fn utf8_complete_prefix_len(bytes: &[u8]) -> usize {
    let len = bytes.len();
    let check_from = len.saturating_sub(3);
    for i in (check_from..len).rev() {
        let b = bytes[i];
        if b < 0x80 {
            return len;
        }
        if (b & 0xC0) != 0x80 {
            let expected = if b >= 0xF0 {
                4
            } else if b >= 0xE0 {
                3
            } else if b >= 0xC0 {
                2
            } else {
                1
            };
            return if len - i < expected { i } else { len };
        }
    }
    len
}

fn process_utf16_chunk(
    chunk: &[u8],
    is_be: bool,
    odd_byte: &mut Option<u8>,
    pending_surrogate: &mut Option<u16>,
    line_buf: &mut String,
    line_number: &mut usize,
    tracker: &mut MatchTracker<'_>,
) -> bool {
    let mut decoded = String::with_capacity(chunk.len() / 2 + 4);
    let mut idx = 0usize;
    if let Some(first) = odd_byte.take()
        && !chunk.is_empty()
    {
        let u = if is_be {
            u16::from_be_bytes([first, chunk[0]])
        } else {
            u16::from_le_bytes([first, chunk[0]])
        };
        push_utf16_unit(u, pending_surrogate, &mut decoded);
        idx = 1;
    }
    while idx + 1 < chunk.len() {
        let u = if is_be {
            u16::from_be_bytes([chunk[idx], chunk[idx + 1]])
        } else {
            u16::from_le_bytes([chunk[idx], chunk[idx + 1]])
        };
        push_utf16_unit(u, pending_surrogate, &mut decoded);
        idx += 2;
    }
    if idx < chunk.len() {
        *odd_byte = Some(chunk[idx]);
    }
    feed_decoded_text(&decoded, line_buf, line_number, tracker)
}

fn push_utf16_unit(unit: u16, pending: &mut Option<u16>, out: &mut String) {
    if let Some(hi) = pending.take() {
        if (0xDC00..=0xDFFF).contains(&unit) {
            let cp = 0x10000 + (((u32::from(hi) - 0xD800) << 10) | (u32::from(unit) - 0xDC00));
            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
            return;
        }
        out.push('\u{FFFD}');
    }
    if (0xD800..=0xDBFF).contains(&unit) {
        *pending = Some(unit);
    } else if (0xDC00..=0xDFFF).contains(&unit) {
        out.push('\u{FFFD}');
    } else {
        out.push(char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}'));
    }
}

fn feed_decoded_text(
    text: &str,
    line_buf: &mut String,
    line_number: &mut usize,
    tracker: &mut MatchTracker<'_>,
) -> bool {
    const MAX_LINE_CAP: usize = 16 * 1024;
    let mut start = 0usize;
    for (idx, _) in text.match_indices('\n') {
        let seg = text[start..idx].trim_end_matches('\r');
        if line_buf.is_empty() {
            if tracker.feed_line(*line_number, seg) {
                return true;
            }
        } else {
            line_buf.push_str(seg);
            if tracker.feed_line(*line_number, line_buf) {
                return true;
            }
            line_buf.clear();
        }
        *line_number += 1;
        start = idx + 1;
    }
    if start < text.len() {
        let tail = &text[start..];
        if line_buf.len() + tail.len() > MAX_LINE_CAP {
            line_buf.push_str(tail);
            if tracker.feed_line(*line_number, line_buf) {
                return true;
            }
            // Keep small overlap so needles straddling a huge minified line still match.
            let keep = floor_char_boundary(line_buf, line_buf.len().saturating_sub(256));
            line_buf.drain(..keep);
        } else {
            line_buf.push_str(tail);
        }
    }
    false
}

// ---------------------------------------------------------------------------
// OOXML (.docx / .xlsx / .pptx) Pure-Rust Streaming Scanner
// ---------------------------------------------------------------------------

fn search_ooxml(
    path: &Path,
    ext: &str,
    needles: &PreparedNeedles,
    cancel: &CancelToken,
) -> Option<ContentSearchMatch> {
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let mut targets: Vec<String> = (0..archive.len())
        .filter_map(|i| archive.by_index_raw(i).ok().map(|e| e.name().to_string()))
        .filter(|name| is_ooxml_target_part(ext, name))
        .collect();
    targets.sort();

    let mut tracker = MatchTracker::new(needles);
    let mut block_line = 1usize;

    for part_name in targets {
        if cancel.is_cancelled() {
            return None;
        }
        let Ok(entry) = archive.by_name(&part_name) else {
            continue;
        };
        let mut raw = Vec::new();
        let Ok(_) = entry
            .take((MAX_DECOMPRESSED_PART_BYTES + 1) as u64)
            .read_to_end(&mut raw)
        else {
            continue;
        };
        if raw.len() > MAX_DECOMPRESSED_PART_BYTES {
            continue;
        }
        let xml = String::from_utf8_lossy(&raw);
        let opts = roxmltree::ParsingOptions {
            allow_dtd: false,
            ..roxmltree::ParsingOptions::default()
        };
        let Ok(doc) = roxmltree::Document::parse_with_options(&xml, opts) else {
            continue;
        };
        if scan_ooxml_document(&doc, ext, &mut block_line, &mut tracker, cancel) {
            return tracker.finish();
        }
    }
    tracker.finish()
}

fn is_ooxml_target_part(ext: &str, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match ext {
        "docx" => {
            lower == "word/document.xml"
                || (lower.starts_with("word/header") && lower.ends_with(".xml"))
                || (lower.starts_with("word/footer") && lower.ends_with(".xml"))
                || lower == "word/footnotes.xml"
                || lower == "word/comments.xml"
        }
        "xlsx" => {
            lower == "xl/sharedstrings.xml"
                || (lower.starts_with("xl/worksheets/sheet") && lower.ends_with(".xml"))
        }
        "pptx" => {
            (lower.starts_with("ppt/slides/slide") && lower.ends_with(".xml"))
                || (lower.starts_with("ppt/notesslides/notesslide") && lower.ends_with(".xml"))
        }
        _ => false,
    }
}

fn scan_ooxml_document(
    doc: &roxmltree::Document<'_>,
    ext: &str,
    block_line: &mut usize,
    tracker: &mut MatchTracker<'_>,
    cancel: &CancelToken,
) -> bool {
    let container_tags: &[&str] = match ext {
        "docx" => &["p"],
        "xlsx" => &["si", "row"],
        "pptx" => &["p"],
        _ => &[],
    };
    let mut block = String::with_capacity(256);
    let mut visited_container = false;

    for node in doc.descendants() {
        if cancel.is_cancelled() {
            return false;
        }
        if node.is_element() && container_tags.contains(&node.tag_name().name()) {
            visited_container = true;
            block.clear();
            for desc in node.descendants() {
                if let Some(txt) = desc.text() {
                    if ext == "xlsx" && !block.is_empty() && node.tag_name().name() == "row" {
                        block.push(' ');
                    }
                    block.push_str(txt);
                }
            }
            if !block.trim().is_empty() {
                if tracker.feed_line(*block_line, &block) {
                    return true;
                }
                *block_line += 1;
            }
        }
    }

    if !visited_container {
        for node in doc.descendants() {
            if let Some(txt) = node.text()
                && !txt.trim().is_empty()
            {
                if tracker.feed_line(*block_line, txt) {
                    return true;
                }
                *block_line += 1;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Pure-Rust PDF Content Stream Scanner (`FlateDecode` + `BT..ET` `Tj`/`TJ`)
// ---------------------------------------------------------------------------

fn search_pdf(
    path: &Path,
    needles: &PreparedNeedles,
    cancel: &CancelToken,
) -> Option<ContentSearchMatch> {
    let deadline = Instant::now() + PDF_SEARCH_TIMEOUT;
    let file = File::open(path).ok()?;
    let mut data = Vec::new();
    file.take((MAX_PDF_FILE_BYTES + 1) as u64)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > MAX_PDF_FILE_BYTES || data.len() < 8 {
        return None;
    }

    let mut tracker = MatchTracker::new(needles);
    let mut block_line = 1usize;
    let mut pos = 0usize;

    while pos < data.len() {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            return None;
        }
        let Some(rel) = find_bytes(&data[pos..], b"stream") else {
            break;
        };
        let kw_pos = pos + rel;
        let Some(stream_start) = advance_after_stream_keyword(&data, kw_pos) else {
            pos = kw_pos + 6;
            continue;
        };
        let Some(end_rel) = find_bytes(&data[stream_start..], b"endstream") else {
            break;
        };
        let mut stream_end = stream_start + end_rel;
        while stream_end > stream_start && matches!(data[stream_end - 1], b'\r' | b'\n') {
            stream_end -= 1;
        }
        pos = stream_start + end_rel + 9;

        let dict_start = kw_pos.saturating_sub(512);
        let dict_slice = &data[dict_start..kw_pos];
        let raw_stream = &data[stream_start..stream_end];

        let is_flate = find_bytes(dict_slice, b"FlateDecode").is_some();
        let decoded_buf;
        let content_bytes: &[u8] = if is_flate {
            let Some(inflated) = inflate_pdf_stream(raw_stream, deadline, cancel) else {
                continue;
            };
            decoded_buf = inflated;
            &decoded_buf
        } else {
            raw_stream
        };

        if scan_pdf_text_operators(content_bytes, &mut block_line, &mut tracker, deadline, cancel) {
            return tracker.finish();
        }
    }

    // Fallback for simple uncompressed PDFs without explicit `stream` blocks.
    if block_line == 1
        && !cancel.is_cancelled()
        && Instant::now() < deadline
        && scan_pdf_text_operators(&data, &mut block_line, &mut tracker, deadline, cancel)
    {
        return tracker.finish();
    }

    tracker.finish()
}

fn advance_after_stream_keyword(data: &[u8], kw_pos: usize) -> Option<usize> {
    if kw_pos > 0 && data[kw_pos - 1].is_ascii_alphanumeric() {
        return None;
    }
    let after = kw_pos + 6;
    if data.get(after) == Some(&b'\r') && data.get(after + 1) == Some(&b'\n') {
        Some(after + 2)
    } else if data.get(after) == Some(&b'\n') || data.get(after) == Some(&b'\r') {
        Some(after + 1)
    } else {
        None
    }
}

fn inflate_pdf_stream(raw: &[u8], deadline: Instant, cancel: &CancelToken) -> Option<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(raw);
    let mut out = Vec::with_capacity(raw.len().min(64 * 1024));
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            return None;
        }
        match decoder.read(&mut chunk) {
            Ok(0) => return Some(out),
            Ok(n) => {
                if out.len() + n > MAX_DECOMPRESSED_PART_BYTES {
                    return None;
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(_) => return None,
        }
    }
}

fn scan_pdf_text_operators(
    bytes: &[u8],
    block_line: &mut usize,
    tracker: &mut MatchTracker<'_>,
    deadline: Instant,
    cancel: &CancelToken,
) -> bool {
    let mut pos = 0usize;
    let mut text_buf = String::with_capacity(256);

    while pos < bytes.len() {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            return false;
        }
        let Some(bt_rel) = find_pdf_keyword(&bytes[pos..], b"BT") else {
            break;
        };
        let bt_start = pos + bt_rel + 2;
        let et_end = find_pdf_keyword(&bytes[bt_start..], b"ET")
            .map_or(bytes.len(), |et_rel| bt_start + et_rel);
        let region = &bytes[bt_start..et_end];
        pos = (et_end + 2).min(bytes.len());

        text_buf.clear();
        extract_pdf_region_strings(region, &mut text_buf);
        if !text_buf.trim().is_empty() {
            if tracker.feed_line(*block_line, &text_buf) {
                return true;
            }
            *block_line += 1;
        }
    }
    false
}

fn extract_pdf_region_strings(region: &[u8], out: &mut String) {
    let mut i = 0usize;
    while i < region.len() {
        match region[i] {
            b'(' => {
                let (decoded, next) = decode_pdf_literal_string(region, i);
                if !decoded.is_empty() {
                    out.push_str(&decoded);
                }
                i = next;
            }
            b'<' if region.get(i + 1) != Some(&b'<') => {
                let (decoded, next) = decode_pdf_hex_string(region, i);
                if !decoded.is_empty() {
                    out.push_str(&decoded);
                }
                i = next;
            }
            b'T' if matches!(region.get(i + 1), Some(b'd' | b'D' | b'*'))
                && !out.is_empty()
                && !out.ends_with(' ') =>
            {
                out.push(' ');
                i += 2;
            }
            _ => i += 1,
        }
    }
}

fn decode_pdf_literal_string(bytes: &[u8], start: usize) -> (String, usize) {
    let mut i = start + 1;
    let mut depth = 1usize;
    let mut raw = Vec::new();
    while i < bytes.len() && depth > 0 {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => {
                i += 1;
                match bytes[i] {
                    b'n' => raw.push(b'\n'),
                    b'r' => raw.push(b'\r'),
                    b't' => raw.push(b'\t'),
                    b'b' => raw.push(0x08),
                    b'f' => raw.push(0x0C),
                    b'(' | b')' | b'\\' => raw.push(bytes[i]),
                    b'\r' => {
                        if bytes.get(i + 1) == Some(&b'\n') {
                            i += 1;
                        }
                    }
                    b'\n' => {}
                    b'0'..=b'7' => {
                        let mut val = u32::from(bytes[i] - b'0');
                        for _ in 0..2 {
                            if let Some(&d @ b'0'..=b'7') = bytes.get(i + 1) {
                                i += 1;
                                val = val * 8 + u32::from(d - b'0');
                            } else {
                                break;
                            }
                        }
                        raw.push((val & 0xFF) as u8);
                    }
                    other => raw.push(other),
                }
                i += 1;
            }
            b'(' => {
                depth += 1;
                raw.push(b'(');
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth > 0 {
                    raw.push(b')');
                }
                i += 1;
            }
            b => {
                raw.push(b);
                i += 1;
            }
        }
    }
    (decode_pdf_bytes(&raw), i)
}

fn decode_pdf_hex_string(bytes: &[u8], start: usize) -> (String, usize) {
    let mut i = start + 1;
    let mut hex = Vec::new();
    while i < bytes.len() && bytes[i] != b'>' {
        let b = bytes[i];
        if b.is_ascii_hexdigit() {
            hex.push(b);
        }
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'>' {
        i += 1;
    }
    let mut raw = Vec::with_capacity(hex.len().div_ceil(2));
    let mut j = 0usize;
    while j < hex.len() {
        let hi = hex_nibble(hex[j]);
        let lo = hex.get(j + 1).copied().map_or(0, hex_nibble);
        raw.push((hi << 4) | lo);
        j += 2;
    }
    (decode_pdf_bytes(&raw), i)
}

fn decode_pdf_bytes(raw: &[u8]) -> String {
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let mut units = Vec::with_capacity((raw.len() - 2) / 2);
        let mut i = 2usize;
        while i + 1 < raw.len() {
            units.push(u16::from_be_bytes([raw[i], raw[i + 1]]));
            i += 2;
        }
        return String::from_utf16_lossy(&units);
    }
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }
    raw.iter().map(|&b| char::from(b)).collect()
}

#[inline]
fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn find_pdf_keyword(haystack: &[u8], kw: &[u8]) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(rel) = find_bytes(&haystack[offset..], kw) {
        let pos = offset + rel;
        let before_ok = pos == 0 || is_pdf_delim(haystack[pos - 1]);
        let after = pos + kw.len();
        let after_ok = after >= haystack.len() || is_pdf_delim(haystack[after]);
        if before_ok && after_ok {
            return Some(pos);
        }
        offset = pos + 1;
    }
    None
}

#[inline]
fn is_pdf_delim(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'/' | b'%')
}
