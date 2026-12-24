//! On-demand UAC privilege elevation dispatcher and in-process elevated command executor.
//!
//! Checks process elevation status via `shell_win32::is_current_process_elevated` (zero raw
//! token/handle leakage outside `shell-win32/src/raii`), spawns `<exe> --appmgr-elevated <req> <res>`
//! via `ShellExecuteExW` (`runas`) when needed, and executes validated privileged operations.

use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use shell_win32::{ComGuard, OwnedHandle, is_current_process_elevated};
use windows::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};
use windows_registry::{LOCAL_MACHINE, Type};

use crate::elevated::protocol::{
    ElevatedExchangeFiles, format_elevated_helper_args, read_request_file, read_result_file,
    validate_elevated_request, validate_helper_exe_path, write_request_file, write_result_file,
};
use crate::model::{AppMgrError, AppMgrResult, ElevatedOpRequest, ElevatedOpResult};
use crate::system_tools::system32_tool_path;
use crate::uninstall::{
    DEFAULT_QUARANTINE_RETENTION_DAYS, delete_registry_key_safely, quarantine_items_in,
    restore_quarantine_batch_in,
};

const HKLM_RUN_APPROVED_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const HKLM_RUN_APPROVED_WOW64_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";

/// Returns `true` if the current process is already running with elevated administrator privileges.
pub fn is_process_elevated() -> bool {
    is_current_process_elevated()
}

/// Dispatches a privileged operation.
///
/// If the current process is already elevated, executes `req` directly in-process.
/// Otherwise serializes `req` to a temporary JSON exchange file, prompts UAC once via
/// `ShellExecuteExW` (`runas`) running `<exe_path> --appmgr-elevated <req.json> <res.json>`,
/// waits for completion, and returns the deserialized [`ElevatedOpResult`].
pub fn dispatch_elevated_op(
    exe_path: &Path,
    req: &ElevatedOpRequest,
) -> AppMgrResult<ElevatedOpResult> {
    validate_elevated_request(req)?;
    if is_process_elevated() {
        return Ok(execute_elevated_op(req));
    }

    validate_helper_exe_path(exe_path)?;
    let exchange = ElevatedExchangeFiles::allocate_default()?;
    write_request_file(&exchange.request_path, req)?;

    let dispatch_res = spawn_elevated_helper(
        exe_path,
        &exchange.request_path,
        &exchange.result_path,
    );
    let outcome = match dispatch_res {
        Ok(()) => read_result_file(&exchange.result_path),
        Err(err) => Err(err),
    };
    exchange.cleanup();
    outcome
}

/// CLI entrypoint helper for Wave 3 `--appmgr-elevated <req.json> <res.json>`.
///
/// Reads `req_path`, executes [`execute_elevated_op`], writes the result to `res_path`,
/// and returns process exit code `0` on success or `1` on failure.
pub fn run_elevated_helper_files(req_path: &Path, res_path: &Path) -> i32 {
    let result = match read_request_file(req_path) {
        Ok(req) => execute_elevated_op(&req),
        Err(err) => ElevatedOpResult {
            ok: false,
            message: format!("invalid elevated request: {err}"),
            details: Vec::new(),
        },
    };
    let ok = result.ok;
    if write_result_file(res_path, &result).is_err() {
        return 1;
    }
    if ok { 0 } else { 1 }
}

/// Executes a validated [`ElevatedOpRequest`] directly inside the current process.
pub fn execute_elevated_op(req: &ElevatedOpRequest) -> ElevatedOpResult {
    if let Err(err) = validate_elevated_request(req) {
        return ElevatedOpResult {
            ok: false,
            message: err.to_string(),
            details: Vec::new(),
        };
    }

    let outcome = match req {
        ElevatedOpRequest::ToggleMachineStartup {
            entry_id,
            backing_location,
            enabled,
        } => exec_toggle_machine_startup(entry_id, backing_location, *enabled),
        ElevatedOpRequest::SetFirewallBlock {
            rule_name,
            executable_path,
            blocked,
        } => exec_set_firewall_block(rule_name, executable_path, *blocked),
        ElevatedOpRequest::CleanLeftovers {
            app_id,
            app_name,
            items,
            quarantine_dir,
        } => exec_clean_leftovers(app_id, app_name, items, quarantine_dir),
        ElevatedOpRequest::RestoreQuarantine { batch_dir } => exec_restore_quarantine(batch_dir),
        ElevatedOpRequest::ForceRemoveRegistryEntry { registry_key_path } => {
            exec_force_remove_registry(registry_key_path)
        }
    };

    match outcome {
        Ok((message, details)) => ElevatedOpResult {
            ok: true,
            message,
            details,
        },
        Err(err) => ElevatedOpResult {
            ok: false,
            message: err.to_string(),
            details: Vec::new(),
        },
    }
}

fn spawn_elevated_helper(
    exe_path: &Path,
    req_path: &Path,
    res_path: &Path,
) -> AppMgrResult<()> {
    let _com = ComGuard::init_sta();
    let args = format_elevated_helper_args(req_path, res_path)?;
    let wide_file = HSTRING::from(exe_path.as_os_str());
    let wide_args = HSTRING::from(args);

    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR::from_raw(wide_file.as_ptr()),
        lpParameters: PCWSTR::from_raw(wide_args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };

    unsafe {
        if let Err(err) = ShellExecuteExW(&mut info) {
            if err.code() == ERROR_CANCELLED.to_hresult() {
                return Err(AppMgrError::Cancelled);
            }
            return Err(AppMgrError::ElevationRequired(format!(
                "ShellExecuteExW(runas) failed: {err}"
            )));
        }
        let child = OwnedHandle::from_raw(info.hProcess).ok_or_else(|| {
            AppMgrError::CommandFailed("elevated helper returned null process handle".into())
        })?;
        if WaitForSingleObject(child.0, INFINITE) != WAIT_OBJECT_0 {
            return Err(AppMgrError::CommandFailed(
                "failed while waiting for elevated helper process".into(),
            ));
        }
    }
    Ok(())
}

