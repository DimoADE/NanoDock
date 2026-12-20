//! Live Win32 top-level window enumeration, cached process identity lookup, and foreground queries.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FILETIME, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow,
    GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, InternalGetWindowText, IsIconic,
    IsWindow, IsWindowVisible,
};
use windows::core::{BOOL, PWSTR};

use crate::raii::OwnedHandle;
use crate::{
    ComGuard, PKEY_APP_USER_MODEL_ID, PKEY_APP_USER_MODEL_RELAUNCH_COMMAND, utf16_slice_to_string,
};

use super::super::registry::TrackedWindowRecord;
use super::super::system_status::filetime_to_u64;
use super::filter::{
    WindowFilterInput, has_tasklist_deleted_prop, ignore_background_processes_enabled,
    is_manageable_foreground_window, is_taskbar_eligible_window,
    probe_background_placeholder_window,
};
use super::identity::{
    extract_profile_directory_arg, friendly_app_name, normalize_app_id, normalize_path_key,
};
use super::types::{ForegroundInfo, RunningWindowInfo};

pub(in super::super) fn read_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    utf16_slice_to_string(&buf[..len])
}

/// Reads a window's caption directly from the Win32 kernel (`InternalGetWindowText`) without
/// sending a synchronous cross-process `WM_GETTEXT` message (eliminating 5,000 ms hang bombs on
/// unresponsive apps).
pub(crate) fn read_window_title_nonblocking(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 512];
    let copied = unsafe { InternalGetWindowText(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    let len = (copied as usize).min(buf.len());
    utf16_slice_to_string(&buf[..len])
}

/// Returns `true` when `hwnd` has a non-empty kernel caption without sending `WM_GETTEXT`.
pub(crate) fn has_window_title_nonblocking(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut buf = [0u16; 2];
    unsafe { InternalGetWindowText(hwnd, &mut buf) > 0 }
}

fn read_window_title(hwnd: HWND) -> String {
    read_window_title_nonblocking(hwnd)
}

pub(in super::super) fn read_dwm_cloaked(hwnd: HWND) -> u32 {
    let mut cloaked: u32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        )
    };
    if hr.is_ok() { cloaked } else { 0 }
}

const PROCESS_IDENTITY_FAST_TTL: Duration = Duration::from_millis(500);

#[derive(Clone)]
struct CachedProcessIdentity {
    creation_time: u64,
    cached_at: Instant,
    exe_path: Option<PathBuf>,
    aumid: Option<String>,
}

fn process_identity_cache() -> &'static Mutex<HashMap<u32, CachedProcessIdentity>> {
    static CACHE: OnceLock<Mutex<HashMap<u32, CachedProcessIdentity>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(64)))
}

fn query_process_creation_time(handle: windows::Win32::Foundation::HANDLE) -> u64 {
    let (mut creation, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }.is_ok()
    {
        filetime_to_u64(creation)
    } else {
        0
    }
}

/// Resolves a process's image path or basename without opening a process handle, bypassing
/// anti-cheat kernel callbacks (`ObRegisterCallbacks`) that strip `OpenProcess` rights.
///
/// Uses `NtQuerySystemInformation(SystemProcessIdInformation)` first (O(1), microseconds) and
/// falls back to `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` when needed.
pub fn query_process_image_name_without_open_process(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    if let Some(nt_path) = crate::nt_query_process_image_path_by_pid(pid) {
        return Some(nt_path);
    }
    let snap_raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let snap = OwnedHandle::from_raw(snap_raw)?;
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap.0, &mut entry) }.is_err() {
        return None;
    }
    loop {
        if entry.th32ProcessID == pid {
            let name = utf16_slice_to_string(&entry.szExeFile);
            return (!name.is_empty()).then(|| PathBuf::from(name));
        }
        if unsafe { Process32NextW(snap.0, &mut entry) }.is_err() {
            break;
        }
    }
    None
}

