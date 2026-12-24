//! Keep both settings surfaces in sync with the current user's inspection task.
use std::sync::Arc;

use shell_ui::monitor::MonitorLabel;
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_PRIVILEGE_NOT_HELD};

use super::{inspection_elevation, inspection_task};
use crate::state::ShellRuntime;

pub(super) fn load(runtime: &Arc<ShellRuntime>) {
    update(runtime, None);
}

pub(crate) fn change(runtime: &Arc<ShellRuntime>, enabled: bool) {
    update(runtime, Some(enabled));
}

fn update(runtime: &Arc<ShellRuntime>, requested: Option<bool>) {
    if runtime.is_headless {
        return;
    }
    {
        let mut state = runtime
            .monitor_authorization
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.pending || requested == Some(state.enabled) {
            return;
        }
        state.pending = true;
    }
    if requested.is_some() {
        sync(runtime, None);
    }
    let rt = runtime.clone();
    let worker = std::thread::Builder::new()
        .name("monitor-authorization".into())
        .spawn(move || {
            let result = requested.map(inspection_elevation::configure).transpose();
            let mut error = result.err().map(|err| match err.code() {
                code if code == ERROR_CANCELLED.to_hresult() => {
                    MonitorLabel::AdminAuthorizationCancelled
                }
                code if code == ERROR_PRIVILEGE_NOT_HELD.to_hresult() => {
                    MonitorLabel::AdminAuthorizationAccount
                }
                _ => MonitorLabel::AdminAuthorizationFailed,
            });
            let actual = inspection_task::enabled();
            if error.is_none() && requested.is_some() && actual.as_ref().ok().copied() != requested
            {
                error = Some(MonitorLabel::AdminAuthorizationFailed);
            }
            finish(&rt, actual.ok(), error);
        });
    if worker.is_err() {
        finish(runtime, None, Some(MonitorLabel::AdminAuthorizationFailed));
    }
}

fn finish(runtime: &ShellRuntime, actual: Option<bool>, error: Option<MonitorLabel>) {
    {
        let mut state = runtime
            .monitor_authorization
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(enabled) = actual {
            state.enabled = enabled;
        }
        state.pending = false;
    }
    sync(runtime, error);
}

fn sync(runtime: &ShellRuntime, error: Option<MonitorLabel>) {
    let status = *runtime
        .monitor_authorization
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    runtime.update_monitor_window(move |state| {
        state.sync_admin_authorization(
            status.enabled,
            status.pending,
            error.map(|label| label.text(state.locale).to_owned()),
        );
    });
    runtime.refresh_settings_window();
    if let Some(label) = error {
        for window in runtime
            .windows.settings_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
        {
            window.update(move |state, _| {
                state.error = Some(label.text(state.data.locale).to_owned());
            });
        }
    }
}
