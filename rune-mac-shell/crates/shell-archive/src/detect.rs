//! Magic-byte and filename-extension archive format detection.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use crate::model::ArchiveFormat;

const HEADER_PROBE_LEN: usize = 512;
const USTAR_OFFSET: usize = 257;

/// Detects an archive or single-stream format from leading file header bytes.
#[must_use]
pub fn detect_format_from_bytes(header: &[u8]) -> Option<ArchiveFormat> {
    if header.len() >= 4
        && (&header[..4] == b"PK\x03\x04"
            || &header[..4] == b"PK\x05\x06"
            || &header[..4] == b"PK\x07\x08")
    {
        return Some(ArchiveFormat::Zip);
    }
    if header.len() >= 6 && &header[..6] == b"7z\xBC\xAF\x27\x1C" {
        return Some(ArchiveFormat::SevenZ);
    }
    if (header.len() >= 8 && &header[..8] == b"Rar!\x1A\x07\x01\x00")
        || (header.len() >= 7 && &header[..7] == b"Rar!\x1A\x07\x00")
    {
        return Some(ArchiveFormat::Rar);
    }
    if header.len() >= 6 && &header[..6] == b"\xFD7zXZ\x00" {
        return Some(ArchiveFormat::Xz);
    }
    if header.len() >= 4 && &header[..4] == b"\x28\xB5\x2F\xFD" {
        return Some(ArchiveFormat::Zstd);
    }
    if header.len() >= 3 && &header[..3] == b"BZh" && header.get(3).is_none_or(|b| (b'1'..=b'9').contains(b)) {
        return Some(ArchiveFormat::Bzip2);
    }
    if header.len() >= 2 && &header[..2] == b"\x1F\x8B" {
        return Some(ArchiveFormat::Gzip);
    }
    if is_ustar_header(header) {
        return Some(ArchiveFormat::Tar);
    }
    None
}

/// Detects an archive format purely from the file path's extension(s), including split volumes.
#[must_use]
pub fn detect_format_from_path(path: &Path) -> Option<ArchiveFormat> {
    let lower = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    let normalized = strip_split_volume_suffix(&lower);
    detect_from_normalized_name(normalized)
}

/// Detects archive format preferring magic bytes on disk and falling back to extension analysis.
///
/// Compressed streams (`Gzip`/`Xz`/`Zstd`/`Bzip2`) are refined to `Tar*` when either the extension
/// indicates a tar compound archive or the decompressed header contains a `ustar` signature.
///
/// ZIP-based document and package formats (such as `.pptx`, `.docx`, `.xlsx`, `.odt`, etc.) are
/// intentionally excluded from magic-byte ZIP detection so double-clicking them opens their
/// native Windows application instead of treating them as archive folders.
#[must_use]
pub fn detect_archive_format(path: &Path) -> Option<ArchiveFormat> {
    let ext_hint = detect_format_from_path(path);
    if let Some(magic) = probe_magic_on_disk(path) {
        if ext_hint.is_none()
            && magic == ArchiveFormat::Zip
            && is_non_archive_zip_container(path)
        {
            return None;
        }
        return Some(refine_compressed_stream(path, magic, ext_hint));
    }
    ext_hint
}

/// Returns `true` when `path` is recognized as a supported archive or compressed stream.
#[must_use]
pub fn is_supported_archive(path: &Path) -> bool {
    detect_archive_format(path).is_some()
}

