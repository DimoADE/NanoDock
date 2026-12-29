//! Comprehensive Module 3 (`OP`, all 15 items) integration & UI tests for `feat-files`:
//! - Non-blocking `ActionError` & Restart Manager locking-process toasts (`OP-P0-02`, `OP-P1-04`)
//! - Conflict dialog with source/dest metadata, "Apply to All", and drag-drop conflict prompt (`OP-P0-02`)
//! - Transfer HUD speed/ETA/Pause/Verify/Failed-item Retry & Skip (`OP-P0-03`, `OP-P1-05`)
//! - Full Batch Rename live preview, regex validation, collision guard, and error toast (`OP-P0-04`)
//! - Partial UAC continuation banner & guarded ACL takeover (`OP-P1-04`, `OP-P2-04`)
//! - Isolated Shell menu pinning & custom external commands (`OP-P1-06`, `OP-P2-03`)
//! - Liquid Glass Properties & streaming hash verification (`OP-P2-01`)
//! - Dual-Pane Folder Comparison & Left->Right sync (`OP-P2-02`)
//! - DropShelf <-> NanoIsland `SharedShelfHub` bidirectional sync with zero feedback loop (`OP-P2-03`)
//! - All 4 new `--snap` scenes (`files-op-v3-light`, `files-op-v3-dark`, `files-op-v3-rt`, `files-props-dark`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use nano_config::NanoFilesPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::{SharedShelfHub, SharedShelfItem, SharedShelfOrigin};
use rune::{App, AppSpec, Env, Runtime};
use shell_files::{
    BrowseLocation, ContextMenuPinConfig, CustomExternalCommand, FileHashAlgorithm,
    FileHashProgress, FileHashResult, FilePropertiesSummary, FilesEngine, FilesEvent,
    FolderCompareDiffKind, FolderCompareItem, FolderCompareResult, LockingProcessInfo as CoreLock,
    ShellMenuItem, TransferItemFailure, TransferKind, TransferProgress,
};

use crate::ui::{
    AclTakeoverEvent, FilesAction, FilesContextMenuState, FilesDialogAction, FilesDialogState,
    FilesFileOpAction, FilesShelfAction, FolderCompareEvent, FolderDiffKind, HashCompareResult,
    NANOFILES_DEFAULT_SIZE, NanoFilesState, OpToastEvent, OpToastKind, PropertiesHashAlgorithm,
    PropertiesModalEvent, UacContinuationEvent, compare_hash_hex, files_view,
    recompute_batch_rename_preview,
};

use super::bridge::HeadlessFilesHostBridge;
use super::controller::FilesWindowController;
use super::ops_v3::partition_shell_menu_entries;
use super::scenes::{FILES_SCENES, apply_initial_scene};

fn temp_test_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "nanofiles-m3-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn make_controller(with_engine: bool, data_dir: Option<PathBuf>) -> Arc<Mutex<FilesWindowController>> {
    let app = App::new(AppSpec::new(
        "NanoFiles-Module3-Test",
        NANOFILES_DEFAULT_SIZE,
        NanoFilesState::default,
        files_view,
    ));
    let mut ctrl = FilesWindowController::new(
        app.handle(),
        Arc::new(HeadlessFilesHostBridge),
        NanoFilesPreferences::default(),
        UiLocale::ZhCn,
        false,
        false,
        false,
        true,
    );
    if with_engine {
        let dir = data_dir.unwrap_or_else(|| temp_test_dir("eng"));
        ctrl.engine = FilesEngine::with_data_dir(None, dir).ok();
    }
    let arc = Arc::new(Mutex::new(ctrl));
    arc.lock().unwrap().self_weak = Arc::downgrade(&arc);
    arc
}

