//! Tests for 256 KiB streaming copy/move, conflict policies (Overwrite/Skip/KeepBoth/Ask),
//! safe rename, batch rename, permanent delete, cancellation, and Undo/Redo stack.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use shell_files::ops::{
    STREAM_BUFFER_SIZE, apply_batch_rename, copy_items, create_directory, create_new_file,
    move_items, permanent_delete, preview_batch_rename, safe_rename, unique_keep_both_path,
};
use shell_files::{
    BatchRenameRule, CancelToken, ConflictPolicy, FilesEngine, FilesEvent, UndoRecord, UndoStack,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-ops-{}-{tag}-{}",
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

#[test]
fn transfers_reject_recursive_destinations_and_self_overwrite_before_writing() {
    let tmp = TempDir::new("recursive");
    let source = tmp.path().join("parent");
    let child = source.join("child");
    fs::create_dir_all(&child).unwrap();
    let file = source.join("test.txt");
    fs::write(&file, "original").unwrap();
    let token = CancelToken::new();
    let sources = std::slice::from_ref(&source);
    let err = copy_items(1, sources, &child, ConflictPolicy::KeepBoth, &token, |_| {}).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let err = move_items(2, sources, &child, ConflictPolicy::KeepBoth, &token, |_| {}).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let err = copy_items(3, std::slice::from_ref(&file), &source, ConflictPolicy::Overwrite, &token, |_| {}).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert_eq!(fs::read_to_string(&file).unwrap(), "original");
    let new_dest = tmp.path().join("new").join("nested");
    copy_items(4, &[file], &new_dest, ConflictPolicy::KeepBoth, &token, |_| {}).unwrap();
    assert_eq!(fs::read_to_string(new_dest.join("test.txt")).unwrap(), "original");
}

#[test]
fn streaming_copy_conflict_policies_and_keep_both() {
    let tmp = TempDir::new("copy-conflict");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    // Create a file larger than 2x STREAM_BUFFER_SIZE (256 KiB) to test multi-chunk streaming.
    let payload: Vec<u8> = (0..(STREAM_BUFFER_SIZE * 2 + 1234))
        .map(|i| (i % 251) as u8)
        .collect();
    let src_file = src_dir.join("report.bin");
    fs::write(&src_file, &payload).unwrap();

    let mut progress_events = Vec::new();
    let rec = copy_items(
        1,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |p| progress_events.push(p),
    )
    .expect("initial copy");

    assert_eq!(fs::read(dst_dir.join("report.bin")).unwrap(), payload);
    assert!(progress_events.last().unwrap().finished);
    assert_eq!(
        progress_events.last().unwrap().bytes_done,
        payload.len() as u64
    );

    // Ask on existing file -> AlreadyExists.
    let err = copy_items(
        2,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |_| {},
    )
    .expect_err("Ask must error on conflict");
    assert_eq!(err.kind(), ErrorKind::AlreadyExists);

    // Skip preserves modified destination.
    fs::write(dst_dir.join("report.bin"), b"existing").unwrap();
    copy_items(
        3,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::Skip,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(fs::read(dst_dir.join("report.bin")).unwrap(), b"existing");

    // KeepBoth creates `report (2).bin`, then `report (3).bin`.
    assert_eq!(
        unique_keep_both_path(&dst_dir.join("report.bin")),
        dst_dir.join("report (2).bin")
    );
    copy_items(
        4,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::KeepBoth,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(fs::read(dst_dir.join("report (2).bin")).unwrap(), payload);

    copy_items(
        5,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::KeepBoth,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(fs::read(dst_dir.join("report (3).bin")).unwrap(), payload);

    // Overwrite replaces destination, and undoing the overwrite restores the prior contents.
    let overwrite_rec = copy_items(
        6,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::Overwrite,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(fs::read(dst_dir.join("report.bin")).unwrap(), payload);

    let mut stack = UndoStack::new();
    // Undoing stale `rec` after the target was modified/replaced must NOT destroy newer contents.
    stack.push(rec);
    stack.undo().unwrap();
    assert_eq!(fs::read(dst_dir.join("report.bin")).unwrap(), payload);

    // Undoing the latest overwrite restores `b"existing"`.
    stack.push(overwrite_rec);
    stack.undo().unwrap();
    assert_eq!(fs::read(dst_dir.join("report.bin")).unwrap(), b"existing");

    // Undoing a clean, unmodified copy removes the copied file.
    let fresh_src = src_dir.join("fresh.bin");
    fs::write(&fresh_src, b"fresh-payload").unwrap();
    let fresh_rec = copy_items(
        7,
        std::slice::from_ref(&fresh_src),
        &dst_dir,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert!(dst_dir.join("fresh.bin").is_file());
    stack.push(fresh_rec);
    stack.undo().unwrap();
    assert!(!dst_dir.join("fresh.bin").exists());
}

#[test]
fn rename_create_move_batch_rename_and_undo_redo_stack() {
    let tmp = TempDir::new("undo-stack");
    let mut stack = UndoStack::new();

    // 1. CreateDir + undo + redo.
    let (created_dir, rec_dir) = create_directory(tmp.path(), "Projects").unwrap();
    assert!(created_dir.is_dir());
    stack.push(rec_dir);
    stack.undo().unwrap();
    assert!(!created_dir.exists());
    stack.redo().unwrap();
    assert!(created_dir.is_dir());

    // 2. Safe rename (including illegal char rejection + undo/redo).
    let file_a = tmp.path().join("draft.txt");
    fs::write(&file_a, b"v1").unwrap();
    assert!(safe_rename(&file_a, "bad:name.txt").is_err());

    let (file_b, rec_rename) = safe_rename(&file_a, "final.txt").unwrap();
    assert!(file_b.is_file() && !file_a.exists());
    stack.push(rec_rename);
    stack.undo().unwrap();
    assert!(file_a.is_file() && !file_b.exists());
    stack.redo().unwrap();
    assert!(file_b.is_file());

    // 3. Move + undo + redo.
    let rec_move = move_items(
        10,
        std::slice::from_ref(&file_b),
        &created_dir,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    let moved_path = created_dir.join("final.txt");
    assert!(moved_path.is_file() && !file_b.exists());
    stack.push(rec_move);
    stack.undo().unwrap();
    assert!(file_b.is_file() && !moved_path.exists());
    stack.redo().unwrap();
    assert!(moved_path.is_file());

    // 4. Batch rename with sequence template + undo + redo.
    let p1 = created_dir.join("a.png");
    let p2 = created_dir.join("b.png");
    fs::write(&p1, b"1").unwrap();
    fs::write(&p2, b"2").unwrap();
    let rule = BatchRenameRule {
        prefix: "shot_".to_string(),
        sequence_template: Some("{n}".to_string()),
        start_index: 1,
        zero_pad_width: 3,
        ..BatchRenameRule::default()
    };
    let preview = preview_batch_rename(&[p1.clone(), p2.clone()], &rule);
    assert_eq!(preview[0].new_name, "shot_001.png");
    assert_eq!(preview[1].new_name, "shot_002.png");

    let (_, rec_batch) = apply_batch_rename(&[p1.clone(), p2.clone()], &rule).unwrap();
    assert!(created_dir.join("shot_001.png").is_file());
    assert!(created_dir.join("shot_002.png").is_file());
    stack.push(rec_batch);
    stack.undo().unwrap();
    assert!(p1.is_file() && p2.is_file());
    stack.redo().unwrap();
    assert!(created_dir.join("shot_001.png").is_file());

    // 5. Permanent delete + pre-cancelled token check.
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = permanent_delete(
        20,
        &[created_dir.join("shot_001.png")],
        &cancel,
        |_| {},
    );
    assert_eq!(cancelled.unwrap_err().kind(), ErrorKind::Interrupted);

    let removed = permanent_delete(
        21,
        &[created_dir.join("shot_001.png")],
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(removed, 1);
    assert!(!created_dir.join("shot_001.png").exists());
}

#[test]
fn create_new_file_auto_increments_and_supports_undo_redo_and_engine_notifications() {
    let tmp = TempDir::new("create-new-file");

    // 1. Direct ops::create_new_file creates empty files and auto-increments collisions.
    let first = create_new_file(tmp.path(), "新建文本文档", "txt").expect("create first");
    assert_eq!(first, tmp.path().join("新建文本文档.txt"));
    assert!(first.is_file());
    assert_eq!(fs::metadata(&first).unwrap().len(), 0);

    let second = create_new_file(tmp.path(), "新建文本文档", ".txt").expect("create second");
    assert_eq!(second, tmp.path().join("新建文本文档 (2).txt"));
    assert!(second.is_file());

    let third = create_new_file(tmp.path(), "新建文本文档", "txt").expect("create third");
    assert_eq!(third, tmp.path().join("新建文本文档 (3).txt"));
    assert!(third.is_file());

    // Rejects empty stem or illegal Windows characters.
    assert!(create_new_file(tmp.path(), "   ", "txt").is_err());
    assert!(create_new_file(tmp.path(), "bad:name", "txt").is_err());

    // 2. UndoStack handles UndoRecord::CreateFile undo & redo and protects non-empty files.
    let mut stack = UndoStack::new();
    stack.push(UndoRecord::CreateFile {
        path: third.clone(),
    });
    assert!(matches!(
        stack.undo().unwrap(),
        Some(UndoRecord::CreateFile { ref path }) if path == &third
    ));
    assert!(!third.exists());
    assert!(matches!(
        stack.redo().unwrap(),
        Some(UndoRecord::CreateFile { ref path }) if path == &third
    ));
    assert!(third.is_file());
    assert_eq!(fs::metadata(&third).unwrap().len(), 0);

    // Writing content prevents destructive Undo of CreateFile.
    fs::write(&third, b"user content").unwrap();
    assert!(stack.undo().is_err());
    assert!(third.is_file());

    // 3. FilesEngine::create_new_file records undo, notifies DirectoryChanged, and supports undo/redo.
    let engine = FilesEngine::new(None).expect("create FilesEngine");
    let created = engine
        .create_new_file(
            tmp.path().to_path_buf(),
            "新建 Markdown 文档".to_string(),
            "md".to_string(),
        )
        .expect("engine create_new_file");
    assert_eq!(created, tmp.path().join("新建 Markdown 文档.md"));
    assert!(created.is_file());
    assert!(engine.can_undo());

    let events = engine.poll_events();
    assert!(events.iter().any(|ev| matches!(
        ev,
        FilesEvent::UndoStackChanged {
            can_undo: true,
            can_redo: false
        }
    )));
    assert!(events.iter().any(|ev| matches!(
        ev,
        FilesEvent::DirectoryChanged(dir) if dir == tmp.path()
    )));

    // Duplicate via engine increments to `新建 Markdown 文档 (2).md`.
    let created2 = engine
        .create_new_file(
            tmp.path().to_path_buf(),
            "新建 Markdown 文档".to_string(),
            "md".to_string(),
        )
        .expect("engine create duplicate");
    assert_eq!(created2, tmp.path().join("新建 Markdown 文档 (2).md"));
    assert!(created2.is_file());

    // Engine undo removes `created2`, redo recreates it.
    engine.undo().expect("engine undo create_new_file");
    assert!(!created2.exists());
    assert!(engine.can_redo());
    engine.redo().expect("engine redo create_new_file");
    assert!(created2.is_file());
}

#[test]
fn p0_01_undo_merged_directory_copy_preserves_preexisting_and_post_added_files_and_restores_overwritten() {
    let tmp = TempDir::new("p0-01-merge-undo");
    let src_root = tmp.path().join("A");
    let dst_root = tmp.path().join("B");
    let src_proj = src_root.join("Project");
    let dst_proj = dst_root.join("Project");
    fs::create_dir_all(src_proj.join("fresh_sub")).unwrap();
    fs::create_dir_all(&dst_proj).unwrap();

    // Preexisting files in B:\Project: one untouched, one overwritten by copy.
    fs::write(dst_proj.join("keep.txt"), b"preexisting-keep").unwrap();
    fs::write(dst_proj.join("shared.txt"), b"old-shared-v1").unwrap();

    // Source files in A:\Project: one new file, one overwriting file, one new subdir file.
    fs::write(src_proj.join("new.txt"), b"brand-new").unwrap();
    fs::write(src_proj.join("shared.txt"), b"new-shared-v2").unwrap();
    fs::write(src_proj.join("fresh_sub").join("nested.txt"), b"nested").unwrap();

    let rec = copy_items(
        101,
        std::slice::from_ref(&src_proj),
        &dst_root,
        ConflictPolicy::Overwrite,
        &CancelToken::new(),
        |_| {},
    )
    .expect("merge copy");

    assert_eq!(fs::read(dst_proj.join("keep.txt")).unwrap(), b"preexisting-keep");
    assert_eq!(fs::read(dst_proj.join("shared.txt")).unwrap(), b"new-shared-v2");
    assert_eq!(fs::read(dst_proj.join("new.txt")).unwrap(), b"brand-new");
    assert_eq!(fs::read(dst_proj.join("fresh_sub").join("nested.txt")).unwrap(), b"nested");

    // User creates an additional file after the copy (inside both existing dir and newly created subdir)
    // and edits a copied file; undo must preserve user additions/edits.
    fs::write(dst_proj.join("later.txt"), b"added-after-copy").unwrap();
    fs::write(dst_proj.join("fresh_sub").join("user_kept.txt"), b"keep-me").unwrap();

    let mut stack = UndoStack::new();
    stack.push(rec);
    stack.undo().expect("undo merge copy");

    // Preexisting directory & files must remain intact; overwritten file restored; new files removed.
    assert!(dst_proj.is_dir());
    assert_eq!(fs::read(dst_proj.join("keep.txt")).unwrap(), b"preexisting-keep");
    assert_eq!(fs::read(dst_proj.join("later.txt")).unwrap(), b"added-after-copy");
    assert_eq!(fs::read(dst_proj.join("shared.txt")).unwrap(), b"old-shared-v1");
    assert!(!dst_proj.join("new.txt").exists());
    assert!(!dst_proj.join("fresh_sub").join("nested.txt").exists());
    // Newly created subdir still has user_kept.txt, so it must NOT be removed recursively.
    assert!(dst_proj.join("fresh_sub").is_dir());
    assert_eq!(
        fs::read(dst_proj.join("fresh_sub").join("user_kept.txt")).unwrap(),
        b"keep-me"
    );
}

#[test]
fn p0_02_cancelled_overwrite_copy_preserves_existing_destination() {
    let tmp = TempDir::new("p0-02-cancel-copy");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let payload: Vec<u8> = (0..(STREAM_BUFFER_SIZE * 3 + 77)).map(|i| (i % 199) as u8).collect();
    let src_file = src_dir.join("large.bin");
    let dst_file = dst_dir.join("large.bin");
    fs::write(&src_file, &payload).unwrap();
    fs::write(&dst_file, b"original-important-data").unwrap();

    let cancel = CancelToken::new();
    let cancel_in_cb = cancel.clone();
    let err = copy_items(
        201,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::Overwrite,
        &cancel,
        move |p| {
            if p.bytes_done > 0 {
                cancel_in_cb.cancel();
            }
        },
    )
    .expect_err("cancelled overwrite copy must return Interrupted");
    assert_eq!(err.kind(), ErrorKind::Interrupted);
    assert_eq!(
        fs::read(&dst_file).unwrap(),
        b"original-important-data",
        "existing destination must remain completely intact after mid-copy cancellation"
    );
    // No leftover staging files in destination directory.
    let entries: Vec<_> = fs::read_dir(&dst_dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(entries.len(), 1);
}

#[cfg(windows)]
#[test]
fn p0_02_locked_source_overwrite_move_fails_without_destroying_existing_destination() {
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = TempDir::new("p0-02-locked-move");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("doc.txt");
    let dst_file = dst_dir.join("doc.txt");
    fs::write(&src_file, b"new-source-version").unwrap();
    fs::write(&dst_file, b"existing-dest-version").unwrap();

    // Hold an exclusive lock (share_mode = 0) on the source file so rename fails with sharing violation.
    let _lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&src_file)
        .expect("lock source file");

    let res = move_items(
        202,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::Overwrite,
        &CancelToken::new(),
        |_| {},
    );
    assert!(res.is_err(), "move of locked source must fail instead of falling back to copy");
    drop(_lock);

    assert_eq!(
        fs::read(&src_file).unwrap(),
        b"new-source-version",
        "source file must remain intact"
    );
    assert_eq!(
        fs::read(&dst_file).unwrap(),
        b"existing-dest-version",
        "existing destination must be restored and intact after failed overwrite move"
    );
}

#[test]
fn p0_02_overwrite_move_and_undo_restores_both_source_and_original_target() {
    let tmp = TempDir::new("p0-02-move-undo");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("note.txt");
    let dst_file = dst_dir.join("note.txt");
    fs::write(&src_file, b"moved-v2").unwrap();
    fs::write(&dst_file, b"previous-v1").unwrap();

    let rec = move_items(
        203,
        std::slice::from_ref(&src_file),
        &dst_dir,
        ConflictPolicy::Overwrite,
        &CancelToken::new(),
        |_| {},
    )
    .expect("overwrite move");
    assert!(!src_file.exists());
    assert_eq!(fs::read(&dst_file).unwrap(), b"moved-v2");

    let mut stack = UndoStack::new();
    stack.push(rec);
    stack.undo().expect("undo overwrite move");
    assert_eq!(fs::read(&src_file).unwrap(), b"moved-v2");
    assert_eq!(fs::read(&dst_file).unwrap(), b"previous-v1");
}

#[test]
fn transfer_progress_reports_source_dest_created_paths_and_skipped_flag() {
    let tmp = TempDir::new("transfer-progress-meta");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    // Seed an existing colliding file in dst so KeepBoth renames the moved file.
    fs::write(dst_dir.join("dup.txt"), b"existing").unwrap();
    let src_dup = src_dir.join("dup.txt");
    let src_new = src_dir.join("fresh.txt");
    fs::write(&src_dup, b"incoming-dup").unwrap();
    fs::write(&src_new, b"incoming-fresh").unwrap();

    let mut events = Vec::new();
    move_items(
        301,
        &[src_dup.clone(), src_new.clone()],
        &dst_dir,
        ConflictPolicy::KeepBoth,
        &CancelToken::new(),
        |p| events.push(p),
    )
    .expect("move with KeepBoth");

    let final_move = events.last().expect("final move progress");
    assert!(final_move.finished);
    assert!(!final_move.failed_or_skipped);
    assert_eq!(final_move.source_dirs, vec![src_dir.clone()]);
    assert_eq!(final_move.dest_dir.as_ref(), Some(&dst_dir));
    assert_eq!(final_move.created_paths.len(), 2);
    assert_eq!(final_move.created_paths[0], dst_dir.join("dup (2).txt"));
    assert_eq!(final_move.created_paths[1], dst_dir.join("fresh.txt"));

    // Skip policy marks `failed_or_skipped = true` and omits skipped items from `created_paths`.
    let src_skip = src_dir.join("dup.txt");
    fs::write(&src_skip, b"will-skip").unwrap();
    let mut skip_events = Vec::new();
    move_items(
        302,
        std::slice::from_ref(&src_skip),
        &dst_dir,
        ConflictPolicy::Skip,
        &CancelToken::new(),
        |p| skip_events.push(p),
    )
    .expect("move with Skip");
    let final_skip = skip_events.last().expect("final skip progress");
    assert!(final_skip.finished);
    assert!(final_skip.failed_or_skipped);
    assert!(final_skip.created_paths.is_empty());
    assert!(src_skip.exists(), "skipped source must stay in src_dir");

    // Copy also reports dest_dir and actual KeepBoth created_paths.
    let mut copy_events = Vec::new();
    copy_items(
        303,
        std::slice::from_ref(&src_skip),
        &dst_dir,
        ConflictPolicy::KeepBoth,
        &CancelToken::new(),
        |p| copy_events.push(p),
    )
    .expect("copy with KeepBoth");
    let final_copy = copy_events.last().expect("final copy progress");
    assert!(final_copy.finished);
    assert!(!final_copy.failed_or_skipped);
    assert_eq!(final_copy.dest_dir.as_ref(), Some(&dst_dir));
    assert_eq!(final_copy.created_paths, vec![dst_dir.join("dup (3).txt")]);
}
