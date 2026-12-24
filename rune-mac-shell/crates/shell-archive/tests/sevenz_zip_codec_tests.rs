//! Codec matrix integration tests for `sevenz_codec` (`.7z`) and `zip_codec` (`.zip`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use shell_archive::codecs::{
    create_archive, edit_archive_in_place, extract_archive, open_archive, read_entry_bytes,
    test_archive,
};
use shell_archive::model::{
    ArchiveError, Codepage, CompressFormat, CompressLevel, CompressSpec, ConflictPolicy,
    EditOperation, EncryptionSpec, ExtractMode, ExtractOptions, SplitPreset, TaskKind,
    TaskSnapshot,
};
use shell_archive::ops::queue::{CancelToken, PauseFlag, ProgressReporter};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanoarchive-7z-zip-{}-{}-{tag}",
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

// ===========================================================================
// Section A: `sevenz_codec` matrix (10 tests)
// ===========================================================================

#[test]
fn sevenz_single_and_multi_file_roundtrip() {
    let tmp = TempDir::new("7z-single-multi");
    let solo = tmp.write_file("solo.txt", b"Single 7z entry payload");
    let bin_a = deterministic_bytes(3072, 11);
    let bin_b = deterministic_bytes(2048, 23);
    let multi_a = tmp.write_file("m/a.bin", &bin_a);
    let multi_b = tmp.write_file("m/b.bin", &bin_b);

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let solo_7z = tmp.path().join("solo.7z");
    create_archive(
        &compress_spec(vec![solo], solo_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create solo 7z");
    let solo_idx = open_archive(&solo_7z, None, "en-US").expect("open solo 7z");
    assert_eq!(solo_idx.entries.len(), 1);
    assert_eq!(solo_idx.entries[0].path, "solo.txt");
    assert_eq!(solo_idx.entries[0].size_bytes, 23);
    assert!(solo_idx.entries[0].crc32.is_some());

    let solo_out = tmp.path().join("solo_out");
    let solo_sum = extract_archive(
        &solo_7z,
        &ExtractOptions::smart(&solo_out),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("extract solo 7z");
    assert_eq!(solo_sum.extracted_files, 1);
    assert_eq!(
        fs::read(solo_out.join("solo.txt")).expect("read solo"),
        b"Single 7z entry payload"
    );

    let multi_7z = tmp.path().join("multi.7z");
    create_archive(
        &compress_spec(vec![multi_a, multi_b], multi_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create multi 7z");
    let multi_idx = open_archive(&multi_7z, None, "en-US").expect("open multi 7z");
    assert_eq!(multi_idx.stats.file_count, 2);
    assert_eq!(
        read_entry_bytes(&multi_7z, "a.bin", Codepage::Auto, None, 4096).expect("read a.bin"),
        bin_a
    );
    assert_eq!(
        read_entry_bytes(&multi_7z, "b.bin", Codepage::Auto, None, 4096).expect("read b.bin"),
        bin_b
    );

    let multi_out = tmp.path().join("multi_out");
    let multi_sum = extract_archive(
        &multi_7z,
        &ExtractOptions {
            mode: ExtractMode::Here,
            ..ExtractOptions::smart(&multi_out)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("extract multi 7z");
    assert_eq!(multi_sum.extracted_files, 2);
    assert_eq!(fs::read(multi_out.join("a.bin")).expect("read a"), bin_a);
    assert_eq!(fs::read(multi_out.join("b.bin")).expect("read b"), bin_b);
    assert!(
        test_archive(&multi_7z, None, None, &cancel, &pause, &mut rep)
            .expect("test multi 7z")
            .is_ok()
    );
}

#[test]
fn sevenz_nested_dirs_empty_dirs_unicode_and_zero_byte_roundtrip() {
    let tmp = TempDir::new("7z-unicode-empty");
    let root = tmp.path().join("归档目录");
    fs::create_dir_all(root.join("空子目录/更深空目录")).expect("create nested empty dirs");
    tmp.write_file("归档目录/空白.txt", b"");
    tmp.write_file(
        "归档目录/子目录/报告_2026.txt",
        "7z 中文路径与嵌套目录内容".as_bytes(),
    );

    let arc_7z = tmp.path().join("unicode_tree.7z");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &compress_spec(vec![root], arc_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create unicode 7z");

    let idx = open_archive(&arc_7z, None, "zh-CN").expect("open unicode 7z");
    let paths: Vec<&str> = idx.entries.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains(&"归档目录/空白.txt"), "{paths:?}");
    assert!(paths.contains(&"归档目录/空子目录/更深空目录"), "{paths:?}");
    assert!(paths.contains(&"归档目录/子目录/报告_2026.txt"), "{paths:?}");
    assert_eq!(
        read_entry_bytes(&arc_7z, "归档目录/空白.txt", Codepage::Auto, None, 64)
            .expect("read zero byte 7z entry"),
        b""
    );

    let out_dir = tmp.path().join("out");
    let sum = extract_archive(
        &arc_7z,
        &ExtractOptions::smart(&out_dir),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("extract unicode 7z");
    assert_eq!(sum.extracted_files, 2);
    assert!(out_dir.join("归档目录/空子目录/更深空目录").is_dir());
    assert_eq!(
        fs::read(out_dir.join("归档目录/空白.txt")).expect("read empty"),
        b""
    );
    assert_eq!(
        fs::read(out_dir.join("归档目录/子目录/报告_2026.txt")).expect("read chinese"),
        "7z 中文路径与嵌套目录内容".as_bytes()
    );
}

#[test]
fn sevenz_selective_single_entry_and_subtree_extract() {
    let tmp = TempDir::new("7z-selective");
    tmp.write_file("bundle/alpha/one.txt", b"one");
    tmp.write_file("bundle/alpha/two.txt", b"two");
    tmp.write_file("bundle/beta/three.txt", b"three");

    let arc_7z = tmp.path().join("sel.7z");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &compress_spec(
            vec![tmp.path().join("bundle")],
            arc_7z.clone(),
            CompressFormat::SevenZ,
        ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create 7z");

    let single_dir = tmp.path().join("single");
    let s1 = extract_archive(
        &arc_7z,
        &ExtractOptions {
            mode: ExtractMode::Here,
            selected_entries: Some(vec!["bundle/beta/three.txt".to_string()]),
            ..ExtractOptions::smart(&single_dir)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("extract single 7z file");
    assert_eq!(s1.extracted_files, 1);
    assert_eq!(
        fs::read(single_dir.join("bundle/beta/three.txt")).expect("read three"),
        b"three"
    );
    assert!(!single_dir.join("bundle/alpha/one.txt").exists());

    let sub_dir = tmp.path().join("sub");
    let s2 = extract_archive(
        &arc_7z,
        &ExtractOptions {
            mode: ExtractMode::Here,
            selected_entries: Some(vec!["bundle/alpha".to_string()]),
            strip_prefix: Some("bundle/alpha".to_string()),
            ..ExtractOptions::smart(&sub_dir)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("extract subtree 7z");
    assert_eq!(s2.extracted_files, 2);
    assert_eq!(fs::read(sub_dir.join("one.txt")).expect("read one"), b"one");
    assert_eq!(fs::read(sub_dir.join("two.txt")).expect("read two"), b"two");
    assert!(!sub_dir.join("three.txt").exists());
}

#[test]
fn sevenz_conflict_policy_overwrite_skip_rename_and_ask() {
    let tmp = TempDir::new("7z-conflicts");
    let src = tmp.write_file("src/doc.txt", b"SEVENZ_FRESH");
    let arc_7z = tmp.path().join("doc.7z");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &compress_spec(vec![src], arc_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create 7z");

    let cases = [
        ("overwrite", ConflictPolicy::OverwriteAll, 1usize, 0usize, b"SEVENZ_FRESH".as_slice(), false),
        ("skip", ConflictPolicy::SkipExisting, 0, 1, b"DISK_ORIGINAL".as_slice(), false),
        ("rename", ConflictPolicy::AutoRename, 1, 0, b"DISK_ORIGINAL".as_slice(), true),
        ("ask", ConflictPolicy::Ask, 0, 1, b"DISK_ORIGINAL".as_slice(), false),
    ];

    for (tag, policy, exp_files, exp_skips, exp_orig, exp_renamed) in cases {
        let dest = tmp.path().join(format!("dest_{tag}"));
        fs::create_dir_all(&dest).expect("create dest");
        let existing = dest.join("doc.txt");
        fs::write(&existing, b"DISK_ORIGINAL").expect("seed existing");

        let opts = ExtractOptions {
            mode: ExtractMode::Here,
            conflict_policy: policy,
            ..ExtractOptions::smart(&dest)
        };
        let sum = extract_archive(&arc_7z, &opts, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("7z conflict {tag}: {e}"));
        assert_eq!(sum.extracted_files, exp_files, "case={tag}");
        assert_eq!(sum.skipped_conflicts, exp_skips, "case={tag}");
        assert_eq!(fs::read(&existing).expect("read existing"), exp_orig, "case={tag}");

        let renamed = dest.join("doc (2).txt");
        assert_eq!(renamed.exists(), exp_renamed, "case={tag}");
        if exp_renamed {
            assert_eq!(
                fs::read(&renamed).expect("read renamed"),
                b"SEVENZ_FRESH",
                "case={tag}"
            );
        }
    }
}

#[test]
fn sevenz_corrupt_header_truncated_payload_and_empty_file_errors() {
    let tmp = TempDir::new("7z-corrupt-cases");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let src = tmp.write_file("in/payload.bin", &deterministic_bytes(4096, 73));
    let real_7z = tmp.path().join("real.7z");
    create_archive(
        &compress_spec(vec![src], real_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create real 7z");
    let real_bytes = fs::read(&real_7z).expect("read real 7z");

    let empty_7z = tmp.write_file("empty.7z", b"");
    let bad_sig_7z = tmp.write_file("bad_sig.7z", b"NOT_A_7Z_HEADER_1234567890");
    let bad_hdr_7z = tmp.write_file("bad_hdr.7z", b"7z\xBC\xAF\x27\x1C\x00\x04\xFF\xEE\xDD");
    let trunc_7z = tmp.write_file("truncated.7z", &real_bytes[..real_bytes.len() / 2]);

    for (label, path) in [
        ("empty", &empty_7z),
        ("bad_sig", &bad_sig_7z),
        ("bad_hdr", &bad_hdr_7z),
        ("truncated", &trunc_7z),
    ] {
        assert!(
            open_archive(path, None, "en-US").is_err(),
            "{label} 7z open_archive must return Err"
        );
        let out_dir = tmp.path().join(format!("out_{label}"));
        assert!(
            extract_archive(
                path,
                &ExtractOptions::smart(&out_dir),
                &cancel,
                &pause,
                &mut rep
            )
            .is_err(),
            "{label} 7z extract_archive must return Err"
        );
    }
}

#[test]
fn sevenz_smart_extract_single_root_vs_multi_root_and_modes() {
    let tmp = TempDir::new("7z-smart-extract");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    tmp.write_file("app_root/a.txt", b"A");
    tmp.write_file("app_root/sub/b.txt", b"B");
    let single_root_7z = tmp.path().join("single_pkg.7z");
    create_archive(
        &compress_spec(
            vec![tmp.path().join("app_root")],
            single_root_7z.clone(),
            CompressFormat::SevenZ,
        ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create single-root 7z");

    let f_first = tmp.write_file("flat/first.txt", b"1");
    let f_second = tmp.write_file("flat/second.txt", b"2");
    tmp.write_file("flat/extra/third.txt", b"3");
    let multi_root_7z = tmp.path().join("multi_pkg.7z");
    create_archive(
        &compress_spec(
            vec![f_first, f_second, tmp.path().join("flat/extra")],
            multi_root_7z.clone(),
            CompressFormat::SevenZ,
        ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create multi-root 7z");

    // Smart on single root: extracts directly into dest/app_root (no double nesting).
    let dest_single_smart = tmp.path().join("dest_single_smart");
    let sum1 = extract_archive(
        &single_root_7z,
        &ExtractOptions::smart(&dest_single_smart),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("smart extract single-root 7z");
    assert_eq!(sum1.output_dir, dest_single_smart);
    assert!(dest_single_smart.join("app_root/a.txt").is_file());
    assert!(!dest_single_smart.join("single_pkg").exists());

    // Smart on multi root: creates `dest/multi_pkg/` subfolder automatically.
    let dest_multi_smart = tmp.path().join("dest_multi_smart");
    let sum2 = extract_archive(
        &multi_root_7z,
        &ExtractOptions::smart(&dest_multi_smart),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("smart extract multi-root 7z");
    assert_eq!(sum2.output_dir, dest_multi_smart.join("multi_pkg"));
    assert!(dest_multi_smart.join("multi_pkg/first.txt").is_file());
    assert!(dest_multi_smart.join("multi_pkg/extra/third.txt").is_file());

    // ExtractMode::Here on multi root: extracts directly into dest without subfolder.
    let dest_multi_here = tmp.path().join("dest_multi_here");
    let sum3 = extract_archive(
        &multi_root_7z,
        &ExtractOptions {
            mode: ExtractMode::Here,
            ..ExtractOptions::smart(&dest_multi_here)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("here extract multi-root 7z");
    assert_eq!(sum3.output_dir, dest_multi_here);
    assert!(dest_multi_here.join("first.txt").is_file());

    // ExtractMode::Subfolder on single root: forces `dest/single_pkg/app_root/`.
    let dest_single_sub = tmp.path().join("dest_single_sub");
    let sum4 = extract_archive(
        &single_root_7z,
        &ExtractOptions {
            mode: ExtractMode::Subfolder,
            ..ExtractOptions::smart(&dest_single_sub)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("subfolder extract single-root 7z");
    assert_eq!(sum4.output_dir, dest_single_sub.join("single_pkg"));
    assert!(dest_single_sub.join("single_pkg/app_root/sub/b.txt").is_file());
}

#[test]
fn sevenz_inplace_edit_add_delete_rename_update_and_mkdir() {
    let tmp = TempDir::new("7z-inplace-edit");
    let f1 = tmp.write_file("in/alpha.txt", b"alpha v1");
    let f2 = tmp.write_file("in/drop.txt", b"delete me");
    let f3 = tmp.write_file("in/move_me.txt", b"moved body");
    let arc_7z = tmp.path().join("edit.7z");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    create_archive(
        &compress_spec(vec![f1, f2, f3], arc_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create 7z");

    let alpha_v2 = tmp.write_file("patch/alpha_v2.txt", b"alpha v2 updated");
    let extra = tmp.write_file("patch/gamma.txt", b"gamma added");
    edit_archive_in_place(
        &arc_7z,
        &[
            EditOperation::DeleteEntries {
                entry_paths: vec!["drop.txt".to_string()],
            },
            EditOperation::UpdateFileBytes {
                entry_path: "alpha.txt".to_string(),
                source_file: alpha_v2,
            },
            EditOperation::AddFiles {
                sources: vec![extra],
                target_dir: "docs".to_string(),
            },
            EditOperation::CreateDirectory {
                dir_path: "empty_sub".to_string(),
            },
            EditOperation::RenameEntry {
                old_path: "move_me.txt".to_string(),
                new_path: "moved/final.txt".to_string(),
            },
        ],
        None,
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("edit 7z in place");

    let idx = open_archive(&arc_7z, None, "en-US").expect("reopen edited 7z");
    let paths: Vec<&str> = idx.entries.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains(&"alpha.txt"), "{paths:?}");
    assert!(paths.contains(&"docs/gamma.txt"), "{paths:?}");
    assert!(paths.contains(&"empty_sub"), "{paths:?}");
    assert!(paths.contains(&"moved/final.txt"), "{paths:?}");
    assert!(!paths.contains(&"drop.txt"), "{paths:?}");
    assert!(!paths.contains(&"move_me.txt"), "{paths:?}");

    assert_eq!(
        read_entry_bytes(&arc_7z, "alpha.txt", Codepage::Auto, None, 256).expect("read alpha"),
        b"alpha v2 updated"
    );
    assert_eq!(
        read_entry_bytes(&arc_7z, "moved/final.txt", Codepage::Auto, None, 256).expect("read moved"),
        b"moved body"
    );
    assert!(
        test_archive(&arc_7z, None, None, &cancel, &pause, &mut rep)
            .expect("test edited 7z")
            .is_ok()
    );
}

#[test]
fn sevenz_progress_monotonic_and_cancel_aborts() {
    let tmp = TempDir::new("7z-progress-cancel");
    let f1 = tmp.write_file("in/1.bin", &deterministic_bytes(4096, 1));
    let f2 = tmp.write_file("in/2.bin", &deterministic_bytes(4096, 2));
    let arc_7z = tmp.path().join("prog.7z");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let snaps_store = Arc::new(Mutex::new(Vec::<TaskSnapshot>::new()));
    let snaps_cb = Arc::clone(&snaps_store);
    let mut rep = ProgressReporter::new(10, TaskKind::Compress, "7z", "prog", move |s| {
        snaps_cb.lock().expect("lock").push(s.clone());
    });
    create_archive(
        &compress_spec(vec![f1.clone(), f2.clone()], arc_7z.clone(), CompressFormat::SevenZ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create 7z with progress");
    rep.finish_ok(Some(arc_7z.clone()));
    assert_monotonic_snapshots(&snaps_store.lock().expect("lock"));
    assert_eq!(rep.snapshot().completed_items, 2);

    // Pre-cancelled create must return Cancelled and clean up partial archive.
    let cancelled_out = tmp.path().join("aborted.7z");
    let pre_cancel = CancelToken::new();
    pre_cancel.cancel();
    let mut noop = ProgressReporter::noop(TaskKind::Compress);
    let err_create = create_archive(
        &compress_spec(vec![f1, f2], cancelled_out.clone(), CompressFormat::SevenZ),
        &pre_cancel,
        &pause,
        &mut noop,
    )
    .expect_err("cancelled 7z create must fail");
    assert!(matches!(err_create, ArchiveError::Cancelled));
    assert!(!cancelled_out.exists());

    // Callback-cancelled extract must abort cleanly.
    let mid_cancel = CancelToken::new();
    let mid_cancel_cb = mid_cancel.clone();
    let mut cancel_rep = ProgressReporter::new(11, TaskKind::Extract, "7z", "cancel", move |s| {
        if s.total_items > 0 {
            mid_cancel_cb.cancel();
        }
    });
    let err_ext = extract_archive(
        &arc_7z,
        &ExtractOptions::smart(tmp.path().join("out_cancel")),
        &mid_cancel,
        &pause,
        &mut cancel_rep,
    )
    .expect_err("cancelled 7z extract must fail");
    assert!(matches!(err_ext, ArchiveError::Cancelled));
}

#[test]
fn sevenz_wrong_password_on_extract_and_test_rejected() {
    let tmp = TempDir::new("7z-pw-matrix");
    let src = tmp.write_file("in/secret.txt", b"Classified 7z data");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    // 1. Encrypted headers (`encrypt_file_names = true`): open/extract/test all enforce exact error.
    let enc_hdr_7z = tmp.path().join("encrypted_hdr.7z");
    let mut spec_enc = compress_spec(vec![src.clone()], enc_hdr_7z.clone(), CompressFormat::SevenZ);
    spec_enc.encryption = Some(EncryptionSpec {
        password: "correct-7z-pw".to_string(),
        use_aes256: true,
        encrypt_file_names: true,
    });
    create_archive(&spec_enc, &cancel, &pause, &mut rep).expect("create header-encrypted 7z");

    assert!(matches!(
        extract_archive(
            &enc_hdr_7z,
            &ExtractOptions::smart(tmp.path().join("out_none_enc")),
            &cancel,
            &pause,
            &mut rep
        ),
        Err(ArchiveError::PasswordRequired)
    ));
    assert!(matches!(
        extract_archive(
            &enc_hdr_7z,
            &ExtractOptions {
                password: Some("wrong-pw".to_string()),
                ..ExtractOptions::smart(tmp.path().join("out_wrong_enc"))
            },
            &cancel,
            &pause,
            &mut rep
        ),
        Err(ArchiveError::WrongPassword)
    ));
    assert!(matches!(
        test_archive(&enc_hdr_7z, Some("wrong-pw"), None, &cancel, &pause, &mut rep),
        Err(ArchiveError::WrongPassword)
    ));

    // 2. Visible headers (`encrypt_file_names = false`): listing opens without pw, payload rejects bad pw.
    let vis_hdr_7z = tmp.path().join("visible_hdr.7z");
    let mut spec_vis = compress_spec(vec![src], vis_hdr_7z.clone(), CompressFormat::SevenZ);
    spec_vis.encryption = Some(EncryptionSpec {
        password: "correct-7z-pw".to_string(),
        use_aes256: true,
        encrypt_file_names: false,
    });
    create_archive(&spec_vis, &cancel, &pause, &mut rep).expect("create payload-encrypted 7z");

    let idx_vis = open_archive(&vis_hdr_7z, None, "en-US").expect("visible header opens");
    assert!(!idx_vis.stats.has_encrypted_headers);
    assert!(matches!(
        extract_archive(
            &vis_hdr_7z,
            &ExtractOptions::smart(tmp.path().join("out_none_vis")),
            &cancel,
            &pause,
            &mut rep
        ),
        Err(ArchiveError::PasswordRequired)
    ));
    let out_wrong_vis = tmp.path().join("out_wrong_vis");
    assert!(
        extract_archive(
            &vis_hdr_7z,
            &ExtractOptions {
                password: Some("wrong-pw".to_string()),
                ..ExtractOptions::smart(&out_wrong_vis)
            },
            &cancel,
            &pause,
            &mut rep
        )
        .is_err()
    );
    assert!(!out_wrong_vis.join("secret.txt").exists());
    if let Ok(report) = test_archive(&vis_hdr_7z, Some("wrong-pw"), None, &cancel, &pause, &mut rep)
    {
        assert!(!report.is_ok(), "wrong password must fail integrity test");
    }

    // 3. Correct password succeeds on both archives.
    for (tag, arc) in [("enc", &enc_hdr_7z), ("vis", &vis_hdr_7z)] {
        let out_ok = tmp.path().join(format!("out_ok_{tag}"));
        let ok_opts = ExtractOptions {
            password: Some("correct-7z-pw".to_string()),
            ..ExtractOptions::smart(&out_ok)
        };
        let sum = extract_archive(arc, &ok_opts, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("extract {tag} with right pw: {e}"));
        assert_eq!(sum.extracted_files, 1);
        assert_eq!(
            fs::read(out_ok.join("secret.txt")).expect("read decrypted"),
            b"Classified 7z data"
        );
        assert!(
            test_archive(arc, Some("correct-7z-pw"), None, &cancel, &pause, &mut rep)
                .expect("test with right pw")
                .is_ok()
        );
    }
}

#[test]
fn sevenz_bitflip_payload_fails_integrity_test() {
    let tmp = TempDir::new("7z-bitflip");
    let marker = b"SEVENZ_CORRUPT_TARGET_PAYLOAD_";
    let payload = marker.repeat(32);
    let src = tmp.write_file("in/data.bin", &payload);
    let arc_7z = tmp.path().join("stored.7z");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    let mut spec = compress_spec(vec![src], arc_7z.clone(), CompressFormat::SevenZ);
    spec.level = CompressLevel::Store;
    create_archive(&spec, &cancel, &pause, &mut rep).expect("create store 7z");

    let mut raw = fs::read(&arc_7z).expect("read 7z");
    let pos = raw
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("locate stored payload marker in 7z");
    raw[pos + 5] ^= 0xFF;
    fs::write(&arc_7z, &raw).expect("write bit-flipped 7z");

    if let Ok(report) = test_archive(&arc_7z, None, None, &cancel, &pause, &mut rep) {
        assert!(!report.is_ok(), "bit-flipped 7z must report integrity issue");
    }
}

// ===========================================================================
// Section B: `zip_codec` compression levels, encryption & extract modes (5 tests)
// ===========================================================================

#[test]
fn zip_compression_levels_store_fast_normal_high_ultra_roundtrip() {
    let tmp = TempDir::new("zip-levels");
    let repetitive = b"NanoArchive ZIP compression level verification block! ".repeat(256);
    let src = tmp.write_file("in/repeat.txt", &repetitive);

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    let mut store_zip_size = 0u64;
    let levels = [
        (CompressLevel::Store, "store", "Stored"),
        (CompressLevel::Fast, "fast", "Deflated"),
        (CompressLevel::Normal, "normal", "Deflated"),
        (CompressLevel::High, "high", "Deflated"),
        (CompressLevel::Ultra, "ultra", "Deflated"),
    ];

    for (level, tag, expected_method) in levels {
        let zip_path = tmp.path().join(format!("lvl_{tag}.zip"));
        let mut spec = compress_spec(vec![src.clone()], zip_path.clone(), CompressFormat::Zip);
        spec.level = level;
        create_archive(&spec, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("create zip level={tag}: {e}"));

        let idx = open_archive(&zip_path, None, "en-US").expect("open zip");
        assert_eq!(idx.entries.len(), 1);
        assert_eq!(idx.entries[0].method, expected_method, "level={tag}");
        if level == CompressLevel::Store {
            store_zip_size = idx.stats.archive_file_bytes;
            assert_eq!(idx.entries[0].compressed_bytes, Some(repetitive.len() as u64));
        } else {
            assert!(
                idx.stats.archive_file_bytes < store_zip_size,
                "deflated level={tag} should be smaller than Store"
            );
        }

        let out_dir = tmp.path().join(format!("out_{tag}"));
        let sum = extract_archive(
            &zip_path,
            &ExtractOptions::smart(&out_dir),
            &cancel,
            &pause,
            &mut rep,
        )
        .unwrap_or_else(|e| panic!("extract zip level={tag}: {e}"));
        assert_eq!(sum.extracted_files, 1);
        assert_eq!(
            fs::read(out_dir.join("repeat.txt")).expect("read extracted"),
            repetitive
        );
    }
}

#[test]
fn zip_aes256_and_legacy_zipcrypto_password_verification() {
    let tmp = TempDir::new("zip-crypto");
    let src = tmp.write_file("in/vault.txt", b"Confidential ZIP payload 2026");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    for (tag, use_aes256) in [("aes256", true), ("zipcrypto", false)] {
        let zip_path = tmp.path().join(format!("{tag}.zip"));
        let mut spec = compress_spec(vec![src.clone()], zip_path.clone(), CompressFormat::Zip);
        spec.encryption = Some(EncryptionSpec {
            password: "zip-secret-pass".to_string(),
            use_aes256,
            encrypt_file_names: false,
        });
        create_archive(&spec, &cancel, &pause, &mut rep).expect("create encrypted zip");

        assert!(matches!(
            read_entry_bytes(&zip_path, "vault.txt", Codepage::Auto, None, 256),
            Err(ArchiveError::PasswordRequired)
        ));
        assert!(matches!(
            test_archive(&zip_path, None, None, &cancel, &pause, &mut rep),
            Err(ArchiveError::PasswordRequired)
        ));

        let out_wrong = tmp.path().join(format!("wrong_{tag}"));
        let wrong_opts = ExtractOptions {
            password: Some("bad-pw".to_string()),
            ..ExtractOptions::smart(&out_wrong)
        };
        if use_aes256 {
            assert!(matches!(
                read_entry_bytes(&zip_path, "vault.txt", Codepage::Auto, Some("bad-pw"), 256),
                Err(ArchiveError::WrongPassword)
            ));
            assert!(matches!(
                test_archive(&zip_path, Some("bad-pw"), None, &cancel, &pause, &mut rep),
                Err(ArchiveError::WrongPassword)
            ));
            assert!(matches!(
                extract_archive(&zip_path, &wrong_opts, &cancel, &pause, &mut rep),
                Err(ArchiveError::WrongPassword)
            ));
        } else {
            assert!(
                read_entry_bytes(&zip_path, "vault.txt", Codepage::Auto, Some("bad-pw"), 256)
                    .is_err()
            );
            assert!(extract_archive(&zip_path, &wrong_opts, &cancel, &pause, &mut rep).is_err());
            if let Ok(r) = test_archive(&zip_path, Some("bad-pw"), None, &cancel, &pause, &mut rep)
            {
                assert!(!r.is_ok(), "wrong ZipCrypto password must fail test");
            }
        }

        let out_ok = tmp.path().join(format!("ok_{tag}"));
        let ok_opts = ExtractOptions {
            password: Some("zip-secret-pass".to_string()),
            ..ExtractOptions::smart(&out_ok)
        };
        let sum = extract_archive(&zip_path, &ok_opts, &cancel, &pause, &mut rep)
            .unwrap_or_else(|e| panic!("extract {tag} zip: {e}"));
        assert_eq!(sum.extracted_files, 1);
        assert_eq!(
            fs::read(out_ok.join("vault.txt")).expect("read decrypted"),
            b"Confidential ZIP payload 2026"
        );
        assert!(
            test_archive(&zip_path, Some("zip-secret-pass"), None, &cancel, &pause, &mut rep)
                .expect("test encrypted zip")
                .is_ok()
        );
    }
}

#[test]
fn zip_extract_modes_smart_here_subfolder_custom_dir() {
    let tmp = TempDir::new("zip-extract-modes");
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);

    tmp.write_file("solo_dir/inside.txt", b"inside");
    let single_zip = tmp.path().join("one_root.zip");
    create_archive(
        &compress_spec(
            vec![tmp.path().join("solo_dir")],
            single_zip.clone(),
            CompressFormat::Zip,
        ),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create single-root zip");

    let f1 = tmp.write_file("multi/a.txt", b"a");
    let f2 = tmp.write_file("multi/b.txt", b"b");
    let multi_zip = tmp.path().join("two_roots.zip");
    create_archive(
        &compress_spec(vec![f1, f2], multi_zip.clone(), CompressFormat::Zip),
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("create multi-root zip");

    let d1 = tmp.path().join("d_smart_single");
    let s1 = extract_archive(&single_zip, &ExtractOptions::smart(&d1), &cancel, &pause, &mut rep)
        .expect("smart single");
    assert_eq!(s1.output_dir, d1);
    assert!(d1.join("solo_dir/inside.txt").is_file());

    let d2 = tmp.path().join("d_smart_multi");
    let s2 = extract_archive(&multi_zip, &ExtractOptions::smart(&d2), &cancel, &pause, &mut rep)
        .expect("smart multi");
    assert_eq!(s2.output_dir, d2.join("two_roots"));
    assert!(d2.join("two_roots/a.txt").is_file());
    assert!(d2.join("two_roots/b.txt").is_file());

    let d3 = tmp.path().join("d_here_multi");
    let s3 = extract_archive(
        &multi_zip,
        &ExtractOptions {
            mode: ExtractMode::Here,
            ..ExtractOptions::smart(&d3)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("here multi");
    assert_eq!(s3.output_dir, d3);
    assert!(d3.join("a.txt").is_file());

    let d4 = tmp.path().join("d_sub_single");
    let s4 = extract_archive(
        &single_zip,
        &ExtractOptions {
            mode: ExtractMode::Subfolder,
            ..ExtractOptions::smart(&d4)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("subfolder single");
    assert_eq!(s4.output_dir, d4.join("one_root"));
    assert!(d4.join("one_root/solo_dir/inside.txt").is_file());

    let d5 = tmp.path().join("custom_target");
    let s5 = extract_archive(
        &multi_zip,
        &ExtractOptions {
            mode: ExtractMode::CustomDir,
            ..ExtractOptions::smart(&d5)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("custom dir multi");
    assert_eq!(s5.output_dir, d5);
    assert!(d5.join("b.txt").is_file());
}

#[test]
fn zip_conflict_policies_overwrite_skip_rename_and_selective_extract() {
    let tmp = TempDir::new("zip-conflicts-sel");
    tmp.write_file("pkg/keep.txt", b"ZIP_NEW");
    tmp.write_file("pkg/other.txt", b"ZIP_OTHER");
    let zip_path = tmp.path().join("pkg.zip");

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

    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).expect("create dest");
    fs::write(dest.join("keep.txt"), b"DISK_OLD").expect("seed keep");

    let s_skip = extract_archive(
        &zip_path,
        &ExtractOptions {
            mode: ExtractMode::Here,
            conflict_policy: ConflictPolicy::SkipExisting,
            selected_entries: Some(vec!["pkg/keep.txt".to_string()]),
            strip_prefix: Some("pkg".to_string()),
            ..ExtractOptions::smart(&dest)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("zip skip");
    assert_eq!(s_skip.skipped_conflicts, 1);
    assert_eq!(fs::read(dest.join("keep.txt")).expect("read old"), b"DISK_OLD");
    assert!(!dest.join("other.txt").exists());

    let s_ren = extract_archive(
        &zip_path,
        &ExtractOptions {
            mode: ExtractMode::Here,
            conflict_policy: ConflictPolicy::AutoRename,
            selected_entries: Some(vec!["pkg/keep.txt".to_string()]),
            strip_prefix: Some("pkg".to_string()),
            ..ExtractOptions::smart(&dest)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("zip rename");
    assert_eq!(s_ren.extracted_files, 1);
    assert_eq!(fs::read(dest.join("keep (2).txt")).expect("read renamed"), b"ZIP_NEW");

    let s_ow = extract_archive(
        &zip_path,
        &ExtractOptions {
            mode: ExtractMode::Here,
            conflict_policy: ConflictPolicy::OverwriteAll,
            selected_entries: Some(vec!["pkg/keep.txt".to_string()]),
            strip_prefix: Some("pkg".to_string()),
            ..ExtractOptions::smart(&dest)
        },
        &cancel,
        &pause,
        &mut rep,
    )
    .expect("zip overwrite");
    assert_eq!(s_ow.extracted_files, 1);
    assert_eq!(fs::read(dest.join("keep.txt")).expect("read overwritten"), b"ZIP_NEW");
}

#[test]
fn zip_bitflip_corrupt_payload_and_truncated_archive_integrity_test() {
    let tmp = TempDir::new("zip-bitflip");
    let marker = b"ZIP_CORRUPT_TARGET_PAYLOAD_";
    let payload = marker.repeat(32);
    let src = tmp.write_file("in/data.bin", &payload);
    let zip_path = tmp.path().join("stored.zip");

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Compress);
    let mut spec = compress_spec(vec![src], zip_path.clone(), CompressFormat::Zip);
    spec.level = CompressLevel::Store;
    create_archive(&spec, &cancel, &pause, &mut rep).expect("create store zip");

    let ok_report = test_archive(&zip_path, None, None, &cancel, &pause, &mut rep)
        .expect("test healthy zip");
    assert!(ok_report.is_ok());
    assert_eq!(ok_report.total_bytes_verified, payload.len() as u64);

    let mut raw = fs::read(&zip_path).expect("read zip");
    let pos = raw
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("locate marker in store zip");
    raw[pos + 4] ^= 0xFF;
    let flipped_zip = tmp.write_file("flipped.zip", &raw);
    let bad_report = test_archive(&flipped_zip, None, None, &cancel, &pause, &mut rep)
        .expect("test bit-flipped zip");
    assert!(!bad_report.is_ok(), "CRC mismatch must be reported as an issue");

    let trunc_zip = tmp.write_file("truncated.zip", &raw[..raw.len() / 2]);
    assert!(open_archive(&trunc_zip, None, "en-US").is_err());
    assert!(test_archive(&trunc_zip, None, None, &cancel, &pause, &mut rep).is_err());
}
