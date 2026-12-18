//! Ordinary, one-time, and pre-authorized snapshots share one panel and target check.

use std::sync::Arc;

use shell_sysmon::{ProcessInspectorData, inspect_process, sys::query_raw_processes};
use shell_ui::UiLocale;
use shell_ui::monitor::{InspectorAccess, InspectorRequest, MonitorInspectorState};
use shell_win32::{is_current_process_elevated, query_process_creation_time_100ns};

use super::{inspection_elevation, mapper::map_inspector_data};
use crate::state::ShellRuntime;

pub(super) type Snapshot = Result<ProcessInspectorData, InspectorAccess>;
const INSPECTION_TIMEOUT_MS: u64 = 800;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Standard,
    Administrator,
    Once,
    Persistent,
    Unavailable,
}

fn inspect(request: InspectorRequest, authorized: bool) -> (Snapshot, Access) {
    let pid = request.pid;
    let created = request.creation_time_100ns;
    if is_current_process_elevated() {
        return (collect(pid, created), Access::Administrator);
    }
    if request.elevated {
        return (inspection_elevation::request(pid, created), Access::Once);
    }
    if pid > 4 && authorized {
        let Some(expected) = (created != 0)
            .then_some(created)
            .or_else(|| creation_time(pid))
        else {
            return (Err(InspectorAccess::TargetChanged), Access::Standard);
        };
        let result = inspection_elevation::request_authorized(pid, expected);
        if matches!(result, Err(InspectorAccess::Failed)) {
            return (collect(pid, expected), Access::Unavailable);
        }
        return (result, Access::Persistent);
    }
    (collect(pid, created), Access::Standard)
}

pub(super) fn spawn(runtime: &Arc<ShellRuntime>, request: InspectorRequest) {
    let rt = Arc::clone(runtime);
    let worker = std::thread::Builder::new()
        .name(format!("monitor-inspect-{}", request.pid))
        .spawn(move || {
            let admin = *rt
                .monitor_authorization
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let (result, access) = inspect(request, admin.enabled);
            publish(&rt, request, result, access);
            if access == Access::Unavailable {
                super::authorization::load(&rt);
            }
        });
    if worker.is_err() {
        publish(
            runtime,
            request,
            Err(InspectorAccess::Failed),
            Access::Standard,
        );
    }
}

fn publish(runtime: &ShellRuntime, request: InspectorRequest, result: Snapshot, access: Access) {
    let result = Arc::new(result);
    runtime.update_monitor_window(move |state| {
        apply(&mut state.inspector, request, &result, access, state.locale);
    });
}

fn apply(
    panel: &mut MonitorInspectorState,
    request: InspectorRequest,
    result: &Snapshot,
    access: Access,
    locale: UiLocale,
) {
    if !panel.open || panel.pending_request != Some(request) {
        return;
    }
    panel.loading = false;
    panel.pending_request = None;
    let data = match result {
        Ok(data) => data,
        Err(error) => {
            if !request.elevated && *error == InspectorAccess::Failed {
                panel.section_error = Some(
                    shell_ui::monitor::MonitorLabel::InspectorReadFailed
                        .text(locale)
                        .to_owned(),
                );
            } else {
                panel.access = *error;
            }
            return;
        }
    };
    let mut next = map_inspector_data(data, panel.tab, locale);
    next.panel_pos = panel.panel_pos;
    next.drag_origin = panel.drag_origin;
    if next.process_name == format!("pid:{}", request.pid) && !panel.process_name.is_empty() {
        next.process_name = std::mem::take(&mut panel.process_name);
    }
    next.access = match (next.access, access) {
        (InspectorAccess::Restricted, _) if data.pid <= 4 || data.creation_time_100ns == 0 => {
            InspectorAccess::Protected
        }
        (InspectorAccess::Restricted, Access::Standard) => InspectorAccess::Restricted,
        (InspectorAccess::Restricted, Access::Unavailable) => {
            InspectorAccess::AuthorizationUnavailable
        }
        (InspectorAccess::Restricted, _) => InspectorAccess::Protected,
        (_, Access::Once) => InspectorAccess::Elevated,
        (_, Access::Persistent) => InspectorAccess::Authorized,
        _ => InspectorAccess::Normal,
    };
    *panel = next;
}

