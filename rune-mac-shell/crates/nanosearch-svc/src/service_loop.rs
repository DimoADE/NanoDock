//! Windows Service Control Manager (SCM) lifecycle, `--install` / `--uninstall`,
//! `--console` debug runner, and `SERVICE_CONTROL_DEVICEEVENT` volume removal handler.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shell_search::ipc::{PIPE_NAME, SERVICE_NAME};
use windows::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_NOT_ACTIVE, HANDLE, NO_ERROR,
};
use windows::Win32::Storage::FileSystem::{DELETE, GetVolumeNameForVolumeMountPointW};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, RegisterServiceCtrlHandlerExW, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE, SC_STATUS_PROCESS_INFO, SERVICE_ACCEPT_SHUTDOWN,
    SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONTROL_DEVICEEVENT, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN,
    SERVICE_CONTROL_STOP, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE,
    SERVICE_STATUS_HANDLE, SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOP_PENDING,
    SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    StartServiceCtrlDispatcherW, StartServiceW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DBT_DEVICEQUERYREMOVE, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_DEVICEINTERFACE, DBT_DEVTYP_VOLUME,
    DEV_BROADCAST_DEVICEINTERFACE_W, DEV_BROADCAST_HDR, DEV_BROADCAST_VOLUME,
    DEVICE_NOTIFY_SERVICE_HANDLE, HDEVNOTIFY, RegisterDeviceNotificationW,
    UnregisterDeviceNotification,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::pipe_server::PipeServer;
use crate::security::encode_wide;
use crate::volume_actor::StubLiveVolumeSource;

const SERVICE_DISPLAY_NAME: &str = "NanoDock NanoSearch Indexing Service";
const SERVICE_DESCRIPTION_TEXT: &str =
    "Read-only NTFS/ReFS MFT and USN Journal proxy for NanoDock NanoSearch.";

/// Standard Windows `GUID_DEVINTERFACE_VOLUME` (`{53F5630D-B6BF-11D0-94F2-00A0C91EFB8B}`).
const GUID_DEVINTERFACE_VOLUME: GUID = GUID::from_u128(0x53f5630d_b6bf_11d0_94f2_00a0c91efb8b);

struct ActiveServiceContext {
    status_handle: SERVICE_STATUS_HANDLE,
    server: Arc<PipeServer>,
}

// SAFETY: `SERVICE_STATUS_HANDLE` is an opaque SCM handle safe to pass to `SetServiceStatus`
// from any thread; `PipeServer` is `Send + Sync`.
unsafe impl Send for ActiveServiceContext {}
unsafe impl Sync for ActiveServiceContext {}

static ACTIVE_SERVICE: Mutex<Option<Arc<ActiveServiceContext>>> = Mutex::new(None);

/// RAII wrapper for `SC_HANDLE`.
struct OwnedScHandle(SC_HANDLE);

impl OwnedScHandle {
    fn new(handle: SC_HANDLE) -> io::Result<Self> {
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    #[inline]
    fn raw(&self) -> SC_HANDLE {
        self.0
    }
}

impl Drop for OwnedScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Exclusively owned SCM/service handle.
            let _ = unsafe { CloseServiceHandle(self.0) };
        }
    }
}

/// RAII wrapper for `HDEVNOTIFY`.
struct OwnedDeviceNotify(HDEVNOTIFY);

impl Drop for OwnedDeviceNotify {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Registered via `RegisterDeviceNotificationW`.
            let _ = unsafe { UnregisterDeviceNotification(self.0) };
        }
    }
}

