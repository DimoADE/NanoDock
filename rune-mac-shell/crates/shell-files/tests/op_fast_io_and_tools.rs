//! Comprehensive unit & integration test suite for Module 3 (`OP`: File Operations & Tools):
//! - `OP-P0-03`: SpeedMeter sliding window, ETA, pause/resume, failure & elevation tracking
//! - `OP-P0-04`: Bounded ReDoS-safe regex batch rename, preserve_extension, live collision flags
//! - `OP-P1-01`: Disk-aware concurrency probe, Win32 `CopyFile2` parallel fast copy & undo
//! - `OP-P1-02`: Iterative 500+ deep permanent delete, read-only strip, symlink safety, lock failure
//! - `OP-P1-03`: `$I` v2 metadata codec roundtrip, safety guards, O(1) recycle + `Ctrl+Z` restore
//! - `OP-P2-01`: SHA-256 / BLAKE3 / MD5 test vectors, online-only cloud guard, properties summary
//! - `OP-P2-02`: 1-byte flip verification & 10,000-entry folder comparison (< 200ms debug)
//! - `OP-P2-04`: Persistent JSON undo history save/load + stale artifact pruning

use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use shell_files::ops::{
    DiskConcurrencyPlan, PauseFlag, RecycleInfoV2, STREAM_BUFFER_SIZE, SpeedMeter,
    TransferMediaKind, TransferRunOptions, apply_batch_rename, can_use_fast_recycle,
    collect_properties_summary, compare_folders, compute_file_hash, copy_items_with_options,
    decode_recycle_info_v2, encode_recycle_info_v2, fast_copy_items, fast_permanent_delete,
    fast_recycle_item, move_items_with_options, preview_batch_rename, probe_transfer_concurrency,
    restore_recycled_item, validate_batch_rename_regex, verify_copied_file_bytes,
};
use shell_files::{
    BatchRenameRule, CancelToken, ConflictPolicy, FileHashAlgorithm, FolderCompareDiffKind,
    RecycledItemRecord, UndoRecord, UndoStack,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-op-tools-{}-{tag}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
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

// ===========================================================================
// OP-P0-03: SpeedMeter, Pause/Resume, Post-Copy Verify, Failure Tracking
// ===========================================================================

#[test]
fn op_p0_03_speed_meter_sliding_window_eta_and_resume() {
    let mut meter = SpeedMeter::new();
    let t0 = Instant::now();
    assert_eq!(meter.bytes_per_sec(), 0);
    assert_eq!(meter.eta_secs(0, 1000), None);

    // 1 MiB/sec steady rate over 2 seconds.
    meter.record_at(t0, 0);
    meter.record_at(t0 + Duration::from_secs(1), 1_000_000);
    meter.record_at(t0 + Duration::from_secs(2), 2_000_000);
    assert_eq!(meter.bytes_per_sec(), 1_000_000);
    assert_eq!(meter.eta_secs(2_000_000, 5_000_000), Some(3));
    assert_eq!(meter.eta_secs(5_000_000, 5_000_000), Some(0));

    // After 5 seconds (> 3.5s window), older slow samples slide out and higher rate dominates.
    meter.record_at(t0 + Duration::from_secs(5), 2_000_000);
    meter.record_at(t0 + Duration::from_secs(6), 6_000_000);
    meter.record_at(t0 + Duration::from_secs(7), 10_000_000);
    let bps = meter.bytes_per_sec();
    assert!(
        (3_500_000..=4_500_000).contains(&bps),
        "expected ~4 MB/s after sliding window eviction, got {bps}"
    );

    meter.on_resume(10_000_000);
    assert_eq!(meter.bytes_per_sec(), 0);
}

#[test]
fn op_p0_03_copy_and_move_with_options_pause_resume_and_verify() {
    let tmp = TempDir::new("pause-resume");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let payload: Vec<u8> = (0..(STREAM_BUFFER_SIZE * 3 + 777))
        .map(|i| ((i * 17) % 251) as u8)
        .collect();
    let src_file = src_dir.join("movie.bin");
    fs::write(&src_file, &payload).unwrap();

    let pause = PauseFlag::new();
    let cancel = CancelToken::new();
    let saw_paused = Arc::new(AtomicBool::new(false));
    let triggered_pause = Arc::new(AtomicBool::new(false));

    let pause_cb = pause.clone();
    let saw_paused_cb = Arc::clone(&saw_paused);
    let triggered_cb = Arc::clone(&triggered_pause);

    let options = TransferRunOptions {
        policy: ConflictPolicy::Overwrite,
        pause: pause.clone(),
        verify_after_copy: true,
    };

    let mut progress_log = Vec::new();
    copy_items_with_options(
        101,
        std::slice::from_ref(&src_file),
        &dst_dir,
        &options,
        &cancel,
        |p| {
            if p.paused {
                saw_paused_cb.store(true, Ordering::Release);
            }
            if p.bytes_done > 0 && !triggered_cb.swap(true, Ordering::AcqRel) {
                pause_cb.pause();
                let resumer = pause_cb.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(60));
                    resumer.resume();
                });
            }
            progress_log.push(p);
        },
    )
    .expect("copy with pause/resume + verify succeeds");

    assert!(saw_paused.load(Ordering::Acquire), "must emit paused: true");
    let last = progress_log.last().unwrap();
    assert!(last.finished && !last.paused && last.verify_after_copy);
    assert_eq!(fs::read(dst_dir.join("movie.bin")).unwrap(), payload);

    // Move with options on a locked file records `failed_items`.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let locked_src = src_dir.join("locked.txt");
        fs::write(&locked_src, b"locked-data").unwrap();
        let _guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked_src)
            .expect("open exclusively");

        let mut move_ticks = Vec::new();
        let err = move_items_with_options(
            102,
            std::slice::from_ref(&locked_src),
            &dst_dir,
            &TransferRunOptions::default(),
            &CancelToken::new(),
            |p| move_ticks.push(p),
        )
        .expect_err("moving locked file must fail");
        assert!(err.raw_os_error().is_some());
        let final_tick = move_ticks.last().unwrap();
        assert!(final_tick.failed_or_skipped);
        assert_eq!(final_tick.failed_items.len(), 1);
        assert_eq!(final_tick.failed_items[0].path, locked_src);
    }
}

