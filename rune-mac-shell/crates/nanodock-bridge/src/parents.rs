//! Process ancestry chain & console HWND inspection for `nanodock-bridge`.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

use shell_island_core::BridgeProcessOrigin;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Console::GetConsoleWindow;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

const MAX_DEPTH: usize = 12;

/// Walks `start`'s ancestor PID chain (nearest first), stopping on cycles, missing parents,
/// or `MAX_DEPTH`.
pub fn walk_chain(table: &[(u32, u32)], start: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut current = start;
    while out.len() < MAX_DEPTH {
        let Some(&(_, parent)) = table.iter().find(|(pid, _)| *pid == current) else {
            break;
        };
        if parent == 0 || parent == start || out.contains(&parent) {
            break;
        }
        out.push(parent);
        current = parent;
    }
    out
}

/// Captures the current process's ancestor PID chain and visible classic console HWND.
pub fn capture_origin() -> BridgeProcessOrigin {
    let table: Vec<(u32, u32)> = named_processes()
        .into_iter()
        .map(|(pid, parent, _)| (pid, parent))
        .collect();
    BridgeProcessOrigin {
        parents: walk_chain(&table, std::process::id()),
        console_hwnd: visible_console_hwnd(),
    }
}

/// Resolves the lower-cased parent executable stem for `pid` from a `(pid, parent_pid, exe)` table.
pub(crate) fn resolve_parent_stem(table: &[(u32, u32, String)], pid: u32) -> Option<String> {
    let parent = table.iter().find(|(entry_pid, _, _)| *entry_pid == pid)?.1;
    let exe = table
        .iter()
        .find(|(entry_pid, _, _)| *entry_pid == parent)?
        .2
        .to_ascii_lowercase();
    Some(exe.strip_suffix(".exe").unwrap_or(&exe).to_owned())
}

/// Returns the lower-cased parent executable stem (e.g. `"pwsh"`, `"python"`) as default
/// activity source when a script omits `--source`.
pub fn parent_process_stem() -> Option<String> {
    let table = named_processes();
    resolve_parent_stem(&table, std::process::id())
}

fn visible_console_hwnd() -> isize {
    unsafe {
        let hwnd: HWND = GetConsoleWindow();
        if hwnd.is_invalid() || !IsWindowVisible(hwnd).as_bool() {
            return 0;
        }
        hwnd.0 as isize
    }
}

fn named_processes() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            out.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_chain_and_stops_on_cycles() {
        let table = [(40, 30), (30, 20), (20, 10), (10, 5)];
        assert_eq!(walk_chain(&table, 40), vec![30, 20, 10, 5]);
        assert_eq!(walk_chain(&[(40, 30), (30, 20), (20, 30)], 40), vec![30, 20]);
    }
}
