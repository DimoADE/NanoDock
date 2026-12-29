//! UAC elevated file-operation helper (`OP-P1-04`) and guarded directory ACL takeover (`OP-P2-04`).
//!
//! Security boundary:
//! - Rejects drive roots, UNC/network paths, parent-traversal segments, and Windows system-critical
//!   directories (`\Windows`, `\Windows\System32`, `\Windows\SysWOW64`, `\Windows\WinSxS`,
//!   `\Program Files\WindowsApps`) before ever invoking `SetNamedSecurityInfoW` or launching UAC.
//! - Uses official `windows` crate bindings (`GetCurrentProcessToken`, `GetTokenInformation`,
//!   `GetNamedSecurityInfoW`, `SetEntriesInAclW`, `SetNamedSecurityInfoW`, `ShellExecuteExW`).

use std::ffi::c_void;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HLOCAL,
    LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT, SetEntriesInAclW,
    SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetTokenInformation, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, PWSTR};

use super::actions::to_wide_nul;

/// CLI flag passed to the elevated helper process via `ShellExecuteExW("runas")`.
pub const FILES_ELEVATED_FLAG: &str = "--files-elevated";

const UAC_WAIT_TIMEOUT_MS: u32 = 120_000;
static IPC_COUNTER: AtomicU64 = AtomicU64::new(1);

const PROTECTED_SYSTEM_PREFIXES: &[&str] = &[
    "\\windows",
    "\\windows\\system32",
    "\\windows\\syswow64",
    "\\windows\\winsxs",
    "\\program files\\windowsapps",
];

/// JSON IPC request written to a temporary file and executed by the UAC-elevated helper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ElevatedOpRequest {
    CopyItems {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        overwrite: bool,
    },
    MoveItems {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        overwrite: bool,
    },
    PermanentDelete {
        paths: Vec<PathBuf>,
    },
    TakeOwnershipAndGrantAccess {
        dir: PathBuf,
    },
}

/// JSON IPC response emitted by the elevated helper process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElevatedOpResponse {
    pub succeeded: bool,
    pub completed_count: usize,
    #[serde(default)]
    pub failed: Vec<(PathBuf, String)>,
    #[serde(default)]
    pub error: Option<String>,
}

struct LocalFreeGuard(*mut c_void);

impl Drop for LocalFreeGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Pointer was allocated by Win32 security APIs (`GetNamedSecurityInfoW` or
            // `SetEntriesInAclW`) and must be freed via `LocalFree`.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0)));
            }
        }
    }
}

struct ProcessHandleGuard(HANDLE);

impl Drop for ProcessHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle returned by `ShellExecuteExW` with `SEE_MASK_NOCLOSEPROCESS`.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct TempIpcFilesGuard {
    req_path: PathBuf,
    resp_path: PathBuf,
}

impl Drop for TempIpcFilesGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.req_path);
        let _ = fs::remove_file(&self.resp_path);
    }
}

/// Validates that `path` is a safe local directory target for ACL takeover / permission granting.
///
/// Strictly rejects:
/// - Empty, relative, or `..` parent-traversing paths
/// - UNC / network paths (`\\server\share`, `\\?\UNC\...`)
/// - Drive roots (`C:\`, `D:\`)
/// - Windows system-critical paths (`\Windows`, `\Windows\System32`, `\Windows\SysWOW64`,
///   `\Windows\WinSxS`, `\Program Files\WindowsApps`) and any descendants thereof.
pub fn validate_acl_takeover_target(path: &Path) -> io::Result<()> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ACL takeover requires an absolute local path",
        ));
    }

    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "ACL takeover rejects parent-traversal (..) segments",
                ));
            }
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::UNC(_, _)
                | Prefix::VerbatimUNC(_, _)
                | Prefix::DeviceNS(_)
                | Prefix::Verbatim(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "ACL takeover rejects UNC and device namespace paths",
                    ));
                }
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {}
            },
            _ => {}
        }
    }

    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = raw
        .strip_prefix("\\\\?\\")
        .unwrap_or(&raw)
        .trim_end_matches('\\');

    if stripped.starts_with("\\\\") {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "ACL takeover rejects UNC/network paths",
        ));
    }

    // Require `X:\<non-empty-subpath>` (rejects drive roots like `C:` or `C:\`).
    let bytes = stripped.as_bytes();
    if bytes.len() <= 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "ACL takeover rejects drive roots and non-drive paths",
        ));
    }

    let suffix_lower = stripped[2..].to_ascii_lowercase();
    if suffix_lower.is_empty() || suffix_lower == "\\" {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "ACL takeover rejects drive roots",
        ));
    }

    for protected in PROTECTED_SYSTEM_PREFIXES {
        if suffix_lower == *protected
            || suffix_lower
                .strip_prefix(*protected)
                .is_some_and(|tail| tail.starts_with('\\'))
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("ACL takeover is forbidden on protected system path: {}", path.display()),
            ));
        }
    }

    Ok(())
}