// ===========================================================================
// OP-P0-04: Bounded ReDoS-Safe Regex Batch Rename + Collisions + Extension Mode
// ===========================================================================

#[test]
fn op_p0_04_regex_batch_rename_preserve_extension_collisions_and_redos_safety() {
    let tmp = TempDir::new("batch-rename-regex");
    let f1 = tmp.path().join("IMG_001_draft.jpg");
    let f2 = tmp.path().join("IMG_002_final.jpg");
    let f3 = tmp.path().join("clip_99.png");
    let existing_other = tmp.path().join("PIC_001.jpg");
    fs::write(&f1, b"1").unwrap();
    fs::write(&f2, b"2").unwrap();
    fs::write(&f3, b"3").unwrap();
    fs::write(&existing_other, b"external").unwrap();

    // 1. Regex with `^`, `\d+`, `(?:...|...)`, `$`, preserving extension.
    let regex_rule = BatchRenameRule {
        find: r"^IMG_(\d+)_(?:draft|final)$".to_string(),
        replace: "SHOT".to_string(),
        use_regex: true,
        preserve_extension: true,
        case_sensitive: true,
        ..BatchRenameRule::default()
    };
    assert!(validate_batch_rename_regex(&regex_rule.find, true).is_ok());
    let prev = preview_batch_rename(&[f1.clone(), f2.clone()], &regex_rule);
    assert_eq!(prev[0].new_name, "SHOT.jpg");
    assert_eq!(prev[1].new_name, "SHOT.jpg");
    // Both collide intra-batch!
    assert!(prev[0].collision && prev[1].collision);

    // 2. External disk collision highlighted in preview (`IMG_001_draft.jpg` -> `PIC_001.jpg`).
    let ext_collide_rule = BatchRenameRule {
        find: r"^IMG_001_[a-z]+$".to_string(),
        replace: "PIC_001".to_string(),
        use_regex: true,
        preserve_extension: true,
        case_sensitive: false,
        ..BatchRenameRule::default()
    };
    let ext_prev = preview_batch_rename(std::slice::from_ref(&f1), &ext_collide_rule);
    assert_eq!(ext_prev[0].new_name, "PIC_001.jpg");
    assert!(ext_prev[0].collision, "external collision must be flagged");

    // 3. `preserve_extension: false` allows rewriting extension via regex.
    let ext_rewrite = BatchRenameRule {
        find: r"\.png$".to_string(),
        replace: ".webp".to_string(),
        use_regex: true,
        preserve_extension: false,
        case_sensitive: false,
        ..BatchRenameRule::default()
    };
    let ext_prev2 = preview_batch_rename(std::slice::from_ref(&f3), &ext_rewrite);
    assert_eq!(ext_prev2[0].new_name, "clip_99.webp");
    assert!(!ext_prev2[0].collision);
    let (_, undo_rec) = apply_batch_rename(std::slice::from_ref(&f3), &ext_rewrite).unwrap();
    assert!(tmp.path().join("clip_99.webp").is_file());
    let mut stack = UndoStack::new();
    stack.push(undo_rec);
    stack.undo().unwrap();
    assert!(f3.is_file());

    // 4. ReDoS adversarial pattern `(a+)+b` finishes instantaneously without hanging.
    let evil_name = format!("{}c.txt", "a".repeat(80));
    let evil_path = tmp.path().join(&evil_name);
    let started = Instant::now();
    let redos_rule = BatchRenameRule {
        find: "(a+)+b".to_string(),
        replace: "X".to_string(),
        use_regex: true,
        ..BatchRenameRule::default()
    };
    let redos_prev = preview_batch_rename(&[evil_path], &redos_rule);
    assert_eq!(redos_prev[0].new_name, evil_name);
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "ReDoS pattern must stay bounded"
    );

    // 5. Invalid regex fails cleanly on apply, never panics on preview.
    let bad_rule = BatchRenameRule {
        find: "[unclosed".to_string(),
        replace: "x".to_string(),
        use_regex: true,
        ..BatchRenameRule::default()
    };
    let _ = preview_batch_rename(std::slice::from_ref(&f1), &bad_rule);
    assert_eq!(
        apply_batch_rename(std::slice::from_ref(&f1), &bad_rule)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
}

