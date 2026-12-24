//! Dedicated unit tests for `uninstall::quarantine`: quarantine ingestion, manifest read/write
//! & crash staging recovery, valid lossless restore, expiration cleanup (`prune_expired_batches_in`),
//! destination conflict protection, and empty/corrupt manifest rejection.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{
    AppMgrError, LeftoverConfidence, LeftoverItem, LeftoverKind, QuarantineBatch,
    QuarantineItemRecord,
};
use crate::uninstall::{
    empty_quarantine_in, list_quarantine_batches_in, prune_expired_batches_in,
    purge_quarantine_batch_in, quarantine_items_in, restore_quarantine_batch_in,
};

static Q_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Self {
        let seq = Q_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "appmgr_quarantine_ut_{}_{}_{label}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create quarantine test scratch dir");
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_leftover(id: &str, kind: LeftoverKind, path: &Path, size_bytes: u64) -> LeftoverItem {
    LeftoverItem {
        id: id.into(),
        kind,
        path: path.to_string_lossy().into_owned(),
        size_bytes,
        confidence: LeftoverConfidence::High,
        reason: format!("test item {id}"),
        default_selected: true,
        auto_skipped: false,
    }
}

#[test]
fn quarantine_ingests_files_dirs_shortcuts_writes_manifest_and_orders_batches() {
    let scratch = ScratchDir::new("ingest_and_manifest");
    let qroot = scratch.0.join("qstore");

    let app_dir = scratch.0.join("WidgetApp");
    fs::create_dir_all(app_dir.join("data")).expect("create app_dir");
    fs::write(app_dir.join("data").join("blob.bin"), vec![0x7A; 128]).expect("write blob");

    let cfg_file = scratch.0.join("widget.ini");
    fs::write(&cfg_file, b"k=v\n").expect("write cfg");

    let shortcut = scratch.0.join("Widget.lnk");
    fs::write(&shortcut, b"fake-lnk").expect("write shortcut");

    let mut skipped = make_leftover("skip0", LeftoverKind::File, &scratch.0.join("skip.txt"), 5);
    skipped.auto_skipped = true;
    fs::write(&skipped.path, b"untch").expect("write skipped");

    let items = vec![
        // size_bytes = 0 exercises automatic bounded size computation.
        make_leftover("dir0", LeftoverKind::Directory, &app_dir, 0),
        make_leftover("file0", LeftoverKind::File, &cfg_file, 4),
        make_leftover("lnk0", LeftoverKind::Shortcut, &shortcut, 8),
        // Non-existent path is skipped gracefully without failing the batch.
        make_leftover("missing0", LeftoverKind::File, &scratch.0.join("ghost.dat"), 99),
        skipped.clone(),
    ];

    // retention_days = 0 must clamp to at least 1 day.
    let batch = quarantine_items_in(&qroot, "widget/app:1", "Widget App", &items, 0)
        .expect("quarantine items");
    assert_eq!(batch.file_count, 3);
    assert_eq!(batch.total_size_bytes, 128 + 4 + 8);
    assert_eq!(batch.retention_days, 1);
    assert_eq!(batch.items.len(), 3);
    assert!(!app_dir.exists());
    assert!(!cfg_file.exists());
    assert!(!shortcut.exists());
    assert_eq!(
        fs::read(&skipped.path).expect("auto_skipped file preserved"),
        b"untch"
    );

    // Verify raw manifest.json on disk parses identically to returned batch.
    let manifest_path = qroot.join(&batch.id).join("manifest.json");
    let raw = fs::read_to_string(&manifest_path).expect("read manifest.json");
    let parsed: QuarantineBatch = serde_json::from_str(&raw).expect("parse manifest.json");
    assert_eq!(parsed, batch);

    // Write a second older batch manifest to verify newest-first sorting in list_quarantine_batches_in.
    let older_id = "1000000000_0_older";
    let older_dir = qroot.join(older_id);
    fs::create_dir_all(&older_dir).expect("create older batch dir");
    let older_batch = QuarantineBatch {
        id: older_id.into(),
        app_id: "older-app".into(),
        app_name: "Older App".into(),
        created_unix_secs: 1_000_000_000,
        retention_days: 30,
        total_size_bytes: 10,
        file_count: 1,
        registry_key_count: 0,
        reg_backup_file: None,
        items: vec![QuarantineItemRecord {
            id: "old0".into(),
            kind: LeftoverKind::File,
            original_path: scratch.0.join("old.txt").to_string_lossy().into_owned(),
            stored_relative_path: "files/000_old.txt".into(),
            size_bytes: 10,
            reason: "old".into(),
        }],
    };
    fs::write(
        older_dir.join("manifest.json"),
        serde_json::to_string_pretty(&older_batch).unwrap(),
    )
    .expect("write older manifest");

    let listed = list_quarantine_batches_in(&qroot);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, batch.id, "newest batch must come first");
    assert_eq!(listed[1].id, older_id);
}

