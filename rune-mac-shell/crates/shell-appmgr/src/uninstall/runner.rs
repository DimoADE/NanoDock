//! Safe application uninstaller runner backed by Win32 Job Objects.
//!
//! Launches Win32, MSI (standard or quiet), and AppX uninstallers and monitors the entire
//! child process tree via `CreateJobObjectW` + `AssignProcessToJobObject` +
//! `QueryInformationJobObject` so leftover scanning only begins after all spawned helper
//! uninstallers have exited.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::time::{Duration, Instant};

use shell_win32::{OwnedHandle, parse_uninstall_command};
use windows::Win32::Foundation::{
    ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JobObjectBasicAccountingInformation, QueryInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, GetExitCodeProcess,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::model::{AppKind, AppMgrError, AppMgrResult, AppRecord, UninstallMode, UninstallPlan};
use crate::system_tools::{resolve_known_system_executable, system32_tool_path};

const UNINSTALL_TIMEOUT_SECS: u64 = 600;
const JOB_POLL_INTERVAL_MS: u64 = 150;
const MSI_REBOOT_REQUIRED: u32 = 3010;
const MSI_REBOOT_INITIATED: u32 = 1641;
const MSI_USER_CANCELLED: u32 = 1602;

/// Resolved process invocation for an uninstaller run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallInvocation {
    pub executable: String,
    pub arguments: Option<String>,
    pub hide_window: bool,
}

/// Builds a canonical [`UninstallPlan`] for an application record.
pub fn prepare_uninstall_plan(
    app: &AppRecord,
    mode: UninstallMode,
    scan_leftovers: bool,
    use_quarantine: bool,
) -> UninstallPlan {
    UninstallPlan {
        app_id: app.id.clone(),
        app_name: app.name.clone(),
        mode,
        scan_leftovers,
        use_quarantine,
    }
}

/// Resolves the command line invocation for `app` under `mode`.
///
/// Returns `Ok(None)` when the app has no external uninstaller (e.g. `Portable` or `Broken`
/// entries that proceed directly to leftover scanning/quarantine).
pub fn resolve_uninstall_invocation(
    app: &AppRecord,
    mode: UninstallMode,
) -> AppMgrResult<Option<UninstallInvocation>> {
    if app.kind == AppKind::AppxStore {
        return resolve_appx_invocation(app).map(Some);
    }

    let selected_cmd = match mode {
        UninstallMode::Quiet => resolve_quiet_command(app),
        UninstallMode::Standard => non_empty(&app.uninstall_command)
            .or_else(|| non_empty(&app.quiet_uninstall_command))
            .map(ToOwned::to_owned),
        UninstallMode::Force => resolve_quiet_command(app)
            .or_else(|| non_empty(&app.uninstall_command).map(ToOwned::to_owned)),
    };

    let Some(raw_cmd) = selected_cmd else {
        if matches!(app.kind, AppKind::Portable | AppKind::Broken) || mode == UninstallMode::Force {
            return Ok(None);
        }
        return Err(AppMgrError::InvalidInput(format!(
            "application '{}' has no registered uninstall command",
            app.name
        )));
    };

    let (exe, args) = parse_uninstall_command(&raw_cmd).ok_or_else(|| {
        AppMgrError::InvalidInput(format!("unable to parse uninstall command: {raw_cmd}"))
    })?;
    if exe.contains(['\0', '\r', '\n']) {
        return Err(AppMgrError::InvalidInput(
            "uninstall executable contains forbidden control characters".into(),
        ));
    }
    let resolved_exe = resolve_known_system_executable(&exe);

    Ok(Some(UninstallInvocation {
        executable: resolved_exe,
        arguments: args,
        hide_window: mode == UninstallMode::Quiet,
    }))
}

/// Executes the uninstaller for `app` under `mode`, waiting for the entire child process tree
/// via a Win32 Job Object before returning.
pub fn run_standard_uninstall(app: &AppRecord, mode: UninstallMode) -> AppMgrResult<()> {
    let Some(invocation) = resolve_uninstall_invocation(app, mode)? else {
        return Ok(());
    };
    run_invocation_in_job(&invocation)
}

fn non_empty(opt: &Option<String>) -> Option<&str> {
    opt.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn resolve_appx_invocation(app: &AppRecord) -> AppMgrResult<UninstallInvocation> {
    let pkg = non_empty(&app.package_full_name).ok_or_else(|| {
        AppMgrError::InvalidInput(format!(
            "AppX application '{}' is missing package_full_name",
            app.name
        ))
    })?;
    if !is_safe_package_full_name(pkg) {
        return Err(AppMgrError::InvalidInput(format!(
            "AppX package_full_name contains unsafe characters: {pkg}"
        )));
    }
    let ps_cmd = format!(
        "-NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"Remove-AppxPackage -Package '{pkg}' -ErrorAction Stop\""
    );
    let ps_exe = system32_tool_path(r"WindowsPowerShell\v1.0\powershell.exe")
        .to_string_lossy()
        .into_owned();
    Ok(UninstallInvocation {
        executable: ps_exe,
        arguments: Some(ps_cmd),
        hide_window: true,
    })
}

pub(crate) fn is_safe_package_full_name(pkg: &str) -> bool {
    !pkg.is_empty()
        && pkg.len() <= 256
        && pkg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'~'))
}

