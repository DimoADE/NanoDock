//! Tests for `shell-archive`-backed virtual archive browsing (ZIP, TAR.GZ, TAR.XZ, GBK auto-decode),
//! streaming & smart extraction, Zip Slip defense, ZIP creation, in-memory Quick Look preview, and
//! upgraded archive preview metadata.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use shell_archive::codecs::create_archive as sa_create_archive;
use shell_archive::ops::queue::{
    CancelToken as ArchiveCancelToken, PauseFlag, ProgressReporter,
};
use shell_archive::{
    CompressFormat, CompressLevel, CompressSpec, EncryptionSpec, SplitPreset, TaskKind,
};
use shell_files::archive::{
    ArchiveFormat, Codepage, ExtractMode, create_zip_from_paths, detect_archive_format,
    extract_archive, is_supported_archive, list_archive_dir, list_archive_dir_from_index,
    list_archive_dir_with_codepage, open_shared_archive_index, preview_archive_entries,
    sanitize_archive_rel_path, smart_extract_archive,
};
use shell_files::preview::{
    MAX_ARCHIVE_PREVIEW_ENTRIES, load_archive_preview_metadata, load_preview, preview_entry_bytes,
};
use shell_files::{
    ArchiveUri, BrowseLocation, CancelToken, FilterSpec, PreviewContent, SortSpec,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-arch-{}-{tag}-{}",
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

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Writes a minimal spec-compliant Store ZIP with exact raw filename bytes and GPBF bit 11 = 0.
fn write_raw_store_zip(path: &Path, entries: &[(&[u8], &[u8])]) {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let name_len = name.len() as u16;

        // Local file header (flags = 0 -> non-UTF8 legacy codepage).
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(data);

        // Central directory header.
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);

    // End of central directory record.
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    fs::write(path, out).expect("write raw store zip");
}

fn build_archive_fixture(sources: Vec<PathBuf>, output: PathBuf, format: CompressFormat) {
    let spec = CompressSpec {
        sources,
        output_path: output,
        format,
        level: CompressLevel::Normal,
        encryption: None,
        split: SplitPreset::None,
        exclude_os_junk: false,
        exclude_dev_build_dirs: false,
        comment: None,
        flatten_roots: false,
    };
    let cancel = ArchiveCancelToken::new();
    let pause = PauseFlag::new();
    let mut reporter = ProgressReporter::noop(TaskKind::Compress);
    sa_create_archive(&spec, &cancel, &pause, &mut reporter).expect("create fixture archive");
}

#[test]
fn zip_create_browse_penetration_and_extract() {
    let tmp = TempDir::new("zip");
    let src_dir = tmp.path().join("src_tree");
    fs::create_dir_all(src_dir.join("docs/sub")).unwrap();
    fs::write(src_dir.join("readme.txt"), b"NanoFiles Archive").unwrap();
    fs::write(src_dir.join("docs/guide.md"), b"# Guide").unwrap();
    fs::write(src_dir.join("docs/sub/deep.rs"), b"pub const X: u32 = 1;").unwrap();

    let zip_path = tmp.path().join("bundle.zip");
    let created = create_zip_from_paths(
        &[src_dir.join("readme.txt"), src_dir.join("docs")],
        &zip_path,
        1,
        &CancelToken::new(),
        |_| {},
    )
    .expect("create zip");
    assert!(created >= 4);

    // Penetration path parsing: `C:\...\bundle.zip\docs\sub`
    let pen = zip_path.join("docs").join("sub");
    let parsed = ArchiveUri::parse_penetration_path(&pen).expect("parse penetration path");
    assert_eq!(parsed.archive_path, zip_path);
    assert_eq!(parsed.inner_path, "docs/sub");

    // Browse archive root — only direct children (`docs`, `readme.txt`), NOT deep.rs!
    let root_uri = ArchiveUri::new(zip_path.clone(), "");
    let root_snap =
        list_archive_dir(&root_uri, SortSpec::default(), &FilterSpec::default(), 1).unwrap();
    let root_names: Vec<&str> = root_snap.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(root_names, vec!["docs", "readme.txt"]);
    assert!(root_snap.entries[0].is_dir);
    assert!(!root_snap.entries[1].is_dir);

    // Browse nested virtual folder `docs/sub` via shared ArchiveIndex with zero reparse.
    let shared_idx = open_shared_archive_index(&zip_path, None).expect("open shared index");
    let sub_snap =
        list_archive_dir_from_index(&parsed, &shared_idx, SortSpec::default(), &FilterSpec::default(), 2);
    assert_eq!(sub_snap.entries.len(), 1);
    assert_eq!(sub_snap.entries[0].name, "deep.rs");
    assert_eq!(
        parsed.parent_location(),
        BrowseLocation::Archive(ArchiveUri::new(zip_path.clone(), "docs"))
    );

    // Preview & extract.
    let (preview, total) = preview_archive_entries(&zip_path, 200).unwrap();
    assert!(total >= 4);
    assert_eq!(preview.len(), total);

    let extract_dir = tmp.path().join("out");
    let count = extract_archive(&zip_path, &extract_dir, 2, &CancelToken::new(), |_| {})
        .expect("extract zip");
    assert!(count >= 4);
    assert_eq!(
        fs::read_to_string(extract_dir.join("docs/sub/deep.rs")).unwrap(),
        "pub const X: u32 = 1;"
    );

    // Smart extract creates `bundle/` subfolder when archive has multiple top-level entries.
    let smart_dir = tmp.path().join("smart");
    let smart = smart_extract_archive(
        &zip_path,
        &smart_dir,
        ExtractMode::Smart,
        None,
        3,
        &CancelToken::new(),
        |_| {},
    )
    .expect("smart extract");
    assert_eq!(smart.output_dir, smart_dir.join("bundle"));
    assert_eq!(
        fs::read_to_string(smart.output_dir.join("readme.txt")).unwrap(),
        "NanoFiles Archive"
    );
}

