//! WPN fallback sender lookup (`NotificationHandler.PrimaryId`, read-only, zero body access)
//! and Windows EventLog real-time toast wakeup (`Microsoft-Windows-PushNotification-Platform/Operational`).
//!
//! Architecture compliance:
//! - Workspace single-source `wpndatabase.db` reader invariant confines direct `sqlite3_open_v2`
//!   calls to `shell-app/src/os_services/wpn/wpndb.rs`. [`lookup_toast_handler_primary_id`]
//!   delegates to a registered single-source lookup hook (installed by `shell-app`'s `wpndb`
//!   module) and falls back to `shell_win32::badges::query_action_center_toast_details`, matching
//!   strictly on `(notification_id, arrival_time)` and returning only `PrimaryId` (never body).
//! - [`WpnToastEventWake`] subscribes via Win32 `EvtSubscribe` to EventIDs
//!   `3052|3054|3055|3056|3153` and degrades gracefully (zero panics) if EventLog access is
//!   unavailable.

use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Duration;

use shell_win32::raii::OwnedHandle;
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_TIMEOUT, WAIT_OBJECT_0};
use windows::Win32::System::EventLog::{
    EVT_HANDLE, EvtClose, EvtNext, EvtSubscribe, EvtSubscribeToFutureEvents,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForSingleObject};
use windows::core::{Error, PCWSTR, w};

/// Channel monitored for Windows Push Notification toast delivery/cancel/clear events.
pub const WPN_OPERATIONAL_CHANNEL: &str =
    "Microsoft-Windows-PushNotification-Platform/Operational";

/// XPath filter matching toast delivery, dismissal, and clearing EventIDs
/// (`3052 | 3054 | 3055 | 3056 | 3153`).
pub const WPN_TOAST_EVENT_QUERY: &str =
    "*[System[(EventID=3052 or EventID=3054 or EventID=3055 or EventID=3056 or EventID=3153)]]";

/// Read-only `wpndatabase.db` lookup hook signature returning `NotificationHandler.PrimaryId`
/// for an exact `(notification_id, arrival_time)` match without reading notification body text.
pub type ToastHandlerLookupFn = fn(u32, i64) -> Option<String>;

static TOAST_HANDLER_LOOKUP: OnceLock<RwLock<Option<ToastHandlerLookupFn>>> = OnceLock::new();

fn lookup_slot() -> &'static RwLock<Option<ToastHandlerLookupFn>> {
    TOAST_HANDLER_LOOKUP.get_or_init(|| RwLock::new(None))
}

/// Registers (or clears with `None`) the single-source `wpndatabase.db` handler lookup hook
/// backed by `shell-app/src/os_services/wpn/wpndb.rs`.
pub fn register_toast_handler_lookup(lookup: Option<ToastHandlerLookupFn>) {
    let mut guard = lookup_slot().write().unwrap_or_else(|e| e.into_inner());
    *guard = lookup;
}

