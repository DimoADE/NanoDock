//! Codec matrix integration tests for `tar_codec` (`.tar`, `.tar.gz`/`.tgz`, `.tar.bz2`/`.tbz2`,
//! `.tar.xz`/`.txz`) and single-file compressed streams (`.gz`, `.bz2`, `.xz`).

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::write::GzEncoder;
use lzma_rust2::{XzOptions, XzWriter};
use shell_archive::codecs::{
    create_archive, edit_archive_in_place, extract_archive, open_archive, read_entry_bytes,
    test_archive,
};
use shell_archive::detect::detect_archive_format;
use shell_archive::model::{
    ArchiveError, ArchiveFormat, Codepage, CompressFormat, CompressLevel, CompressSpec,
    ConflictPolicy, EditOperation, ExtractMode, ExtractOptions, SplitPreset, TaskKind,
    TaskSnapshot, TaskState,
};
use shell_archive::ops::queue::{CancelToken, PauseFlag, ProgressReporter};

/// Verified pure bzip2 stream encoding `SINGLE_BZ2_PLAIN`.
const SINGLE_BZ2_PLAIN: &[u8] = b"Hello NanoArchive BZIP2 stream payload!\nLine 2: 0123456789\n";
const SINGLE_BZ2_BYTES: &[u8] = &[
    0x42, 0x5A, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0x65, 0x14, 0x89, 0xD3, 0x00, 0x00,
    0x0C, 0x5F, 0x80, 0x00, 0x10, 0x60, 0x00, 0x7F, 0xF0, 0x30, 0x65, 0x40, 0x10, 0x2E, 0x67, 0xDD,
    0x20, 0x20, 0x00, 0x48, 0xC6, 0x9E, 0xA6, 0x83, 0xD4, 0xDA, 0x83, 0xD4, 0x07, 0xA8, 0xD1, 0xE8,
    0x80, 0x52, 0x64, 0x62, 0x69, 0x90, 0xC4, 0xC8, 0xC1, 0x34, 0x68, 0xC7, 0x01, 0x24, 0x8B, 0xD0,
    0xF1, 0x58, 0xEC, 0xE0, 0x69, 0x5B, 0x75, 0xF8, 0x1D, 0x05, 0x51, 0xA3, 0x26, 0xD7, 0x46, 0x9A,
    0x42, 0x2F, 0x8F, 0xA1, 0xCA, 0xAC, 0x07, 0xBF, 0x87, 0xC6, 0x06, 0x98, 0x2B, 0xEB, 0x0A, 0xC5,
    0x2D, 0xC5, 0xDC, 0x91, 0x4E, 0x14, 0x24, 0x19, 0x45, 0x22, 0x74, 0xC0,
];

/// Verified USTAR `.tar.bz2` containing `bundle/readme.txt` (`b"Hello TAR.BZ2!"`) and
/// `bundle/sub/data.bin` (`0u8..64u8`).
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
            "nanoarchive-tar-{}-{}-{tag}",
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

fn deterministic_bytes(len: usize, seed: u32) -> Vec<u8> {
    (0..len as u32)
        .map(|i| ((i.wrapping_mul(37).wrapping_add(seed)) % 251) as u8)
        .collect()
}

