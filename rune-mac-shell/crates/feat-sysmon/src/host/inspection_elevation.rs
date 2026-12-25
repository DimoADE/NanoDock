//! The caller owns an unnamed, page-file backed section. Only the helper duplicates it.
//! The command line carries a caller PID and handle, never a path or diagnostic data.

use std::ffi::OsString;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use shell_win32::{ComGuard, OwnedHandle, is_current_process_elevated};
use windows::Win32::{
    Foundation::{
        DUPLICATE_SAME_ACCESS, DuplicateHandle, E_ACCESSDENIED, E_FAIL, ERROR_CANCELLED,
        ERROR_PRIVILEGE_NOT_HELD, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    },
    System::{
        Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            PAGE_READWRITE, UnmapViewOfFile,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetCurrentProcess, GetExitCodeProcess, PROCESS_DUP_HANDLE, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, WaitForSingleObject,
        },
    },
    UI::{
        Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_HIDE,
    },
};
use windows_core::{Error, HRESULT, HSTRING, PCWSTR, PWSTR, Result, w};

use crate::ui::InspectorAccess;

use super::inspection::{Snapshot, collect};
use super::inspection_task;

const HELPER: &str = "--nanomonitor-inspect";
const CONFIGURE: &str = "--nanomonitor-authorization";
const CONFIGURED: u32 = 0x4D00_0000;
const CAPACITY: usize = 4 * 1024 * 1024;
const SUCCESS: u32 = 0x4E00_0000;
const TARGET_CHANGED: u32 = 0x4F00_0000;

struct View(MEMORY_MAPPED_VIEW_ADDRESS);

impl View {
    // The last aligned word is published after the reader has written the full reply.
    fn completion(&self) -> &AtomicU32 {
        unsafe { AtomicU32::from_ptr(self.0.Value.byte_add(CAPACITY - 4).cast()) }
    }

    fn map(mapping: &OwnedHandle) -> Option<Self> {
        let view = unsafe { MapViewOfFile(mapping.0, FILE_MAP_WRITE, 0, 0, CAPACITY) };
        if view.Value.is_null() {
            None
        } else {
            Some(Self(view))
        }
    }

    // Copy across the process boundary, never borrow shared memory as a Rust reference.
    fn write(&self, bytes: &[u8]) -> Option<()> {
        if bytes.len() > CAPACITY - 4 {
            return None;
        }
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), self.0.Value.cast(), bytes.len()) };
        Some(())
    }

    fn read(&self, length: usize) -> Option<Vec<u8>> {
        if length > CAPACITY - 4 {
            return None;
        }
        let mut bytes = vec![0; length];
        unsafe { ptr::copy_nonoverlapping(self.0.Value.cast(), bytes.as_mut_ptr(), length) };
        Some(bytes)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let _ = unsafe { UnmapViewOfFile(self.0) };
    }
}

fn prepare(pid: u32, created: u64) -> Option<(OwnedHandle, View)> {
    let mapping = OwnedHandle::from_raw(unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            None,
            PAGE_READWRITE,
            0,
            CAPACITY as u32,
            None,
        )
        .ok()?
    })?;
    let view = View::map(&mapping)?;
    let mut header = [0u8; 20];
    header[..8].copy_from_slice(b"NanoInsp");
    header[8..12].copy_from_slice(&pid.to_le_bytes());
    header[12..].copy_from_slice(&created.to_le_bytes());
    view.write(&header)?;
    Some((mapping, view))
}

pub(super) fn request(pid: u32, created: u64) -> Snapshot {
    let (mapping, view) = prepare(pid, created).ok_or(InspectorAccess::Failed)?;
    let code = run_as_admin(format!(
        "{HELPER} {} {}",
        std::process::id(),
        mapping.0.0 as usize
    ))
    .map_err(|err| {
        if err.code() == ERROR_CANCELLED.to_hresult() {
            InspectorAccess::Cancelled
        } else {
            InspectorAccess::Failed
        }
    })?;
    decode(&view, code, pid, created)
}

pub(super) fn request_authorized(pid: u32, created: u64) -> Snapshot {
    let (mapping, view) = prepare(pid, created).ok_or(InspectorAccess::Failed)?;
    inspection_task::launch(mapping.0.0 as usize).map_err(|_| InspectorAccess::Failed)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let code = view.completion().load(Ordering::Acquire);
        if code != 0 {
            return decode(&view, code, pid, created);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(InspectorAccess::Failed)
}

pub(super) fn configure(enable: bool) -> Result<()> {
    if is_current_process_elevated() {
        return inspection_task::configure(enable);
    }
    let operation = if enable { "enable" } else { "disable" };
    let code = run_as_admin(format!("{CONFIGURE} {operation} {}", std::process::id()))?;
    if code == CONFIGURED {
        return Ok(());
    }
    let hr = HRESULT(code as i32);
    Err(Error::from_hresult(if hr.is_err() { hr } else { E_FAIL }))
}

fn run_as_admin(arguments: String) -> Result<u32> {
    let _com = ComGuard::init_sta();
    let exe = HSTRING::from(std::env::current_exe()?.as_os_str());
    let args = HSTRING::from(arguments);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }?;
    let child = OwnedHandle::from_raw(info.hProcess).ok_or(E_FAIL)?;
    let mut code = 0;
    // The timeout starts after the user has responded to Windows.
    unsafe {
        if WaitForSingleObject(child.0, 30_000) != WAIT_OBJECT_0 {
            return Err(E_FAIL.into());
        }
        GetExitCodeProcess(child.0, &mut code)?;
    }
    Ok(code)
}

