//! Security hardening tests for Wave 0 T0.5:
//! - Real-time streaming `ZipBombPolicy` enforcement (gzip zero-bomb, forged ZIP header, tar.gz)
//! - External `7z -slt` symlink/hardlink parsing and staged `symlink_metadata` / hardlink rejection
//! - RAR5 `vint` / offset integer overflow hardening

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use flate2::Compression;
use flate2::write::GzEncoder;
use shell_archive::codecs::external_probe::{
    parse_7z_slt_output, validate_external_7z_entries, verify_staged_entry_not_link,
};
use shell_archive::codecs::{extract_archive, open_archive};
use shell_archive::model::{ArchiveError, ExtractOptions, TaskKind};
use shell_archive::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use shell_archive::security::{StreamBombGuard, ZipBombPolicy, check_zip_bomb};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanoarchive-sec-{}-{}-{tag}",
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
    buf.extend_from_slice(&0u32.to_le_bytes());
    encode_vint(body.len() as u64, buf);
    buf.extend_from_slice(body);
    buf.extend_from_slice(data);
}

// ---------------------------------------------------------------------------
// 1. 10 KB `.gz` zero-byte bomb blocked in real-time streaming extraction
// ---------------------------------------------------------------------------

#[test]
fn gzip_10kb_zero_bomb_blocked_in_streaming_extract() {
    let tmp = TempDir::new("gz-zero-bomb");
    let gz_path = tmp.path().join("zero_bomb.bin.gz");

    // Compress 10 MiB of zero bytes into a ~10 KiB `.gz` bomb (~1000:1 expansion ratio).
    {
        let file = File::create(&gz_path).expect("create gz bomb");
        let mut enc = GzEncoder::new(file, Compression::best());
        let zeros = vec![0u8; 64 * 1024];
        for _ in 0..160 {
            enc.write_all(&zeros).expect("write zeros");
        }
        enc.finish().expect("finish gz");
    }

    let compressed_len = fs::metadata(&gz_path).expect("gz metadata").len();
    assert!(
        compressed_len <= 16 * 1024,
        "expected ~10 KiB .gz zero bomb, got {compressed_len} bytes"
    );

    let out_dir = tmp.path().join("out");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut progress = ProgressReporter::noop(TaskKind::Extract);

    let err = extract_archive(
        &gz_path,
        &ExtractOptions::smart(&out_dir),
        &cancel,
        &pause,
        &mut progress,
    )
    .expect_err("10 KiB .gz zero bomb must be blocked in streaming extract");

    match err {
        ArchiveError::SecurityBlocked(alert) => {
            assert!(
                alert.expansion_ratio > 100.0,
                "expected expansion ratio > 100, got {}",
                alert.expansion_ratio
            );
        }
        other => panic!("expected SecurityBlocked, got {other:?}"),
    }
    assert!(
        !out_dir.join("zero_bomb.bin").exists(),
        "incomplete extracted bomb output must be removed immediately"
    );
}

// ---------------------------------------------------------------------------
// 2. Forged small header claiming 1 byte while actual stream overflows quota
// ---------------------------------------------------------------------------

#[test]
fn forged_small_header_zip_blocked_during_streaming_extract() {
    let tmp = TempDir::new("forged-zip");
    let mut raw_zip = Vec::new();
    {
        let mut writer = ZipWriter::new(Cursor::new(&mut raw_zip));
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(9));
        writer.start_file("forged.bin", opts).expect("start zip entry");
        let zeros = vec![0u8; 64 * 1024];
        for _ in 0..32 {
            writer.write_all(&zeros).expect("write 2 MiB zeros");
        }
        writer.finish().expect("finish zip");
    }

    // Tamper both Local File Header (offset +22..+26) and Central Directory Header
    // (offset +24..+28) to claim `uncompressed_size = 1` byte so pre-extraction header checks pass.
    let lfh_pos = raw_zip
        .windows(4)
        .position(|w| w == b"PK\x03\x04")
        .expect("find LFH");
    let cdh_pos = raw_zip
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("find CDH");
    raw_zip[lfh_pos + 22..lfh_pos + 26].copy_from_slice(&1u32.to_le_bytes());
    raw_zip[cdh_pos + 24..cdh_pos + 28].copy_from_slice(&1u32.to_le_bytes());

    let zip_path = tmp.write_file("forged.zip", &raw_zip);
    let out_dir = tmp.path().join("out");

    // Pre-extraction index sees the forged 1-byte header and passes header-only check.
    let idx = open_archive(&zip_path, None, "en-US").expect("open forged zip");
    assert_eq!(idx.entries.len(), 1);
    assert_eq!(idx.entries[0].size_bytes, 1);
    assert!(
        check_zip_bomb(&idx, &out_dir).is_ok(),
        "forged 1-byte header bypasses header-only precheck"
    );

    // Real-time streaming extraction must catch the actual inflated stream and clean up output.
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut progress = ProgressReporter::noop(TaskKind::Extract);
    let err = extract_archive(
        &zip_path,
        &ExtractOptions::smart(&out_dir),
        &cancel,
        &pause,
        &mut progress,
    )
    .expect_err("forged small-header zip stream must be blocked");

    assert!(
        matches!(err, ArchiveError::SecurityBlocked(_)),
        "expected SecurityBlocked, got {err:?}"
    );
    assert!(
        !out_dir.join("forged.bin").exists(),
        "incomplete output file from forged zip must be deleted"
    );
}

