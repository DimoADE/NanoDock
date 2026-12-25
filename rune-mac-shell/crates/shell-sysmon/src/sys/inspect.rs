//! On-demand deep single-process inspector with bounded timeout worker isolation.
//!
//! Queries threads, loaded modules, virtual memory regions, hosted Windows services,
//! open kernel handles, and Wait Chain Traversal (WCT) deadlock diagnostics.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use shell_win32::{
    OwnedHandle, nt_query_information_process, nt_query_object, nt_query_system_information,
    pcwstr_to_string, utf16_slice_to_string,
};
use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
use windows::Win32::System::Diagnostics::Debug::{
    CloseThreadWaitChainSession, GetThreadWaitChain, OPEN_THREAD_WAIT_CHAIN_SESSION_FLAGS,
    OpenThreadWaitChainSession, WAIT_CHAIN_THREAD_OPTIONS, WAITCHAIN_NODE_INFO, WCT_MAX_NODE_COUNT,
    WCT_OBJECT_TYPE, WCT_OBJNAME_LENGTH, WctAlpcType, WctComActivationType, WctComType,
    WctCriticalSectionType, WctMutexType, WctProcessWaitType, WctSendMessageType, WctSmbIoType,
    WctSocketIoType, WctThreadType, WctThreadWaitType,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE, MEM_RESERVE,
    MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOPY, VirtualQueryEx,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW,
    SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE,
    SERVICE_RUNNING, SERVICE_STOPPED, SERVICE_WIN32,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION,
};
use windows::core::BOOL;

use crate::model::{
    HandleInfo, InspectorField, MemoryRegionInfo, ModuleInfo, ProcessAccessLevel,
    ProcessInspectorData, ServiceInfo, ThreadInfo, WaitChainNode,
};
use crate::sys::process_query::query_process_static_meta;

const PROCESS_HANDLE_INFORMATION_CLASS: u32 = 51;
const SYSTEM_EXTENDED_HANDLE_INFORMATION_CLASS: u32 = 64;
const OBJECT_TYPE_INFORMATION_CLASS: u32 = 2;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const MAX_SINGLE_PROC_HANDLE_BUF_BYTES: usize = 8 * 1024 * 1024;
const MAX_HANDLES_PER_INSPECT: usize = 256;
const MAX_MEMORY_REGIONS_PER_INSPECT: usize = 256;
const MAX_WCT_THREADS: usize = 16;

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

struct OwnedWctSession(*mut c_void);

