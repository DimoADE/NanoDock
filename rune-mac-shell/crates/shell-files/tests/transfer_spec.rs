//! Focused unit specifications for `shell_files::ops::transfer`:
//! streaming file copy/move, conflict policies (Overwrite / KeepBoth / Skip / Ask),
//! recursive directory transfer, cooperative `CancelToken` handling, batch rename,
//! permanent delete, and error boundaries.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use shell_files::ops::{
    STREAM_BUFFER_SIZE, apply_batch_rename, copy_items, create_new_file, move_items,
    permanent_delete, preview_batch_rename,
};
use shell_files::{
    BatchRenameRule, CancelToken, ConflictPolicy, TransferKind, UndoRecord, UndoStack,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-transfer-spec-{}-{tag}-{}",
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
fn copy_multi_file_and_empty_file_reports_monotonic_progress_and_creates_nested_dest() {
    let tmp = TempDir::new("copy-multi");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("nested").join("deep").join("dst");
    fs::create_dir_all(&src_dir).unwrap();

    let f_empty = src_dir.join("empty.txt");
    let f_large = src_dir.join("stream.bin");
    let payload: Vec<u8> = (0..(STREAM_BUFFER_SIZE * 2 + 513))
        .map(|i| ((i * 31) % 251) as u8)
        .collect();
    fs::write(&f_empty, b"").unwrap();
    fs::write(&f_large, &payload).unwrap();

    let mut ticks = Vec::new();
    let rec = copy_items(
        11,
        &[f_empty.clone(), f_large.clone()],
        &dst_dir,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |p| ticks.push(p),
    )
    .expect("copy multi-file");

    assert_eq!(fs::read(dst_dir.join("empty.txt")).unwrap(), b"");
    assert_eq!(fs::read(dst_dir.join("stream.bin")).unwrap(), payload);
    assert!(ticks.len() >= 4, "expected streaming progress ticks, got {}", ticks.len());
    assert_eq!(ticks[0].kind, TransferKind::Copy);
    assert_eq!(ticks[0].task_id, 11);
    assert_eq!(ticks[0].items_total, 2);
    assert_eq!(ticks[0].bytes_total, payload.len() as u64);

    for pair in ticks.windows(2) {
        assert!(pair[1].bytes_done >= pair[0].bytes_done);
        assert!(pair[1].items_done >= pair[0].items_done);
    }
    let last = ticks.last().unwrap();
    assert!(last.finished && !last.cancelled && !last.failed_or_skipped);
    assert_eq!(last.items_done, 2);
    assert_eq!(last.bytes_done, payload.len() as u64);
    assert_eq!(
        last.created_paths,
        vec![dst_dir.join("empty.txt"), dst_dir.join("stream.bin")]
    );
    assert!(matches!(rec, UndoRecord::Copy { ref created, .. } if created.len() == 2));
}

#[test]
fn move_conflict_policies_cover_overwrite_keep_both_skip_ask_and_dotfiles() {
    let tmp = TempDir::new("move-policies");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    // 1. Ask fails with AlreadyExists without removing source or altering destination.
    let s1 = src_dir.join("doc.txt");
    let d1 = dst_dir.join("doc.txt");
    fs::write(&s1, b"incoming").unwrap();
    fs::write(&d1, b"existing").unwrap();
    let err = move_items(1, std::slice::from_ref(&s1), &dst_dir, ConflictPolicy::Ask, &CancelToken::new(), |_| {})
        .expect_err("Ask must error on existing destination");
    assert_eq!(err.kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&s1).unwrap(), b"incoming");
    assert_eq!(fs::read(&d1).unwrap(), b"existing");

    // 2. Skip leaves both source and destination untouched and flags `failed_or_skipped`.
    let mut skip_ticks = Vec::new();
    move_items(2, std::slice::from_ref(&s1), &dst_dir, ConflictPolicy::Skip, &CancelToken::new(), |p| skip_ticks.push(p))
        .expect("Skip succeeds");
    assert!(skip_ticks.last().unwrap().failed_or_skipped);
    assert!(s1.exists());
    assert_eq!(fs::read(&d1).unwrap(), b"existing");

    // 3. KeepBoth auto-renames regular files, dotfiles, and extensionless files.
    let s_dot = src_dir.join(".env");
    let s_extless = src_dir.join("Makefile");
    fs::write(&s_dot, b"new-env").unwrap();
    fs::write(dst_dir.join(".env"), b"old-env").unwrap();
    fs::write(&s_extless, b"new-make").unwrap();
    fs::write(dst_dir.join("Makefile"), b"old-make").unwrap();

    move_items(
        3,
        &[s1.clone(), s_dot.clone(), s_extless.clone()],
        &dst_dir,
        ConflictPolicy::KeepBoth,
        &CancelToken::new(),
        |_| {},
    )
    .expect("KeepBoth move");
    assert!(!s1.exists() && !s_dot.exists() && !s_extless.exists());
    assert_eq!(fs::read(dst_dir.join("doc (2).txt")).unwrap(), b"incoming");
    assert_eq!(fs::read(dst_dir.join(".env (2)")).unwrap(), b"new-env");
    assert_eq!(fs::read(dst_dir.join("Makefile (2)")).unwrap(), b"new-make");

    // 4. Overwrite replaces target and records undo backup.
    let s_over = src_dir.join("doc.txt");
    fs::write(&s_over, b"overwrite-v2").unwrap();
    let rec = move_items(
        4,
        std::slice::from_ref(&s_over),
        &dst_dir,
        ConflictPolicy::Overwrite,
        &CancelToken::new(),
        |_| {},
    )
    .expect("Overwrite move");
    assert!(!s_over.exists());
    assert_eq!(fs::read(&d1).unwrap(), b"overwrite-v2");
    let mut stack = UndoStack::new();
    stack.push(rec);
    stack.undo().unwrap();
    assert_eq!(fs::read(&s_over).unwrap(), b"overwrite-v2");
    assert_eq!(fs::read(&d1).unwrap(), b"existing");
}