/// Builds a raw single-file POSIX ustar TAR archive without path sanitization so malicious
/// traversal names like `../evil.txt` can be tested directly.
fn build_raw_ustar_archive(entry_name: &[u8], payload: &[u8]) -> Vec<u8> {
    assert!(entry_name.len() < 100);
    let mut header = [0u8; 512];
    header[..entry_name.len()].copy_from_slice(entry_name);
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    let size_oct = format!("{:011o}\0", payload.len());
    header[124..136].copy_from_slice(size_oct.as_bytes());
    let mtime_oct = format!("{:011o}\0", 1_700_000_000u64);
    header[136..148].copy_from_slice(mtime_oct.as_bytes());
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");

    let cksum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    let cksum_oct = format!("{cksum:06o}\0 ");
    header[148..156].copy_from_slice(cksum_oct.as_bytes());

    let mut out = Vec::with_capacity(512 + payload.len() + 1536);
    out.extend_from_slice(&header);
    out.extend_from_slice(payload);
    let rem = payload.len() % 512;
    if rem != 0 {
        out.resize(out.len() + (512 - rem), 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

fn assert_monotonic_snapshots(snaps: &[TaskSnapshot]) {
    assert!(!snaps.is_empty(), "expected at least one progress snapshot");
    for pair in snaps.windows(2) {
        assert!(
            pair[1].completed_bytes >= pair[0].completed_bytes,
            "completed_bytes regressed: {} -> {}",
            pair[0].completed_bytes,
            pair[1].completed_bytes
        );
        assert!(
            pair[1].completed_items >= pair[0].completed_items,
            "completed_items regressed: {} -> {}",
            pair[0].completed_items,
            pair[1].completed_items
        );
    }
}

#[test]
fn tar_format_detection_and_roundtrip_matrix() {
    let tmp = TempDir::new("tar-matrix");
    let text_payload = b"TAR family matrix roundtrip text payload!\n";
    let bin_payload = deterministic_bytes(4096, 17);
    tmp.write_file("src_pkg/readme.txt", text_payload);
    tmp.write_file("src_pkg/bin/blob.dat", &bin_payload);
    let pkg_dir = tmp.path().join("src_pkg");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let writable_cases = [
        ("archive.tar", CompressFormat::Tar, ArchiveFormat::Tar),
        ("archive.tar.gz", CompressFormat::TarGz, ArchiveFormat::TarGz),
        ("archive.tgz", CompressFormat::TarGz, ArchiveFormat::TarGz),
        ("archive.tar.xz", CompressFormat::TarXz, ArchiveFormat::TarXz),
        ("archive.txz", CompressFormat::TarXz, ArchiveFormat::TarXz),
    ];

    for (file_name, comp_fmt, expected_fmt) in writable_cases {
        let out_path = tmp.path().join(file_name);
        let created = create_archive(
            &compress_spec(vec![pkg_dir.clone()], out_path.clone(), comp_fmt),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("create {file_name}: {e}"));
        assert_eq!(created, std::slice::from_ref(&out_path));
        assert_eq!(detect_archive_format(&out_path), Some(expected_fmt));

        let idx = open_archive(&out_path, None, "en-US")
            .unwrap_or_else(|e| panic!("open {file_name}: {e}"));
        assert_eq!(idx.format, expected_fmt);
        let paths: Vec<&str> = idx.entries.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"src_pkg/readme.txt"), "{file_name}: {paths:?}");
        assert!(paths.contains(&"src_pkg/bin/blob.dat"), "{file_name}: {paths:?}");

        let preview = read_entry_bytes(&out_path, "src_pkg/readme.txt", Codepage::Auto, None, 10)
            .unwrap_or_else(|e| panic!("preview {file_name}: {e}"));
        assert_eq!(preview, &text_payload[..10]);

        let report = test_archive(&out_path, None, None, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("test {file_name}: {e}"));
        assert!(report.is_ok(), "{file_name} issues: {:?}", report.issues);
        assert_eq!(report.tested_files, 2);

        let ext_dir = tmp.path().join(format!("ext_{file_name}"));
        let summary = extract_archive(
            &out_path,
            &ExtractOptions::smart(&ext_dir),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("extract {file_name}: {e}"));
        assert_eq!(summary.extracted_files, 2);
        assert_eq!(
            fs::read(ext_dir.join("src_pkg/readme.txt")).expect("read extracted txt"),
            text_payload
        );
        assert_eq!(
            fs::read(ext_dir.join("src_pkg/bin/blob.dat")).expect("read extracted bin"),
            bin_payload
        );
    }

    // Verify `.tar.bz2` and `.tbz2` read/list/preview/extract/test using verified bzip2 fixture.
    let expected_bin: Vec<u8> = (0u8..64u8).collect();
    for bz2_name in ["sample.tar.bz2", "sample.tbz2"] {
        let bz2_path = tmp.write_file(bz2_name, TAR_BZ2_BYTES);
        assert_eq!(detect_archive_format(&bz2_path), Some(ArchiveFormat::TarBz2));

        let idx = open_archive(&bz2_path, None, "en-US")
            .unwrap_or_else(|e| panic!("open {bz2_name}: {e}"));
        assert_eq!(idx.format, ArchiveFormat::TarBz2);
        assert_eq!(idx.entries.len(), 2);
        assert_eq!(
            read_entry_bytes(&bz2_path, "bundle/readme.txt", Codepage::Auto, None, 128)
                .unwrap_or_else(|e| panic!("read {bz2_name}: {e}")),
            b"Hello TAR.BZ2!"
        );

        let report = test_archive(&bz2_path, None, None, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("test {bz2_name}: {e}"));
        assert!(report.is_ok(), "{bz2_name} issues: {:?}", report.issues);
        assert_eq!(report.tested_files, 2);

        let ext_dir = tmp.path().join(format!("ext_{bz2_name}"));
        let summary = extract_archive(
            &bz2_path,
            &ExtractOptions::smart(&ext_dir),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("extract {bz2_name}: {e}"));
        assert_eq!(summary.extracted_files, 2);
        assert_eq!(
            fs::read(ext_dir.join("bundle/readme.txt")).expect("read tar.bz2 txt"),
            b"Hello TAR.BZ2!"
        );
        assert_eq!(
            fs::read(ext_dir.join("bundle/sub/data.bin")).expect("read tar.bz2 bin"),
            expected_bin
        );
    }
}

#[test]
fn tar_selective_single_entry_and_strip_prefix_extract() {
    let tmp = TempDir::new("tar-selective");
    tmp.write_file("tree/docs/guide.md", b"Guide content");
    tmp.write_file("tree/docs/api.md", b"API reference");
    tmp.write_file("tree/src/main.rs", b"fn main() {}");
    let tgz_path = tmp.path().join("selective.tar.gz");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &compress_spec(
            vec![tmp.path().join("tree")],
            tgz_path.clone(),
            CompressFormat::TarGz,
        ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create tar.gz");

    let single_out = tmp.path().join("single_out");
    let opts_single = ExtractOptions {
        mode: ExtractMode::Here,
        selected_entries: Some(vec!["tree/docs/guide.md".to_string()]),
        ..ExtractOptions::smart(&single_out)
    };
    let s1 = extract_archive(&tgz_path, &opts_single, &cancel, &pause, &mut rep)
        .expect("single selective tar extract");
    assert_eq!(s1.extracted_files, 1);
    assert_eq!(
        fs::read(single_out.join("tree/docs/guide.md")).expect("read guide"),
        b"Guide content"
    );
    assert!(!single_out.join("tree/docs/api.md").exists());
    assert!(!single_out.join("tree/src/main.rs").exists());

    let subtree_out = tmp.path().join("subtree_out");
    let opts_sub = ExtractOptions {
        mode: ExtractMode::Here,
        selected_entries: Some(vec!["tree/docs".to_string()]),
        strip_prefix: Some("tree".to_string()),
        ..ExtractOptions::smart(&subtree_out)
    };
    let s2 = extract_archive(&tgz_path, &opts_sub, &cancel, &pause, &mut rep)
        .expect("subtree selective tar extract");
    assert_eq!(s2.extracted_files, 2);
    assert_eq!(
        fs::read(subtree_out.join("docs/guide.md")).expect("read stripped guide"),
        b"Guide content"
    );
    assert_eq!(
        fs::read(subtree_out.join("docs/api.md")).expect("read stripped api"),
        b"API reference"
    );
    assert!(!subtree_out.join("src/main.rs").exists());
}

#[test]
fn tar_nested_dirs_empty_dirs_unicode_and_zero_byte_files() {
    let tmp = TempDir::new("tar-unicode-empty");
    let root = tmp.path().join("资料包");
    fs::create_dir_all(root.join("空文件夹")).expect("create empty dir");
    tmp.write_file("资料包/零字节.txt", b"");
    tmp.write_file(
        "资料包/一级/二级/三级/中文文档_测试.txt",
        "多级嵌套与中文路径完整校验".as_bytes(),
    );

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    for (name, fmt) in [
        ("uni.tar", CompressFormat::Tar),
        ("uni.tar.gz", CompressFormat::TarGz),
        ("uni.tar.xz", CompressFormat::TarXz),
    ] {
        let arc_path = tmp.path().join(name);
        create_archive(
            &compress_spec(vec![root.clone()], arc_path.clone(), fmt),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("create {name}: {e}"));

        let idx = open_archive(&arc_path, None, "zh-CN")
            .unwrap_or_else(|e| panic!("open {name}: {e}"));
        let paths: Vec<&str> = idx.entries.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"资料包/空文件夹"), "{name}: {paths:?}");
        assert!(paths.contains(&"资料包/零字节.txt"), "{name}: {paths:?}");
        assert!(
            paths.contains(&"资料包/一级/二级/三级/中文文档_测试.txt"),
            "{name}: {paths:?}"
        );
        assert_eq!(
            read_entry_bytes(&arc_path, "资料包/零字节.txt", Codepage::Auto, None, 64)
                .unwrap_or_else(|e| panic!("read empty {name}: {e}")),
            b""
        );

        let out_dir = tmp.path().join(format!("out_{name}"));
        let sum = extract_archive(
            &arc_path,
            &ExtractOptions::smart(&out_dir),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("extract {name}: {e}"));
        assert_eq!(sum.extracted_files, 2);
        assert!(out_dir.join("资料包/空文件夹").is_dir());
        assert_eq!(
            fs::read(out_dir.join("资料包/零字节.txt")).expect("read empty file"),
            b""
        );
        assert_eq!(
            fs::read(out_dir.join("资料包/一级/二级/三级/中文文档_测试.txt"))
                .expect("read unicode file"),
            "多级嵌套与中文路径完整校验".as_bytes()
        );
    }
}

