//! Pure-Rust vector SVG sanitizer, EXIF/image-dimension parser, camera RAW / PSD / AI embedded
//! JPEG preview extractor, and bounded 64 KiB Hex + ASCII dump formatter (`QL-P1-04`, `QL-P2-02`,
//! `QL-P2-03`).

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use roxmltree::{Document, Node, ParsingOptions};

use crate::model::path_ext::to_extended_win32_path;
use crate::model::{ExifPhotoMeta, HexLine, HexPreviewData, SvgPreviewData};
use crate::win_shell::cloud::is_online_only_path;

/// Maximum SVG file size permitted for safe Quick Look sanitization (4 MiB).
pub const MAX_SVG_BYTES: usize = 4 * 1024 * 1024;
/// Maximum XML node count permitted for safe Quick Look SVG sanitization.
pub const MAX_SVG_NODES: usize = 20_000;
/// Maximum bytes rendered in a single read-only Hex + ASCII preview chunk (64 KiB).
pub const MAX_HEX_PREVIEW_BYTES: usize = 64 * 1024;

const MAX_EXIF_PROBE_BYTES: usize = 256 * 1024;
const MAX_RAW_SCAN_BYTES: usize = 16 * 1024 * 1024;

/// Returns `true` when `ext` (lowercase, no leading dot) is a camera RAW or design format that
/// carries an embedded preview JPEG.
#[must_use]
pub fn is_raw_or_design_ext(ext: &str) -> bool {
    matches!(
        ext,
        "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "rw2" | "pef" | "srw" | "psd"
            | "ai"
    )
}

// ---------------------------------------------------------------------------
// Safe SVG Sanitizer (`QL-P1-04`)
// ---------------------------------------------------------------------------

/// Loads and sanitizes an `.svg` file from disk, refusing `OnlineOnly` cloud placeholders.
pub fn load_and_sanitize_svg(path: &Path) -> io::Result<SvgPreviewData> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before previewing SVG",
        ));
    }
    let meta = fs::metadata(&io_path)?;
    if meta.len() as usize > MAX_SVG_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "SVG exceeds 4 MiB limit"));
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    File::open(&io_path)?.take((MAX_SVG_BYTES + 1) as u64).read_to_end(&mut buf)?;
    load_and_sanitize_svg_bytes(&buf)
}

/// Validates and sanitizes SVG bytes by rejecting DTDs, oversized inputs, excessive node counts,
/// `<script>` / active elements, `on*` event attributes, and external URLs (`http://`, `https://`,
/// `file://`, `\\`, `//`, `javascript:`) in `href`/`xlink:href`/`src`/`style` attributes.
pub fn load_and_sanitize_svg_bytes(bytes: &[u8]) -> io::Result<SvgPreviewData> {
    if bytes.is_empty() || bytes.len() > MAX_SVG_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "SVG byte length out of bounds"));
    }
    let raw = std::str::from_utf8(bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid UTF-8 SVG: {e}")))?;
    let opts = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_SVG_NODES as u32,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(raw, opts)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid SVG XML: {e}")))?;
    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("svg") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "SVG root must be <svg>"));
    }
    let node_count = doc.descendants().count();
    if node_count > MAX_SVG_NODES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "SVG node count exceeded"));
    }
    let (width, height) = extract_svg_dimensions(root);
    let mut sanitized_svg = String::with_capacity(raw.len().min(MAX_SVG_BYTES));
    serialize_sanitized_svg_node(root, &mut sanitized_svg, 0);
    let byte_len = sanitized_svg.len();
    Ok(SvgPreviewData { width, height, sanitized_svg, byte_len, node_count })
}

fn extract_svg_dimensions(root: Node<'_, '_>) -> (u32, u32) {
    let w = root.attribute("width").and_then(parse_svg_length);
    let h = root.attribute("height").and_then(parse_svg_length);
    if let (Some(w), Some(h)) = (w, h) {
        return (w.clamp(1, 16_384), h.clamp(1, 16_384));
    }
    if let Some(vb) = root.attribute("viewBox") {
        let nums: Vec<f32> = vb
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter_map(|s| (!s.is_empty()).then(|| s.parse::<f32>().ok()).flatten())
            .collect();
        if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
            return (
                (nums[2].round() as u32).clamp(1, 16_384),
                (nums[3].round() as u32).clamp(1, 16_384),
            );
        }
    }
    (w.unwrap_or(512).clamp(1, 16_384), h.unwrap_or(512).clamp(1, 16_384))
}

