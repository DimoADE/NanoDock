//! Single-flight throttled/debounced desktop shortcut synchronizer for `preferences.sync_desktop`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use shell_win32::{PinStore, log_warn};

use crate::state::ShellRuntime;

const DESKTOP_SYNC_MIN_INTERVAL: Duration = Duration::from_secs(1);

/// Single-flight throttled/debounced dispatcher that imports newly created desktop
/// shortcuts into `PinStore` on `SHChangeNotifyRegister` shell-change callbacks when
/// `preferences.sync_desktop` is enabled (0 Hz when idle, >= 1 s between scans).
pub(crate) struct DesktopSyncScheduler {
    pending: AtomicBool,
    running: AtomicBool,
    last_run: Mutex<Option<Instant>>,
}

impl DesktopSyncScheduler {
    pub(crate) fn new() -> Self {
        Self {
            pending: AtomicBool::new(false),
            running: AtomicBool::new(false),
            last_run: Mutex::new(None),
        }
    }

    fn is_enabled(rt: &ShellRuntime) -> bool {
        rt.stores.settings_store
            .lock()
            .map(|s| s.settings().preferences.dock_source == 1)
            .unwrap_or(false)
    }

    pub(crate) fn trigger(self: &Arc<Self>, rt: &Arc<ShellRuntime>, stop: &Arc<AtomicBool>) {
        if stop.load(Ordering::Acquire) || !Self::is_enabled(rt) {
            return;
        }
        self.pending.store(true, Ordering::Release);
        if self
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let scheduler = Arc::clone(self);
        let rt_bg = Arc::clone(rt);
        let stop_bg = Arc::clone(stop);
        crate::os_services::thread_pool::submit_mta(move || {
            loop {
                if stop_bg.load(Ordering::Acquire) {
                    scheduler.pending.store(false, Ordering::Release);
                    scheduler.running.store(false, Ordering::Release);
                    return;
                }
                if !scheduler.pending.swap(false, Ordering::AcqRel) {
                    scheduler.running.store(false, Ordering::Release);
                    if scheduler.pending.load(Ordering::Acquire)
                        && scheduler
                            .running
                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                    {
                        continue;
                    }
                    return;
                }
                let wait_until = {
                    let guard = scheduler
                        .last_run
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    guard.map(|prev| prev + DESKTOP_SYNC_MIN_INTERVAL)
                };
                if let Some(deadline) = wait_until {
                    while Instant::now() < deadline {
                        if stop_bg.load(Ordering::Acquire) {
                            scheduler.pending.store(false, Ordering::Release);
                            scheduler.running.store(false, Ordering::Release);
                            return;
                        }
                        let rem = deadline.saturating_duration_since(Instant::now());
                        thread::sleep(rem.min(Duration::from_millis(50)));
                    }
                }
                // Coalesce duplicate shell notifications that arrived during the throttle window.
                scheduler.pending.store(false, Ordering::Release);
                if stop_bg.load(Ordering::Acquire) || !Self::is_enabled(&rt_bg) {
                    continue;
                }
                {
                    let mut guard = scheduler
                        .last_run
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    *guard = Some(Instant::now());
                }
                let desktop_apps = PinStore::desktop_apps();
                if desktop_apps.is_empty()
                    || stop_bg.load(Ordering::Acquire)
                    || !Self::is_enabled(&rt_bg)
                {
                    continue;
                }
                let changed = {
                    let mut store = rt_bg.stores.pin_store.lock().unwrap_or_else(|e| e.into_inner());
                    match store.import_desktop_apps(desktop_apps) {
                        Ok(changed) => changed,
                        Err(err) => {
                            log_warn(format!("sync_desktop import_desktop_apps failed: {err}"));
                            false
                        }
                    }
                };
                if changed {
                    rt_bg.prune_recents_matching_pins();
                    rt_bg.sync_raw_apps_from_pins();
                    rt_bg.rebuild_and_push_dock_items();
                    rt_bg.request_tracker_refresh(true);
                }
            }
        });
    }
}