fn decode(view: &View, code: u32, pid: u32, created: u64) -> Snapshot {
    if code == TARGET_CHANGED {
        return Err(InspectorAccess::TargetChanged);
    }
    let failed = InspectorAccess::Failed;
    let len = code.checked_sub(SUCCESS).ok_or(failed)?;
    let bytes = view.read(len as usize).ok_or(failed)?;
    let data: shell_sysmon::ProcessInspectorData =
        serde_json::from_slice(&bytes).map_err(|_| failed)?;
    if (data.pid, data.creation_time_100ns) != (pid, created) {
        return Err(InspectorAccess::TargetChanged);
    }
    Ok(data)
}

fn identity(pid: u32, process: HANDLE) -> Option<(u32, Vec<u16>)> {
    let mut session = 0;
    let mut image = vec![0u16; 32768];
    let mut len = image.len() as u32;
    unsafe {
        ProcessIdToSessionId(pid, &mut session).ok()?;
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
    }
    image.truncate(len as usize);
    Some((session, image))
}

fn open_request(caller_pid: u32, handle: usize, approved: Option<&str>) -> Option<View> {
    if caller_pid == std::process::id() {
        return None;
    }
    let caller = OwnedHandle::open_process(
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_DUP_HANDLE,
        false,
        caller_pid,
    )
    .ok()?;
    let current = unsafe { GetCurrentProcess() };
    let (session, image) = identity(caller_pid, caller.0)?;
    let (current_session, current_image) = identity(std::process::id(), current)?;
    if session != current_session {
        return None;
    }
    if let Some(source) = approved {
        if !String::from_utf16(&image)
            .ok()?
            .eq_ignore_ascii_case(source)
            || inspection_task::user_sid(caller.0).ok()?
                != inspection_task::user_sid(current).ok()?
        {
            return None;
        }
    } else if image != current_image {
        return None;
    }
    let mut mapping = HANDLE::default();
    unsafe {
        DuplicateHandle(
            caller.0,
            HANDLE(handle as *mut _),
            current,
            &mut mapping,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
        .ok()?;
    }
    View::map(&OwnedHandle::from_raw(mapping)?)
}

fn respond(view: &View) -> Option<u32> {
    let header = view.read(20)?;
    let pid = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let created = u64::from_le_bytes(header[12..].try_into().ok()?);
    if &header[..8] != b"NanoInsp" || pid <= 4 || created == 0 {
        return None;
    }
    let Ok(data) = collect(pid, created) else {
        return Some(TARGET_CHANGED);
    };
    let bytes = serde_json::to_vec(&data).ok()?;
    view.write(&bytes)?;
    Some(SUCCESS + bytes.len() as u32)
}

fn run(args: &[OsString]) -> Option<u32> {
    if !is_current_process_elevated() {
        return None;
    }
    let [caller, handle] = args else { return None };
    let view = open_request(
        caller.to_str()?.parse().ok()?,
        handle.to_str()?.parse().ok()?,
        None,
    )?;
    respond(&view)
}

fn configure_for_caller(args: &[OsString]) -> Result<()> {
    let [operation, pid] = args else {
        return Err(E_ACCESSDENIED.into());
    };
    let enable = match operation.to_str() {
        Some("enable") => true,
        Some("disable") => false,
        _ => return Err(E_ACCESSDENIED.into()),
    };
    let pid: u32 = pid
        .to_str()
        .and_then(|s| s.parse().ok())
        .ok_or(E_ACCESSDENIED)?;
    if !is_current_process_elevated() || pid == std::process::id() {
        return Err(E_ACCESSDENIED.into());
    }
    let caller = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        .map_err(|_| Error::from_hresult(E_ACCESSDENIED))?;
    let current = unsafe { GetCurrentProcess() };
    if identity(pid, caller.0).ok_or(E_ACCESSDENIED)?
        != identity(std::process::id(), current).ok_or(E_ACCESSDENIED)?
    {
        return Err(E_ACCESSDENIED.into());
    }
    if inspection_task::user_sid(caller.0)? != inspection_task::user_sid(current)? {
        return Err(ERROR_PRIVILEGE_NOT_HELD.to_hresult().into());
    }
    inspection_task::configure(enable)
}

fn run_authorized(args: &[OsString]) -> Option<u32> {
    let [key] = args else { return None };
    if !is_current_process_elevated() {
        return None;
    }
    let (caller, handle) = key.to_str()?.split_once(':')?;
    let source = inspection_task::approved_source().ok()?;
    let view = open_request(caller.parse().ok()?, handle.parse().ok()?, Some(&source))?;
    let code = respond(&view).unwrap_or(1);
    view.completion().store(code, Ordering::Release);
    Some(code)
}

/// Dispatches elevated/authorized NanoMonitor inspection helper CLI invocations
/// (`--nanomonitor-inspect`, `--nanomonitor-authorized-inspection`,
/// `--nanomonitor-authorization`, `--nanomonitor-revoke-on-uninstall`).
///
/// Returns `Some(exit_code)` if the current process was launched as a helper, or `None` for
/// normal shell startup.
pub fn dispatch_inspection_helper() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let flag = args.next()?;
    match flag.to_str()? {
        "--nanomonitor-revoke-on-uninstall" => {
            if inspection_task::enabled().unwrap_or(false) {
                return Some(i32::from(configure(false).is_err()));
            }
            Some(0)
        }
        HELPER => Some(run(&args.collect::<Vec<_>>()).unwrap_or(1) as i32),
        inspection_task::READER => {
            Some(run_authorized(&args.collect::<Vec<_>>()).unwrap_or(1) as i32)
        }
        CONFIGURE => Some(match configure_for_caller(&args.collect::<Vec<_>>()) {
            Ok(()) => CONFIGURED as i32,
            Err(error) => error.code().0,
        }),
        _ => None,
    }
}