#[test]
fn tar_gz_and_tar_xz_virtual_browse_and_extract() {
    let tmp = TempDir::new("tar-compound");
    let pkg = tmp.path().join("pkg");
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::write(pkg.join("src/lib.rs"), b"cargo package data").unwrap();
    fs::write(pkg.join("README.md"), b"hello tar").unwrap();

    // 1. `.tar.gz` browse & extract.
    let tar_gz_path = tmp.path().join("release.tar.gz");
    build_archive_fixture(vec![pkg.clone()], tar_gz_path.clone(), CompressFormat::TarGz);
    assert_eq!(detect_archive_format(&tar_gz_path), Some(ArchiveFormat::TarGz));

    let root_snap = list_archive_dir(
        &ArchiveUri::new(tar_gz_path.clone(), ""),
        SortSpec::default(),
        &FilterSpec::default(),
        1,
    )
    .unwrap();
    assert_eq!(root_snap.entries.len(), 1);
    assert_eq!(root_snap.entries[0].name, "pkg");
    assert!(root_snap.entries[0].is_dir);

    let out_gz = tmp.path().join("extracted_gz");
    let extracted = extract_archive(&tar_gz_path, &out_gz, 3, &CancelToken::new(), |_| {})
        .expect("extract tar.gz");
    assert!(extracted >= 2);
    assert_eq!(
        fs::read_to_string(out_gz.join("pkg/src/lib.rs")).unwrap(),
        "cargo package data"
    );

    // 2. `.tar.xz` virtual browsing + penetration path + extraction.
    let tar_xz_path = tmp.path().join("release.tar.xz");
    build_archive_fixture(vec![pkg], tar_xz_path.clone(), CompressFormat::TarXz);
    assert_eq!(detect_archive_format(&tar_xz_path), Some(ArchiveFormat::TarXz));
    assert!(is_supported_archive(&tar_xz_path));

    let xz_pen = tar_xz_path.join("pkg").join("src");
    let xz_uri = ArchiveUri::parse_penetration_path(&xz_pen).expect("parse .tar.xz penetration");
    assert_eq!(xz_uri.archive_path, tar_xz_path);
    assert_eq!(xz_uri.inner_path, "pkg/src");

    let xz_pkg_snap = list_archive_dir(
        &ArchiveUri::new(tar_xz_path.clone(), "pkg"),
        SortSpec::default(),
        &FilterSpec::default(),
        4,
    )
    .expect("list tar.xz pkg");
    let xz_pkg_names: Vec<&str> = xz_pkg_snap.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(xz_pkg_names, vec!["src", "README.md"]);

    let xz_src_snap =
        list_archive_dir(&xz_uri, SortSpec::default(), &FilterSpec::default(), 5).unwrap();
    assert_eq!(xz_src_snap.entries.len(), 1);
    assert_eq!(xz_src_snap.entries[0].name, "lib.rs");

    let out_xz = tmp.path().join("extracted_xz");
    extract_archive(&tar_xz_path, &out_xz, 6, &CancelToken::new(), |_| {})
        .expect("extract tar.xz");
    assert_eq!(
        fs::read_to_string(out_xz.join("pkg/README.md")).unwrap(),
        "hello tar"
    );
}