#[test]
fn tar_gz_zero_bomb_blocked_during_streaming_staging() {
    let tmp = TempDir::new("targz-bomb");
    let tgz_path = tmp.path().join("bomb.tar.gz");
    {
        let file = File::create(&tgz_path).expect("create tar.gz");
        let gz = GzEncoder::new(file, Compression::best());
        let mut tar_builder = tar::Builder::new(gz);
        let payload = vec![0u8; 4 * 1024 * 1024];
        let mut hdr = tar::Header::new_gnu();
        hdr.set_size(payload.len() as u64);
        hdr.set_mode(0o644);
        hdr.set_cksum();
        tar_builder
            .append_data(&mut hdr, "zeros.bin", Cursor::new(payload))
            .expect("append tar payload");
        let gz = tar_builder.into_inner().expect("finish tar");
        gz.finish().expect("finish gz");
    }

    let out_dir = tmp.path().join("out");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut progress = ProgressReporter::noop(TaskKind::Extract);
    let err = extract_archive(
        &tgz_path,
        &ExtractOptions::smart(&out_dir),
        &cancel,
        &pause,
        &mut progress,
    )
    .expect_err("tar.gz zero bomb must be blocked in streaming stage");

    assert!(matches!(err, ArchiveError::SecurityBlocked(_)));
    assert!(!out_dir.join("zeros.bin").exists());
}

#[test]
fn stream_bomb_guard_enforces_single_total_and_ratio_quotas() {
    let tmp = TempDir::new("guard-unit");
    let archive = tmp.path().join("sample.bin");

    // 1. Single-file byte quota
    let policy_single = ZipBombPolicy {
        max_total_uncompressed_bytes: 1024 * 1024,
        max_single_file_bytes: 32 * 1024,
        max_expansion_ratio: 1000.0,
        ratio_min_uncompressed_bytes: 10 * 1024 * 1024,
    };
    let mut g1 = StreamBombGuard::new(&archive, 1024, tmp.path(), policy_single);
    g1.begin_entry(Some(1024));
    assert!(g1.check_and_record(16 * 1024).is_ok());
    assert!(g1.check_and_record(16 * 1024).is_ok());
    assert!(g1.check_and_record(1).is_err());

    // 2. Cumulative total quota across multiple entries
    let policy_total = ZipBombPolicy {
        max_total_uncompressed_bytes: 40 * 1024,
        max_single_file_bytes: 32 * 1024,
        max_expansion_ratio: 1000.0,
        ratio_min_uncompressed_bytes: 10 * 1024 * 1024,
    };
    let mut g2 = StreamBombGuard::new(&archive, 1024, tmp.path(), policy_total);
    g2.begin_entry(None);
    assert!(g2.check_and_record(24 * 1024).is_ok());
    g2.begin_entry(None);
    assert!(g2.check_and_record(16 * 1024).is_ok());
    assert!(g2.check_and_record(1).is_err());
    assert_eq!(g2.total_written_bytes(), 40 * 1024);
}

// ---------------------------------------------------------------------------
// 3. `parse_7z_slt_output` symlink/hardlink detection & staged link rejection
// ---------------------------------------------------------------------------