// ===========================================================================
// OP-P1-01: Disk-Aware Concurrency Probe & Parallel Win32 `CopyFile2` Engine
// ===========================================================================

#[test]
fn op_p1_01_probe_concurrency_and_fast_copy_with_attrs_verify_and_undo() {
    // 1. UNC / SMB detection -> 4 workers + target_is_smb.
    let smb_plan: DiskConcurrencyPlan = probe_transfer_concurrency(
        Path::new(r"C:\Temp\a.bin"),
        Path::new(r"\\fileserver\share\dest"),
    );
    assert_eq!(smb_plan.media_kind, TransferMediaKind::SmbNetwork);
    assert_eq!(smb_plan.max_workers, 4);
    assert!(smb_plan.target_is_smb);

    let local_plan = probe_transfer_concurrency(&std::env::temp_dir(), &std::env::temp_dir());
    assert!(!local_plan.target_is_smb);
    assert!((1..=8).contains(&local_plan.max_workers));

    // 2. Parallel fast_copy across multiple folders with large (>= 1 MiB) + small files + hidden dir.
    let tmp = TempDir::new("fast-copy");
    let src_root = tmp.path().join("src_tree");
    let folder_a = src_root.join("alpha");
    let folder_b = src_root.join("beta");
    let dst_root = tmp.path().join("dst");
    fs::create_dir_all(&folder_a).unwrap();
    fs::create_dir_all(&folder_b).unwrap();
    fs::create_dir_all(&dst_root).unwrap();

    // Mark `alpha` as hidden to verify directory attribute preservation.
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_FLAGS_AND_ATTRIBUTES,
            SetFileAttributesW,
        };
        use windows::core::PCWSTR;
        let w: Vec<u16> = folder_a
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            SetFileAttributesW(
                PCWSTR(w.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_HIDDEN.0),
            )
            .expect("set hidden attr");
        }
    }

    let large_data: Vec<u8> = (0..1_200_000).map(|i| ((i * 13) % 251) as u8).collect();
    fs::write(folder_a.join("big.bin"), &large_data).unwrap();
    for i in 0..12 {
        fs::write(folder_a.join(format!("a_{i}.txt")), format!("alpha-{i}")).unwrap();
        fs::write(folder_b.join(format!("b_{i}.txt")), format!("beta-{i}")).unwrap();
    }

    // Seed an existing destination file to test overwrite + lossless undo.
    let existing_dst_file = dst_root.join("src_tree").join("alpha").join("a_0.txt");
    fs::create_dir_all(existing_dst_file.parent().unwrap()).unwrap();
    fs::write(&existing_dst_file, b"previous-version").unwrap();

    let opts = TransferRunOptions {
        policy: ConflictPolicy::Overwrite,
        pause: PauseFlag::new(),
        verify_after_copy: true,
    };
    let mut ticks = Vec::new();
    let undo_rec = fast_copy_items(
        201,
        std::slice::from_ref(&src_root),
        &dst_root,
        &opts,
        &CancelToken::new(),
        |p| ticks.push(p),
    )
    .expect("fast_copy_items succeeds");

    let copied_tree = dst_root.join("src_tree");
    assert_eq!(fs::read(copied_tree.join("alpha").join("big.bin")).unwrap(), large_data);
    assert_eq!(fs::read(copied_tree.join("alpha").join("a_0.txt")).unwrap(), b"alpha-0");
    assert_eq!(fs::read(copied_tree.join("beta").join("b_11.txt")).unwrap(), b"beta-11");

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        let attrs = fs::metadata(copied_tree.join("alpha")).unwrap().file_attributes();
        assert_ne!(
            attrs & FILE_ATTRIBUTE_HIDDEN,
            0,
            "hidden attribute on directory should be preserved"
        );
    }

    let last = ticks.last().unwrap();
    assert!(last.finished && !last.cancelled);
    assert_eq!(last.items_done, 25);
    assert_eq!(last.bytes_done, last.bytes_total);

    // Undo restores overwritten `a_0.txt` and removes newly copied files.
    let mut stack = UndoStack::new();
    stack.push(undo_rec);
    stack.undo().expect("undo fast_copy");
    assert_eq!(fs::read(&existing_dst_file).unwrap(), b"previous-version");
    assert!(!copied_tree.join("alpha").join("big.bin").exists());
    assert!(!copied_tree.join("beta").join("b_11.txt").exists());
}