#[test]
fn gbk_filename_auto_decoding_in_list_archive_dir() {
    let tmp = TempDir::new("gbk-zip");
    let gbk_zip = tmp.path().join("legacy_gbk.zip");
    // Raw GBK bytes for "中文目录/报告文档.txt" (GPBF bit 11 = 0).
    let gbk_entry_name: &[u8] = &[
        0xD6, 0xD0, 0xCE, 0xC4, 0xC4, 0xBF, 0xC2, 0xBC, b'/', 0xB1, 0xA8, 0xB8, 0xE6, 0xCE, 0xC4,
        0xB5, 0xB5, b'.', b't', b'x', b't',
    ];
    write_raw_store_zip(&gbk_zip, &[(gbk_entry_name, b"gbk content")]);

    let root_snap = list_archive_dir(
        &ArchiveUri::new(gbk_zip.clone(), ""),
        SortSpec::default(),
        &FilterSpec::default(),
        1,
    )
    .expect("list gbk zip root");
    assert_eq!(root_snap.entries.len(), 1);
    assert_eq!(root_snap.entries[0].name, "中文目录");
    assert!(root_snap.entries[0].is_dir);

    let sub_snap = list_archive_dir(
        &ArchiveUri::new(gbk_zip.clone(), "中文目录"),
        SortSpec::default(),
        &FilterSpec::default(),
        2,
    )
    .expect("list gbk zip inner dir");
    assert_eq!(sub_snap.entries.len(), 1);
    assert_eq!(sub_snap.entries[0].name, "报告文档.txt");

    // Explicit codepage override works identically.
    let explicit_snap = list_archive_dir_with_codepage(
        &ArchiveUri::new(gbk_zip, "中文目录"),
        Codepage::Gbk,
        SortSpec::default(),
        &FilterSpec::default(),
        3,
    )
    .expect("explicit gbk codepage");
    assert_eq!(explicit_snap.entries[0].name, "报告文档.txt");
}

#[test]
fn zip_slip_path_traversal_is_blocked() {
    let tmp = TempDir::new("zipslip");

    // Unit-level sanitizer checks (delegated to shell-archive 4-layer security).
    assert!(sanitize_archive_rel_path("../escape.txt").is_err());
    assert!(sanitize_archive_rel_path("a/../../escape.txt").is_err());
    assert!(sanitize_archive_rel_path("/etc/passwd").is_err());
    assert!(sanitize_archive_rel_path(r"C:\Windows\evil.dll").is_err());
    assert!(sanitize_archive_rel_path("dir/file.txt:ads").is_err());
    assert!(sanitize_archive_rel_path("CON.txt").is_err());
    assert!(sanitize_archive_rel_path("safe/nested/ok.txt").is_ok());

    // Malicious ZIP containing `../outside.txt`.
    let bad_zip = tmp.path().join("evil.zip");
    write_raw_store_zip(&bad_zip, &[(b"../outside.txt", b"pwned")]);

    let dest = tmp.path().join("sandbox");
    let err = extract_archive(&bad_zip, &dest, 9, &CancelToken::new(), |_| {})
        .expect_err("Zip Slip archive must be rejected");
    assert_eq!(err.kind(), ErrorKind::PermissionDenied);
    assert!(!tmp.path().join("outside.txt").exists());
}

#[test]
fn rar_format_detected_via_shell_archive() {
    let rar_path = PathBuf::from(r"C:\dummy\archive.rar");
    assert_eq!(detect_archive_format(&rar_path), Some(ArchiveFormat::Rar));
    assert!(is_supported_archive(&rar_path));
}

