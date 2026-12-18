//! Single-instance fast wake protocol for NanoMonitor (`Local\NanoDock_OpenMonitor_v1`).

use std::ffi::c_void;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, ResetEvent, SetEvent,
    WaitForMultipleObjects,
};
use windows::core::{HSTRING, PCWSTR};

use crate::raii::OwnedHandle;
use crate::{Result, ShellWin32Error};

/// Session-local Win32 Named Event used by `--open-monitor` to wake a running NanoDock instance.
pub const MONITOR_WAKE_EVENT_NAME: &str = r"Local\NanoDock_OpenMonitor_v1";

pub(super) fn signal_named_event(event_name: &str) -> bool {
    let wide = HSTRING::from(event_name);
    unsafe {
        if let Ok(raw) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(wide.as_ptr()))
            && let Some(handle) = OwnedHandle::from_raw(raw)
        {
            return SetEvent(handle.0).is_ok();
        }
    }
    false
}

/// Signals an already-running NanoDock instance via `Local\NanoDock_OpenMonitor_v1` to open or
/// focus NanoMonitor immediately. Returns `true` if a live listener event was found and signaled.
pub fn signal_open_monitor_in_running_instance() -> bool {
    signal_named_event(MONITOR_WAKE_EVENT_NAME)
}

/// Background zero-polling listener waiting on `Local\NanoDock_OpenMonitor_v1` and invoking
/// `on_wake` each time another `--open-monitor` invocation signals the running instance.
pub struct MonitorWakeListener {
    stop_event: isize,
    join_handle: Option<JoinHandle<()>>,
}

impl MonitorWakeListener {
    /// Starts the daemon listener on [`MONITOR_WAKE_EVENT_NAME`].
    pub fn start<F>(on_wake: F) -> Result<Self>
    where
        F: Fn() + Send + 'static,
    {
        Self::start_with_event_name(MONITOR_WAKE_EVENT_NAME, on_wake)
    }

    pub(super) fn start_with_event_name<F>(event_name: &str, on_wake: F) -> Result<Self>
    where
        F: Fn() + Send + 'static,
    {
        let wide = HSTRING::from(event_name);
        let wake_raw_handle = unsafe {
            CreateEventW(None, false, false, PCWSTR(wide.as_ptr()))
                .map_err(|e| ShellWin32Error::win32("CreateEventW(MonitorWakeEvent)", e))?
        };
        let wake_guard = OwnedHandle::from_raw(wake_raw_handle).ok_or_else(|| {
            ShellWin32Error::InvalidState("CreateEventW(MonitorWakeEvent) returned null".into())
        })?;
        let _ = unsafe { ResetEvent(wake_guard.0) };

        let stop_raw_handle = unsafe {
            CreateEventW(None, true, false, None)
                .map_err(|e| ShellWin32Error::win32("CreateEventW(MonitorWakeStop)", e))?
        };
        let stop_guard = OwnedHandle::from_raw(stop_raw_handle).ok_or_else(|| {
            ShellWin32Error::InvalidState("CreateEventW(MonitorWakeStop) returned null".into())
        })?;

        let wake_raw = wake_guard.0.0 as isize;
        let stop_raw = stop_guard.0.0 as isize;

        let join_handle = thread::Builder::new()
            .name("nanodock-monitor-wake".to_string())
            .spawn(move || {
                let wake_h = HANDLE(wake_raw as *mut c_void);
                let _wake_owned = OwnedHandle::from_raw(wake_h);
                let stop_h = HANDLE(stop_raw as *mut c_void);
                let handles = [wake_h, stop_h];
                loop {
                    let wait_res = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                    if wait_res == WAIT_OBJECT_0 {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&on_wake));
                    } else {
                        break;
                    }
                }
            })
            .map_err(|e| ShellWin32Error::InvalidState(format!("spawn monitor wake thread: {e}")))?;

        // Worker thread now owns `wake_guard`; `Self::drop` owns `stop_guard`.
        let _ = wake_guard.into_raw();
        let _ = stop_guard.into_raw();

        Ok(Self {
            stop_event: stop_raw,
            join_handle: Some(join_handle),
        })
    }
}

impl Drop for MonitorWakeListener {
    fn drop(&mut self) {
        if self.stop_event != 0 {
            let stop_h = HANDLE(self.stop_event as *mut c_void);
            let _stop_owned = OwnedHandle::from_raw(stop_h);
            unsafe {
                let _ = SetEvent(stop_h);
            }
            if let Some(handle) = self.join_handle.take() {
                let _ = handle.join();
            }
            self.stop_event = 0;
        }
    }
}