#[test]
fn tar_conflict_policy_overwrite_skip_rename_and_ask() {
    let tmp = TempDir::new("tar-conflicts");
    let src = tmp.write_file("in/report.txt", b"ARCHIVE_NEW_DATA");
    let tar_path = tmp.path().join("conflict.tar.gz");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &compress_spec(vec![src], tar_path.clone(), CompressFormat::TarGz),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create tar.gz");

    let cases = [
        ("overwrite", ConflictPolicy::OverwriteAll, 1usize, 0usize, b"ARCHIVE_NEW_DATA".as_slice(), false),
        ("skip", ConflictPolicy::SkipExisting, 0, 1, b"EXISTING_OLD_DATA".as_slice(), false),
        ("rename", ConflictPolicy::AutoRename, 1, 0, b"EXISTING_OLD_DATA".as_slice(), true),
        ("ask", ConflictPolicy::Ask, 0, 1, b"EXISTING_OLD_DATA".as_slice(), false),
    ];

    for (tag, policy, exp_files, exp_skips, exp_orig, expect_renamed) in cases {
        let dest = tmp.path().join(format!("dest_{tag}"));
        fs::create_dir_all(&dest).expect("create dest");
        let existing = dest.join("report.txt");
        fs::write(&existing, b"EXISTING_OLD_DATA").expect("seed existing file");

        let opts = ExtractOptions {
            mode: ExtractMode::Here,
            conflict_policy: policy,
            ..ExtractOptions::smart(&dest)
        };
        let sum = extract_archive(&tar_path, &opts, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("tar conflict {tag}: {e}"));
        assert_eq!(sum.extracted_files, exp_files, "case={tag}");
        assert_eq!(sum.skipped_conflicts, exp_skips, "case={tag}");
        assert_eq!(fs::read(&existing).expect("read original"), exp_orig, "case={tag}");

        let renamed = dest.join("report (2).txt");
        assert_eq!(renamed.exists(), expect_renamed, "case={tag}");
        if expect_renamed {
            assert_eq!(
                fs::read(&renamed).expect("read renamed"),
                b"ARCHIVE_NEW_DATA",
                "case={tag}"
            );
        }
    }
}