#[test]
fn recursive_directory_copy_conflict_policies_and_file_to_dir_overwrite() {
    let tmp = TempDir::new("dir-recursive");
    let src_root = tmp.path().join("src");
    let dst_root = tmp.path().join("dst");
    let tree = src_root.join("Bundle");
    fs::create_dir_all(tree.join("sub").join("empty_leaf")).unwrap();
    fs::create_dir_all(&dst_root).unwrap();
    fs::write(tree.join("root.txt"), b"root-v2").unwrap();
    fs::write(tree.join("sub").join("deep.bin"), b"deep-data").unwrap();

    // 1. Recursive copy into clean destination preserves empty subdirs and nested files.
    copy_items(10, std::slice::from_ref(&tree), &dst_root, ConflictPolicy::Ask, &CancelToken::new(), |_| {})
        .expect("initial recursive copy");
    assert!(dst_root.join("Bundle").join("sub").join("empty_leaf").is_dir());
    assert_eq!(fs::read(dst_root.join("Bundle").join("sub").join("deep.bin")).unwrap(), b"deep-data");

    // 2. KeepBoth on existing directory creates `Bundle (2)`.
    copy_items(11, std::slice::from_ref(&tree), &dst_root, ConflictPolicy::KeepBoth, &CancelToken::new(), |_| {})
        .expect("KeepBoth directory copy");
    assert!(dst_root.join("Bundle (2)").join("sub").join("empty_leaf").is_dir());
    assert_eq!(fs::read(dst_root.join("Bundle (2)").join("root.txt")).unwrap(), b"root-v2");

    // 3. Skip on existing directory preserves destination contents untouched.
    fs::write(dst_root.join("Bundle").join("root.txt"), b"edited").unwrap();
    copy_items(12, std::slice::from_ref(&tree), &dst_root, ConflictPolicy::Skip, &CancelToken::new(), |_| {})
        .expect("Skip directory copy");
    assert_eq!(fs::read(dst_root.join("Bundle").join("root.txt")).unwrap(), b"edited");

    // 4. Overwriting an existing FILE with a source DIRECTORY replaces the file and backs it up for undo.
    let dst_file_clash = tmp.path().join("clash_dst");
    fs::create_dir_all(&dst_file_clash).unwrap();
    fs::write(dst_file_clash.join("Bundle"), b"i-was-a-file").unwrap();
    let rec = copy_items(
        13,
        std::slice::from_ref(&tree),
        &dst_file_clash,
        ConflictPolicy::Overwrite,
        &CancelToken::new(),
        |_| {},
    )
    .expect("overwrite file with directory");
    assert!(dst_file_clash.join("Bundle").is_dir());
    assert_eq!(fs::read(dst_file_clash.join("Bundle").join("root.txt")).unwrap(), b"root-v2");

    let mut stack = UndoStack::new();
    stack.push(rec);
    stack.undo().expect("undo dir-over-file");
    assert!(dst_file_clash.join("Bundle").is_file());
    assert_eq!(fs::read(dst_file_clash.join("Bundle")).unwrap(), b"i-was-a-file");
}