impl Drop for OwnedWctSession {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseThreadWaitChainSession(self.0.cast_const());
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ProcessHandleTableEntryInfo {
    handle_value: usize,
    handle_count: usize,
    pointer_count: usize,
    granted_access: u32,
    object_type_index: u32,
    handle_attributes: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SystemHandleTableEntryInfoEx {
    object: *mut c_void,
    unique_process_id: usize,
    handle_value: usize,
    granted_access: u32,
    creator_back_trace_index: u16,
    object_type_index: u16,
    handle_attributes: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UnicodeStringHeader {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

struct Inspection {
    pid: u32,
    data: Arc<Mutex<ProcessInspectorData>>,
    cancelled: Arc<AtomicBool>,
    done: mpsc::Sender<()>,
}

/// At most one slow OS call and one queued request, even after caller timeouts.
fn submit_inspection(job: Inspection) -> bool {
    static WORKER: OnceLock<Mutex<Option<mpsc::SyncSender<Inspection>>>> = OnceLock::new();
    let mut worker = WORKER.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    let job = if let Some(tx) = worker.as_ref() {
        match tx.try_send(job) {
            Ok(()) => return true,
            Err(mpsc::TrySendError::Full(_)) => return false,
            Err(mpsc::TrySendError::Disconnected(job)) => job,
        }
    } else {
        job
    };
    let (tx, rx) = mpsc::sync_channel::<Inspection>(1);
    let started = std::thread::Builder::new()
        .name("sysmon-inspect".into())
        .spawn(move || {
            for request in rx {
                collect_process_inspection_into(request.pid, &request.data, &request.cancelled);
                let _ = request.done.send(());
            }
        });
    if started.is_err() || tx.try_send(job).is_err() {
        return false;
    }
    *worker = Some(tx);
    true
}

/// Inspects a single process on a shared worker with a timeout clamped to 100..=2000ms.
/// Never blocks the caller beyond `timeout_ms`; completed fast tabs are preserved even if a slow
/// tab (such as handle table or WCT) hits the timeout budget.
pub fn inspect_process(
    pid: u32,
    creation_time_100ns: u64,
    timeout_ms: u64,
) -> ProcessInspectorData {
    let clamped_ms = timeout_ms.clamp(100, 2_000);
    let started = Instant::now();
    let shared = Arc::new(Mutex::new(timeout_placeholder(
        pid,
        creation_time_100ns,
        started,
    )));
    let cancelled = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let submitted = submit_inspection(Inspection {
        pid,
        data: Arc::clone(&shared),
        cancelled: Arc::clone(&cancelled),
        done: tx,
    });
    let remaining = Duration::from_millis(clamped_ms).saturating_sub(started.elapsed());
    if !submitted || rx.recv_timeout(remaining).is_err()
    {
        cancelled.store(true, Ordering::Release);
    }

    let mut data = shared
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    data.elapsed_ms = started.elapsed().as_millis() as u64;
    data
}

fn timeout_placeholder(pid: u32, creation_time_100ns: u64, started: Instant) -> ProcessInspectorData {
    ProcessInspectorData {
        pid,
        creation_time_100ns,
        name: format!("pid:{pid}"),
        exe_path: None,
        command_line: None,
        access_level: ProcessAccessLevel::Restricted,
        elapsed_ms: started.elapsed().as_millis() as u64,
        threads: InspectorField::Timeout,
        modules: InspectorField::Timeout,
        handles: InspectorField::Timeout,
        memory_regions: InspectorField::Timeout,
        services: InspectorField::Timeout,
        wait_chain: InspectorField::Timeout,
        is_deadlocked: false,
    }
}

fn collect_process_inspection_into(
    pid: u32,
    shared: &Arc<Mutex<ProcessInspectorData>>,
    cancelled: &AtomicBool,
) {
    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let meta = query_process_static_meta(pid, "", true);
    let name = meta
        .exe_path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_name())
        .and_then(|s| s.to_str())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("pid:{pid}"));

    {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.name = name;
        guard.exe_path = meta.exe_path;
        guard.command_line = meta.command_line;
        guard.access_level = meta.access_level;
    }

    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let threads = query_threads(pid);
    let self_tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    let thread_ids: Vec<u32> = threads
        .as_ok()
        .map(|list| {
            list.iter()
                .map(|t| t.tid)
                .filter(|&tid| tid != self_tid)
                .take(MAX_WCT_THREADS)
                .collect()
        })
        .unwrap_or_default();
    {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.threads = threads;
    }

    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let modules = query_modules(pid);
    {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.modules = modules;
    }

    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let memory_regions = query_memory_regions(pid, cancelled);
    if !cancelled.load(Ordering::Acquire) {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.memory_regions = memory_regions;
    } else {
        return;
    }

    let services = query_hosted_services(pid);
    if !cancelled.load(Ordering::Acquire) {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.services = services;
    } else {
        return;
    }

    let handles = query_handles(pid, cancelled);
    if !cancelled.load(Ordering::Acquire) {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.handles = handles;
    } else {
        return;
    }

    let (wait_chain, is_deadlocked) = query_wait_chain(&thread_ids, cancelled);
    if !cancelled.load(Ordering::Acquire) {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.wait_chain = wait_chain;
        guard.is_deadlocked = is_deadlocked;
    }
}

fn query_threads(pid: u32) -> InspectorField<Vec<ThreadInfo>> {
    let Ok(raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return InspectorField::AccessDenied;
    };
    let Some(_guard) = OwnedHandle::from_raw(raw) else {
        return InspectorField::AccessDenied;
    };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    if unsafe { Thread32First(_guard.0, &mut entry) }.is_ok() {
        loop {
            if entry.th32OwnerProcessID == pid {
                out.push(ThreadInfo {
                    tid: entry.th32ThreadID,
                    base_priority: entry.tpBasePri,
                    delta_priority: entry.tpDeltaPri,
                    state: "Active".to_string(),
                    wait_reason: String::new(),
                });
            }
            if unsafe { Thread32Next(_guard.0, &mut entry) }.is_err() {
                break;
            }
        }
    }
    InspectorField::Ok(out)
}

fn query_modules(pid: u32) -> InspectorField<Vec<ModuleInfo>> {
    let Ok(raw) = (unsafe {
        CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)
    }) else {
        return InspectorField::AccessDenied;
    };
    let Some(guard) = OwnedHandle::from_raw(raw) else {
        return InspectorField::AccessDenied;
    };
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    if unsafe { Module32FirstW(guard.0, &mut entry) }.is_ok() {
        loop {
            out.push(ModuleInfo {
                name: utf16_slice_to_string(&entry.szModule),
                path: utf16_slice_to_string(&entry.szExePath),
                base_address: entry.modBaseAddr as usize as u64,
                size_bytes: u64::from(entry.modBaseSize),
            });
            if unsafe { Module32NextW(guard.0, &mut entry) }.is_err() {
                break;
            }
        }
    }
    InspectorField::Ok(out)
}

fn query_memory_regions(
    pid: u32,
    cancelled: &AtomicBool,
) -> InspectorField<Vec<MemoryRegionInfo>> {
    let Ok(handle) = OwnedHandle::open_process(PROCESS_QUERY_INFORMATION, false, pid) else {
        return InspectorField::AccessDenied;
    };
    let mut out = Vec::with_capacity(64);
    let mut addr: usize = 0;

    while out.len() < MAX_MEMORY_REGIONS_PER_INSPECT {
        if cancelled.load(Ordering::Acquire) {
            return InspectorField::Timeout;
        }
        let mut mbi = MEMORY_BASIC_INFORMATION::default();
        let written = unsafe {
            VirtualQueryEx(
                handle.0,
                Some(addr as *const c_void),
                &mut mbi,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if written == 0 || mbi.RegionSize == 0 {
            break;
        }
        if mbi.State != MEM_FREE {
            out.push(MemoryRegionInfo {
                base_address: mbi.BaseAddress as usize as u64,
                region_size: mbi.RegionSize as u64,
                state: mem_state_label(mbi.State.0).to_string(),
                protect: mem_protect_label(mbi.Protect.0),
                region_type: mem_type_label(mbi.Type.0).to_string(),
            });
        }
        let Some(next) = (mbi.BaseAddress as usize).checked_add(mbi.RegionSize) else {
            break;
        };
        if next <= addr {
            break;
        }
        addr = next;
    }

    InspectorField::Ok(out)
}

fn mem_state_label(state: u32) -> &'static str {
    if state == MEM_COMMIT.0 {
        "Commit"
    } else if state == MEM_RESERVE.0 {
        "Reserve"
    } else {
        "Free"
    }
}

fn mem_type_label(ty: u32) -> &'static str {
    if ty == MEM_IMAGE.0 {
        "Image"
    } else if ty == MEM_MAPPED.0 {
        "Mapped"
    } else if ty == MEM_PRIVATE.0 {
        "Private"
    } else {
        "Other"
    }
}

fn mem_protect_label(protect: u32) -> String {
    let base = protect & 0xFF;
    let label = if base == PAGE_NOACCESS.0 {
        "---"
    } else if base == PAGE_READONLY.0 {
        "R--"
    } else if base == PAGE_READWRITE.0 {
        "RW-"
    } else if base == PAGE_WRITECOPY.0 {
        "WC-"
    } else if base == PAGE_EXECUTE.0 {
        "--X"
    } else if base == PAGE_EXECUTE_READ.0 {
        "R-X"
    } else if base == PAGE_EXECUTE_READWRITE.0 {
        "RWX"
    } else if base == PAGE_EXECUTE_WRITECOPY.0 {
        "WCX"
    } else {
        "---"
    };
    if (protect & PAGE_GUARD.0) != 0 {
        format!("{label}+G")
    } else {
        label.to_string()
    }
}

fn query_hosted_services(pid: u32) -> InspectorField<Vec<ServiceInfo>> {
    let Ok(scm_raw) = (unsafe { OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) }) else {
        return InspectorField::AccessDenied;
    };
    let scm = OwnedScHandle(scm_raw);
    let mut bytes_needed = 0u32;
    let mut count = 0u32;
    let mut resume = 0u32;
    let _ = unsafe {
        EnumServicesStatusExW(
            scm.0,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_ACTIVE,
            None,
            &mut bytes_needed,
            &mut count,
            Some(&mut resume),
            None,
        )
    };
    if bytes_needed == 0 {
        return InspectorField::Ok(Vec::new());
    }
    let mut buf = vec![0u8; bytes_needed as usize + 4096];
    let ok = unsafe {
        EnumServicesStatusExW(
            scm.0,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_ACTIVE,
            Some(&mut buf),
            &mut bytes_needed,
            &mut count,
            Some(&mut resume),
            None,
        )
    };
    if ok.is_err() {
        return InspectorField::AccessDenied;
    }