// ===========================================================================
// OP-P1-02: Iterative Bottom-Up Deep Purge (500+ Levels) + Read-Only Strip
// ===========================================================================

#[test]
fn op_p1_02_fast_purge_deep_500_tree_readonly_and_junction_safety() {
    let tmp = TempDir::new("fast-purge");
    let deep_root = tmp.path().join("node_modules_sim");

    // Build a 520-level deep directory chain using extended-length Win32 paths.
    let mut cur = deep_root.clone();
    for i in 0..520 {
        cur = cur.join(format!("d{i}"));
    }
    let ext_cur = shell_files::model::to_extended_win32_path(&cur);
    fs::create_dir_all(&ext_cur).expect("create 520-deep dir tree");

    // Place a read-only file at the very bottom and a read-only file at the top.
    let leaf_file = cur.join("leaf.txt");
    let ext_leaf = shell_files::model::to_extended_win32_path(&leaf_file);
    fs::write(&ext_leaf, b"deep-leaf").expect("write deep leaf");
    let mut perms = fs::metadata(&ext_leaf).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ext_leaf, perms).expect("set readonly on deep leaf");

    let top_ro = deep_root.join("readonly.txt");
    fs::write(&top_ro, b"ro").unwrap();
    let mut top_perms = fs::metadata(&top_ro).unwrap().permissions();
    top_perms.set_readonly(true);
    fs::set_permissions(&top_ro, top_perms).unwrap();

    // Also place a junction inside `deep_root` pointing to an external survivor directory
    // to prove `fast_permanent_delete` removes the link without touching the target!
    let survivor = tmp.path().join("survivor");
    fs::create_dir_all(&survivor).unwrap();
    fs::write(survivor.join("keep.txt"), b"must-survive").unwrap();
    let junc = deep_root.join("link_to_survivor");
    let _ = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J", &junc.to_string_lossy(), &survivor.to_string_lossy()])
        .status();

    let mut ticks = Vec::new();
    let deleted = fast_permanent_delete(
        301,
        std::slice::from_ref(&deep_root),
        &PauseFlag::new(),
        &CancelToken::new(),
        |p| ticks.push(p),
    )
    .expect("fast_permanent_delete 520-deep tree");

    assert!(deleted >= 522, "expected >= 522 deleted entries, got {deleted}");
    assert!(!deep_root.exists(), "520-deep tree must be completely removed");
    assert_eq!(
        fs::read(survivor.join("keep.txt")).unwrap(),
        b"must-survive",
        "junction target must remain untouched"
    );
    assert!(ticks.last().unwrap().finished);
}

