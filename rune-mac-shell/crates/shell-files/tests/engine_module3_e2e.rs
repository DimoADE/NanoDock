//! End-to-end integration tests for NanoFiles Module 3 (`OP`) `FilesEngine` orchestration:
//! - Bounded volume-aware `TransferQueue` + fast copy with `verify_after_copy`, speed/ETA,
//!   pause/resume, and cancellation
//! - Deep-tree `permanent_delete_async` with read-only files
//! - Persisted `UndoStack` across engine restart (`nanofiles-undo.json`)
//! - Async multi-selection properties (`request_properties_async`)
//! - Async streaming hashing (`SHA-256`, `BLAKE3`, `MD5`) + `cancel_file_hash`
//! - Async folder comparison (`compare_folders_async`)
//! - Custom external commands & Shell context-menu pins persistence + `CustomCommandsUpdated`
//! - Protected system-path rejection in `request_acl_takeover_async` (zero UAC popup)
//! - Safe no-op `set_taskbar_progress(0, ..)`
//! - Live Restart Manager `query_locking_processes` and archive zip/extract pause-wired paths

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use shell_files::{
    ConflictPolicy, CustomExternalCommand, FileHashAlgorithm, FilesEngine, FilesEvent,
    FolderCompareDiffKind, TaskbarProgressState, TransferKind, TransferProgress,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> std::io::Result<Self> {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nanofiles_m3_e2e_{}_{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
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

fn collect_transfer_events_until_finished(
    engine: &FilesEngine,
    task_id: u64,
    timeout: Duration,
) -> Vec<TransferProgress> {
    let mut updates = Vec::new();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for ev in engine.poll_events() {
            if let FilesEvent::TransferUpdated(prog) = ev
                && prog.task_id == task_id
            {
                let done = prog.finished;
                updates.push(prog);
                if done {
                    return updates;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    updates
}

#[test]
fn copy_with_verify_speed_eta_and_bounded_queue_batch() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, wakes) = new_isolated_engine(&tmp);

    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).expect("create src");
    fs::create_dir_all(&dst_dir).expect("create dst");

    // 4 MiB payload so speed/ETA & byte verification exercise multi-chunk paths.
    let payload: Vec<u8> = (0..(4 * 1024 * 1024))
        .map(|i| ((i * 31 + 17) & 0xFF) as u8)
        .collect();
    let src_file = src_dir.join("large_blob.bin");
    fs::write(&src_file, &payload).expect("write payload");

    let task_id = engine.copy_items_with_options_async(
        vec![src_file.clone()],
        dst_dir.clone(),
        ConflictPolicy::Overwrite,
        true,
    );
    let updates = collect_transfer_events_until_finished(&engine, task_id, Duration::from_secs(15));
    assert!(!updates.is_empty(), "expected TransferUpdated events");
    let final_prog = updates.last().expect("final progress");
    assert!(final_prog.finished, "expected finished=true: {final_prog:?}");
    assert!(!final_prog.cancelled);
    assert!(!final_prog.failed_or_skipped);
    assert_eq!(final_prog.kind, TransferKind::Copy);
    assert!(final_prog.verify_after_copy);
    assert_eq!(final_prog.bytes_total, payload.len() as u64);
    assert_eq!(final_prog.bytes_done, payload.len() as u64);
    assert!(final_prog.eta_secs.is_some());
    assert!(wakes.load(Ordering::Relaxed) > 0);

    let copied = dst_dir.join("large_blob.bin");
    assert_eq!(fs::read(&copied).expect("read copied"), payload);

    // Queue 10 back-to-back transfers on the same volume to confirm the bounded TransferQueue
    // completes all 10 cleanly without thread explosion.
    let batch_dst = tmp.path().join("batch_dst");
    fs::create_dir_all(&batch_dst).expect("create batch_dst");
    let mut task_ids = Vec::new();
    for idx in 0..10 {
        let f = src_dir.join(format!("q_{idx:02}.txt"));
        fs::write(&f, format!("queued-payload-{idx}")).expect("write queued file");
        let id = engine.copy_items_with_options_async(
            vec![f],
            batch_dst.clone(),
            ConflictPolicy::Overwrite,
            true,
        );
        task_ids.push(id);
    }

    let mut finished_ids = std::collections::HashSet::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    while finished_ids.len() < task_ids.len() && Instant::now() < deadline {
        for ev in engine.poll_events() {
            if let FilesEvent::TransferUpdated(p) = ev
                && p.finished
                && task_ids.contains(&p.task_id)
            {
                assert!(!p.failed_or_skipped, "queued task {} failed: {p:?}", p.task_id);
                finished_ids.insert(p.task_id);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(finished_ids.len(), 10, "all 10 queued transfers should finish");
    for idx in 0..10 {
        assert_eq!(
            fs::read_to_string(batch_dst.join(format!("q_{idx:02}.txt"))).expect("read batch"),
            format!("queued-payload-{idx}")
        );
    }
}

#[test]
fn copy_pause_resume_and_cancel_controls() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, _) = new_isolated_engine(&tmp);

    let src_dir = tmp.path().join("src_pause");
    let dst_dir = tmp.path().join("dst_pause");
    fs::create_dir_all(&src_dir).expect("create src_pause");
    fs::create_dir_all(&dst_dir).expect("create dst_pause");

    // 20 files of 512 KiB each (10 MiB total) so pause/resume & cancel can intercept mid-transfer.
    let chunk = vec![0x5Au8; 512 * 1024];
    let mut sources = Vec::new();
    for idx in 0..20 {
        let p = src_dir.join(format!("part_{idx:02}.dat"));
        fs::write(&p, &chunk).expect("write part");
        sources.push(p);
    }

    // Exercise pause -> toggle -> resume flow on an active transfer.
    let task_id = engine.copy_items_with_options_async(
        sources.clone(),
        dst_dir.clone(),
        ConflictPolicy::Overwrite,
        false,
    );
    let _ = engine.pause_transfer(task_id);
    std::thread::sleep(Duration::from_millis(40));
    let _ = engine.toggle_transfer_pause(task_id);
    let _ = engine.resume_transfer(task_id);

    let updates = collect_transfer_events_until_finished(&engine, task_id, Duration::from_secs(20));
    let terminal = updates.last().expect("terminal after resume");
    assert!(terminal.finished);
    assert!(!terminal.cancelled);
    assert!(!terminal.failed_or_skipped);
    assert!(!engine.pause_transfer(task_id), "finished task pause map entry should be cleaned");
    assert_eq!(engine.toggle_transfer_pause(task_id), None);

    // Exercise pausing and then cancelling a queued/running transfer without hanging.
    let dst_cancel = tmp.path().join("dst_cancel");
    fs::create_dir_all(&dst_cancel).expect("create dst_cancel");
    let cancel_id = engine.copy_items_with_options_async(
        sources,
        dst_cancel,
        ConflictPolicy::Overwrite,
        false,
    );
    let _ = engine.pause_transfer(cancel_id);
    let _ = engine.cancel_task(cancel_id);
    let cancel_updates =
        collect_transfer_events_until_finished(&engine, cancel_id, Duration::from_secs(10));
    assert!(
        cancel_updates.last().is_some_and(|p| p.finished),
        "cancelled task must terminate cleanly without hanging"
    );
}

#[test]
fn permanent_delete_deep_nested_tree_and_readonly_files() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, _) = new_isolated_engine(&tmp);

    let root = tmp.path().join("deep_tree");
    let mut cur = root.clone();
    for depth in 0..32 {
        cur = cur.join(format!("lvl_{depth:02}"));
        fs::create_dir_all(&cur).expect("create nested level");
        let file = cur.join(format!("item_{depth:02}.txt"));
        fs::write(&file, format!("depth-{depth}")).expect("write nested file");
        if depth % 5 == 0 {
            let mut perms = fs::metadata(&file).expect("meta").permissions();
            perms.set_readonly(true);
            fs::set_permissions(&file, perms).expect("set readonly");
        }
    }

    let task_id = engine.permanent_delete_async(vec![root.clone()]);
    let updates = collect_transfer_events_until_finished(&engine, task_id, Duration::from_secs(15));
    let terminal = updates.last().expect("delete terminal");
    assert!(terminal.finished);
    assert!(!terminal.failed_or_skipped, "deep purge failed: {terminal:?}");
    assert_eq!(terminal.kind, TransferKind::PermanentDelete);
    assert!(!root.exists(), "deep tree should be completely removed");
}

#[test]
fn persisted_undo_stack_survives_engine_restart() {
    let tmp = TempDir::new().expect("tempdir");
    let data_dir = tmp.path().join("_undo_data");
    let work_dir = tmp.path().join("work");
    fs::create_dir_all(&work_dir).expect("create work");

    let original = work_dir.join("alpha.txt");
    fs::write(&original, b"persist-me").expect("write alpha");

    let renamed = {
        let engine = FilesEngine::with_data_dir(None, data_dir.clone()).expect("engine 1");
        let target = engine
            .rename_item(&original, "beta.txt")
            .expect("rename alpha -> beta");
        assert!(engine.can_undo());
        target
    };
    assert!(renamed.is_file());
    assert!(data_dir.join("nanofiles-undo.json").is_file());

    // Restart engine on the same data_dir: persisted undo entry must still be present and undoable.
    let engine2 = FilesEngine::with_data_dir(None, data_dir).expect("engine 2");
    assert!(engine2.can_undo(), "expected persisted undo history to reload");
    let undone = engine2.undo().expect("undo after restart");
    assert!(undone.is_some());
    assert!(original.is_file(), "undo should restore original filename");
    assert!(!renamed.exists());
}

#[test]
fn properties_and_hashing_all_algorithms_plus_cancel() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, _) = new_isolated_engine(&tmp);

    let folder = tmp.path().join("props_dir");
    fs::create_dir_all(&folder).expect("create props_dir");
    let abc_path = folder.join("abc.txt");
    fs::write(&abc_path, b"abc").expect("write abc");
    let extra_path = folder.join("extra.bin");
    fs::write(&extra_path, vec![0xABu8; 4096]).expect("write extra");

    // 1. Multi-selection properties aggregation.
    let prop_req = engine.request_properties_async(vec![abc_path.clone(), extra_path.clone()]);
    let summary = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::FilePropertiesReady {
            request_id,
            summary,
        } if *request_id == prop_req => Some(summary.clone()),
        _ => None,
    })
    .expect("FilePropertiesReady");
    assert_eq!(summary.item_count, 2);
    assert_eq!(summary.file_count, 2);
    assert_eq!(summary.dir_count, 0);
    assert_eq!(summary.total_size_bytes, 3 + 4096);

    // 2. Exact known digests for b"abc": SHA-256, BLAKE3, MD5.
    let expected = [
        (
            FileHashAlgorithm::Sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            FileHashAlgorithm::Blake3,
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
        ),
        (FileHashAlgorithm::Md5, "900150983cd24fb0d6963f7d28e17f72"),
    ];

    for (algo, digest_hex) in expected {
        let req = engine.start_file_hash_async(abc_path.clone(), algo);
        let mut saw_progress = false;
        let result = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
            FilesEvent::FileHashProgress(p) if p.request_id == req => {
                saw_progress = true;
                None
            }
            FilesEvent::FileHashReady(res) if res.request_id == req => Some(res.clone()),
            _ => None,
        })
        .expect("FileHashReady");
        assert!(saw_progress, "expected FileHashProgress for {algo:?}");
        assert_eq!(result.algorithm, algo);
        assert_eq!(result.bytes_hashed, 3);
        assert_eq!(result.hex_digest, digest_hex);
    }

    // 3. Cancel an in-flight hash on a larger file (must not emit ActionError).
    let big_path = tmp.path().join("big_hash.bin");
    fs::write(&big_path, vec![0x33u8; 8 * 1024 * 1024]).expect("write big_hash");
    let cancel_req = engine.start_file_hash_async(big_path, FileHashAlgorithm::Sha256);
    engine.cancel_file_hash(cancel_req);
    std::thread::sleep(Duration::from_millis(120));
    for ev in engine.poll_events() {
        if let FilesEvent::ActionError { action, error } = ev {
            panic!("cancelled hash emitted unexpected ActionError ({action}): {error}");
        }
    }
}