/// Grants the current Windows user inherited read/write/execute access on `dir` via
/// `GetNamedSecurityInfoW` + `SetEntriesInAclW` + `SetNamedSecurityInfoW`.
///
/// When running elevated, also attempts to assign ownership of `dir` to the current user SID
/// before updating the DACL. Always enforces [`validate_acl_takeover_target`] first.
pub fn grant_current_user_dir_access(dir: &Path) -> io::Result<()> {
    validate_acl_takeover_target(dir)?;
    if !dir.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("ACL target directory does not exist: {}", dir.display()),
        ));
    }
    if !dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("ACL target must be a directory: {}", dir.display()),
        ));
    }

    let token_buf = query_current_user_token_buffer()?;
    // SAFETY: `token_buf` was populated by `GetTokenInformation(TokenUser)` and stays alive
    // throughout this function.
    let token_user = unsafe { &*token_buf.as_ptr().cast::<TOKEN_USER>() };
    let user_sid: PSID = token_user.User.Sid;
    if user_sid.0.is_null() {
        return Err(io::Error::other("current user SID is null"));
    }

    let mut wide_dir = to_wide_nul(dir);

    // Best-effort ownership update (succeeds when elevated / holding take-ownership privilege).
    // SAFETY: `wide_dir` is NUL-terminated UTF-16 and `user_sid` points into `token_buf`.
    unsafe {
        let _ = SetNamedSecurityInfoW(
            PWSTR(wide_dir.as_mut_ptr()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(user_sid),
            None,
            None,
            None,
        );
    }

    let mut old_dacl: *mut ACL = ptr::null_mut();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Queries existing DACL for `wide_dir`; `sd` is immediately owned by `LocalFreeGuard`.
    let get_err = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(wide_dir.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut old_dacl),
            None,
            &mut sd,
        )
    };
    let _sd_guard = LocalFreeGuard(sd.0);
    if get_err != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(get_err.0 as i32));
    }

    let access_mask = (FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE).0;
    let explicit = EXPLICIT_ACCESS_W {
        grfAccessPermissions: access_mask,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        Trustee: TRUSTEE_W {
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_USER,
            ptstrName: PWSTR(user_sid.0.cast()),
            ..Default::default()
        },
    };

    let mut new_dacl: *mut ACL = ptr::null_mut();
    // SAFETY: `explicit` references `user_sid` inside `token_buf`; `new_dacl` is freed via guard.
    let acl_err = unsafe {
        SetEntriesInAclW(
            Some(&[explicit]),
            if old_dacl.is_null() {
                None
            } else {
                Some(old_dacl.cast_const())
            },
            &mut new_dacl,
        )
    };
    let _dacl_guard = LocalFreeGuard(new_dacl.cast());
    if acl_err != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(acl_err.0 as i32));
    }

    // SAFETY: Applies `new_dacl` to `wide_dir` while `_dacl_guard` keeps it allocated.
    let set_err = unsafe {
        SetNamedSecurityInfoW(
            PWSTR(wide_dir.as_mut_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(new_dacl.cast_const()),
            None,
        )
    };
    if set_err != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(set_err.0 as i32));
    }
    Ok(())
}

fn query_current_user_token_buffer() -> io::Result<Vec<u8>> {
    // Windows SDK `processthreadsapi.h` defines `GetCurrentProcessToken()` as the inline
    // pseudo-handle `(HANDLE)(LONG_PTR)-4` (Windows 8+); it does not need to be closed.
    let token = HANDLE(-4isize as *mut c_void);
    let mut needed = 0u32;
    let first = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if first.is_ok() && needed == 0 {
        return Err(io::Error::other("GetTokenInformation returned zero length"));
    }
    if let Err(err) = first {
        let code = err.code().0 as u32 & 0xFFFF;
        if code != ERROR_INSUFFICIENT_BUFFER.0 && needed == 0 {
            return Err(io::Error::other(format!(
                "GetTokenInformation(TokenUser) probe failed: {err}"
            )));
        }
    }
    let mut buf = vec![0u8; (needed as usize).max(64)];
    let mut written = 0u32;
    // SAFETY: `buf` has size >= `needed` bytes for `TOKEN_USER` + SID payload.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            buf.len() as u32,
            &mut written,
        )
    }
    .map_err(|e| io::Error::other(format!("GetTokenInformation(TokenUser) failed: {e}")))?;
    Ok(buf)
}