fn creation_time(pid: u32) -> Option<u64> {
    // Protected processes may deny OpenProcess even though the system census lists them.
    query_process_creation_time_100ns(pid).or_else(|| {
        query_raw_processes(&mut Vec::new())
            .ok()?
            .into_iter()
            .find(|p| p.pid == pid)
            .map(|p| p.creation_time_100ns)
    })
}

pub(super) fn collect(pid: u32, expected: u64) -> Snapshot {
    if pid <= 4 {
        return Ok(inspect_process(pid, expected, INSPECTION_TIMEOUT_MS));
    }
    let created = creation_time(pid).ok_or(InspectorAccess::TargetChanged)?;
    if expected != 0 && expected != created {
        return Err(InspectorAccess::TargetChanged);
    }
    let snapshot = inspect_process(pid, created, INSPECTION_TIMEOUT_MS);
    if creation_time(pid) != Some(created) {
        return Err(InspectorAccess::TargetChanged);
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_sysmon::InspectorField;
    use shell_ui::monitor::MonitorInspectorTab;

    #[test]
    fn cancelled_and_stale_results_preserve_the_open_panel() {
        let request = InspectorRequest {
            id: 3,
            pid: 42,
            creation_time_100ns: 7,
            elevated: true,
        };
        let mut panel = MonitorInspectorState {
            open: true,
            pending_request: Some(request),
            access: InspectorAccess::Authorizing,
            tab: MonitorInspectorTab::Handles,
            exe_path: Some("demo.exe".into()),
            ..Default::default()
        };
        let old = InspectorRequest { id: 2, ..request };
        apply(
            &mut panel,
            old,
            &Err(InspectorAccess::Failed),
            Access::Once,
            UiLocale::ZhCn,
        );
        assert_eq!(panel.pending_request, Some(request));
        apply(
            &mut panel,
            request,
            &Err(InspectorAccess::Cancelled),
            Access::Once,
            UiLocale::ZhCn,
        );
        assert_eq!(panel.access, InspectorAccess::Cancelled);
        assert_eq!(panel.exe_path.as_deref(), Some("demo.exe"));
        assert!(panel.pending_request.is_none());

        let mut data = ProcessInspectorData {
            pid: request.pid,
            creation_time_100ns: request.creation_time_100ns,
            exe_path: Some("updated.exe".into()),
            ..Default::default()
        };
        panel.pending_request = Some(request);
        apply(
            &mut panel,
            request,
            &Ok(data.clone()),
            Access::Once,
            UiLocale::ZhCn,
        );
        assert_eq!(panel.access, InspectorAccess::Elevated);
        assert_eq!(panel.tab, MonitorInspectorTab::Handles);
        assert_eq!(panel.exe_path.as_deref(), Some("updated.exe"));
        let request = InspectorRequest {
            id: 4,
            elevated: false,
            ..request
        };
        panel.pending_request = Some(request);
        apply(
            &mut panel,
            request,
            &Ok(data.clone()),
            Access::Persistent,
            UiLocale::ZhCn,
        );
        assert_eq!(panel.access, InspectorAccess::Authorized);
        data.services = InspectorField::AccessDenied;
        panel.pending_request = Some(request);
        apply(
            &mut panel,
            request,
            &Ok(data.clone()),
            Access::Persistent,
            UiLocale::ZhCn,
        );
        assert_eq!(panel.access, InspectorAccess::Protected);
        panel.pending_request = Some(request);
        apply(
            &mut panel,
            request,
            &Ok(data),
            Access::Unavailable,
            UiLocale::ZhCn,
        );
        assert_eq!(panel.access, InspectorAccess::AuthorizationUnavailable);
    }
}