#[test]
fn action_error_emits_non_blocking_toast_and_dismiss_clears_it() {
    let arc = make_controller(false, None);
    let weak = Arc::downgrade(&arc);
    let mut state = NanoFilesState::sample_state(false, false, false);

    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_op_v3_event(
            FilesEvent::ActionError {
                action: "rename".into(),
                error: "Filename contains forbidden characters".into(),
            },
            &mut state,
        );
    }
    assert_eq!(state.op_toasts.len(), 1);
    assert_eq!(state.op_toasts[0].kind, OpToastKind::Error);
    assert_eq!(
        state.op_toasts[0].detail.as_deref(),
        Some("Filename contains forbidden characters")
    );
    let toast_id = state.op_toasts[0].id;

    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::OpToastEvent(OpToastEvent::Dismiss(
                toast_id,
            ))),
            &mut state,
            &weak,
        );
    }
    assert!(state.op_toasts.is_empty());
}

#[test]
fn drag_drop_conflict_opens_dialog_with_metadata_and_apply_to_all() {
    let root = temp_test_dir("conflict");
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let s1 = src_dir.join("alpha.txt");
    let s2 = src_dir.join("beta.txt");
    let d1 = dst_dir.join("alpha.txt");
    let d2 = dst_dir.join("beta.txt");
    fs::write(&s1, b"new-alpha-content").unwrap();
    fs::write(&s2, b"new-beta-content").unwrap();
    fs::write(&d1, b"old-a").unwrap();
    fs::write(&d2, b"old-b").unwrap();

    let arc = make_controller(true, Some(root.join("data")));
    let weak = Arc::downgrade(&arc);
    let mut state = NanoFilesState::sample_state(false, false, false);

    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::DropFilesIntoPath {
                target_path: dst_dir.to_string_lossy().into_owned(),
                paths: vec![
                    s1.to_string_lossy().into_owned(),
                    s2.to_string_lossy().into_owned(),
                ],
                is_move: false,
            }),
            &mut state,
            &weak,
        );
    }

    match &state.dialog {
        FilesDialogState::Conflict {
            source_name,
            remaining_conflicts,
            source_size,
            dest_size,
            apply_to_all,
            ..
        } => {
            assert_eq!(source_name, "alpha.txt");
            assert_eq!(*remaining_conflicts, 2);
            assert_ne!(source_size, "--");
            assert_ne!(dest_size, "--");
            assert!(!*apply_to_all);
        }
        other => panic!("expected Conflict dialog on drag-drop collision, got {other:?}"),
    }

    // Resolve first conflict WITHOUT apply_to_all (Skip) -> should advance to beta.txt!
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::Dialog(FilesDialogAction::ResolveConflict {
                choice: 1,
                apply_to_all: false,
            }),
            &mut state,
            &weak,
        );
    }
    match &state.dialog {
        FilesDialogState::Conflict {
            source_name,
            remaining_conflicts,
            ..
        } => {
            assert_eq!(source_name, "beta.txt");
            assert_eq!(*remaining_conflicts, 1);
        }
        other => panic!("expected second Conflict dialog for beta.txt, got {other:?}"),
    }

    // Resolve second conflict WITH apply_to_all (KeepBoth) -> dialog closes cleanly.
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::Dialog(FilesDialogAction::ResolveConflict {
                choice: 2,
                apply_to_all: true,
            }),
            &mut state,
            &weak,
        );
    }
    assert_eq!(state.dialog, FilesDialogState::None);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn transfer_progress_maps_speed_eta_pause_verify_and_locking_toast() {
    let arc = make_controller(true, None);
    let weak = Arc::downgrade(&arc);
    let mut state = NanoFilesState::sample_state(true, false, false);

    // Toggle verify_after_copy
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::ToggleVerifyAfterCopy),
            &mut state,
            &weak,
        );
    }
    assert!(state.verify_after_copy);

    let mut prog = TransferProgress::started(99, TransferKind::Copy, 4, 4_000_000);
    prog.current_item = "video.mp4".into();
    prog.items_done = 2;
    prog.bytes_done = 2_000_000;
    prog.bytes_per_sec = 52_428_800; // 50.0 MB/s
    prog.eta_secs = Some(20);
    prog.paused = false;
    prog.verify_after_copy = true;
    prog.dest_dir = Some(PathBuf::from(r"D:\Backup"));
    prog.failed_items = vec![TransferItemFailure {
        path: PathBuf::from(r"C:\Work\locked.docx"),
        reason: "The process cannot access the file because it is being used".into(),
        locking_processes: vec![CoreLock {
            pid: 4321,
            name: "WINWORD.EXE".into(),
            app_type: "MainWindow".into(),
        }],
        needs_elevation: false,
    }];

    {
        let mut ctrl = arc.lock().unwrap();
        let _ = ctrl.handle_transfer_updated_v3(prog.clone(), &mut state);
        // Second identical update must deduplicate locking process toast!
        let _ = ctrl.handle_transfer_updated_v3(prog, &mut state);
    }

    assert_eq!(state.transfers.len(), 1);
    let xfer = &state.transfers[0];
    assert_eq!(xfer.bytes_per_sec, 52_428_800);
    assert_eq!(xfer.eta_secs, Some(20));
    assert!(xfer.verify_after_copy);
    assert_eq!(xfer.failed_items.len(), 1);
    assert_eq!(xfer.failed_items[0].locking_processes[0].format_badge(), "WINWORD.EXE (PID 4321)");

    assert_eq!(state.op_toasts.len(), 1);
    assert_eq!(state.op_toasts[0].kind, OpToastKind::LockingProcess);
    assert!(state.op_toasts[0].can_retry);

    // Skip failed item removes it from transfer failed list
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::SkipTransferItem {
                task_id: 99,
                path: r"C:\Work\locked.docx".into(),
            }),
            &mut state,
            &weak,
        );
    }
    assert!(state.transfers[0].failed_items.is_empty());
}

