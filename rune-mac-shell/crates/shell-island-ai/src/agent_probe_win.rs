//! Read-only Win32 process & local AI CLI activity probing for [`crate::agent_watcher`].
//!
//! Safety invariant: strictly read-only. Enumerates running processes via ToolHelp32 snapshot
//! and inspects file modification timestamps (`fs::metadata`) without ever mutating any
//! third-party CLI or IDE directory.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use shell_island_core::{AiAgentKind, AiAgentStatus};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
    TH32CS_SNAPPROCESS,
};

use crate::agent_watcher::{AgentHintSignal, ObservedWindow, is_terminal_class};

/// File modification age (seconds) considered active `Thinking`.
pub const AGENT_THINKING_MTIME_SECS: i64 = 20;
const MAX_DIR_ENTRIES_PER_SCAN: usize = 256;

const HOST_APP_SUFFIXES: &[&str] = &[
    "dimo",
    "cursor",
    "windsurf",
    "claude code",
    "claude",
    "codex",
    "codex cli",
    "antigravity",
    "visual studio code",
    "windows powershell",
    "powershell",
    "command prompt",
    "windows terminal",
];

struct SnapshotGuard(HANDLE);

impl Drop for SnapshotGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Snapshot of running Windows processes (`pid -> lowercase exe name`, plus lowercase exe set).
#[derive(Debug, Default)]
pub(crate) struct ProcessSnapshot {
    pub pid_to_exe: HashMap<u32, String>,
    pub running_exes: HashSet<String>,
}

impl ProcessSnapshot {
    pub fn has_any(&self, names: &[&str]) -> bool {
        names.iter().any(|&n| self.running_exes.contains(n))
    }
}

/// Enumerates running Windows processes via `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)`.
pub(crate) fn snapshot_running_processes() -> ProcessSnapshot {
    let mut out = ProcessSnapshot::default();
    let Ok(handle) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out;
    };
    if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
        return out;
    }
    let _guard = SnapshotGuard(handle);

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    if unsafe { Process32FirstW(handle, &mut entry) }.is_err() {
        return out;
    }
    loop {
        let nul_pos = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if nul_pos > 0 {
            let exe = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]).to_ascii_lowercase();
            out.pid_to_exe.insert(entry.th32ProcessID, exe.clone());
            out.running_exes.insert(exe);
        }
        if unsafe { Process32NextW(handle, &mut entry) }.is_err() {
            break;
        }
    }
    out
}

/// Returns `true` if the window title or executable matches the Dimo desktop host.
pub(crate) fn is_dimo_window(title: &str, exe_lower: Option<&str>) -> bool {
    if exe_lower.is_some_and(|e| e == "dimo.exe") {
        return true;
    }
    let lower = title.trim().to_ascii_lowercase();
    lower == "dimo"
        || lower.ends_with(" | dimo")
        || lower.ends_with(" - dimo")
        || lower.ends_with(" — dimo")
        || lower.ends_with(" – dimo")
}

