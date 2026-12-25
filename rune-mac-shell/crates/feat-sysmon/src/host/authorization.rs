//! Keep both NanoMonitor and Settings surfaces in sync with the current user's inspection task.

use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_PRIVILEGE_NOT_HELD};

use crate::ui::MonitorLabel;

use super::window::SysmonHostHandle;
use super::{inspection_elevation, inspection_task};

/// Asynchronously probes whether persistent authorized inspection is active for this executable.
pub fn load(host: &SysmonHostHandle) {
    update(host, None);
}

/// Asynchronously enables or disables persistent authorized inspection via UAC elevation.
pub fn change(host: &SysmonHostHandle, enabled: bool) {
    update(host, Some(enabled));
}

fn update(host: &SysmonHostHandle, requested: Option<bool>) {
    if host.is_headless() {
        return;
    }
    if !host.try_begin_admin_auth_update(requested) {
        return;
    }
    if requested.is_some() {
        sync(host, None);
    }
    let host_clone = host.clone();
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
            finish(&host_clone, actual.ok(), error);
        });
    if worker.is_err() {
        finish(host, None, Some(MonitorLabel::AdminAuthorizationFailed));
    }
}

fn finish(host: &SysmonHostHandle, actual: Option<bool>, error: Option<MonitorLabel>) {
    host.finish_admin_auth_update(actual);
    sync(host, error);
}

fn sync(host: &SysmonHostHandle, error: Option<MonitorLabel>) {
    let status = host.admin_authorization();
    host.update_all_windows(move |state| {
        state.sync_admin_authorization(
            status.enabled,
            status.pending,
            error.map(|label| label.text(state.locale).to_owned()),
        );
    });
    host.bridge().refresh_settings_window();
    if let Some(label) = error {
        host.bridge().notify_settings_admin_error(label);
    }
}