fn parse_svg_length(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.ends_with('%') { return None; }
    let num: String = trimmed.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let val = num.parse::<f32>().ok()?;
    (val.is_finite() && val > 0.0).then(|| val.round() as u32)
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn strip_ctrl_and_ws(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect()
}

fn is_valid_local_fragment_id(target: &str) -> bool {
    let Some(id) = target.strip_prefix('#') else {
        return false;
    };
    !id.is_empty()
        && id.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
        })
}

fn is_unsafe_svg_url(value: &str) -> bool {
    let norm = strip_ctrl_and_ws(value);
    if norm.is_empty() {
        return false;
    }
    !is_valid_local_fragment_id(&norm)
}

fn contains_unsafe_url_func(value: &str) -> bool {
    let lower = strip_ctrl_and_ws(value).to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(pos) = rest.find("url(") {
        let after = &rest[pos + 4..];
        let Some(close) = after.find(')') else {
            return true;
        };
        let inner = after[..close]
            .trim_matches('"')
            .trim_matches('\'');
        if !is_valid_local_fragment_id(inner) {
            return true;
        }
        rest = &after[close + 1..];
    }
    false
}

fn is_unsafe_svg_style(value: &str) -> bool {
    if contains_unsafe_url_func(value) {
        return true;
    }
    let lower = strip_ctrl_and_ws(value).to_ascii_lowercase();
    ["http:", "https:", "file:", "ftp:", "javascript:", "vbscript:", "data:", "@import", "expression(", "\\\\", "//"]
        .iter()
        .any(|p| lower.contains(p))
}

fn serialize_sanitized_svg_node(node: Node<'_, '_>, out: &mut String, depth: usize) {
    if depth > 128 { return; }
    if node.is_text() {
        if let Some(txt) = node.text() { write_xml_escaped(out, txt); }
        return;
    }
    if !node.is_element() { return; }
    let tag = node.tag_name().name();
    if [
        "script",
        "style",
        "foreignObject",
        "iframe",
        "object",
        "embed",
        "handler",
        "animate",
        "set",
        "animateTransform",
        "animateMotion",
        "animateColor",
        "feImage",
    ]
    .iter()
    .any(|f| tag.eq_ignore_ascii_case(f))
    {
        return;
    }

    out.push('<');
    out.push_str(tag);
    if depth == 0 && !node.attributes().any(|a| a.name() == "xmlns") {
        out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
    }
    for attr in node.attributes() {
        let (name, val) = (attr.name(), attr.value());
        let is_url = ["href", "src", "action", "formaction"]
            .iter()
            .any(|u| name.eq_ignore_ascii_case(u));
        if starts_with_ascii_ci(name, "on")
            || (is_url && is_unsafe_svg_url(val))
            || contains_unsafe_url_func(val)
            || (name.eq_ignore_ascii_case("style") && is_unsafe_svg_style(val))
        {
            continue;
        }
        out.push(' ');
        if attr.namespace() == Some("http://www.w3.org/1999/xlink") { out.push_str("xlink:"); }
        out.push_str(name);
        out.push_str("=\"");
        write_xml_escaped(out, val);
        out.push('"');
    }
    if !node.has_children() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    for child in node.children() { serialize_sanitized_svg_node(child, out, depth + 1); }
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

fn write_xml_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

// ---------------------------------------------------------------------------
// Image Dimension Probe & EXIF Parser (`QL-P1-04`, `QL-P2-02`)
// ---------------------------------------------------------------------------

/// Lightweight header-only dimension probe for PNG, GIF, BMP, WebP, and JPEG files on disk.
/// Refuses `OnlineOnly` cloud placeholders before opening any handle.
#[must_use]
pub fn probe_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return None;
    }
    let mut file = File::open(&io_path).ok()?;
    let mut head = [0u8; 40];
    let n = file.read(&mut head).ok()?;
    if n >= 4 && head[0] == 0xFF && head[1] == 0xD8 {
        let mut buf = vec![0u8; 64 * 1024];
        buf[..n].copy_from_slice(&head[..n]);
        let extra = file.read(&mut buf[n..]).unwrap_or(0);
        return probe_image_dimensions_bytes(&buf[..n + extra]);
    }
    probe_image_dimensions_bytes(&head[..n])
}

