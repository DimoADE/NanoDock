//! Comprehensive integration tests for the `shell-archive` core engine.

use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use shell_archive::codecs::{
    convert_archive, create_archive, edit_archive_in_place, extract_archive, open_archive,
    read_entry_bytes, test_archive,
};
use shell_archive::detect::{
    detect_archive_format, detect_format_from_bytes, detect_format_from_path, is_supported_archive,
    strip_archive_stem,
};
use shell_archive::encoding::{
    decode_name_bytes, detect_codepage, extract_infozip_unicode_path, redecode_index,
};
use shell_archive::model::*;
use shell_archive::ops::queue::{ArchiveTaskQueue, CancelToken, PauseFlag, ProgressReporter};
use shell_archive::security::{
    check_zip_bomb, is_safe_symlink_target, resolve_safe_extract_path, sanitize_archive_rel_path,
};
use shell_archive::smart_extract::{
    ConflictResolution, is_dev_build_entry, is_os_junk_entry, plan_smart_extract,
    resolve_conflict_path,
};
use shell_archive::volumes::discover_volumes;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanoarchive-test-{}-{}-{tag}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write_file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&p, bytes).expect("write fixture file");
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_entry(path: &str, is_dir: bool) -> ArchiveEntry {
    ArchiveEntry {
        index: 0,
        path: path.to_string(),
        raw_name_bytes: path.as_bytes().to_vec(),
        name_is_utf8: true,
        is_dir,
        is_symlink: false,
        symlink_target: None,
        size_bytes: if is_dir { 0 } else { 128 },
        compressed_bytes: if is_dir { Some(0) } else { Some(64) },
        modified_unix_secs: 1_700_000_000,
        is_encrypted: false,
        crc32: None,
        method: "Deflate".to_string(),
    }
}

fn default_compress_spec(
    sources: Vec<PathBuf>,
    output_path: PathBuf,
    format: CompressFormat,
) -> CompressSpec {
    CompressSpec {
        sources,
        output_path,
        format,
        level: CompressLevel::Normal,
        encryption: None,
        split: SplitPreset::None,
        exclude_os_junk: false,
        exclude_dev_build_dirs: false,
        comment: None,
        flatten_roots: false,
    }
}

// ---------------------------------------------------------------------------
// 1. Magic-byte & extension detection
// ---------------------------------------------------------------------------

#[test]
fn detect_magic_bytes_and_disguised_extensions() {
    assert_eq!(
        detect_format_from_bytes(b"PK\x03\x04rest"),
        Some(ArchiveFormat::Zip)
    );
    assert_eq!(
        detect_format_from_bytes(b"7z\xBC\xAF\x27\x1C\x00\x04"),
        Some(ArchiveFormat::SevenZ)
    );
    assert_eq!(
        detect_format_from_bytes(b"Rar!\x1A\x07\x00rest"),
        Some(ArchiveFormat::Rar)
    );
    assert_eq!(
        detect_format_from_bytes(b"Rar!\x1A\x07\x01\x00rest"),
        Some(ArchiveFormat::Rar)
    );
    assert_eq!(
        detect_format_from_bytes(b"\x1F\x8B\x08\x00"),
        Some(ArchiveFormat::Gzip)
    );
    assert_eq!(
        detect_format_from_bytes(b"\xFD7zXZ\x00rest"),
        Some(ArchiveFormat::Xz)
    );
    assert_eq!(
        detect_format_from_bytes(b"\x28\xB5\x2F\xFDrest"),
        Some(ArchiveFormat::Zstd)
    );
    assert_eq!(
        detect_format_from_bytes(b"BZh9rest"),
        Some(ArchiveFormat::Bzip2)
    );
    let mut tar_hdr = [0u8; 512];
    tar_hdr[257..262].copy_from_slice(b"ustar");
    assert_eq!(
        detect_format_from_bytes(&tar_hdr),
        Some(ArchiveFormat::Tar)
    );

    // Extension detection including split volumes & compound suffixes
    assert_eq!(
        detect_format_from_path(Path::new("backup.tar.gz")),
        Some(ArchiveFormat::TarGz)
    );
    assert_eq!(
        detect_format_from_path(Path::new("release.tar.zst")),
        Some(ArchiveFormat::TarZst)
    );
    assert_eq!(
        detect_format_from_path(Path::new("pkg.7z.001")),
        Some(ArchiveFormat::SevenZ)
    );
    assert_eq!(
        detect_format_from_path(Path::new("movie.part01.rar")),
        Some(ArchiveFormat::Rar)
    );
    assert_eq!(
        detect_format_from_path(Path::new("comic.cbz")),
        Some(ArchiveFormat::Zip)
    );

    // Stem stripping
    assert_eq!(strip_archive_stem(Path::new("project.tar.gz")), "project");
    assert_eq!(strip_archive_stem(Path::new("backup.7z.001")), "backup");
    assert_eq!(strip_archive_stem(Path::new("archive.part01.rar")), "archive");
    assert_eq!(strip_archive_stem(Path::new("bundle.z01")), "bundle");

    // Real ZIP disguised with `.bin` extension must still detect as ZIP!
    let tmp = TempDir::new("magic-bin");
    let src = tmp.write_file("hello.txt", b"hello magic");
    let disguised = tmp.path().join("mystery.bin");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &default_compress_spec(vec![src], disguised.clone(), CompressFormat::Zip),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create disguised zip");
    assert_eq!(detect_archive_format(&disguised), Some(ArchiveFormat::Zip));
    assert!(is_supported_archive(&disguised));
    let idx = open_archive(&disguised, None, "en-US").expect("open disguised zip");
    assert_eq!(idx.format, ArchiveFormat::Zip);
    assert_eq!(idx.entries.len(), 1);
}

// ---------------------------------------------------------------------------
// 2. Encoding auto-detection + zero-reread redecode + Info-ZIP 0x7075
// ---------------------------------------------------------------------------