/// Resolves `(exe_path, aumid)` for `pid` with a `(pid, creation_time)` cache and short 500ms
/// zero-`OpenProcess` TTL so repeated lookups avoid calling `OpenProcess` /
/// `QueryFullProcessImageNameW(..., PROCESS_NAME_WIN32, ...)` — which on Windows 11 issues 6
/// `MountPointManager` IOCTLs (`I/O Other`) per call to translate `\Device\HarddiskVolume*`.
pub(crate) fn query_process_exe_and_aumid(pid: u32) -> (Option<PathBuf>, Option<String>) {
    if pid == 0 {
        return (None, None);
    }

    // Fast path: within 500ms TTL, avoid `OpenProcess` + `GetProcessTimes` altogether.
    let now = Instant::now();
    if let Ok(guard) = process_identity_cache().lock()
        && let Some((_, cached)) = guard.get_key_value(&pid)
        && now.saturating_duration_since(cached.cached_at) < PROCESS_IDENTITY_FAST_TTL
    {
        return (cached.exe_path.clone(), cached.aumid.clone());
    }

    let Ok(handle) = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        let fallback_path = query_process_image_name_without_open_process(pid);
        if let Ok(mut guard) = process_identity_cache().lock() {
            guard.insert(
                pid,
                CachedProcessIdentity {
                    creation_time: 0,
                    cached_at: now,
                    exe_path: fallback_path.clone(),
                    aumid: None,
                },
            );
        }
        return (fallback_path, None);
    };

    let creation_time = query_process_creation_time(handle.0);
    if creation_time != 0
        && let Ok(mut guard) = process_identity_cache().lock()
        && let Some(cached) = guard.get_mut(&pid)
        && cached.creation_time == creation_time
    {
        cached.cached_at = now;
        return (cached.exe_path.clone(), cached.aumid.clone());
    }

    let mut path_buf = vec![0u16; 1024];
    let mut path_len = path_buf.len() as u32;
    let exe_path = if unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(path_buf.as_mut_ptr()),
            &mut path_len,
        )
    }
    .is_ok()
        && path_len > 0
    {
        Some(PathBuf::from(utf16_slice_to_string(
            &path_buf[..path_len as usize],
        )))
    } else {
        None
    };

    let mut aumid_len: u32 = 0;
    let _ = unsafe { GetApplicationUserModelId(handle.0, &mut aumid_len, None) };
    let aumid = if aumid_len > 1 {
        let mut buf = vec![0u16; aumid_len as usize];
        let err = unsafe {
            GetApplicationUserModelId(handle.0, &mut aumid_len, Some(PWSTR(buf.as_mut_ptr())))
        };
        if err.0 == 0 {
            let s = utf16_slice_to_string(&buf);
            if s.is_empty() { None } else { Some(s) }
        } else {
            None
        }
    } else {
        None
    };

    if creation_time != 0 {
        let evict_candidates: Option<Vec<(u32, u64)>> = {
            if let Ok(mut guard) = process_identity_cache().lock() {
                guard.insert(
                    pid,
                    CachedProcessIdentity {
                        creation_time,
                        cached_at: now,
                        exe_path: exe_path.clone(),
                        aumid: aumid.clone(),
                    },
                );
                if guard.len() >= 512 {
                    Some(
                        guard
                            .iter()
                            .filter(|&(p, entry)| {
                                *p != pid
                                    && now.saturating_duration_since(entry.cached_at)
                                        >= PROCESS_IDENTITY_FAST_TTL
                            })
                            .map(|(&p, entry)| (p, entry.creation_time))
                            .collect(),
                    )
                } else {
                    None
                }
            } else {
                None
            }
        };

        // Perform liveness eviction strictly outside the cache mutex to avoid holding the lock
        // across up to 512 `OpenProcess` + `GetProcessTimes` syscalls.
        if let Some(candidates) = evict_candidates {
            let dead: Vec<(u32, u64)> = candidates
                .into_iter()
                .filter(|&(p, ct)| {
                    OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, p)
                        .map(|h| query_process_creation_time(h.0) != ct)
                        .unwrap_or(true)
                })
                .collect();
            if !dead.is_empty()
                && let Ok(mut guard) = process_identity_cache().lock()
            {
                for (p, ct) in dead {
                    if guard.get(&p).is_some_and(|e| e.creation_time == ct) {
                        guard.remove(&p);
                    }
                }
            }
        }
    }

    (exe_path, aumid)
}

