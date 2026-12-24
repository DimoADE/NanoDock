//! Unit tests for optimistic source removal, multi-path destination highlighting & scroll,
//! skip/failure rollback, sidebar folder OLE drops, and cross-window broadcast synchronization.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rune::{App, AppSpec, Env, Runtime};
use shell_files::{BrowseLocation, ConflictPolicy, DirSnapshot, FileEntry};
use shell_ui::UiLocale;
use shell_ui::files::{
    FilesAction, FilesCustomSidebarGroup, NANOFILES_DEFAULT_SIZE, NanoFilesState, files_view,
};
use shell_win32::{DropKeyState, FilesDropEffect, FilesDropEvent, NanoFilesPreferences};

use super::controller::FilesWindowController;
use super::instances;
use super::transfer_sync::{PendingSelect, PendingSelectOutcome};

fn unique_temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nf-sync-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_controller(is_headless: bool) -> Arc<Mutex<FilesWindowController>> {
    let app = App::new(AppSpec::new(
        "NanoFiles-Sync-Test",
        NANOFILES_DEFAULT_SIZE,
        NanoFilesState::default,
        files_view,
    ));
    let ctrl = FilesWindowController::new(
        app.handle(),
        Weak::new(),
        NanoFilesPreferences::default(),
        UiLocale::ZhCn,
        true,
        false,
        false,
        is_headless,
    );
    let arc = Arc::new(Mutex::new(ctrl));
    arc.lock().unwrap().self_weak = Arc::downgrade(&arc);
    arc
}