/// Writes an [`ElevatedOpRequest`] to a JSON IPC file.
pub fn write_elevated_request_file(path: &Path, request: &ElevatedOpRequest) -> io::Result<()> {
    let data = serde_json::to_string_pretty(request).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to serialize elevated request: {e}"),
        )
    })?;
    fs::write(path, data)
}

/// Reads an [`ElevatedOpRequest`] from a JSON IPC file.
pub fn read_elevated_request_file(path: &Path) -> io::Result<ElevatedOpRequest> {
    let data = fs::read_to_string(path)?;
    serde_json::from_str(&data).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid elevated request JSON: {e}"),
        )
    })
}

/// Writes an [`ElevatedOpResponse`] to a JSON IPC file.
pub fn write_elevated_response_file(path: &Path, response: &ElevatedOpResponse) -> io::Result<()> {
    let data = serde_json::to_string_pretty(response).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to serialize elevated response: {e}"),
        )
    })?;
    fs::write(path, data)
}

/// Reads an [`ElevatedOpResponse`] from a JSON IPC file.
pub fn read_elevated_response_file(path: &Path) -> io::Result<ElevatedOpResponse> {
    let data = fs::read_to_string(path)?;
    serde_json::from_str(&data).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid elevated response JSON: {e}"),
        )
    })
}

/// Executes an [`ElevatedOpRequest`] synchronously and returns a structured [`ElevatedOpResponse`].
#[must_use]
pub fn execute_elevated_op_request(request: &ElevatedOpRequest) -> ElevatedOpResponse {
    match request {
        ElevatedOpRequest::CopyItems {
            sources,
            dest_dir,
            overwrite,
        } => exec_copy_or_move(sources, dest_dir, *overwrite, false),
        ElevatedOpRequest::MoveItems {
            sources,
            dest_dir,
            overwrite,
        } => exec_copy_or_move(sources, dest_dir, *overwrite, true),
        ElevatedOpRequest::PermanentDelete { paths } => exec_permanent_delete(paths),
        ElevatedOpRequest::TakeOwnershipAndGrantAccess { dir } => {
            match grant_current_user_dir_access(dir) {
                Ok(()) => ElevatedOpResponse {
                    succeeded: true,
                    completed_count: 1,
                    failed: Vec::new(),
                    error: None,
                },
                Err(err) => ElevatedOpResponse {
                    succeeded: false,
                    completed_count: 0,
                    failed: vec![(dir.clone(), err.to_string())],
                    error: Some(err.to_string()),
                },
            }
        }
    }
}

/// CLI entrypoint for `--files-elevated <request.json> <response.json>`.
///
/// Returns `None` when [`FILES_ELEVATED_FLAG`] is not present in `args`.
pub fn dispatch_files_elevated_cli(args: &[String]) -> Option<i32> {
    let flag_idx = args.iter().position(|arg| arg == FILES_ELEVATED_FLAG)?;
    let Some(req_arg) = args.get(flag_idx + 1) else {
        return Some(1);
    };
    let Some(resp_arg) = args.get(flag_idx + 2) else {
        return Some(1);
    };
    let req_path = Path::new(req_arg);
    let resp_path = Path::new(resp_arg);

    let response = match read_elevated_request_file(req_path) {
        Ok(request) => execute_elevated_op_request(&request),
        Err(err) => ElevatedOpResponse {
            succeeded: false,
            completed_count: 0,
            failed: Vec::new(),
            error: Some(format!("failed to read elevated request: {err}")),
        },
    };
    if write_elevated_response_file(resp_path, &response).is_err() {
        return Some(1);
    }
    Some(if response.succeeded { 0 } else { 1 })
}

