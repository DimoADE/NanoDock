//! Reversible IFEO `Debugger` takeover for `taskmgr.exe` with backup restoration, UAC `runas`
//! helper elevation, and `DEBUG_ONLY_THIS_PROCESS` native Task Manager bypass launch.

use std::ffi::{OsStr, OsString};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    E_ACCESSDENIED, E_FAIL, E_INVALIDARG, ERROR_ELEVATION_REQUIRED, ERROR_FILE_NOT_FOUND,
    ERROR_PRIVILEGE_NOT_HELD, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Security::{
    GetLengthSid, GetTokenInformation, SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION_TYPE, TOKEN_USER,
    TokenElevationType, TokenElevationTypeLimited, TokenUser,
};
use windows::Win32::System::Diagnostics::Debug::{
    DebugActiveProcessStop, DebugSetProcessKillOnExit,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateProcessW, DEBUG_ONLY_THIS_PROCESS, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW, STARTUPINFOW, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows_core::{Error, HRESULT, HSTRING, PCWSTR, PWSTR, w};
use windows_registry::LOCAL_MACHINE;

use crate::raii::{OwnedHandle, is_current_process_elevated};
use crate::{ComGuard, Result, ShellWin32Error};

/// HKLM Image File Execution Options subkey governing `taskmgr.exe` launch redirection.
pub const TASKMGR_IFEO_KEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";
/// Backup value name preserving any third-party `Debugger` string prior to NanoDock takeover.
pub const TASKMGR_IFEO_BACKUP_VALUE: &str = "NanoDockPrevDebugger";
/// CLI flag passed by IFEO `Debugger` to summon NanoMonitor in a running or new instance.
pub const OPEN_MONITOR_FLAG: &str = "--open-monitor";
/// CLI recovery flag to uninstall NanoDock's IFEO takeover immediately.
pub const RESTORE_TASKMGR_FLAG: &str = "--restore-taskmgr";

const IFEO_DEBUGGER_VALUE: &str = "Debugger";
const HELPER_FLAG: &str = "--nanodock-taskmgr-ifeo";
// Distinct commit magic so crashes, cancellations, or normal exit codes never masquerade as success.
const COMMITTED: u32 = 0x4E4D_0000;

/// Current IFEO takeover status for `taskmgr.exe`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskMgrTakeoverStatus {
    /// `Debugger` points to this NanoDock executable with `--open-monitor`.
    ActiveOurs,
    /// No IFEO `Debugger` value is configured for `taskmgr.exe`.
    Inactive,
    /// Another tool currently owns the IFEO `Debugger` value.
    TakenByOther(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IfeoAction {
    Install = 0,
    Uninstall = 1,
    Bypass = 2,
}

impl IfeoAction {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Install, "install"),
        (Self::Uninstall, "uninstall"),
        (Self::Bypass, "bypass"),
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Uninstall => "uninstall",
            Self::Bypass => "bypass",
        }
    }

    fn from_name(name: &OsString) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, label)| name == *label)
            .map(|(action, _)| *action)
    }

    fn exit_code(self) -> u32 {
        COMMITTED + self as u32
    }
}

/// Formats the HKLM IFEO `Debugger` command line for `exe_path`.
pub fn format_ifeo_debugger_value(exe_path: &Path) -> String {
    format!("\"{}\" {OPEN_MONITOR_FLAG}", exe_path.display())
}

fn normalize_exe_for_compare(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    stripped.replace('/', r"\").to_ascii_lowercase()
}

fn split_debugger_exe_and_args(value: &str) -> Option<(&str, &str)> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(after_quote) = trimmed.strip_prefix('"') {
        let end = after_quote.find('"')?;
        Some((&after_quote[..end], &after_quote[end + 1..]))
    } else {
        match trimmed.find(char::is_whitespace) {
            Some(idx) => Some((&trimmed[..idx], &trimmed[idx..])),
            None => Some((trimmed, "")),
        }
    }
}

