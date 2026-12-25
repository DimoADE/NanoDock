//! Live Task Manager takeover runtime controller (`MonitorWakeListener` + `CtrlShiftEscHook`)
//! and Argus-style status badge projection for NanoMonitor v2.

use std::sync::{Arc, Mutex};

use shell_win32::{
    CtrlShiftEscHook, MonitorWakeListener, TaskMgrTakeoverStatus, log_info, log_warn,
    query_taskmgr_ifeo_status,
};

use crate::ui::TakeoverBadgeStatus;

use super::bridge::SysmonHostBridge;

/// Owns the live single-instance `--open-monitor` wake listener and reversible
/// `Ctrl+Shift+Esc` `WH_KEYBOARD_LL` fallback hook.
pub struct MonitorTakeoverController {
    wake_listener: Mutex<Option<MonitorWakeListener>>,
    hotkey_hook: Mutex<Option<CtrlShiftEscHook>>,
}

impl Default for MonitorTakeoverController {
    fn default() -> Self {
        Self::new()
    }
}

impl MonitorTakeoverController {
    /// Creates an inactive takeover controller (zero background hooks until started).
    #[must_use]
    pub fn new() -> Self {
        Self {
            wake_listener: Mutex::new(None),
            hotkey_hook: Mutex::new(None),
        }
    }

    /// Starts the `Local\NanoDock_OpenMonitor_v1` named-event wake listener once.
    pub fn ensure_wake_listener(&self, bridge: &Arc<dyn SysmonHostBridge>) {
        if bridge.is_headless() {
            return;
        }
        let mut slot = self.wake_listener.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return;
        }
        let weak_bridge = Arc::downgrade(bridge);
        match MonitorWakeListener::start(move || {
            if let Some(host) = weak_bridge.upgrade() {
                log_info("nanomonitor wake event received; focusing monitor window");
                host.request_open_monitor(None);
            }
        }) {
            Ok(listener) => *slot = Some(listener),
            Err(err) => log_warn(format!("MonitorWakeListener::start failed: {err}")),
        }
    }

    /// Enables or disables the non-admin `Ctrl+Shift+Esc` low-level keyboard hook.
    pub fn sync_ctrl_shift_esc_hook(&self, bridge: &Arc<dyn SysmonHostBridge>, enabled: bool) {
        if bridge.is_headless() {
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
        let weak_bridge = Arc::downgrade(bridge);
        match CtrlShiftEscHook::start(move || {
            if let Some(host) = weak_bridge.upgrade() {
                host.request_open_monitor(None);
            }
        }) {
            Ok(hook) => *slot = Some(hook),
            Err(err) => log_warn(format!("CtrlShiftEscHook::start failed: {err}")),
        }
    }

    /// Drops both the wake listener and `Ctrl+Shift+Esc` hook deterministically on teardown.
    pub fn shutdown(&self) {
        *self.hotkey_hook.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.wake_listener.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Computes the UI [`TakeoverBadgeStatus`] from live HKLM IFEO state and hook toggle.
pub fn compute_takeover_badge(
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
pub fn query_live_takeover_state(hook_enabled: bool) -> (bool, TakeoverBadgeStatus) {
    let ifeo = query_taskmgr_ifeo_status();
    let ifeo_active = matches!(ifeo, TaskMgrTakeoverStatus::ActiveOurs);
    let badge = compute_takeover_badge(&ifeo, hook_enabled);
    (ifeo_active, badge)
}
