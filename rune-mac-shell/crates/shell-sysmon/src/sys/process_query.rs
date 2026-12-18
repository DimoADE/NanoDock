//! Process enumeration via `NtQuerySystemInformation(SystemProcessInformation)` and
//! limited-privilege metadata queries via `shell_win32::OwnedHandle::open_process`.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;

use shell_win32::{
    OwnedHandle, is_protected_system_process, nt_query_information_process,
    nt_query_system_information,
};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass,
    GetProcessInformation, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
    PROCESS_NAME_WIN32, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, ProcessPowerThrottling, QueryFullProcessImageNameW,
    REALTIME_PRIORITY_CLASS,
};
use windows::core::PWSTR;

use crate::model::{ProcessAccessLevel, ProcessPriority, derive_app_group_name};

const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
const PROCESS_COMMAND_LINE_INFORMATION_CLASS: u32 = 60;

#[repr(C)]
#[derive(Clone, Copy)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SystemProcessInformation {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

/// Raw snapshot counters for a single process parsed from `SystemProcessInformation`.
#[derive(Debug, Clone)]
pub struct RawProcessSample {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub creation_time_100ns: u64,
    pub kernel_time_100ns: u64,
    pub user_time_100ns: u64,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub read_transfer_bytes: u64,
    pub write_transfer_bytes: u64,
    pub handle_count: u32,
    pub thread_count: u32,
    pub session_id: u32,
}

/// Cached per-`(pid, creation_time)` metadata queried lazily via limited process handles.
#[derive(Debug, Clone)]
pub struct ProcessStaticMeta {
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub cmdline_queried: bool,
    pub app_group_name: String,
    pub priority: ProcessPriority,
    pub is_eco_qos: bool,
    pub is_elevated: Option<bool>,
    pub is_protected: bool,
    pub access_level: ProcessAccessLevel,
}

impl Default for ProcessStaticMeta {
    fn default() -> Self {
        Self {
            exe_path: None,
            command_line: None,
            cmdline_queried: false,
            app_group_name: String::new(),
            priority: ProcessPriority::Unknown,
            is_eco_qos: false,
            is_elevated: None,
            is_protected: false,
            access_level: ProcessAccessLevel::Restricted,
        }
    }
}

/// Enumerates all live OS processes via `NtQuerySystemInformation(5)` reusing `buf`.
pub fn query_raw_processes(buf: &mut Vec<u8>) -> Result<Vec<RawProcessSample>, i32> {
    let written = nt_query_system_information(SYSTEM_PROCESS_INFORMATION_CLASS, buf)?;
    let struct_size = size_of::<SystemProcessInformation>();
    if written < struct_size || buf.len() < struct_size {
        return Ok(Vec::new());
    }

    let mut out = Vec::with_capacity(256);
    let mut offset = 0usize;
    let limit = written.min(buf.len());
    let mut guard_steps = 0usize;

    while offset + struct_size <= limit && guard_steps < 16_384 {
        guard_steps += 1;
        let entry = unsafe {
            std::ptr::read_unaligned(buf.as_ptr().add(offset).cast::<SystemProcessInformation>())
        };
        out.push(decode_process_entry(&entry));

        if entry.next_entry_offset == 0 {
            break;
        }
        let next = offset.saturating_add(entry.next_entry_offset as usize);
        if next <= offset || next >= limit {
            break;
        }
        offset = next;
    }

    Ok(out)
}

fn decode_process_entry(entry: &SystemProcessInformation) -> RawProcessSample {
    let pid = entry.unique_process_id as u32;
    let name = decode_unicode_string(&entry.image_name, pid);
    let private_bytes = if entry.private_page_count > 0 {
        entry.private_page_count as u64
    } else if entry.working_set_private_size > 0 {
        entry.working_set_private_size as u64
    } else {
        entry.pagefile_usage as u64
    };
    RawProcessSample {
        pid,
        parent_pid: entry.inherited_from_unique_process_id as u32,
        name,
        creation_time_100ns: entry.create_time.max(0) as u64,
        kernel_time_100ns: entry.kernel_time.max(0) as u64,
        user_time_100ns: entry.user_time.max(0) as u64,
        working_set_bytes: entry.working_set_size as u64,
        private_bytes,
        read_transfer_bytes: entry.read_transfer_count.max(0) as u64,
        write_transfer_bytes: entry.write_transfer_count.max(0) as u64,
        handle_count: entry.handle_count,
        thread_count: entry.number_of_threads,
        session_id: entry.session_id,
    }
}