fn resolve_quiet_command(app: &AppRecord) -> Option<String> {
    if let Some(quiet) = non_empty(&app.quiet_uninstall_command) {
        return Some(quiet.to_owned());
    }
    let raw = non_empty(&app.uninstall_command)?;
    if let Some(guid) = extract_msi_product_guid(raw) {
        let msiexec = system32_tool_path("msiexec.exe");
        return Some(format!("\"{}\" /x {guid} /qn /norestart", msiexec.display()));
    }
    Some(raw.to_owned())
}

pub(crate) fn extract_msi_product_guid(command: &str) -> Option<String> {
    let lower = command.to_ascii_lowercase();
    if !lower.contains("msiexec") {
        return None;
    }
    let start = command.find('{')?;
    let end = command[start..].find('}')? + start;
    let guid = &command[start..=end];
    if guid.len() == 38
        && guid[1..37]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        Some(guid.to_owned())
    } else {
        None
    }
}

fn build_command_line(invocation: &UninstallInvocation) -> String {
    let quoted_exe = if invocation.executable.contains(' ')
        && !invocation.executable.starts_with('"')
    {
        format!("\"{}\"", invocation.executable)
    } else {
        invocation.executable.clone()
    };
    match &invocation.arguments {
        Some(args) if !args.trim().is_empty() => format!("{quoted_exe} {}", args.trim()),
        _ => quoted_exe,
    }
}

fn encode_existing_abs_exe_wide(executable: &str) -> Option<Vec<u16>> {
    let app_path = Path::new(executable);
    (app_path.is_absolute() && app_path.is_file()).then(|| {
        executable
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    })
}

fn run_invocation_in_job(invocation: &UninstallInvocation) -> AppMgrResult<()> {
    let job = unsafe { CreateJobObjectW(None, None) }
        .ok()
        .and_then(OwnedHandle::from_raw);

    let cmd_line = build_command_line(invocation);
    let mut wide_cmd: Vec<u16> = cmd_line.encode_utf16().chain(std::iter::once(0)).collect();
    let wide_app = encode_existing_abs_exe_wide(&invocation.executable);
    let lp_application_name = wide_app
        .as_ref()
        .map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));

    let mut flags = PROCESS_CREATION_FLAGS(CREATE_SUSPENDED.0);
    if invocation.hide_window {
        flags |= CREATE_NO_WINDOW;
    }

    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();

    let create_res = unsafe {
        CreateProcessW(
            lp_application_name,
            Some(PWSTR(wide_cmd.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            None,
            None,
            &si,
            &mut pi,
        )
    };
    if let Err(err) = create_res {
        if err.code() == ERROR_ELEVATION_REQUIRED.to_hresult() {
            return Err(AppMgrError::ElevationRequired(format!(
                "uninstaller requires administrator privileges: {}",
                invocation.executable
            )));
        }
        if err.code() == ERROR_CANCELLED.to_hresult() {
            return Err(AppMgrError::Cancelled);
        }
        return Err(AppMgrError::CommandFailed(format!(
            "CreateProcessW failed for '{}': {err}",
            invocation.executable
        )));
    }

    let process = OwnedHandle::from_raw(pi.hProcess)
        .ok_or_else(|| AppMgrError::CommandFailed("null process handle from CreateProcessW".into()))?;
    let thread = OwnedHandle::from_raw(pi.hThread)
        .ok_or_else(|| AppMgrError::CommandFailed("null thread handle from CreateProcessW".into()))?;

    let assigned_to_job = job
        .as_ref()
        .is_some_and(|j| unsafe { AssignProcessToJobObject(j.0, process.0) }.is_ok());

    unsafe {
        ResumeThread(thread.0);
    }

    let deadline = Instant::now() + Duration::from_secs(UNINSTALL_TIMEOUT_SECS);
    let primary_wait = unsafe {
        WaitForSingleObject(process.0, (UNINSTALL_TIMEOUT_SECS * 1000) as u32)
    };
    if primary_wait == WAIT_TIMEOUT {
        return Err(AppMgrError::CommandFailed(
            "uninstaller timed out before completing".into(),
        ));
    }
    if primary_wait != WAIT_OBJECT_0 {
        return Err(AppMgrError::CommandFailed(
            "failed while waiting for uninstaller process".into(),
        ));
    }

    let mut exit_code: u32 = 0;
    let _ = unsafe { GetExitCodeProcess(process.0, &mut exit_code) };

    if assigned_to_job && let Some(ref job_handle) = job {
        wait_for_job_tree_drain(job_handle, deadline);
    }

    interpret_uninstall_exit_code(exit_code, &invocation.executable)
}

fn wait_for_job_tree_drain(job: &OwnedHandle, deadline: Instant) {
    while Instant::now() < deadline {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let ok = unsafe {
            QueryInformationJobObject(
                Some(job.0),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast::<c_void>(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                None,
            )
        };
        if ok.is_err() || info.ActiveProcesses == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(JOB_POLL_INTERVAL_MS));
    }
}

pub(crate) fn interpret_uninstall_exit_code(exit_code: u32, executable: &str) -> AppMgrResult<()> {
    match exit_code {
        0 | MSI_REBOOT_REQUIRED | MSI_REBOOT_INITIATED => Ok(()),
        MSI_USER_CANCELLED => Err(AppMgrError::Cancelled),
        code => Err(AppMgrError::CommandFailed(format!(
            "uninstaller '{executable}' exited with code {code}"
        ))),
    }
}