fn exec_toggle_machine_startup(
    entry_id: &str,
    backing_location: &str,
    enabled: bool,
) -> AppMgrResult<(String, Vec<String>)> {
    let loc = backing_location.trim();
    if let Some(task_name) = loc.strip_prefix("task:") {
        return toggle_scheduled_task(task_name.trim(), enabled);
    }
    if let Some(service_name) = loc.strip_prefix("service:") {
        return toggle_windows_service(service_name.trim(), enabled);
    }

    let is_wow64 = loc.to_ascii_lowercase().contains("wow6432node");
    let approved_subkey = if is_wow64 {
        HKLM_RUN_APPROVED_WOW64_SUBKEY
    } else {
        HKLM_RUN_APPROVED_SUBKEY
    };
    let value_name = loc
        .rsplit(['\\', '|'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(entry_id);

    let key = LOCAL_MACHINE.create(approved_subkey).map_err(|e| {
        AppMgrError::ElevationRequired(format!("open HKLM StartupApproved failed: {e}"))
    })?;
    let mut state_bytes = [0u8; 12];
    state_bytes[0] = if enabled { 0x02 } else { 0x03 };
    key.set_bytes(value_name, Type::Bytes, &state_bytes)
        .map_err(|e| AppMgrError::Io(format!("write StartupApproved state: {e}")))?;

    let state = if enabled { "enabled" } else { "disabled" };
    Ok((
        format!("Machine startup entry '{value_name}' {state}"),
        vec![format!(r"HKLM\{approved_subkey}\{value_name}")],
    ))
}

fn toggle_scheduled_task(task_name: &str, enabled: bool) -> AppMgrResult<(String, Vec<String>)> {
    let flag = if enabled { "/ENABLE" } else { "/DISABLE" };
    let output = Command::new(system32_tool_path("schtasks.exe"))
        .args(["/Change", "/TN", task_name, flag])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(AppMgrError::CommandFailed(format!(
            "schtasks /Change failed for '{task_name}': {stderr}"
        )));
    }
    Ok((
        format!("Scheduled task '{task_name}' updated ({flag})"),
        vec![task_name.to_owned()],
    ))
}

fn toggle_windows_service(service_name: &str, enabled: bool) -> AppMgrResult<(String, Vec<String>)> {
    let start_mode = if enabled { "auto" } else { "disabled" };
    let output = Command::new(system32_tool_path("sc.exe"))
        .args(["config", service_name, "start=", start_mode])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(AppMgrError::CommandFailed(format!(
            "sc config failed for '{service_name}': {stderr}"
        )));
    }
    Ok((
        format!("Service '{service_name}' start mode set to {start_mode}"),
        vec![service_name.to_owned()],
    ))
}

fn exec_set_firewall_block(
    rule_name: &str,
    executable_path: &Path,
    blocked: bool,
) -> AppMgrResult<(String, Vec<String>)> {
    let exe_str = executable_path.to_string_lossy().into_owned();
    let name_arg = format!("name={rule_name}");
    let program_arg = format!("program={exe_str}");
    let netsh = system32_tool_path("netsh.exe");

    let output = if blocked {
        Command::new(&netsh)
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &name_arg,
                "dir=out",
                "action=block",
                &program_arg,
                "enable=yes",
            ])
            .creation_flags(CREATE_NO_WINDOW.0)
            .output()?
    } else {
        Command::new(&netsh)
            .args(["advfirewall", "firewall", "delete", "rule", &name_arg])
            .creation_flags(CREATE_NO_WINDOW.0)
            .output()?
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        return Err(AppMgrError::CommandFailed(format!(
            "netsh advfirewall failed for '{rule_name}': {stderr} {stdout}"
        )));
    }

    let verb = if blocked { "blocked" } else { "unblocked" };
    Ok((
        format!("Firewall outbound rule '{rule_name}' {verb}"),
        vec![exe_str],
    ))
}

fn exec_clean_leftovers(
    app_id: &str,
    app_name: &str,
    items: &[crate::model::LeftoverItem],
    quarantine_dir: &Path,
) -> AppMgrResult<(String, Vec<String>)> {
    let batch = quarantine_items_in(
        quarantine_dir,
        app_id,
        app_name,
        items,
        DEFAULT_QUARANTINE_RETENTION_DAYS,
    )?;
    Ok((
        format!(
            "Quarantined {} files and {} registry keys into batch '{}'",
            batch.file_count, batch.registry_key_count, batch.id
        ),
        vec![batch.id],
    ))
}

fn exec_restore_quarantine(batch_dir: &Path) -> AppMgrResult<(String, Vec<String>)> {
    let root = batch_dir.parent().ok_or_else(|| {
        AppMgrError::InvalidInput("batch_dir missing parent quarantine root".into())
    })?;
    let batch_id = batch_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppMgrError::InvalidInput("batch_dir missing valid batch name".into()))?;
    let res = restore_quarantine_batch_in(root, batch_id)?;
    Ok((
        format!(
            "Restored {} files and {} registry keys from '{}'",
            res.restored_files, res.restored_registry_keys, res.batch_id
        ),
        res.warnings,
    ))
}

fn exec_force_remove_registry(registry_key_path: &str) -> AppMgrResult<(String, Vec<String>)> {
    delete_registry_key_safely(registry_key_path)?;
    Ok((
        format!("Removed registry key '{registry_key_path}'"),
        vec![registry_key_path.to_owned()],
    ))
}
