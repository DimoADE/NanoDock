//! End-to-end integration tests for NanoFiles Module 4 (`QL`) `FilesEngine` preview,
//! zero-disk-write archive entry preview, chunked text paging, WinRT PDF rendering,
//! LAN-safe Photos Wall EXIF batching, and isolated host facade wiring.

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE, FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW,
};
use windows::core::PCWSTR;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use shell_files::model::path_ext::encode_wide_extended_path;
use shell_files::{
    ArchiveUri, CodeTokenKind, FILES_THUMB_HOST_FLAG, FILES_VIDEO_HOST_FLAG, FilesEngine,
    FilesEvent, MarkdownBlock, OfficeDocPreview, PreviewContent, dispatch_files_thumb_host_cli,
    dispatch_files_video_host_cli, is_shell_thumbnail_fallback_extension,
    load_preview_with_options, preview_entry_bytes_with_options, shared_pdf_page_cache,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nanofiles_m4_e2e_{tag}_{}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct OfflineAttrGuard(PathBuf);

impl OfflineAttrGuard {
    fn mark_offline(path: &Path) -> Self {
        let wide = encode_wide_extended_path(path);
        // SAFETY: `wide` is a NUL-terminated UTF-16 path to a test file created by this test.
        unsafe {
            SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_OFFLINE)
                .expect("set FILE_ATTRIBUTE_OFFLINE");
        }
        Self(path.to_path_buf())
    }
}

impl Drop for OfflineAttrGuard {
    fn drop(&mut self) {
        let wide = encode_wide_extended_path(&self.0);
        // SAFETY: Restores normal file attributes prior to temp directory cleanup.
        unsafe {
            let _ = SetFileAttributesW(
                PCWSTR(wide.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_NORMAL.0),
            );
        }
    }
}

fn new_isolated_engine(tmp: &TempDir) -> (FilesEngine, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let data_dir = tmp.path().join("_engine_data");
    let engine = FilesEngine::with_data_dir(
        Some(Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::Relaxed);
        })),
        data_dir,
    )
    .expect("create isolated FilesEngine");
    (engine, wakes)
}

fn wait_for_event<T>(
    engine: &FilesEngine,
    timeout: Duration,
    mut matcher: impl FnMut(&FilesEvent) -> Option<T>,
) -> Option<T> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for ev in engine.poll_events() {
            if let Some(found) = matcher(&ev) {
                return Some(found);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

fn build_zip_bytes(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default();
        for (name, content) in parts {
            writer.start_file(*name, opts).expect("start zip entry");
            writer.write_all(content).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    cursor.into_inner()
}

fn build_minimal_docx(paragraph_text: &str) -> Vec<u8> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
    let doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{paragraph_text}</w:t></w:r></w:p>
  </w:body>
</w:document>"#
    );
    build_zip_bytes(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("word/document.xml", doc_xml.as_bytes()),
    ])
}

fn build_minimal_png_header(width: u32, height: u32) -> Vec<u8> {
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png.extend_from_slice(&[0u8; 4]);
    png
}

fn build_minimal_jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    jpg.extend_from_slice(b"JFIF\0\x01\x01\x00\x00\x01\x00\x01\x00\x00");
    jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 8]);
    jpg.extend_from_slice(&height.to_be_bytes());
    jpg.extend_from_slice(&width.to_be_bytes());
    jpg.extend_from_slice(&[3, 1, 0x11, 0]);
    jpg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 1, 1, 0, 0, 63, 0, 0x12, 0x34, 0xFF, 0xD9]);
    jpg
}

fn build_minimal_pdf(page_count: usize) -> Vec<u8> {
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::new();

    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    let kids: String = (0..page_count)
        .map(|i| format!("{} 0 R", 3 + i))
        .collect::<Vec<_>>()
        .join(" ");
    offsets.push(pdf.len());
    pdf.extend_from_slice(
        format!("2 0 obj\n<< /Type /Pages /Kids [ {kids} ] /Count {page_count} >>\nendobj\n")
            .as_bytes(),
    );

    for i in 0..page_count {
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
                3 + i
            )
            .as_bytes(),
        );
    }

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

fn wait_preview_ready(engine: &FilesEngine, req_id: u64) -> PreviewContent {
    wait_for_event(engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::PreviewReady {
            request_id,
            content,
            ..
        } if *request_id == req_id => Some(content.clone()),
        FilesEvent::PreviewError {
            request_id, error, ..
        } if *request_id == req_id => panic!("unexpected PreviewError for {req_id}: {error}"),
        _ => None,
    })
    .unwrap_or_else(|| panic!("timed out waiting for PreviewReady({req_id})"))
}

