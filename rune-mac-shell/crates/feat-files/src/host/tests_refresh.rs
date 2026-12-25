//! Live directory watcher auto-refresh and explicit F5 refresh regression test.

use std::sync::Arc;

use crate::ui::{FilesAction, FilesNavAction, NanoFilesState};

use super::make_test_controller;

#[test]
fn files_auto_refresh_on_create_modify_and_explicit_f5_refresh() {
    let dir = std::env::temp_dir().join(format!(
        "nf-live-refresh-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let existing = dir.join("alpha.txt");
    std::fs::write(&existing, b"v1").unwrap();

    let ctrl_arc = make_test_controller(false);
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::default();
    ctrl_arc.lock().unwrap().open_window(&weak, Some(dir.clone()));

    let wait_until = |desc: &str,
                      mut pred: Box<dyn FnMut(&NanoFilesState) -> bool>,
                      state: &mut NanoFilesState| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            {
                let mut ctrl = ctrl_arc.lock().unwrap();
                ctrl.drain_engine_events(state, &weak);
                if state.active_tab().is_none() {
                    ctrl.build_ui_sync_snapshot().apply_to(state);
                }
            }
            if pred(state) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {desc}; entries={:?}",
                state
                    .active_tab()
                    .map(|t| t.entries.iter().map(|e| (&e.name, &e.size_label)).collect::<Vec<_>>())
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };

    wait_until(
        "initial alpha.txt listing",
        Box::new(|st| {
            st.active_tab().is_some_and(|t| {
                !t.loading
                    && t.entries
                        .iter()
                        .any(|e| e.name == "alpha.txt" && e.size_label == "2 B")
            })
        }),
        &mut state,
    );

    // 1. Adding a new file must auto-refresh via directory watcher.
    std::fs::write(dir.join("beta.md"), b"# hello").unwrap();
    wait_until(
        "auto-refresh after creating beta.md",
        Box::new(|st| {
            st.active_tab()
                .is_some_and(|t| t.entries.iter().any(|e| e.name == "beta.md"))
        }),
        &mut state,
    );

    // 2. Modifying an existing file in-place must auto-refresh its size immediately.
    std::fs::write(&existing, b"updated-content-payload").unwrap();
    wait_until(
        "auto-refresh after modifying alpha.txt",
        Box::new(|st| {
            st.active_tab()
                .is_some_and(|t| t.entries.iter().any(|e| e.name == "alpha.txt" && e.size_label == "23 B"))
        }),
        &mut state,
    );

    // 3. Explicit Refresh action (F5 / toolbar Refresh button) forces a fresh listing & rewatch.
    std::fs::write(dir.join("gamma.json"), b"{}").unwrap();
    ctrl_arc
        .lock()
        .unwrap()
        .handle_action(FilesAction::Nav(FilesNavAction::Refresh(0)), &mut state, &weak);
    wait_until(
        "explicit F5 refresh listing gamma.json",
        Box::new(|st| {
            st.active_tab()
                .is_some_and(|t| !t.loading && t.entries.iter().any(|e| e.name == "gamma.json"))
        }),
        &mut state,
    );

    ctrl_arc.lock().unwrap().on_window_closed();
    let _ = std::fs::remove_dir_all(&dir);
}
