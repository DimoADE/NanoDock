//! Resolves a `BridgeProcessOrigin` (bridge ancestor PID chain + classic console HWND) to
//! the nearest visible non-shell top-level window for "Open terminal" and foreground checks.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

use shell_island_core::BridgeProcessOrigin;

use crate::agent_watcher::{enumerate_top_level_windows, focus_agent_window};

const NON_TERMINAL_EXES: [&str; 2] = ["explorer.exe", "dllhost.exe"];

/// Pure selection rule: picks the nearest ancestor PID owning a visible top-level window
/// (excluding Explorer / dllhost), falling back to `origin.console_hwnd` when still alive.
pub fn pick_terminal_window(
    origin: &BridgeProcessOrigin,
    windows: &[(isize, u32, Option<String>)],
) -> Option<isize> {
    let is_terminal = |(_, _, exe): &&(isize, u32, Option<String>)| {
        exe.as_deref()
            .is_none_or(|name| !NON_TERMINAL_EXES.contains(&name.to_ascii_lowercase().as_str()))
    };
    origin
        .parents
        .iter()
        .find_map(|pid| {
            windows
                .iter()
                .filter(is_terminal)
                .find(|(_, p, _)| p == pid)
                .map(|(hwnd, ..)| *hwnd)
        })
        .or_else(|| {
            (origin.console_hwnd != 0
                && windows
                    .iter()
                    .any(|(hwnd, ..)| *hwnd == origin.console_hwnd))
            .then_some(origin.console_hwnd)
        })
}

fn snapshot_pid_exe_names() -> std::collections::HashMap<u32, String> {
    let mut map = std::collections::HashMap::new();
    #[cfg(target_os = "windows")]
    {
        use std::mem::size_of;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        };

        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return map;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
            map.insert(entry.th32ProcessID, name);
            ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
        }
        let _ = unsafe { CloseHandle(snap) };
    }
    map
}

fn live_windows() -> Vec<(isize, u32, Option<String>)> {
    let exe_by_pid = snapshot_pid_exe_names();
    enumerate_top_level_windows()
        .into_iter()
        .map(|w| {
            let exe = exe_by_pid.get(&w.process_id).cloned();
            (w.hwnd, w.process_id, exe)
        })
        .collect()
}

/// Resolves `origin` against current top-level Win32 windows.
pub fn resolve_origin_hwnd(origin: &BridgeProcessOrigin) -> Option<isize> {
    if origin.parents.is_empty() && origin.console_hwnd == 0 {
        return None;
    }
    let windows = live_windows();
    pick_terminal_window(origin, &windows)
}

/// Returns `true` when the originating terminal is currently the foreground window.
pub fn is_origin_in_front(origin: &BridgeProcessOrigin) -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

        let front = unsafe { GetForegroundWindow() }.0 as isize;
        front != 0 && resolve_origin_hwnd(origin) == Some(front)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = origin;
        false
    }
}

/// Brings the originating terminal window for `origin` to the foreground.
pub fn focus_origin(origin: &BridgeProcessOrigin) -> bool {
    match resolve_origin_hwnd(origin) {
        Some(hwnd) => focus_agent_window(hwnd),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(hwnd: isize, pid: u32, exe: &str) -> (isize, u32, Option<String>) {
        (hwnd, pid, Some(exe.to_owned()))
    }

    #[test]
    fn picks_nearest_non_shell_ancestor_or_console_fallback() {
        let wt = BridgeProcessOrigin {
            parents: vec![30, 20, 10, 5],
            console_hwnd: 0,
        };
        let wins = [
            win(1, 5, "explorer.exe"),
            win(2, 10, "windowsterminal.exe"),
            win(3, 99, "chrome.exe"),
        ];
        assert_eq!(pick_terminal_window(&wt, &wins), Some(2));

        let conhost = BridgeProcessOrigin {
            parents: vec![30, 5],
            console_hwnd: 9,
        };
        assert_eq!(
            pick_terminal_window(&conhost, &[win(1, 5, "explorer.exe"), win(9, 444, "conhost.exe")]),
            Some(9)
        );
        assert_eq!(
            pick_terminal_window(&conhost, &[win(1, 5, "explorer.exe")]),
            None
        );
    }
}