// ===========================================================================
// OP-P1-03: `$I` v2 Metadata Codec + Safety Guard + Recycle & Restore
// ===========================================================================

#[test]
fn op_p1_03_recycle_info_v2_codec_guards_and_undo_restore() {
    // 1. `$I` v2 binary layout exact roundtrip (including Unicode & `\\?\` stripping).
    let info = RecycleInfoV2 {
        original_size: 1_234_567,
        deleted_filetime: 133_500_000_000_000_000,
        original_path: PathBuf::from(r"\\?\C:\Users\测试\报告 2026.docx"),
    };
    let encoded = encode_recycle_info_v2(&info).expect("encode $I v2");
    assert_eq!(u64::from_le_bytes(encoded[0..8].try_into().unwrap()), 2);
    assert_eq!(i64::from_le_bytes(encoded[8..16].try_into().unwrap()), 1_234_567);
    assert_eq!(
        i64::from_le_bytes(encoded[16..24].try_into().unwrap()),
        133_500_000_000_000_000
    );
    let char_len = u32::from_le_bytes(encoded[24..28].try_into().unwrap()) as usize;
    assert_eq!(encoded.len(), 28 + char_len * 2);
    assert_eq!(&encoded[encoded.len() - 2..], &[0u8, 0u8]);

    let decoded = decode_recycle_info_v2(&encoded).expect("decode $I v2");
    assert_eq!(decoded.original_size, info.original_size);
    assert_eq!(decoded.deleted_filetime, info.deleted_filetime);
    assert_eq!(decoded.original_path, PathBuf::from(r"C:\Users\测试\报告 2026.docx"));

    // Invalid version rejected.
    let mut bad_ver = encoded.clone();
    bad_ver[0] = 1;
    assert_eq!(decode_recycle_info_v2(&bad_ver).unwrap_err().kind(), ErrorKind::InvalidData);
    // Truncated buffer rejected.
    assert_eq!(
        decode_recycle_info_v2(&encoded[..20]).unwrap_err().kind(),
        ErrorKind::InvalidData
    );

    // 2. Safety guards reject UNC & missing paths.
    assert!(!can_use_fast_recycle(Path::new(r"\\server\share\file.txt")));
    assert!(!can_use_fast_recycle(Path::new(r"C:\definitely-missing-nanofiles-xyz.txt")));

    // 3. Simulated `$I`/`$R` restore via `restore_recycled_item` & `UndoStack::undo`.
    let tmp = TempDir::new("recycle-restore");
    let fake_bin = tmp.path().join("bin");
    let orig_dir = tmp.path().join("work");
    fs::create_dir_all(&fake_bin).unwrap();
    fs::create_dir_all(&orig_dir).unwrap();

    let orig_path = orig_dir.join("notes.txt");
    let r_data = fake_bin.join("$RABCDEF.txt");
    let i_meta = fake_bin.join("$IABCDEF.txt");
    fs::write(&r_data, b"important-notes").unwrap();
    let meta_bytes = encode_recycle_info_v2(&RecycleInfoV2 {
        original_size: 15,
        deleted_filetime: 133_500_000_000_000_000,
        original_path: orig_path.clone(),
    })
    .unwrap();
    fs::write(&i_meta, &meta_bytes).unwrap();

    let rec = RecycledItemRecord {
        original: orig_path.clone(),
        recycled_data: r_data.clone(),
        recycled_meta: Some(i_meta.clone()),
    };

    let mut stack = UndoStack::new();
    stack.push(UndoRecord::Recycle { pairs: vec![rec.clone()] });
    stack.undo().expect("undo recycle restores item");
    assert_eq!(fs::read(&orig_path).unwrap(), b"important-notes");
    assert!(!r_data.exists());
    assert!(!i_meta.exists());

    // Restoring when destination already exists must error with AlreadyExists.
    fs::write(&r_data, b"older").unwrap();
    assert_eq!(
        restore_recycled_item(&rec).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );

    // 4. If real `$Recycle.Bin` is eligible on the current system drive, exercise live fast_recycle_item + restore!
    let live_file = orig_dir.join("live_fast_recycle_test.txt");
    fs::write(&live_file, b"live-recycle-roundtrip").unwrap();
    if can_use_fast_recycle(&live_file) {
        let live_rec = fast_recycle_item(&live_file, &CancelToken::new())
            .expect("eligible live fast_recycle_item");
        assert!(!live_file.exists());
        assert!(live_rec.recycled_data.exists());
        assert!(live_rec.recycled_meta.as_ref().is_some_and(|p| p.exists()));
        let decoded_live =
            decode_recycle_info_v2(&fs::read(live_rec.recycled_meta.as_ref().unwrap()).unwrap())
                .expect("valid live $I v2");
        assert_eq!(decoded_live.original_path, live_file);
        assert_eq!(decoded_live.original_size, 22);
        restore_recycled_item(&live_rec).expect("restore live recycled item");
        assert_eq!(fs::read(&live_file).unwrap(), b"live-recycle-roundtrip");
    }
}

