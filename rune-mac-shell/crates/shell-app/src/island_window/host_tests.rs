//! Regression tests for NanoIsland host thread-safety and lock-free background hook dispatch.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use shell_ui::island::{IslandHudKind, NanoIslandState};

use super::controller::NanoIslandController;
use super::host::wire_island_callbacks_and_hooks;
use super::tests::build_test_runtime;

#[test]
fn push_hud_and_background_hooks_never_block_on_controller_mutex() {
    let rt = build_test_runtime();
    let _ = rt.commit_settings(|cfg| {
        cfg.preferences.island.enabled = true;
        cfg.preferences.island.show_system_hud = true;
    });
    let ctrl_arc = Arc::new(Mutex::new(NanoIslandController::new(true)));
    let app = rune::App::new(rune::AppSpec::new(
        "test-hud-nonblocking",
        (420.0, 240.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let handle = app.handle();
    wire_island_callbacks_and_hooks(true, &rt, &handle, &ctrl_arc);

    // Enable island HUD visibility and hold the controller mutex on the current thread to simulate
    // the UI thread concurrently executing an island callback/reposition.
    let held_guard = {
        let mut guard = ctrl_arc.lock().expect("lock controller");
        let prefs = rt.island_preferences();
        guard.set_test_prefs(prefs);
        guard
    };

    // Background audio/device/telemetry threads MUST return immediately without acquiring
    // `Mutex<NanoIslandController>` (preventing AB-BA deadlocks with cross-thread `SetWindowPos`).
    let rt_bg = Arc::clone(&rt);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let handled = rt_bg.push_island_hud(
            IslandHudKind::Volume,
            "Volume".to_owned(),
            "75%".to_owned(),
            Some(0.75),
        );
        rt_bg.push_island_lyric(Some("Line 1".to_owned()));
        rt_bg.push_island_network(128.0, 64.0);
        rt_bg.sync_island_widget_trees();
        let _ = tx.send(handled);
    });
    let handled = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("background island hooks deadlocked waiting for controller mutex");
    assert!(handled);

    drop(held_guard);
    rt.shutdown_nano_island();
}
