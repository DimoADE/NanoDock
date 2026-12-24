//! Integration tests for format detection, dispatch, model invariants, `ArchiveTaskQueue`,
//! `external_probe`, and multi-volume I/O (`volumes`).

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use flate2::Compression;
use flate2::write::GzEncoder;
use lzma_rust2::{XzOptions, XzWriter};
use shell_archive::codecs::external_probe::{
    detect_installed_archive_tools, parse_7z_slt_output, probe_external_7z,
    validate_external_7z_entries,
};
use shell_archive::codecs::{
    convert_archive, create_archive, edit_archive_in_place, extract_archive, open_archive,
    read_entry_bytes, test_archive,
};
use shell_archive::detect::{
    detect_archive_format, detect_format_from_bytes, detect_format_from_path, is_supported_archive,
    strip_archive_stem,
};
use shell_archive::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveStats, Codepage, CompressFormat,
    CompressLevel, CompressSpec, ConflictPolicy, EditOperation, ExtractOptions, SplitPreset,
    TaskKind, TaskSnapshot, TaskState,
};
use shell_archive::ops::queue::{ArchiveTaskQueue, CancelToken, PauseFlag, ProgressReporter};
use shell_archive::ops::{
    enqueue_compress, enqueue_convert, enqueue_edit, enqueue_extract, enqueue_test, run_convert,
};
use shell_archive::volumes::{MultiVolumeReader, SplitWriter, discover_volumes};

/// Verified pure bzip2 stream encoding `b"Hello NanoArchive BZIP2 stream payload!\nLine 2: 0123456789\n"`.
const SINGLE_BZ2_BYTES: &[u8] = &[
    0x42, 0x5A, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0x65, 0x14, 0x89, 0xD3, 0x00, 0x00,
    0x0C, 0x5F, 0x80, 0x00, 0x10, 0x60, 0x00, 0x7F, 0xF0, 0x30, 0x65, 0x40, 0x10, 0x2E, 0x67, 0xDD,
    0x20, 0x20, 0x00, 0x48, 0xC6, 0x9E, 0xA6, 0x83, 0xD4, 0xDA, 0x83, 0xD4, 0x07, 0xA8, 0xD1, 0xE8,
    0x80, 0x52, 0x64, 0x62, 0x69, 0x90, 0xC4, 0xC8, 0xC1, 0x34, 0x68, 0xC7, 0x01, 0x24, 0x8B, 0xD0,
    0xF1, 0x58, 0xEC, 0xE0, 0x69, 0x5B, 0x75, 0xF8, 0x1D, 0x05, 0x51, 0xA3, 0x26, 0xD7, 0x46, 0x9A,
    0x42, 0x2F, 0x8F, 0xA1, 0xCA, 0xAC, 0x07, 0xBF, 0x87, 0xC6, 0x06, 0x98, 0x2B, 0xEB, 0x0A, 0xC5,
    0x2D, 0xC5, 0xDC, 0x91, 0x4E, 0x14, 0x24, 0x19, 0x45, 0x22, 0x74, 0xC0,
];

/// Verified USTAR `.tar.bz2` archive for magic-byte + ustar refinement detection.
const TAR_BZ2_BYTES: &[u8] = &[
    0x42, 0x5A, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0x5A, 0x61, 0xA4, 0x8B, 0x00, 0x00,
    0xB0, 0x7F, 0x83, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xB0, 0x42, 0x94, 0x10, 0x76,
    0x27, 0x9E, 0x40, 0x00, 0x02, 0x00, 0x00, 0x8C, 0x08, 0x30, 0x00, 0xBB, 0x5A, 0x22, 0x93, 0x6A,
    0x62, 0x03, 0x10, 0x03, 0x46, 0x9A, 0x00, 0x00, 0x00, 0x01, 0x91, 0xA6, 0x80, 0x19, 0x19, 0x18,
    0x98, 0x64, 0xD0, 0x0D, 0x00, 0x19, 0x0C, 0x4C, 0x99, 0x00, 0x1A, 0x62, 0x30, 0x4C, 0x9A, 0x64,
    0x68, 0x0D, 0x34, 0x00, 0x32, 0x60, 0x4A, 0x22, 0x53, 0xD4, 0x68, 0x62, 0x34, 0x01, 0x82, 0x69,
    0x88, 0x68, 0x32, 0x03, 0x26, 0x9A, 0x7A, 0x08, 0x31, 0x30, 0x8D, 0x30, 0x9A, 0x1F, 0xA9, 0x8B,
    0x2F, 0x68, 0xE1, 0x45, 0x9E, 0xA8, 0x88, 0x9E, 0x8F, 0x82, 0x08, 0x78, 0x19, 0x4A, 0xA6, 0xB8,
    0x56, 0x85, 0xB2, 0x29, 0xA6, 0x20, 0x83, 0xA2, 0x34, 0x22, 0xCA, 0x8B, 0x48, 0x1A, 0x60, 0x81,
    0x50, 0x2A, 0xA1, 0x89, 0x5A, 0xBD, 0x81, 0x46, 0x1E, 0xC9, 0x04, 0xDA, 0x28, 0xBB, 0x77, 0x2E,
    0xDE, 0xBF, 0x83, 0x0E, 0x2C, 0x65, 0x81, 0xF7, 0x4E, 0x5C, 0x86, 0x9C, 0x7E, 0x6C, 0xE8, 0x22,
    0x92, 0x6A, 0x68, 0xAB, 0x7F, 0xEB, 0x1C, 0x1F, 0x6C, 0x23, 0x1D, 0x68, 0x26, 0xE9, 0xE4, 0xC0,
    0x43, 0x0F, 0xCB, 0xC0, 0x56, 0x52, 0xD3, 0xEF, 0xD4, 0x8E, 0xC1, 0xAA, 0xB5, 0x31, 0x30, 0x7B,
    0x50, 0x64, 0x00, 0x98, 0x85, 0x00, 0x38, 0x90, 0xA7, 0x2E, 0x7D, 0x3A, 0xF6, 0xEF, 0xE1, 0x63,
    0x9C, 0x86, 0x0A, 0x9C, 0xB0, 0x81, 0x53, 0xDE, 0x02, 0xED, 0x3F, 0xFE, 0xE2, 0x0C, 0x05, 0x46,
    0xDB, 0x06, 0x19, 0xB1, 0x08, 0x0B, 0x20, 0x7F, 0xE8, 0x83, 0x61, 0x1A, 0xCD, 0x15, 0xCD, 0x71,
    0xB0, 0xBA, 0xA3, 0x88, 0xDB, 0x42, 0x20, 0x68, 0x17, 0x72, 0x45, 0x38, 0x50, 0x90, 0x5A, 0x61,
    0xA4, 0x8B,
];

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanoarchive-qp-{}-{}-{tag}",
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