#[test]
fn quarantine_restore_recreates_missing_parent_dirs_and_cleans_batch_dir() {
    let scratch = ScratchDir::new("restore_recreate_parents");
    let qroot = scratch.0.join("qstore");
    let parent = scratch.0.join("deep").join("parent");
    let target = parent.join("saved.json");
    fs::create_dir_all(&parent).expect("create deep parent");
    fs::write(&target, b"{\"ok\":true}").expect("write target");

    let items = vec![make_leftover("f0", LeftoverKind::File, &target, 11)];
    let batch =
        quarantine_items_in(&qroot, "deep-app", "Deep App", &items, 30).expect("quarantine");
    assert!(!target.exists());

    // Delete the entire original parent hierarchy before restoring.
    fs::remove_dir_all(scratch.0.join("deep")).expect("remove original parent tree");
    assert!(!parent.exists());

    let res = restore_quarantine_batch_in(&qroot, &batch.id).expect("restore batch");
    assert_eq!(res.restored_files, 1);
    assert!(res.warnings.is_empty(), "warnings: {:?}", res.warnings);
    assert_eq!(fs::read(&target).expect("read restored file"), b"{\"ok\":true}");
    assert!(
        !qroot.join(&batch.id).exists(),
        "clean restore should remove quarantine batch directory"
    );
}

#[test]
fn quarantine_restore_protects_conflicting_destination_without_overwriting() {
    let scratch = ScratchDir::new("restore_conflict_guard");
    let qroot = scratch.0.join("qstore");
    let conflict_file = scratch.0.join("conflict.txt");
    let clean_file = scratch.0.join("clean.txt");
    fs::write(&conflict_file, b"old-quarantined-content").expect("write conflict_file");
    fs::write(&clean_file, b"clean-content").expect("write clean_file");

    let items = vec![
        make_leftover("c0", LeftoverKind::File, &conflict_file, 23),
        make_leftover("c1", LeftoverKind::File, &clean_file, 13),
    ];
    let batch = quarantine_items_in(&qroot, "conflict-app", "Conflict App", &items, 30)
        .expect("quarantine");

    // Recreate a newer file at `conflict_file` before restoration.
    fs::write(&conflict_file, b"fresh-user-data-do-not-clobber").expect("write conflicting file");

    let res = restore_quarantine_batch_in(&qroot, &batch.id).expect("restore with conflict");
    assert_eq!(res.restored_files, 1, "only non-conflicting file should restore");
    assert_eq!(res.warnings.len(), 1);
    assert!(
        res.warnings[0].contains("already exists"),
        "expected conflict warning, got: {:?}",
        res.warnings
    );

    // Existing destination must NEVER be overwritten; non-conflicting sibling restored intact.
    assert_eq!(
        fs::read(&conflict_file).expect("read preserved conflicting file"),
        b"fresh-user-data-do-not-clobber"
    );
    assert_eq!(
        fs::read(&clean_file).expect("read restored clean file"),
        b"clean-content"
    );

    // Because warnings occurred, batch directory remains on disk so the skipped backup is not lost.
    assert!(
        qroot.join(&batch.id).is_dir(),
        "batch dir must be preserved when conflict warnings occur"
    );
}

