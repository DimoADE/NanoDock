//! Live Task Manager takeover runtime controller (`MonitorWakeListener` + `CtrlShiftEscHook`)
//! and Argus-style status badge projection for NanoMonitor v2.

use std::sync::{Arc, Mutex};

use shell_ui::monitor::TakeoverBadgeStatus;
use shell_win32::{
    CtrlShiftEscHook, MonitorWakeListener, TaskMgrTakeoverStatus, log_info, log_warn,
    query_taskmgr_ifeo_status,
};

use crate::state::ShellRuntime;

use super::host::resolve_monitor_service;

/// Owns the live single-instance `--open-monitor` wake listener and reversible
/// `Ctrl+Shift+Esc` `WH_KEYBOARD_LL` fallback hook.
pub(super) struct MonitorTakeoverController {
    wake_listener: Mutex<Option<MonitorWakeListener>>,
    hotkey_hook: Mutex<Option<CtrlShiftEscHook>>,
}

impl MonitorTakeoverController {
    pub(super) fn new() -> Self {
        Self {
            wake_listener: Mutex::new(None),
            hotkey_hook: Mutex::new(None),
        }
    }

    /// Starts the `Local\NanoDock_OpenMonitor_v1` named-event wake listener once.
    pub(super) fn ensure_wake_listener(&self, runtime: &Arc<ShellRuntime>) {
        if runtime.is_headless {
            return;
        }
        let mut slot = self.wake_listener.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return;
        }
        let rt_weak = Arc::downgrade(runtime);
        match MonitorWakeListener::start(move || {
            if let Some(rt) = rt_weak.upgrade() {
                log_info("nanomonitor wake event received; focusing monitor window");
                rt.open_monitor_window(None);
            }
        }) {
            Ok(listener) => *slot = Some(listener),
            Err(err) => log_warn(format!("MonitorWakeListener::start failed: {err}")),
        }
    }

    /// Enables or disables the non-admin `Ctrl+Shift+Esc` low-level keyboard hook.
    pub(super) fn sync_ctrl_shift_esc_hook(&self, runtime: &Arc<ShellRuntime>, enabled: bool) {
        if runtime.is_headless {
            return;
        }
        let mut slot = self.hotkey_hook.lock().unwrap_or_else(|e| e.into_inner());
        if !enabled {
            *slot = None;
            return;
        }
        if slot.is_some() {
            return;
        }
        let rt_weak = Arc::downgrade(runtime);
        match CtrlShiftEscHook::start(move || {
            if let Some(rt) = rt_weak.upgrade() {
                rt.open_monitor_window(None);
            }
        }) {
            Ok(hook) => *slot = Some(hook),
            Err(err) => log_warn(format!("CtrlShiftEscHook::start failed: {err}")),
        }
    }

    /// Drops both the wake listener and `Ctrl+Shift+Esc` hook deterministically on teardown.
    pub(super) fn shutdown(&self) {
        *self.hotkey_hook.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.wake_listener.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Computes the UI [`TakeoverBadgeStatus`] from live HKLM IFEO state and hook toggle.
pub(crate) fn compute_takeover_badge(
    ifeo: &TaskMgrTakeoverStatus,
    hook_enabled: bool,
) -> TakeoverBadgeStatus {
    match ifeo {
        TaskMgrTakeoverStatus::ActiveOurs => TakeoverBadgeStatus::FullIfeo,
        TaskMgrTakeoverStatus::TakenByOther(other) => {
            TakeoverBadgeStatus::TakenByOther(other.clone())
        }
        TaskMgrTakeoverStatus::Inactive => {
            if hook_enabled {
                TakeoverBadgeStatus::HotkeyOnly
            } else {
                TakeoverBadgeStatus::Inactive
            }
        }
    }
}

/// Queries live IFEO status and computes `(ifeo_active, badge_status)`.
pub(crate) fn query_live_takeover_state(hook_enabled: bool) -> (bool, TakeoverBadgeStatus) {
    let ifeo = query_taskmgr_ifeo_status();
    let ifeo_active = matches!(ifeo, TaskMgrTakeoverStatus::ActiveOurs);
    let badge = compute_takeover_badge(&ifeo, hook_enabled);
    (ifeo_active, badge)
}

/// Starts live `--open-monitor` wake listener, syncs `Ctrl+Shift+Esc` hook, and auto-opens
/// NanoMonitor if the shell was cold-launched with `--open-monitor`.
pub fn start_live_takeover_and_auto_open(runtime: &Arc<ShellRuntime>) {
    if runtime.is_headless {
        return;
    }
    let Some(svc) = resolve_monitor_service(runtime) else {
        return;
    };
    svc.start_live_takeover(runtime);
    super::authorization::load(runtime);
    if svc.take_open_on_start() {
        runtime.open_monitor_window(None);
    }
}