/// Returns `true` iff `value` points to `exe_path` (case-insensitive) and includes `--open-monitor`.
pub fn is_debugger_pointing_to_exe(value: &str, exe_path: &Path) -> bool {
    let Some((candidate_exe, rest)) = split_debugger_exe_and_args(value) else {
        return false;
    };
    let expected = normalize_exe_for_compare(&exe_path.to_string_lossy());
    if expected.is_empty() || normalize_exe_for_compare(candidate_exe) != expected {
        return false;
    }
    rest.split_whitespace()
        .any(|tok| tok.eq_ignore_ascii_case(OPEN_MONITOR_FLAG))
}

/// Returns `true` iff `value` points to any NanoDock shell executable (`shell-app.exe` or
/// `NanoDock.exe`) with `--open-monitor`, preventing dev/release installs from backing up or
/// restoring another NanoDock copy into `NanoDockPrevDebugger`.
pub(super) fn is_any_nanodock_debugger_value(value: &str) -> bool {
    let Some((candidate_exe, rest)) = split_debugger_exe_and_args(value) else {
        return false;
    };
    let normalized = normalize_exe_for_compare(candidate_exe);
    let file_name = Path::new(&normalized)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("");
    let is_nanodock_exe = file_name == "shell-app.exe" || file_name == "nanodock.exe";
    is_nanodock_exe
        && rest
            .split_whitespace()
            .any(|tok| tok.eq_ignore_ascii_case(OPEN_MONITOR_FLAG))
}

fn is_taskmgr_target_arg(arg: &OsStr) -> bool {
    let raw = arg.to_string_lossy();
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return false;
    }
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    let normalized = stripped.replace('/', r"\");
    let leaf = Path::new(&normalized)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(normalized.as_str());
    leaf.eq_ignore_ascii_case("taskmgr.exe") || leaf.eq_ignore_ascii_case("taskmgr")
}

/// Detects Windows IFEO `taskmgr.exe` debugger redirections:
/// `<exe> --open-monitor "C:\Windows\System32\Taskmgr.exe" [extra_args...]`.
///
/// Returns `Some(extra_args)` when invoked by IFEO for `taskmgr.exe`, or `None` for explicit CLI
/// invocations like `shell-app --open-monitor` (without a `taskmgr.exe` target).
pub(super) fn parse_ifeo_taskmgr_redirect(args: &[OsString]) -> Option<Vec<OsString>> {
    if args.iter().any(|a| a == RESTORE_TASKMGR_FLAG) {
        return None;
    }
    let idx = args
        .iter()
        .position(|a| a.to_string_lossy().eq_ignore_ascii_case(OPEN_MONITOR_FLAG))?;
    let target = args.get(idx + 1)?;
    if !is_taskmgr_target_arg(target) {
        return None;
    }
    Some(args[idx + 2..].to_vec())
}