#[test]
fn quarantine_prune_expired_batches_respects_boundary_and_empty_purge_guards() {
    let scratch = ScratchDir::new("prune_and_purge");
    let qroot = scratch.0.join("qstore");
    let f1 = scratch.0.join("short_ttl.dat");
    let f2 = scratch.0.join("long_ttl.dat");
    fs::write(&f1, b"short").expect("write f1");
    fs::write(&f2, b"long").expect("write f2");

    let short_batch = quarantine_items_in(
        &qroot,
        "short-app",
        "Short App",
        &[make_leftover("s0", LeftoverKind::File, &f1, 5)],
        1,
    )
    .expect("quarantine short");
    let long_batch = quarantine_items_in(
        &qroot,
        "long-app",
        "Long App",
        &[make_leftover("l0", LeftoverKind::File, &f2, 4)],
        30,
    )
    .expect("quarantine long");

    let short_expires_at = short_batch.created_unix_secs + 86_400;
    assert_eq!(prune_expired_batches_in(&qroot, short_expires_at - 1), 0);
    assert_eq!(list_quarantine_batches_in(&qroot).len(), 2);

    // At exact expiry timestamp, only the 1-day batch is pruned; the 30-day batch survives.
    assert_eq!(prune_expired_batches_in(&qroot, short_expires_at), 1);
    let remaining = list_quarantine_batches_in(&qroot);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, long_batch.id);

    // Non-quarantine directory inside qroot (no manifest) must not be touched by empty_quarantine_in.
    let unrelated_dir = qroot.join("not_a_quarantine_batch");
    fs::create_dir_all(&unrelated_dir).expect("create unrelated dir");
    fs::write(unrelated_dir.join("note.txt"), b"keep").expect("write note");

    assert_eq!(empty_quarantine_in(&qroot).expect("empty quarantine"), 1);
    assert!(list_quarantine_batches_in(&qroot).is_empty());
    assert!(
        unrelated_dir.join("note.txt").is_file(),
        "unrelated directory without manifest must be preserved"
    );

    // Invalid batch IDs must be rejected by purge_quarantine_batch_in and restore_quarantine_batch_in.
    for bad_id in ["", "..", r"..\escape", "a/b", r"a\b", "C:evil", "bad\0id"] {
        assert!(
            matches!(
                purge_quarantine_batch_in(&qroot, bad_id),
                Err(AppMgrError::InvalidInput(_))
            ),
            "expected InvalidInput for purge batch_id '{bad_id}'"
        );
        assert!(
            matches!(
                restore_quarantine_batch_in(&qroot, bad_id),
                Err(AppMgrError::InvalidInput(_))
            ),
            "expected InvalidInput for restore batch_id '{bad_id}'"
        );
    }
}