#[test]
fn tar_conflict_policy_overwrite_older() {
    let tmp = TempDir::new("tar-overwrite-older");
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_secs();

    let build_tar_with_mtime = |path: &Path, payload: &[u8], mtime: u64| {
        let file = File::create(path).expect("create tar");
        let mut builder = tar::Builder::new(file);
        let mut hdr = tar::Header::new_gnu();
        hdr.set_size(payload.len() as u64);
        hdr.set_mode(0o644);
        hdr.set_mtime(mtime);
        hdr.set_cksum();
        builder
            .append_data(&mut hdr, "item.txt", Cursor::new(payload))
            .expect("append entry");
        builder.finish().expect("finish tar");
    };

    let old_tar = tmp.path().join("old.tar");
    build_tar_with_mtime(&old_tar, b"FROM_OLD_TAR", 1_000_000_000);
    let future_tar = tmp.path().join("future.tar");
    build_tar_with_mtime(&future_tar, b"FROM_FUTURE_TAR", now_secs + 86_400 * 365);

    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).expect("create dest");
    let target = dest.join("item.txt");
    fs::write(&target, b"DISK_CURRENT").expect("seed disk file");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);
    let opts = ExtractOptions {
        mode: ExtractMode::Here,
        conflict_policy: ConflictPolicy::OverwriteOlder,
        ..ExtractOptions::smart(&dest)
    };

    let s1 = extract_archive(&old_tar, &opts, &cancel, &pause, &mut rep).expect("extract old tar");
    assert_eq!(s1.skipped_conflicts, 1);
    assert_eq!(fs::read(&target).expect("read untouched"), b"DISK_CURRENT");

    let s2 =
        extract_archive(&future_tar, &opts, &cancel, &pause, &mut rep).expect("extract future tar");
    assert_eq!(s2.extracted_files, 1);
    assert_eq!(fs::read(&target).expect("read overwritten"), b"FROM_FUTURE_TAR");
}