/// Extracts a concise workspace name from a host window title (e.g. `"NanoDock | Dimo"` -> `"NanoDock"`).
pub(crate) fn extract_host_workspace_name(title: &str) -> Option<String> {
    let cleaned = title.trim();
    if cleaned.is_empty() {
        return None;
    }
    let parts: Vec<&str> = cleaned
        .split(['—', '–', '|'])
        .flat_map(|chunk| chunk.split(" - "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    if parts.len() >= 2 {
        for part in parts.iter().rev() {
            let lower = part.to_ascii_lowercase();
            if !HOST_APP_SUFFIXES.contains(&lower.as_str()) {
                return Some((*part).to_owned());
            }
        }
    }
    let lower = cleaned.to_ascii_lowercase();
    if HOST_APP_SUFFIXES.contains(&lower.as_str()) {
        return None;
    }
    Some(cleaned.chars().take(48).collect())
}

fn score_host_window(
    win: &ObservedWindow,
    kind: AiAgentKind,
    exe_lower: Option<&str>,
) -> u8 {
    let lower = win.title.trim().to_ascii_lowercase();
    let direct_match = match kind {
        AiAgentKind::Antigravity => {
            lower.contains("antigravity")
                || exe_lower.is_some_and(|e| e == "antigravity.exe")
                || (is_terminal_class(&win.class_name)
                    && (lower == "agy" || lower.contains("agy ") || lower.ends_with(" agy")))
        }
        AiAgentKind::ClaudeCode => {
            lower.contains("claude") || exe_lower.is_some_and(|e| e == "claude.exe")
        }
        AiAgentKind::CodexCli => {
            lower.contains("codex") || exe_lower.is_some_and(|e| e == "codex.exe")
        }
        AiAgentKind::Cursor => {
            lower.contains("cursor") || exe_lower.is_some_and(|e| e == "cursor.exe")
        }
        AiAgentKind::Windsurf => {
            lower.contains("windsurf") || exe_lower.is_some_and(|e| e == "windsurf.exe")
        }
    };
    if direct_match {
        return 100;
    }
    if is_dimo_window(&win.title, exe_lower) {
        return 80;
    }
    if lower.ends_with(" - cursor")
        || lower.ends_with(" - windsurf")
        || lower.ends_with(" - visual studio code")
        || exe_lower.is_some_and(|e| matches!(e, "cursor.exe" | "windsurf.exe" | "code.exe"))
    {
        return 60;
    }
    if is_terminal_class(&win.class_name)
        || exe_lower.is_some_and(|e| {
            matches!(
                e,
                "windowsterminal.exe"
                    | "wt.exe"
                    | "wezterm-gui.exe"
                    | "alacritty.exe"
                    | "powershell.exe"
                    | "pwsh.exe"
                    | "cmd.exe"
            )
        })
    {
        return 40;
    }
    0
}

/// Selects the best focusable host window for a running CLI agent so "切回窗口" works.
pub(crate) fn select_best_host_window<'a>(
    windows: &'a [ObservedWindow],
    kind: AiAgentKind,
    pid_to_exe: &HashMap<u32, String>,
) -> Option<&'a ObservedWindow> {
    windows
        .iter()
        .filter_map(|win| {
            let exe = pid_to_exe.get(&win.process_id).map(String::as_str);
            let score = score_host_window(win, kind, exe);
            (score > 0).then_some((score, win))
        })
        .max_by_key(|&(score, _)| score)
        .map(|(_, win)| win)
}

fn file_mtime_unix_secs(path: &Path) -> Option<i64> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let dur = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(dur.as_secs() as i64)
}

fn scan_latest_mtime_recursive(path: &Path, depth_left: usize, best: &mut Option<i64>) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if let Ok(modified) = meta.modified()
        && let Ok(dur) = modified.duration_since(UNIX_EPOCH)
    {
        let secs = dur.as_secs() as i64;
        if best.is_none_or(|prev| secs > prev) {
            *best = Some(secs);
        }
    }
    if !meta.is_dir() || depth_left == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten().take(MAX_DIR_ENTRIES_PER_SCAN) {
        scan_latest_mtime_recursive(&entry.path(), depth_left - 1, best);
    }
}

/// Computes the latest modification Unix timestamp across files and shallow directories.
pub fn latest_activity_mtime_secs(paths: &[(PathBuf, usize)]) -> Option<i64> {
    let mut best: Option<i64> = None;
    for (path, depth) in paths {
        if *depth == 0 {
            if let Some(ts) = file_mtime_unix_secs(path)
                && best.is_none_or(|prev| ts > prev)
            {
                best = Some(ts);
            }
        } else {
            scan_latest_mtime_recursive(path, *depth, &mut best);
        }
    }
    best
}

/// Static descriptor for a locally probed CLI coding agent.
#[derive(Debug, Clone, Copy)]
pub struct ProcessAgentSpec<'a> {
    pub session_id: &'a str,
    pub kind: AiAgentKind,
    pub default_workspace: &'a str,
    pub thinking_detail: &'a str,
    pub idle_detail: &'a str,
}