#[test]
fn quarantine_rejects_empty_corrupt_missing_manifests_and_recovers_staging() {
    let scratch = ScratchDir::new("corrupt_and_staging");
    let qroot = scratch.0.join("qstore");
    fs::create_dir_all(&qroot).expect("create qroot");

    // 1. Empty manifest.json (0 bytes).
    let empty_dir = qroot.join("batch_empty_manifest");
    fs::create_dir_all(&empty_dir).expect("create empty_dir");
    fs::write(empty_dir.join("manifest.json"), b"").expect("write empty manifest");

    // 2. Corrupt / truncated JSON manifest.json.
    let corrupt_dir = qroot.join("batch_corrupt_manifest");
    fs::create_dir_all(&corrupt_dir).expect("create corrupt_dir");
    fs::write(corrupt_dir.join("manifest.json"), b"{ \"id\": \"broken").expect("write corrupt");

    // 3. Batch directory completely missing manifest.json.
    let missing_manifest_dir = qroot.join("batch_no_manifest");
    fs::create_dir_all(&missing_manifest_dir).expect("create missing_manifest_dir");

    // 4. Valid JSON manifest with zero items and no reg_backup_file (filtered from listing).
    let zero_items_dir = qroot.join("batch_zero_items");
    fs::create_dir_all(&zero_items_dir).expect("create zero_items_dir");
    let zero_batch = QuarantineBatch {
        id: "batch_zero_items".into(),
        app_id: "empty".into(),
        app_name: "Empty".into(),
        created_unix_secs: 1_700_000_000,
        retention_days: 30,
        total_size_bytes: 0,
        file_count: 0,
        registry_key_count: 0,
        reg_backup_file: None,
        items: Vec::new(),
    };
    fs::write(
        zero_items_dir.join("manifest.json"),
        serde_json::to_string_pretty(&zero_batch).unwrap(),
    )
    .expect("write zero_items manifest");

    assert!(
        list_quarantine_batches_in(&qroot).is_empty(),
        "empty, corrupt, missing, and zero-item batches must not be listed"
    );

    for bad_batch in [
        "batch_empty_manifest",
        "batch_corrupt_manifest",
        "batch_no_manifest",
    ] {
        assert!(
            matches!(
                restore_quarantine_batch_in(&qroot, bad_batch),
                Err(AppMgrError::InvalidInput(_))
            ),
            "expected InvalidInput restoring '{bad_batch}'"
        );
    }
    assert!(matches!(
        restore_quarantine_batch_in(&qroot, "batch_does_not_exist"),
        Err(AppMgrError::NotFound(_))
    ));

    // 5. Crash recovery: valid `manifest.json.staging` without `manifest.json` is auto-promoted.
    let staging_dir = qroot.join("batch_staging_recover");
    fs::create_dir_all(staging_dir.join("files")).expect("create staging files dir");
    fs::write(staging_dir.join("files").join("000_recover.txt"), b"recovered-ok")
        .expect("write staged artifact");
    let restore_target = scratch.0.join("recovered.txt");
    let staged_batch = QuarantineBatch {
        id: "batch_staging_recover".into(),
        app_id: "recover-app".into(),
        app_name: "Recover App".into(),
        created_unix_secs: 1_700_000_500,
        retention_days: 30,
        total_size_bytes: 12,
        file_count: 1,
        registry_key_count: 0,
        reg_backup_file: None,
        items: vec![QuarantineItemRecord {
            id: "r0".into(),
            kind: LeftoverKind::File,
            original_path: restore_target.to_string_lossy().into_owned(),
            stored_relative_path: "files/000_recover.txt".into(),
            size_bytes: 12,
            reason: "staged recovery".into(),
        }],
    };
    fs::write(
        staging_dir.join("manifest.json.staging"),
        serde_json::to_string_pretty(&staged_batch).unwrap(),
    )
    .expect("write staging manifest");

    let listed = list_quarantine_batches_in(&qroot);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "batch_staging_recover");
    assert!(staging_dir.join("manifest.json").is_file());

    let restored = restore_quarantine_batch_in(&qroot, "batch_staging_recover")
        .expect("restore recovered staging batch");
    assert_eq!(restored.restored_files, 1);
    assert!(restored.warnings.is_empty());
    assert_eq!(fs::read(&restore_target).expect("read restored"), b"recovered-ok");
}

#[test]
fn quarantine_restore_missing_stored_artifact_warns_and_preserves_batch() {
    let scratch = ScratchDir::new("missing_stored_artifact");
    let qroot = scratch.0.join("qstore");
    let target = scratch.0.join("vanished.txt");
    fs::write(&target, b"temp").expect("write target");

    let batch = quarantine_items_in(
        &qroot,
        "vanished-app",
        "Vanished App",
        &[make_leftover("v0", LeftoverKind::File, &target, 4)],
        30,
    )
    .expect("quarantine");

    // Simulate external deletion of the quarantined payload file while manifest still references it.
    let stored_path = qroot.join(&batch.id).join(&batch.items[0].stored_relative_path);
    fs::remove_file(&stored_path).expect("delete stored payload");

    let res = restore_quarantine_batch_in(&qroot, &batch.id).expect("restore missing artifact");
    assert_eq!(res.restored_files, 0);
    assert_eq!(res.warnings.len(), 1);
    assert!(
        res.warnings[0].contains("missing quarantined artifact"),
        "unexpected warning: {:?}",
        res.warnings
    );
    assert!(qroot.join(&batch.id).is_dir());
}