fn query_window_app_identity(hwnd: HWND) -> (Option<String>, Option<String>) {
    let store: IPropertyStore = match unsafe { SHGetPropertyStoreForWindow(hwnd) } {
        Ok(s) => s,
        Err(_) => return (None, None),
    };
    let aumid = unsafe { store.GetValue(&PKEY_APP_USER_MODEL_ID) }
        .ok()
        .map(|prop| prop.to_string().trim().to_string())
        .filter(|s| !s.is_empty());
    let profile_dir = unsafe { store.GetValue(&PKEY_APP_USER_MODEL_RELAUNCH_COMMAND) }
        .ok()
        .and_then(|prop| extract_profile_directory_arg(&prop.to_string()));
    (aumid, profile_dir)
}

pub(crate) fn query_window_aumid(hwnd: HWND) -> Option<String> {
    query_window_app_identity(hwnd).0
}

/// For UWP `ApplicationFrameWindow` hosts, inspect child `Windows.UI.Core.CoreWindow`
/// to locate the real hosted UWP process PID when available.
pub(in super::super) fn resolve_effective_pid(hwnd: HWND, class_name: &str, host_pid: u32) -> u32 {
    if class_name != "ApplicationFrameWindow" {
        return host_pid;
    }
    struct ChildSearch {
        host_pid: u32,
        found_pid: u32,
    }
    unsafe extern "system" fn enum_child(child: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut ChildSearch) };
        let mut pid: u32 = 0;
        unsafe {
            let _ = GetWindowThreadProcessId(child, Some(&mut pid));
        }
        if pid != 0 && pid != search.host_pid {
            search.found_pid = pid;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut search = ChildSearch {
        host_pid,
        found_pid: 0,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(enum_child),
            LPARAM(&mut search as *mut ChildSearch as isize),
        );
    }
    if search.found_pid != 0 {
        search.found_pid
    } else {
        host_pid
    }
}

/// Queries a single top-level `HWND` against exact Windows Taskbar eligibility rules and returns
/// `Some(TrackedWindowRecord)` if eligible, or `None` if dead, hidden, cloaked, or ineligible.
///
/// Used by both full baseline [`enumerate_taskbar_window_records`] and O(1) incremental WinEvent
/// updates so only the affected window ever invokes DWM, process identity, or `IPropertyStore`.
pub(in super::super) fn query_single_taskbar_window_record(
    hwnd: HWND,
    current_pid: u32,
) -> Option<TrackedWindowRecord> {
    if hwnd.0.is_null() || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return None;
    }
    let raw = hwnd.0 as isize;
    let is_visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    let app_hidden = crate::dock_click::is_hwnd_app_hidden(raw);
    if !is_visible && !app_hidden {
        return None;
    }
    if has_tasklist_deleted_prop(raw) {
        return None;
    }

    let mut host_pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut host_pid));
    }
    let own_spec = if host_pid == current_pid {
        crate::window_tracker::own_app_window_spec(raw)
    } else {
        None
    };
    let is_own_process = host_pid == current_pid && own_spec.is_none();
    let has_owner = unsafe { GetWindow(hwnd, GW_OWNER) }
        .map(|h| !h.0.is_null())
        .unwrap_or(false);
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let cloaked = read_dwm_cloaked(hwnd);
    let class_name = read_window_class(hwnd);

    let filter = WindowFilterInput {
        is_visible: is_visible || app_hidden,
        has_owner,
        ex_style,
        cloaked,
        is_own_process,
        class_name: &class_name,
    };
    if !is_taskbar_eligible_window(&filter) {
        return None;
    }

    let title = read_window_title(hwnd);
    let is_minimized = unsafe { IsIconic(hwnd) }.as_bool();
    if !app_hidden
        && ignore_background_processes_enabled()
        && probe_background_placeholder_window(hwnd, ex_style, is_minimized, &class_name, &title)
    {
        return None;
    }

    let effective_pid = resolve_effective_pid(hwnd, &class_name, host_pid);
    let (exe_path, proc_aumid) = query_process_exe_and_aumid(effective_pid);
    if let Some(spec) = own_spec {
        let norm_id = normalize_app_id(&spec.app_id);
        return Some(TrackedWindowRecord {
            info: RunningWindowInfo {
                hwnd: raw,
                app_id: norm_id.clone(),
                window_aumid: Some(norm_id.clone()),
                process_aumid: None,
                title,
                app_name: spec.app_name,
                exe_path,
                profile_directory: None,
                is_minimized,
            },
            pid: effective_pid,
            exe_key: None,
            aumid_key: Some(norm_id),
        });
    }
    let (win_aumid, profile_directory) = query_window_app_identity(hwnd);

    let window_aumid = win_aumid
        .map(|s| normalize_app_id(&s))
        .filter(|s| !s.is_empty());
    let process_aumid = proc_aumid
        .map(|s| normalize_app_id(&s))
        .filter(|s| !s.is_empty());

    let exe_key = exe_path
        .as_deref()
        .map(normalize_path_key)
        .filter(|s| !s.is_empty());
    let aumid_key = window_aumid.clone().or_else(|| process_aumid.clone());

    let app_id = aumid_key
        .clone()
        .or_else(|| exe_key.clone())
        .unwrap_or_else(|| format!("hwnd:{raw}"));

    let app_name = friendly_app_name(exe_path.as_deref(), &title);

    Some(TrackedWindowRecord {
        info: RunningWindowInfo {
            hwnd: raw,
            app_id,
            window_aumid,
            process_aumid,
            title,
            app_name,
            exe_path,
            profile_directory,
            is_minimized,
        },
        pid: effective_pid,
        exe_key,
        aumid_key,
    })
}