/// Lightweight header-only dimension probe for PNG, GIF, BMP, WebP, and JPEG byte slices.
#[must_use]
pub fn probe_image_dimensions_bytes(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() >= 24 && b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((read_u32(b, 16, false)?, read_u32(b, 20, false)?));
    }
    if b.len() >= 10 && (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) {
        return Some((u32::from(read_u16(b, 6, true)?), u32::from(read_u16(b, 8, true)?)));
    }
    if b.len() >= 26 && b.starts_with(b"BM") {
        let w = i32::from_le_bytes([b[18], b[19], b[20], b[21]]).unsigned_abs();
        let h = i32::from_le_bytes([b[22], b[23], b[24], b[25]]).unsigned_abs();
        return Some((w, h));
    }
    if b.len() >= 30 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        return probe_webp_dimensions(b);
    }
    if b.len() >= 4 && b[0] == 0xFF && b[1] == 0xD8 {
        return probe_jpeg_dimensions(b);
    }
    None
}

fn probe_webp_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    match &b[12..16] {
        b"VP8X" if b.len() >= 30 => Some((
            1 + (u32::from(b[24]) | (u32::from(b[25]) << 8) | (u32::from(b[26]) << 16)),
            1 + (u32::from(b[27]) | (u32::from(b[28]) << 8) | (u32::from(b[29]) << 16)),
        )),
        b"VP8L" if b.len() >= 25 && b[20] == 0x2F => {
            let bits = read_u32(b, 21, true)?;
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8 " if b.len() >= 30 && b[23] == 0x9D && b[24] == 0x01 && b[25] == 0x2A => Some((
            u32::from(read_u16(b, 26, true)? & 0x3FFF),
            u32::from(read_u16(b, 28, true)? & 0x3FFF),
        )),
        _ => None,
    }
}

fn probe_jpeg_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = b[i + 1];
        if matches!(marker, 0xC0..=0xC2) {
            return Some((u32::from(read_u16(b, i + 7, false)?), u32::from(read_u16(b, i + 5, false)?)));
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let seg_len = usize::from(read_u16(b, i + 2, false)?);
        if seg_len < 2 {
            break;
        }
        i += 2 + seg_len;
    }
    None
}

/// Parses EXIF camera metadata and image dimensions from a local image/RAW file without hydrating
/// `OnlineOnly` cloud placeholders.
#[must_use]
pub fn parse_exif_meta_from_path(path: &Path) -> Option<ExifPhotoMeta> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return None;
    }
    let mut buf = Vec::with_capacity(64 * 1024);
    File::open(&io_path).ok()?.take(MAX_EXIF_PROBE_BYTES as u64).read_to_end(&mut buf).ok()?;
    parse_exif_meta_from_bytes(&buf)
}

/// Pure-Rust EXIF / TIFF / JPEG / PNG / GIF / BMP / WebP metadata parser (`QL-P1-04`, `QL-P2-02`).
#[must_use]
pub fn parse_exif_meta_from_bytes(bytes: &[u8]) -> Option<ExifPhotoMeta> {
    let mut meta = ExifPhotoMeta { orientation: 1, ..ExifPhotoMeta::default() };
    let mut found = false;
    if let Some((w, h)) = probe_image_dimensions_bytes(bytes) {
        meta.width = w;
        meta.height = h;
        found = true;
    }
    if let Some(tiff) = locate_tiff_payload(bytes)
        && parse_tiff_exif(tiff, &mut meta)
    {
        found = true;
    }
    found.then_some(meta)
}

fn locate_tiff_payload(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() >= 8 && (&bytes[0..4] == b"II*\0" || &bytes[0..4] == b"MM\0*") {
        return Some(bytes);
    }
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let seg_len = usize::from(read_u16(bytes, i + 2, false)?);
        if seg_len < 2 || i + 2 + seg_len > bytes.len() {
            break;
        }
        if marker == 0xE1
            && let Some(tiff) = bytes[i + 4..i + 2 + seg_len].strip_prefix(b"Exif\0\0")
        {
            return Some(tiff);
        }
        i += 2 + seg_len;
    }
    None
}

