//! Windows Service Control Manager (SCM) enumeration and safe start/stop controls.
//!
//! Uses RAII [`OwnedScHandle`] guards to guarantee zero handle leaks and caches service
//! startup types (`QueryServiceConfigW`) across ticks to avoid per-tick SCM overhead.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use shell_win32::pcwstr_to_string;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_NOT_ACTIVE,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
    OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW, SC_ENUM_PROCESS_INFO,
    SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACCEPT_STOP,
    SERVICE_AUTO_START, SERVICE_BOOT_START, SERVICE_CONTINUE_PENDING, SERVICE_CONTROL_STOP,
    SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_PAUSE_PENDING, SERVICE_PAUSED,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
    SERVICE_START_PENDING, SERVICE_STATE_ALL, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOP_PENDING,
    SERVICE_STOPPED, SERVICE_SYSTEM_START, SERVICE_WIN32, StartServiceW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::model::{SystemServiceRow, WindowsServiceStatus};

const START_TYPE_CACHE_TTL: Duration = Duration::from_secs(60);

struct OwnedScHandle(SC_HANDLE);

impl Drop for OwnedScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }
}

#[derive(Default)]
struct ServiceStartTypeCache {
    start_types: HashMap<String, String>,
    last_full_refresh: Option<Instant>,
}

static SERVICE_START_TYPE_CACHE: OnceLock<Mutex<ServiceStartTypeCache>> = OnceLock::new();

fn start_type_cache() -> &'static Mutex<ServiceStartTypeCache> {
    SERVICE_START_TYPE_CACHE.get_or_init(|| Mutex::new(ServiceStartTypeCache::default()))
}

/// Enumerates all Win32 services (running and stopped) from Service Control Manager.
pub fn query_system_services() -> Vec<SystemServiceRow> {
    let Ok(scm_raw) = (unsafe { OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) }) else {
        return Vec::new();
    };
    let scm = OwnedScHandle(scm_raw);
    let Some((buf, count)) = enum_all_win32_services(&scm) else {
        return Vec::new();
    };

    let entries = unsafe {
        std::slice::from_raw_parts(
            buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
            count as usize,
        )
    };
    let mut rows = Vec::with_capacity(entries.len());
    let mut cache = start_type_cache().lock().unwrap_or_else(|e| e.into_inner());
    let cache_expired = cache
        .last_full_refresh
        .is_none_or(|t| t.elapsed() >= START_TYPE_CACHE_TTL);
    if cache_expired {
        cache.start_types.clear();
        cache.last_full_refresh = Some(Instant::now());
    }

    for svc in entries {
        let name = unsafe { pcwstr_to_string(PCWSTR(svc.lpServiceName.0)) };
        let display_name = unsafe { pcwstr_to_string(PCWSTR(svc.lpDisplayName.0)) };
        let status = decode_service_status(svc.ServiceStatusProcess.dwCurrentState.0);
        let pid = svc.ServiceStatusProcess.dwProcessId;
        let accepts_stop = (svc.ServiceStatusProcess.dwControlsAccepted & SERVICE_ACCEPT_STOP) != 0;

        let start_type = if let Some(cached) = cache.start_types.get(&name) {
            cached.clone()
        } else {
            let queried = query_service_start_type(&scm, &name);
            cache.start_types.insert(name.clone(), queried.clone());
            queried
        };

        let can_control = match status {
            WindowsServiceStatus::Running => accepts_stop,
            WindowsServiceStatus::Stopped => start_type != "已禁用",
            _ => false,
        };
        rows.push(SystemServiceRow {
            name,
            display_name,
            status,
            pid,
            start_type,
            can_control,
        });
    }
    drop(cache);

    rows.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

/// Starts a Windows service by its internal service name.
pub fn start_windows_service(service_name: &str) -> Result<(), String> {
    if service_name.trim().is_empty() {
        return Err("服务名称不能为空".to_string());
    }
    let scm_raw = unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }
        .map_err(|e| format_scm_error("连接服务管理器", service_name, &e))?;
    let scm = OwnedScHandle(scm_raw);
    let wide_name = HSTRING::from(service_name);
    let svc_raw =
        unsafe { OpenServiceW(scm.0, &wide_name, SERVICE_START | SERVICE_QUERY_STATUS) }
            .map_err(|e| format_scm_error("启动服务", service_name, &e))?;
    let svc = OwnedScHandle(svc_raw);

    match unsafe { StartServiceW(svc.0, None) } {
        Ok(()) => Ok(()),
        Err(err) if err.code() == ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => Ok(()),
        Err(err) => Err(format_scm_error("启动服务", service_name, &err)),
    }
}