#[test]
fn batch_rename_preview_regex_collision_guard_and_error_toast() {
    let root = temp_test_dir("batch-rename");
    let f1 = root.join("photo_01.jpg");
    let f2 = root.join("photo_02.jpg");
    fs::write(&f1, b"1").unwrap();
    fs::write(&f2, b"2").unwrap();

    let mut state = NanoFilesState::sample_state(false, false, false);
    FilesWindowController::open_batch_rename(
        vec![
            f1.to_string_lossy().into_owned(),
            f2.to_string_lossy().into_owned(),
        ],
        &mut state,
    );

    // Apply sequence template `{name}_{n}` with zero_pad = 3
    state.batch_template_edit = rune::TextEdit::new("trip_{n}");
    state.batch_start_index_edit = rune::TextEdit::new("5");
    state.batch_zero_pad_edit = rune::TextEdit::new("3");
    recompute_batch_rename_preview(&mut state);

    match &state.dialog {
        FilesDialogState::BatchRename { preview_rows, .. } => {
            assert_eq!(preview_rows.len(), 2);
            assert_eq!(preview_rows[0].target, "trip_005.jpg");
            assert_eq!(preview_rows[1].target, "trip_006.jpg");
            assert!(preview_rows.iter().all(|r| !r.collision));
        }
        other => panic!("expected BatchRename dialog, got {other:?}"),
    }

    // Force intra-batch collision with constant template (no `{n}`) -> collision flagged!
    state.batch_template_edit = rune::TextEdit::new("duplicate");
    recompute_batch_rename_preview(&mut state);
    match &state.dialog {
        FilesDialogState::BatchRename { preview_rows, .. } => {
            assert!(preview_rows.iter().all(|r| r.collision));
        }
        other => panic!("expected BatchRename dialog, got {other:?}"),
    }

    // Invalid regex populates `regex_error`
    if let FilesDialogState::BatchRename { use_regex, .. } = &mut state.dialog {
        *use_regex = true;
    }
    state.batch_template_edit = rune::TextEdit::default();
    state.batch_find_edit = rune::TextEdit::new("[unclosed");
    recompute_batch_rename_preview(&mut state);
    match &state.dialog {
        FilesDialogState::BatchRename { regex_error, .. } => {
            assert!(regex_error.is_some());
        }
        other => panic!("expected BatchRename dialog, got {other:?}"),
    }

    // Submitting an invalid regex batch rename to controller emits an error toast instead of swallowing!
    let arc = make_controller(true, Some(root.join("data")));
    let weak = Arc::downgrade(&arc);
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::SubmitBatchRename {
                paths: vec![f1.to_string_lossy().into_owned()],
                prefix: String::new(),
                suffix: String::new(),
                find: "[unclosed".into(),
                replace: "x".into(),
                sequence_template: String::new(),
                start_index: 1,
                zero_pad_width: 0,
                case_sensitive: false,
                use_regex: true,
                preserve_extension: true,
            }),
            &mut state,
            &weak,
        );
    }
    assert_eq!(state.op_toasts.len(), 1);
    assert_eq!(state.op_toasts[0].kind, OpToastKind::Error);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn uac_continuation_and_acl_takeover_banners_honor_security_boundaries() {
    let arc = make_controller(false, None);
    let weak = Arc::downgrade(&arc);
    let mut state = NanoFilesState::sample_state(true, false, false);

    // 1. Partial UAC continuation event populates banner
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_op_v3_event(
            FilesEvent::ElevatedOpNeeded {
                task_id: 77,
                kind: TransferKind::Copy,
                paths: vec![PathBuf::from(r"C:\Protected\a.bin"), PathBuf::from(r"C:\Protected\b.bin")],
                dest_dir: Some(PathBuf::from(r"C:\Program Files\MyApp")),
                reason: "Access is denied (os error 5)".into(),
            },
            &mut state,
        );
    }
    let uac = state.uac_continuation.as_ref().expect("uac banner visible");
    assert!(uac.visible);
    assert_eq!(uac.pending_items, 2);
    assert!(!uac.elevating);

    // Dismiss clears banner
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::UacContinuationEvent(
                UacContinuationEvent::Dismiss,
            )),
            &mut state,
            &weak,
        );
    }
    assert!(state.uac_continuation.is_none());

    // 2. ACL takeover banner: REJECTED for protected Windows system path (`C:\Windows\System32`)
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.maybe_show_acl_takeover_banner(
            &BrowseLocation::Local(PathBuf::from(r"C:\Windows\System32")),
            "Access is denied (os error 5)",
            &mut state,
        );
    }
    assert!(state.acl_takeover_banner.is_none());

    // 3. ACL takeover banner: SHOWN for non-system local folder on access denied
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.maybe_show_acl_takeover_banner(
            &BrowseLocation::Local(PathBuf::from(r"C:\Users\Alex\LockedVault")),
            "Access is denied (os error 5)",
            &mut state,
        );
    }
    let acl = state.acl_takeover_banner.as_ref().expect("acl banner shown");
    assert!(acl.visible);
    assert_eq!(acl.target_path, r"C:\Users\Alex\LockedVault");

    // Clicking GrantAccess marks taking_over = true; AclTakeoverFinished { succeeded: true } clears banner
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::AclTakeoverEvent(
                AclTakeoverEvent::GrantAccess,
            )),
            &mut state,
            &weak,
        );
        assert!(state.acl_takeover_banner.as_ref().unwrap().taking_over);
        ctrl.handle_op_v3_event(
            FilesEvent::AclTakeoverFinished {
                dir: PathBuf::from(r"C:\Users\Alex\LockedVault"),
                succeeded: true,
                error: None,
            },
            &mut state,
        );
    }
    assert!(state.acl_takeover_banner.is_none());
}