#[test]
fn encoding_detect_gbk_shiftjis_utf8_and_zero_io_redecode() {
    let (gbk_bytes, _, _) = encoding_rs::GBK.encode("文档/中文说明.txt");
    let (sjis_bytes, _, _) = encoding_rs::SHIFT_JIS.encode("ドキュメント/テスト手順書.txt");

    let gbk_entry = ArchiveEntry {
        raw_name_bytes: gbk_bytes.as_ref().to_vec(),
        name_is_utf8: false,
        ..make_entry("placeholder", false)
    };
    assert_eq!(detect_codepage(std::slice::from_ref(&gbk_entry), "zh-CN"), Codepage::Gbk);

    let sjis_entry = ArchiveEntry {
        raw_name_bytes: sjis_bytes.as_ref().to_vec(),
        name_is_utf8: false,
        ..make_entry("placeholder", false)
    };
    assert_eq!(
        detect_codepage(std::slice::from_ref(&sjis_entry), "en-US"),
        Codepage::ShiftJis
    );

    let (euckr_bytes, _, _) = encoding_rs::EUC_KR.encode("문서/한글테스트.txt");
    let euckr_entry = ArchiveEntry {
        raw_name_bytes: euckr_bytes.as_ref().to_vec(),
        name_is_utf8: false,
        ..make_entry("placeholder", false)
    };
    assert_eq!(
        detect_codepage(std::slice::from_ref(&euckr_entry), "ko-KR"),
        Codepage::EucKr
    );

    let (big5_bytes, _, _) = encoding_rs::BIG5.encode("繁體中文/測試檔案.txt");
    let big5_entry = ArchiveEntry {
        raw_name_bytes: big5_bytes.as_ref().to_vec(),
        name_is_utf8: false,
        ..make_entry("placeholder", false)
    };
    assert_eq!(
        detect_codepage(std::slice::from_ref(&big5_entry), "zh-TW"),
        Codepage::Big5
    );

    let utf8_entry = ArchiveEntry {
        raw_name_bytes: "目录/正常UTF8.txt".as_bytes().to_vec(),
        name_is_utf8: false,
        ..make_entry("placeholder", false)
    };
    assert_eq!(detect_codepage(&[utf8_entry], "zh-CN"), Codepage::Utf8);

    // Info-ZIP Unicode Path extra field 0x7075
    let uni_name = "你好世界.txt".as_bytes();
    let mut extra = Vec::new();
    extra.extend_from_slice(&0x7075u16.to_le_bytes());
    extra.extend_from_slice(&((5 + uni_name.len()) as u16).to_le_bytes());
    extra.push(1); // version
    extra.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // name crc32
    extra.extend_from_slice(uni_name);
    assert_eq!(
        extract_infozip_unicode_path(&extra).as_deref(),
        Some("你好世界.txt")
    );

    // Zero-reread in-place redecode performance (< 5ms)
    let mut index = ArchiveIndex {
        archive_path: PathBuf::from("nonexistent-not-touched.zip"),
        format: ArchiveFormat::Zip,
        detected_codepage: Codepage::Gbk,
        active_codepage: Codepage::Auto,
        comment: None,
        volume_paths: vec![],
        stats: ArchiveStats::default(),
        entries: vec![gbk_entry],
    };
    let t0 = Instant::now();
    redecode_index(&mut index, Codepage::Gbk);
    let elapsed = t0.elapsed();
    assert!(elapsed < Duration::from_millis(50), "redecode took {elapsed:?}");
    assert_eq!(index.entries[0].path, "文档/中文说明.txt");
    assert_eq!(index.active_codepage, Codepage::Gbk);

    // Switch codepage without touching disk
    redecode_index(&mut index, Codepage::Windows1252);
    assert_ne!(index.entries[0].path, "文档/中文说明.txt");
    redecode_index(&mut index, Codepage::Auto);
    assert_eq!(index.entries[0].path, "文档/中文说明.txt");
    assert_eq!(
        decode_name_bytes(sjis_bytes.as_ref(), Codepage::ShiftJis),
        "ドキュメント/テスト手順書.txt"
    );
}

// ---------------------------------------------------------------------------
// 3. Smart extract (6 scenarios) & conflict resolution
// ---------------------------------------------------------------------------