#[test]
fn parse_7z_slt_output_detects_symlinks_hardlinks_and_unix_modes() {
    let slt = "\
Path = safe/readme.txt
Folder = -
Size = 128
Packed Size = 64
Attributes = A_ -rw-r--r--
Method = LZMA2

Path = escape_sym
Folder = -
Size = 16
Packed Size = 16
Attributes = A
Symbolic Link = ../../etc/passwd

Path = escape_hard
Folder = -
Size = 0
Attributes = A
Hard Link = safe/readme.txt

Path = win_reparse_dir
Folder = +
Size = 0
Attributes = D....L

Path = unix_attr_sym
Folder = -
Size = 10
Attributes = A_ lrwxrwxrwx

Path = unix_octal_mode_sym
Folder = -
Size = 10
Mode = 0120777
";

    let entries = parse_7z_slt_output(slt);
    assert_eq!(entries.len(), 6);

    assert!(!entries[0].is_symlink, "regular file must not be flagged");
    assert!(entries[1].is_symlink, "Symbolic Link field must be detected");
    assert_eq!(
        entries[1].symlink_target.as_deref(),
        Some("../../etc/passwd")
    );
    assert!(entries[2].is_symlink, "Hard Link field must be detected");
    assert_eq!(
        entries[2].symlink_target.as_deref(),
        Some("safe/readme.txt")
    );
    assert!(
        entries[3].is_symlink,
        "Windows Attributes L reparse flag must be detected"
    );
    assert!(
        entries[4].is_symlink,
        "POSIX lrwxrwxrwx permission string must be detected"
    );
    assert!(
        entries[5].is_symlink,
        "UNIX octal mode 0120777 must be detected"
    );

    let archive = PathBuf::from("test.rar");
    assert!(
        validate_external_7z_entries(&archive, &entries[..1]).is_ok(),
        "regular entry list should pass validation"
    );
    let err = validate_external_7z_entries(&archive, &entries)
        .expect_err("entries containing symlinks/hardlinks must be rejected");
    match err {
        ArchiveError::SecurityBlocked(alert) => {
            assert_eq!(alert.symlink_escape_count, 5);
        }
        other => panic!("expected SecurityBlocked, got {other:?}"),
    }
}

#[test]
fn verify_staged_entry_not_link_rejects_hardlink_and_allows_regular_file() {
    let tmp = TempDir::new("staged-link-check");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&staging).expect("create staging");
    let archive = tmp.path().join("sample.rar");

    // Plain regular file with link count == 1 must pass.
    let regular = staging.join("ok.txt");
    fs::write(&regular, b"hello").expect("write regular file");
    let meta = verify_staged_entry_not_link(&archive, &staging, &regular)
        .expect("regular file check")
        .expect("regular file exists");
    assert!(meta.file_type().is_file());

    // Hard link (nNumberOfLinks / nlink > 1) must be rejected before promotion.
    let linked_target = tmp.path().join("outside_secret.txt");
    fs::write(&linked_target, b"secret").expect("write target");
    let hardlink = staging.join("evil_hardlink.txt");
    fs::hard_link(&linked_target, &hardlink).expect("create hard link");
    let err = verify_staged_entry_not_link(&archive, &staging, &hardlink)
        .expect_err("hard link in staging dir must be rejected");
    assert!(
        matches!(err, ArchiveError::SecurityBlocked(_)),
        "expected SecurityBlocked for hard link, got {err:?}"
    );

    // Also test a real OS symlink when the test environment has symlink privileges.
    #[cfg(windows)]
    let sym_res = std::os::windows::fs::symlink_file(&linked_target, staging.join("evil_sym.txt"));
    #[cfg(unix)]
    let sym_res = std::os::unix::fs::symlink(&linked_target, staging.join("evil_sym.txt"));
    if sym_res.is_ok() {
        let sym_err = verify_staged_entry_not_link(&archive, &staging, &staging.join("evil_sym.txt"))
            .expect_err("symlink in staging dir must be rejected");
        assert!(matches!(sym_err, ArchiveError::SecurityBlocked(_)));
    }
}

// ---------------------------------------------------------------------------
// 4. Malformed RAR5 vint / offset overflow returns Err without panicking
// ---------------------------------------------------------------------------