#[test]
fn preview_entry_bytes_text_json_png_zero_disk_writes() {
    // 1. Plain text.
    let PreviewContent::Text {
        text,
        truncated,
        line_count,
        language_hint,
    } = preview_entry_bytes("notes.txt", b"line 1\nline 2\n")
    else {
        panic!("expected Text preview for notes.txt");
    };
    assert_eq!(text, "line 1\nline 2\n");
    assert!(!truncated);
    assert_eq!(line_count, 2);
    assert_eq!(language_hint, "plaintext");

    // 2. JSON with syntax hint.
    let json_bytes = br#"{"name":"NanoArchive","pure_rust":true}"#;
    let PreviewContent::Text {
        text: json_text,
        language_hint: json_lang,
        ..
    } = preview_entry_bytes("manifest.json", json_bytes)
    else {
        panic!("expected Text preview for manifest.json");
    };
    assert!(json_text.contains("NanoArchive"));
    assert_eq!(json_lang, "json");

    // 3. PNG header dimension probe strictly in memory -> EmbeddedImage carrying raw encoded bytes.
    let mut png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png_bytes.extend_from_slice(&13u32.to_be_bytes());
    png_bytes.extend_from_slice(b"IHDR");
    png_bytes.extend_from_slice(&640u32.to_be_bytes());
    png_bytes.extend_from_slice(&480u32.to_be_bytes());
    let PreviewContent::EmbeddedImage {
        width,
        height,
        encoded_bytes,
        label,
        ..
    } = preview_entry_bytes("cover.png", &png_bytes)
    else {
        panic!("expected EmbeddedImage preview for cover.png");
    };
    assert_eq!(label, "cover.png");
    assert_eq!((width, height), (640, 480));
    assert_eq!(encoded_bytes, png_bytes);

    // 4. Binary blob with NUL bytes -> Unsupported.
    let PreviewContent::Unsupported {
        extension,
        size_bytes,
    } = preview_entry_bytes("data.bin", &[0x00, 0xFF, 0x10, 0x20])
    else {
        panic!("expected Unsupported preview for binary payload");
    };
    assert_eq!(extension, "bin");
    assert_eq!(size_bytes, 4);
}

#[test]
fn upgraded_archive_preview_metadata_and_top_30_cap() {
    let tmp = TempDir::new("preview-meta");
    let src_dir = tmp.path().join("many");
    fs::create_dir_all(&src_dir).unwrap();
    let repeatable = "NanoArchive compression savings check line.\n".repeat(100);
    for i in 0..36 {
        fs::write(src_dir.join(format!("file_{i:02}.txt")), &repeatable).unwrap();
    }

    // Standard ZIP with > 30 entries.
    let zip_path = tmp.path().join("many.zip");
    build_archive_fixture(vec![src_dir.clone()], zip_path.clone(), CompressFormat::Zip);

    let meta = load_archive_preview_metadata(&zip_path).expect("load archive preview metadata");
    assert_eq!(meta.format, ArchiveFormat::Zip);
    assert_eq!(meta.format_badge, "ZIP");
    assert!(!meta.is_encrypted);
    assert!(meta.savings_percent >= 80, "expected high compression savings, got {}", meta.savings_percent);
    assert!(meta.total_entries >= 36);
    assert_eq!(meta.entries.len(), MAX_ARCHIVE_PREVIEW_ENTRIES);
    assert!(meta.summary_line.contains("[ZIP]"));
    assert!(meta.summary_line.contains("% saved"));

    // `load_preview` embeds the summary header line + top 30 entries.
    let PreviewContent::Archive {
        entries,
        total_entries,
    } = load_preview(&zip_path).expect("load_preview archive")
    else {
        panic!("expected PreviewContent::Archive");
    };
    assert_eq!(total_entries, meta.total_entries);
    assert_eq!(entries.len(), MAX_ARCHIVE_PREVIEW_ENTRIES + 1);
    assert_eq!(entries[0].path, meta.summary_line);

    // Encrypted ZIP reports encryption status cleanly.
    let enc_zip = tmp.path().join("secret.zip");
    let enc_spec = CompressSpec {
        sources: vec![src_dir.join("file_00.txt")],
        output_path: enc_zip.clone(),
        format: CompressFormat::Zip,
        level: CompressLevel::Normal,
        encryption: Some(EncryptionSpec {
            password: "test-password".to_string(),
            use_aes256: true,
            encrypt_file_names: false,
        }),
        split: SplitPreset::None,
        exclude_os_junk: false,
        exclude_dev_build_dirs: false,
        comment: None,
        flatten_roots: false,
    };
    let cancel = ArchiveCancelToken::new();
    let pause = PauseFlag::new();
    let mut reporter = ProgressReporter::noop(TaskKind::Compress);
    sa_create_archive(&enc_spec, &cancel, &pause, &mut reporter).expect("create encrypted zip");

    let enc_meta = load_archive_preview_metadata(&enc_zip).expect("encrypted metadata");
    assert!(enc_meta.is_encrypted);
    assert_eq!(enc_meta.encrypted_entries, 1);
    assert!(enc_meta.summary_line.contains("Encrypted"));
}