/// Enumerates all current top-level taskbar-eligible windows into full [`TrackedWindowRecord`]s.
pub(in super::super) fn enumerate_taskbar_window_records() -> Vec<TrackedWindowRecord> {
    let _com = ComGuard::init_sta();
    let current_pid = unsafe { GetCurrentProcessId() };

    struct EnumState {
        current_pid: u32,
        results: Vec<TrackedWindowRecord>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam.0 as *mut EnumState) };
        if let Some(record) = query_single_taskbar_window_record(hwnd, state.current_pid) {
            state.results.push(record);
        }
        BOOL(1)
    }

    let mut state = EnumState {
        current_pid,
        results: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM(&mut state as *mut EnumState as isize),
        );
    }
    state.results
}

/// Enumerates all current top-level taskbar-eligible windows using exact Windows Taskbar rules.
pub fn enumerate_taskbar_windows() -> Vec<RunningWindowInfo> {
    enumerate_taskbar_window_records()
        .into_iter()
        .map(|r| r.info)
        .collect()
}

/// Queries the current foreground window metadata for the Top MenuBar.
///
/// When the desktop wallpaper (`Progman` / `WorkerW` / `SHELLDLL_DefView`), native taskbar/overflow
/// island, minimized window (`IsIconic`), hidden/cloaked/tool/no-activate/zero-client-area helper
/// (e.g. `Snow_shot`), our own shell window, or no window is focused, returns an empty `app_name`
/// and `hwnd = 0` so `MenuBarView` displays the localized desktop fallback ("桌面" / "Desktop") cleanly and
/// `Window` menu actions never target background helpers or `Progman`.
pub fn get_foreground_info() -> ForegroundInfo {
    let _com = ComGuard::init_sta();
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() || !is_manageable_foreground_window(fg.0 as isize) {
        return ForegroundInfo::default();
    }

    let class_name = read_window_class(fg);
    let mut host_pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(fg, Some(&mut host_pid));
    }
    let effective_pid = resolve_effective_pid(fg, &class_name, host_pid);
    let (exe_path, _aumid) = query_process_exe_and_aumid(effective_pid);
    let window_title = read_window_title_nonblocking(fg);

    let process_name = exe_path
        .as_deref()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();

    let app_name = if let Some(spec) = crate::window_tracker::own_app_window_spec(fg.0 as isize) {
        spec.app_name
    } else if exe_path.is_none() && window_title.is_empty() {
        String::new()
    } else {
        friendly_app_name(exe_path.as_deref(), &window_title)
    };

    ForegroundInfo {
        app_name,
        window_title,
        process_name,
        hwnd: fg.0 as isize,
    }
}