#[test]
fn request_preview_with_hex_async_dispatches_markdown_code_office_svg_and_hex() {
    let tmp = TempDir::new("preview_formats");
    let (engine, wakes) = new_isolated_engine(&tmp);

    let md_path = tmp.path().join("notes.md");
    fs::write(&md_path, "# NanoFiles QL\n\nHello **Markdown**.\n\n```rust\nlet x = 1;\n```\n")
        .expect("write md");

    let rs_path = tmp.path().join("demo.rs");
    fs::write(&rs_path, "pub fn answer() -> u32 {\n    42\n}\n").expect("write rs");

    let docx_path = tmp.path().join("report.docx");
    fs::write(&docx_path, build_minimal_docx("Module 4 Office Preview")).expect("write docx");

    let svg_path = tmp.path().join("icon.svg");
    fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48" onload="alert(1)"><script>evil()</script><rect width="64" height="48" fill="#007aff"/></svg>"##,
    )
    .expect("write svg");

    // 1. Markdown
    let md_req = engine.request_preview_with_hex_async(md_path.clone(), false);
    match wait_preview_ready(&engine, md_req) {
        PreviewContent::Markdown { blocks, .. } => {
            assert!(blocks.iter().any(|b| matches!(b, MarkdownBlock::Heading { level: 1, text } if text == "NanoFiles QL")));
            assert!(blocks.iter().any(|b| matches!(b, MarkdownBlock::CodeBlock { language, .. } if language == "rust")));
        }
        other => panic!("expected Markdown preview, got {other:?}"),
    }

    // 2. Highlighted Rust code
    let rs_req = engine.request_preview_with_hex_async(rs_path.clone(), false);
    match wait_preview_ready(&engine, rs_req) {
        PreviewContent::HighlightedText {
            lines,
            language_hint,
            ..
        } => {
            assert_eq!(language_hint, "rust");
            assert!(lines.len() >= 3);
            assert_eq!(lines[0].text, "pub fn answer() -> u32 {");
            assert!(lines[0].spans.iter().any(|s| s.kind == CodeTokenKind::Keyword));
        }
        other => panic!("expected HighlightedText preview, got {other:?}"),
    }

    // 3. Pure-Rust Office .docx
    let docx_req = engine.request_preview_with_hex_async(docx_path, false);
    match wait_preview_ready(&engine, docx_req) {
        PreviewContent::Office {
            extension,
            doc: OfficeDocPreview::Docx { paragraphs, .. },
        } => {
            assert_eq!(extension, "docx");
            assert!(paragraphs.iter().any(|p| p.contains("Module 4 Office Preview")));
        }
        other => panic!("expected Office Docx preview, got {other:?}"),
    }

    // 4. Safe sanitized SVG
    let svg_req = engine.request_preview_with_hex_async(svg_path, false);
    match wait_preview_ready(&engine, svg_req) {
        PreviewContent::Svg(svg) => {
            assert_eq!((svg.width, svg.height), (64, 48));
            assert!(!svg.sanitized_svg.contains("<script"));
            assert!(!svg.sanitized_svg.contains("onload"));
            assert!(svg.sanitized_svg.contains("<rect"));
        }
        other => panic!("expected Svg preview, got {other:?}"),
    }

    // 5. Force Hex override on Rust source
    let hex_req = engine.request_preview_with_hex_async(rs_path.clone(), true);
    match wait_preview_ready(&engine, hex_req) {
        PreviewContent::Hex(hex) => {
            assert!(!hex.lines.is_empty());
            assert!(hex.lines[0].ascii.contains("pub fn"));
        }
        other => panic!("expected Hex preview, got {other:?}"),
    }

    // 6. Upgraded legacy `request_preview` slot also routes rich formats (`load_preview_with_options`)
    let slot_req = engine.request_preview(rs_path);
    match wait_preview_ready(&engine, slot_req) {
        PreviewContent::HighlightedText { language_hint, .. } => {
            assert_eq!(language_hint, "rust");
        }
        other => panic!("expected upgraded request_preview to return HighlightedText, got {other:?}"),
    }

    assert!(wakes.load(Ordering::Relaxed) >= 6);
}