    let entries = unsafe {
        std::slice::from_raw_parts(
            buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
            count as usize,
        )
    };
    let mut out = Vec::new();
    for svc in entries {
        if svc.ServiceStatusProcess.dwProcessId == pid {
            let state = if svc.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING {
                "Running"
            } else if svc.ServiceStatusProcess.dwCurrentState == SERVICE_STOPPED {
                "Stopped"
            } else {
                "Pending"
            };
            out.push(ServiceInfo {
                name: unsafe { pcwstr_to_string(windows::core::PCWSTR(svc.lpServiceName.0)) },
                display_name: unsafe {
                    pcwstr_to_string(windows::core::PCWSTR(svc.lpDisplayName.0))
                },
                state: state.to_string(),
                pid,
            });
        }
    }
    InspectorField::Ok(out)
}

fn query_handles(pid: u32, cancelled: &AtomicBool) -> InspectorField<Vec<HandleInfo>> {
    if cancelled.load(Ordering::Acquire) {
        return InspectorField::Timeout;
    }
    if let Some(list) = query_handles_single_process(pid, cancelled) {
        return if cancelled.load(Ordering::Acquire) {
            InspectorField::Timeout
        } else {
            InspectorField::Ok(list)
        };
    }
    if cancelled.load(Ordering::Acquire) {
        return InspectorField::Timeout;
    }
    query_handles_global_fallback(pid, cancelled)
}