fn parse_tiff_exif(tiff: &[u8], meta: &mut ExifPhotoMeta) -> bool {
    let Some(le) = tiff.get(0..2).and_then(|b| match b {
        b"II" => Some(true),
        b"MM" => Some(false),
        _ => None,
    }) else {
        return false;
    };
    if read_u16(tiff, 2, le) != Some(42) {
        return false;
    }
    let Some(ifd0_off) = read_u32(tiff, 4, le).map(|v| v as usize) else { return false };
    let mut exif_ifd_off = None;
    let p0 = parse_ifd_entries(tiff, ifd0_off, le, meta, &mut exif_ifd_off);
    let p1 = exif_ifd_off.is_some_and(|off| parse_ifd_entries(tiff, off, le, meta, &mut None));
    p0 || p1
}

fn parse_ifd_entries(
    tiff: &[u8],
    ifd_off: usize,
    le: bool,
    meta: &mut ExifPhotoMeta,
    exif_ifd_off: &mut Option<usize>,
) -> bool {
    let Some(count) = read_u16(tiff, ifd_off, le).map(usize::from) else { return false };
    let mut parsed = false;
    for idx in 0..count.min(256) {
        let off = ifd_off + 2 + idx * 12;
        if off + 12 > tiff.len() {
            break;
        }
        let (Some(tag), Some(typ), Some(num)) = (
            read_u16(tiff, off, le),
            read_u16(tiff, off + 2, le),
            read_u32(tiff, off + 4, le).map(|v| v as usize),
        ) else {
            break;
        };
        parsed |= apply_exif_tag(tiff, off, tag, typ, num, le, meta, exif_ifd_off);
    }
    parsed
}

#[allow(clippy::too_many_arguments)]
fn apply_exif_tag(
    tiff: &[u8],
    off: usize,
    tag: u16,
    typ: u16,
    num: usize,
    le: bool,
    meta: &mut ExifPhotoMeta,
    exif_ifd_off: &mut Option<usize>,
) -> bool {
    match tag {
        0x0100 | 0xA002 if meta.width == 0 => read_ifd_uint(tiff, off, typ, le).map(|v| meta.width = v).is_some(),
        0x0101 | 0xA003 if meta.height == 0 => read_ifd_uint(tiff, off, typ, le).map(|v| meta.height = v).is_some(),
        0x0112 => read_ifd_uint(tiff, off, typ, le).map(|v| meta.orientation = (v as u16).clamp(1, 8)).is_some(),
        0x010F => read_ifd_ascii(tiff, off, typ, num, le).map(|s| meta.camera_make = Some(s)).is_some(),
        0x0110 => read_ifd_ascii(tiff, off, typ, num, le).map(|s| meta.camera_model = Some(s)).is_some(),
        0x8769 => {
            if let Some(sub) = read_ifd_uint(tiff, off, typ, le) {
                *exif_ifd_off = Some(sub as usize);
            }
            false
        }
        0x9003 => read_ifd_ascii(tiff, off, typ, num, le)
            .and_then(|s| parse_exif_datetime_unix(&s))
            .map(|ts| meta.date_taken_unix_secs = Some(ts))
            .is_some(),
        0x829A => read_ifd_rational(tiff, off, typ, le)
            .and_then(|(n, d)| format_exposure_time(n, d))
            .map(|s| meta.exposure_time = Some(s))
            .is_some(),
        0x829D => read_ifd_rational(tiff, off, typ, le)
            .filter(|&(_, d)| d > 0)
            .map(|(n, d)| meta.f_number = Some(format!("f/{:.1}", f64::from(n) / f64::from(d))))
            .is_some(),
        0x8827 => read_ifd_uint(tiff, off, typ, le).map(|iso| meta.iso = Some(iso)).is_some(),
        0x920A => read_ifd_rational(tiff, off, typ, le)
            .filter(|&(_, d)| d > 0)
            .map(|(n, d)| {
                let mm = f64::from(n) / f64::from(d);
                meta.focal_length = Some(if mm.fract().abs() < 0.05 {
                    format!("{}mm", mm.round() as u32)
                } else {
                    format!("{mm:.1}mm")
                });
            })
            .is_some(),
        0xA434 => read_ifd_ascii(tiff, off, typ, num, le).map(|s| meta.lens = Some(s)).is_some(),
        _ => false,
    }
}