// ===========================================================================
// OP-P2-01: Streaming Hashing (SHA-256 / BLAKE3 / MD5), Cloud Guard, Properties
// ===========================================================================

#[test]
fn op_p2_01_file_hashes_known_vectors_cloud_guard_and_properties_summary() {
    let tmp = TempDir::new("hash-props");
    let empty_f = tmp.path().join("empty.bin");
    let abc_f = tmp.path().join("abc.txt");
    let fox_f = tmp.path().join("fox.txt");
    let boundary_62 = tmp.path().join("len62.bin");
    fs::write(&empty_f, b"").unwrap();
    fs::write(&abc_f, b"abc").unwrap();
    fs::write(&fox_f, b"The quick brown fox jumps over the lazy dog").unwrap();
    fs::write(
        &boundary_62,
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
    )
    .unwrap();

    let cancel = CancelToken::new();

    // SHA-256 official NIST vectors.
    assert_eq!(
        compute_file_hash(1, &empty_f, FileHashAlgorithm::Sha256, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        compute_file_hash(2, &abc_f, FileHashAlgorithm::Sha256, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    // BLAKE3 official vectors.
    assert_eq!(
        compute_file_hash(3, &empty_f, FileHashAlgorithm::Blake3, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    );
    assert_eq!(
        compute_file_hash(4, &abc_f, FileHashAlgorithm::Blake3, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
    );

    // MD5 RFC 1321 vectors (including 56-byte two-block padding boundary).
    assert_eq!(
        compute_file_hash(5, &empty_f, FileHashAlgorithm::Md5, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "d41d8cd98f00b204e9800998ecf8427e"
    );
    assert_eq!(
        compute_file_hash(6, &abc_f, FileHashAlgorithm::Md5, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "900150983cd24fb0d6963f7d28e17f72"
    );
    assert_eq!(
        compute_file_hash(7, &fox_f, FileHashAlgorithm::Md5, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "9e107d9d372bb6826bd81d3542a419d6"
    );
    assert_eq!(
        compute_file_hash(8, &boundary_62, FileHashAlgorithm::Md5, &cancel, |_| {})
            .unwrap()
            .hex_digest,
        "d174ab98d277d9f5a5611c2c9f419d9f"
    );

    // Online-only cloud placeholder guard (`FILE_ATTRIBUTE_OFFLINE`): must refuse without opening.
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW,
        };
        use windows::core::PCWSTR;

        let cloud_file = tmp.path().join("cloud_placeholder.dat");
        fs::write(&cloud_file, b"placeholder").unwrap();
        let w: Vec<u16> = cloud_file
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_OFFLINE.0))
                .expect("set offline attr");
        }
        let err = compute_file_hash(9, &cloud_file, FileHashAlgorithm::Sha256, &cancel, |_| {})
            .expect_err("online-only placeholder must be rejected before opening");
        assert_eq!(err.kind(), ErrorKind::PermissionDenied);

        let cloud_summary =
            collect_properties_summary(std::slice::from_ref(&cloud_file), &cancel).unwrap();
        assert!(cloud_summary.is_online_only);
        assert_eq!(cloud_summary.size_on_disk_bytes, 0);
    }

    // Multi-selection properties aggregation.
    let sub = tmp.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("nested.bin"), vec![7u8; 5000]).unwrap();

    let summary = collect_properties_summary(&[abc_f.clone(), sub.clone()], &cancel)
        .expect("collect multi-selection properties");
    assert_eq!(summary.item_count, 2);
    assert_eq!(summary.file_count, 2);
    assert_eq!(summary.dir_count, 1);
    assert_eq!(summary.total_size_bytes, 5003);
    assert!(summary.size_on_disk_bytes >= 5000);
}

// ===========================================================================
// OP-P2-02: Byte-by-Byte Verification & 10k-Entry Folder Compare (< 200ms)
// ===========================================================================

#[test]
fn op_p2_02_verify_bytes_detects_single_byte_flip_and_folder_compare_10k() {
    let tmp = TempDir::new("verify-compare");
    let a = tmp.path().join("a.bin");
    let b = tmp.path().join("b.bin");
    let mut payload: Vec<u8> = (0..300_000).map(|i| (i % 251) as u8).collect();
    fs::write(&a, &payload).unwrap();
    fs::write(&b, &payload).unwrap();

    let cancel = CancelToken::new();
    assert!(verify_copied_file_bytes(&a, &b, &cancel).unwrap());

    // Flip 1 single byte near the end of the second chunk.
    payload[299_990] ^= 0x01;
    fs::write(&b, &payload).unwrap();
    assert!(!verify_copied_file_bytes(&a, &b, &cancel).unwrap());

    // Folder compare classifying all 6 diff kinds + 2-second mtime tolerance.
    let left = tmp.path().join("left");
    let right = tmp.path().join("right");
    fs::create_dir_all(&left).unwrap();
    fs::create_dir_all(&right).unwrap();

    let base_time = SystemTime::now() - Duration::from_secs(60);
    write_with_mtime(&left.join("same.txt"), b"hello", base_time);
    write_with_mtime(
        &right.join("same.txt"),
        b"hello",
        base_time + Duration::from_secs(1), // within 2s tolerance -> Identical
    );

    write_with_mtime(&left.join("diff_size.txt"), b"short", base_time);
    write_with_mtime(&right.join("diff_size.txt"), b"much-longer", base_time);

    write_with_mtime(
        &left.join("newer_left.txt"),
        b"same",
        base_time + Duration::from_secs(10),
    );
    write_with_mtime(&right.join("newer_left.txt"), b"same", base_time);

    write_with_mtime(&left.join("newer_right.txt"), b"same", base_time);
    write_with_mtime(
        &right.join("newer_right.txt"),
        b"same",
        base_time + Duration::from_secs(10),
    );

    write_with_mtime(&left.join("only_l.txt"), b"L", base_time);
    write_with_mtime(&right.join("only_r.txt"), b"R", base_time);

    let cmp = compare_folders(&left, &right, &cancel).expect("compare folders");
    assert_eq!(cmp.identical_count, 1);
    assert_eq!(cmp.different_size_count, 1);
    assert_eq!(cmp.newer_left_count, 1);
    assert_eq!(cmp.newer_right_count, 1);
    assert_eq!(cmp.only_left_count, 1);
    assert_eq!(cmp.only_right_count, 1);

    let find_kind = |name: &str| {
        cmp.items
            .iter()
            .find(|it| it.relative_name == name)
            .expect("item present")
            .diff_kind
    };
    assert_eq!(find_kind("same.txt"), FolderCompareDiffKind::Identical);
    assert_eq!(find_kind("diff_size.txt"), FolderCompareDiffKind::DifferentSize);
    assert_eq!(find_kind("newer_left.txt"), FolderCompareDiffKind::NewerLeft);
    assert_eq!(find_kind("newer_right.txt"), FolderCompareDiffKind::NewerRight);
    assert_eq!(find_kind("only_l.txt"), FolderCompareDiffKind::OnlyLeft);
    assert_eq!(find_kind("only_r.txt"), FolderCompareDiffKind::OnlyRight);

    // 10,000-entry performance test (5,000 left + 5,000 right = 10k entries < 200ms debug).
    let perf_l = tmp.path().join("perf_l");
    let perf_r = tmp.path().join("perf_r");
    fs::create_dir_all(&perf_l).unwrap();
    fs::create_dir_all(&perf_r).unwrap();
    for i in 0..5_000 {
        File::create(perf_l.join(format!("item_{i:05}.dat"))).unwrap();
        File::create(perf_r.join(format!("item_{i:05}.dat"))).unwrap();
    }

    let started = Instant::now();
    let perf_res = compare_folders(&perf_l, &perf_r, &cancel).expect("10k compare");
    let elapsed = started.elapsed();
    assert_eq!(perf_res.items.len(), 5_000);
    assert!(
        elapsed < Duration::from_millis(200),
        "10k-entry folder compare took {}ms (budget < 200ms)",
        elapsed.as_millis()
    );
}

fn write_with_mtime(path: &Path, data: &[u8], mtime: SystemTime) {
    fs::write(path, data).unwrap();
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(mtime).unwrap();
}

// ===========================================================================
// OP-P2-04: Persistent JSON Undo History + Startup Artifact Pruning
// ===========================================================================

#[test]
fn op_p2_04_undo_stack_json_persistence_and_stale_artifact_pruning() {
    let tmp = TempDir::new("undo-persist");
    let history_file = tmp.path().join("undo_history.json");

    let valid_old = tmp.path().join("old_name.txt");
    let valid_new = tmp.path().join("new_name.txt");
    fs::write(&valid_new, b"alive").unwrap();

    let stale_dir = tmp.path().join("deleted_dir");
    // Deliberately do NOT create `stale_dir` (simulates deleted externally before restart).

    let valid_dir = tmp.path().join("created_dir");
    fs::create_dir_all(&valid_dir).unwrap();

    let mut stack = UndoStack::with_capacity(16);
    stack.push(UndoRecord::Rename {
        from: valid_old.clone(),
        to: valid_new.clone(),
    });
    stack.push(UndoRecord::CreateDir { path: stale_dir });
    stack.push(UndoRecord::CreateDir {
        path: valid_dir.clone(),
    });
    stack.save_to_path(&history_file).expect("save undo history");
    drop(stack);

    let mut reloaded = UndoStack::load_from_path(&history_file).expect("reload undo history");
    // Stale `CreateDir` was pruned; only the 2 valid records remain!
    assert_eq!(reloaded.undo_len(), 2);

    reloaded.undo().expect("undo CreateDir after reload");
    assert!(!valid_dir.exists());

    reloaded.undo().expect("undo Rename after reload");
    assert!(valid_old.is_file() && !valid_new.exists());
    assert_eq!(fs::read(&valid_old).unwrap(), b"alive");

    // Non-existent history file loads cleanly as empty stack.
    let empty = UndoStack::load_from_path(&tmp.path().join("missing.json")).unwrap();
    assert!(!empty.can_undo());

    // Persisted overwrite backup files must survive UndoStack::drop and restore cleanly after reload.
    let target_file = tmp.path().join("target_overwritten.txt");
    let backup_file = tmp.path().join("target_overwritten.bak");
    fs::write(&target_file, b"new-content").unwrap();
    fs::write(&backup_file, b"original-content").unwrap();
    let target_meta = fs::metadata(&target_file).unwrap();
    let target_mod = target_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos());

    let backup_history = tmp.path().join("undo_with_backup.json");
    {
        let mut persist_stack = UndoStack::new();
        persist_stack.push(UndoRecord::Copy {
            created: Vec::new(),
            created_files: Vec::new(),
            created_dirs: Vec::new(),
            overwritten: vec![shell_files::OverwrittenBackup {
                target: target_file.clone(),
                backup: backup_file.clone(),
                replaced_len: target_meta.len(),
                replaced_modified_nanos: target_mod,
            }],
        });
        persist_stack
            .save_to_path(&backup_history)
            .expect("save backup history");
    }
    assert!(
        backup_file.is_file(),
        "Drop of persisted UndoStack must preserve overwrite backup file"
    );

    let mut reloaded_backup =
        UndoStack::load_from_path(&backup_history).expect("reload backup history");
    assert_eq!(reloaded_backup.undo_len(), 1);
    reloaded_backup.undo().expect("undo persisted overwrite");
    assert_eq!(fs::read(&target_file).unwrap(), b"original-content");
}