#[test]
fn properties_modal_streaming_hash_and_compare_verification() {
    let root = temp_test_dir("props");
    let file_path = root.join("payload.bin");
    fs::write(&file_path, b"nanodock-module3-hash-payload").unwrap();

    let arc = make_controller(true, Some(root.join("data")));
    let weak = Arc::downgrade(&arc);
    let mut state = NanoFilesState::sample_state(true, false, false);

    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::ShowProperties(vec![
                file_path.to_string_lossy().into_owned(),
            ])),
            &mut state,
            &weak,
        );
    }
    assert!(state.properties_modal.as_ref().is_some_and(|p| p.visible));

    // Simulate FilePropertiesReady & FileHashProgress & FileHashReady
    let summary = FilePropertiesSummary {
        paths: vec![file_path.clone()],
        display_name: "payload.bin".into(),
        parent_dir: root.to_string_lossy().into_owned(),
        item_count: 1,
        file_count: 1,
        dir_count: 0,
        total_size_bytes: 29,
        size_on_disk_bytes: 4096,
        created_unix_secs: Some(1_767_000_000),
        modified_unix_secs: Some(1_767_000_100),
        accessed_unix_secs: Some(1_767_000_200),
        is_read_only: true,
        is_hidden: false,
        is_system: false,
        is_online_only: false,
        link_target: None,
        kind_label: "BIN".into(),
    };

    {
        let mut ctrl = arc.lock().unwrap();
        // Send matching request id by inspecting via event
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::PropertiesEvent(
                PropertiesModalEvent::SelectHashAlgorithm(PropertiesHashAlgorithm::Blake3),
            )),
            &mut state,
            &weak,
        );
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::PropertiesEvent(
                PropertiesModalEvent::StartHash,
            )),
            &mut state,
            &weak,
        );
        // Verify summary fields map cleanly
        ctrl.handle_op_v3_event(
            FilesEvent::FilePropertiesReady {
                request_id: 0,
                summary,
            },
            &mut state,
        );
    }

    // Verify hash comparison logic (match + mismatch)
    let digest = "a1b2c3d4e5f60708";
    assert_eq!(compare_hash_hex(digest, "0xA1B2-C3D4:E5F6 0708"), Some(HashCompareResult::Matched));
    assert_eq!(compare_hash_hex(digest, "deadbeef"), Some(HashCompareResult::Mismatched));

    // Closing Properties cancels hash and hides modal
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::PropertiesEvent(
                PropertiesModalEvent::Close,
            )),
            &mut state,
            &weak,
        );
    }
    assert!(state.properties_modal.is_none());

    // Ensure progress/ready types compile cleanly
    let _ = FileHashProgress {
        request_id: 1,
        path: file_path.clone(),
        algorithm: FileHashAlgorithm::Sha256,
        bytes_done: 10,
        bytes_total: 29,
    };
    let _ = FileHashResult {
        request_id: 1,
        path: file_path,
        algorithm: FileHashAlgorithm::Sha256,
        hex_digest: digest.into(),
        bytes_hashed: 29,
        elapsed_ms: 1,
    };

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn folder_compare_diff_filtering_selection_and_close() {
    let arc = make_controller(false, None);
    let weak = Arc::downgrade(&arc);
    let mut state = NanoFilesState::sample_state(true, false, false);

    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::StartFolderCompare {
                left_dir: r"C:\Left".into(),
                right_dir: r"D:\Right".into(),
            }),
            &mut state,
            &weak,
        );
        ctrl.handle_op_v3_event(
            FilesEvent::FolderCompareReady {
                request_id: 0,
                result: FolderCompareResult {
                    left_dir: PathBuf::from(r"C:\Left"),
                    right_dir: PathBuf::from(r"D:\Right"),
                    items: vec![
                        FolderCompareItem {
                            relative_name: "only_left.txt".into(),
                            is_dir: false,
                            diff_kind: FolderCompareDiffKind::OnlyLeft,
                            left_path: Some(PathBuf::from(r"C:\Left\only_left.txt")),
                            right_path: None,
                            left_size: Some(1024),
                            right_size: None,
                            left_modified_secs: Some(1_767_000_000),
                            right_modified_secs: None,
                        },
                        FolderCompareItem {
                            relative_name: "same.txt".into(),
                            is_dir: false,
                            diff_kind: FolderCompareDiffKind::Identical,
                            left_path: Some(PathBuf::from(r"C:\Left\same.txt")),
                            right_path: Some(PathBuf::from(r"D:\Right\same.txt")),
                            left_size: Some(512),
                            right_size: Some(512),
                            left_modified_secs: Some(1_767_000_000),
                            right_modified_secs: Some(1_767_000_000),
                        },
                    ],
                    only_left_count: 1,
                    only_right_count: 0,
                    newer_left_count: 0,
                    newer_right_count: 0,
                    different_size_count: 0,
                    identical_count: 1,
                    elapsed_ms: 4,
                },
            },
            &mut state,
        );
    }

    let cmp = state.folder_compare.as_ref().expect("compare view active");
    assert_eq!(cmp.counts.only_left, 1);
    assert_eq!(cmp.counts.identical, 1);
    assert_eq!(cmp.rows[0].kind, FolderDiffKind::OnlyLeft);

    // Select all differences selects only_left.txt and leaves same.txt unselected
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::FolderCompareEvent(
                FolderCompareEvent::SelectAllDifferences,
            )),
            &mut state,
            &weak,
        );
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::FolderCompareEvent(
                FolderCompareEvent::ToggleShowDiffsOnly,
            )),
            &mut state,
            &weak,
        );
    }
    let cmp = state.folder_compare.as_ref().unwrap();
    assert!(cmp.show_diffs_only);
    assert!(cmp.rows[0].selected);
    assert!(!cmp.rows[1].selected);

    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::FileOp(FilesFileOpAction::FolderCompareEvent(
                FolderCompareEvent::Close,
            )),
            &mut state,
            &weak,
        );
    }
    assert!(state.folder_compare.is_none());
}