#[test]
fn tar_corrupt_header_rejected_without_panic() {
    let tmp = TempDir::new("tar-corrupt-hdr");
    let mut bad_tar = vec![0xFFu8; 1024];
    bad_tar[257..262].copy_from_slice(b"ustar");
    let corrupt_path = tmp.write_file("broken.tar", &bad_tar);

    assert!(open_archive(&corrupt_path, None, "en-US").is_err());

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);
    let out_dir = tmp.path().join("out");
    assert!(
        extract_archive(
            &corrupt_path,
            &ExtractOptions::smart(&out_dir),
            &cancel,
            &pause,
            &mut rep
        )
        .is_err()
    );

    if let Ok(report) = test_archive(&corrupt_path, None, None, &cancel, &pause, &mut rep) {
        assert!(!report.is_ok(), "corrupt tar must report issues");
    }
}

#[test]
fn tar_truncated_gzip_stream_rejected_cleanly() {
    let tmp = TempDir::new("tar-trunc-gz");
    let payload = deterministic_bytes(16 * 1024, 91);
    let src = tmp.write_file("in/data.bin", &payload);
    let tgz_path = tmp.path().join("valid.tar.gz");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &compress_spec(vec![src], tgz_path.clone(), CompressFormat::TarGz),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create tar.gz");

    let full_bytes = fs::read(&tgz_path).expect("read tar.gz");
    let truncated_path = tmp.write_file("truncated.tar.gz", &full_bytes[..full_bytes.len() / 2]);

    assert!(open_archive(&truncated_path, None, "en-US").is_err());

    let out_dir = tmp.path().join("out");
    assert!(
        extract_archive(
            &truncated_path,
            &ExtractOptions::smart(&out_dir),
            &cancel,
            &pause,
            &mut rep
        )
        .is_err()
    );
    assert!(!out_dir.join("data.bin").exists());

    if let Ok(report) = test_archive(&truncated_path, None, None, &cancel, &pause, &mut rep) {
        assert!(!report.is_ok(), "truncated tar.gz must fail integrity test");
    }
}

#[test]
fn tar_path_traversal_parent_escape_blocked() {
    let tmp = TempDir::new("tar-zipslip");
    let raw_tar = build_raw_ustar_archive(b"../evil.txt", b"pwned");
    let evil_tar = tmp.write_file("traversal.tar", &raw_tar);

    let extract_root = tmp.path().join("nested").join("sandbox");
    fs::create_dir_all(&extract_root).expect("create sandbox");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);
    let opts = ExtractOptions {
        mode: ExtractMode::Here,
        ..ExtractOptions::smart(&extract_root)
    };
    let err = extract_archive(&evil_tar, &opts, &cancel, &pause, &mut rep)
        .expect_err("path traversal TAR must be blocked");
    assert!(
        matches!(err, ArchiveError::ZipSlipBlocked(_)),
        "expected ZipSlipBlocked, got {err:?}"
    );
    assert!(
        !tmp.path().join("nested").join("evil.txt").exists(),
        "escaped file must never be written outside extraction root"
    );
}

