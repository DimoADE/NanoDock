//! Safe process bridge delegating process discovery and control to `shell-sysmon` / `shell-win32`.
//!
//! Never calls raw Win32 process handle or termination APIs directly; every process lookup and
//! lifecycle action goes through `shell_sysmon` and `shell_win32::controls` safety guards so
//! Windows Explorer and critical system processes are never touched.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use shell_sysmon::ControlError;
use shell_sysmon::sys::{query_process_static_meta, query_raw_processes};

use crate::inventory::registry::is_generic_root_dir;
use crate::model::{AppId, AppMgrError, AppMgrResult, AppProcessEntry, AppRecord};

const GRACEFUL_CLOSE_WAIT_MS: u64 = 600;
const GRACEFUL_POLL_STEP_MS: u64 = 75;

/// Enumerates live OS processes via `shell_sysmon` and groups them under matching [`AppRecord`] IDs.
pub fn list_processes_for_apps(apps: &[AppRecord]) -> HashMap<AppId, Vec<AppProcessEntry>> {
    if apps.is_empty() {
        return HashMap::new();
    }
    let mut buf = Vec::with_capacity(256 * 1024);
    let Ok(raw_list) = query_raw_processes(&mut buf) else {
        return HashMap::new();
    };
    let self_pid = std::process::id();
    let mut live_entries = Vec::with_capacity(raw_list.len());

    for raw in raw_list {
        let meta = query_process_static_meta(raw.pid, &raw.name, false);
        let executable_path = meta.exe_path.map(PathBuf::from);
        let is_protected = meta.is_protected
            || raw.pid <= 4
            || raw.pid == self_pid
            || shell_win32::is_protected_system_process(executable_path.as_deref())
            || shell_win32::is_protected_system_process(Some(Path::new(&raw.name)));

        live_entries.push(AppProcessEntry {
            pid: raw.pid,
            parent_pid: raw.parent_pid,
            name: raw.name,
            executable_path,
            cpu_percent: 0.0,
            memory_bytes: raw.working_set_bytes,
            eco_qos: meta.is_eco_qos,
            suspended: false,
            is_protected,
        });
    }

    match_processes_to_apps(&live_entries, apps)
}

/// Pure matcher associating live [`AppProcessEntry`] rows with installed [`AppRecord`] entries.
pub fn match_processes_to_apps(
    processes: &[AppProcessEntry],
    apps: &[AppRecord],
) -> HashMap<AppId, Vec<AppProcessEntry>> {
    let mut grouped: HashMap<AppId, Vec<AppProcessEntry>> = HashMap::new();
    if processes.is_empty() || apps.is_empty() {
        return grouped;
    }

    let app_matchers: Vec<AppMatcher<'_>> = apps.iter().map(AppMatcher::from_app).collect();

    for proc_entry in processes {
        let Some(exe_norm) = proc_entry.executable_path.as_deref().map(normalize_path) else {
            continue;
        };
        let mut best: Option<(u32, &str)> = None;
        for matcher in &app_matchers {
            let score = matcher.score_exe(&exe_norm);
            if score > 0 && best.is_none_or(|(best_score, _)| score > best_score) {
                best = Some((score, matcher.app_id));
            }
        }
        if let Some((_, app_id)) = best {
            grouped
                .entry(app_id.to_owned())
                .or_default()
                .push(proc_entry.clone());
        }
    }

    for entries in grouped.values_mut() {
        entries.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes).then_with(|| a.pid.cmp(&b.pid)));
    }
    grouped
}

/// Enables or disables Windows EcoQoS power throttling on `pid` via `shell_sysmon`.
pub fn set_process_eco_qos(pid: u32, enable: bool) -> AppMgrResult<()> {
    ensure_safe_target_pid(pid)?;
    shell_sysmon::set_process_eco_qos(pid, enable).map_err(map_control_error)
}

/// Suspends (`suspend == true`) or resumes (`suspend == false`) `pid` via `shell_sysmon`.
pub fn suspend_or_resume_process(pid: u32, suspend: bool) -> AppMgrResult<()> {
    ensure_safe_target_pid(pid)?;
    let res = if suspend {
        shell_sysmon::suspend_process(pid)
    } else {
        shell_sysmon::resume_process(pid)
    };
    res.map_err(map_control_error)
}