fn append_windows_cmd_arg(out: &mut String, arg: &str) {
    let needs_quotes = arg.is_empty() || arg.chars().any(|c| matches!(c, ' ' | '\t' | '"'));
    if !needs_quotes {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
}

/// Builds a mutable NUL-terminated UTF-16 command line forwarding `extra_args` (such as `/2` or
/// `/4`) to native `Taskmgr.exe`, or `None` when no extra arguments were supplied.
pub(super) fn build_taskmgr_command_line(
    taskmgr_exe: &Path,
    extra_args: &[OsString],
) -> Option<Vec<u16>> {
    if extra_args.is_empty() {
        return None;
    }
    let mut cmd = String::new();
    append_windows_cmd_arg(&mut cmd, &taskmgr_exe.to_string_lossy());
    for arg in extra_args {
        let s = arg.to_string_lossy();
        if s.contains('\0') {
            continue;
        }
        cmd.push(' ');
        append_windows_cmd_arg(&mut cmd, &s);
    }
    Some(OsStr::new(&cmd).encode_wide().chain(std::iter::once(0)).collect())
}

pub(super) fn classify_debugger_value(
    raw_value: Option<&str>,
    exe_path: &Path,
) -> TaskMgrTakeoverStatus {
    let Some(val) = raw_value.map(str::trim).filter(|s| !s.is_empty()) else {
        return TaskMgrTakeoverStatus::Inactive;
    };
    if is_debugger_pointing_to_exe(val, exe_path) {
        TaskMgrTakeoverStatus::ActiveOurs
    } else {
        TaskMgrTakeoverStatus::TakenByOther(val.to_owned())
    }
}

/// Queries the current HKLM IFEO `Debugger` status for `taskmgr.exe` without requiring admin rights.
pub fn query_taskmgr_ifeo_status() -> TaskMgrTakeoverStatus {
    let Ok(key) = LOCAL_MACHINE.open(TASKMGR_IFEO_KEY) else {
        return TaskMgrTakeoverStatus::Inactive;
    };
    let Ok(val) = key.get_string(IFEO_DEBUGGER_VALUE) else {
        return TaskMgrTakeoverStatus::Inactive;
    };
    let Ok(exe) = std::env::current_exe() else {
        let trimmed = val.trim();
        return if trimmed.is_empty() {
            TaskMgrTakeoverStatus::Inactive
        } else {
            TaskMgrTakeoverStatus::TakenByOther(trimmed.to_owned())
        };
    };
    classify_debugger_value(Some(&val), &exe)
}

fn validate_executable_path(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|s| {
            path.is_absolute()
                && !s.contains(['"', '\0', '\n', '\r'])
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                && path.is_file()
        })
        .ok_or_else(|| ShellWin32Error::InvalidState("invalid executable path for IFEO".into()))
}

fn missing_reg<T>(value: windows_core::Result<T>) -> windows_core::Result<Option<T>> {
    match value {
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(None),
        other => other.map(Some),
    }
}

/// Installs NanoDock as the HKLM IFEO `Debugger` for `taskmgr.exe` in the current process.
///
/// Requires administrator privileges. Preserves any existing third-party `Debugger` value in
/// [`TASKMGR_IFEO_BACKUP_VALUE`] before overwriting.
pub fn install_taskmgr_ifeo_local() -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|e| ShellWin32Error::InvalidState(format!("current_exe: {e}")))?;
    let _ = validate_executable_path(&exe)?;
    let key = LOCAL_MACHINE
        .create(TASKMGR_IFEO_KEY)
        .map_err(|e| ShellWin32Error::win32("LOCAL_MACHINE.create(IFEO taskmgr.exe)", e))?;
    if let Some(existing) = missing_reg(key.get_string(IFEO_DEBUGGER_VALUE))
        .map_err(|e| ShellWin32Error::win32("get_string(Debugger)", e))?
    {
        let trimmed = existing.trim();
        if !trimmed.is_empty()
            && !is_debugger_pointing_to_exe(trimmed, &exe)
            && !is_any_nanodock_debugger_value(trimmed)
        {
            key.set_string(TASKMGR_IFEO_BACKUP_VALUE, trimmed)
                .map_err(|e| ShellWin32Error::win32("set_string(NanoDockPrevDebugger)", e))?;
        }
    }
    let formatted = format_ifeo_debugger_value(&exe);
    key.set_string(IFEO_DEBUGGER_VALUE, formatted)
        .map_err(|e| ShellWin32Error::win32("set_string(Debugger)", e))?;
    Ok(())
}

/// Removes NanoDock's HKLM IFEO `Debugger` for `taskmgr.exe` in the current process.
///
/// Only mutates `Debugger` when it currently points to this executable. If a third-party backup
/// exists in [`TASKMGR_IFEO_BACKUP_VALUE`], restores it and removes the backup value.
pub fn uninstall_taskmgr_ifeo_local() -> Result<()> {
    uninstall_taskmgr_ifeo_inner(false)
}