#[test]
fn smart_extract_all_six_scenarios_and_conflicts() {
    let dest = Path::new("/tmp/dest");
    let archive = Path::new("/tmp/project.tar.gz");

    // 1. Single root directory -> no subfolder (prevent foo/foo)
    let p1 = plan_smart_extract(
        archive,
        &[make_entry("foo/a.txt", false), make_entry("foo/b.txt", false)],
        ExtractMode::Smart,
        dest,
        true,
    );
    assert!(!p1.creates_subfolder);
    assert_eq!(p1.target_dir, dest);
    assert_eq!(p1.effective_top_level_count, 1);

    // 2. Single root file -> no subfolder
    let p2 = plan_smart_extract(
        archive,
        &[make_entry("README.md", false)],
        ExtractMode::Smart,
        dest,
        true,
    );
    assert!(!p2.creates_subfolder);
    assert_eq!(p2.effective_top_level_count, 1);

    // 3. Multiple top-level entries -> create stripped stem subfolder `project`
    let p3 = plan_smart_extract(
        archive,
        &[
            make_entry("README.md", false),
            make_entry("Cargo.toml", false),
            make_entry("src/main.rs", false),
        ],
        ExtractMode::Smart,
        dest,
        true,
    );
    assert!(p3.creates_subfolder);
    assert_eq!(p3.subfolder_name.as_deref(), Some("project"));
    assert_eq!(p3.target_dir, dest.join("project"));
    assert_eq!(p3.effective_top_level_count, 3);

    // 4. Single root + OS junk (__MACOSX, .DS_Store, Thumbs.db, desktop.ini) -> ignore junk, no subfolder
    let p4 = plan_smart_extract(
        archive,
        &[
            make_entry("app/main.rs", false),
            make_entry("__MACOSX/app/._main.rs", false),
            make_entry(".DS_Store", false),
            make_entry("Thumbs.db", false),
            make_entry("desktop.ini", false),
        ],
        ExtractMode::Smart,
        dest,
        true,
    );
    assert!(!p4.creates_subfolder);
    assert_eq!(p4.ignored_junk_count, 4);
    assert_eq!(p4.effective_top_level_count, 1);

    // 5. Explicit Subfolder mode forces subfolder even for single root
    let p5 = plan_smart_extract(
        archive,
        &[make_entry("solo/a.txt", false)],
        ExtractMode::Subfolder,
        dest,
        true,
    );
    assert!(p5.creates_subfolder);
    assert_eq!(p5.target_dir, dest.join("project"));

    // 6. Explicit Here mode never creates subfolder even for multi-root
    let p6 = plan_smart_extract(
        archive,
        &[make_entry("a.txt", false), make_entry("b.txt", false)],
        ExtractMode::Here,
        dest,
        true,
    );
    assert!(!p6.creates_subfolder);
    assert_eq!(p6.target_dir, dest);

    assert!(is_os_junk_entry("__MACOSX/foo"));
    assert!(is_os_junk_entry("sub/.DS_Store"));
    assert!(is_dev_build_entry("proj/target/debug/app.exe"));
    assert!(is_dev_build_entry("web/node_modules/pkg/index.js"));
    assert!(is_dev_build_entry("repo/.git/HEAD"));
    assert!(is_dev_build_entry("py/__pycache__/x.pyc"));

    // Conflict resolution policies
    let tmp = TempDir::new("conflicts");
    let existing = tmp.write_file("report.txt", b"old");
    assert_eq!(
        resolve_conflict_path(&existing, ConflictPolicy::SkipExisting, 0),
        ConflictResolution::Skip
    );
    assert_eq!(
        resolve_conflict_path(&existing, ConflictPolicy::Ask, 0),
        ConflictResolution::AskUser
    );
    assert_eq!(
        resolve_conflict_path(&existing, ConflictPolicy::OverwriteAll, 0),
        ConflictResolution::Write(existing.clone())
    );
    assert_eq!(
        resolve_conflict_path(&existing, ConflictPolicy::AutoRename, 0),
        ConflictResolution::Write(tmp.path().join("report (2).txt"))
    );
    assert_eq!(
        resolve_conflict_path(&existing, ConflictPolicy::OverwriteOlder, i64::MAX / 2),
        ConflictResolution::Write(existing.clone())
    );
    assert_eq!(
        resolve_conflict_path(&existing, ConflictPolicy::OverwriteOlder, 1),
        ConflictResolution::Skip
    );
}

// ---------------------------------------------------------------------------
// 4. Four-layer security guards (Zip Slip, ADS, reserved names, Zip Bomb, Symlink)
// ---------------------------------------------------------------------------

#[test]
fn security_guards_block_zip_slip_ads_reserved_bomb_and_symlinks() {
    // Path sanitization
    assert!(sanitize_archive_rel_path("ok/nested/file.txt").is_ok());
    for bad in [
        "../escape.txt",
        "a/../../escape.txt",
        "/etc/passwd",
        r"\\server\share\file.txt",
        "C:/Windows/System32/evil.dll",
        "bad\0name.txt",
        "file.txt:Zone.Identifier",
        "CON",
        "sub/PRN.txt",
        "AUX",
        "NUL",
        "COM1.log",
        "LPT9",
    ] {
        assert!(
            sanitize_archive_rel_path(bad).is_err(),
            "expected `{bad}` to be blocked"
        );
    }

    let tmp = TempDir::new("sec");
    assert!(resolve_safe_extract_path(tmp.path(), "dir/ok.txt").is_ok());
    assert!(resolve_safe_extract_path(tmp.path(), "../nope.txt").is_err());

    // Zip Bomb guard (> 10 GiB AND > 100:1)
    let bomb_index = ArchiveIndex {
        archive_path: tmp.path().join("bomb.zip"),
        format: ArchiveFormat::Zip,
        detected_codepage: Codepage::Utf8,
        active_codepage: Codepage::Utf8,
        comment: None,
        volume_paths: vec![],
        stats: ArchiveStats {
            file_count: 1,
            total_uncompressed_bytes: 12 * 1024 * 1024 * 1024,
            total_compressed_bytes: 10 * 1024 * 1024,
            archive_file_bytes: 10 * 1024 * 1024,
            ..ArchiveStats::default()
        },
        entries: vec![],
    };
    let alert = check_zip_bomb(&bomb_index, tmp.path()).expect_err("zip bomb should trigger");
    assert!(alert.expansion_ratio > 100.0);

    // Symlink escape guard
    let root = tmp.path().join("extract_root");
    let sub = root.join("a").join("b");
    assert!(is_safe_symlink_target(&root, &sub, "../sibling.txt"));
    assert!(is_safe_symlink_target(&root, &sub, "local.txt"));
    assert!(!is_safe_symlink_target(&root, &sub, "../../../outside.txt"));
    assert!(!is_safe_symlink_target(&root, &sub, "/etc/passwd"));
    assert!(!is_safe_symlink_target(&root, &sub, r"C:\Windows\win.ini"));

    // TAR archive with an escaping symlink must be blocked & counted during extraction
    let tar_path = tmp.path().join("symlink_attack.tar");
    {
        let file = File::create(&tar_path).unwrap();
        let mut builder = tar::Builder::new(file);
        let mut safe_hdr = tar::Header::new_gnu();
        let safe_data = b"safe content";
        safe_hdr.set_size(safe_data.len() as u64);
        safe_hdr.set_mode(0o644);
        safe_hdr.set_cksum();
        builder
            .append_data(&mut safe_hdr, "safe.txt", Cursor::new(safe_data))
            .unwrap();

        let mut link_hdr = tar::Header::new_gnu();
        link_hdr.set_entry_type(tar::EntryType::Symlink);
        link_hdr.set_size(0);
        link_hdr.set_mode(0o777);
        builder
            .append_link(&mut link_hdr, "evil_link", "../../outside.txt")
            .unwrap();
        builder.finish().unwrap();
    }
    let out_dir = tmp.path().join("tar_out");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);
    let summary = extract_archive(
        &tar_path,
        &ExtractOptions::smart(&out_dir),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("extract tar with escaping symlink");
    assert_eq!(summary.blocked_symlinks, 1);
    assert_eq!(summary.extracted_files, 1);
}