/// Semantic alias for [`dispatch_inspection_helper`] for top-level `shell-app` startup.
#[inline]
pub fn run_authorized_inspection_if_requested() -> Option<i32> {
    dispatch_inspection_helper()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_round_trip_between_two_copies_of_the_test_binary() {
        // Exercise the actual cross-process mapping without prompting for UAC in tests.
        const CHILD: &str = "NANOMONITOR_TEST_INSPECT_MAPPING";
        if let Ok(value) = std::env::var(CHILD) {
            let (caller, handle) = value.split_once(' ').unwrap();
            let view =
                open_request(caller.parse().unwrap(), handle.parse().unwrap(), None).unwrap();
            std::process::exit(respond(&view).unwrap() as i32);
        }
        let pid = std::process::id();
        let created = shell_win32::query_process_creation_time_100ns(pid).unwrap();
        let (mapping, view) = prepare(pid, created).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(CHILD, format!("{pid} {}", mapping.0.0 as usize))
            .status()
            .unwrap();
        let code = status.code().unwrap() as u32;
        assert_eq!(decode(&view, code, pid, created).unwrap().pid, pid);
        assert_eq!(
            decode(&view, code, pid, created + 1),
            Err(InspectorAccess::TargetChanged)
        );
        assert!(decode(&view, 0, pid, created).is_err());
        assert!(decode(&view, SUCCESS + CAPACITY as u32 + 1, pid, created).is_err());
    }

    #[test]
    fn authorized_reader_checks_source_and_signals_only_its_own_mapping() {
        const CHILD: &str = "NANOMONITOR_TEST_AUTHORIZED";
        if let Ok(value) = std::env::var(CHILD) {
            let (caller, handle) = value.split_once(':').unwrap();
            let caller = caller.parse().unwrap();
            let handle = handle.parse().unwrap();
            let source = std::env::current_exe().unwrap();
            assert!(open_request(caller, handle, Some("wrong.exe")).is_none());
            let view = open_request(caller, handle, source.to_str()).unwrap();
            view.completion()
                .store(respond(&view).unwrap(), Ordering::Release);
            return;
        }
        let pid = std::process::id();
        let created = shell_win32::query_process_creation_time_100ns(pid).unwrap();
        let (mapping, view) = prepare(pid, created).unwrap();
        assert_eq!(view.completion().load(Ordering::Acquire), 0);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(CHILD, format!("{pid}:{}", mapping.0.0 as usize))
            .status()
            .unwrap();
        assert!(status.success());
        let code = view.completion().load(Ordering::Acquire);
        assert_eq!(decode(&view, code, pid, created).unwrap().pid, pid);
    }

    #[test]
    fn rejects_invalid_requests_and_reused_pids() {
        assert!(configure_for_caller(&["other".into(), "1".into()]).is_err());
        assert!(run_authorized(&["bad".into()]).is_none());
        assert!(run(&[]).is_none());
        assert!(run(&["1".into(), "path".into()]).is_none());
        let (_mapping, view) = prepare(4, 0).unwrap();
        assert!(respond(&view).is_none());
        let (_mapping, view) = prepare(std::process::id(), 1).unwrap();
        assert_eq!(respond(&view), Some(TARGET_CHANGED));
    }
}