fn compress_spec(sources: Vec<PathBuf>, output_path: PathBuf, format: CompressFormat) -> CompressSpec {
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

// ===========================================================================
// Section 1: Format detection & stem stripping (4 tests)
// ===========================================================================

#[test]
fn detect_format_extension_matrix_all_supported_and_unknown() {
    let cases = [
        ("a.zip", Some(ArchiveFormat::Zip)),
        ("A.ZIPX", Some(ArchiveFormat::Zip)),
        ("comic.cbz", Some(ArchiveFormat::Zip)),
        ("lib.jar", Some(ArchiveFormat::Zip)),
        ("app.apk", Some(ArchiveFormat::Zip)),
        ("book.epub", Some(ArchiveFormat::Zip)),
        ("pkg.whl", Some(ArchiveFormat::Zip)),
        ("bundle.z01", Some(ArchiveFormat::Zip)),
        ("bundle.zip.001", Some(ArchiveFormat::Zip)),
        ("a.7z", Some(ArchiveFormat::SevenZ)),
        ("comic.cb7", Some(ArchiveFormat::SevenZ)),
        ("split.7z.001", Some(ArchiveFormat::SevenZ)),
        ("a.rar", Some(ArchiveFormat::Rar)),
        ("comic.cbr", Some(ArchiveFormat::Rar)),
        ("movie.part01.rar", Some(ArchiveFormat::Rar)),
        ("a.tar", Some(ArchiveFormat::Tar)),
        ("a.tar.gz", Some(ArchiveFormat::TarGz)),
        ("a.tgz", Some(ArchiveFormat::TarGz)),
        ("a.tar.bz2", Some(ArchiveFormat::TarBz2)),
        ("a.tbz2", Some(ArchiveFormat::TarBz2)),
        ("a.tar.xz", Some(ArchiveFormat::TarXz)),
        ("a.txz", Some(ArchiveFormat::TarXz)),
        ("a.tar.zst", Some(ArchiveFormat::TarZst)),
        ("a.tzst", Some(ArchiveFormat::TarZst)),
        ("log.gz", Some(ArchiveFormat::Gzip)),
        ("log.bz2", Some(ArchiveFormat::Bzip2)),
        ("log.xz", Some(ArchiveFormat::Xz)),
        ("log.zst", Some(ArchiveFormat::Zstd)),
        ("notes.txt", None),
        ("photo.png", None),
        ("main.rs", None),
        ("plain_without_ext", None),
    ];

    for (name, expected) in cases {
        assert_eq!(
            detect_format_from_path(Path::new(name)),
            expected,
            "path detection mismatch for `{name}`"
        );
    }

    assert_eq!(detect_format_from_bytes(b""), None);
    assert_eq!(detect_format_from_bytes(b"plain text"), None);
    assert_eq!(detect_format_from_bytes(b"PK\x05\x06"), Some(ArchiveFormat::Zip));
    assert_eq!(detect_format_from_bytes(b"PK\x07\x08"), Some(ArchiveFormat::Zip));
    assert_eq!(detect_format_from_bytes(b"BZh0invalid"), None);
}

#[test]
fn detect_magic_bytes_overrides_wrong_extension_for_zip_7z_gzip_xz_bz2_tar() {
    let tmp = TempDir::new("detect-magic-override");
    let src = tmp.write_file("in/hello.txt", b"Magic override verification payload");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let disguised_zip = tmp.path().join("fake_zip.dat");
    create_archive(
        &compress_spec(vec![src.clone()], disguised_zip.clone(), CompressFormat::Zip),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create zip");
    assert_eq!(detect_archive_format(&disguised_zip), Some(ArchiveFormat::Zip));

    let disguised_7z = tmp.path().join("fake_7z.unknown");
    create_archive(
        &compress_spec(vec![src.clone()], disguised_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create 7z");
    assert_eq!(detect_archive_format(&disguised_7z), Some(ArchiveFormat::SevenZ));

    let disguised_tar = tmp.path().join("fake_tar.blob");
    create_archive(
        &compress_spec(vec![src.clone()], disguised_tar.clone(), CompressFormat::Tar),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create tar");
    assert_eq!(detect_archive_format(&disguised_tar), Some(ArchiveFormat::Tar));

    let disguised_tgz = tmp.path().join("fake_tgz.dat");
    create_archive(
        &compress_spec(vec![src.clone()], disguised_tgz.clone(), CompressFormat::TarGz),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create tar.gz");
    assert_eq!(detect_archive_format(&disguised_tgz), Some(ArchiveFormat::TarGz));

    let disguised_txz = tmp.path().join("fake_txz.dat");
    create_archive(
        &compress_spec(vec![src], disguised_txz.clone(), CompressFormat::TarXz),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create tar.xz");
    assert_eq!(detect_archive_format(&disguised_txz), Some(ArchiveFormat::TarXz));

    let disguised_gz = tmp.path().join("fake_gz.dat");
    {
        let mut enc = GzEncoder::new(File::create(&disguised_gz).expect("gz"), Compression::default());
        enc.write_all(b"not a tar header just text").expect("write gz");
        enc.finish().expect("finish gz");
    }
    assert_eq!(detect_archive_format(&disguised_gz), Some(ArchiveFormat::Gzip));

    let disguised_xz = tmp.path().join("fake_xz.dat");
    {
        let mut enc = XzWriter::new(File::create(&disguised_xz).expect("xz"), XzOptions::with_preset(1))
            .expect("xz writer");
        enc.write_all(b"plain xz text stream").expect("write xz");
        enc.finish().expect("finish xz");
    }
    assert_eq!(detect_archive_format(&disguised_xz), Some(ArchiveFormat::Xz));

    let disguised_bz2 = tmp.write_file("fake_bz2.dat", SINGLE_BZ2_BYTES);
    assert_eq!(detect_archive_format(&disguised_bz2), Some(ArchiveFormat::Bzip2));
    let disguised_tbz2 = tmp.write_file("fake_tbz2.dat", TAR_BZ2_BYTES);
    assert_eq!(detect_archive_format(&disguised_tbz2), Some(ArchiveFormat::TarBz2));
}

#[test]
fn detect_corrupt_or_empty_unknown_file_returns_none_and_unsupported_error() {
    let tmp = TempDir::new("detect-unknown");
    let empty = tmp.write_file("empty.unknown", b"");
    let garbage = tmp.write_file("random.dat", b"definitely-not-an-archive-header");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Test);

    for path in [&empty, &garbage] {
        assert_eq!(detect_archive_format(path), None);
        assert!(!is_supported_archive(path));
        assert!(matches!(
            open_archive(path, None, "en-US"),
            Err(ArchiveError::UnsupportedFormat(_))
        ));
        assert!(matches!(
            read_entry_bytes(path, "a.txt", Codepage::Auto, None, 64),
            Err(ArchiveError::UnsupportedFormat(_))
        ));
        assert!(matches!(
            extract_archive(path, &ExtractOptions::smart(tmp.path().join("out")), &cancel, &pause, &mut rep),
            Err(ArchiveError::UnsupportedFormat(_))
        ));
        assert!(matches!(
            test_archive(path, None, None, &cancel, &pause, &mut rep),
            Err(ArchiveError::UnsupportedFormat(_))
        ));
    }
}

#[test]
fn detect_strip_archive_stem_edge_cases() {
    let cases = [
        ("release.tar.gz", "release"),
        ("release.TAR.XZ", "release"),
        ("backup.tar.zst", "backup"),
        ("logs.tar.bz2", "logs"),
        ("pkg.tgz", "pkg"),
        ("pkg.txz", "pkg"),
        ("pkg.tbz2", "pkg"),
        ("archive.zip", "archive"),
        ("vault.7z.001", "vault"),
        ("movie.part02.rar", "movie"),
        ("bundle.z03", "bundle"),
        ("notes.txt.gz", "notes.txt"),
        ("data.bin.bz2", "data.bin"),
        (".zip", "archive"),
        ("plain_name", "plain_name"),
    ];
    for (input, expected) in cases {
        assert_eq!(
            strip_archive_stem(Path::new(input)),
            expected,
            "stem mismatch for `{input}`"
        );
    }
}

// ===========================================================================
// Section 2: Model invariants & dispatch matrix (4 tests)
// ===========================================================================

#[test]
fn model_format_capabilities_codepage_and_level_mappings() {
    let formats = [
        (ArchiveFormat::Zip, "ZIP", "zip", true, true, true),
        (ArchiveFormat::SevenZ, "7Z", "7z", true, true, true),
        (ArchiveFormat::Tar, "TAR", "tar", true, true, true),
        (ArchiveFormat::TarGz, "TAR.GZ", "tar.gz", true, true, true),
        (ArchiveFormat::TarXz, "TAR.XZ", "tar.xz", true, true, true),
        (ArchiveFormat::TarZst, "TAR.ZST", "tar.zst", false, false, true),
        (ArchiveFormat::TarBz2, "TAR.BZ2", "tar.bz2", false, false, true),
        (ArchiveFormat::Gzip, "GZ", "gz", false, true, false),
        (ArchiveFormat::Xz, "XZ", "xz", false, true, false),
        (ArchiveFormat::Zstd, "ZST", "zst", false, false, false),
        (ArchiveFormat::Bzip2, "BZ2", "bz2", false, false, false),
        (ArchiveFormat::Rar, "RAR", "rar", false, false, true),
    ];
    for (fmt, badge, ext, edit, create, container) in formats {
        assert_eq!(fmt.badge(), badge);
        assert_eq!(fmt.canonical_ext(), ext);
        assert_eq!(fmt.supports_in_place_edit(), edit);
        assert_eq!(fmt.supports_create(), create);
        assert_eq!(fmt.is_container(), container);
    }

    assert_eq!(Codepage::ALL.len(), 7);
    for (idx, cp) in Codepage::ALL.iter().copied().enumerate() {
        assert_eq!(cp.to_pref_index(), idx as u32);
        assert_eq!(Codepage::from_pref_index(idx as u32), cp);
        assert!(!cp.label().is_empty());
    }
    assert_eq!(Codepage::from_pref_index(99), Codepage::Auto);

    for (idx, fmt) in [
        (0, CompressFormat::Zip),
        (1, CompressFormat::SevenZ),
        (2, CompressFormat::TarXz),
        (3, CompressFormat::TarGz),
        (4, CompressFormat::Tar),
    ] {
        assert_eq!(CompressFormat::from_pref_index(idx), fmt);
        assert!(fmt.to_archive_format().supports_create());
    }

    assert_eq!(CompressLevel::from_u32(0), CompressLevel::Store);
    assert_eq!(CompressLevel::from_u32(1), CompressLevel::Fast);
    assert_eq!(CompressLevel::from_u32(2), CompressLevel::Normal);
    assert_eq!(CompressLevel::from_u32(3), CompressLevel::High);
    assert_eq!(CompressLevel::from_u32(4), CompressLevel::Ultra);
    assert_eq!(CompressLevel::from_u32(99), CompressLevel::Ultra);
    assert_eq!(CompressLevel::Store.deflate_level(), 0);
    assert_eq!(CompressLevel::Ultra.deflate_level(), 9);
    assert_eq!(CompressLevel::Store.lzma_preset(), 0);
    assert_eq!(CompressLevel::Ultra.lzma_preset(), 9);

    assert_eq!(ConflictPolicy::from_pref_index(0), ConflictPolicy::Ask);
    assert_eq!(ConflictPolicy::from_pref_index(1), ConflictPolicy::AutoRename);
    assert_eq!(ConflictPolicy::from_pref_index(2), ConflictPolicy::OverwriteAll);
    assert_eq!(ConflictPolicy::from_pref_index(3), ConflictPolicy::SkipExisting);
    assert_eq!(ConflictPolicy::from_pref_index(4), ConflictPolicy::OverwriteOlder);

    assert_eq!(SplitPreset::None.volume_size_bytes(), None);
    assert_eq!(SplitPreset::Email10Mb.volume_size_bytes(), Some(10 * 1024 * 1024));
    assert_eq!(SplitPreset::Part100Mb.volume_size_bytes(), Some(100 * 1024 * 1024));
    assert_eq!(SplitPreset::Cd700Mb.volume_size_bytes(), Some(700 * 1024 * 1024));
    assert_eq!(SplitPreset::Fat32_4Gb.volume_size_bytes(), Some(4_095 * 1024 * 1024));
    assert_eq!(SplitPreset::CustomBytes(0).volume_size_bytes(), None);
    assert_eq!(SplitPreset::CustomBytes(8192).volume_size_bytes(), Some(8192));

    let entry = ArchiveEntry {
        index: 0,
        path: "dir/sub/file.txt".to_string(),
        raw_name_bytes: Vec::new(),
        name_is_utf8: true,
        is_dir: false,
        is_symlink: false,
        symlink_target: None,
        size_bytes: 1000,
        compressed_bytes: Some(250),
        modified_unix_secs: 0,
        is_encrypted: false,
        crc32: None,
        method: "Deflate".to_string(),
    };
    assert_eq!(entry.file_name(), "file.txt");
    assert!((entry.savings_ratio().expect("ratio") - 0.75).abs() < 1e-5);

    let stats = ArchiveStats {
        total_uncompressed_bytes: 1000,
        total_compressed_bytes: 200,
        archive_file_bytes: 250,
        ..ArchiveStats::default()
    };
    assert!((stats.expansion_ratio() - 4.0).abs() < 1e-6);
    assert!((stats.savings_ratio() - 0.8).abs() < 1e-5);
}

#[test]
fn dispatch_test_archive_healthy_vs_corrupt_matrix() {
    let tmp = TempDir::new("dispatch-test-matrix");
    let marker = b"DISPATCH_INTEGRITY_MARKER_";
    let payload = marker.repeat(48);
    let src = tmp.write_file("in/body.bin", &payload);

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    for (name, fmt) in [
        ("ok.zip", CompressFormat::Zip),
        ("ok.7z", CompressFormat::SevenZ),
        ("ok.tar", CompressFormat::Tar),
        ("ok.tar.gz", CompressFormat::TarGz),
        ("ok.tar.xz", CompressFormat::TarXz),
    ] {
        let p = tmp.path().join(name);
        let mut spec = compress_spec(vec![src.clone()], p.clone(), fmt);
        spec.level = CompressLevel::Store;
        create_archive(&spec, &cancel, &pause, &mut rep).expect("create healthy");
        let report = test_archive(&p, None, None, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("test {name}: {e}"));
        assert!(report.is_ok(), "{name} issues: {:?}", report.issues);
        assert_eq!(report.tested_files, 1);
        assert_eq!(report.total_bytes_verified, payload.len() as u64);
    }

    let gz_path = tmp.path().join("body.bin.gz");
    {
        let mut enc = GzEncoder::new(File::create(&gz_path).expect("gz"), Compression::default());
        enc.write_all(&payload).expect("write gz");
        enc.finish().expect("finish gz");
    }
    let gz_ok = test_archive(&gz_path, None, None, &cancel, &pause, &mut rep).expect("test gz");
    assert!(gz_ok.is_ok());

    let mut gz_raw = fs::read(&gz_path).expect("read gz");
    let gz_len = gz_raw.len();
    gz_raw[gz_len - 6] ^= 0xFF;
    let gz_bad = tmp.write_file("bad_crc.bin.gz", &gz_raw);
    let gz_bad_rep = test_archive(&gz_bad, None, None, &cancel, &pause, &mut rep)
        .expect("test corrupt gz");
    assert!(!gz_bad_rep.is_ok(), "bit-flipped GZIP CRC must fail test_archive");

    for (src_name, dst_name) in [("ok.zip", "corrupt.zip"), ("ok.7z", "corrupt.7z")] {
        let mut raw = fs::read(tmp.path().join(src_name)).expect("read archive");
        let pos = raw
            .windows(marker.len())
            .position(|w| w == marker)
            .expect("find marker");
        raw[pos + 3] ^= 0xFF;
        let bad_path = tmp.write_file(dst_name, &raw);
        if let Ok(report) = test_archive(&bad_path, None, None, &cancel, &pause, &mut rep) {
            assert!(!report.is_ok(), "{dst_name} must fail integrity test");
        }
    }
}

#[test]
fn dispatch_convert_archive_zip_to_7z_and_7z_to_tarxz() {
    let tmp = TempDir::new("dispatch-convert");
    tmp.write_file("pkg/alpha.txt", b"Convert alpha");
    tmp.write_file("pkg/sub/beta.txt", b"Convert beta");
    let zip_path = tmp.path().join("source.zip");
    let sz_path = tmp.path().join("mid.7z");
    let txz_path = tmp.path().join("final.tar.xz");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    create_archive(
        &compress_spec(vec![tmp.path().join("pkg")], zip_path.clone(), CompressFormat::Zip),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create zip");

    convert_archive(
        &zip_path,
        &compress_spec(vec![], sz_path.clone(), CompressFormat::SevenZ),
        None,
        Codepage::Auto,
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("convert zip -> 7z");

    run_convert(
        &sz_path,
        &compress_spec(vec![], txz_path.clone(), CompressFormat::TarXz),
        None,
        Codepage::Auto,
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("convert 7z -> tar.xz");

    let idx = open_archive(&txz_path, None, "en-US").expect("open final tar.xz");
    assert_eq!(idx.format, ArchiveFormat::TarXz);
    assert_eq!(
        read_entry_bytes(&txz_path, "pkg/alpha.txt", Codepage::Auto, None, 128).expect("read alpha"),
        b"Convert alpha"
    );
    assert_eq!(
        read_entry_bytes(&txz_path, "pkg/sub/beta.txt", Codepage::Auto, None, 128)
            .expect("read beta"),
        b"Convert beta"
    );
    assert!(
        test_archive(&txz_path, None, None, &cancel, &pause, &mut rep)
            .expect("test final tar.xz")
            .is_ok()
    );
}

#[test]
fn dispatch_edit_readonly_format_returns_unsupported_error() {
    let tmp = TempDir::new("dispatch-edit-ro");
    let gz_path = tmp.path().join("only.txt.gz");
    {
        let mut enc = GzEncoder::new(File::create(&gz_path).expect("gz"), Compression::default());
        enc.write_all(b"read-only stream").expect("write gz");
        enc.finish().expect("finish gz");
    }
    let tbz2_path = tmp.write_file("readonly.tar.bz2", TAR_BZ2_BYTES);

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Edit);
    let ops = [EditOperation::CreateDirectory {
        dir_path: "nope".to_string(),
    }];

    assert!(matches!(
        edit_archive_in_place(&gz_path, &ops, None, &cancel, &pause, &mut rep),
        Err(ArchiveError::UnsupportedFormat(_))
    ));
    assert!(matches!(
        edit_archive_in_place(&tbz2_path, &ops, None, &cancel, &pause, &mut rep),
        Err(ArchiveError::UnsupportedFormat(_))
    ));
}

// ===========================================================================
// Section 3: `ArchiveTaskQueue` & `ProgressReporter` lifecycle (5 tests)
// ===========================================================================

#[test]
fn queue_enqueue_compress_extract_test_edit_convert_lifecycle() {
    let tmp = TempDir::new("queue-ops-lifecycle");
    let src = tmp.write_file("in/hello.txt", b"Queued pipeline payload");
    let zip_path = tmp.path().join("queued.zip");
    let extract_dir = tmp.path().join("extracted");
    let converted_7z = tmp.path().join("converted.7z");

    let queue = ArchiveTaskQueue::new(1);

    let id_comp = enqueue_compress(
        &queue,
        compress_spec(vec![src], zip_path.clone(), CompressFormat::Zip),
    );
    let snap_comp = queue.wait_task(id_comp).expect("wait compress");
    assert_eq!(snap_comp.state, TaskState::Completed);
    assert_eq!(snap_comp.kind, TaskKind::Compress);
    assert_eq!(snap_comp.output_path.as_deref(), Some(zip_path.as_path()));
    assert!((snap_comp.progress_fraction() - 1.0).abs() < 1e-6);

    let added = tmp.write_file("in/second.txt", b"Second queued file");
    let id_edit = enqueue_edit(
        &queue,
        zip_path.clone(),
        vec![EditOperation::AddFiles {
            sources: vec![added],
            target_dir: String::new(),
        }],
        None,
    );
    let snap_edit = queue.wait_task(id_edit).expect("wait edit");
    assert_eq!(snap_edit.state, TaskState::Completed);
    assert_eq!(snap_edit.kind, TaskKind::Edit);

    let id_test = enqueue_test(&queue, zip_path.clone(), None, None);
    let snap_test = queue.wait_task(id_test).expect("wait test");
    assert_eq!(snap_test.state, TaskState::Completed);
    assert_eq!(snap_test.kind, TaskKind::Test);

    let id_ext = enqueue_extract(&queue, zip_path.clone(), ExtractOptions::smart(&extract_dir));
    let snap_ext = queue.wait_task(id_ext).expect("wait extract");
    assert_eq!(snap_ext.state, TaskState::Completed);
    assert_eq!(snap_ext.kind, TaskKind::Extract);
    assert!(extract_dir.join("queued/hello.txt").is_file());
    assert!(extract_dir.join("queued/second.txt").is_file());

    let id_conv = enqueue_convert(
        &queue,
        zip_path,
        compress_spec(vec![], converted_7z.clone(), CompressFormat::SevenZ),
        None,
        Codepage::Auto,
    );
    let snap_conv = queue.wait_task(id_conv).expect("wait convert");
    assert_eq!(snap_conv.state, TaskState::Completed);
    assert_eq!(snap_conv.kind, TaskKind::Convert);
    assert!(converted_7z.is_file());

    let all = queue.all_snapshots();
    assert_eq!(all.len(), 5);
    assert_eq!(
        all.iter().map(|s| s.task_id).collect::<Vec<_>>(),
        [id_comp, id_edit, id_test, id_ext, id_conv]
    );
}

#[test]
fn queue_observer_records_state_transitions_and_failure_state() {
    let tmp = TempDir::new("queue-observer");
    let corrupt_zip = tmp.write_file("broken.zip", b"PK\x03\x04CORRUPT");

    let queue = ArchiveTaskQueue::new(1);
    let seen = Arc::new(Mutex::new(Vec::<(u64, TaskState)>::new()));
    let seen_cb = Arc::clone(&seen);
    queue.set_on_update(Arc::new(move |snap| {
        seen_cb
            .lock()
            .expect("lock seen")
            .push((snap.task_id, snap.state));
    }));

    let id_ok = queue.submit(TaskKind::Test, "ok-job", "sub", |_cancel, _pause, rep| {
        rep.set_totals(1, 10);
        rep.add_bytes(10);
        rep.advance_item("entry");
        Ok(None)
    });
    let done_ok = queue.wait_task(id_ok).expect("wait ok");
    assert_eq!(done_ok.state, TaskState::Completed);

    let id_fail = enqueue_test(&queue, corrupt_zip, None, None);
    let done_fail = queue.wait_task(id_fail).expect("wait fail");
    assert_eq!(done_fail.state, TaskState::Failed);
    assert!(done_fail.error_message.is_some());

    let log = seen.lock().expect("lock seen");
    let ok_states: Vec<TaskState> = log
        .iter()
        .filter(|(id, _)| *id == id_ok)
        .map(|(_, st)| *st)
        .collect();
    assert_eq!(ok_states.first().copied(), Some(TaskState::Queued));
    assert!(ok_states.contains(&TaskState::Running));
    assert_eq!(ok_states.last().copied(), Some(TaskState::Completed));

    let fail_states: Vec<TaskState> = log
        .iter()
        .filter(|(id, _)| *id == id_fail)
        .map(|(_, st)| *st)
        .collect();
    assert_eq!(fail_states.first().copied(), Some(TaskState::Queued));
    assert_eq!(fail_states.last().copied(), Some(TaskState::Failed));
}

#[test]
fn queue_cancel_queued_pending_task_before_execution() {
    let queue = ArchiveTaskQueue::new(1);
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();

    let id1 = queue.submit(TaskKind::Extract, "blocker", "1", move |_cancel, _pause, _rep| {
        let _ = started_tx.send(());
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
        Ok(None)
    });

    started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("blocker task must start");

    let job2_ran = Arc::new(AtomicBool::new(false));
    let job2_ran_bg = Arc::clone(&job2_ran);
    let id2 = queue.submit(TaskKind::Compress, "queued-victim", "2", move |_c, _p, _r| {
        job2_ran_bg.store(true, Ordering::SeqCst);
        Ok(None)
    });

    assert_eq!(queue.snapshot(id2).expect("snap 2").state, TaskState::Queued);
    assert!(queue.cancel_task(id2));
    assert_eq!(queue.snapshot(id2).expect("snap 2 cancelled").state, TaskState::Cancelled);

    let _ = release_tx.send(());
    assert_eq!(queue.wait_task(id1).expect("wait 1").state, TaskState::Completed);
    assert_eq!(queue.wait_task(id2).expect("wait 2").state, TaskState::Cancelled);
    assert!(
        !job2_ran.load(Ordering::SeqCst),
        "cancelled queued task body must never execute"
    );
}

#[test]
fn queue_parallel_clamping_and_invalid_task_id_operations() {
    assert_eq!(ArchiveTaskQueue::new(0).max_parallel(), 1);
    assert_eq!(ArchiveTaskQueue::new(3).max_parallel(), 3);
    assert_eq!(ArchiveTaskQueue::new(64).max_parallel(), 3);

    let queue = ArchiveTaskQueue::default();
    assert_eq!(queue.max_parallel(), 1);
    assert!(!queue.pause_task(9999));
    assert!(!queue.resume_task(9999));
    assert!(!queue.cancel_task(9999));
    assert!(queue.snapshot(9999).is_none());
    assert!(queue.wait_task(9999).is_none());

    let id = queue.submit(TaskKind::Test, "quick", "done", |_c, _p, _r| Ok(None));
    assert_eq!(queue.wait_task(id).expect("wait quick").state, TaskState::Completed);
    assert!(!queue.pause_task(id));
    assert!(!queue.resume_task(id));
    assert!(!queue.cancel_task(id));
}

#[test]
fn progress_reporter_throttling_force_emit_and_terminal_states() {
    let emitted = Arc::new(Mutex::new(Vec::<TaskSnapshot>::new()));
    let emitted_cb = Arc::clone(&emitted);
    let mut rep = ProgressReporter::new(42, TaskKind::Extract, "t", "s", move |snap| {
        emitted_cb.lock().expect("lock").push(snap.clone());
    });

    assert!((rep.snapshot().progress_fraction() - 0.0).abs() < 1e-6);
    rep.set_totals(4, 100);
    rep.set_current_entry("a.txt");
    rep.add_bytes(25);
    rep.advance_item("a.txt");
    assert!((rep.snapshot().progress_fraction() - 0.25).abs() < 1e-6);
    assert_eq!(rep.snapshot().current_entry, "a.txt");

    rep.set_state(TaskState::Paused);
    assert_eq!(rep.snapshot().state, TaskState::Paused);

    rep.finish_err("boom");
    assert_eq!(rep.snapshot().state, TaskState::Failed);
    assert_eq!(rep.snapshot().error_message.as_deref(), Some("boom"));

    rep.finish_cancelled();
    assert_eq!(rep.snapshot().state, TaskState::Cancelled);

    rep.finish_ok(Some(PathBuf::from("done.zip")));
    assert_eq!(rep.snapshot().state, TaskState::Completed);
    assert!((rep.snapshot().progress_fraction() - 1.0).abs() < 1e-6);
    assert_eq!(rep.snapshot().eta_secs, Some(0));

    let mut item_rep = ProgressReporter::noop(TaskKind::Test);
    item_rep.set_totals(4, 0);
    item_rep.advance_item("x");
    item_rep.advance_item("y");
    assert!((item_rep.snapshot().progress_fraction() - 0.5).abs() < 1e-6);

    assert!(emitted.lock().expect("lock").len() >= 5);
}

// ===========================================================================
// Section 4: `external_probe` & `volumes` (3 tests)
// ===========================================================================

#[test]
fn external_probe_slt_parser_and_validator_edge_cases() {
    let slt = "\
Path = docs\\guide.txt
Folder = -
Size = 512
Packed Size = 256
Encrypted = +
CRC = 1A2B3C4D
Method = LZMA2:12 AES256

Path = docs\\empty_dir
Folder = +
Size = 0
Attributes = D

Path = hex_sym
Folder = -
Size = 12
Mode = 0xA1FF
";

    let entries = parse_7z_slt_output(slt);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].path, "docs/guide.txt");
    assert!(!entries[0].is_dir);
    assert!(entries[0].is_encrypted);
    assert_eq!(entries[0].crc32, Some(0x1A2B_3C4D));
    assert_eq!(entries[0].compressed_bytes, Some(256));
    assert_eq!(entries[0].method, "LZMA2:12 AES256");

    assert_eq!(entries[1].path, "docs/empty_dir");
    assert!(entries[1].is_dir);
    assert!(!entries[1].is_symlink);

    assert!(entries[2].is_symlink, "hex symlink mode 0xA1FF must be detected");

    let archive = PathBuf::from("ext.7z");
    assert!(validate_external_7z_entries(&archive, &entries[..2]).is_ok());
    assert!(matches!(
        validate_external_7z_entries(&archive, &entries),
        Err(ArchiveError::SecurityBlocked(_))
    ));

    let mut bad_entry = entries[0].clone();
    bad_entry.path = "../escape.txt".to_string();
    assert!(matches!(
        validate_external_7z_entries(&archive, &[bad_entry]),
        Err(ArchiveError::ZipSlipBlocked(_))
    ));
}

#[test]
fn external_probe_nonexistent_override_and_installed_tools_smoke() {
    let tmp = TempDir::new("ext-probe-smoke");
    let missing_exe = tmp.path().join("definitely_missing_7z.exe");
    let status = probe_external_7z(Some(&missing_exe));
    assert_ne!(status.detected_path.as_deref(), Some(missing_exe.as_path()));
    assert_eq!(status.available, status.detected_path.is_some());

    let tools = detect_installed_archive_tools();
    for tool in &tools {
        assert!(!tool.is_empty());
    }
}

#[test]
fn volumes_split_writer_and_multi_volume_reader_seek_roundtrip() {
    let tmp = TempDir::new("volumes-seek-io");
    let base = tmp.path().join("stream.bin");

    assert!(SplitWriter::new(base.clone(), 0).is_err());

    let mut writer = SplitWriter::new(base, 100).expect("new split writer");
    let mut expected: Vec<u8> = (0..260u32).map(|i| (i % 251) as u8).collect();
    writer.write_all(&expected).expect("write across 3 parts");

    writer.seek(SeekFrom::Start(95)).expect("seek start 95");
    let patch = [0xAAu8; 10];
    writer.write_all(&patch).expect("write cross-boundary patch");
    expected[95..105].copy_from_slice(&patch);

    writer.seek(SeekFrom::End(-5)).expect("seek end -5");
    let tail_patch = [0x55u8; 5];
    writer.write_all(&tail_patch).expect("write tail patch");
    expected[255..260].copy_from_slice(&tail_patch);

    assert_eq!(writer.part_paths().len(), 3);
    let parts = writer.finish().expect("finish split writer");
    assert_eq!(parts.len(), 3);
    assert!(parts[0].to_string_lossy().ends_with("stream.bin.001"));
    assert!(parts[2].to_string_lossy().ends_with("stream.bin.003"));

    let (mut reader, discovered) = MultiVolumeReader::open_discovered(&parts[0]).expect("open multi");
    assert_eq!(discovered, parts);
    assert_eq!(reader.total_len(), 260);

    let mut full_back = Vec::new();
    reader.read_to_end(&mut full_back).expect("read full multi-volume");
    assert_eq!(full_back, expected);

    reader.seek(SeekFrom::Start(95)).expect("seek 95");
    let mut slice = [0u8; 10];
    reader.read_exact(&mut slice).expect("read cross-boundary");
    assert_eq!(slice, patch);

    reader.seek(SeekFrom::Current(150)).expect("seek current +150");
    let mut tail = [0u8; 5];
    reader.read_exact(&mut tail).expect("read tail");
    assert_eq!(tail, tail_patch);

    assert!(reader.seek(SeekFrom::End(-300)).is_err());

    let z01 = tmp.write_file("combo.z01", b"part1");
    let z02 = tmp.write_file("combo.z02", b"part2");
    assert!(matches!(
        discover_volumes(&z01),
        Err(ArchiveError::MissingVolume { missing_file, .. }) if missing_file == "combo.zip"
    ));
    let zfinal = tmp.write_file("combo.zip", b"final");
    let vols = discover_volumes(&z01).expect("discover z-zip");
    assert_eq!(vols, [z01, z02, zfinal]);
}