#[test]
fn cancel_token_aborts_copy_move_recursive_and_resets_cleanly() {
    let tmp = TempDir::new("cancel-token");
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(src_dir.join("tree")).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let f1 = src_dir.join("tree").join("a.bin");
    let f2 = src_dir.join("tree").join("b.bin");
    fs::write(&f1, vec![1u8; STREAM_BUFFER_SIZE + 10]).unwrap();
    fs::write(&f2, vec![2u8; STREAM_BUFFER_SIZE + 10]).unwrap();

    // 1. Pre-cancelled copy & move emit `cancelled = true && finished = true` and write nothing.
    let token = CancelToken::new();
    token.cancel();
    let mut copy_ticks = Vec::new();
    let err = copy_items(
        20,
        std::slice::from_ref(&f1),
        &dst_dir,
        ConflictPolicy::Ask,
        &token,
        |p| copy_ticks.push(p),
    )
    .expect_err("pre-cancelled copy");
    assert_eq!(err.kind(), ErrorKind::Interrupted);
    assert!(copy_ticks.last().unwrap().cancelled && copy_ticks.last().unwrap().finished);
    assert!(!dst_dir.join("a.bin").exists());

    let mut move_ticks = Vec::new();
    let err = move_items(
        21,
        std::slice::from_ref(&f1),
        &dst_dir,
        ConflictPolicy::Ask,
        &token,
        |p| move_ticks.push(p),
    )
    .expect_err("pre-cancelled move");
    assert_eq!(err.kind(), ErrorKind::Interrupted);
    assert!(move_ticks.last().unwrap().cancelled && move_ticks.last().unwrap().finished);
    assert!(f1.exists());

    // 2. Resetting token permits a mid-recursive-directory cancellation after first chunk.
    token.reset();
    assert!(!token.is_cancelled());
    let token_cb = token.clone();
    let err = copy_items(
        22,
        &[src_dir.join("tree")],
        &dst_dir,
        ConflictPolicy::Overwrite,
        &token,
        move |p| {
            if p.bytes_done >= STREAM_BUFFER_SIZE as u64 {
                token_cb.cancel();
            }
        },
    )
    .expect_err("mid-recursive copy cancel");
    assert_eq!(err.kind(), ErrorKind::Interrupted);
    // Verify no `.tmp` staging artifacts remain in destination subtree.
    if dst_dir.join("tree").is_dir() {
        for entry in fs::read_dir(dst_dir.join("tree")).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(!name.ends_with(".tmp"), "leftover staging file `{name}`");
        }
    }
}