#[test]
fn tar_progress_monotonic_and_cancel_token_aborts() {
    let tmp = TempDir::new("tar-progress-cancel");
    let f1 = tmp.write_file("set/a.bin", &deterministic_bytes(8192, 3));
    let f2 = tmp.write_file("set/b.bin", &deterministic_bytes(8192, 5));
    let f3 = tmp.write_file("set/c.bin", &deterministic_bytes(8192, 7));
    let tgz_path = tmp.path().join("prog.tar.gz");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let recorded = Arc::new(Mutex::new(Vec::<TaskSnapshot>::new()));
    let recorded_cb = Arc::clone(&recorded);
    let mut rep = ProgressReporter::new(1, TaskKind::Compress, "tar", "prog", move |snap| {
        recorded_cb.lock().expect("lock snaps").push(snap.clone());
    });

    create_archive(
        &compress_spec(vec![f1, f2, f3], tgz_path.clone(), CompressFormat::TarGz),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create tar.gz with progress");
    rep.finish_ok(Some(tgz_path.clone()));

    let snaps = recorded.lock().expect("lock snaps").clone();
    assert_monotonic_snapshots(&snaps);
    assert_eq!(snaps.last().expect("final snap").state, TaskState::Completed);
    assert_eq!(rep.snapshot().completed_items, 3);
    assert_eq!(rep.snapshot().completed_bytes, 3 * 8192);

    // Pre-cancelled extraction must immediately return Cancelled.
    let pre_cancel = CancelToken::new();
    pre_cancel.cancel();
    let mut noop = ProgressReporter::noop(TaskKind::Extract);
    let out1 = tmp.path().join("out_precancel");
    let err1 = extract_archive(
        &tgz_path,
        &ExtractOptions::smart(&out1),
        &pre_cancel,
        &pause,
        &mut noop,
    )
    .expect_err("pre-cancelled tar extract must fail");
    assert!(matches!(err1, ArchiveError::Cancelled));

    // Mid-operation cancellation triggered deterministically inside progress callback.
    let mid_cancel = CancelToken::new();
    let mid_cancel_cb = mid_cancel.clone();
    let mut cancel_rep = ProgressReporter::new(2, TaskKind::Extract, "tar", "cancel", move |s| {
        if s.total_items > 0 {
            mid_cancel_cb.cancel();
        }
    });
    let out2 = tmp.path().join("out_midcancel");
    let err2 = extract_archive(
        &tgz_path,
        &ExtractOptions::smart(&out2),
        &mid_cancel,
        &pause,
        &mut cancel_rep,
    )
    .expect_err("callback-cancelled tar extract must abort");
    assert!(matches!(err2, ArchiveError::Cancelled));
}

#[test]
fn tar_inplace_edit_add_delete_rename_update_and_mkdir() {
    let tmp = TempDir::new("tar-inplace-edit");
    let f1 = tmp.write_file("in/keep.txt", b"original keep");
    let f2 = tmp.write_file("in/remove.txt", b"to be deleted");
    let f3 = tmp.write_file("in/old_name.txt", b"renamed payload");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    for (name, fmt) in [
        ("editable.tar", CompressFormat::Tar),
        ("editable.tar.gz", CompressFormat::TarGz),
    ] {
        let arc_path = tmp.path().join(name);
        create_archive(
            &compress_spec(vec![f1.clone(), f2.clone(), f3.clone()], arc_path.clone(), fmt),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("create {name}: {e}"));

        let updated_keep = tmp.write_file("patch/keep_v2.txt", b"updated keep v2");
        let added_doc = tmp.write_file("patch/extra.txt", b"brand new file");
        edit_archive_in_place(
            &arc_path,
            &[
                EditOperation::DeleteEntries {
                    entry_paths: vec!["remove.txt".to_string()],
                },
                EditOperation::RenameEntry {
                    old_path: "old_name.txt".to_string(),
                    new_path: "docs/new_name.txt".to_string(),
                },
                EditOperation::UpdateFileBytes {
                    entry_path: "keep.txt".to_string(),
                    source_file: updated_keep,
                },
                EditOperation::AddFiles {
                    sources: vec![added_doc],
                    target_dir: "added".to_string(),
                },
                EditOperation::CreateDirectory {
                    dir_path: "fresh_dir".to_string(),
                },
            ],
            None,
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("edit {name}: {e}"));

        let idx = open_archive(&arc_path, None, "en-US")
            .unwrap_or_else(|e| panic!("reopen {name}: {e}"));
        let paths: Vec<&str> = idx.entries.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"keep.txt"), "{name}: {paths:?}");
        assert!(paths.contains(&"docs/new_name.txt"), "{name}: {paths:?}");
        assert!(paths.contains(&"added/extra.txt"), "{name}: {paths:?}");
        assert!(paths.contains(&"fresh_dir"), "{name}: {paths:?}");
        assert!(!paths.contains(&"remove.txt"), "{name}: {paths:?}");
        assert!(!paths.contains(&"old_name.txt"), "{name}: {paths:?}");

        assert_eq!(
            read_entry_bytes(&arc_path, "keep.txt", Codepage::Auto, None, 1024).expect("read keep"),
            b"updated keep v2"
        );
        assert_eq!(
            read_entry_bytes(&arc_path, "docs/new_name.txt", Codepage::Auto, None, 1024)
                .expect("read renamed"),
            b"renamed payload"
        );
        assert_eq!(
            read_entry_bytes(&arc_path, "added/extra.txt", Codepage::Auto, None, 1024)
                .expect("read added"),
            b"brand new file"
        );
        assert!(
            test_archive(&arc_path, None, None, &cancel, &pause, &mut rep)
                .expect("test edited tar")
                .is_ok()
        );
    }
}