fn uninstall_taskmgr_ifeo_inner(force: bool) -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|e| ShellWin32Error::InvalidState(format!("current_exe: {e}")))?;
    let Some(_read_probe) = missing_reg(LOCAL_MACHINE.open(TASKMGR_IFEO_KEY))
        .map_err(|e| ShellWin32Error::win32("LOCAL_MACHINE.open(IFEO taskmgr.exe)", e))?
    else {
        return Ok(());
    };
    let key = LOCAL_MACHINE
        .create(TASKMGR_IFEO_KEY)
        .map_err(|e| ShellWin32Error::win32("LOCAL_MACHINE.create(IFEO taskmgr.exe)", e))?;
    let current = missing_reg(key.get_string(IFEO_DEBUGGER_VALUE))
        .map_err(|e| ShellWin32Error::win32("get_string(Debugger)", e))?;
    let Some(current_val) = current.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        let _ = missing_reg(key.remove_value(TASKMGR_IFEO_BACKUP_VALUE));
        return Ok(());
    };
    if !force
        && !is_debugger_pointing_to_exe(current_val, &exe)
        && !is_any_nanodock_debugger_value(current_val)
    {
        return Ok(());
    }
    let backup = missing_reg(key.get_string(TASKMGR_IFEO_BACKUP_VALUE))
        .map_err(|e| ShellWin32Error::win32("get_string(NanoDockPrevDebugger)", e))?;
    if let Some(prev) = backup
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_any_nanodock_debugger_value(s))
    {
        key.set_string(IFEO_DEBUGGER_VALUE, prev)
            .map_err(|e| ShellWin32Error::win32("restore Debugger backup", e))?;
    } else {
        let _ = missing_reg(key.remove_value(IFEO_DEBUGGER_VALUE))
            .map_err(|e| ShellWin32Error::win32("remove_value(Debugger)", e))?;
    }
    let _ = missing_reg(key.remove_value(TASKMGR_IFEO_BACKUP_VALUE))
        .map_err(|e| ShellWin32Error::win32("remove_value(NanoDockPrevDebugger)", e))?;
    Ok(())
}

/// Installs IFEO takeover, elevating silently via UAC `runas` if not already an administrator.
pub fn install_taskmgr_ifeo_elevated() -> Result<()> {
    if is_current_process_elevated() {
        install_taskmgr_ifeo_local()
    } else {
        request_elevated_action(IfeoAction::Install)
    }
}

/// Uninstalls IFEO takeover, elevating silently via UAC `runas` if not already an administrator.
pub fn uninstall_taskmgr_ifeo_elevated() -> Result<()> {
    if is_current_process_elevated() {
        uninstall_taskmgr_ifeo_local()
    } else {
        request_elevated_action(IfeoAction::Uninstall)
    }
}

fn has_linked_admin_token() -> windows_core::Result<bool> {
    let token = OwnedHandle::query_process_token(unsafe { GetCurrentProcess() })?;
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let mut length = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevationType,
            Some((&raw mut kind).cast()),
            size_of_val(&kind) as u32,
            &mut length,
        )?;
    }
    Ok(kind == TokenElevationTypeLimited)
}

fn process_user_sid(process: HANDLE) -> windows_core::Result<Vec<u8>> {
    #[repr(C)]
    struct UserInfo {
        user: TOKEN_USER,
        storage: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let token = OwnedHandle::query_process_token(process)?;
    let mut info = UserInfo {
        user: TOKEN_USER::default(),
        storage: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut length = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some((&raw mut info).cast()),
            size_of_val(&info) as u32,
            &mut length,
        )?;
        let sid = info.user.User.Sid;
        Ok(std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize).to_vec())
    }
}

fn process_image_utf16(process: HANDLE) -> windows_core::Result<Vec<u16>> {
    let mut path = vec![0u16; 32768];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )?;
    }
    path.truncate(length as usize);
    Ok(path)
}