#[test]
fn transfer_error_boundaries_same_dir_move_missing_source_and_batch_rename_swaps() {
    let tmp = TempDir::new("boundaries");
    let src_dir = tmp.path().join("src");
    let src_dir_2 = tmp.path().join("src2");
    let dst_dir = tmp.path().join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&src_dir_2).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    // 1. Non-existent source fails with NotFound for copy, move, and permanent_delete.
    let missing = src_dir.join("ghost.txt");
    assert_eq!(
        copy_items(30, std::slice::from_ref(&missing), &dst_dir, ConflictPolicy::Ask, &CancelToken::new(), |_| {})
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        move_items(31, std::slice::from_ref(&missing), &dst_dir, ConflictPolicy::Ask, &CancelToken::new(), |_| {})
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        permanent_delete(32, std::slice::from_ref(&missing), &CancelToken::new(), |_| {})
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );

    // 2. Moving a file into its own parent directory (non-Overwrite) skips without deleting it.
    let stay = src_dir.join("stay.txt");
    fs::write(&stay, b"safe").unwrap();
    let mut self_move = Vec::new();
    move_items(33, std::slice::from_ref(&stay), &src_dir, ConflictPolicy::KeepBoth, &CancelToken::new(), |p| self_move.push(p))
        .expect("same-dir move skips cleanly");
    assert!(self_move.last().unwrap().failed_or_skipped);
    assert_eq!(fs::read(&stay).unwrap(), b"safe");

    // 3. Move across two distinct source dirs deduplicates `progress.source_dirs` and moves directories O(1).
    let sub_a = src_dir.join("folder_a");
    fs::create_dir_all(&sub_a).unwrap();
    fs::write(sub_a.join("x.txt"), b"x").unwrap();
    let f_b = src_dir_2.join("b.txt");
    fs::write(&f_b, b"b").unwrap();
    let mut multi_src_ticks = Vec::new();
    move_items(
        34,
        &[sub_a.clone(), stay.clone(), f_b.clone()],
        &dst_dir,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |p| multi_src_ticks.push(p),
    )
    .expect("multi-source move");
    assert_eq!(multi_src_ticks.last().unwrap().source_dirs.len(), 2);
    assert!(dst_dir.join("folder_a").join("x.txt").is_file());

    // 4. `create_new_file` edge cases: extensionless, trailing dot/space rejected, missing parent error.
    let extless = create_new_file(&src_dir, "README", "").expect("extensionless create");
    assert_eq!(extless, src_dir.join("README"));
    assert_eq!(
        create_new_file(&src_dir, "bad.", "").unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        create_new_file(&tmp.path().join("no_such_dir"), "a", "txt").unwrap_err().kind(),
        ErrorKind::NotFound
    );

    // 5. `apply_batch_rename`: case-insensitive replace, two-phase swap without collision, and error guards.
    let r_dir = tmp.path().join("rename_case");
    fs::create_dir_all(&r_dir).unwrap();
    let p1 = r_dir.join("Photo_01.jpg");
    let p2 = r_dir.join("Photo_02.jpg");
    fs::write(&p1, b"one").unwrap();
    fs::write(&p2, b"two").unwrap();

    // Case-insensitive find/replace + suffix.
    let ci_rule = BatchRenameRule {
        find: "photo".into(),
        replace: "img".into(),
        suffix: "_v1".into(),
        case_sensitive: false,
        ..BatchRenameRule::default()
    };
    let prev = preview_batch_rename(&[p1.clone(), p2.clone()], &ci_rule);
    assert_eq!(prev[0].new_name, "img_01_v1.jpg");
    assert_eq!(prev[1].new_name, "img_02_v1.jpg");

    // Two-phase shift: renaming `[a.txt, b.txt]` with `{n}` starting at 0 (defaults to 1) while
    // `1.txt` already exists inside the batch swaps cleanly without clobbering.
    let s_a = r_dir.join("2.txt");
    let s_b = r_dir.join("1.txt");
    fs::write(&s_a, b"from-2").unwrap();
    fs::write(&s_b, b"from-1").unwrap();
    let swap_rule = BatchRenameRule {
        sequence_template: Some("{n}".into()),
        start_index: 0,
        zero_pad_width: 1,
        ..BatchRenameRule::default()
    };
    apply_batch_rename(&[s_a.clone(), s_b.clone()], &swap_rule).expect("two-phase swap");
    assert_eq!(fs::read(r_dir.join("1.txt")).unwrap(), b"from-2");
    assert_eq!(fs::read(r_dir.join("2.txt")).unwrap(), b"from-1");

    // Intra-batch collision rejected with AlreadyExists.
    let collide_rule = BatchRenameRule {
        sequence_template: Some("same".into()),
        ..BatchRenameRule::default()
    };
    assert_eq!(
        apply_batch_rename(&[p1.clone(), p2.clone()], &collide_rule).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );

    // External collision rejected with AlreadyExists.
    let ext_collide = BatchRenameRule {
        find: "01".into(),
        replace: "02".into(),
        ..BatchRenameRule::default()
    };
    assert_eq!(
        apply_batch_rename(std::slice::from_ref(&p1), &ext_collide).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );

    // 6. `permanent_delete` removes mixed files & nested directories cleanly.
    let removed = permanent_delete(
        35,
        &[dst_dir.join("folder_a"), dst_dir.join("stay.txt")],
        &CancelToken::new(),
        |_| {},
    )
    .expect("permanent delete mixed");
    assert_eq!(removed, 2);
    assert!(!dst_dir.join("folder_a").exists() && !dst_dir.join("stay.txt").exists());
}

