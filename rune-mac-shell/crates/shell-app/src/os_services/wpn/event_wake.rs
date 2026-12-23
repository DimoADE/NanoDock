//! Real-time WPN EventLog toast wakeup guard backed by `shell_island_sense::WpnToastEventWake`
//! (`EvtSubscribe` on `Microsoft-Windows-PushNotification-Platform/Operational`).
//!
//! Zero-overhead when EventLog subscription is unavailable (degrades cleanly with 0 threads).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use shell_island_sense::WpnToastEventWake;

const EVENT_WAKE_WAIT_SLICE: Duration = Duration::from_secs(60);
const EVENT_WAKE_DEBOUNCE: Duration = Duration::from_millis(60);

/// RAII handle owning a zero-idle-CPU EventLog wakeup thread that fires `on_toast_event`
/// whenever Windows Push Notification Platform logs a toast arrival/update/cancel event.
pub struct WpnEventWakeGuard {
    stopped: Arc<AtomicBool>,
    wake: Arc<WpnToastEventWake>,
    join_handle: Option<JoinHandle<()>>,
}

impl WpnEventWakeGuard {
    /// Subscribes to `Microsoft-Windows-PushNotification-Platform/Operational` via
    /// `EvtSubscribe`. Returns `None` without spawning any thread if the EventLog channel is
    /// disabled or restricted.
    pub fn try_start(on_toast_event: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let wake = Arc::new(WpnToastEventWake::try_subscribe()?);
        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_bg = Arc::clone(&stopped);
        let wake_bg = Arc::clone(&wake);
        let join_handle = thread::Builder::new()
            .name("wpn-evt-wake".into())
            .spawn(move || {
                while !stopped_bg.load(Ordering::Acquire) {
                    if wake_bg.wait_timeout(EVENT_WAKE_WAIT_SLICE)
                        && !stopped_bg.load(Ordering::Acquire)
                    {
                        // Brief coalesce so rapid multi-event toast writes trigger one refresh.
                        thread::sleep(EVENT_WAKE_DEBOUNCE);
                        let _ = wake_bg.take_signaled();
                        if !stopped_bg.load(Ordering::Acquire) {
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                                &on_toast_event,
                            ));
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            stopped,
            wake,
            join_handle: Some(join_handle),
        })
    }

    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.wake.signal_wake();
        if let Some(join_handle) = self.join_handle.take() {
            let _ = join_handle.join();
        }
    }
}

impl Drop for WpnEventWakeGuard {
    fn drop(&mut self) {
        self.stop_inner();
    }
}