/// Requests a running Windows service to stop via `ControlService(SERVICE_CONTROL_STOP)`.
pub fn stop_windows_service(service_name: &str) -> Result<(), String> {
    if service_name.trim().is_empty() {
        return Err("服务名称不能为空".to_string());
    }
    let scm_raw = unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }
        .map_err(|e| format_scm_error("连接服务管理器", service_name, &e))?;
    let scm = OwnedScHandle(scm_raw);
    let wide_name = HSTRING::from(service_name);
    let svc_raw =
        unsafe { OpenServiceW(scm.0, &wide_name, SERVICE_STOP | SERVICE_QUERY_STATUS) }
            .map_err(|e| format_scm_error("停止服务", service_name, &e))?;
    let svc = OwnedScHandle(svc_raw);

    let mut status = SERVICE_STATUS::default();
    match unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) } {
        Ok(()) => Ok(()),
        Err(err) if err.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => Ok(()),
        Err(err) => Err(format_scm_error("停止服务", service_name, &err)),
    }
}

fn enum_all_win32_services(scm: &OwnedScHandle) -> Option<(Vec<u8>, u32)> {
    let mut bytes_needed = 0u32;
    let mut count = 0u32;
    let mut resume = 0u32;
    let _ = unsafe {
        EnumServicesStatusExW(
            scm.0,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut bytes_needed,
            &mut count,
            Some(&mut resume),
            None,
        )
    };
    if bytes_needed == 0 {
        return None;
    }
    let mut buf = vec![0u8; bytes_needed as usize + 8192];
    resume = 0;
    let ok = unsafe {
        EnumServicesStatusExW(
            scm.0,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            Some(&mut buf),
            &mut bytes_needed,
            &mut count,
            Some(&mut resume),
            None,
        )
    };
    ok.is_ok().then_some((buf, count))
}

fn query_service_start_type(scm: &OwnedScHandle, service_name: &str) -> String {
    let wide_name = HSTRING::from(service_name);
    let Ok(svc_raw) = (unsafe { OpenServiceW(scm.0, &wide_name, SERVICE_QUERY_CONFIG) }) else {
        return "未知".to_string();
    };
    let svc = OwnedScHandle(svc_raw);
    let mut needed = 0u32;
    let first = unsafe { QueryServiceConfigW(svc.0, None, 0, &mut needed) };
    if first.is_ok() || needed == 0 {
        return "未知".to_string();
    }
    if let Err(err) = first
        && err.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
    {
        return "未知".to_string();
    }

    let mut buf = vec![0u8; needed as usize + 64];
    let ok = unsafe {
        QueryServiceConfigW(
            svc.0,
            Some(buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>()),
            buf.len() as u32,
            &mut needed,
        )
    };
    if ok.is_err() || buf.len() < std::mem::size_of::<QUERY_SERVICE_CONFIGW>() {
        return "未知".to_string();
    }
    let cfg = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()) };
    decode_start_type(cfg.dwStartType.0).to_string()
}

fn decode_service_status(raw: u32) -> WindowsServiceStatus {
    if raw == SERVICE_RUNNING.0 {
        WindowsServiceStatus::Running
    } else if raw == SERVICE_STOPPED.0 {
        WindowsServiceStatus::Stopped
    } else if raw == SERVICE_START_PENDING.0 {
        WindowsServiceStatus::Starting
    } else if raw == SERVICE_STOP_PENDING.0 {
        WindowsServiceStatus::Stopping
    } else if raw == SERVICE_PAUSED.0
        || raw == SERVICE_PAUSE_PENDING.0
        || raw == SERVICE_CONTINUE_PENDING.0
    {
        WindowsServiceStatus::Paused
    } else {
        WindowsServiceStatus::Unknown
    }
}

fn decode_start_type(raw: u32) -> &'static str {
    if raw == SERVICE_AUTO_START.0 {
        "自动"
    } else if raw == SERVICE_DEMAND_START.0 {
        "手动"
    } else if raw == SERVICE_DISABLED.0 {
        "已禁用"
    } else if raw == SERVICE_BOOT_START.0 {
        "引导"
    } else if raw == SERVICE_SYSTEM_START.0 {
        "系统"
    } else {
        "未知"
    }
}

fn format_scm_error(action: &str, service_name: &str, err: &windows::core::Error) -> String {
    if err.code() == ERROR_ACCESS_DENIED.to_hresult() {
        format!("权限不足：{action} \"{service_name}\" 需要管理员权限")
    } else {
        format!("{action} \"{service_name}\" 失败: {err}")
    }
}

#[cfg(test)]
#[path = "tests/services.rs"]
mod tests;
