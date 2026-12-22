//! Win32 window enumeration and safe foreground activation helpers for [`crate::im_monitor`].

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, TRUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SW_RESTORE,
    SetForegroundWindow, ShowWindow,
};
use windows::core::BOOL;

use crate::im_monitor::{ImWindowSample, classify_im_window_with_exe};

/// Safely restores and brings a target IM window to the foreground without `SendMessageW`.
pub fn focus_window(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let target = HWND(hwnd as *mut c_void);
    unsafe {
        if !IsWindow(Some(target)).as_bool() {
            return false;
        }
        if IsIconic(target).as_bool() {
            let _ = ShowWindow(target, SW_RESTORE);
        }

        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(target, None);
        let cur_tid = GetCurrentThreadId();

        let attached_fg =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let attached_target = target_tid != 0
            && target_tid != cur_tid
            && target_tid != fg_tid
            && AttachThreadInput(cur_tid, target_tid, true).as_bool();

        let _ = BringWindowToTop(target);
        let focused = SetForegroundWindow(target).as_bool();

        if attached_target {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
        focused
    }
}

struct SnapshotHandleGuard(HANDLE);

impl Drop for SnapshotHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub(crate) fn is_window_alive(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsWindow(Some(HWND(hwnd as *mut c_void))).as_bool() }
}

fn snapshot_process_exe_map() -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return map;
    };
    let _guard = SnapshotHandleGuard(snap);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap, &mut entry) }.is_err() {
        return map;
    }
    loop {
        let nul = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if nul > 0 {
            let name = String::from_utf16_lossy(&entry.szExeFile[..nul]);
            if !name.is_empty() {
                map.insert(entry.th32ProcessID, name);
            }
        }
        if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
            break;
        }
    }
    map
}

struct EnumImCtx {
    fg_hwnd: isize,
    pid_exe_map: HashMap<u32, String>,
    samples: Vec<ImWindowSample>,
}

pub(crate) fn enumerate_live_im_windows() -> Vec<ImWindowSample> {
    let fg_hwnd = unsafe { GetForegroundWindow().0 as isize };
    let mut ctx = EnumImCtx {
        fg_hwnd,
        pid_exe_map: snapshot_process_exe_map(),
        samples: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_im_window_proc), LPARAM(&raw mut ctx as isize));
    }
    ctx.samples
}

unsafe extern "system" fn enum_im_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let raw_hwnd = hwnd.0 as isize;
    if raw_hwnd == 0 {
        return TRUE;
    }
    let is_visible = unsafe { IsWindowVisible(hwnd).as_bool() };
    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    if !is_visible && !is_iconic {
        return TRUE;
    }

    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    // Never call `GetWindowTextW` on our own process's HWNDs from a background thread:
    // Windows sends synchronous `WM_GETTEXT` to the UI thread, causing ABBA deadlocks.
    if pid == std::process::id() {
        return TRUE;
    }

    let mut class_buf = [0u16; 128];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    if class_len <= 0 {
        return TRUE;
    }
    let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);

    let mut title_buf = [0u16; 256];
    let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    let title = if title_len > 0 {
        String::from_utf16_lossy(&title_buf[..title_len as usize])
    } else {
        String::new()
    };

    let ctx = unsafe { &mut *(lparam.0 as *mut EnumImCtx) };
    let exe_name = ctx.pid_exe_map.get(&pid).map(String::as_str).unwrap_or("");
    let app = classify_im_window_with_exe(&class_name, &title, exe_name);

    if let Some(app) = app {
        ctx.samples.push(ImWindowSample {
            hwnd: raw_hwnd,
            app,
            class_name,
            title,
            is_foreground: raw_hwnd == ctx.fg_hwnd,
            is_iconic,
        });
    }
    TRUE
}