fn decode_unicode_string(us: &UnicodeString, pid: u32) -> String {
    if us.buffer.is_null() || us.length == 0 {
        return match pid {
            0 => "System Idle Process".to_string(),
            4 => "System".to_string(),
            _ => format!("pid:{pid}"),
        };
    }
    let units = (us.length as usize / 2).min(4096);
    let slice = unsafe { std::slice::from_raw_parts(us.buffer, units) };
    String::from_utf16_lossy(slice)
}

/// Queries static/semi-static process metadata using `PROCESS_QUERY_LIMITED_INFORMATION`.
/// Gracefully degrades to [`ProcessAccessLevel::Restricted`] on SYSTEM/PPL processes.
pub fn query_process_static_meta(
    pid: u32,
    name: &str,
    include_cmdline: bool,
) -> ProcessStaticMeta {
    let name_protected = is_protected_system_process(Some(Path::new(name))) || pid <= 4;
    if pid <= 4 {
        return ProcessStaticMeta {
            cmdline_queried: true,
            app_group_name: derive_app_group_name(name, None),
            is_protected: true,
            access_level: ProcessAccessLevel::Restricted,
            ..ProcessStaticMeta::default()
        };
    }

    let Ok(handle) = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
    else {
        return ProcessStaticMeta {
            cmdline_queried: true,
            app_group_name: derive_app_group_name(name, None),
            is_protected: name_protected,
            access_level: ProcessAccessLevel::Restricted,
            ..ProcessStaticMeta::default()
        };
    };

    let exe_path = query_exe_path(&handle);
    let path_protected = name_protected
        || exe_path
            .as_deref()
            .is_some_and(|p| is_protected_system_process(Some(Path::new(p))));
    let priority = query_priority_class(&handle);
    let is_eco_qos = query_eco_qos(&handle);
    let command_line = if include_cmdline {
        query_command_line(&handle)
    } else {
        None
    };
    let app_group_name = derive_app_group_name(name, exe_path.as_deref());

    ProcessStaticMeta {
        exe_path,
        command_line,
        cmdline_queried: include_cmdline,
        app_group_name,
        priority,
        is_eco_qos,
        is_elevated: None,
        is_protected: path_protected,
        access_level: if path_protected {
            ProcessAccessLevel::Restricted
        } else {
            ProcessAccessLevel::Limited
        },
    }
}

fn query_exe_path(handle: &OwnedHandle) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    if ok.is_ok() && len > 0 {
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    } else {
        None
    }
}

fn query_priority_class(handle: &OwnedHandle) -> ProcessPriority {
    let raw = unsafe { GetPriorityClass(handle.0) };
    if raw == IDLE_PRIORITY_CLASS.0 {
        ProcessPriority::Idle
    } else if raw == BELOW_NORMAL_PRIORITY_CLASS.0 {
        ProcessPriority::BelowNormal
    } else if raw == NORMAL_PRIORITY_CLASS.0 {
        ProcessPriority::Normal
    } else if raw == ABOVE_NORMAL_PRIORITY_CLASS.0 {
        ProcessPriority::AboveNormal
    } else if raw == HIGH_PRIORITY_CLASS.0 {
        ProcessPriority::High
    } else if raw == REALTIME_PRIORITY_CLASS.0 {
        ProcessPriority::Realtime
    } else {
        ProcessPriority::Unknown
    }
}

fn query_eco_qos(handle: &OwnedHandle) -> bool {
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: 0,
        StateMask: 0,
    };
    let ok = unsafe {
        GetProcessInformation(
            handle.0,
            ProcessPowerThrottling,
            (&mut state as *mut PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    ok.is_ok()
        && (state.ControlMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED) != 0
        && (state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED) != 0
}

fn query_command_line(handle: &OwnedHandle) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let (status, returned) = nt_query_information_process(
        handle.0,
        PROCESS_COMMAND_LINE_INFORMATION_CLASS,
        &mut buf,
    );
    if status < 0 || (returned as usize) < size_of::<UnicodeString>() {
        return None;
    }
    let us = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<UnicodeString>()) };
    if us.buffer.is_null() || us.length == 0 {
        return None;
    }
    let units = (us.length as usize / 2).min(2048);
    let slice = unsafe { std::slice::from_raw_parts(us.buffer, units) };
    let text = String::from_utf16_lossy(slice).trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_process_info_layout_matches_windows_abi() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<SystemProcessInformation>(), 256);

        let mut buf = Vec::new();
        let rows = query_raw_processes(&mut buf).expect("NtQuerySystemInformation(5) succeeds");
        assert!(rows.len() > 5, "expected multiple live processes");
        let self_pid = std::process::id();
        let me = rows
            .iter()
            .find(|r| r.pid == self_pid)
            .expect("current test process present");
        assert!(me.thread_count >= 1);
        assert!(me.working_set_bytes > 0);
        assert!(me.creation_time_100ns > 0);
    }
}