fn read_u16(buf: &[u8], off: usize, le: bool) -> Option<u16> {
    let s = buf.get(off..off + 2)?;
    Some(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
}

fn read_u32(buf: &[u8], off: usize, le: bool) -> Option<u32> {
    let s = buf.get(off..off + 4)?;
    let arr = [s[0], s[1], s[2], s[3]];
    Some(if le { u32::from_le_bytes(arr) } else { u32::from_be_bytes(arr) })
}

fn read_ifd_uint(tiff: &[u8], off: usize, typ: u16, le: bool) -> Option<u32> {
    match typ {
        3 => read_u16(tiff, off + 8, le).map(u32::from),
        4 => read_u32(tiff, off + 8, le),
        _ => None,
    }
}

fn read_ifd_rational(tiff: &[u8], off: usize, typ: u16, le: bool) -> Option<(u32, u32)> {
    let ptr = matches!(typ, 5 | 10).then(|| read_u32(tiff, off + 8, le))?? as usize;
    Some((read_u32(tiff, ptr, le)?, read_u32(tiff, ptr + 4, le)?))
}

fn read_ifd_ascii(tiff: &[u8], off: usize, typ: u16, count: usize, le: bool) -> Option<String> {
    if typ != 2 || count == 0 || count > 256 { return None; }
    let slice = if count <= 4 {
        tiff.get(off + 8..off + 8 + count)?
    } else {
        let ptr = read_u32(tiff, off + 8, le)? as usize;
        tiff.get(ptr..ptr + count)?
    };
    let text = String::from_utf8_lossy(slice).trim_end_matches('\0').trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn format_exposure_time(num: u32, den: u32) -> Option<String> {
    if num == 0 || den == 0 { return None; }
    if num < den {
        Some(format!("1/{}s", (f64::from(den) / f64::from(num)).round().max(1.0) as u32))
    } else {
        let secs = f64::from(num) / f64::from(den);
        Some(if secs.fract().abs() < 0.05 { format!("{}s", secs.round() as u32) } else { format!("{secs:.1}s") })
    }
}

fn parse_exif_datetime_unix(raw: &str) -> Option<i64> {
    let (date_part, time_part) = raw.trim().split_once(' ')?;
    let (mut d, mut t) = (date_part.split(':'), time_part.split(':'));
    let (year, month, day): (i64, i64, i64) =
        (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    let (hour, minute, second): (i64, i64, i64) =
        (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=60).contains(&second)
    {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month + if month > 2 { -3 } else { 9 };
    let days = era * 146_097 + (yoe * 365 + yoe / 4 - yoe / 100 + (153 * m + 2) / 5 + day - 1) - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

// ---------------------------------------------------------------------------
// RAW / PSD / AI Embedded JPEG Preview Extraction (`QL-P1-04`)
// ---------------------------------------------------------------------------

/// Extracts an embedded JPEG preview and optional EXIF metadata from a camera RAW / PSD / AI file
/// on disk (reading at most the first 16 MiB and refusing `OnlineOnly` cloud placeholders).
pub fn load_raw_or_design_preview(
    path: &Path,
    ext: &str,
) -> io::Result<Option<(Vec<u8>, Option<ExifPhotoMeta>)>> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before previewing RAW/design file",
        ));
    }
    let mut buf = Vec::new();
    File::open(&io_path)?.take(MAX_RAW_SCAN_BYTES as u64).read_to_end(&mut buf)?;
    Ok(extract_raw_or_design_preview_bytes(ext, &buf))
}

/// Extracts an embedded JPEG preview and EXIF metadata directly from bounded in-memory RAW / PSD /
/// AI bytes (first 16 MiB).
#[must_use]
pub fn extract_raw_or_design_preview_bytes(
    ext: &str,
    bytes: &[u8],
) -> Option<(Vec<u8>, Option<ExifPhotoMeta>)> {
    let window = &bytes[..bytes.len().min(MAX_RAW_SCAN_BYTES)];
    let (jpeg, mut exif) = match ext.to_ascii_lowercase().as_str() {
        "psd" => extract_psd_thumbnail(window)?,
        "cr3" => {
            let jpeg = extract_cr3_preview_box(window).or_else(|| find_largest_embedded_jpeg(window))?;
            let exif = parse_exif_meta_from_bytes(&jpeg);
            (jpeg, exif)
        }
        _ => {
            let outer = parse_exif_meta_from_bytes(window);
            let jpeg = extract_tiff_ifd_jpeg(window).or_else(|| find_largest_embedded_jpeg(window))?;
            let exif = outer.or_else(|| parse_exif_meta_from_bytes(&jpeg));
            (jpeg, exif)
        }
    };
    if let Some((w, h)) = probe_image_dimensions_bytes(&jpeg) {
        match &mut exif {
            Some(meta) if meta.width == 0 || meta.height == 0 => {
                meta.width = w;
                meta.height = h;
            }
            None => exif = Some(ExifPhotoMeta { width: w, height: h, orientation: 1, ..ExifPhotoMeta::default() }),
            _ => {}
        }
    }
    Some((jpeg, exif))
}

fn extract_psd_thumbnail(bytes: &[u8]) -> Option<(Vec<u8>, Option<ExifPhotoMeta>)> {
    if bytes.len() < 34 || &bytes[0..4] != b"8BPS" {
        return None;
    }
    let (height, width) = (read_u32(bytes, 14, false)?, read_u32(bytes, 18, false)?);
    let res_len_off = 30usize.checked_add(read_u32(bytes, 26, false)? as usize)?;
    let res_start = res_len_off + 4;
    let res_end = res_start.saturating_add(read_u32(bytes, res_len_off, false)? as usize).min(bytes.len());

    let (mut pos, mut best_jpeg) = (res_start, None);
    while pos + 12 <= res_end && &bytes[pos..pos + 4] == b"8BIM" {
        let res_id = read_u16(bytes, pos + 4, false)?;
        let size_off = pos + 6 + ((1 + usize::from(bytes[pos + 6]) + 1) & !1);
        let Some(data_size) = read_u32(bytes, size_off, false).map(|v| v as usize) else { break };
        let data_start = size_off + 4;
        let data_end = data_start.saturating_add(data_size).min(res_end);
        if (res_id == 0x040C || res_id == 0x0409) && data_end.saturating_sub(data_start) > 32 {
            let thumb = &bytes[data_start + 28..data_end];
            if thumb.starts_with(&[0xFF, 0xD8, 0xFF]) {
                best_jpeg = Some(thumb.to_vec());
                if res_id == 0x040C {
                    break;
                }
            }
        }
        pos = data_start.saturating_add((data_size + 1) & !1);
    }
    let jpeg = best_jpeg.or_else(|| find_largest_embedded_jpeg(bytes))?;
    Some((jpeg, Some(ExifPhotoMeta { width, height, orientation: 1, ..ExifPhotoMeta::default() })))
}

fn extract_cr3_preview_box(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    while pos + 8 <= bytes.len() {
        let size = read_u32(bytes, pos, false)? as usize;
        let box_len = if size == 0 { bytes.len() - pos } else if size >= 8 { size.min(bytes.len() - pos) } else { break };
        let fourcc = &bytes[pos + 4..pos + 8];
        if (fourcc == b"PRVW" || fourcc == b"THMB") && box_len > 28
            && let Some(jpeg) = find_largest_embedded_jpeg(&bytes[pos + 8..pos + box_len])
        {
            return Some(jpeg);
        }
        pos += box_len;
    }
    None
}

fn extract_tiff_ifd_jpeg(tiff: &[u8]) -> Option<Vec<u8>> {
    let le = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    if read_u16(tiff, 2, le) != Some(42) {
        return None;
    }
    let (mut best, mut ifd_off) = (None::<&[u8]>, read_u32(tiff, 4, le)? as usize);
    for _ in 0..8 {
        if ifd_off == 0 || ifd_off + 2 > tiff.len() {
            break;
        }
        let Some(count) = read_u16(tiff, ifd_off, le).map(usize::from) else { break };
        let (mut jpeg_off, mut jpeg_len) = (None, None);
        for idx in 0..count.min(256) {
            let e = ifd_off + 2 + idx * 12;
            if e + 12 > tiff.len() {
                break;
            }
            let (tag, typ) = (read_u16(tiff, e, le).unwrap_or(0), read_u16(tiff, e + 2, le).unwrap_or(0));
            if tag == 0x0201 {
                jpeg_off = read_ifd_uint(tiff, e, typ, le).map(|v| v as usize);
            } else if tag == 0x0202 {
                jpeg_len = read_ifd_uint(tiff, e, typ, le).map(|v| v as usize);
            }
        }
        if let (Some(off), Some(len)) = (jpeg_off, jpeg_len)
            && len >= 32
            && let Some(slice) = tiff.get(off..off.saturating_add(len))
            && slice.starts_with(&[0xFF, 0xD8, 0xFF])
            && best.is_none_or(|prev| slice.len() > prev.len())
        {
            best = Some(slice);
        }
        ifd_off = read_u32(tiff, ifd_off + 2 + count * 12, le).unwrap_or(0) as usize;
    }
    best.map(ToOwned::to_owned)
}

fn find_largest_embedded_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let (mut best, mut i) = (None::<&[u8]>, 0usize);
    while i + 3 < bytes.len() {
        if bytes[i] == 0xFF && bytes[i + 1] == 0xD8 && bytes[i + 2] == 0xFF
            && let Some(end) = locate_jpeg_end(bytes, i)
        {
            let cand = &bytes[i..end];
            if cand.len() >= 16 && best.is_none_or(|prev| cand.len() > prev.len()) {
                best = Some(cand);
            }
            i = end;
            continue;
        }
        i += 1;
    }
    best.map(ToOwned::to_owned)
}