#[test]
fn single_stream_gz_bz2_xz_list_read_extract_and_test() {
    let tmp = TempDir::new("single-streams");
    let gz_plain = b"Single-file GZIP stream roundtrip payload 0123456789\n";
    let xz_plain = deterministic_bytes(2048, 53);

    let gz_path = tmp.path().join("notes.txt.gz");
    {
        let f = File::create(&gz_path).expect("create gz");
        let mut enc = GzEncoder::new(f, Compression::default());
        enc.write_all(gz_plain).expect("write gz");
        enc.finish().expect("finish gz");
    }

    let xz_path = tmp.path().join("snapshot.bin.xz");
    {
        let f = File::create(&xz_path).expect("create xz");
        let mut enc = XzWriter::new(f, XzOptions::with_preset(1)).expect("new xz writer");
        enc.write_all(&xz_plain).expect("write xz");
        enc.finish().expect("finish xz");
    }

    let bz2_path = tmp.write_file("message.txt.bz2", SINGLE_BZ2_BYTES);

    let cases: [(&Path, ArchiveFormat, &str, &[u8]); 3] = [
        (&gz_path, ArchiveFormat::Gzip, "notes.txt", gz_plain),
        (&xz_path, ArchiveFormat::Xz, "snapshot.bin", &xz_plain),
        (&bz2_path, ArchiveFormat::Bzip2, "message.txt", SINGLE_BZ2_PLAIN),
    ];

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);

    for (arc_path, expected_fmt, expected_name, expected_bytes) in cases {
        assert_eq!(detect_archive_format(arc_path), Some(expected_fmt));
        assert!(!expected_fmt.is_container());

        let idx = open_archive(arc_path, None, "en-US")
            .unwrap_or_else(|e| panic!("open {}: {e}", arc_path.display()));
        assert_eq!(idx.format, expected_fmt);
        assert_eq!(idx.entries.len(), 1);
        assert_eq!(idx.entries[0].path, expected_name);
        assert_eq!(idx.entries[0].method, expected_fmt.badge());

        let preview = read_entry_bytes(arc_path, expected_name, Codepage::Auto, None, 16)
            .unwrap_or_else(|e| panic!("preview {}: {e}", arc_path.display()));
        assert_eq!(preview, &expected_bytes[..16]);

        let report = test_archive(arc_path, None, None, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("test {}: {e}", arc_path.display()));
        assert!(report.is_ok(), "issues: {:?}", report.issues);
        assert_eq!(report.tested_files, 1);
        assert_eq!(report.total_bytes_verified, expected_bytes.len() as u64);

        let out_dir = tmp.path().join(format!("out_{}", expected_fmt.canonical_ext()));
        let sum = extract_archive(
            arc_path,
            &ExtractOptions::smart(&out_dir),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("extract {}: {e}", arc_path.display()));
        assert_eq!(sum.extracted_files, 1);
        assert_eq!(
            fs::read(out_dir.join(expected_name)).expect("read extracted stream"),
            expected_bytes
        );
    }
}