#[test]
fn request_archive_entry_preview_async_decodes_rs_and_bin_with_zero_disk_writes() {
    let tmp = TempDir::new("archive_entry");
    let (engine, _wakes) = new_isolated_engine(&tmp);

    let archive_dir = tmp.path().join("vault");
    fs::create_dir_all(&archive_dir).expect("create archive dir");
    let zip_path = archive_dir.join("bundle.zip");

    let rs_bytes = b"fn greet() -> &'static str {\n    \"hello from zip\"\n}\n";
    let bin_bytes: [u8; 24] = [
        0x7F, b'E', b'L', b'F', 0x02, 0x01, 0x01, 0x00, 0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x00, 0x00,
        0x00, 0x41, 0x42, 0x43, 0x44, 0x00, 0xFF, 0x10, 0x20,
    ];
    let zip_bytes = build_zip_bytes(&[("src/main.rs", rs_bytes), ("data/raw.bin", &bin_bytes)]);
    fs::write(&zip_path, zip_bytes).expect("write zip");

    let before_entries: Vec<PathBuf> = fs::read_dir(&archive_dir)
        .expect("read_dir before")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    assert_eq!(before_entries, vec![zip_path.clone()]);

    // Preview `.rs` inside ZIP -> HighlightedText
    let rs_uri = ArchiveUri::new(zip_path.clone(), "src/main.rs");
    let rs_req = engine.request_archive_entry_preview_async(rs_uri.clone(), false);
    let rs_content = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::ArchiveEntryPreviewReady {
            request_id,
            uri,
            content,
        } if *request_id == rs_req => {
            assert_eq!(uri, &rs_uri);
            Some(content.clone())
        }
        _ => None,
    })
    .expect("receive ArchiveEntryPreviewReady for src/main.rs");
    match rs_content {
        PreviewContent::HighlightedText {
            lines,
            language_hint,
            ..
        } => {
            assert_eq!(language_hint, "rust");
            assert!(lines.iter().any(|l| l.text.contains("hello from zip")));
        }
        other => panic!("expected HighlightedText for zip .rs entry, got {other:?}"),
    }

    // Preview `.bin` inside ZIP -> Hex
    let bin_uri = ArchiveUri::new(zip_path.clone(), "data/raw.bin");
    let bin_req = engine.request_archive_entry_preview_async(bin_uri.clone(), false);
    let bin_content = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::ArchiveEntryPreviewReady {
            request_id,
            uri,
            content,
        } if *request_id == bin_req => {
            assert_eq!(uri, &bin_uri);
            Some(content.clone())
        }
        _ => None,
    })
    .expect("receive ArchiveEntryPreviewReady for data/raw.bin");
    match bin_content {
        PreviewContent::Hex(hex) => {
            assert_eq!(hex.total_bytes, bin_bytes.len() as u64);
            assert!(hex.lines[0].hex_bytes.starts_with("7F 45 4C 46"));
        }
        other => panic!("expected Hex for zip .bin entry, got {other:?}"),
    }

    // Force Hex on `.rs` inside ZIP
    let force_hex_req = engine.request_archive_entry_preview_async(rs_uri, true);
    let forced = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::ArchiveEntryPreviewReady {
            request_id,
            content,
            ..
        } if *request_id == force_hex_req => Some(content.clone()),
        _ => None,
    })
    .expect("receive ArchiveEntryPreviewReady with force_hex");
    assert!(matches!(forced, PreviewContent::Hex(_)));

    // Missing entry emits PreviewError
    let missing_uri = ArchiveUri::new(zip_path.clone(), "does/not/exist.txt");
    let missing_req = engine.request_archive_entry_preview_async(missing_uri, false);
    let err_msg = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::PreviewError {
            request_id, error, ..
        } if *request_id == missing_req => Some(error.clone()),
        _ => None,
    })
    .expect("receive PreviewError for missing archive entry");
    assert!(!err_msg.is_empty());

    // Confirm zero extra files were written to disk in the archive directory
    let after_entries: Vec<PathBuf> = fs::read_dir(&archive_dir)
        .expect("read_dir after")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    assert_eq!(after_entries, vec![zip_path]);
}