fn process_session_id(pid: u32) -> windows_core::Result<u32> {
    let mut session = 0;
    unsafe { ProcessIdToSessionId(pid, &mut session)? };
    Ok(session)
}

#[derive(PartialEq, Eq)]
struct CallerIdentity {
    session: u32,
    sid: Vec<u8>,
    image: Vec<u16>,
}

impl CallerIdentity {
    fn inspect(pid: u32, process: HANDLE) -> windows_core::Result<Self> {
        Ok(Self {
            session: process_session_id(pid)?,
            sid: process_user_sid(process)?,
            image: process_image_utf16(process)?,
        })
    }
}

fn validate_caller(pid: u32) -> windows_core::Result<()> {
    let denied = || Error::from_hresult(E_ACCESSDENIED);
    if !is_current_process_elevated() || pid == std::process::id() {
        return Err(denied());
    }
    let caller = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        .map_err(|_| denied())?;
    let current = unsafe { GetCurrentProcess() };
    if CallerIdentity::inspect(pid, caller.0)?
        != CallerIdentity::inspect(std::process::id(), current)?
    {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn parse_ifeo_helper_request(
    args: &[OsString],
) -> Option<windows_core::Result<(IfeoAction, u32)>> {
    if args.first()? != HELPER_FLAG {
        return None;
    }
    let invalid = || Error::from_hresult(E_INVALIDARG);
    let [_, action_arg, pid_arg] = args else {
        return Some(Err(invalid()));
    };
    let action = IfeoAction::from_name(action_arg);
    let pid = pid_arg
        .to_str()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&p| p != 0);
    Some(action.zip(pid).ok_or_else(invalid))
}

pub(super) fn decode_helper_exit(code: u32, expected: IfeoAction) -> windows_core::Result<()> {
    if code == expected.exit_code() {
        return Ok(());
    }
    let hr = HRESULT(code as i32);
    Err(Error::from_hresult(if hr.is_err() { hr } else { E_FAIL }))
}

fn request_elevated_action(action: IfeoAction) -> Result<()> {
    let linked = has_linked_admin_token()
        .map_err(|e| ShellWin32Error::win32("has_linked_admin_token", e))?;
    if !linked {
        return Err(ShellWin32Error::win32(
            "request_elevated_action",
            Error::from_hresult(ERROR_PRIVILEGE_NOT_HELD.to_hresult()),
        ));
    }
    let _com = ComGuard::init_sta();
    let exe = std::env::current_exe()
        .map_err(|e| ShellWin32Error::InvalidState(format!("current_exe: {e}")))?;
    let file = HSTRING::from(validate_executable_path(&exe)?);
    let args = HSTRING::from(format!(
        "{HELPER_FLAG} {} {}",
        action.as_str(),
        std::process::id()
    ));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info)
            .map_err(|e| ShellWin32Error::win32("ShellExecuteExW(runas)", e))?;
        let child = OwnedHandle::from_raw(info.hProcess)
            .ok_or_else(|| ShellWin32Error::InvalidState("elevated helper handle null".into()))?;
        if WaitForSingleObject(child.0, INFINITE) != WAIT_OBJECT_0 {
            return Err(ShellWin32Error::win32(
                "WaitForSingleObject(elevated helper)",
                Error::from_thread(),
            ));
        }
        let mut code = 0;
        GetExitCodeProcess(child.0, &mut code)
            .map_err(|e| ShellWin32Error::win32("GetExitCodeProcess", e))?;
        decode_helper_exit(code, action)
            .map_err(|e| ShellWin32Error::win32("elevated IFEO helper", e))
    }
}