#[test]
fn single_stream_conflict_policies_and_truncated_stream_cleanup() {
    let tmp = TempDir::new("single-stream-conflicts");
    let payload = deterministic_bytes(8192, 101);
    let gz_path = tmp.path().join("payload.bin.gz");
    {
        let f = File::create(&gz_path).expect("create gz");
        let mut enc = GzEncoder::new(f, Compression::default());
        enc.write_all(&payload).expect("write gz");
        enc.finish().expect("finish gz");
    }

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);

    let skip_dir = tmp.path().join("skip");
    fs::create_dir_all(&skip_dir).expect("create skip dir");
    fs::write(skip_dir.join("payload.bin"), b"OLD").expect("seed existing");
    let skip_opts = ExtractOptions {
        conflict_policy: ConflictPolicy::SkipExisting,
        ..ExtractOptions::smart(&skip_dir)
    };
    let s_skip = extract_archive(&gz_path, &skip_opts, &cancel, &pause, &mut rep)
        .expect("skip single stream");
    assert_eq!(s_skip.skipped_conflicts, 1);
    assert_eq!(fs::read(skip_dir.join("payload.bin")).expect("read old"), b"OLD");

    let rename_opts = ExtractOptions {
        conflict_policy: ConflictPolicy::AutoRename,
        ..ExtractOptions::smart(&skip_dir)
    };
    let s_ren = extract_archive(&gz_path, &rename_opts, &cancel, &pause, &mut rep)
        .expect("rename single stream");
    assert_eq!(s_ren.extracted_files, 1);
    assert_eq!(
        fs::read(skip_dir.join("payload (2).bin")).expect("read renamed"),
        payload
    );

    let full = fs::read(&gz_path).expect("read gz");
    let trunc_gz = tmp.write_file("trunc.bin.gz", &full[..full.len() / 2]);
    let trunc_out = tmp.path().join("trunc_out");
    assert!(
        extract_archive(
            &trunc_gz,
            &ExtractOptions::smart(&trunc_out),
            &cancel,
            &pause,
            &mut rep
        )
        .is_err()
    );
    assert!(
        !trunc_out.join("trunc.bin").exists(),
        "partial output from truncated .gz must be deleted"
    );
    let report = test_archive(&trunc_gz, None, None, &cancel, &pause, &mut rep)
        .expect("test truncated gz");
    assert!(!report.is_ok());
}

#[test]
fn tar_exclude_os_junk_and_dev_build_dirs_during_compress() {
    let tmp = TempDir::new("tar-filter-junk");
    tmp.write_file("proj/src/lib.rs", b"pub fn ok() {}");
    tmp.write_file("proj/.DS_Store", b"junk");
    tmp.write_file("proj/Thumbs.db", b"junk");
    tmp.write_file("proj/desktop.ini", b"junk");
    tmp.write_file("proj/__MACOSX/._lib.rs", b"junk");
    tmp.write_file("proj/target/debug/app.exe", b"build");
    tmp.write_file("proj/node_modules/pkg/index.js", b"deps");
    tmp.write_file("proj/.git/HEAD", b"ref: refs/heads/main");
    tmp.write_file("proj/__pycache__/mod.pyc", b"bytecode");

    let out_tgz = tmp.path().join("clean.tar.gz");
    let mut spec = compress_spec(
        vec![tmp.path().join("proj")],
        out_tgz.clone(),
        CompressFormat::TarGz,
    );
    spec.exclude_os_junk = true;
    spec.exclude_dev_build_dirs = true;

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(&spec, &cancel, &pause, &mut rep).expect("create filtered tar.gz");

    let idx = open_archive(&out_tgz, None, "en-US").expect("open filtered tar.gz");
    let paths: Vec<&str> = idx.entries.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains(&"proj/src/lib.rs"));
    for excluded in [
        ".DS_Store",
        "Thumbs.db",
        "desktop.ini",
        "__MACOSX",
        "target",
        "node_modules",
        ".git",
        "__pycache__",
    ] {
        assert!(
            !paths.iter().any(|p| p.contains(excluded)),
            "excluded token `{excluded}` leaked into archive: {paths:?}"
        );
    }
}