fn query_handles_single_process(pid: u32, cancelled: &AtomicBool) -> Option<Vec<HandleInfo>> {
    let (proc_handle, can_dup) = match OwnedHandle::open_process(
        PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE,
        false,
        pid,
    ) {
        Ok(h) => (h, true),
        Err(_) => (
            OwnedHandle::open_process(PROCESS_QUERY_INFORMATION, false, pid).ok()?,
            false,
        ),
    };

    let mut buf = vec![0u8; 64 * 1024];
    let mut written = 0usize;
    let mut succeeded = false;
    for _ in 0..6 {
        if cancelled.load(Ordering::Acquire) {
            return None;
        }
        let (status, returned) =
            nt_query_information_process(proc_handle.0, PROCESS_HANDLE_INFORMATION_CLASS, &mut buf);
        if status >= 0 {
            written = (returned as usize).min(buf.len());
            succeeded = true;
            break;
        }
        if status == STATUS_INFO_LENGTH_MISMATCH || status == STATUS_BUFFER_TOO_SMALL {
            let next_len = (returned as usize)
                .saturating_add(4096)
                .max(buf.len().saturating_mul(2))
                .min(MAX_SINGLE_PROC_HANDLE_BUF_BYTES);
            if next_len <= buf.len() {
                return None;
            }
            buf.resize(next_len, 0);
            continue;
        }
        return None;
    }
    if !succeeded {
        return None;
    }

    let header_bytes = size_of::<usize>() * 2;
    let entry_bytes = size_of::<ProcessHandleTableEntryInfo>();
    if written < header_bytes {
        return Some(Vec::new());
    }
    let total_count = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<usize>()) };
    let max_entries = (written - header_bytes) / entry_bytes;
    let count = total_count.min(max_entries).min(MAX_HANDLES_PER_INSPECT);

    let dup_proc = can_dup.then_some(&proc_handle);
    let mut type_buf = [0u8; 512];
    let mut type_cache: HashMap<u16, String> = HashMap::with_capacity(32);
    let mut out = Vec::with_capacity(count);

    for i in 0..count {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let item = unsafe {
            std::ptr::read_unaligned(
                buf.as_ptr()
                    .add(header_bytes + i * entry_bytes)
                    .cast::<ProcessHandleTableEntryInfo>(),
            )
        };
        let type_idx = item.object_type_index as u16;
        let type_name = resolve_cached_handle_type(
            dup_proc,
            item.handle_value,
            type_idx,
            item.granted_access,
            &mut type_buf,
            &mut type_cache,
        );
        out.push(HandleInfo {
            handle_value: item.handle_value as u64,
            object_type_index: type_idx,
            type_name,
            object_name: String::new(),
            granted_access: item.granted_access,
        });
    }
    Some(out)
}