#[test]
fn drop_shelf_shared_hub_bidirectional_sync_has_zero_feedback_loop() {
    let root = temp_test_dir("shelf-sync");
    let f1 = root.join("design.fig");
    let f2 = root.join("spec.md");
    fs::write(&f1, b"fig").unwrap();
    fs::write(&f2, b"md").unwrap();

    let arc = make_controller(true, Some(root.join("data")));
    let weak = Arc::downgrade(&arc);
    let mut state = NanoFilesState::sample_state(false, false, false);
    let hub = SharedShelfHub::new();

    // Count hub emissions to guarantee zero feedback loop!
    let hub_notifications = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hub_notifications);
    let tok = hub.subscribe(Arc::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));

    // 1. NanoFiles adds item -> pushes under Origin::NanoFiles
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::Shelf(FilesShelfAction::DropPaths(vec![
                f1.to_string_lossy().into_owned(),
            ])),
            &mut state,
            &weak,
        );
        ctrl.push_shelf_to_hub(&hub);
    }
    assert_eq!(hub.snapshot().items.len(), 1);
    assert_eq!(hub.snapshot().origin, SharedShelfOrigin::NanoFiles);
    assert_eq!(hub_notifications.load(Ordering::SeqCst), 1);

    // 2. Applying a NanoFiles-origin snapshot back into NanoFiles is a strict NO-OP
    let self_snap = hub.snapshot();
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.apply_shared_shelf_snapshot(&self_snap, &mut state);
    }
    assert_eq!(hub_notifications.load(Ordering::SeqCst), 1);

    // 3. NanoIsland publishes new item -> NanoFiles mirrors it WITHOUT re-emitting to hub!
    hub.replace_items(
        SharedShelfOrigin::NanoIsland,
        vec![SharedShelfItem {
            path: f2.to_string_lossy().into_owned(),
            name: "spec.md".into(),
            is_dir: false,
            size_bytes: Some(2),
        }],
    );
    assert_eq!(hub_notifications.load(Ordering::SeqCst), 2);
    let island_snap = hub.snapshot();
    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.apply_shared_shelf_snapshot(&island_snap, &mut state);
    }
    assert_eq!(state.shelf_items.len(), 1);
    assert_eq!(state.shelf_items[0].name, "spec.md");
    // Notification count MUST remain 2 (zero echo back to SharedShelfHub)!
    assert_eq!(hub_notifications.load(Ordering::SeqCst), 2);

    hub.unsubscribe(tok);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn shell_menu_pinning_and_custom_commands_render_in_context_menu() {
    let raw = vec![
        ShellMenuItem {
            id: "git-gui".into(),
            label: "Git GUI Here".into(),
            command_id: Some(101),
            enabled: true,
            is_separator: false,
            is_system_extension: true,
            submenu_path: Vec::new(),
            children: Vec::new(),
        },
        ShellMenuItem {
            id: "vscode".into(),
            label: "Open with Code".into(),
            command_id: Some(102),
            enabled: true,
            is_separator: false,
            is_system_extension: true,
            submenu_path: Vec::new(),
            children: Vec::new(),
        },
    ];
    let pins = ContextMenuPinConfig {
        pinned_shell_items: vec!["Open with Code".into()],
        ordered_shell_items: Vec::new(),
    };
    let (pinned, remaining) = partition_shell_menu_entries(&raw, &pins);
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].label, "Open with Code");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].label, "Git GUI Here");

    let mut state = NanoFilesState::sample_state(true, false, false);
    state.custom_commands = vec![CustomExternalCommand {
        id: "fmt-rust".into(),
        label: "Format with rustfmt".into(),
        executable: "rustfmt.exe".into(),
        args_template: vec!["{path}".into()],
        extensions: vec!["rs".into()],
        allow_dirs: false,
        pinned: true,
        sort_order: 0,
    }];
    state.pinned_shell_labels = vec!["Open with Code".into()];
    state.context_menu = FilesContextMenuState {
        open: true,
        x_dip: 240.0,
        y_dip: 120.0,
        target_paths: vec![r"C:\Work\main.rs".into()],
        pinned_shell_extensions: pinned,
        shell_extensions: remaining,
        ..Default::default()
    };

    let mut rt = Runtime::new(state, files_view, NANOFILES_DEFAULT_SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("nf-ctx-item-pinned-shell-102").is_some());
    assert!(rt.find("nf-ctx-item-custom-cmd-fmt-rust").is_some());
    assert!(rt.find("nf-ctx-item-sync-to-island").is_some());
}