/// Pure helper converting a detected running CLI process + activity mtime into an [`AgentHintSignal`].
pub fn build_process_activity_hint(
    spec: ProcessAgentSpec<'_>,
    host_window: Option<&ObservedWindow>,
    latest_mtime_secs: Option<i64>,
    now_unix_secs: i64,
) -> AgentHintSignal {
    let is_thinking = latest_mtime_secs.is_some_and(|mtime| {
        let age = now_unix_secs - mtime;
        (-5..=AGENT_THINKING_MTIME_SECS).contains(&age)
    });
    let (status, status_detail) = if is_thinking {
        (AiAgentStatus::Thinking, spec.thinking_detail.to_owned())
    } else {
        (AiAgentStatus::Idle, spec.idle_detail.to_owned())
    };
    let workspace_name = host_window
        .and_then(|w| extract_host_workspace_name(&w.title))
        .unwrap_or_else(|| spec.default_workspace.to_owned());

    AgentHintSignal {
        session_id: spec.session_id.to_owned(),
        kind: spec.kind,
        workspace_name,
        status,
        status_detail,
        target_hwnd: host_window.map(|w| w.hwnd),
        updated_unix_secs: now_unix_secs,
    }
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Strictly read-only probe of running local AI CLI processes (`agy.exe`, `claude.exe`, `codex.exe`)
/// and their local session activity mtimes, paired with the best focusable host window HWND.
pub fn probe_local_agent_activity(
    windows: &[ObservedWindow],
    now_unix_secs: i64,
) -> Vec<AgentHintSignal> {
    let procs = snapshot_running_processes();
    let home = user_home_dir();
    let mut signals = Vec::new();

    if procs.has_any(&["agy.exe", "antigravity.exe"]) {
        let host = select_best_host_window(windows, AiAgentKind::Antigravity, &procs.pid_to_exe);
        let mtime = home.as_ref().and_then(|h| {
            let root = h.join(".gemini").join("antigravity-cli");
            latest_activity_mtime_secs(&[
                (root.join("conversations"), 1),
                (root.join("conversation_summaries.db"), 0),
                (root.join("conversation_summaries.db-wal"), 0),
                (root.join("brain"), 2),
            ])
        });
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:antigravity",
                kind: AiAgentKind::Antigravity,
                default_workspace: "Antigravity CLI",
                thinking_detail: "Antigravity 正在推理与执行",
                idle_detail: "Antigravity CLI 运行中",
            },
            host,
            mtime,
            now_unix_secs,
        ));
    }

    if procs.has_any(&["claude.exe"]) {
        let host = select_best_host_window(windows, AiAgentKind::ClaudeCode, &procs.pid_to_exe);
        let mtime = home.as_ref().and_then(|h| {
            let root = h.join(".claude");
            latest_activity_mtime_secs(&[(root.join("projects"), 2), (root.join("sessions"), 1)])
        });
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:claude-code",
                kind: AiAgentKind::ClaudeCode,
                default_workspace: "Claude Code",
                thinking_detail: "Claude Code 正在推理与执行",
                idle_detail: "Claude Code 运行中",
            },
            host,
            mtime,
            now_unix_secs,
        ));
    }

    if procs.has_any(&["codex.exe"]) {
        let host = select_best_host_window(windows, AiAgentKind::CodexCli, &procs.pid_to_exe);
        let mtime = home.as_ref().and_then(|h| {
            let root = h.join(".codex");
            latest_activity_mtime_secs(&[
                (root.join("sessions"), 4),
                (root.join("state_5.sqlite"), 0),
                (root.join("state_5.sqlite-wal"), 0),
                (root.join("thread_history_1.sqlite"), 0),
                (root.join("thread_history_1.sqlite-wal"), 0),
            ])
        });
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:codex-cli",
                kind: AiAgentKind::CodexCli,
                default_workspace: "Codex CLI",
                thinking_detail: "Codex CLI 正在推理与执行",
                idle_detail: "Codex CLI 运行中",
            },
            host,
            mtime,
            now_unix_secs,
        ));
    }

    signals
}