fn locate_jpeg_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 2;
    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF { i += 1; continue; }
        match bytes[i + 1] {
            0xD9 => return Some(i + 2),
            0xDA => {
                let mut j = i + 2;
                while j + 1 < bytes.len() {
                    if bytes[j] == 0xFF && bytes[j + 1] == 0xD9 { return Some(j + 2); }
                    j += 1;
                }
                return None;
            }
            0x00 | 0xD0..=0xD8 => i += 2,
            _ => {
                let seg_len = usize::from(read_u16(bytes, i + 2, false)?);
                if seg_len < 2 { return None; }
                i += 2 + seg_len;
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Bounded 64 KiB Read-Only Hex + ASCII Preview (`QL-P2-03`)
// ---------------------------------------------------------------------------

/// Formats up to `MAX_HEX_PREVIEW_BYTES` (64 KiB) of binary bytes into 16-byte Hex + ASCII rows.
#[must_use]
pub fn format_hex_bytes(bytes: &[u8], base_offset: u64, total_bytes: u64) -> HexPreviewData {
    let capped_len = bytes.len().min(MAX_HEX_PREVIEW_BYTES);
    let mut lines = Vec::with_capacity(capped_len.div_ceil(16));
    for (row_idx, chunk) in bytes[..capped_len].chunks(16).enumerate() {
        let mut hex_bytes = String::with_capacity(48);
        let mut ascii = String::with_capacity(chunk.len());
        for (i, &b) in chunk.iter().enumerate() {
            if i > 0 {
                hex_bytes.push(' ');
            }
            let _ = write!(hex_bytes, "{b:02X}");
            ascii.push(if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' });
        }
        lines.push(HexLine { offset: base_offset.saturating_add((row_idx * 16) as u64), hex_bytes, ascii });
    }
    let truncated =
        base_offset.saturating_add(capped_len as u64) < total_bytes || bytes.len() > MAX_HEX_PREVIEW_BYTES;
    HexPreviewData { total_bytes, offset: base_offset, lines, truncated }
}

/// Loads a bounded read-only Hex + ASCII preview chunk from a local file starting at `offset`
/// (capped to `MAX_HEX_PREVIEW_BYTES` = 64 KiB), refusing `OnlineOnly` cloud placeholders.
pub fn load_hex_preview(path: &Path, offset: u64, max_bytes: usize) -> io::Result<HexPreviewData> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before hex preview",
        ));
    }
    let mut file = File::open(&io_path)?;
    let total_bytes = file.metadata()?.len();
    let clamped_offset = offset.min(total_bytes);
    file.seek(SeekFrom::Start(clamped_offset))?;
    let read_cap = if max_bytes == 0 { MAX_HEX_PREVIEW_BYTES } else { max_bytes.min(MAX_HEX_PREVIEW_BYTES) };
    let mut buf = Vec::with_capacity(read_cap.min((total_bytes - clamped_offset) as usize));
    file.by_ref().take(read_cap as u64).read_to_end(&mut buf)?;
    Ok(format_hex_bytes(&buf, clamped_offset, total_bytes))
}