#[test]
fn request_text_chunk_async_pages_through_500_line_file() {
    let tmp = TempDir::new("text_chunks");
    let (engine, _wakes) = new_isolated_engine(&tmp);

    let log_path = tmp.path().join("trace.rs");
    let mut content = String::new();
    for idx in 0..500usize {
        content.push_str(&format!("let line_{idx:03}: usize = {idx};\n"));
    }
    fs::write(&log_path, &content).expect("write 500-line file");
    let expected_bytes = content.len() as u64;

    // Page 1: lines 0..150
    let req1 = engine.request_text_chunk_async(log_path.clone(), 0, 150);
    let (start1, lines1, more1, total1) =
        wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
            FilesEvent::TextChunkReady {
                request_id,
                start_line,
                lines,
                has_more,
                total_bytes,
                ..
            } if *request_id == req1 => Some((*start_line, lines.clone(), *has_more, *total_bytes)),
            _ => None,
        })
        .expect("receive first text chunk");
    assert_eq!(start1, 0);
    assert_eq!(lines1.len(), 150);
    assert!(more1);
    assert_eq!(total1, expected_bytes);
    assert_eq!(lines1[0].line_number, 1);
    assert!(lines1[0].text.contains("line_000"));

    // Page 2: lines 150..350
    let req2 = engine.request_text_chunk_async(log_path.clone(), 150, 200);
    let (start2, lines2, more2) = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::TextChunkReady {
            request_id,
            start_line,
            lines,
            has_more,
            ..
        } if *request_id == req2 => Some((*start_line, lines.clone(), *has_more)),
        _ => None,
    })
    .expect("receive second text chunk");
    assert_eq!(start2, 150);
    assert_eq!(lines2.len(), 200);
    assert!(more2);
    assert_eq!(lines2[0].line_number, 151);
    assert!(lines2[0].text.contains("line_150"));

    // Page 3 (tail): lines 450..500
    let req3 = engine.request_text_chunk_async(log_path, 450, 100);
    let (start3, lines3, more3) = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::TextChunkReady {
            request_id,
            start_line,
            lines,
            has_more,
            ..
        } if *request_id == req3 => Some((*start_line, lines.clone(), *has_more)),
        _ => None,
    })
    .expect("receive final text chunk");
    assert_eq!(start3, 450);
    assert_eq!(lines3.len(), 50);
    assert!(!more3);
    assert_eq!(lines3[49].line_number, 500);
    assert!(lines3[49].text.contains("line_499"));
}

#[test]
fn request_photo_metadata_batch_async_parses_local_and_skips_offline_and_unc() {
    let tmp = TempDir::new("photo_batch");
    let (engine, _wakes) = new_isolated_engine(&tmp);

    let photos_dir = tmp.path().join("photos");
    fs::create_dir_all(&photos_dir).expect("create photos dir");
    let png_path = photos_dir.join("banner.png");
    let jpg_path = photos_dir.join("shot.jpg");
    let offline_jpg = photos_dir.join("cloud_only.jpg");
    let txt_path = photos_dir.join("readme.txt");

    fs::write(&png_path, build_minimal_png_header(320, 240)).expect("write png");
    fs::write(&jpg_path, build_minimal_jpeg(640, 480)).expect("write jpg");
    fs::write(&offline_jpg, build_minimal_jpeg(800, 600)).expect("write offline jpg");
    fs::write(&txt_path, b"not an image").expect("write txt");
    let _offline_guard = OfflineAttrGuard::mark_offline(&offline_jpg);

    let _req = engine.request_photo_metadata_batch_async(
        photos_dir.clone(),
        vec![png_path.clone(), jpg_path.clone(), offline_jpg.clone(), txt_path],
    );
    let items = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::PhotoMetadataBatchReady { dir, items } if dir == &photos_dir => {
            Some(items.clone())
        }
        _ => None,
    })
    .expect("receive local PhotoMetadataBatchReady");

    assert_eq!(items.len(), 2, "expected PNG + local JPEG, skipping offline JPEG and txt");
    let png_meta = items.iter().find(|(p, _)| p == &png_path).map(|(_, m)| m).expect("png meta");
    assert_eq!((png_meta.width, png_meta.height), (320, 240));
    let jpg_meta = items.iter().find(|(p, _)| p == &jpg_path).map(|(_, m)| m).expect("jpg meta");
    assert_eq!((jpg_meta.width, jpg_meta.height), (640, 480));
    assert!(items.iter().all(|(p, _)| p != &offline_jpg));

    // UNC network path must immediately emit an empty batch with zero LAN I/O
    let unc_dir = PathBuf::from(r"\\192.0.2.1\share\photos");
    let t0 = Instant::now();
    let _unc_req = engine.request_photo_metadata_batch_async(
        unc_dir.clone(),
        vec![unc_dir.join("remote_a.jpg"), unc_dir.join("remote_b.png")],
    );
    let unc_items = wait_for_event(&engine, Duration::from_secs(1), |ev| match ev {
        FilesEvent::PhotoMetadataBatchReady { dir, items } if dir == &unc_dir => {
            Some(items.clone())
        }
        _ => None,
    })
    .expect("receive immediate empty PhotoMetadataBatchReady for UNC path");
    assert!(unc_items.is_empty());
    assert!(t0.elapsed() < Duration::from_millis(500));
}