/// Registers (or opens existing) `NanoSearchService` in SCM and starts it.
pub fn install_service() -> io::Result<()> {
    let exe_path = std::env::current_exe()?;
    let bin_path = format!("\"{}\"", exe_path.display());

    // SAFETY: Connecting to local SCM with service creation rights (requires elevation).
    let scm = OwnedScHandle::new(
        unsafe {
            OpenSCManagerW(
                PCWSTR::null(),
                PCWSTR::null(),
                SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE,
            )
        }
        .map_err(win_err)?,
    )?;

    let wide_name = encode_wide(SERVICE_NAME);
    let svc = match unsafe { OpenServiceW(scm.raw(), PCWSTR(wide_name.as_ptr()), SERVICE_ALL_ACCESS) }
    {
        Ok(existing) => OwnedScHandle::new(existing)?,
        Err(_) => create_new_service(scm.raw(), &wide_name, &bin_path)?,
    };

    apply_service_description(svc.raw());

    // SAFETY: Starting the registered service with no extra arguments.
    if let Err(err) = unsafe { StartServiceW(svc.raw(), None) }
        && err.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult()
    {
        return Err(win_err(err));
    }
    Ok(())
}

fn create_new_service(scm: SC_HANDLE, wide_name: &[u16], bin_path: &str) -> io::Result<OwnedScHandle> {
    let wide_display = encode_wide(SERVICE_DISPLAY_NAME);
    let wide_bin: Vec<u16> = std::ffi::OsStr::new(bin_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: All strings are NUL-terminated UTF-16 and live for the duration of `CreateServiceW`.
    let handle = unsafe {
        CreateServiceW(
            scm,
            PCWSTR(wide_name.as_ptr()),
            PCWSTR(wide_display.as_ptr()),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            PCWSTR(wide_bin.as_ptr()),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .map_err(win_err)?;
    OwnedScHandle::new(handle)
}

fn apply_service_description(svc: SC_HANDLE) {
    let mut wide_desc = encode_wide(SERVICE_DESCRIPTION_TEXT);
    let desc = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(wide_desc.as_mut_ptr()),
    };
    // SAFETY: `desc` points to `wide_desc` for the duration of the call.
    let _ = unsafe {
        ChangeServiceConfig2W(
            svc,
            SERVICE_CONFIG_DESCRIPTION,
            Some((&desc as *const SERVICE_DESCRIPTIONW).cast::<c_void>()),
        )
    };
}

/// Stops (if running) and deletes `NanoSearchService` from SCM. Idempotent if not installed.
pub fn uninstall_service() -> io::Result<()> {
    // SAFETY: Opening local SCM to stop and delete the service.
    let scm = OwnedScHandle::new(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(win_err)?,
    )?;

    let wide_name = encode_wide(SERVICE_NAME);
    let access = SERVICE_STOP | SERVICE_QUERY_STATUS | DELETE.0;
    let svc = match unsafe { OpenServiceW(scm.raw(), PCWSTR(wide_name.as_ptr()), access) } {
        Ok(h) => OwnedScHandle::new(h)?,
        Err(err) if err.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => return Ok(()),
        Err(err) => return Err(win_err(err)),
    };

    let mut status = SERVICE_STATUS::default();
    if let Err(err) = unsafe { ControlService(svc.raw(), SERVICE_CONTROL_STOP, &mut status) }
        && err.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult()
    {
        return Err(win_err(err));
    }

    wait_until_stopped(svc.raw(), Duration::from_secs(5));
    // SAFETY: Deletes the service entry once stopped.
    unsafe { DeleteService(svc.raw()) }.map_err(win_err)?;
    Ok(())
}

fn wait_until_stopped(svc: SC_HANDLE, max_wait: Duration) {
    let deadline = Instant::now() + max_wait;
    let mut buf = [0u8; size_of::<SERVICE_STATUS_PROCESS>()];
    let mut needed = 0u32;
    while Instant::now() < deadline {
        let ok = unsafe {
            QueryServiceStatusEx(svc, SC_STATUS_PROCESS_INFO, Some(&mut buf), &mut needed)
        };
        if ok.is_err() {
            break;
        }
        // SAFETY: Buffer contains `SERVICE_STATUS_PROCESS`.
        let info = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<SERVICE_STATUS_PROCESS>()) };
        if info.dwCurrentState == SERVICE_STOPPED {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Runs the Named Pipe server interactively in the foreground console (`--console`).
pub fn run_console() -> io::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    let source = Arc::new(StubLiveVolumeSource::new());
    let server = Arc::new(PipeServer::new(PIPE_NAME, source, Arc::clone(&stop))?);

    eprintln!(
        "nanosearch-svc running in console mode on {PIPE_NAME} (press Enter or Ctrl+C to stop)"
    );
    let stdin_server = Arc::clone(&server);
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        stdin_server.request_stop();
    });

    server.run()
}