/// Launches `exe_path` elevated via Windows UAC (`ShellExecuteExW` with `"runas"` verb),
/// passing `request` over temporary JSON IPC files and returning the parsed [`ElevatedOpResponse`].
pub fn launch_elevated_op_via_uac(
    exe_path: &Path,
    request: &ElevatedOpRequest,
) -> io::Result<ElevatedOpResponse> {
    if let ElevatedOpRequest::TakeOwnershipAndGrantAccess { dir } = request {
        validate_acl_takeover_target(dir)?;
    }

    let seq = IPC_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let temp_dir = std::env::temp_dir();
    let req_path = temp_dir.join(format!("nanofiles-uac-req-{pid}-{seq}.json"));
    let resp_path = temp_dir.join(format!("nanofiles-uac-resp-{pid}-{seq}.json"));
    let _cleanup = TempIpcFilesGuard {
        req_path: req_path.clone(),
        resp_path: resp_path.clone(),
    };

    write_elevated_request_file(&req_path, request)?;

    let params = format!(
        "{FILES_ELEVATED_FLAG} \"{}\" \"{}\"",
        req_path.display(),
        resp_path.display()
    );
    let wide_verb: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();
    let wide_exe = to_wide_nul(exe_path);
    let wide_params: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();

    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(wide_verb.as_ptr()),
        lpFile: PCWSTR(wide_exe.as_ptr()),
        lpParameters: PCWSTR(wide_params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };

    // SAFETY: Wide buffers outlive `ShellExecuteExW`; returned `hProcess` is wrapped immediately.
    if let Err(err) = unsafe { ShellExecuteExW(&mut info) } {
        let win32_code = (err.code().0 as u32) & 0xFFFF;
        if win32_code == ERROR_CANCELLED.0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "UAC elevation cancelled by user",
            ));
        }
        return Err(io::Error::other(format!("ShellExecuteExW(runas) failed: {err}")));
    }

    if !info.hProcess.is_invalid() {
        let proc_guard = ProcessHandleGuard(info.hProcess);
        let timeout_ms = UAC_WAIT_TIMEOUT_MS.min(INFINITE - 1);
        // SAFETY: `proc_guard.0` is a live process handle from `ShellExecuteExW`.
        let wait = unsafe { WaitForSingleObject(proc_guard.0, timeout_ms) };
        if wait == WAIT_TIMEOUT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "elevated helper process timed out",
            ));
        }
        if wait != WAIT_OBJECT_0 {
            return Err(io::Error::other(format!(
                "WaitForSingleObject on elevated helper failed: {wait:?}"
            )));
        }
    }

    read_elevated_response_file(&resp_path)
}

fn exec_copy_or_move(
    sources: &[PathBuf],
    dest_dir: &Path,
    overwrite: bool,
    is_move: bool,
) -> ElevatedOpResponse {
    if let Err(err) = fs::create_dir_all(dest_dir) {
        return ElevatedOpResponse {
            succeeded: false,
            completed_count: 0,
            failed: vec![(dest_dir.to_path_buf(), err.to_string())],
            error: Some(err.to_string()),
        };
    }

    let mut completed_count = 0usize;
    let mut failed = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else {
            failed.push((src.clone(), "source path has no filename".to_owned()));
            continue;
        };
        let target = dest_dir.join(name);
        let outcome = if is_move {
            move_entry_recursive(src, &target, overwrite)
        } else {
            copy_entry_recursive(src, &target, overwrite)
        };
        match outcome {
            Ok(()) => completed_count += 1,
            Err(err) => failed.push((src.clone(), err.to_string())),
        }
    }
    let error = failed.first().map(|(_, msg)| msg.clone());
    ElevatedOpResponse {
        succeeded: failed.is_empty(),
        completed_count,
        failed,
        error,
    }
}

fn exec_permanent_delete(paths: &[PathBuf]) -> ElevatedOpResponse {
    let mut completed_count = 0usize;
    let mut failed = Vec::new();
    for path in paths {
        let res = match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_dir() => fs::remove_dir_all(path),
            Ok(_) => fs::remove_file(path),
            Err(err) => Err(err),
        };
        match res {
            Ok(()) => completed_count += 1,
            Err(err) => failed.push((path.clone(), err.to_string())),
        }
    }
    let error = failed.first().map(|(_, msg)| msg.clone());
    ElevatedOpResponse {
        succeeded: failed.is_empty(),
        completed_count,
        failed,
        error,
    }
}

fn move_entry_recursive(src: &Path, dst: &Path, overwrite: bool) -> io::Result<()> {
    if dst.exists() {
        if !overwrite {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("destination already exists: {}", dst.display()),
            ));
        }
        remove_existing_target(dst)?;
    }
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_entry_recursive(src, dst, overwrite)?;
    remove_existing_target(src)
}

fn copy_entry_recursive(src: &Path, dst: &Path, overwrite: bool) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_entry_recursive(&entry.path(), &dst.join(entry.file_name()), overwrite)?;
        }
        Ok(())
    } else {
        if dst.exists() && !overwrite {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("destination already exists: {}", dst.display()),
            ));
        }
        fs::copy(src, dst)?;
        Ok(())
    }
}

fn remove_existing_target(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}