/// Gracefully closes visible windows for `pids` via `shell_sysmon::close_process_windows`,
/// waits briefly for clean exit, and safely terminates any remaining processes using
/// `shell_sysmon::terminate_process_safe` with PID-reuse verification.
///
/// Always rejects protected system processes (including `explorer.exe` and the current shell).
pub fn terminate_app_processes_gracefully(pids: &[u32]) -> AppMgrResult<Vec<u32>> {
    if pids.is_empty() {
        return Ok(Vec::new());
    }

    let mut targets: Vec<(u32, Option<u64>)> = Vec::with_capacity(pids.len());
    for &pid in pids {
        if targets.iter().any(|(existing, _)| *existing == pid) {
            continue;
        }
        ensure_safe_target_pid(pid)?;
        let created = shell_win32::query_process_creation_time_100ns(pid);
        targets.push((pid, created));
    }

    // Phase 1: politely ask top-level windows to close via WM_CLOSE.
    let mut posted_any = false;
    for &(pid, _) in &targets {
        if let Ok(closed_count) = shell_sysmon::close_process_windows(pid)
            && closed_count > 0
        {
            posted_any = true;
        }
    }

    if posted_any {
        let deadline = Instant::now() + Duration::from_millis(GRACEFUL_CLOSE_WAIT_MS);
        while Instant::now() < deadline {
            if targets
                .iter()
                .all(|&(pid, _)| shell_win32::is_process_alive(pid) == Some(false))
            {
                break;
            }
            thread::sleep(Duration::from_millis(GRACEFUL_POLL_STEP_MS));
        }
    }

    // Phase 2: force-terminate survivors safely with creation-time verification.
    let mut terminated = Vec::with_capacity(targets.len());
    let mut last_err: Option<AppMgrError> = None;

    for (pid, created) in targets {
        if shell_win32::is_process_alive(pid) == Some(false) {
            terminated.push(pid);
            continue;
        }
        match shell_sysmon::terminate_process_safe(pid, created) {
            Ok(()) => terminated.push(pid),
            Err(err) => {
                if shell_win32::is_process_alive(pid) == Some(false) {
                    terminated.push(pid);
                } else {
                    last_err = Some(map_control_error(err));
                }
            }
        }
    }

    if terminated.is_empty()
        && let Some(err) = last_err
    {
        return Err(err);
    }
    Ok(terminated)
}

/// Converts a `shell_sysmon::ControlError` into a canonical [`AppMgrError`].
pub fn map_control_error(err: ControlError) -> AppMgrError {
    match err {
        ControlError::InvalidPid => AppMgrError::InvalidInput("invalid process ID".to_owned()),
        ControlError::ProtectedProcess(msg) => AppMgrError::ProtectedTarget(msg),
        ControlError::PidReused => {
            AppMgrError::InvalidInput("target process exited and PID was reused".to_owned())
        }
        ControlError::AccessDenied(msg) => AppMgrError::ElevationRequired(msg),
        ControlError::Win32(msg) => AppMgrError::CommandFailed(msg),
    }
}

fn ensure_safe_target_pid(pid: u32) -> AppMgrResult<()> {
    if pid <= 4 {
        return Err(AppMgrError::ProtectedTarget(format!(
            "cannot control system kernel pid {pid}"
        )));
    }
    if pid == std::process::id() {
        return Err(AppMgrError::ProtectedTarget(
            "cannot control current NanoDock process".to_owned(),
        ));
    }
    let meta = query_process_static_meta(pid, "", false);
    if meta.is_protected
        || meta
            .exe_path
            .as_deref()
            .is_some_and(|p| shell_win32::is_protected_system_process(Some(Path::new(p))))
    {
        return Err(AppMgrError::ProtectedTarget(
            meta.exe_path.unwrap_or_else(|| format!("protected pid {pid}")),
        ));
    }
    Ok(())
}

struct AppMatcher<'a> {
    app_id: &'a str,
    exe_norm: Option<String>,
    dir_prefix: Option<String>,
    pkg_family_lower: Option<String>,
    pkg_full_lower: Option<String>,
}

impl<'a> AppMatcher<'a> {
    fn from_app(app: &'a AppRecord) -> Self {
        let exe_norm = app.executable_path.as_deref().map(normalize_path);
        let dir_prefix = app
            .install_dir
            .as_deref()
            .filter(|d| !is_generic_root_dir(d))
            .map(normalize_path)
            .filter(|s| !s.is_empty())
            .map(|s| format!("{s}\\"));
        Self {
            app_id: &app.id,
            exe_norm,
            dir_prefix,
            pkg_family_lower: app
                .package_family_name
                .as_deref()
                .map(str::to_ascii_lowercase),
            pkg_full_lower: app.package_full_name.as_deref().map(str::to_ascii_lowercase),
        }
    }