/// Strips archive and split-volume suffixes to produce a clean folder/output stem.
///
/// Examples: `project.tar.gz` -> `project`, `backup.7z.001` -> `backup`, `data.part01.rar` -> `data`.
#[must_use]
pub fn strip_archive_stem(path: &Path) -> String {
    let Some(raw_name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return "archive".to_string();
    };
    let lower = raw_name.to_ascii_lowercase();
    let without_split_len = strip_split_volume_suffix(&lower).len();
    let mut name = raw_name[..without_split_len].to_string();
    let mut lower_cur = name.to_ascii_lowercase();

    // Handle `.part1.rar` where split suffix removed `.part1` only if needed; check compound endings.
    if let Some(base_len) = strip_part_rar_len(&lower) {
        name = raw_name[..base_len].to_string();
        lower_cur = name.to_ascii_lowercase();
    } else if is_z_split_zip(&lower)
        && let Some(dot) = lower.rfind('.')
    {
        name = raw_name[..dot].to_string();
        lower_cur = name.to_ascii_lowercase();
    }

    const DOUBLE_SUFFIXES: [&str; 4] = [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2"];
    for suffix in DOUBLE_SUFFIXES {
        if lower_cur.ends_with(suffix) {
            let trimmed = name[..name.len() - suffix.len()].trim();
            return non_empty_stem(trimmed);
        }
    }

    const SINGLE_SUFFIXES: [&str; 20] = [
        ".tgz", ".txz", ".tzst", ".tbz2", ".zip", ".zipx", ".cbz", ".jar", ".apk", ".epub", ".whl",
        ".7z", ".cb7", ".rar", ".cbr", ".tar", ".gz", ".xz", ".zst", ".bz2",
    ];
    for suffix in SINGLE_SUFFIXES {
        if lower_cur.ends_with(suffix) {
            let trimmed = name[..name.len() - suffix.len()].trim();
            return non_empty_stem(trimmed);
        }
    }

    let trimmed = name.trim();
    non_empty_stem(trimmed)
}

fn non_empty_stem(s: &str) -> String {
    if s.is_empty() {
        "archive".to_string()
    } else {
        s.to_string()
    }
}

fn is_ustar_header(header: &[u8]) -> bool {
    header.len() >= USTAR_OFFSET + 5 && &header[USTAR_OFFSET..USTAR_OFFSET + 5] == b"ustar"
}

fn probe_magic_on_disk(path: &Path) -> Option<ArchiveFormat> {
    let mut file = File::open(path).ok()?;
    let mut buf = [0u8; HEADER_PROBE_LEN];
    let mut total = 0usize;
    while total < buf.len() {
        let n = file.read(&mut buf[total..]).ok()?;
        if n == 0 {
            break;
        }
        total += n;
    }
    if total == 0 {
        return None;
    }
    detect_format_from_bytes(&buf[..total])
}

fn refine_compressed_stream(
    path: &Path,
    magic: ArchiveFormat,
    ext_hint: Option<ArchiveFormat>,
) -> ArchiveFormat {
    match magic {
        ArchiveFormat::Gzip => {
            if ext_hint == Some(ArchiveFormat::TarGz) || peek_decompressed_tar(path, magic) {
                ArchiveFormat::TarGz
            } else {
                ArchiveFormat::Gzip
            }
        }
        ArchiveFormat::Xz => {
            if ext_hint == Some(ArchiveFormat::TarXz) || peek_decompressed_tar(path, magic) {
                ArchiveFormat::TarXz
            } else {
                ArchiveFormat::Xz
            }
        }
        ArchiveFormat::Zstd => {
            if ext_hint == Some(ArchiveFormat::TarZst) || peek_decompressed_tar(path, magic) {
                ArchiveFormat::TarZst
            } else {
                ArchiveFormat::Zstd
            }
        }
        ArchiveFormat::Bzip2 => {
            if ext_hint == Some(ArchiveFormat::TarBz2) || peek_decompressed_tar(path, magic) {
                ArchiveFormat::TarBz2
            } else {
                ArchiveFormat::Bzip2
            }
        }
        other => other,
    }
}

fn peek_decompressed_tar(path: &Path, stream_fmt: ArchiveFormat) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let reader = BufReader::new(file);
    let mut header = [0u8; HEADER_PROBE_LEN];
    let mut read_exact_or_prefix = |mut r: Box<dyn Read>| -> usize {
        let mut total = 0usize;
        while total < header.len() {
            match r.read(&mut header[total..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => total += n,
            }
        }
        total
    };
    let n = match stream_fmt {
        ArchiveFormat::Gzip => {
            read_exact_or_prefix(Box::new(flate2::read::MultiGzDecoder::new(reader)))
        }
        ArchiveFormat::Xz => {
            read_exact_or_prefix(Box::new(lzma_rust2::XzReader::new(reader, true)))
        }
        ArchiveFormat::Zstd => match ruzstd::decoding::StreamingDecoder::new(reader) {
            Ok(dec) => read_exact_or_prefix(Box::new(dec)),
            Err(_) => 0,
        },
        ArchiveFormat::Bzip2 => {
            read_exact_or_prefix(Box::new(bzip2_rs::DecoderReader::new(reader)))
        }
        _ => 0,
    };
    is_ustar_header(&header[..n])
}

fn strip_part_rar_len(lower: &str) -> Option<usize> {
    let without_rar = lower.strip_suffix(".rar")?;
    let idx = without_rar.rfind(".part")?;
    let digits = &without_rar[idx + 5..];
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        Some(idx)
    } else {
        None
    }
}

fn is_z_split_zip(lower: &str) -> bool {
    let Some(dot) = lower.rfind('.') else {
        return false;
    };
    let ext = &lower[dot + 1..];
    ext.len() >= 3 && ext.starts_with('z') && ext[1..].bytes().all(|b| b.is_ascii_digit())
}

