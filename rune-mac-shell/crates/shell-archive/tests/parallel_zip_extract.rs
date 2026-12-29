//! Integration tests for `OP-P1-05` parallel ZIP extraction, safety fallback, and pause/cancel.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use shell_archive::codecs::zip_codec::{can_extract_zip_in_parallel, extract_zip, open_zip};
use shell_archive::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use shell_archive::smart_extract::plan_smart_extract;
use shell_archive::{ArchiveError, Codepage, ConflictPolicy, ExtractMode, ExtractOptions, TaskKind};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "nanoarchive-parallel-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn write_zip_entries(zip_path: &Path, entries: &[(&str, Vec<u8>)]) {
    let file = File::create(zip_path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in entries {
        if name.ends_with('/') {
            writer.add_directory(*name, opts).expect("add dir");
        } else {
            writer.start_file(*name, opts).expect("start file");
            writer.write_all(bytes).expect("write bytes");
        }
    }
    writer.finish().expect("finish zip");
}

fn base_options(dest: &Path, conflict_policy: ConflictPolicy) -> ExtractOptions {
    ExtractOptions {
        mode: ExtractMode::Here,
        dest_parent: dest.to_path_buf(),
        conflict_policy,
        codepage: Codepage::Utf8,
        password: None,
        selected_entries: None,
        strip_prefix: None,
        ignore_os_junk: false,
        zip_bomb_guard: true,
        inherit_motw_zone: false,
        external_7z_path: None,
    }
}