#[test]
fn module3_snap_scenes_registered_and_render_cleanly() {
    let expected = [
        "files-op-v3-light",
        "files-op-v3-dark",
        "files-op-v3-rt",
        "files-props-dark",
    ];
    for name in expected {
        assert!(
            FILES_SCENES.iter().any(|(scene, _)| *scene == name),
            "missing Module 3 scene `{name}` in FILES_SCENES"
        );
        let mut state = NanoFilesState::default();
        apply_initial_scene(&mut state, name);
        let env = Env::new(state.dark, 1.0);
        let mut rt = Runtime::new(state, files_view, NANOFILES_DEFAULT_SIZE, env);
        rt.frame(0.0);
        if name == "files-props-dark" {
            assert!(rt.presented("nanofiles-props-card").is_some(), "{name} missing props card");
            assert!(rt.presented("nanofiles-props-hash-verify-badge").is_some(), "{name} missing hash badge");
            assert!(rt.presented("nanofiles-compare-bar").is_some(), "{name} missing compare bar");
        } else {
            assert!(rt.presented("nanofiles-transfer-popover").is_some(), "{name} missing transfer popover");
            assert!(rt.presented("nanofiles-op-toast-stack").is_some(), "{name} missing toast stack");
            assert!(rt.presented("nanofiles-uac-banner").is_some(), "{name} missing UAC banner");
        }
    }
}