/// Top-of-`main()` dispatcher for `--nanodock-taskmgr-ifeo install|uninstall <pid>`,
/// `--restore-taskmgr`, and Windows IFEO `taskmgr.exe` redirections
/// (`--open-monitor "C:\Windows\System32\Taskmgr.exe" [args...]`).
///
/// When invoked by IFEO while NanoDock is NOT running (or already shutting down), transparently
/// bypasses IFEO to launch native Windows `Taskmgr.exe` and exits instead of auto-restarting the
/// NanoDock desktop shell. Returns `Some(exit_code)` when handled and the process should exit.
pub fn dispatch_taskmgr_ifeo_helper() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(request) = parse_ifeo_helper_request(&args) {
        let code = match request {
            Ok((action, pid)) => match validate_caller(pid) {
                Ok(()) => run_elevated_action(action),
                Err(err) => err.code().0,
            },
            Err(err) => err.code().0,
        };
        return Some(code);
    }
    if args.iter().any(|arg| arg == RESTORE_TASKMGR_FLAG) {
        return Some(match uninstall_taskmgr_ifeo_elevated() {
            Ok(()) => 0,
            Err(_) => 1,
        });
    }
    if let Some(extra_args) = parse_ifeo_taskmgr_redirect(&args) {
        if super::wake::signal_open_monitor_in_running_instance() {
            return Some(0);
        }
        return Some(match launch_native_taskmgr_bypass_local(&extra_args) {
            Ok(()) => 0,
            Err(err) => {
                crate::log_warn(format!(
                    "IFEO taskmgr bypass fallback failed while NanoDock is not running: {err}"
                ));
                1
            }
        });
    }
    None
}

fn run_elevated_action(action: IfeoAction) -> i32 {
    let outcome = match action {
        IfeoAction::Install => install_taskmgr_ifeo_local(),
        IfeoAction::Uninstall => uninstall_taskmgr_ifeo_local(),
        IfeoAction::Bypass => launch_native_taskmgr_bypass_local(&[]),
    };
    match outcome {
        Ok(()) => action.exit_code() as i32,
        Err(_) => E_FAIL.0,
    }
}

fn resolve_system_taskmgr_path() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
    PathBuf::from(root).join("System32").join("Taskmgr.exe")
}

fn launch_native_taskmgr_bypass_local(extra_args: &[OsString]) -> Result<()> {
    let taskmgr = resolve_system_taskmgr_path();
    let app = HSTRING::from(taskmgr.as_os_str());
    let mut cmd_line_buf = build_taskmgr_command_line(&taskmgr, extra_args);
    let cmd_line = cmd_line_buf.as_mut().map(|buf| PWSTR(buf.as_mut_ptr()));
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    let created = unsafe {
        CreateProcessW(
            PCWSTR(app.as_ptr()),
            cmd_line,
            None,
            None,
            false,
            DEBUG_ONLY_THIS_PROCESS,
            None,
            None,
            &si,
            &mut pi,
        )
    };
    if let Err(err) = created {
        if err.code() == ERROR_ELEVATION_REQUIRED.to_hresult() && !is_current_process_elevated() {
            return request_elevated_action(IfeoAction::Bypass);
        }
        return Err(ShellWin32Error::win32(
            "CreateProcessW(Taskmgr.exe, DEBUG_ONLY_THIS_PROCESS)",
            err,
        ));
    }
    let _proc_handle = OwnedHandle::from_raw(pi.hProcess);
    let _thread_handle = OwnedHandle::from_raw(pi.hThread);
    unsafe {
        let _ = DebugSetProcessKillOnExit(false);
        DebugActiveProcessStop(pi.dwProcessId)
            .map_err(|e| ShellWin32Error::win32("DebugActiveProcessStop", e))?;
    }
    Ok(())
}

/// Launches the original Windows `Taskmgr.exe`, bypassing NanoDock's active IFEO `Debugger`
/// redirection via `CreateProcessW(DEBUG_ONLY_THIS_PROCESS)` + `DebugActiveProcessStop`.
pub fn launch_native_taskmgr_bypass() -> Result<()> {
    if query_taskmgr_ifeo_status() != TaskMgrTakeoverStatus::ActiveOurs {
        return crate::controls::open_task_manager();
    }
    launch_native_taskmgr_bypass_local(&[])
}