#[test]
fn compare_folders_async_emits_folder_compare_ready() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, _) = new_isolated_engine(&tmp);

    let left = tmp.path().join("left");
    let right = tmp.path().join("right");
    fs::create_dir_all(&left).expect("create left");
    fs::create_dir_all(&right).expect("create right");

    fs::write(left.join("same.txt"), b"hello").expect("write same left");
    fs::write(right.join("same.txt"), b"hello").expect("write same right");
    fs::write(left.join("only_left.txt"), b"L").expect("write only_left");
    fs::write(right.join("only_right.txt"), b"R").expect("write only_right");
    fs::write(left.join("diff_size.txt"), b"short").expect("write diff left");
    fs::write(right.join("diff_size.txt"), b"much-longer-payload").expect("write diff right");

    let req = engine.compare_folders_async(left.clone(), right.clone());
    let cmp = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::FolderCompareReady { request_id, result } if *request_id == req => {
            Some(result.clone())
        }
        _ => None,
    })
    .expect("FolderCompareReady");

    assert_eq!(cmp.left_dir, left);
    assert_eq!(cmp.right_dir, right);
    assert_eq!(cmp.identical_count, 1);
    assert_eq!(cmp.only_left_count, 1);
    assert_eq!(cmp.only_right_count, 1);
    assert_eq!(cmp.different_size_count, 1);
    assert!(cmp
        .items
        .iter()
        .any(|i| i.relative_name == "only_left.txt" && i.diff_kind == FolderCompareDiffKind::OnlyLeft));
    assert!(cmp.items.iter().any(
        |i| i.relative_name == "only_right.txt" && i.diff_kind == FolderCompareDiffKind::OnlyRight
    ));
    assert!(cmp.items.iter().any(|i| {
        i.relative_name == "diff_size.txt" && i.diff_kind == FolderCompareDiffKind::DifferentSize
    }));
}

