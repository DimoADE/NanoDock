//! Comprehensive integration tests for Module 2 (`SR-P0-01`, `SR-P1-01`, `SR-P1-02`, `SR-P1-03`,
//! `SR-P2-01`, `SR-P2-02`, `SR-P2-03`) in `shell-files`.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW,
};
use windows::core::PCWSTR;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use shell_files::fs_listing::content_search::search_file_content;
use shell_files::fs_listing::dir_size_cache::{DirSizeCache, volume_has_seek_penalty};
use shell_files::fs_listing::query_dsl::{
    CompiledQuery, QueryCompileOptions, append_search_token, ascii_char_mask,
    extract_pinyin_initials, fuzzy_score_and_spans, parse_search_tokens, remove_search_token,
    search_archive_entries, search_directory_streaming, search_entries_in_memory,
    search_global_with_provider,
};
use shell_files::fs_listing::smart_folders::SmartFolderStore;
use shell_files::fs_listing::{
    FolderSizeResult, IndexSearchProvider, IndexedSearchResult, SearchOptions, search_directory,
    search_directory_with_provider,
};
use shell_files::model::path_ext::encode_wide_extended_path;
use shell_files::{
    ArchiveUri, BrowseLocation, CancelToken, CloudFileState, FileEntry, FilterSpec,
    SearchCategoryFilter, SearchScope, SearchTokenKind, SmartFolderDef,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-sr-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_entry(
    name: &str,
    is_dir: bool,
    size_bytes: Option<u64>,
    modified_unix_secs: i64,
    tags: &[&str],
) -> FileEntry {
    let mut entry = FileEntry::new(
        PathBuf::from(format!(r"C:\workspace\{name}")),
        name.to_string(),
        is_dir,
        false,
        size_bytes,
        modified_unix_secs,
        modified_unix_secs,
        name.starts_with('.'),
        false,
        false,
    );
    entry.tags = tags.iter().map(|s| (*s).to_string()).collect();
    entry
}

fn write_zip_entries(zip_path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(zip_path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for &(name, bytes) in entries {
        writer.start_file(name, opts).expect("start zip entry");
        writer.write_all(bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip");
}

fn build_synthetic_pdf(stream_text: &str, compress: bool) -> Vec<u8> {
    let content = format!("BT /F1 12 Tf 72 720 Td ({stream_text}) Tj ET\n");
    let (filter_hdr, body) = if compress {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(content.as_bytes()).expect("deflate pdf stream");
        ("/Filter /FlateDecode ", enc.finish().expect("finish deflate"))
    } else {
        ("", content.into_bytes())
    };
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n1 0 obj\n<< /Length ");
    pdf.extend_from_slice(body.len().to_string().as_bytes());
    pdf.extend_from_slice(b" ");
    pdf.extend_from_slice(filter_hdr.as_bytes());
    pdf.extend_from_slice(b">>\nstream\n");
    pdf.extend_from_slice(&body);
    pdf.extend_from_slice(b"\nendstream\nendobj\n%%EOF\n");
    pdf
}

// ---------------------------------------------------------------------------
// SR-P0-01 + SR-P1-02 + SR-P1-03: Query DSL, Pinyin, Regex, Tokens, Fuzzy
// ---------------------------------------------------------------------------

#[test]
fn query_dsl_boolean_predicates_pinyin_and_regex() {
    // Reference timestamp: 2026-03-15 12:00:00 UTC
    let now_unix: i64 = 1_773_576_000;
    let rust_file = make_entry("query_dsl.rs", false, Some(2 * 1024 * 1024), now_unix - 3_600, &["red", "work"]);
    let toml_file = make_entry("Cargo.toml", false, Some(200 * 1024), now_unix - 3 * 86_400, &["blue"]);
    let img_file = make_entry("vacation photo.png", false, Some(512 * 1024), now_unix - 40 * 86_400, &[]);
    let dir_entry = make_entry("src", true, None, now_unix - 100, &[]);
    let cjk_doc = make_entry("项目计划.xlsx", false, Some(4096), now_unix - 1_000, &[]);
    let cjk_music = make_entry("网易云音乐.mp3", false, Some(4_000_000), now_unix - 2_000, &[]);

    // ext: + size: + tag: + boolean AND/OR/NOT + parentheses + quotes
    let q = CompiledQuery::parse(
        r#"(ext:rs;toml) size:>100kb !Cargo tag:red|tag:blue"#,
        QueryCompileOptions::default(),
    );
    assert!(q.evaluate_entry(&rust_file, now_unix).is_some());
    assert!(q.evaluate_entry(&toml_file, now_unix).is_none());
    assert!(q.evaluate_entry(&img_file, now_unix).is_none());

    // Quoted phrase with spaces
    let q_quote = CompiledQuery::parse(r#""vacation photo" type:image;video"#, QueryCompileOptions::default());
    let spans = q_quote.evaluate_entry(&img_file, now_unix).expect("quoted phrase matches");
    assert_eq!(&img_file.name[spans[0].start..spans[0].end], "vacation photo");
    assert!(q_quote.evaluate_entry(&rust_file, now_unix).is_none());

    // size ranges & presets
    let q_size_range = CompiledQuery::parse("size:100kb..10mb", QueryCompileOptions::default());
    assert!(q_size_range.evaluate_entry(&rust_file, now_unix).is_some());
    assert!(q_size_range.evaluate_entry(&toml_file, now_unix).is_some());
    assert!(q_size_range.evaluate_entry(&cjk_doc, now_unix).is_none());

    let q_large = CompiledQuery::parse("size:large", QueryCompileOptions::default());
    assert!(q_large.evaluate_entry(&rust_file, now_unix).is_some());
    assert!(q_large.evaluate_entry(&toml_file, now_unix).is_none());

    // dm: today / thisweek / 7d / ISO range 2026-01..2026-03
    let q_today = CompiledQuery::parse("dm:today", QueryCompileOptions::default());
    assert!(q_today.evaluate_entry(&rust_file, now_unix).is_some());
    assert!(q_today.evaluate_entry(&toml_file, now_unix).is_none());

    let q_7d = CompiledQuery::parse("dm:7d", QueryCompileOptions::default());
    assert!(q_7d.evaluate_entry(&toml_file, now_unix).is_some());
    assert!(q_7d.evaluate_entry(&img_file, now_unix).is_none());

    let q_iso = CompiledQuery::parse("dm:2026-01..2026-03", QueryCompileOptions::default());
    assert!(q_iso.evaluate_entry(&rust_file, now_unix).is_some());
    assert!(q_iso.evaluate_entry(&img_file, now_unix).is_some());

    // file: / folder:
    assert!(CompiledQuery::parse("folder:", QueryCompileOptions::default()).evaluate_entry(&dir_entry, now_unix).is_some());
    assert!(CompiledQuery::parse("folder:", QueryCompileOptions::default()).evaluate_entry(&rust_file, now_unix).is_none());
    assert!(CompiledQuery::parse("file:", QueryCompileOptions::default()).evaluate_entry(&rust_file, now_unix).is_some());
    assert!(CompiledQuery::parse("file:", QueryCompileOptions::default()).evaluate_entry(&dir_entry, now_unix).is_none());

    // content: needle extraction
    let q_content = CompiledQuery::parse(r#"ext:rs content:"due date""#, QueryCompileOptions::default());
    assert_eq!(q_content.content_needles(), &["due date".to_string()]);

    // Chinese Pinyin initials extraction & match spans
    assert_eq!(extract_pinyin_initials("项目计划.xlsx"), "xmjhx");
    assert_eq!(extract_pinyin_initials("网易云音乐.mp3"), "wyyyym");
    let q_py = CompiledQuery::parse("xmjh", QueryCompileOptions::default());
    let py_spans = q_py.evaluate_entry(&cjk_doc, now_unix).expect("pinyin matches");
    assert!(!py_spans.is_empty());
    assert_eq!(&cjk_doc.name[py_spans[0].start..py_spans[0].end], "项目计划");

    let q_yue = CompiledQuery::parse("wyyyy", QueryCompileOptions::default());
    assert!(q_yue.evaluate_entry(&cjk_music, now_unix).is_some());

    // Regex mode + ReDoS step-budget safety
    let q_re = CompiledQuery::parse(
        r"^query_[a-z]+\.rs$",
        QueryCompileOptions { use_regex: true, ..QueryCompileOptions::default() },
    );
    let re_spans = q_re.evaluate_entry(&rust_file, now_unix).expect("regex matches");
    assert_eq!(&rust_file.name[re_spans[0].start..re_spans[0].end], "query_dsl.rs");

    let q_redos = CompiledQuery::parse(
        r"(a+)+b",
        QueryCompileOptions { use_regex: true, ..QueryCompileOptions::default() },
    );
    let evil = make_entry("aaaaaaaaaaaaaaaaaaaaaaaaaac", false, Some(1), now_unix, &[]);
    let t0 = Instant::now();
    assert!(q_redos.evaluate_entry(&evil, now_unix).is_none());
    assert!(t0.elapsed().as_millis() < 200, "bounded regex must be ReDoS-safe");
}

#[test]
fn search_tokens_round_trip_and_fuzzy_mask() {
    let raw = r#"report ext:rs;toml size:>1mb dm:7d type:image;video content:"due date" tag:red !temp"#;
    let tokens = parse_search_tokens(raw);
    let kinds: Vec<SearchTokenKind> = tokens.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        vec![
            SearchTokenKind::Ext,
            SearchTokenKind::Size,
            SearchTokenKind::DateModified,
            SearchTokenKind::Category,
            SearchTokenKind::Content,
            SearchTokenKind::Tag,
            SearchTokenKind::Exclude,
        ]
    );

    let removed = remove_search_token(raw, r#"content:"due date""#);
    assert!(!removed.contains("due date"));
    assert!(removed.contains("ext:rs;toml"));
    let restored = append_search_token(&removed, r#"content:"due date""#);
    assert_eq!(parse_search_tokens(&restored).len(), 7);
    // Duplicate append is a no-op
    assert_eq!(append_search_token(&restored, "tag:red"), restored);

    // 32-bit ASCII char mask soundness + fuzzy scoring spans
    let m_needle = ascii_char_mask("QryDsl9");
    let m_hay = ascii_char_mask("query_dsl_9.rs");
    assert_eq!(m_needle & m_hay, m_needle);
    assert_ne!(ascii_char_mask("xyz") & m_hay, ascii_char_mask("xyz"));

    let (score, spans) = fuzzy_score_and_spans("query_dsl.rs", "qrydsl").expect("fuzzy hit");
    assert!(score > 0);
    assert!(!spans.is_empty());
    for sp in &spans {
        assert!("query_dsl.rs".is_char_boundary(sp.start));
        assert!("query_dsl.rs".is_char_boundary(sp.end));
        assert!(sp.start < sp.end);
    }
    assert!(fuzzy_score_and_spans("query_dsl.rs", "zzzz").is_none());
}

// ---------------------------------------------------------------------------
// SR-P1-01: Content Search (UTF-8, UTF-16 LE/BE, Binary Skip, OOXML, PDF, Cloud)
// ---------------------------------------------------------------------------

#[test]
fn content_search_text_utf16_binary_ooxml_pdf_and_cloud_guard() {
    let tmp = TempDir::new("content");
    let cancel = CancelToken::new();

    // 1. Multi-chunk (>64 KiB) UTF-8 text file
    let big_txt = tmp.path().join("notes.txt");
    let mut big_content = String::with_capacity(80 * 1024);
    for i in 1..=1_500 {
        big_content.push_str(&format!("line {i:04} filler content padding text for streaming\n"));
    }
    big_content.push_str("line 1501 important Due Date: 2026-05-01 confirmed\n");
    fs::write(&big_txt, &big_content).unwrap();

    let hit = search_file_content(
        &big_txt,
        CloudFileState::Local,
        &["due date".to_string()],
        false,
        &cancel,
    )
    .expect("utf-8 multi-chunk match");
    assert_eq!(hit.line_number, 1501);
    assert!(hit.snippet.contains("Due Date"));
    assert!(hit.snippet.chars().count() <= 140);

    // Case-sensitive mismatch vs match
    assert!(
        search_file_content(&big_txt, CloudFileState::Local, &["due date".to_string()], true, &cancel)
            .is_none()
    );
    assert!(
        search_file_content(&big_txt, CloudFileState::Local, &["Due Date".to_string()], true, &cancel)
            .is_some()
    );

    // 2. UTF-16 LE & UTF-16 BE with BOM
    let utf16_le = tmp.path().join("le.txt");
    let mut le_bytes = vec![0xFFu8, 0xFE];
    for u in "第一行\nQuarter Budget Approved\n".encode_utf16() {
        le_bytes.extend_from_slice(&u.to_le_bytes());
    }
    fs::write(&utf16_le, &le_bytes).unwrap();
    let le_hit = search_file_content(
        &utf16_le,
        CloudFileState::Local,
        &["budget approved".to_string()],
        false,
        &cancel,
    )
    .expect("utf-16 le match");
    assert_eq!(le_hit.line_number, 2);

    let utf16_be = tmp.path().join("be.txt");
    let mut be_bytes = vec![0xFEu8, 0xFF];
    for u in "alpha\nbeta\nNanoDock Search Engine\n".encode_utf16() {
        be_bytes.extend_from_slice(&u.to_be_bytes());
    }
    fs::write(&utf16_be, &be_bytes).unwrap();
    let be_hit = search_file_content(
        &utf16_be,
        CloudFileState::Local,
        &["nanodock search".to_string()],
        false,
        &cancel,
    )
    .expect("utf-16 be match");
    assert_eq!(be_hit.line_number, 3);

    // 3. Binary file with NUL byte in leading 8 KiB must be skipped
    let bin_path = tmp.path().join("blob.dat");
    let mut bin_bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x00, 0x01, 0x02];
    bin_bytes.extend_from_slice(b"due date hidden inside binary");
    fs::write(&bin_path, &bin_bytes).unwrap();
    assert!(
        search_file_content(&bin_path, CloudFileState::Local, &["due date".to_string()], false, &cancel)
            .is_none()
    );

    // 4. Synthesized .docx / .xlsx / .pptx OOXML archives
    let docx = tmp.path().join("spec.docx");
    write_zip_entries(
        &docx,
        &[(
            "word/document.xml",
            br#"<?xml version="1.0" encoding="UTF-8"?>
            <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
              <w:body>
                <w:p><w:r><w:t>Project </w:t></w:r><w:r><w:t>Milestone Alpha</w:t></w:r></w:p>
              </w:body>
            </w:document>"#,
        )],
    );
    let docx_hit = search_file_content(
        &docx,
        CloudFileState::Local,
        &["project milestone".to_string()],
        false,
        &cancel,
    )
    .expect("docx cross-run match");
    assert!(docx_hit.snippet.contains("Milestone Alpha"));

    let xlsx = tmp.path().join("budget.xlsx");
    write_zip_entries(
        &xlsx,
        &[
            (
                "xl/sharedStrings.xml",
                br#"<?xml version="1.0"?><sst><si><t>Quarterly Revenue Target</t></si></sst>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                br#"<?xml version="1.0"?><worksheet><sheetData><row><c><v>42000</v></c></row></sheetData></worksheet>"#,
            ),
        ],
    );
    assert!(
        search_file_content(
            &xlsx,
            CloudFileState::Local,
            &["revenue target".to_string()],
            false,
            &cancel
        )
        .is_some()
    );

    let pptx = tmp.path().join("deck.pptx");
    write_zip_entries(
        &pptx,
        &[(
            "ppt/slides/slide1.xml",
            br#"<?xml version="1.0"?><p:sld xmlns:p="http://p" xmlns:a="http://a"><a:p><a:r><a:t>Liquid Glass Architecture</a:t></a:r></a:p></p:sld>"#,
        )],
    );
    assert!(
        search_file_content(
            &pptx,
            CloudFileState::Local,
            &["liquid glass".to_string()],
            false,
            &cancel
        )
        .is_some()
    );

    // 5. Synthesized FlateDecode compressed PDF + malformed PDF safety
    let pdf_flate = tmp.path().join("invoice.pdf");
    fs::write(&pdf_flate, build_synthetic_pdf("Invoice #2026-09 Due Date", true)).unwrap();
    let pdf_hit = search_file_content(
        &pdf_flate,
        CloudFileState::Local,
        &["invoice #2026-09".to_string()],
        false,
        &cancel,
    )
    .expect("compressed pdf match");
    assert!(pdf_hit.snippet.contains("Due Date"));

    let bad_pdf = tmp.path().join("corrupt.pdf");
    fs::write(&bad_pdf, b"%PDF-1.4\n<< /Filter /FlateDecode >>\nstream\n\xFF\x00notzlib\nendstream").unwrap();
    assert!(
        search_file_content(&bad_pdf, CloudFileState::Local, &["anything".to_string()], false, &cancel)
            .is_none()
    );

    // 6. Strict OnlineOnly cloud placeholder guard (both enum & Win32 FILE_ATTRIBUTE_OFFLINE)
    assert!(
        search_file_content(
            &big_txt,
            CloudFileState::OnlineOnly,
            &["due date".to_string()],
            false,
            &cancel
        )
        .is_none(),
        "OnlineOnly cloud_state must never be opened"
    );

    let offline_file = tmp.path().join("cloud_placeholder.txt");
    fs::write(&offline_file, "due date cloud secret").unwrap();
    let wide = encode_wide_extended_path(&offline_file);
    unsafe {
        let _ = SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_OFFLINE);
    }
    let blocked = search_file_content(
        &offline_file,
        CloudFileState::Local,
        &["due date".to_string()],
        false,
        &cancel,
    );
    unsafe {
        let _ = SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_NORMAL);
    }
    assert!(
        blocked.is_none(),
        "FILE_ATTRIBUTE_OFFLINE file must be skipped without opening"
    );
}

// ---------------------------------------------------------------------------
// SR-P1-02 + SR-P1-03: Streaming BFS, Cancellation, Similar Fallback, Global Index
// ---------------------------------------------------------------------------

struct MockProvider {
    entries: Vec<FileEntry>,
}

impl IndexSearchProvider for MockProvider {
    fn search_indexed(&self, _root: &Path, _options: &SearchOptions) -> Option<Vec<FileEntry>> {
        Some(self.entries.clone())
    }

    fn search_global(&self, _options: &SearchOptions) -> Option<Vec<FileEntry>> {
        Some(self.entries.clone())
    }
}

#[test]
fn streaming_search_chunks_cancellation_fuzzy_fallback_and_global_provider() {
    let tmp = TempDir::new("stream");
    for i in 0..90 {
        fs::write(
            tmp.path().join(format!("item_{i:03}.txt")),
            format!("record number {i:03} with marker_{i:03}"),
        )
        .unwrap();
    }
    fs::write(tmp.path().join("quarterly_budget_report.rs"), "fn budget() {}").unwrap();

    // Streaming emits partial chunk once >= 64 hits arrive before final sorted snapshot.
    let mut chunks = Vec::new();
    let snap = search_directory_streaming(
        tmp.path(),
        &SearchOptions {
            filter: FilterSpec { query: "item_ ext:txt".to_string(), ..FilterSpec::default() },
            ..SearchOptions::default()
        },
        11,
        &CancelToken::new(),
        None,
        |c| chunks.push(c),
    )
    .expect("streaming search");
    assert_eq!(snap.entries.len(), 90);
    assert!(!snap.is_partial);
    assert!(chunks.iter().any(|c| c.is_partial && c.entries.len() >= 64));
    assert!(chunks.last().is_some_and(|c| !c.is_partial && c.entries.len() == 90));

    // Content search integrated into directory search
    let content_snap = search_directory(
        tmp.path(),
        &SearchOptions {
            filter: FilterSpec {
                query: r#"ext:txt content:"marker_042""#.to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
        12,
        &CancelToken::new(),
    )
    .expect("content directory search");
    assert_eq!(content_snap.entries.len(), 1);
    assert_eq!(content_snap.entries[0].name, "item_042.txt");
    assert!(content_snap.entries[0].content_snippet.as_deref().is_some_and(|s| s.contains("marker_042")));

    // Similar/fuzzy fallback when exact hits = 0
    let fuzzy_snap = search_directory(
        tmp.path(),
        &SearchOptions {
            filter: FilterSpec { query: "qbrpt".to_string(), ..FilterSpec::default() },
            ..SearchOptions::default()
        },
        13,
        &CancelToken::new(),
    )
    .expect("fuzzy fallback search");
    assert!(fuzzy_snap.is_similar_fallback);
    assert_eq!(fuzzy_snap.entries.len(), 1);
    assert_eq!(fuzzy_snap.entries[0].name, "quarterly_budget_report.rs");
    assert!(!fuzzy_snap.entries[0].match_spans.is_empty());

    // Pre-cancelled search immediately returns Interrupted
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let err = search_directory_streaming(
        tmp.path(),
        &SearchOptions::default(),
        14,
        &cancelled,
        None,
        |_| {},
    )
    .expect_err("cancelled search");
    assert_eq!(err.kind(), ErrorKind::Interrupted);

    // Global & scoped search via IndexSearchProvider
    let provider = MockProvider {
        entries: vec![
            make_entry("alpha_spec.md", false, Some(2048), 1_773_576_000, &["green"]),
            make_entry("beta.bin", false, Some(512), 1_773_576_000, &[]),
        ],
    };
    let global = search_global_with_provider(
        &SearchOptions {
            filter: FilterSpec { query: "alpha ext:md".to_string(), ..FilterSpec::default() },
            scope: SearchScope::Global,
            ..SearchOptions::default()
        },
        15,
        &CancelToken::new(),
        Some(&provider),
    )
    .expect("global search");
    assert!(matches!(global.location, BrowseLocation::GlobalSearch { .. }));
    assert_eq!(global.entries.len(), 1);
    assert_eq!(global.entries[0].name, "alpha_spec.md");

    let indexed_local = search_directory_with_provider(
        tmp.path(),
        &SearchOptions {
            filter: FilterSpec { query: "tag:green".to_string(), ..FilterSpec::default() },
            ..SearchOptions::default()
        },
        16,
        &CancelToken::new(),
        Some(&provider),
    )
    .expect("indexed local search");
    assert_eq!(indexed_local.entries.len(), 1);

    // SR-P1-03: Indexed fuzzy / similar fallback results from `search_*_with_meta` are NOT
    // discarded by strict exact text evaluation and propagate `is_similar_fallback` + match_spans.
    struct FuzzyMetaProvider {
        entries: Vec<FileEntry>,
    }
    impl IndexSearchProvider for FuzzyMetaProvider {
        fn search_indexed(&self, _root: &Path, _options: &SearchOptions) -> Option<Vec<FileEntry>> {
            Some(self.entries.clone())
        }
        fn search_directory_with_meta(
            &self,
            _root: &Path,
            _query: &str,
            _opts: &SearchOptions,
            _limit: usize,
        ) -> Option<IndexedSearchResult> {
            Some(IndexedSearchResult {
                entries: self.entries.clone(),
                is_similar_fallback: true,
            })
        }
        fn search_global_with_meta(
            &self,
            _query: &str,
            _opts: &SearchOptions,
            _limit: usize,
        ) -> Option<IndexedSearchResult> {
            Some(IndexedSearchResult {
                entries: self.entries.clone(),
                is_similar_fallback: true,
            })
        }
    }
    let fuzzy_provider = FuzzyMetaProvider {
        entries: vec![
            make_entry("quarterly_budget_report.rs", false, Some(1024), 1_773_576_000, &["blue"]),
            make_entry(".hidden_budget_report.rs", false, Some(1024), 1_773_576_000, &["blue"]),
        ],
    };
    let indexed_fuzzy_dir = search_directory_with_provider(
        tmp.path(),
        &SearchOptions {
            filter: FilterSpec { query: "qbrpt".to_string(), show_hidden: false, ..FilterSpec::default() },
            ..SearchOptions::default()
        },
        17,
        &CancelToken::new(),
        Some(&fuzzy_provider),
    )
    .expect("indexed fuzzy directory search");
    assert!(indexed_fuzzy_dir.is_similar_fallback);
    assert_eq!(indexed_fuzzy_dir.entries.len(), 1);
    assert_eq!(indexed_fuzzy_dir.entries[0].name, "quarterly_budget_report.rs");
    assert!(!indexed_fuzzy_dir.entries[0].match_spans.is_empty());

    let indexed_fuzzy_global = search_global_with_provider(
        &SearchOptions {
            filter: FilterSpec { query: "qbrpt tag:blue".to_string(), show_hidden: false, ..FilterSpec::default() },
            scope: SearchScope::Global,
            ..SearchOptions::default()
        },
        18,
        &CancelToken::new(),
        Some(&fuzzy_provider),
    )
    .expect("indexed fuzzy global search");
    assert!(indexed_fuzzy_global.is_similar_fallback);
    assert_eq!(indexed_fuzzy_global.entries.len(), 1);
    assert_eq!(indexed_fuzzy_global.entries[0].name, "quarterly_budget_report.rs");
    assert!(!indexed_fuzzy_global.entries[0].match_spans.is_empty());
}

// ---------------------------------------------------------------------------
// SR-P2-01 + SR-P2-02: DirSizeCache & SmartFolderStore
// ---------------------------------------------------------------------------

#[test]
fn dir_size_cache_lru_invalidation_seek_penalty_and_smart_folders() {
    let cache = DirSizeCache::with_capacity(3);
    let mk = |p: &str, bytes: u64| FolderSizeResult {
        path: PathBuf::from(p),
        total_bytes: bytes,
        file_count: 1,
        dir_count: 0,
        cancelled: false,
    };

    cache.insert(mk(r"C:\a", 10));
    cache.insert(mk(r"C:\a\b", 20));
    cache.insert(mk(r"D:\other", 30));
    assert_eq!(cache.len(), 3);
    // Touch C:\a so C:\a\b becomes LRU
    assert_eq!(cache.get_cached(Path::new(r"C:\a")).unwrap().total_bytes, 10);
    cache.insert(mk(r"C:\c", 40));
    assert_eq!(cache.len(), 3);
    assert!(cache.get_cached(Path::new(r"C:\a\b")).is_none());
    assert!(cache.get_cached(Path::new(r"D:\other")).is_some());

    // Invalidate child & ancestors without disturbing other volume
    cache.insert(mk(r"C:\a\sub", 15));
    cache.invalidate_path_and_ancestors(Path::new(r"C:\a\sub\file.txt"));
    assert!(cache.get_cached(Path::new(r"C:\a\sub")).is_none());
    assert!(cache.get_cached(Path::new(r"C:\a")).is_none());
    assert!(cache.get_cached(Path::new(r"D:\other")).is_some());

    // Seek penalty probe safely handles UNC and real temp dir
    assert!(!volume_has_seek_penalty(Path::new(r"\\server\share\docs")));
    let tmp = TempDir::new("dirsize");
    fs::write(tmp.path().join("x.bin"), vec![0u8; 1024]).unwrap();
    let _ = volume_has_seek_penalty(tmp.path());
    let measured = cache
        .calculate_folder_size_cached(tmp.path(), &CancelToken::new())
        .expect("cached folder size");
    assert_eq!(measured.total_bytes, 1024);
    assert_eq!(cache.get_cached(tmp.path()).unwrap().total_bytes, 1024);

    // SmartFolderStore atomic JSON persistence CRUD
    let sf_path = tmp.path().join("smart_folders.json");
    let mut store = SmartFolderStore::load(sf_path.clone()).expect("load empty");
    assert!(store.list().is_empty());
    assert!(!SmartFolderStore::default_presets().is_empty());

    let def = SmartFolderDef {
        id: "rust-big".to_string(),
        name: "Large Rust Files".to_string(),
        query: "ext:rs size:>10kb".to_string(),
        root: Some(tmp.path().to_path_buf()),
        scope: SearchScope::CurrentFolder,
        category: SearchCategoryFilter::Document,
        use_regex: false,
        match_case: false,
    };
    store.upsert(def.clone()).expect("upsert");
    assert_eq!(store.find("rust-big"), Some(&def));
    let opts = SmartFolderStore::to_search_options(&def);
    assert_eq!(opts.filter.query, "ext:rs size:>10kb");

    let reloaded = SmartFolderStore::load(sf_path.clone()).expect("reload");
    assert_eq!(reloaded.list().len(), 1);
    assert_eq!(reloaded.find("rust-big").unwrap().name, "Large Rust Files");

    assert!(store.remove("rust-big").expect("remove"));
    assert!(SmartFolderStore::load(sf_path).expect("reload empty").list().is_empty());
}

// ---------------------------------------------------------------------------
// SR-P2-03: Archive Tree Search + 100k In-Memory Benchmark (< 50ms)
// ---------------------------------------------------------------------------

#[test]
fn archive_search_and_100k_in_memory_under_50ms() {
    let tmp = TempDir::new("archive");
    let zip_path = tmp.path().join("bundle.zip");
    write_zip_entries(
        &zip_path,
        &[
            ("docs/report_2026.pdf", b"pdf bytes"),
            ("src/engine/query_dsl.rs", b"fn main() {}"),
            ("src/engine/helper.rs", b"fn help() {}"),
            ("assets/logo.png", b"png"),
        ],
    );

    let uri = ArchiveUri::new(zip_path.clone(), "");
    let snap = search_archive_entries(
        &uri,
        &SearchOptions {
            filter: FilterSpec { query: "ext:rs query".to_string(), ..FilterSpec::default() },
            ..SearchOptions::default()
        },
        21,
        &CancelToken::new(),
    )
    .expect("archive search");
    assert_eq!(snap.entries.len(), 1);
    assert_eq!(snap.entries[0].name, "query_dsl.rs");

    // Fuzzy fallback inside archive
    let fuzzy_arc = search_archive_entries(
        &uri,
        &SearchOptions {
            filter: FilterSpec { query: "rpt26".to_string(), ..FilterSpec::default() },
            ..SearchOptions::default()
        },
        22,
        &CancelToken::new(),
    )
    .expect("archive fuzzy search");
    assert!(fuzzy_arc.is_similar_fallback);
    assert_eq!(fuzzy_arc.entries[0].name, "report_2026.pdf");

    // 100,000 archive/remote entries in-memory unified DSL search < 50 ms
    const COUNT: usize = 100_000;
    let mut entries = Vec::with_capacity(COUNT);
    for i in 0..COUNT {
        let name = if i == 77_777 {
            "quarterly_invoice_77777.pdf".to_string()
        } else {
            format!("chunk_{i:06}.log")
        };
        entries.push(FileEntry::new(
            PathBuf::from(format!(r"C:\archive.zip\dir\{name}")),
            name,
            false,
            false,
            Some((i as u64) + 1),
            1_773_576_000,
            1_773_576_000,
            false,
            false,
            true,
        ));
    }

    let opts = SearchOptions {
        filter: FilterSpec {
            query: "invoice_77777 ext:pdf".to_string(),
            ..FilterSpec::default()
        },
        ..SearchOptions::default()
    };
    let t0 = Instant::now();
    let mem_snap = search_entries_in_memory(BrowseLocation::Archive(uri), &entries, &opts, 23);
    let elapsed = t0.elapsed();
    assert_eq!(mem_snap.entries.len(), 1);
    assert_eq!(mem_snap.entries[0].name, "quarterly_invoice_77777.pdf");
    assert!(
        elapsed.as_millis() < 50,
        "100k in-memory search took {elapsed:?}, expected < 50ms"
    );
}