    fn score_exe(&self, proc_exe_lower: &str) -> u32 {
        if self.exe_norm.as_deref() == Some(proc_exe_lower) {
            return 100;
        }
        if let Some(ref prefix) = self.dir_prefix
            && proc_exe_lower.starts_with(prefix)
        {
            // Prefer deeper, more specific install directories over shallow roots.
            return 70 + (prefix.len().min(25) as u32);
        }
        if let Some(ref full) = self.pkg_full_lower
            && proc_exe_lower.contains(full)
        {
            return 85;
        }
        if let Some(ref fam) = self.pkg_family_lower
            && proc_exe_lower.contains(fam)
        {
            return 80;
        }
        0
    }
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy()
        .trim()
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AppKind;

    #[test]
    fn matches_processes_to_apps_by_exe_dir_and_appx_package() {
        let apps = vec![
            AppRecord {
                id: "reg:code".to_owned(),
                name: "VS Code".to_owned(),
                kind: AppKind::Win32Registry,
                install_dir: Some(PathBuf::from(r"C:\Apps\VSCode")),
                executable_path: Some(PathBuf::from(r"C:\Apps\VSCode\Code.exe")),
                ..AppRecord::default()
            },
            AppRecord {
                id: "appx:term".to_owned(),
                name: "Windows Terminal".to_owned(),
                kind: AppKind::AppxStore,
                package_family_name: Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe".to_owned()),
                package_full_name: Some(
                    "Microsoft.WindowsTerminal_1.21.0.0_x64__8wekyb3d8bbwe".to_owned(),
                ),
                ..AppRecord::default()
            },
        ];

        let procs = vec![
            AppProcessEntry {
                pid: 1001,
                name: "Code.exe".to_owned(),
                executable_path: Some(PathBuf::from(r"C:\Apps\VSCode\Code.exe")),
                memory_bytes: 200_000,
                ..AppProcessEntry::default()
            },
            AppProcessEntry {
                pid: 1002,
                name: "rg.exe".to_owned(),
                executable_path: Some(PathBuf::from(r"C:\Apps\VSCode\resources\rg.exe")),
                memory_bytes: 50_000,
                ..AppProcessEntry::default()
            },
            AppProcessEntry {
                pid: 2001,
                name: "WindowsTerminal.exe".to_owned(),
                executable_path: Some(PathBuf::from(
                    r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.21.0.0_x64__8wekyb3d8bbwe\WindowsTerminal.exe",
                )),
                memory_bytes: 120_000,
                ..AppProcessEntry::default()
            },
        ];

        let grouped = match_processes_to_apps(&procs, &apps);
        assert_eq!(grouped.get("reg:code").map(Vec::len), Some(2));
        assert_eq!(grouped["reg:code"][0].pid, 1001);
        assert_eq!(grouped.get("appx:term").map(Vec::len), Some(1));
        assert_eq!(grouped["appx:term"][0].pid, 2001);
    }

    #[test]
    fn refuses_system_and_self_pids_for_all_control_operations() {
        let self_pid = std::process::id();
        for pid in [0, 4, self_pid] {
            assert!(matches!(
                set_process_eco_qos(pid, true),
                Err(AppMgrError::ProtectedTarget(_))
            ));
            assert!(matches!(
                suspend_or_resume_process(pid, true),
                Err(AppMgrError::ProtectedTarget(_))
            ));
            assert!(matches!(
                terminate_app_processes_gracefully(&[pid]),
                Err(AppMgrError::ProtectedTarget(_))
            ));
        }
        assert_eq!(terminate_app_processes_gracefully(&[]).expect("empty ok"), Vec::<u32>::new());
    }

    #[test]
    fn maps_sysmon_control_errors_to_appmgr_errors() {
        assert!(matches!(
            map_control_error(ControlError::ProtectedProcess("explorer.exe".into())),
            AppMgrError::ProtectedTarget(_)
        ));
        assert!(matches!(
            map_control_error(ControlError::AccessDenied("denied".into())),
            AppMgrError::ElevationRequired(_)
        ));
        assert!(matches!(
            map_control_error(ControlError::PidReused),
            AppMgrError::InvalidInput(_)
        ));
    }
}