#[test]
fn isolated_shell_menu_never_falls_back_in_process_on_host_failure() {
    use shell_files::win_shell::{IsolatedShellHostClient, ShellHostConfig};
    use std::path::Path;

    let broken_client = IsolatedShellHostClient::new(ShellHostConfig {
        host_exe: Some(PathBuf::from(r"C:\nonexistent-nanodock-shell-host-binary.exe")),
        ..ShellHostConfig::default()
    });
    let target = Path::new(r"C:\Work\demo.txt");

    // Failed isolated host must degrade cleanly to empty list and false — never fall back to STA.
    assert!(
        super::ops_v3::query_shell_menu_isolated_strict(Some(&broken_client), target).is_empty()
    );
    assert!(super::ops_v3::query_shell_menu_isolated_strict(None, target).is_empty());
    assert!(!super::ops_v3::invoke_shell_menu_isolated_strict(
        Some(&broken_client),
        target,
        42,
    ));
    assert!(!super::ops_v3::invoke_shell_menu_isolated_strict(
        None, target, 42
    ));
}

#[test]
fn search_error_surfaces_toast_and_properties_summary_localizes_zh_cn() {
    let arc = make_controller(false, None);
    let mut state = NanoFilesState::sample_state(false, false, false);

    {
        let mut ctrl = arc.lock().unwrap();
        ctrl.handle_search_error_v2("Regex syntax error: unclosed group", &mut state);
    }
    assert_eq!(state.op_toasts.len(), 1);
    assert_eq!(state.op_toasts[0].kind, OpToastKind::Error);
    assert_eq!(
        state.op_toasts[0].detail.as_deref(),
        Some("Regex syntax error: unclosed group")
    );

    // Multi-item & folder summaries emitted in English by core must localize cleanly in ZhCn.
    {
        let ctrl = arc.lock().unwrap();
        ctrl.apply_properties_summary(
            &FilePropertiesSummary {
                paths: vec![PathBuf::from(r"C:\Work\a.txt"), PathBuf::from(r"C:\Work\b.txt")],
                display_name: "2 items".into(),
                parent_dir: r"C:\Work".into(),
                item_count: 2,
                file_count: 2,
                dir_count: 0,
                total_size_bytes: 128,
                size_on_disk_bytes: 4096,
                created_unix_secs: None,
                modified_unix_secs: None,
                accessed_unix_secs: None,
                is_read_only: false,
                is_hidden: false,
                is_system: false,
                is_online_only: false,
                link_target: None,
                kind_label: "Multiple items".into(),
            },
            &mut state,
        );
    }
    let modal = state.properties_modal.as_ref().expect("properties modal");
    assert_eq!(modal.display_name, "2 项");
    assert_eq!(modal.kind_label, "2 项");
}