fn query_handles_global_fallback(pid: u32, cancelled: &AtomicBool) -> InspectorField<Vec<HandleInfo>> {
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    let result = read_global_handles(pid, cancelled, &mut buf);
    buf.clear();
    buf.shrink_to(0);
    result
}

fn read_global_handles(
    pid: u32,
    cancelled: &AtomicBool,
    buf: &mut Vec<u8>,
) -> InspectorField<Vec<HandleInfo>> {
    let Ok(written) =
        nt_query_system_information(SYSTEM_EXTENDED_HANDLE_INFORMATION_CLASS, buf)
    else {
        return InspectorField::AccessDenied;
    };
    let header_bytes = size_of::<usize>() * 2;
    let entry_bytes = size_of::<SystemHandleTableEntryInfoEx>();
    if written < header_bytes {
        return InspectorField::Ok(Vec::new());
    }
    let total_count = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<usize>()) };
    let max_entries = (written - header_bytes) / entry_bytes;
    let count = total_count.min(max_entries);

    let dup_proc = OwnedHandle::open_process(PROCESS_DUP_HANDLE, false, pid).ok();
    let mut type_buf = [0u8; 512];
    let mut type_cache: HashMap<u16, String> = HashMap::with_capacity(32);
    let mut out = Vec::new();

    for i in 0..count {
        if out.len() >= MAX_HANDLES_PER_INSPECT {
            break;
        }
        if (i & 0x3FF) == 0 && cancelled.load(Ordering::Acquire) {
            return InspectorField::Timeout;
        }
        let item = unsafe {
            std::ptr::read_unaligned(
                buf.as_ptr()
                    .add(header_bytes + i * entry_bytes)
                    .cast::<SystemHandleTableEntryInfoEx>(),
            )
        };
        if item.unique_process_id as u32 != pid {
            continue;
        }
        let type_name = resolve_cached_handle_type(
            dup_proc.as_ref(),
            item.handle_value,
            item.object_type_index,
            item.granted_access,
            &mut type_buf,
            &mut type_cache,
        );
        out.push(HandleInfo {
            handle_value: item.handle_value as u64,
            object_type_index: item.object_type_index,
            type_name,
            object_name: String::new(),
            granted_access: item.granted_access,
        });
    }
    InspectorField::Ok(out)
}

fn resolve_cached_handle_type(
    dup_proc: Option<&OwnedHandle>,
    handle_value: usize,
    object_type_index: u16,
    granted_access: u32,
    type_buf: &mut [u8],
    type_cache: &mut HashMap<u16, String>,
) -> String {
    if let Some(cached) = type_cache.get(&object_type_index) {
        return cached.clone();
    }
    let resolved =
        query_handle_type_name(dup_proc, handle_value, object_type_index, granted_access, type_buf);
    if !resolved.starts_with("Type#") {
        type_cache.insert(object_type_index, resolved.clone());
    }
    resolved
}