fn collect_tree_bytes(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, cur: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = fs::read_dir(cur)
            .expect("read dir")
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .expect("strip prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(&path).expect("read extracted file");
                out.insert(rel, bytes);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn parallel_extract_500_nested_files_matches_sequential_byte_for_byte() {
    let root = make_temp_dir("parity500");
    let zip_path = root.join("nested_500.zip");
    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(510);
    for dir_idx in 0..10 {
        entries.push((format!("group_{dir_idx:02}/"), Vec::new()));
    }
    for i in 0..500usize {
        let g = i % 10;
        let sub = (i / 10) % 5;
        let rel = format!("group_{g:02}/sub_{sub}/file_{i:04}.bin");
        let payload_len = 256 + (i % 7) * 512;
        let payload: Vec<u8> = (0..payload_len)
            .map(|b| ((i * 31 + b * 17) & 0xFF) as u8)
            .collect();
        entries.push((rel, payload));
    }
    let borrowed: Vec<(&str, Vec<u8>)> = entries.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    write_zip_entries(&zip_path, &borrowed);

    let index = open_zip(&zip_path, "zh-CN").expect("open zip");
    let par_dir = root.join("par_out");
    let seq_dir = root.join("seq_out");
    let par_opts = base_options(&par_dir, ConflictPolicy::OverwriteAll);
    let seq_opts = base_options(&seq_dir, ConflictPolicy::OverwriteOlder);
    let ask_opts = base_options(&par_dir, ConflictPolicy::Ask);
    let par_plan = plan_smart_extract(&zip_path, &index.entries, par_opts.mode, &par_opts.dest_parent, false);

    assert!(can_extract_zip_in_parallel(&index, &par_opts, &par_plan));
    assert!(can_extract_zip_in_parallel(
        &index,
        &base_options(&par_dir, ConflictPolicy::SkipExisting),
        &par_plan,
    ));
    assert!(!can_extract_zip_in_parallel(&index, &ask_opts, &par_plan));
    assert!(!can_extract_zip_in_parallel(&index, &seq_opts, &par_plan));

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut par_rep = ProgressReporter::noop(TaskKind::Extract);
    let mut seq_rep = ProgressReporter::noop(TaskKind::Extract);

    let par_sum = extract_zip(&zip_path, &par_opts, &cancel, &pause, &mut par_rep)
        .expect("parallel extract succeeds");
    let seq_sum = extract_zip(&zip_path, &seq_opts, &cancel, &pause, &mut seq_rep)
        .expect("sequential extract succeeds");

    assert_eq!(par_sum.extracted_files, 500);
    assert_eq!(par_sum.extracted_files, seq_sum.extracted_files);
    assert_eq!(par_sum.extracted_dirs, seq_sum.extracted_dirs);
    assert_eq!(par_sum.extracted_bytes, seq_sum.extracted_bytes);
    assert_eq!(par_rep.snapshot().completed_items, 510);

    let par_tree = collect_tree_bytes(&par_dir);
    let seq_tree = collect_tree_bytes(&seq_dir);
    assert_eq!(par_tree.len(), 500);
    assert_eq!(par_tree, seq_tree, "parallel and sequential outputs must have exact byte parity");

    // Verify SkipExisting preserves existing files during parallel extraction.
    let sentinel_a = par_dir.join("group_00/sub_0/file_0000.bin");
    let sentinel_b = par_dir.join("group_01/sub_0/file_0001.bin");
    fs::write(&sentinel_a, b"KEEP_A").expect("write sentinel A");
    fs::write(&sentinel_b, b"KEEP_B").expect("write sentinel B");

    let skip_opts = base_options(&par_dir, ConflictPolicy::SkipExisting);
    let mut skip_rep = ProgressReporter::noop(TaskKind::Extract);
    let skip_sum = extract_zip(&zip_path, &skip_opts, &cancel, &pause, &mut skip_rep)
        .expect("parallel skip extract");
    assert_eq!(skip_sum.skipped_conflicts, 500);
    assert_eq!(skip_sum.extracted_files, 0);
    assert_eq!(fs::read(&sentinel_a).unwrap(), b"KEEP_A");
    assert_eq!(fs::read(&sentinel_b).unwrap(), b"KEEP_B");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case_colliding_and_win83_zips_fall_back_to_sequential_safely() {
    let root = make_temp_dir("collision_fallback");

    // 1. Case-colliding ZIP (`nested/Foo.txt` + `nested/foo.txt`) with >= 16 entries.
    let case_zip = root.join("case_collide.zip");
    let mut case_entries: Vec<(String, Vec<u8>)> = (0..18)
        .map(|i| (format!("nested/regular_{i:02}.txt"), format!("payload-{i}").into_bytes()))
        .collect();
    case_entries.push(("nested/Foo.txt".to_string(), b"FIRST_UPPER".to_vec()));
    case_entries.push(("nested/foo.txt".to_string(), b"SECOND_LOWER".to_vec()));
    let borrowed: Vec<(&str, Vec<u8>)> = case_entries.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    write_zip_entries(&case_zip, &borrowed);

    let out_case = root.join("case_out");
    let opts_case = base_options(&out_case, ConflictPolicy::OverwriteAll);
    let idx_case = open_zip(&case_zip, "zh-CN").expect("open case zip");
    let plan_case = plan_smart_extract(&case_zip, &idx_case.entries, opts_case.mode, &opts_case.dest_parent, false);
    assert!(
        !can_extract_zip_in_parallel(&idx_case, &opts_case, &plan_case),
        "case-colliding paths must fall back to sequential extraction"
    );

    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut rep = ProgressReporter::noop(TaskKind::Extract);
    let summary = extract_zip(&case_zip, &opts_case, &cancel, &pause, &mut rep)
        .expect("sequential fallback extracts case-colliding zip cleanly");
    assert_eq!(summary.extracted_files, 20);
    assert_eq!(
        fs::read(out_case.join("nested/foo.txt")).expect("read colliding output"),
        b"SECOND_LOWER"
    );
    assert_eq!(
        fs::read(out_case.join("nested/regular_05.txt")).expect("read regular file"),
        b"payload-5"
    );

    // 2. Potential Windows 8.3 short-name entry (`PROGRA~1/item.txt`) with >= 16 entries.
    let win83_zip = root.join("win83.zip");
    let mut w83_entries: Vec<(String, Vec<u8>)> = (0..18)
        .map(|i| (format!("docs/doc_{i:02}.txt"), format!("doc-{i}").into_bytes()))
        .collect();
    w83_entries.push(("PROGRA~1/item.txt".to_string(), b"short-name".to_vec()));
    let borrowed_w83: Vec<(&str, Vec<u8>)> = w83_entries.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    write_zip_entries(&win83_zip, &borrowed_w83);

    let out_w83 = root.join("w83_out");
    let opts_w83 = base_options(&out_w83, ConflictPolicy::OverwriteAll);
    let idx_w83 = open_zip(&win83_zip, "zh-CN").expect("open win83 zip");
    let plan_w83 = plan_smart_extract(&win83_zip, &idx_w83.entries, opts_w83.mode, &opts_w83.dest_parent, false);
    assert!(
        !can_extract_zip_in_parallel(&idx_w83, &opts_w83, &plan_w83),
        "potential Windows 8.3 short-name must fall back to sequential extraction"
    );
    let mut rep_w83 = ProgressReporter::noop(TaskKind::Extract);
    let sum_w83 = extract_zip(&win83_zip, &opts_w83, &cancel, &pause, &mut rep_w83)
        .expect("win83 fallback succeeds");
    assert_eq!(sum_w83.extracted_files, 19);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parallel_extract_supports_pause_resume_and_cancellation() {
    let root = make_temp_dir("pause_cancel");
    let zip_path = root.join("work_64.zip");
    let entries: Vec<(String, Vec<u8>)> = (0..64usize)
        .map(|i| {
            let data: Vec<u8> = (0..32_768).map(|b| ((i + b) & 0xFF) as u8).collect();
            (format!("batch_{}/item_{i:03}.dat", i % 4), data)
        })
        .collect();
    let borrowed: Vec<(&str, Vec<u8>)> = entries.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    write_zip_entries(&zip_path, &borrowed);

    // Part A: Pause before start, confirm worker blocks while paused, then resume to completion.
    let out_resume = root.join("resume_out");
    let opts_resume = base_options(&out_resume, ConflictPolicy::OverwriteAll);
    let cancel_a = CancelToken::new();
    let pause_a = PauseFlag::new();
    pause_a.pause();

    let started = Arc::new(AtomicBool::new(false));
    let completed_items = Arc::new(AtomicUsize::new(0));
    let started_w = Arc::clone(&started);
    let completed_w = Arc::clone(&completed_items);
    let zip_a = zip_path.clone();
    let cancel_a_w = cancel_a.clone();
    let pause_a_w = pause_a.clone();

    let handle = thread::spawn(move || {
        started_w.store(true, Ordering::Release);
        let mut rep = ProgressReporter::new(1, TaskKind::Extract, "t", "s", move |snap| {
            completed_w.store(snap.completed_items, Ordering::Release);
        });
        extract_zip(&zip_a, &opts_resume, &cancel_a_w, &pause_a_w, &mut rep)
    });

    while !started.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(60));
    assert_eq!(completed_items.load(Ordering::Acquire), 0, "must remain paused before resume");

    pause_a.resume();
    let sum = handle.join().expect("worker joined").expect("resumed extraction succeeds");
    assert_eq!(sum.extracted_files, 64);
    assert_eq!(sum.extracted_bytes, 64 * 32_768);

    // Part B: Cancel while paused must immediately return ArchiveError::Cancelled.
    let out_cancel = root.join("cancel_out");
    let opts_cancel = base_options(&out_cancel, ConflictPolicy::OverwriteAll);
    let cancel_b = CancelToken::new();
    let pause_b = PauseFlag::new();
    pause_b.pause();

    let zip_b = zip_path.clone();
    let cancel_b_w = cancel_b.clone();
    let pause_b_w = pause_b.clone();
    let join_handle = thread::spawn(move || {
        let mut rep = ProgressReporter::noop(TaskKind::Extract);
        extract_zip(&zip_b, &opts_cancel, &cancel_b_w, &pause_b_w, &mut rep)
    });

    thread::sleep(Duration::from_millis(40));
    cancel_b.cancel();
    pause_b.wake_all();

    let err = join_handle.join().expect("cancel worker joined")
        .expect_err("cancelled parallel extract must return Err");
    assert!(matches!(err, ArchiveError::Cancelled));

    let _ = fs::remove_dir_all(&root);
}