#[test]
fn request_pdf_page_async_renders_pages_and_reports_out_of_range_error() {
    let tmp = TempDir::new("pdf_pages");
    let (engine, _wakes) = new_isolated_engine(&tmp);

    let pdf_path = tmp.path().join("sample.pdf");
    fs::write(&pdf_path, build_minimal_pdf(2)).expect("write minimal pdf");

    let req0 = engine.request_pdf_page_async(pdf_path.clone(), 0, 384);
    let page0 = wait_for_event(&engine, Duration::from_secs(10), |ev| match ev {
        FilesEvent::PdfPageReady {
            request_id,
            path,
            page,
        } if *request_id == req0 => {
            assert_eq!(path, &pdf_path);
            Some(page.clone())
        }
        FilesEvent::PreviewError {
            request_id, error, ..
        } if *request_id == req0 => panic!("PDF page 0 failed unexpectedly: {error}"),
        _ => None,
    })
    .expect("receive PdfPageReady for page 0");

    assert_eq!(page0.page_index, 0);
    assert_eq!(page0.total_pages, 2);
    assert!(page0.width >= 200 && page0.height > 0);
    assert_eq!(page0.rgba.len(), (page0.width * page0.height * 4) as usize);

    let req1 = engine.request_pdf_page_async(pdf_path.clone(), 1, 384);
    let page1 = wait_for_event(&engine, Duration::from_secs(10), |ev| match ev {
        FilesEvent::PdfPageReady {
            request_id, page, ..
        } if *request_id == req1 => Some(page.clone()),
        _ => None,
    })
    .expect("receive PdfPageReady for page 1");
    assert_eq!(page1.page_index, 1);
    assert_eq!(page1.total_pages, 2);

    // Out-of-range page index emits PreviewError cleanly
    let req_oob = engine.request_pdf_page_async(pdf_path, 99, 384);
    let oob_err = wait_for_event(&engine, Duration::from_secs(10), |ev| match ev {
        FilesEvent::PreviewError {
            request_id, error, ..
        } if *request_id == req_oob => Some(error.clone()),
        _ => None,
    })
    .expect("receive PreviewError for out-of-range PDF page");
    assert!(!oob_err.is_empty());

    assert!(shared_pdf_page_cache().lock().expect("pdf cache lock").len() >= 2);
}

#[test]
fn isolated_hosts_facades_and_crate_root_reexports_behave_safely() {
    let tmp = TempDir::new("host_facades");
    let (engine, _wakes) = new_isolated_engine(&tmp);

    let missing_media = tmp.path().join("nonexistent_clip.mp4");
    assert!(
        engine
            .extract_isolated_shell_thumbnail(&missing_media, 128)
            .expect("missing file thumb degrades to Ok(None)")
            .is_none()
    );
    assert!(engine.probe_video_media_isolated(&missing_media, 256).is_err());
    engine.request_video_frame_async(7, missing_media.clone(), 0, false, 256);

    // Verify crate-root re-exports for CLI early dispatch & preview helpers
    assert_eq!(FILES_VIDEO_HOST_FLAG, "--files-video-host");
    assert_eq!(FILES_THUMB_HOST_FLAG, "--files-thumb-host");
    assert!(dispatch_files_video_host_cli(&["shell-app.exe".to_owned()]).is_none());
    assert!(dispatch_files_thumb_host_cli(&["shell-app.exe".to_owned()]).is_none());
    assert!(is_shell_thumbnail_fallback_extension(Path::new("design.psd")));
    assert!(!is_shell_thumbnail_fallback_extension(Path::new("plain.txt")));

    let hex_preview = preview_entry_bytes_with_options("sample.txt", b"ABC", true);
    assert!(matches!(hex_preview, PreviewContent::Hex(_)));
    let txt_path = tmp.path().join("reexport.txt");
    fs::write(&txt_path, "reexport ok").expect("write txt");
    assert!(matches!(
        load_preview_with_options(&txt_path, false).expect("load_preview_with_options"),
        PreviewContent::Text { .. }
    ));
}