/// Connects to the Windows Service Control Manager and runs `service_main`.
pub fn run_as_windows_service() -> io::Result<()> {
    let mut wide_name = encode_wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(wide_name.as_mut_ptr()),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: `table` is properly null-terminated and lives until `StartServiceCtrlDispatcherW` returns.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.map_err(win_err)
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
    let wide_name = encode_wide(SERVICE_NAME);
    // SAFETY: Registers our SCM control handler callback.
    let Ok(status_handle) = (unsafe {
        RegisterServiceCtrlHandlerExW(
            PCWSTR(wide_name.as_ptr()),
            Some(service_ctrl_handler),
            None,
        )
    }) else {
        return;
    };

    report_status(status_handle, SERVICE_START_PENDING, 0, 0);

    let stop = Arc::new(AtomicBool::new(false));
    let source = Arc::new(StubLiveVolumeSource::new());
    let server = match PipeServer::new(PIPE_NAME, source, stop) {
        Ok(s) => Arc::new(s.with_production_idle_wait()),
        Err(_) => {
            report_status(status_handle, SERVICE_STOPPED, 0, 1);
            return;
        }
    };

    let ctx = Arc::new(ActiveServiceContext {
        status_handle,
        server: Arc::clone(&server),
    });
    {
        let mut slot = ACTIVE_SERVICE.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(Arc::clone(&ctx));
    }

    let _dev_notify = register_volume_notifications(status_handle);
    report_status(
        status_handle,
        SERVICE_RUNNING,
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
        0,
    );

    let exit_code = u32::from(server.run().is_err());

    {
        let mut slot = ACTIVE_SERVICE.lock().unwrap_or_else(|e| e.into_inner());
        *slot = None;
    }
    report_status(status_handle, SERVICE_STOPPED, 0, exit_code);
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    event_type: u32,
    event_data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    let active = {
        let slot = ACTIVE_SERVICE.lock().unwrap_or_else(|e| e.into_inner());
        slot.clone()
    };

    match control {
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            if let Some(ctx) = active {
                report_status(ctx.status_handle, SERVICE_STOP_PENDING, 0, 0);
                ctx.server.request_stop();
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_DEVICEEVENT => {
            if let Some(ctx) = active {
                handle_device_event(&ctx.server, event_type, event_data);
            }
            NO_ERROR.0
        }
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

fn handle_device_event(server: &PipeServer, event_type: u32, event_data: *const c_void) {
    if event_type != DBT_DEVICEQUERYREMOVE && event_type != DBT_DEVICEREMOVECOMPLETE {
        return;
    }
    if event_data.is_null() {
        server.notify_all_volumes_removed();
        return;
    }

    // SAFETY: SCM guarantees `event_data` starts with `DEV_BROADCAST_HDR` for volume events.
    let hdr = unsafe { std::ptr::read_unaligned(event_data.cast::<DEV_BROADCAST_HDR>()) };
    if hdr.dbch_devicetype == DBT_DEVTYP_VOLUME {
        let vol = unsafe { std::ptr::read_unaligned(event_data.cast::<DEV_BROADCAST_VOLUME>()) };
        let letters = decode_drive_mask(vol.dbcv_unitmask);
        let mut notified_any = false;
        for letter in letters {
            if let Some(guid) = resolve_volume_guid_for_drive(letter) {
                server.notify_volume_removed(&guid);
                notified_any = true;
            }
        }
        if !notified_any {
            server.notify_all_volumes_removed();
        }
    } else if hdr.dbch_devicetype == DBT_DEVTYP_DEVICEINTERFACE {
        if let Some(name) = extract_device_interface_name(event_data, hdr.dbch_size as usize) {
            server.notify_volume_removed(&name);
        }
        if event_type == DBT_DEVICEQUERYREMOVE {
            // Release all volume handles eagerly so Windows safe-eject never fails.
            server.notify_all_volumes_removed();
        }
    }
}

/// Decodes a Win32 `DEV_BROADCAST_VOLUME::dbcv_unitmask` bitmask into drive letters (`'A'..='Z'`).
pub fn decode_drive_mask(unitmask: u32) -> Vec<char> {
    let mut out = Vec::new();
    for bit in 0..26u8 {
        if (unitmask & (1u32 << bit)) != 0 {
            out.push((b'A' + bit) as char);
        }
    }
    out
}

fn resolve_volume_guid_for_drive(drive_letter: char) -> Option<String> {
    let mount = format!("{drive_letter}:\\");
    let wide_mount = encode_wide(&mount);
    let mut guid_buf = [0u16; 64];
    // SAFETY: `wide_mount` is NUL-terminated and `guid_buf` is large enough for `\\?\Volume{...}\`.
    unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(wide_mount.as_ptr()), &mut guid_buf) }.ok()?;
    let nul = guid_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(guid_buf.len());
    Some(String::from_utf16_lossy(&guid_buf[..nul]))
}

fn extract_device_interface_name(event_data: *const c_void, total_bytes: usize) -> Option<String> {
    let header_offset = std::mem::offset_of!(DEV_BROADCAST_DEVICEINTERFACE_W, dbcc_name);
    if total_bytes <= header_offset {
        return None;
    }
    let max_u16 = (total_bytes - header_offset) / 2;
    // SAFETY: `total_bytes` bounds the `dbcc_name` UTF-16 buffer within `event_data`.
    let name_ptr = unsafe { event_data.cast::<u8>().add(header_offset).cast::<u16>() };
    let mut units = Vec::with_capacity(max_u16);
    for idx in 0..max_u16 {
        let ch = unsafe { std::ptr::read_unaligned(name_ptr.add(idx)) };
        if ch == 0 {
            break;
        }
        units.push(ch);
    }
    if units.is_empty() {
        None
    } else {
        Some(String::from_utf16_lossy(&units))
    }
}

fn register_volume_notifications(status_handle: SERVICE_STATUS_HANDLE) -> Option<OwnedDeviceNotify> {
    let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
        dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
        dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
        dbcc_reserved: 0,
        dbcc_classguid: GUID_DEVINTERFACE_VOLUME,
        dbcc_name: [0],
    };
    // SAFETY: `status_handle` is a valid `SERVICE_STATUS_HANDLE` and `filter` is properly sized.
    let notify = unsafe {
        RegisterDeviceNotificationW(
            HANDLE(status_handle.0),
            (&filter as *const DEV_BROADCAST_DEVICEINTERFACE_W).cast::<c_void>(),
            DEVICE_NOTIFY_SERVICE_HANDLE,
        )
    }
    .ok()?;
    Some(OwnedDeviceNotify(notify))
}

fn report_status(
    status_handle: SERVICE_STATUS_HANDLE,
    state: SERVICE_STATUS_CURRENT_STATE,
    controls_accepted: u32,
    exit_code: u32,
) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls_accepted,
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 0,
    };
    // SAFETY: `status_handle` was obtained from `RegisterServiceCtrlHandlerExW`.
    let _ = unsafe { SetServiceStatus(status_handle, &status) };
}

fn win_err(err: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(err.code().0)
}