#[test]
fn custom_commands_and_shell_pins_emit_events_and_persist() {
    let tmp = TempDir::new().expect("tempdir");
    let data_dir = tmp.path().join("_cmds_data");
    let engine = FilesEngine::with_data_dir(None, data_dir.clone()).expect("engine");

    let cmd = CustomExternalCommand {
        id: "open-notepad".to_owned(),
        label: "Open in Editor".to_owned(),
        executable: "notepad.exe".to_owned(),
        args_template: vec!["{path}".to_owned()],
        extensions: vec!["txt".to_owned(), "md".to_owned()],
        allow_dirs: false,
        pinned: true,
        sort_order: 10,
    };
    engine.save_custom_command(cmd.clone()).expect("save cmd");
    assert_eq!(engine.custom_commands(), vec![cmd.clone()]);

    let evs = engine.poll_events();
    assert!(evs.iter().any(|ev| matches!(
        ev,
        FilesEvent::CustomCommandsUpdated { commands, .. } if commands.len() == 1 && commands[0].id == "open-notepad"
    )));

    let pinned_on = engine
        .toggle_pin_shell_menu_item("Open with Code".to_owned())
        .expect("pin item");
    assert!(pinned_on);
    assert_eq!(
        engine.context_menu_pins().pinned_shell_items,
        vec!["Open with Code".to_owned()]
    );
    let evs2 = engine.poll_events();
    assert!(evs2.iter().any(|ev| matches!(
        ev,
        FilesEvent::CustomCommandsUpdated { pins, .. } if pins.pinned_shell_items == vec!["Open with Code".to_owned()]
    )));

    // Verify reload from disk in a fresh engine instance.
    let engine_reloaded = FilesEngine::with_data_dir(None, data_dir).expect("reloaded engine");
    assert_eq!(engine_reloaded.custom_commands(), vec![cmd]);
    assert_eq!(
        engine_reloaded.context_menu_pins().pinned_shell_items,
        vec!["Open with Code".to_owned()]
    );

    let pinned_off = engine_reloaded
        .toggle_pin_shell_menu_item("Open with Code".to_owned())
        .expect("unpin item");
    assert!(!pinned_off);
    assert!(engine_reloaded.context_menu_pins().pinned_shell_items.is_empty());

    let removed = engine_reloaded
        .delete_custom_command("open-notepad")
        .expect("delete cmd");
    assert!(removed);
    assert!(engine_reloaded.custom_commands().is_empty());
    let evs3 = engine_reloaded.poll_events();
    assert!(evs3.iter().any(|ev| matches!(
        ev,
        FilesEvent::CustomCommandsUpdated { commands, .. } if commands.is_empty()
    )));
}