/// Resolves the `NotificationHandler.PrimaryId` for a toast whose WinRT `AppInfo` / AUMID is
/// missing (common for QQ NT) by matching both `notification_id` and `arrival_time`.
///
/// Strictly read-only and never returns notification message bodies.
pub fn lookup_toast_handler_primary_id(notification_id: u32, arrival_time: i64) -> Option<String> {
    if notification_id == 0 || arrival_time == 0 {
        return None;
    }

    let hook = *lookup_slot().read().unwrap_or_else(|e| e.into_inner());
    if let Some(reader) = hook {
        return reader(notification_id, arrival_time)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
    }

    // Fallback to `shell_win32::badges` hook (which itself routes through `wpndb.rs` once
    // `install_badges_db_hooks()` has run), reading strictly `app_id` (PrimaryId) and discarding
    // title/body fields.
    shell_win32::badges::query_action_center_toast_details(200)
        .into_iter()
        .find(|row| row.id == notification_id && row.arrival_time == arrival_time)
        .map(|row| row.app_id.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Real-time Windows EventLog wakeup watcher for WPN toast lifecycle events
/// (`EventID=3052|3054|3055|3056|3153`).
///
/// If EventLog subscription fails (e.g. restricted permissions or disabled operational log),
/// this watcher degrades safely to a dormant no-op state without panicking.
pub struct WpnToastEventWake {
    subscription: Option<EVT_HANDLE>,
    ready_event: Option<OwnedHandle>,
    drain_lock: Mutex<()>,
}

// Win32 Event (`HANDLE`) and EventLog subscription (`EVT_HANDLE`) are kernel handles safe to
// wait on / signal across threads; draining is serialized via `drain_lock`.
unsafe impl Send for WpnToastEventWake {}
unsafe impl Sync for WpnToastEventWake {}

impl Default for WpnToastEventWake {
    fn default() -> Self {
        Self::new()
    }
}

impl WpnToastEventWake {
    /// Creates a real-time WPN EventLog wakeup watcher; degrades safely if subscription fails.
    pub fn new() -> Self {
        Self::try_subscribe().unwrap_or_else(Self::degraded)
    }

    /// Creates a dormant (degraded) watcher without opening an EventLog subscription.
    pub fn degraded() -> Self {
        Self {
            subscription: None,
            ready_event: None,
            drain_lock: Mutex::new(()),
        }
    }

    /// Attempts to subscribe to `Microsoft-Windows-PushNotification-Platform/Operational`
    /// for future toast events (`3052|3054|3055|3056|3153`).
    pub fn try_subscribe() -> Option<Self> {
        let raw_event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?;
        let ready_event = OwnedHandle::from_raw(raw_event)?;

        let channel = w!("Microsoft-Windows-PushNotification-Platform/Operational");
        let query = w!(
            "*[System[(EventID=3052 or EventID=3054 or EventID=3055 or EventID=3056 or EventID=3153)]]"
        );

        let sub = unsafe {
            EvtSubscribe(
                None,
                Some(ready_event.0),
                channel,
                query,
                None,
                None,
                None,
                EvtSubscribeToFutureEvents.0,
            )
        }
        .ok()?;

        if sub.is_invalid() || sub.0 == 0 {
            return None;
        }

        let wake = Self {
            subscription: Some(sub),
            ready_event: Some(ready_event),
            drain_lock: Mutex::new(()),
        };
        // EvtNext must drain until ERROR_NO_MORE_ITEMS so Windows arms the signal event for
        // subsequent future arrivals.
        if wake.drain_events().is_err() {
            return None;
        }
        Some(wake)
    }

    /// Returns `true` when the live Windows EventLog subscription is active.
    pub fn is_active(&self) -> bool {
        self.subscription.is_some() && self.ready_event.is_some()
    }

    /// Manually signals the internal event handle (useful to interrupt [`Self::wait_timeout`]
    /// during clean shutdown).
    pub fn signal_wake(&self) {
        if let Some(ev) = self.ready_event.as_ref() {
            unsafe {
                let _ = SetEvent(ev.0);
            }
        }
    }

    /// Non-blocking check returning `true` if one or more WPN toast events arrived since the
    /// last check, draining the EventLog subscription queue to re-arm notifications.
    pub fn take_signaled(&self) -> bool {
        let Some(ev) = self.ready_event.as_ref() else {
            return false;
        };
        let signaled = unsafe { WaitForSingleObject(ev.0, 0) } == WAIT_OBJECT_0;
        if !signaled {
            return false;
        }
        self.drain_events().unwrap_or(false)
    }

    /// Blocks up to `timeout` waiting for a WPN toast event arrival (or manual wake).
    ///
    /// Returns `true` if WPN events were observed, `false` on timeout or degraded mode.
    /// In degraded mode, sleeps for `timeout` so caller loops never busy-spin.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let Some(ev) = self.ready_event.as_ref() else {
            if !timeout.is_zero() {
                std::thread::sleep(timeout);
            }
            return false;
        };
        let wait_ms = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        let res = unsafe { WaitForSingleObject(ev.0, wait_ms) };
        if res != WAIT_OBJECT_0 {
            return false;
        }
        self.drain_events().unwrap_or(false)
    }

    fn drain_events(&self) -> Result<bool, Error> {
        let _guard = self.drain_lock.lock().unwrap_or_else(|e| e.into_inner());
        let (Some(sub), Some(ev)) = (self.subscription, self.ready_event.as_ref()) else {
            return Ok(false);
        };
        // Reset before draining so events arriving during EvtNext re-signal the handle.
        unsafe {
            ResetEvent(ev.0)?;
        }
        let mut changed = false;
        for _ in 0..4 {
            let mut events = [0isize; 16];
            let mut returned = 0u32;
            let res = unsafe { EvtNext(sub, &mut events, 0, 0, &mut returned) };
            if let Err(err) = res {
                let code = err.code();
                if code == ERROR_NO_MORE_ITEMS.to_hresult() || code == ERROR_TIMEOUT.to_hresult() {
                    return Ok(changed);
                }
                return Err(err);
            }
            let count = (returned as usize).min(events.len());
            for &raw_evt in &events[..count] {
                if raw_evt != 0 {
                    unsafe {
                        let _ = EvtClose(EVT_HANDLE(raw_evt));
                    }
                }
            }
            changed |= count > 0;
            if count == 0 {
                return Ok(changed);
            }
        }
        // Bounded per-call drain: re-signal if additional backlog events remain.
        unsafe {
            let _ = SetEvent(ev.0);
        }
        Ok(changed)
    }
}

impl Drop for WpnToastEventWake {
    fn drop(&mut self) {
        // Always close the EventLog subscription BEFORE dropping `ready_event` so Windows never
        // signals a closed event handle.
        if let Some(sub) = self.subscription.take()
            && !sub.is_invalid()
            && sub.0 != 0
        {
            unsafe {
                let _ = EvtClose(sub);
            }
        }
        self.ready_event.take();
    }
}