fn query_handle_type_name(
    dup_proc: Option<&OwnedHandle>,
    handle_value: usize,
    object_type_index: u16,
    granted_access: u32,
    type_buf: &mut [u8],
) -> String {
    // Skip well-known blocking pipe/IPC granted access masks to avoid kernel hangs.
    if matches!(granted_access, 0x0012_019F | 0x001A_019F | 0x0010_0000) {
        return format!("Type#{object_type_index}");
    }
    let Some(proc_h) = dup_proc else {
        return format!("Type#{object_type_index}");
    };
    let mut dup_raw = HANDLE::default();
    let ok = unsafe {
        DuplicateHandle(
            proc_h.0,
            HANDLE(handle_value as *mut c_void),
            GetCurrentProcess(),
            &mut dup_raw,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    };
    let Some(dup_guard) = ok.ok().and_then(|()| OwnedHandle::from_raw(dup_raw)) else {
        return format!("Type#{object_type_index}");
    };
    let (status, returned) = nt_query_object(dup_guard.0, OBJECT_TYPE_INFORMATION_CLASS, type_buf);
    if status < 0 || (returned as usize) < size_of::<UnicodeStringHeader>() {
        return format!("Type#{object_type_index}");
    }
    let us = unsafe { std::ptr::read_unaligned(type_buf.as_ptr().cast::<UnicodeStringHeader>()) };
    if us.buffer.is_null() || us.length == 0 {
        return format!("Type#{object_type_index}");
    }
    let units = (us.length as usize / 2).min(128);
    let slice = unsafe { std::slice::from_raw_parts(us.buffer, units) };
    String::from_utf16_lossy(slice)
}

fn query_wait_chain(
    tids: &[u32],
    cancelled: &AtomicBool,
) -> (InspectorField<Vec<WaitChainNode>>, bool) {
    if tids.is_empty() {
        return (InspectorField::Ok(Vec::new()), false);
    }
    if cancelled.load(Ordering::Acquire) {
        return (InspectorField::Timeout, false);
    }
    let session_raw = unsafe {
        OpenThreadWaitChainSession(OPEN_THREAD_WAIT_CHAIN_SESSION_FLAGS(0), None)
    };
    if session_raw.is_null() {
        return (InspectorField::AccessDenied, false);
    }
    let session = OwnedWctSession(session_raw);
    let mut nodes_out = Vec::new();
    let mut deadlocked = false;

    for &tid in tids {
        if cancelled.load(Ordering::Acquire) {
            return (InspectorField::Timeout, deadlocked);
        }
        let mut node_count = WCT_MAX_NODE_COUNT;
        let mut raw_nodes = [WAITCHAIN_NODE_INFO::default(); WCT_MAX_NODE_COUNT as usize];
        let mut is_cycle = BOOL(0);
        let ok = unsafe {
            GetThreadWaitChain(
                session.0.cast_const(),
                None,
                WAIT_CHAIN_THREAD_OPTIONS(0),
                tid,
                &mut node_count,
                raw_nodes.as_mut_ptr(),
                &mut is_cycle,
            )
        };
        if ok.is_err() || node_count == 0 {
            continue;
        }
        if is_cycle.as_bool() {
            deadlocked = true;
        }
        for node in &raw_nodes[..(node_count as usize).min(raw_nodes.len())] {
            nodes_out.push(decode_wct_node(node));
        }
    }

    (InspectorField::Ok(nodes_out), deadlocked)
}

fn wct_object_type_label(ty: WCT_OBJECT_TYPE) -> String {
    if ty == WctThreadType {
        "Thread".to_string()
    } else if ty == WctCriticalSectionType {
        "CriticalSection".to_string()
    } else if ty == WctSendMessageType {
        "SendMessage".to_string()
    } else if ty == WctMutexType {
        "Mutex".to_string()
    } else if ty == WctAlpcType {
        "Alpc".to_string()
    } else if ty == WctComType {
        "Com".to_string()
    } else if ty == WctThreadWaitType {
        "ThreadWait".to_string()
    } else if ty == WctProcessWaitType {
        "ProcessWait".to_string()
    } else if ty == WctComActivationType {
        "ComActivation".to_string()
    } else if ty == WctSocketIoType {
        "SocketIo".to_string()
    } else if ty == WctSmbIoType {
        "SmbIo".to_string()
    } else {
        format!("WctObject({})", ty.0)
    }
}

fn decode_wct_node(node: &WAITCHAIN_NODE_INFO) -> WaitChainNode {
    let is_thread = node.ObjectType == WctThreadType;
    let obj_type = wct_object_type_label(node.ObjectType);
    let obj_status = format!("{:?}", node.ObjectStatus);
    if is_thread {
        let th = unsafe { node.Anonymous.ThreadObject };
        WaitChainNode {
            object_type: obj_type,
            object_status: obj_status,
            pid: th.ProcessId,
            tid: th.ThreadId,
            wait_time_ms: th.WaitTime,
            context_switches: th.ContextSwitches,
            object_name: String::new(),
        }
    } else {
        let lock = unsafe { node.Anonymous.LockObject };
        let name_slice = &lock.ObjectName[..WCT_OBJNAME_LENGTH as usize];
        WaitChainNode {
            object_type: obj_type,
            object_status: obj_status,
            pid: 0,
            tid: 0,
            wait_time_ms: 0,
            context_switches: 0,
            object_name: utf16_slice_to_string(name_slice),
        }
    }
}

#[cfg(test)]
#[path = "tests/inspect.rs"]
mod tests;