#[test]
fn acl_takeover_rejects_system32_immediately_without_uac() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, _) = new_isolated_engine(&tmp);

    let forbidden = PathBuf::from(r"C:\Windows\System32");
    engine.request_acl_takeover_async(forbidden.clone());

    let finished = wait_for_event(&engine, Duration::from_secs(2), |ev| match ev {
        FilesEvent::AclTakeoverFinished {
            dir,
            succeeded,
            error,
        } => Some((dir.clone(), *succeeded, error.clone())),
        _ => None,
    })
    .expect("immediate AclTakeoverFinished rejection");

    assert_eq!(finished.0, forbidden);
    assert!(!finished.1, "System32 takeover MUST be rejected");
    assert!(finished.2.as_deref().is_some_and(|e| !e.is_empty()));
}

#[test]
fn taskbar_progress_zero_hwnd_and_live_restart_manager_locking_query() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, _) = new_isolated_engine(&tmp);

    // Safe no-op for headless HWND = 0 across all TaskbarProgressState variants.
    engine.set_taskbar_progress(0, TaskbarProgressState::None);
    engine.set_taskbar_progress(0, TaskbarProgressState::Indeterminate);
    engine.set_taskbar_progress(0, TaskbarProgressState::Normal { completed: 50, total: 100 });
    engine.set_taskbar_progress(0, TaskbarProgressState::Paused { completed: 50, total: 100 });
    engine.set_taskbar_progress(0, TaskbarProgressState::Error { completed: 10, total: 100 });

    // Live Restart Manager query: hold an open exclusive handle on a temp file and verify
    // `query_locking_processes` reports our own process PID without panicking.
    let locked_path = tmp.path().join("held_open.lock");
    let held_file = File::create(&locked_path).expect("create locked file");
    let lockers = engine.query_locking_processes(&locked_path);
    let my_pid = std::process::id();
    assert!(
        lockers.iter().any(|p| p.pid == my_pid),
        "expected Restart Manager to detect current PID {my_pid} locking {}, got {lockers:?}",
        locked_path.display()
    );
    drop(held_file);

    // Non-existent path safely returns empty list.
    assert!(engine
        .query_locking_processes(Path::new(r"C:\nonexistent_nanodock_probe_file.tmp"))
        .is_empty());
}