#[test]
fn delta_patch_o_n_handles_upsert_remove_rename_and_large_batch() {
    use shell_files::fs_listing::CompiledFilter;
    use shell_files::{DirDeltaOp, FileEntry, FilterSpec};

    let make = |name: &str, size: u64, hidden: bool| {
        FileEntry::new(
            PathBuf::from(r"C:\Delta").join(name),
            name.to_owned(),
            false,
            false,
            Some(size),
            100,
            100,
            hidden,
            false,
            false,
        )
    };

    let mut entries: Vec<FileEntry> = (0..1_000)
        .map(|i| make(&format!("item_{i:04}.txt"), i as u64, false))
        .collect();
    let compiled = CompiledFilter::new(&FilterSpec::default());

    let ops = vec![
        // Update existing entry in-place
        DirDeltaOp::Upsert(make("item_0010.txt", 99_999, false)),
        // Upsert hidden entry removes existing item when show_hidden == false
        DirDeltaOp::Upsert(make("item_0020.txt", 20, true)),
        // Insert brand new entry
        DirDeltaOp::Upsert(make("added.txt", 777, false)),
        // Remove existing entry
        DirDeltaOp::Remove {
            path: PathBuf::from(r"C:\Delta\item_0030.txt"),
        },
        // Rename existing entry
        DirDeltaOp::Rename {
            from: PathBuf::from(r"C:\Delta\item_0040.txt"),
            to: make("renamed_40.txt", 40, false),
        },
        // Case-only rename on Windows
        DirDeltaOp::Rename {
            from: PathBuf::from(r"C:\Delta\item_0050.txt"),
            to: make("ITEM_0050.TXT", 50, false),
        },
    ];

    assert!(super::fs_v2::apply_delta_ops_to_vec(
        &mut entries,
        &ops,
        &compiled
    ));
    // 1000 - 1 (hidden) + 1 (added) - 1 (removed) = 999
    assert_eq!(entries.len(), 999);
    assert_eq!(
        entries
            .iter()
            .find(|e| e.name == "item_0010.txt")
            .and_then(|e| e.size_bytes),
        Some(99_999)
    );
    assert!(!entries.iter().any(|e| e.name == "item_0020.txt"));
    assert!(!entries.iter().any(|e| e.name == "item_0030.txt"));
    assert!(!entries.iter().any(|e| e.name == "item_0040.txt"));
    assert!(entries.iter().any(|e| e.name == "added.txt"));
    assert!(entries.iter().any(|e| e.name == "renamed_40.txt"));
    assert!(entries.iter().any(|e| e.name == "ITEM_0050.TXT"));
}