fn pump_until(
    ctrl_arc: &Arc<Mutex<FilesWindowController>>,
    state: &mut NanoFilesState,
    pred: impl Fn(&NanoFilesState) -> bool,
) {
    let weak = Arc::downgrade(ctrl_arc);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        ctrl_arc
            .lock()
            .unwrap()
            .drain_engine_events(state, &weak);
        if pred(state) {
            return;
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    panic!(
        "timed out waiting for expected NanoFiles UI state; entries={:?}, selected={:?}",
        state
            .active_tab()
            .map(|t| t.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>()),
        state.active_tab().map(|t| t.selected_ids.clone()),
    );
}

#[test]
fn move_optimistically_removes_source_immediately_and_highlights_multi_paths_in_dest() {
    let root = unique_temp_root("opt-move-multi");
    let dir_a = root.join("A");
    let dir_b = root.join("B");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let file1 = dir_a.join("alpha.txt");
    let file2 = dir_a.join("beta.txt");
    let keep = dir_a.join("stay.txt");
    std::fs::write(&file1, "one").unwrap();
    std::fs::write(&file2, "two").unwrap();
    std::fs::write(&keep, "keep").unwrap();
    // Seed a colliding file in B so KeepBoth renames alpha.txt -> alpha (2).txt.
    std::fs::write(dir_b.join("alpha.txt"), "existing").unwrap();

    // Open single controller with tab 0 on A and verify cut-paste from A into B.
    let ctrl_arc = make_controller(false);
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::default();
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.open_window(&weak, Some(dir_a.clone()));
        ctrl.build_ui_sync_snapshot().apply_to(&mut state);
    }
    pump_until(&ctrl_arc, &mut state, |st| {
        st.active_tab().is_some_and(|t| !t.loading && t.entries.len() == 3)
    });

    // Cut both alpha.txt and beta.txt, then start move into B while still viewing A:
    // source items must disappear from A synchronously before the worker thread even finishes.
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.start_transfer(
            vec![file1.clone(), file2.clone()],
            dir_b.clone(),
            true,
            ConflictPolicy::KeepBoth,
            Some(&mut state),
            &weak,
        );
        let ui_names: Vec<&str> = state
            .active_tab()
            .unwrap()
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(
            ui_names,
            vec!["stay.txt"],
            "moved sources must be optimistically removed from A immediately"
        );
    }

    // Wait for move to commit on disk.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !(dir_b.join("alpha (2).txt").is_file() && dir_b.join("beta.txt").is_file()) {
        assert!(Instant::now() < deadline, "move did not complete on disk");
        std::thread::sleep(Duration::from_millis(12));
    }

    // Now test Cut in A -> Navigate to B -> Ctrl+V Paste moves and highlights BOTH moved items
    // with scroll-into-view triggered.
    let file3 = dir_a.join("gamma.txt");
    let file4 = dir_a.join("delta.txt");
    std::fs::write(&file3, "three").unwrap();
    std::fs::write(&file4, "four").unwrap();
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.copy_paths(vec![file3.clone(), file4.clone()], true, &mut state);
        ctrl.handle_action(
            FilesAction::Navigate(0, dir_b.to_string_lossy().into_owned()),
            &mut state,
            &weak,
        );
    }
    pump_until(&ctrl_arc, &mut state, |st| {
        st.active_tab()
            .is_some_and(|t| !t.loading && t.entries.iter().any(|e| e.name == "alpha (2).txt"))
    });

    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.handle_action(FilesAction::Paste(0), &mut state, &weak);
    }
    pump_until(&ctrl_arc, &mut state, |st| {
        st.active_tab().is_some_and(|t| {
            !t.loading
                && t.selected_ids.len() == 2
                && t.selected_ids
                    .iter()
                    .any(|p| p.ends_with("gamma.txt"))
                && t.selected_ids
                    .iter()
                    .any(|p| p.ends_with("delta.txt"))
        })
    });

    let tab = state.active_tab().unwrap();
    assert!(tab.focused_index.is_some(), "focused_index must point to first highlighted item");
    assert!(
        tab.pending_scroll_to.is_some(),
        "pending_scroll_to must be scheduled so B auto-scrolls to highlighted moved items"
    );
    assert!(!file3.exists() && !file4.exists());

    ctrl_arc.lock().unwrap().on_window_closed();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn skipped_move_restores_optimistically_removed_source_on_completion() {
    let root = unique_temp_root("skip-rollback");
    let dir_a = root.join("A");
    let dir_b = root.join("B");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let src = dir_a.join("conflict.txt");
    let dst = dir_b.join("conflict.txt");
    std::fs::write(&src, "source-data").unwrap();
    std::fs::write(&dst, "dest-data").unwrap();

    let ctrl_arc = make_controller(false);
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::default();
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.open_window(&weak, Some(dir_a.clone()));
        ctrl.build_ui_sync_snapshot().apply_to(&mut state);
    }
    pump_until(&ctrl_arc, &mut state, |st| {
        st.active_tab()
            .is_some_and(|t| !t.loading && t.entries.iter().any(|e| e.name == "conflict.txt"))
    });

    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.start_transfer(
            vec![src.clone()],
            dir_b.clone(),
            true,
            ConflictPolicy::Skip,
            Some(&mut state),
            &weak,
        );
        assert!(
            state.active_tab().unwrap().entries.is_empty(),
            "source is optimistically hidden while move is in flight"
        );
    }

    // Completion emits DirectoryChanged(A) even when skipped, restoring conflict.txt in A.
    pump_until(&ctrl_arc, &mut state, |st| {
        st.active_tab()
            .is_some_and(|t| !t.loading && t.entries.iter().any(|e| e.name == "conflict.txt"))
    });
    assert!(src.is_file(), "skipped source must still exist on disk");

    ctrl_arc.lock().unwrap().on_window_closed();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ole_drop_on_sidebar_custom_group_folder_transfers_while_group_header_pins() {
    let root = unique_temp_root("sidebar-ole");
    let dir_a = root.join("Source");
    let dir_b = root.join("PinnedDest");
    let extra_folder = root.join("FolderToPin");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::create_dir_all(&extra_folder).unwrap();
    let src_file = dir_a.join("dragged.txt");
    std::fs::write(&src_file, "via-sidebar").unwrap();

    let ctrl_arc = make_controller(false);
    let mut state = NanoFilesState::sample_state(false, false, false);
    state.show_drop_shelf = false;
    state.custom_sidebar_groups.push(FilesCustomSidebarGroup {
        id: "work".into(),
        title: "Work".into(),
        paths: vec![dir_b.to_string_lossy().into_owned()],
    });

    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.prefs.show_drop_shelf = false;
        ctrl.drop_bounds = state.drop_bounds.clone();
        ctrl.engine = Some(shell_files::FilesEngine::new(None).unwrap());
        ctrl.is_open = true;
        ctrl.panes[0].current_mut().unwrap().location = BrowseLocation::Local(dir_a.clone());
        ctrl.panes[0].current_mut().unwrap().raw_entries = vec![FileEntry::new(
            src_file.clone(),
            "dragged.txt".into(),
            false,
            false,
            Some(11),
            100,
            100,
            false,
            false,
            false,
        )];
    }

    let scale = 1.5_f32;
    let mut rt = Runtime::new(state, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, scale));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);

    let (item_x, item_y) = rt.find("nanofiles-sb-cg-work-0").unwrap();
    let item_px = ((item_x * scale).round() as i32, (item_y * scale).round() as i32);

    // 1. DragOver onto the custom group's concrete folder row with Shift returns OptimizedMove
    //    and records `sidebar_drop_hover_path` (not `group_hover`).
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.drop_bounds
            .set_outbound_drag(vec![src_file.clone()], false);
        let eff = ctrl.handle_ole_drop_event(FilesDropEvent::DragOver {
            client_x_px: item_px.0,
            client_y_px: item_px.1,
            keys: DropKeyState {
                shift: true,
                ..Default::default()
            },
            allowed_effects: 3,
        });
        assert_eq!(eff, FilesDropEffect::OptimizedMove);
        assert_eq!(
            ctrl.sidebar_drop_hover_path.as_deref(),
            Some(dir_b.to_string_lossy().as_ref())
        );
        assert_eq!(ctrl.group_hover, None);

        // Self-drop (dragging dir_b onto dir_b) is rejected and clears hover.
        ctrl.drop_bounds
            .set_outbound_drag(vec![dir_b.clone()], false);
        let self_eff = ctrl.handle_ole_drop_event(FilesDropEvent::DragOver {
            client_x_px: item_px.0,
            client_y_px: item_px.1,
            keys: DropKeyState {
                shift: true,
                ..Default::default()
            },
            allowed_effects: 3,
        });
        assert_eq!(self_eff, FilesDropEffect::None);
        assert_eq!(ctrl.sidebar_drop_hover_path, None);
        ctrl.drop_bounds.clear_outbound_drag();

        // Drop onto the concrete folder row moves `dragged.txt` and optimistically removes it.
        let drop_eff = ctrl.handle_ole_drop_event(FilesDropEvent::Drop {
            client_x_px: item_px.0,
            client_y_px: item_px.1,
            keys: DropKeyState {
                shift: true,
                ..Default::default()
            },
            allowed_effects: 3,
            files: vec![src_file.clone()],
        });
        assert_eq!(drop_eff, FilesDropEffect::OptimizedMove);
        assert!(
            ctrl.panes[0].current().unwrap().raw_entries.is_empty(),
            "source entry must be optimistically removed immediately on sidebar move drop"
        );
    }

    let moved_dest = dir_b.join("dragged.txt");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !moved_dest.is_file() {
        assert!(Instant::now() < deadline, "file was not moved to sidebar folder");
        std::thread::sleep(Duration::from_millis(12));
    }
    assert!(!src_file.exists());
    assert_eq!(std::fs::read_to_string(&moved_dest).unwrap(), "via-sidebar");

    // 2. Dropping a folder onto the custom group's header area still sets `group_hover`
    //    and routes to PinFolders (not a file transfer).
    let (sec_rect, _) = rt.presented("nanofiles-sec-custom-work").unwrap();
    let header_px = (
        ((sec_rect[0] + 24.0) * scale).round() as i32,
        ((sec_rect[1] + 10.0) * scale).round() as i32,
    );
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        let hover_eff = ctrl.handle_ole_drop_event(FilesDropEvent::DragOver {
            client_x_px: header_px.0,
            client_y_px: header_px.1,
            keys: DropKeyState::default(),
            allowed_effects: 3,
        });
        assert_eq!(hover_eff, FilesDropEffect::Copy);
        assert_eq!(ctrl.group_hover.as_deref(), Some("work"));
        assert_eq!(ctrl.sidebar_drop_hover_path, None);

        let drop_eff = ctrl.handle_ole_drop_event(FilesDropEvent::Drop {
            client_x_px: header_px.0,
            client_y_px: header_px.1,
            keys: DropKeyState::default(),
            allowed_effects: 3,
            files: vec![extra_folder.clone()],
        });
        assert_eq!(drop_eff, FilesDropEffect::Copy);
        assert_eq!(ctrl.group_hover, None);
    }
    // Dropping onto header must not move or copy FolderToPin into PinnedDest.
    assert!(extra_folder.is_dir());
    assert!(!dir_b.join("FolderToPin").exists());

    ctrl_arc.lock().unwrap().on_window_closed();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cross_window_sync_optimistically_removes_in_source_and_highlights_in_dest_window() {
    let root = unique_temp_root("cross-win-sync");
    let dir_a = root.join("WinA");
    let dir_b = root.join("WinB");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    let file_a = dir_a.join("report.pdf");
    let file_b_renamed = dir_b.join("report (2).pdf");
    std::fs::write(&file_a, "pdf").unwrap();
    std::fs::write(dir_b.join("report.pdf"), "old-pdf").unwrap();

    let win_a = make_controller(false);
    let win_b = make_controller(false);
    let key_a = format!("test-sync-a-{}", std::process::id());
    let key_b = format!("test-sync-b-{}", std::process::id());
    instances::register(&key_a, &win_a, win_a.lock().unwrap().handle.clone());
    instances::register(&key_b, &win_b, win_b.lock().unwrap().handle.clone());

    let mut state_a = NanoFilesState::default();
    let mut state_b = NanoFilesState::default();
    {
        let mut ca = win_a.lock().unwrap();
        ca.open_window(&Arc::downgrade(&win_a), Some(dir_a.clone()));
        ca.build_ui_sync_snapshot().apply_to(&mut state_a);
    }
    {
        let mut cb = win_b.lock().unwrap();
        cb.open_window(&Arc::downgrade(&win_b), Some(dir_b.clone()));
        cb.build_ui_sync_snapshot().apply_to(&mut state_b);
    }
    pump_until(&win_a, &mut state_a, |st| {
        st.active_tab()
            .is_some_and(|t| !t.loading && t.entries.iter().any(|e| e.name == "report.pdf"))
    });
    pump_until(&win_b, &mut state_b, |st| {
        st.active_tab()
            .is_some_and(|t| !t.loading && t.entries.iter().any(|e| e.name == "report.pdf"))
    });

    // 1. Pre-register unconfirmed pending selection in window B before transfer completes:
    //    an intermediate snapshot without `report (2).pdf` must NOT clear the pending request.
    {
        let mut cb = win_b.lock().unwrap();
        cb.on_external_pending_select(&dir_b, &[dir_b.join("report.pdf")], false, &mut state_b);
        assert!(cb.pending_select.as_ref().is_some_and(|p| !p.confirmed));

        let unconfirmed = PendingSelect::for_dir(&dir_b, vec![file_b_renamed.clone()], false);
        let outcome = cb.panes[0]
            .current_mut()
            .unwrap()
            .reconcile_selection(Some(&unconfirmed), false);
        assert_eq!(outcome, PendingSelectOutcome::Untouched);
    }

    // 2. Optimistic removal delivered to window A removes `report.pdf` from A immediately.
    {
        let mut ca = win_a.lock().unwrap();
        ca.optimistically_remove_paths(std::slice::from_ref(&file_a), &mut state_a);
        assert!(
            !state_a
                .active_tab()
                .unwrap()
                .entries
                .iter()
                .any(|e| e.name == "report.pdf"),
            "sibling source window must drop moved item immediately upon optimistic remove"
        );
    }

    // 3. Simulate disk move with KeepBoth rename (`report (2).pdf`) and DirectoryChanged arriving
    //    BEFORE confirmed TransferUpdated: confirmed selection still highlights and scrolls in place!
    std::fs::rename(&file_a, &file_b_renamed).unwrap();
    {
        let mut cb = win_b.lock().unwrap();
        let gen_id = cb.panes[0].current().unwrap().generation;
        let snap = DirSnapshot {
            generation: gen_id,
            location: BrowseLocation::Local(dir_b.clone()),
            entries: vec![
                make_entry(&dir_b.join("report.pdf"), "report.pdf"),
                make_entry(&file_b_renamed, "report (2).pdf"),
            ],
            total_count: 2,
            total_size_bytes: 0,
            truncated: false,
            is_network_path: false,
        };
        cb.apply_dir_snapshot(snap, false, &mut state_b);

        // Confirmed completion arrives with the real KeepBoth path `report (2).pdf`.
        cb.on_external_pending_select(
            &dir_b,
            std::slice::from_ref(&file_b_renamed),
            true,
            &mut state_b,
        );
    }

    let tab_b = state_b.active_tab().unwrap();
    assert_eq!(
        tab_b.selected_ids,
        vec![file_b_renamed.to_string_lossy().into_owned()],
        "confirmed KeepBoth path must be highlighted in destination window even if DirLoaded arrived first"
    );
    assert_eq!(tab_b.focused_index, Some(1));
    assert!(tab_b.pending_scroll_to.is_some());

    instances::unregister(&key_a);
    instances::unregister(&key_b);
    win_a.lock().unwrap().on_window_closed();
    win_b.lock().unwrap().on_window_closed();
    let _ = std::fs::remove_dir_all(&root);
}

fn make_entry(path: &Path, name: &str) -> FileEntry {
    FileEntry::new(
        path.to_path_buf(),
        name.into(),
        false,
        false,
        Some(42),
        200,
        200,
        false,
        false,
        false,
    )
}