#[test]
fn malformed_rar5_vint_and_overflow_offsets_return_err_without_panic() {
    let tmp = TempDir::new("rar5-overflow");

    // Case 1: File header with `name_len = u64::MAX` (overflows `cur + name_len`).
    let mut rar_huge_name = b"Rar!\x1A\x07\x01\x00".to_vec();
    {
        let mut body = Vec::new();
        encode_vint(2, &mut body); // type = File
        encode_vint(0, &mut body); // flags = 0
        encode_vint(0, &mut body); // fflags
        encode_vint(0, &mut body); // unpacked_size
        encode_vint(0, &mut body); // attrs
        encode_vint(0, &mut body); // comp_info
        encode_vint(0, &mut body); // host_os
        encode_vint(u64::MAX, &mut body); // overflowing name_len
        push_rar5_block(&mut rar_huge_name, &body, &[]);
    }
    let p1 = tmp.write_file("huge_name.rar", &rar_huge_name);
    assert!(matches!(
        open_archive(&p1, None, "en-US"),
        Err(ArchiveError::CorruptArchive(_))
    ));

    // Case 2: File header with `extra_size = u64::MAX` (overflows `cur + extra_size`).
    let mut rar_huge_extra = b"Rar!\x1A\x07\x01\x00".to_vec();
    {
        let mut body = Vec::new();
        encode_vint(2, &mut body); // type = File
        encode_vint(1, &mut body); // flags: extra area present
        encode_vint(u64::MAX, &mut body); // overflowing extra_size
        encode_vint(0, &mut body); // fflags
        encode_vint(0, &mut body); // unpacked_size
        encode_vint(0, &mut body); // attrs
        encode_vint(0, &mut body); // comp_info
        encode_vint(0, &mut body); // host_os
        encode_vint(5, &mut body); // name_len
        body.extend_from_slice(b"a.txt");
        push_rar5_block(&mut rar_huge_extra, &body, &[]);
    }
    let p2 = tmp.write_file("huge_extra.rar", &rar_huge_extra);
    assert!(matches!(
        open_archive(&p2, None, "en-US"),
        Err(ArchiveError::CorruptArchive(_))
    ));

    // Case 3: File header with `data_size = u64::MAX` (overflows `data_offset + data_size`).
    let mut rar_huge_data = b"Rar!\x1A\x07\x01\x00".to_vec();
    {
        let mut body = Vec::new();
        encode_vint(2, &mut body); // type = File
        encode_vint(2, &mut body); // flags: data area present
        encode_vint(u64::MAX, &mut body); // overflowing data_size
        encode_vint(0, &mut body); // fflags
        encode_vint(0, &mut body); // unpacked_size
        encode_vint(0, &mut body); // attrs
        encode_vint(0, &mut body); // comp_info
        encode_vint(0, &mut body); // host_os
        encode_vint(5, &mut body); // name_len
        body.extend_from_slice(b"b.txt");
        push_rar5_block(&mut rar_huge_data, &body, &[]);
    }
    let p3 = tmp.write_file("huge_data.rar", &rar_huge_data);
    assert!(matches!(
        open_archive(&p3, None, "en-US"),
        Err(ArchiveError::CorruptArchive(_))
    ));

    // Case 4: 10th byte of vint exceeds 64-bit boundary (0x7F at shift 63).
    let mut rar_bad_vint = b"Rar!\x1A\x07\x01\x00".to_vec();
    rar_bad_vint.extend_from_slice(&0u32.to_le_bytes()); // CRC
    rar_bad_vint.extend_from_slice(&[
        0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7F,
    ]);
    let p4 = tmp.write_file("bad_vint.rar", &rar_bad_vint);
    assert!(matches!(
        open_archive(&p4, None, "en-US"),
        Err(ArchiveError::CorruptArchive(_))
    ));

    // Case 5: Extra area record with overflowing `rec_size = u64::MAX`.
    let mut rar_bad_extra_rec = b"Rar!\x1A\x07\x01\x00".to_vec();
    {
        let mut extra = Vec::new();
        encode_vint(u64::MAX, &mut extra); // rec_size overflows extra.len()
        let mut body = Vec::new();
        encode_vint(2, &mut body); // type = File
        encode_vint(1, &mut body); // flags: extra area present
        encode_vint(extra.len() as u64, &mut body);
        encode_vint(0, &mut body); // fflags
        encode_vint(0, &mut body); // unpacked_size
        encode_vint(0, &mut body); // attrs
        encode_vint(0, &mut body); // comp_info
        encode_vint(0, &mut body); // host_os
        encode_vint(5, &mut body); // name_len
        body.extend_from_slice(b"c.txt");
        body.extend_from_slice(&extra);
        push_rar5_block(&mut rar_bad_extra_rec, &body, &[]);
    }
    let p5 = tmp.write_file("bad_extra_rec.rar", &rar_bad_extra_rec);
    assert!(matches!(
        open_archive(&p5, None, "en-US"),
        Err(ArchiveError::CorruptArchive(_))
    ));
}