fn strip_split_volume_suffix(lower: &str) -> &str {
    if let Some(dot) = lower.rfind('.') {
        let ext = &lower[dot + 1..];
        if ext.len() >= 3 && ext.bytes().all(|b| b.is_ascii_digit()) {
            return &lower[..dot];
        }
    }
    lower
}

fn detect_from_normalized_name(lower: &str) -> Option<ArchiveFormat> {
    if strip_part_rar_len(lower).is_some() || lower.ends_with(".rar") || lower.ends_with(".cbr") {
        return Some(ArchiveFormat::Rar);
    }
    if is_z_split_zip(lower) {
        return Some(ArchiveFormat::Zip);
    }
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(ArchiveFormat::TarGz)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Some(ArchiveFormat::TarXz)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        Some(ArchiveFormat::TarZst)
    } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") {
        Some(ArchiveFormat::TarBz2)
    } else if lower.ends_with(".tar") {
        Some(ArchiveFormat::Tar)
    } else if lower.ends_with(".zip")
        || lower.ends_with(".zipx")
        || lower.ends_with(".cbz")
        || lower.ends_with(".jar")
        || lower.ends_with(".apk")
        || lower.ends_with(".epub")
        || lower.ends_with(".whl")
    {
        Some(ArchiveFormat::Zip)
    } else if lower.ends_with(".7z") || lower.ends_with(".cb7") {
        Some(ArchiveFormat::SevenZ)
    } else if lower.ends_with(".gz") {
        Some(ArchiveFormat::Gzip)
    } else if lower.ends_with(".xz") {
        Some(ArchiveFormat::Xz)
    } else if lower.ends_with(".zst") {
        Some(ArchiveFormat::Zstd)
    } else if lower.ends_with(".bz2") {
        Some(ArchiveFormat::Bzip2)
    } else {
        None
    }
}

/// Returns `true` when `path` has a known ZIP-backed document, presentation, spreadsheet, or
/// application-container extension that should be opened by its associated OS app rather than
/// intercepted as a generic ZIP archive via `PK\x03\x04` header probing.
fn is_non_archive_zip_container(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        // Microsoft Office Open XML (PowerPoint, Word, Excel, Visio, XPS, Themes)
        "pptx"
            | "pptm"
            | "potx"
            | "potm"
            | "ppsx"
            | "ppsm"
            | "ppam"
            | "sldx"
            | "sldm"
            | "docx"
            | "docm"
            | "dotx"
            | "dotm"
            | "xlsx"
            | "xlsm"
            | "xltx"
            | "xltm"
            | "xlsb"
            | "xlam"
            | "vsdx"
            | "vsdm"
            | "vstx"
            | "vstm"
            | "vssx"
            | "vssm"
            | "thmx"
            | "oxps"
            | "xps"
            // OpenDocument / LibreOffice
            | "odt"
            | "ods"
            | "odp"
            | "odg"
            | "odf"
            | "odb"
            | "ott"
            | "ots"
            | "otp"
            | "otg"
            | "odc"
            | "odi"
            | "odm"
            // Apple iWork, mind maps, graphics/CAD/app packages
            | "pages"
            | "numbers"
            | "key"
            | "xmind"
            | "mmap"
            | "kmz"
            | "kra"
            | "ora"
            | "3mf"
            | "fb3"
            | "nupkg"
            | "vsix"
            | "crx"
            | "xpi"
            | "ipa"
            | "appx"
            | "msix"
            | "msixbundle"
            | "appxbundle"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn zip_backed_office_and_odf_documents_are_not_misidentified_as_archives() {
        let dir = std::env::temp_dir().join(format!(
            "nanodock-detect-zip-container-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let zip_header = b"PK\x03\x04\x14\x00\x00\x00\x08\x00test-payload";

        for name in [
            "deck.pptx",
            "DECK.PPTX",
            "report.docx",
            "sheet.xlsx",
            "slides.odp",
            "doc.odt",
            "notes.xmind",
        ] {
            let p = dir.join(name);
            fs::write(&p, zip_header).expect("write zip-backed doc");
            assert_eq!(
                detect_archive_format(&p),
                None,
                "{name} must not be detected as an archive"
            );
            assert!(!is_supported_archive(&p));
        }

        for archive_name in ["real.zip", "extensionless_zip"] {
            let p = dir.join(archive_name);
            fs::write(&p, zip_header).expect("write real zip");
            assert_eq!(
                detect_archive_format(&p),
                Some(ArchiveFormat::Zip),
                "{archive_name} should still be detected as Zip"
            );
            assert!(is_supported_archive(&p));
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
