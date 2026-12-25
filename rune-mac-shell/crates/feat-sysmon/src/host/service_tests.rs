use std::sync::{Arc, mpsc};
use std::time::Duration;

use nano_config::NanoMonitorPreferences;
use rune::{App, AppSpec};
use shell_sysmon::ProcessRow;

use crate::ui::{MonitorTab, NanoMonitorState, SIZE, view};

use super::MonitorService;
use super::super::service_worker::{
    TELEMETRY_IDLE_EXIT_TIMEOUT, WorkerExitGuard, wait_until_active_or_shutdown,
};

#[test]
fn closing_one_monitor_keeps_the_remaining_windows_probes_alive() {
    let service = MonitorService::new(NanoMonitorPreferences::default(), true, false);
    let window = || App::new(AppSpec::new("monitor", SIZE, NanoMonitorState::default, view));
    let first = window();
    let second = window();
    service.opened("first", 1, first.handle(), MonitorTab::Ports);
    service.opened("second", 2, second.handle(), MonitorTab::Cpu);
    service.set_active_tab("second", MonitorTab::Disk);
    *service.latest_processes.write().unwrap() = vec![ProcessRow {
        pid: 777,
        name: "demo.exe".into(),
        ..ProcessRow::default()
    }];
    let tick =
        wait_until_active_or_shutdown(&service.control, 1, TELEMETRY_IDLE_EXIT_TIMEOUT).unwrap();
    assert!(tick.include_ports && tick.include_disk_health);
    service.closed("second", 2);
    assert!(service.is_window_open());
    assert!(!service.latest_processes.read().unwrap().is_empty());
    let tick =
        wait_until_active_or_shutdown(&service.control, 1, TELEMETRY_IDLE_EXIT_TIMEOUT).unwrap();
    assert!(tick.include_ports && !tick.include_disk_health);
    service.closed("first", 1);
    assert!(!service.is_window_open());
    assert!(service.latest_processes.read().unwrap().is_empty());
}

#[test]
fn telemetry_idle_exit_clears_worker_generation_and_wakes_on_reopen_or_governor() {
    let service = MonitorService::new(NanoMonitorPreferences::default(), true, false);

    // 1. Closed window + disabled Governor: idle timeout exits cleanly and clears active_worker_gen.
    {
        let mut ctrl = service.control.0.lock().unwrap();
        ctrl.active_worker_gen = Some(1);
    }
    let res = wait_until_active_or_shutdown(&service.control, 1, Duration::from_millis(30));
    assert!(res.is_none());
    assert_eq!(service.control.0.lock().unwrap().active_worker_gen, None);

    // 2. Reopening the window before the idle timeout wakes immediately without exiting.
    {
        let mut ctrl = service.control.0.lock().unwrap();
        ctrl.active_worker_gen = Some(2);
    }
    let (tx, rx) = mpsc::channel();
    let ctrl_clone = Arc::clone(&service.control);
    let _waiter = std::thread::spawn(move || {
        let _ = tx.send(wait_until_active_or_shutdown(
            &ctrl_clone,
            2,
            Duration::from_secs(2),
        ));
    });
    std::thread::sleep(Duration::from_millis(20));
    service.set_window_open(true);
    let woken = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("waiter thread must wake promptly");
    assert!(woken.is_some());
    assert_eq!(service.control.0.lock().unwrap().active_worker_gen, Some(2));

    // 3. Enabling Resource Governor while window is closed wakes immediately.
    service.set_window_open(false);
    let (tx_gov, rx_gov) = mpsc::channel();
    let ctrl_clone = Arc::clone(&service.control);
    let _waiter_gov = std::thread::spawn(move || {
        let _ = tx_gov.send(wait_until_active_or_shutdown(
            &ctrl_clone,
            2,
            Duration::from_secs(2),
        ));
    });
    std::thread::sleep(Duration::from_millis(20));
    let gov_prefs = NanoMonitorPreferences {
        governor_enabled: true,
        ..NanoMonitorPreferences::default()
    };
    service.apply_preferences(&gov_prefs);
    let woken_gov = rx_gov
        .recv_timeout(Duration::from_secs(2))
        .expect("governor waiter thread must wake promptly");
    assert!(woken_gov.is_some_and(|t| t.prefs.governor_enabled));

    // 4. A stale WorkerExitGuard from gen 1 must never clear a newer gen 2 slot.
    {
        let _stale_guard = WorkerExitGuard {
            control: Arc::clone(&service.control),
            worker_gen: 1,
        };
    }
    assert_eq!(service.control.0.lock().unwrap().active_worker_gen, Some(2));

    // 5. Dropping the matching WorkerExitGuard clears the slot so a future open can respawn.
    {
        let _live_guard = WorkerExitGuard {
            control: Arc::clone(&service.control),
            worker_gen: 2,
        };
    }
    assert_eq!(service.control.0.lock().unwrap().active_worker_gen, None);
}