#[test]
fn archive_zip_and_extract_through_pause_wired_transfer_queue() {
    let tmp = TempDir::new().expect("tempdir");
    let (engine, _) = new_isolated_engine(&tmp);

    let src_dir = tmp.path().join("zip_src");
    let out_dir = tmp.path().join("zip_out");
    fs::create_dir_all(&src_dir).expect("create zip_src");
    fs::create_dir_all(&out_dir).expect("create zip_out");

    let doc = src_dir.join("hello.txt");
    fs::write(&doc, b"nanofiles-module3-archive").expect("write hello.txt");
    let archive_path = tmp.path().join("bundle.zip");

    let zip_id = engine.create_zip_async(vec![doc], archive_path.clone());
    let zip_updates = collect_transfer_events_until_finished(&engine, zip_id, Duration::from_secs(10));
    let zip_final = zip_updates.last().expect("zip terminal");
    assert!(zip_final.finished && !zip_final.failed_or_skipped, "zip failed: {zip_final:?}");
    assert!(archive_path.is_file());

    let ext_id = engine.extract_archive_async(archive_path, out_dir.clone());
    let ext_updates = collect_transfer_events_until_finished(&engine, ext_id, Duration::from_secs(10));
    let ext_final = ext_updates.last().expect("extract terminal");
    assert!(ext_final.finished && !ext_final.failed_or_skipped, "extract failed: {ext_final:?}");
    assert_eq!(
        fs::read_to_string(out_dir.join("hello.txt")).expect("read extracted"),
        "nanofiles-module3-archive"
    );
}