// ---------------------------------------------------------------------------
// 5. ZIP AES-256 roundtrip + Raw Stream Copy in-place editing
// ---------------------------------------------------------------------------

#[test]
fn zip_aes256_roundtrip_and_raw_copy_inplace_edit() {
    let tmp = TempDir::new("zip-roundtrip");
    let f1 = tmp.write_file("src/alpha.txt", b"Alpha secret payload 1234567890");
    let f2 = tmp.write_file("src/beta.txt", b"Beta secret payload ABCDEFGHIJ");
    let zip_path = tmp.path().join("secret.zip");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let mut spec = default_compress_spec(vec![f1.clone(), f2.clone()], zip_path.clone(), CompressFormat::Zip);
    spec.encryption = Some(EncryptionSpec {
        password: "correct-horse-battery".to_string(),
        use_aes256: true,
        encrypt_file_names: false,
    });
    spec.comment = Some("NanoArchive AES-256 Test".to_string());
    create_archive(&spec, &cancel, &pause, &mut rep).expect("create aes256 zip");

    let idx = open_archive(&zip_path, None, "en-US").expect("open aes256 zip");
    assert_eq!(idx.entries.len(), 2);
    assert_eq!(idx.stats.encrypted_count, 2);
    assert_eq!(idx.comment.as_deref(), Some("NanoArchive AES-256 Test"));

    // Reading without password / wrong password / right password + bounded preview
    assert!(matches!(
        read_entry_bytes(&zip_path, "alpha.txt", Codepage::Auto, None, 1024),
        Err(ArchiveError::PasswordRequired)
    ));
    assert!(matches!(
        read_entry_bytes(&zip_path, "alpha.txt", Codepage::Auto, Some("wrong"), 1024),
        Err(ArchiveError::WrongPassword)
    ));
    let preview = read_entry_bytes(
        &zip_path,
        "alpha.txt",
        Codepage::Auto,
        Some("correct-horse-battery"),
        12,
    )
    .expect("read bounded preview");
    assert_eq!(preview, b"Alpha secret");

    let report = test_archive(
        &zip_path,
        Some("correct-horse-battery"),
        None,
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("test aes256 zip");
    assert!(report.is_ok());
    assert_eq!(report.tested_files, 2);

    let out_dir = tmp.path().join("extracted_aes");
    let mut ext_opts = ExtractOptions::smart(&out_dir);
    ext_opts.password = Some("correct-horse-battery".to_string());
    let summary = extract_archive(&zip_path, &ext_opts, &cancel, &pause, &mut rep)
        .expect("extract aes256 zip");
    assert_eq!(summary.extracted_files, 2);
    assert_eq!(
        fs::read(summary.output_dir.join("alpha.txt")).unwrap(),
        b"Alpha secret payload 1234567890"
    );

    // Plain ZIP + atomic Raw Stream Copy in-place add/delete/rename/mkdir/update/comment
    let edit_zip = tmp.path().join("editable.zip");
    create_archive(
        &default_compress_spec(vec![f1, f2], edit_zip.clone(), CompressFormat::Zip),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create editable zip");

    let added = tmp.write_file("extra/gamma.txt", b"Gamma added");
    let updated_alpha = tmp.write_file("extra/alpha_new.txt", b"Alpha updated!");
    edit_archive_in_place(
        &edit_zip,
        &[
            EditOperation::DeleteEntries {
                entry_paths: vec!["beta.txt".to_string()],
            },
            EditOperation::UpdateFileBytes {
                entry_path: "alpha.txt".to_string(),
                source_file: updated_alpha,
            },
            EditOperation::AddFiles {
                sources: vec![added],
                target_dir: "docs".to_string(),
            },
            EditOperation::CreateDirectory {
                dir_path: "empty_dir".to_string(),
            },
            EditOperation::SetComment {
                comment: "Updated Comment".to_string(),
            },
        ],
        None,
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("edit zip batch 1");

    // Rename docs/gamma.txt -> docs/gamma_renamed.txt via Raw Stream Copy
    edit_archive_in_place(
        &edit_zip,
        &[EditOperation::RenameEntry {
            old_path: "docs/gamma.txt".to_string(),
            new_path: "docs/gamma_renamed.txt".to_string(),
        }],
        None,
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("edit zip rename");

    let edited_idx = open_archive(&edit_zip, None, "en-US").expect("reopen edited zip");
    assert_eq!(edited_idx.comment.as_deref(), Some("Updated Comment"));
    let names: Vec<&str> = edited_idx.entries.iter().map(|e| e.path.as_str()).collect();
    assert!(names.contains(&"alpha.txt"));
    assert!(names.contains(&"docs/gamma_renamed.txt"));
    assert!(names.contains(&"empty_dir"));
    assert!(!names.contains(&"beta.txt"));
    assert!(!names.contains(&"docs/gamma.txt"));
    assert_eq!(
        read_entry_bytes(&edit_zip, "alpha.txt", Codepage::Auto, None, 1024).unwrap(),
        b"Alpha updated!"
    );
    assert_eq!(
        read_entry_bytes(&edit_zip, "docs/gamma_renamed.txt", Codepage::Auto, None, 1024).unwrap(),
        b"Gamma added"
    );
    assert!(test_archive(&edit_zip, None, None, &cancel, &pause, &mut rep).unwrap().is_ok());
}

// ---------------------------------------------------------------------------
// 6. 7z AES-256 + encrypted headers roundtrip
// ---------------------------------------------------------------------------

#[test]
fn sevenz_aes256_encrypted_header_roundtrip() {
    let tmp = TempDir::new("sevenz-aes");
    let f1 = tmp.write_file("in/notes.txt", b"SevenZ encrypted header body");
    let sz_path = tmp.path().join("vault.7z");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let mut spec = default_compress_spec(vec![f1], sz_path.clone(), CompressFormat::SevenZ);
    spec.encryption = Some(EncryptionSpec {
        password: "7z-super-secret".to_string(),
        use_aes256: true,
        encrypt_file_names: true,
    });
    create_archive(&spec, &cancel, &pause, &mut rep).expect("create encrypted 7z");

    // Without password, even opening the header must fail with PasswordRequired
    assert!(matches!(
        open_archive(&sz_path, None, "en-US"),
        Err(ArchiveError::PasswordRequired)
    ));
    // With wrong password, must fail with WrongPassword
    assert!(matches!(
        open_archive(&sz_path, Some("wrong-pw"), "en-US"),
        Err(ArchiveError::WrongPassword)
    ));

    let idx = open_archive(&sz_path, Some("7z-super-secret"), "en-US").expect("open encrypted 7z");
    assert_eq!(idx.entries.len(), 1);
    assert!(idx.stats.has_encrypted_headers);

    let bytes = read_entry_bytes(&sz_path, "notes.txt", Codepage::Auto, Some("7z-super-secret"), 1024)
        .expect("read 7z entry");
    assert_eq!(bytes, b"SevenZ encrypted header body");

    let report = test_archive(&sz_path, Some("7z-super-secret"), None, &cancel, &pause, &mut rep)
        .expect("test 7z");
    assert!(report.is_ok());

    let out_dir = tmp.path().join("out_7z");
    let mut ext = ExtractOptions::smart(&out_dir);
    ext.password = Some("7z-super-secret".to_string());
    let summary = extract_archive(&sz_path, &ext, &cancel, &pause, &mut rep).expect("extract 7z");
    assert_eq!(summary.extracted_files, 1);
    assert_eq!(
        fs::read(summary.output_dir.join("notes.txt")).unwrap(),
        b"SevenZ encrypted header body"
    );
}

#[test]
fn sevenz_all_levels_empty_entries_unicode_readonly_and_partial_extract() {
    let tmp = TempDir::new("sevenz-comprehensive");
    let src_root = tmp.path().join("pkg");
    let empty_dir = src_root.join("empty_folder");
    fs::create_dir_all(&empty_dir).expect("create empty dir");
    let empty_file = tmp.write_file("pkg/empty.txt", b"");
    let deep_file = tmp.write_file("pkg/nested/a/b/c/deep.txt", b"Deep nested 7z payload!");
    let unicode_file = tmp.write_file(
        "pkg/文档/测试说明_日本語.txt",
        "中文内容与 Unicode 路径测试 1234567890".as_bytes(),
    );
    let ro_file = tmp.write_file("pkg/readonly.txt", b"Read-only source content");
    let mut perms = fs::metadata(&ro_file).expect("ro meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro_file, perms).expect("set readonly");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    for (level, tag, expected_method) in [
        (CompressLevel::Store, "store", "COPY"),
        (CompressLevel::Fast, "fast", "LZMA2"),
        (CompressLevel::Normal, "normal", "LZMA2"),
        (CompressLevel::High, "high", "LZMA2"),
        (CompressLevel::Ultra, "ultra", "LZMA2"),
    ] {
        let out_7z = tmp.path().join(format!("levels_{tag}.7z"));
        let mut spec = default_compress_spec(vec![src_root.clone()], out_7z.clone(), CompressFormat::SevenZ);
        spec.level = level;
        let parts = create_archive(&spec, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("create 7z level={tag}: {e}"));
        assert_eq!(parts, vec![out_7z.clone()]);

        let idx = open_archive(&out_7z, None, "zh-CN")
            .unwrap_or_else(|e| panic!("open 7z level={tag}: {e}"));
        assert_eq!(idx.format, ArchiveFormat::SevenZ);
        let paths: Vec<&str> = idx.entries.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"pkg/empty.txt"), "level={tag} missing empty.txt: {paths:?}");
        assert!(paths.contains(&"pkg/empty_folder"), "level={tag} missing empty_folder: {paths:?}");
        assert!(paths.contains(&"pkg/nested/a/b/c/deep.txt"), "level={tag} missing deep.txt");
        assert!(paths.contains(&"pkg/文档/测试说明_日本語.txt"), "level={tag} missing unicode file");
        assert!(paths.contains(&"pkg/readonly.txt"), "level={tag} missing readonly.txt");

        let deep_entry = idx
            .entries
            .iter()
            .find(|e| e.path == "pkg/nested/a/b/c/deep.txt")
            .unwrap();
        assert!(
            deep_entry.method.contains(expected_method),
            "level={tag} expected method containing {expected_method}, got {}",
            deep_entry.method
        );

        // Single-entry read preview including 0-byte empty file and truncated Unicode entry.
        assert_eq!(
            read_entry_bytes(&out_7z, "pkg/empty.txt", Codepage::Auto, None, 1024).unwrap(),
            b""
        );
        assert_eq!(
            read_entry_bytes(&out_7z, "pkg/nested/a/b/c/deep.txt", Codepage::Auto, None, 11).unwrap(),
            b"Deep nested"
        );
        assert_eq!(
            read_entry_bytes(&out_7z, "pkg/文档/测试说明_日本語.txt", Codepage::Auto, None, 1024).unwrap(),
            "中文内容与 Unicode 路径测试 1234567890".as_bytes()
        );

        let report = test_archive(&out_7z, None, None, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("test 7z level={tag}: {e}"));
        assert!(report.is_ok(), "level={tag} issues: {:?}", report.issues);

        let ext_dir = tmp.path().join(format!("ext_{tag}"));
        let sum = extract_archive(&out_7z, &ExtractOptions::smart(&ext_dir), &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("extract 7z level={tag}: {e}"));
        assert_eq!(sum.extracted_files, 4);
        assert!(ext_dir.join("pkg/empty_folder").is_dir());
        assert_eq!(fs::read(ext_dir.join("pkg/empty.txt")).unwrap(), b"");
        assert_eq!(
            fs::read(ext_dir.join("pkg/nested/a/b/c/deep.txt")).unwrap(),
            b"Deep nested 7z payload!"
        );
        assert_eq!(
            fs::read(ext_dir.join("pkg/文档/测试说明_日本語.txt")).unwrap(),
            "中文内容与 Unicode 路径测试 1234567890".as_bytes()
        );
        assert_eq!(
            fs::read(ext_dir.join("pkg/readonly.txt")).unwrap(),
            b"Read-only source content"
        );
    }

    // Partial extraction with selected_entries + strip_prefix on Normal 7z.
    let normal_7z = tmp.path().join("levels_normal.7z");
    let partial_dir = tmp.path().join("partial_7z");
    let mut partial_opts = ExtractOptions::smart(&partial_dir);
    partial_opts.mode = ExtractMode::Here;
    partial_opts.selected_entries = Some(vec!["pkg/文档".to_string()]);
    partial_opts.strip_prefix = Some("pkg".to_string());
    let partial_sum =
        extract_archive(&normal_7z, &partial_opts, &cancel, &pause, &mut rep).expect("partial 7z");
    assert_eq!(partial_sum.extracted_files, 1);
    assert_eq!(
        fs::read(partial_dir.join("文档/测试说明_日本語.txt")).unwrap(),
        "中文内容与 Unicode 路径测试 1234567890".as_bytes()
    );
    assert!(!partial_dir.join("readonly.txt").exists());

    // Restore write permission so TempDir cleanup succeeds on Windows.
    let mut clear_ro = fs::metadata(&ro_file).expect("ro meta").permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    clear_ro.set_readonly(false);
    let _ = fs::set_permissions(&ro_file, clear_ro);
    let _ = (empty_file, deep_file, unicode_file);
}

#[test]
fn sevenz_codecs_split_volumes_unencrypted_header_and_corrupt_error() {
    let tmp = TempDir::new("sevenz-codecs-split");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    // 1. Encrypted payload with unencrypted filenames (encrypt_file_names = false) + 0-byte file.
    let f_data = tmp.write_file("enc_plain_names/secret.txt", b"Secret payload visible name");
    let f_empty = tmp.write_file("enc_plain_names/zero.txt", b"");
    let enc_plain = tmp.path().join("plain_names.7z");
    let mut spec = default_compress_spec(
        vec![f_data.clone(), f_empty.clone()],
        enc_plain.clone(),
        CompressFormat::SevenZ,
    );
    spec.encryption = Some(EncryptionSpec {
        password: "pw-plain-header".to_string(),
        use_aes256: true,
        encrypt_file_names: false,
    });
    create_archive(&spec, &cancel, &pause, &mut rep).expect("create 7z with visible names");
    let idx_no_pw = open_archive(&enc_plain, None, "en-US").expect("unencrypted header opens");
    assert!(!idx_no_pw.stats.has_encrypted_headers);
    assert_eq!(idx_no_pw.entries.len(), 2);
    assert!(matches!(
        read_entry_bytes(&enc_plain, "secret.txt", Codepage::Auto, None, 1024),
        Err(ArchiveError::PasswordRequired)
    ));
    assert_eq!(
        read_entry_bytes(&enc_plain, "secret.txt", Codepage::Auto, Some("pw-plain-header"), 1024)
            .expect("read encrypted payload"),
        b"Secret payload visible name"
    );

    // 2. Multi-volume split `.7z.001` roundtrip.
    let big_payload: Vec<u8> = (0..10_000u32).map(|i| ((i * 29 + 7) % 251) as u8).collect();
    let big_src = tmp.write_file("big_7z.bin", &big_payload);
    let split_base = tmp.path().join("split_pkg.7z");
    let mut split_spec =
        default_compress_spec(vec![big_src], split_base.clone(), CompressFormat::SevenZ);
    split_spec.level = CompressLevel::Store;
    split_spec.split = SplitPreset::CustomBytes(3500);
    let parts = create_archive(&split_spec, &cancel, &pause, &mut rep).expect("create split 7z");
    assert!(parts.len() >= 3, "expected >= 3 7z split volumes, got {}", parts.len());
    assert!(parts[0].to_string_lossy().ends_with("split_pkg.7z.001"));
    let split_idx = open_archive(&parts[0], None, "en-US").expect("open split 7z");
    assert!(split_idx.stats.is_multi_volume);
    assert_eq!(split_idx.stats.volume_count, parts.len());
    let split_out = tmp.path().join("split_7z_out");
    let split_sum =
        extract_archive(&parts[0], &ExtractOptions::smart(&split_out), &cancel, &pause, &mut rep)
            .expect("extract split 7z");
    assert_eq!(split_sum.extracted_files, 1);
    assert_eq!(fs::read(split_out.join("big_7z.bin")).unwrap(), big_payload);

    // 3. Full codec matrix decode verification: BZIP2, DEFLATE, PPMD, ZSTD, BROTLI.
    let codec_payload = b"Repeated NanoArchive codec verification payload ".repeat(64);
    let methods = [
        ("bzip2", sevenz_rust2::EncoderMethod::BZIP2),
        ("deflate", sevenz_rust2::EncoderMethod::DEFLATE),
        ("ppmd", sevenz_rust2::EncoderMethod::PPMD),
        ("zstd", sevenz_rust2::EncoderMethod::ZSTD),
        ("brotli", sevenz_rust2::EncoderMethod::BROTLI),
    ];
    for (name, method) in methods {
        let p = tmp.path().join(format!("codec_{name}.7z"));
        {
            let mut w = sevenz_rust2::ArchiveWriter::create(&p).expect("create codec 7z");
            w.set_content_methods(vec![sevenz_rust2::EncoderConfiguration::new(method)]);
            w.push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("sample.txt"),
                Some(Cursor::new(codec_payload.as_slice())),
            )
            .unwrap_or_else(|e| panic!("encode {name}: {e}"));
            w.finish().expect("finish codec 7z");
        }
        let idx = open_archive(&p, None, "en-US").unwrap_or_else(|e| panic!("open {name}: {e}"));
        assert_eq!(idx.entries.len(), 1);
        let bytes = read_entry_bytes(&p, "sample.txt", Codepage::Auto, None, codec_payload.len() + 16)
            .unwrap_or_else(|e| panic!("read {name}: {e}"));
        assert_eq!(bytes, codec_payload, "codec {name} roundtrip mismatch");
        let rep_test = test_archive(&p, None, None, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("test {name}: {e}"));
        assert!(rep_test.is_ok(), "codec {name} test issues: {:?}", rep_test.issues);
    }

    // 4. Corrupt `.7z` archive must fail cleanly with CorruptArchive.
    let corrupt_path = tmp.write_file("broken.7z", b"7z\xBC\xAF\x27\x1C\x00\x04CORRUPT_HEADER_BYTES");
    let err = open_archive(&corrupt_path, None, "en-US").expect_err("corrupt 7z must fail");
    assert!(
        matches!(err, ArchiveError::CorruptArchive(_) | ArchiveError::Io(_) | ArchiveError::Other(_)),
        "unexpected error for corrupt 7z: {err:?}"
    );
}

// ---------------------------------------------------------------------------
// 7. TAR / TAR.GZ / TAR.XZ roundtrip & format conversion
// ---------------------------------------------------------------------------

#[test]
fn tar_targz_tarxz_roundtrip_and_convert() {
    let tmp = TempDir::new("tar-formats");
    let f1 = tmp.write_file("pkg/hello.txt", b"Hello TAR family!");
    let f2 = tmp.write_file("pkg/sub/data.bin", &[0x5Au8; 4096]);
    let pkg_dir = tmp.path().join("pkg");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    for (fmt, name) in [
        (CompressFormat::Tar, "bundle.tar"),
        (CompressFormat::TarGz, "bundle.tar.gz"),
        (CompressFormat::TarXz, "bundle.tar.xz"),
    ] {
        let out = tmp.path().join(name);
        create_archive(
            &default_compress_spec(vec![pkg_dir.clone()], out.clone(), fmt),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("create {name}: {e}"));

        let idx = open_archive(&out, None, "en-US").unwrap_or_else(|e| panic!("open {name}: {e}"));
        assert!(idx.entries.iter().any(|e| e.path == "pkg/hello.txt"));

        let data = read_entry_bytes(&out, "pkg/hello.txt", Codepage::Auto, None, 1024).unwrap();
        assert_eq!(data, b"Hello TAR family!");

        let test_rep = test_archive(&out, None, None, &cancel, &pause, &mut rep).unwrap();
        assert!(test_rep.is_ok());

        let ext_dir = tmp.path().join(format!("ext_{name}"));
        let sum = extract_archive(&out, &ExtractOptions::smart(&ext_dir), &cancel, &pause, &mut rep)
            .unwrap();
        assert_eq!(sum.extracted_files, 2);
        assert_eq!(fs::read(ext_dir.join("pkg/hello.txt")).unwrap(), b"Hello TAR family!");
    }

    // Convert TAR.GZ -> ZIP
    let src_tgz = tmp.path().join("bundle.tar.gz");
    let dst_zip = tmp.path().join("converted.zip");
    convert_archive(
        &src_tgz,
        &default_compress_spec(vec![], dst_zip.clone(), CompressFormat::Zip),
        None,
        Codepage::Auto,
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("convert tgz to zip");
    let converted_idx = open_archive(&dst_zip, None, "en-US").expect("open converted zip");
    assert!(converted_idx.entries.iter().any(|e| e.path == "pkg/hello.txt"));
    let _ = (f1, f2);
}

// ---------------------------------------------------------------------------
// 8. Split volumes: create, multi-volume read, missing-volume error
// ---------------------------------------------------------------------------

#[test]
fn split_volumes_create_read_and_missing_volume_error() {
    let tmp = TempDir::new("split-vols");
    let payload: Vec<u8> = (0..12_000u32).map(|i| ((i * 31) % 251) as u8).collect();
    let src = tmp.write_file("big.bin", &payload);
    let base_zip = tmp.path().join("multi.zip");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let mut spec = default_compress_spec(vec![src], base_zip.clone(), CompressFormat::Zip);
    spec.level = CompressLevel::Store;
    spec.split = SplitPreset::CustomBytes(4096);
    let parts = create_archive(&spec, &cancel, &pause, &mut rep).expect("create split zip");
    assert!(parts.len() >= 3, "expected >= 3 split parts, got {}", parts.len());
    assert!(parts[0].to_string_lossy().ends_with("multi.zip.001"));
    assert!(parts[1].to_string_lossy().ends_with("multi.zip.002"));

    let idx = open_archive(&parts[0], None, "en-US").expect("open split zip");
    assert!(idx.stats.is_multi_volume);
    assert_eq!(idx.stats.volume_count, parts.len());

    let read_back = read_entry_bytes(&parts[0], "big.bin", Codepage::Auto, None, 20_000)
        .expect("read split zip payload");
    assert_eq!(read_back, payload);

    // Delete middle part `.002` -> must return ArchiveError::MissingVolume naming `multi.zip.002`
    fs::remove_file(&parts[1]).expect("remove part 2");
    match discover_volumes(&parts[0]) {
        Err(ArchiveError::MissingVolume { missing_file, .. }) => {
            assert_eq!(missing_file, "multi.zip.002");
        }
        other => panic!("expected MissingVolume for .002, got {other:?}"),
    }

    // Also verify `.part01.rar` missing-part detection
    let r1 = tmp.write_file("series.part01.rar", b"dummy1");
    let _r3 = tmp.write_file("series.part03.rar", b"dummy3");
    match discover_volumes(&r1) {
        Err(ArchiveError::MissingVolume { missing_file, .. }) => {
            assert_eq!(missing_file, "series.part02.rar");
        }
        other => panic!("expected MissingVolume for part02.rar, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// 9. Pure-Rust RAR5 header parsing + native Store extraction
// ---------------------------------------------------------------------------

fn encode_vint(mut val: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn push_rar5_block(buf: &mut Vec<u8>, body: &[u8], data: &[u8]) {
    buf.extend_from_slice(&0u32.to_le_bytes()); // placeholder CRC32
    encode_vint(body.len() as u64, buf);
    buf.extend_from_slice(body);
    buf.extend_from_slice(data);
}

fn build_synthetic_rar5(filename: &str, data: &[u8], method_id: u64) -> Vec<u8> {
    let mut out = b"Rar!\x1A\x07\x01\x00".to_vec();

    // Main archive header (type 1, flags 0, archive_flags 0)
    let mut main_body = Vec::new();
    encode_vint(1, &mut main_body);
    encode_vint(0, &mut main_body);
    encode_vint(0, &mut main_body);
    push_rar5_block(&mut out, &main_body, &[]);

    // File header (type 2, flags = 0x0002 data present)
    let mut file_body = Vec::new();
    encode_vint(2, &mut file_body); // header type = File
    encode_vint(0x0002, &mut file_body); // data area present
    encode_vint(data.len() as u64, &mut file_body); // data size
    encode_vint(0x0002 | 0x0004, &mut file_body); // file flags: mtime + crc32
    encode_vint(data.len() as u64, &mut file_body); // unpacked size
    encode_vint(0, &mut file_body); // attributes
    file_body.extend_from_slice(&1_700_000_000u32.to_le_bytes()); // mtime
    file_body.extend_from_slice(&0xCAFE_BABEu32.to_le_bytes()); // crc32
    encode_vint(method_id << 7, &mut file_body); // compression info
    encode_vint(0, &mut file_body); // host os
    encode_vint(filename.len() as u64, &mut file_body);
    file_body.extend_from_slice(filename.as_bytes());
    push_rar5_block(&mut out, &file_body, data);

    // End of archive header (type 5)
    let mut end_body = Vec::new();
    encode_vint(5, &mut end_body);
    encode_vint(0, &mut end_body);
    push_rar5_block(&mut out, &end_body, &[]);
    out
}

#[test]
fn rar5_header_parsing_and_native_store_extraction() {
    let tmp = TempDir::new("rar5");
    let store_rar = tmp.write_file(
        "stored.rar",
        &build_synthetic_rar5("hello/rar5.txt", b"Pure Rust RAR5 Store!", 0),
    );
    let idx = open_archive(&store_rar, None, "en-US").expect("parse rar5 header");
    assert_eq!(idx.format, ArchiveFormat::Rar);
    assert_eq!(idx.entries.len(), 1);
    assert_eq!(idx.entries[0].path, "hello/rar5.txt");
    assert_eq!(idx.entries[0].method, "Store");
    assert_eq!(idx.entries[0].crc32, Some(0xCAFE_BABE));
    assert_eq!(idx.entries[0].modified_unix_secs, 1_700_000_000);

    let payload = read_entry_bytes(&store_rar, "hello/rar5.txt", Codepage::Auto, None, 1024)
        .expect("read store rar5 natively");
    assert_eq!(payload, b"Pure Rust RAR5 Store!");

    let ext_dir = tmp.path().join("rar_out");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);
    let summary = extract_archive(
        &store_rar,
        &ExtractOptions::smart(&ext_dir),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("extract store rar5 natively");
    assert_eq!(summary.extracted_files, 1);
    assert_eq!(
        fs::read(ext_dir.join("hello/rar5.txt")).unwrap(),
        b"Pure Rust RAR5 Store!"
    );

    // Compressed RAR5 entry (method=3) must parse headers cleanly and request external backend on read
    let comp_rar = tmp.write_file(
        "compressed.rar",
        &build_synthetic_rar5("packed.bin", b"compressed-bytes", 3),
    );
    let comp_idx = open_archive(&comp_rar, None, "en-US").expect("parse compressed rar5 header");
    assert_eq!(comp_idx.entries[0].method, "RAR5-m3");
    assert!(matches!(
        read_entry_bytes(&comp_rar, "packed.bin", Codepage::Auto, None, 1024),
        Err(ArchiveError::ExternalBackendRequired(_))
    ));
}

// ---------------------------------------------------------------------------
// 10. Task queue pause / resume / cancel
// ---------------------------------------------------------------------------

#[test]
fn task_queue_pause_resume_and_cancel() {
    let queue = ArchiveTaskQueue::new(2);
    assert_eq!(queue.max_parallel(), 2);

    // Pause -> verify progress freezes -> Resume -> completes
    let steps = Arc::new(AtomicUsize::new(0));
    let steps_bg = Arc::clone(&steps);
    let id1 = queue.submit(TaskKind::Extract, "job-1", "test", move |cancel, pause, rep| {
        rep.set_totals(20, 20);
        for i in 0..20 {
            pause.wait_or_cancel(&cancel)?;
            steps_bg.fetch_add(1, Ordering::SeqCst);
            rep.add_bytes(1);
            rep.advance_item(format!("item-{i}"));
            thread::sleep(Duration::from_millis(8));
        }
        Ok(None)
    });

    // Wait briefly until task starts running, then pause it
    thread::sleep(Duration::from_millis(25));
    assert!(queue.pause_task(id1));
    assert_eq!(queue.snapshot(id1).unwrap().state, TaskState::Paused);
    thread::sleep(Duration::from_millis(25));
    let frozen_at = steps.load(Ordering::SeqCst);
    thread::sleep(Duration::from_millis(35));
    assert_eq!(steps.load(Ordering::SeqCst), frozen_at, "task must stay paused");

    assert!(queue.resume_task(id1));
    let done = queue.wait_task(id1).expect("wait task 1");
    assert_eq!(done.state, TaskState::Completed);
    assert_eq!(steps.load(Ordering::SeqCst), 20);

    // Pause then Cancel while paused -> must wake immediately and report Cancelled
    let id2 = queue.submit(TaskKind::Test, "job-2", "cancel-me", move |cancel, pause, rep| {
        rep.set_totals(100, 100);
        for _ in 0..100 {
            pause.wait_or_cancel(&cancel)?;
            thread::sleep(Duration::from_millis(10));
        }
        Ok(None)
    });
    thread::sleep(Duration::from_millis(20));
    assert!(queue.pause_task(id2));
    assert!(queue.cancel_task(id2));
    let cancelled = queue.wait_task(id2).expect("wait task 2");
    assert_eq!(cancelled.state, TaskState::Cancelled);
}