#[test]
fn copy_dir_recursive_blocks_cyclic_descendant_and_batch_rename_rolls_back_on_error() {
    let tmp = TempDir::new("cycle-and-rollback");

    // 1. Cyclic copy: attempting to copy `parent` into `parent/child` must be rejected.
    let parent_dir = tmp.path().join("parent");
    let child_dir = parent_dir.join("child");
    fs::create_dir_all(&child_dir).unwrap();
    fs::write(parent_dir.join("a.txt"), b"hello").unwrap();
    let cyclic_err = copy_items(
        40,
        std::slice::from_ref(&parent_dir),
        &child_dir,
        ConflictPolicy::Overwrite,
        &CancelToken::new(),
        |_| {},
    )
    .expect_err("cyclic directory copy into descendant must fail");
    assert_eq!(cyclic_err.kind(), ErrorKind::InvalidInput);

    // 2. Batch rename mid-batch failure (second item missing) must roll back the first item cleanly.
    let rb_dir = tmp.path().join("rb");
    fs::create_dir_all(&rb_dir).unwrap();
    let existing = rb_dir.join("first.txt");
    let missing = rb_dir.join("missing.txt");
    fs::write(&existing, b"keep-me").unwrap();
    let rule = BatchRenameRule {
        prefix: "renamed_".into(),
        ..BatchRenameRule::default()
    };
    let err = apply_batch_rename(&[existing.clone(), missing], &rule)
        .expect_err("mid-batch missing file must fail");
    assert_eq!(err.kind(), ErrorKind::NotFound);
    assert!(existing.is_file(), "first file must be rolled back to its original name");
    assert_eq!(fs::read(&existing).unwrap(), b"keep-me");
    assert!(!rb_dir.join("renamed_first.txt").exists());
}

#[cfg(windows)]
#[test]
fn op_p0_01_cyclic_junction_and_reparse_measurement_and_copy_stay_bounded_and_cancellable() {
    let tmp = TempDir::new("op-p0-01-junction-cycle");
    let root = tmp.path().join("root");
    let sub = root.join("nested");
    let dst = tmp.path().join("dst");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(root.join("top.txt"), b"top-data").unwrap();
    fs::write(sub.join("inner.txt"), b"inner-data").unwrap();

    // Create a real Windows directory junction `root/nested/loop_back -> root` via `cmd /C mklink /J`
    // (does not require elevation on Windows NTFS).
    let junction = sub.join("loop_back");
    let status = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &junction.to_string_lossy(),
            &root.to_string_lossy(),
        ])
        .status();
    let junction_created = status.is_ok_and(|s| s.success()) && junction.exists();

    if junction_created {
        // 1. Copy of a tree containing a cyclic junction must NEVER infinite-loop during
        //    `measure_sources` or `copy_dir_recursive`; it must cleanly refuse the junction.
        let mut ticks = Vec::new();
        let res = copy_items(
            501,
            std::slice::from_ref(&root),
            &dst,
            ConflictPolicy::Overwrite,
            &CancelToken::new(),
            |p| ticks.push(p),
        );
        assert!(
            res.is_err(),
            "copying a directory containing a cyclic junction must fail cleanly instead of looping"
        );
        assert_eq!(res.unwrap_err().kind(), ErrorKind::InvalidInput);
        // `measure_sources` must have completed with bounded item count (2 files + 1 junction = 3).
        assert!(!ticks.is_empty());
        assert_eq!(ticks[0].items_total, 3);
        assert_eq!(ticks[0].bytes_total, (b"top-data".len() + b"inner-data".len()) as u64);

        // Remove junction before TempDir drop so cleanup is guaranteed safe.
        let _ = fs::remove_dir(&junction);
    }

    // 2. Pre-cancelled token must abort `measure_sources` immediately before traversing deep dirs.
    let deep = tmp.path().join("deep");
    let mut cur = deep.clone();
    for i in 0..20 {
        cur = cur.join(format!("d{i}"));
    }
    fs::create_dir_all(&cur).unwrap();
    fs::write(cur.join("leaf.txt"), b"leaf").unwrap();

    let cancel = CancelToken::new();
    cancel.cancel();
    let mut cancel_ticks = Vec::new();
    let err = copy_items(
        502,
        std::slice::from_ref(&deep),
        &dst,
        ConflictPolicy::Ask,
        &cancel,
        |p| cancel_ticks.push(p),
    )
    .expect_err("cancelled copy must abort during measurement");
    assert_eq!(err.kind(), ErrorKind::Interrupted);
    let last = cancel_ticks.last().expect("final cancel tick");
    assert!(last.cancelled && last.finished);
}

