//! Read-only Win32 process & local AI CLI/IDE activity probing for [`crate::agent_watcher`].
//!
//! Safety invariant: strictly read-only. Enumerates running processes via ToolHelp32 snapshot
//! and inspects file modification timestamps (`fs::metadata`) without ever mutating any
//! third-party CLI or IDE directory.

use std::collections::{HashMap, HashSet, VecDeque};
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
/// Minimum elapsed span (seconds) between the first and latest file modification inside a single
/// activity burst before heuristic mtime polling promotes an agent to `Thinking`.
///
/// Eliminates false `Thinking -> Completed` alerts caused by one-shot metadata reads, SQLite WAL
/// checkpoints, opening an already-finished conversation, or NanoDock startup seeding.
pub const MIN_SUSTAINED_THINKING_SPAN_SECS: i64 = 3;
const HOSTED_AGENT_ACTIVE_WINDOW_SECS: i64 = 10 * 60;
const MAX_DIR_ENTRIES_PER_SCAN: usize = 256;

const HOST_RUNTIME_EXES: &[&str] = &[
    "node.exe",
    "pwsh.exe",
    "powershell.exe",
    "wt.exe",
    "windowsterminal.exe",
    "cmd.exe",
];

const TERMINAL_EXES: &[&str] = &[
    "windowsterminal.exe",
    "wt.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "node.exe",
];

const SPINNER_CHARS: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏', '✳', '⏳'];

const HOST_APP_SUFFIXES: &[&str] = &[
    "dimo",
    "cursor",
    "windsurf",
    "claude code",
    "claude-code",
    "claude",
    "codex",
    "codex cli",
    "codex-cli",
    "antigravity",
    "visual studio code",
    "windows powershell",
    "powershell",
    "pwsh",
    "command prompt",
    "windows terminal",
    "cmd.exe",
    "node.exe",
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

/// Snapshot of running Windows processes (`pid -> lowercase exe`, parent->children tree, exe set).
#[derive(Debug, Default)]
pub(crate) struct ProcessSnapshot {
    pub pid_to_exe: HashMap<u32, String>,
    pub children_by_parent: HashMap<u32, Vec<u32>>,
    pub running_exes: HashSet<String>,
}

impl ProcessSnapshot {
    pub fn has_any(&self, names: &[&str]) -> bool {
        names.iter().any(|&n| self.running_exes.contains(n))
    }

    pub fn has_descendant_exe(&self, root_pid: u32, exes: &[&str], max_depth: usize) -> bool {
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back((root_pid, 0usize));
        visited.insert(root_pid);

        while let Some((pid, depth)) = queue.pop_front() {
            if depth > 0
                && self
                    .pid_to_exe
                    .get(&pid)
                    .is_some_and(|e| exes.contains(&e.as_str()))
            {
                return true;
            }
            if depth >= max_depth {
                continue;
            }
            if let Some(children) = self.children_by_parent.get(&pid) {
                for &child in children {
                    if visited.insert(child) {
                        queue.push_back((child, depth + 1));
                    }
                }
            }
        }
        false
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
            let pid = entry.th32ProcessID;
            let ppid = entry.th32ParentProcessID;
            out.pid_to_exe.insert(pid, exe.clone());
            if ppid != 0 && ppid != pid {
                out.children_by_parent.entry(ppid).or_default().push(pid);
            }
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

fn contains_word_token(haystack: &str, word: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .any(|tok| tok == word)
}

fn is_shell_or_node_window(win: &ObservedWindow, exe_lower: Option<&str>) -> bool {
    is_terminal_class(&win.class_name)
        || exe_lower.is_some_and(|e| TERMINAL_EXES.contains(&e))
}

fn strip_title_decorations(raw: &str) -> &str {
    let trimmed = raw.trim().trim_start_matches(|c: char| {
        SPINNER_CHARS.contains(&c)
            || matches!(c, '✓' | '✔' | '✅' | '•' | '●' | '▸' | '▶' | ' ')
    });
    trimmed
        .strip_prefix("Administrator:")
        .or_else(|| trimmed.strip_prefix("管理员:"))
        .or_else(|| trimmed.strip_prefix("管理员："))
        .or_else(|| trimmed.strip_prefix("PS "))
        .map(str::trim)
        .unwrap_or(trimmed)
}

fn extract_path_tail(segment: &str) -> Option<String> {
    let trimmed = segment.trim().trim_end_matches(['\\', '/']);
    let looks_like_path = (trimmed.len() >= 3
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
        && matches!(trimmed.as_bytes()[2], b'\\' | b'/'))
        || trimmed.starts_with("\\\\")
        || trimmed.starts_with("~/");
    if !looks_like_path {
        return None;
    }
    let tail = trimmed.rsplit(['\\', '/']).next()?.trim();
    (!tail.is_empty()).then(|| tail.to_owned())
}

/// Extracts a concise workspace name from a host window title (e.g. `"NanoDock | Dimo"` -> `"NanoDock"`).
pub(crate) fn extract_host_workspace_name(title: &str) -> Option<String> {
    let cleaned = strip_title_decorations(title);
    if cleaned.is_empty() {
        return None;
    }
    let parts: Vec<&str> = cleaned
        .split(['—', '–', '|'])
        .flat_map(|chunk| chunk.split(" - "))
        .map(strip_title_decorations)
        .filter(|s| !s.is_empty())
        .collect();

    if parts.len() >= 2 {
        for part in parts.iter().rev() {
            let lower = part.to_ascii_lowercase();
            if HOST_APP_SUFFIXES.contains(&lower.as_str()) {
                continue;
            }
            if let Some(tail) = extract_path_tail(part) {
                return Some(tail);
            }
            return Some((*part).to_owned());
        }
    }
    let lower = cleaned.to_ascii_lowercase();
    if HOST_APP_SUFFIXES.contains(&lower.as_str()) {
        return None;
    }
    if let Some(tail) = extract_path_tail(cleaned) {
        return Some(tail);
    }
    Some(cleaned.chars().take(48).collect())
}

fn is_direct_window_match(win: &ObservedWindow, kind: AiAgentKind, exe_lower: Option<&str>) -> bool {
    let lower = win.title.trim().to_ascii_lowercase();
    let shell_like = is_shell_or_node_window(win, exe_lower);
    match kind {
        AiAgentKind::Antigravity => {
            lower.contains("antigravity")
                || exe_lower.is_some_and(|e| matches!(e, "antigravity.exe" | "agy.exe"))
                || (shell_like && contains_word_token(&lower, "agy"))
        }
        AiAgentKind::ClaudeCode => {
            lower.contains("claude code")
                || lower.contains("claude-code")
                || exe_lower.is_some_and(|e| e == "claude.exe")
                || (shell_like && (contains_word_token(&lower, "claude") || win.title.contains('✳')))
        }
        AiAgentKind::CodexCli => {
            lower.contains("codex cli")
                || lower.contains("codex-cli")
                || exe_lower.is_some_and(|e| e == "codex.exe")
                || (shell_like && contains_word_token(&lower, "codex"))
        }
        AiAgentKind::OpenCode => {
            lower.contains("opencode")
                || exe_lower.is_some_and(|e| e == "opencode.exe")
                || (shell_like && contains_word_token(&lower, "opencode"))
        }
        AiAgentKind::Cursor => {
            exe_lower.is_some_and(|e| e == "cursor.exe")
                || lower == "cursor"
                || lower.ends_with(" - cursor")
                || lower.ends_with(" — cursor")
                || lower.contains("cursor ai")
        }
        AiAgentKind::Windsurf => {
            exe_lower.is_some_and(|e| e == "windsurf.exe")
                || lower == "windsurf"
                || lower.ends_with(" - windsurf")
                || lower.ends_with(" — windsurf")
                || lower.contains("windsurf")
        }
    }
}

fn score_host_window(
    win: &ObservedWindow,
    kind: AiAgentKind,
    procs: &ProcessSnapshot,
) -> u8 {
    let exe_lower = procs.pid_to_exe.get(&win.process_id).map(String::as_str);
    let lower = win.title.trim().to_ascii_lowercase();
    let has_agent_child = procs.has_descendant_exe(
        win.process_id,
        &["node.exe", "claude.exe", "codex.exe", "agy.exe", "pwsh.exe", "powershell.exe"],
        4,
    );

    if is_direct_window_match(win, kind, exe_lower) {
        return if has_agent_child { 120 } else { 105 };
    }
    if matches!(kind, AiAgentKind::Cursor | AiAgentKind::Windsurf) {
        return 0;
    }
    if is_dimo_window(&win.title, exe_lower) {
        return 85;
    }
    if is_shell_or_node_window(win, exe_lower) && has_agent_child {
        return 75;
    }
    if lower.ends_with(" - cursor")
        || lower.ends_with(" - windsurf")
        || lower.ends_with(" - visual studio code")
        || exe_lower.is_some_and(|e| matches!(e, "cursor.exe" | "windsurf.exe" | "code.exe"))
    {
        return 60;
    }
    if is_shell_or_node_window(win, exe_lower) {
        return 40;
    }
    0
}

/// Selects the best focusable host window for a running CLI/IDE agent so "切回窗口" works.
pub(crate) fn select_best_host_window<'a>(
    windows: &'a [ObservedWindow],
    kind: AiAgentKind,
    procs: &ProcessSnapshot,
) -> Option<&'a ObservedWindow> {
    windows
        .iter()
        .filter_map(|win| {
            let score = score_host_window(win, kind, procs);
            (score > 0).then_some((score, win))
        })
        .max_by_key(|&(score, _)| score)
        .map(|(_, win)| win)
}

fn select_direct_host_window<'a>(
    windows: &'a [ObservedWindow],
    kind: AiAgentKind,
    procs: &ProcessSnapshot,
) -> Option<&'a ObservedWindow> {
    windows
        .iter()
        .filter(|win| {
            let exe = procs.pid_to_exe.get(&win.process_id).map(String::as_str);
            is_direct_window_match(win, kind, exe)
        })
        .max_by_key(|win| score_host_window(win, kind, procs))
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

/// Static descriptor for a locally probed CLI/IDE coding agent.
#[derive(Debug, Clone, Copy)]
pub struct ProcessAgentSpec<'a> {
    pub session_id: &'a str,
    pub kind: AiAgentKind,
    pub default_workspace: &'a str,
    pub thinking_detail: &'a str,
    pub idle_detail: &'a str,
}

fn title_indicates_approval(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    lower.contains("approval")
        || lower.contains("approve")
        || lower.contains("permission")
        || lower.contains("confirm")
        || title.contains("等待确认")
        || title.contains("需要审批")
        || title.contains("待批准")
}

fn title_indicates_thinking(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    SPINNER_CHARS.iter().any(|&c| title.contains(c))
        || lower.contains("thinking")
        || lower.contains("generating")
        || lower.contains("working")
        || lower.contains("running")
        || lower.contains("streaming")
        || title.contains("思考中")
        || title.contains("执行中")
}

/// Pure helper converting a detected running CLI/IDE process + activity mtime into an [`AgentHintSignal`].
pub fn build_process_activity_hint(
    spec: ProcessAgentSpec<'_>,
    host_window: Option<&ObservedWindow>,
    latest_mtime_secs: Option<i64>,
    now_unix_secs: i64,
) -> AgentHintSignal {
    let mtime_thinking = latest_mtime_secs.is_some_and(|mtime| {
        let age = now_unix_secs - mtime;
        (-5..=AGENT_THINKING_MTIME_SECS).contains(&age)
    });
    let title_approval = host_window.is_some_and(|w| title_indicates_approval(&w.title));
    let title_thinking = host_window.is_some_and(|w| title_indicates_thinking(&w.title));

    let (status, status_detail) = if title_approval {
        (AiAgentStatus::NeedsApproval, "等待用户审批操作".to_owned())
    } else if mtime_thinking || title_thinking {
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

fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

fn mtime_recently_active(mtime: Option<i64>, now_unix_secs: i64) -> bool {
    mtime.is_some_and(|ts| {
        let age = now_unix_secs - ts;
        (-5..=HOSTED_AGENT_ACTIVE_WINDOW_SECS).contains(&age)
    })
}

/// Per-agent directory modification timestamps used by [`probe_agents_from_snapshot`].
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AgentActivityMtimes {
    pub antigravity: Option<i64>,
    pub claude: Option<i64>,
    pub codex: Option<i64>,
    pub cursor: Option<i64>,
    pub windsurf: Option<i64>,
}

#[derive(Debug, Default, Clone, Copy)]
struct AgentMtimeTrack {
    baseline_seeded: bool,
    last_mtime: Option<i64>,
    burst_start_mtime: Option<i64>,
    burst_updates: u32,
}

impl AgentMtimeTrack {
    fn observe(&mut self, raw_mtime: Option<i64>, now_unix_secs: i64) -> Option<i64> {
        let Some(mtime) = raw_mtime else {
            self.burst_start_mtime = None;
            self.burst_updates = 0;
            return None;
        };
        // First observation seeds the baseline without claiming active `Thinking` so sessions
        // that finished before NanoDock started never emit a phantom completion banner.
        if !self.baseline_seeded {
            self.baseline_seeded = true;
            self.last_mtime = Some(mtime);
            return None;
        }

        let age = now_unix_secs - mtime;
        if !(-5..=AGENT_THINKING_MTIME_SECS).contains(&age) {
            self.last_mtime = Some(mtime);
            self.burst_start_mtime = None;
            self.burst_updates = 0;
            return None;
        }

        match self.last_mtime {
            Some(prev) if mtime > prev => {
                let continuous = self.burst_start_mtime.is_some()
                    && (mtime - prev) <= AGENT_THINKING_MTIME_SECS;
                if continuous {
                    self.burst_updates = self.burst_updates.saturating_add(1);
                } else {
                    self.burst_start_mtime = Some(mtime);
                    self.burst_updates = 1;
                }
                self.last_mtime = Some(mtime);
            }
            None => {
                self.last_mtime = Some(mtime);
                self.burst_start_mtime = Some(mtime);
                self.burst_updates = 1;
            }
            _ => {}
        }

        let span = self
            .burst_start_mtime
            .map_or(0, |start| mtime.saturating_sub(start));
        if self.burst_updates >= 2 && span >= MIN_SUSTAINED_THINKING_SPAN_SECS {
            Some(mtime)
        } else {
            None
        }
    }
}

/// Stateful filter requiring baseline seeding + sustained multi-write activity before heuristic
/// mtime observations promote a local coding agent to `Thinking`.
#[derive(Debug, Default, Clone)]
pub(crate) struct MtimeActivityTracker {
    antigravity: AgentMtimeTrack,
    claude: AgentMtimeTrack,
    codex: AgentMtimeTrack,
    cursor: AgentMtimeTrack,
    windsurf: AgentMtimeTrack,
}

impl MtimeActivityTracker {
    pub(crate) fn filter_sustained(
        &mut self,
        raw: AgentActivityMtimes,
        now_unix_secs: i64,
    ) -> AgentActivityMtimes {
        AgentActivityMtimes {
            antigravity: self.antigravity.observe(raw.antigravity, now_unix_secs),
            claude: self.claude.observe(raw.claude, now_unix_secs),
            codex: self.codex.observe(raw.codex, now_unix_secs),
            cursor: self.cursor.observe(raw.cursor, now_unix_secs),
            windsurf: self.windsurf.observe(raw.windsurf, now_unix_secs),
        }
    }
}

/// Scans only live Antigravity turn execution files (`conversations/*.db-wal` and
/// `brain/<id>/.system_generated/logs/transcript.jsonl`), intentionally skipping
/// `conversation_summaries.db`, `.db` checkpoints, `.user_uploaded/`, and `scratch/` which are
/// touched when opening or browsing already-finished conversations.
fn latest_antigravity_turn_mtime_secs(root: &Path) -> Option<i64> {
    let mut best: Option<i64> = None;
    let mut bump = |ts: i64| {
        if best.is_none_or(|prev| ts > prev) {
            best = Some(ts);
        }
    };

    if let Ok(entries) = fs::read_dir(root.join("conversations")) {
        for entry in entries.flatten().take(MAX_DIR_ENTRIES_PER_SCAN) {
            let path = entry.path();
            let is_wal = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".db-wal"));
            if is_wal && let Some(ts) = file_mtime_unix_secs(&path) {
                bump(ts);
            }
        }
    }

    if let Ok(entries) = fs::read_dir(root.join("brain")) {
        for entry in entries.flatten().take(MAX_DIR_ENTRIES_PER_SCAN) {
            let log_path = entry
                .path()
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            if let Some(ts) = file_mtime_unix_secs(&log_path) {
                bump(ts);
            }
        }
    }

    best
}

/// Pure testable agent probe evaluating direct executables AND hosted `node.exe`/`pwsh.exe`/
/// `powershell.exe`/`wt.exe` sessions against window titles and activity mtimes.
pub(crate) fn probe_agents_from_snapshot(
    procs: &ProcessSnapshot,
    windows: &[ObservedWindow],
    mtimes: AgentActivityMtimes,
    now_unix_secs: i64,
) -> Vec<AgentHintSignal> {
    let has_host_runtime = procs.has_any(HOST_RUNTIME_EXES);
    let mut signals = Vec::new();

    // 1. Antigravity (direct `agy.exe`/`antigravity.exe` or hosted in terminal/shell/node).
    let agy_direct_proc = procs.has_any(&["agy.exe", "antigravity.exe"]);
    let agy_direct_win = select_direct_host_window(windows, AiAgentKind::Antigravity, procs);
    if agy_direct_proc
        || (has_host_runtime
            && (agy_direct_win.is_some() || mtime_recently_active(mtimes.antigravity, now_unix_secs)))
    {
        let host = agy_direct_win.or_else(|| select_best_host_window(windows, AiAgentKind::Antigravity, procs));
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:antigravity",
                kind: AiAgentKind::Antigravity,
                default_workspace: "Antigravity CLI",
                thinking_detail: "Antigravity 正在推理与执行",
                idle_detail: "Antigravity CLI 运行中",
            },
            host,
            mtimes.antigravity,
            now_unix_secs,
        ));
    }

    // 2. Claude Code (direct `claude.exe` or hosted via `node.exe`/`pwsh.exe`/`powershell.exe`/`wt.exe`).
    let claude_direct_proc = procs.has_any(&["claude.exe"]);
    let claude_direct_win = select_direct_host_window(windows, AiAgentKind::ClaudeCode, procs);
    if claude_direct_proc
        || (has_host_runtime
            && (claude_direct_win.is_some() || mtime_recently_active(mtimes.claude, now_unix_secs)))
    {
        let host = claude_direct_win.or_else(|| select_best_host_window(windows, AiAgentKind::ClaudeCode, procs));
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:claude-code",
                kind: AiAgentKind::ClaudeCode,
                default_workspace: "Claude Code",
                thinking_detail: "Claude Code 正在推理与执行",
                idle_detail: "Claude Code 运行中",
            },
            host,
            mtimes.claude,
            now_unix_secs,
        ));
    }

    // 3. Codex CLI (direct `codex.exe` or hosted via `node.exe`/`pwsh.exe`/`powershell.exe`/`wt.exe`).
    let codex_direct_proc = procs.has_any(&["codex.exe"]);
    let codex_direct_win = select_direct_host_window(windows, AiAgentKind::CodexCli, procs);
    if codex_direct_proc
        || (has_host_runtime
            && (codex_direct_win.is_some() || mtime_recently_active(mtimes.codex, now_unix_secs)))
    {
        let host = codex_direct_win.or_else(|| select_best_host_window(windows, AiAgentKind::CodexCli, procs));
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:codex-cli",
                kind: AiAgentKind::CodexCli,
                default_workspace: "Codex CLI",
                thinking_detail: "Codex CLI 正在推理与执行",
                idle_detail: "Codex CLI 运行中",
            },
            host,
            mtimes.codex,
            now_unix_secs,
        ));
    }

    // 4. Cursor IDE (`cursor.exe` or matching Cursor window).
    let cursor_direct_proc = procs.has_any(&["cursor.exe"]);
    let cursor_direct_win = select_direct_host_window(windows, AiAgentKind::Cursor, procs);
    if cursor_direct_proc || (has_host_runtime && cursor_direct_win.is_some()) {
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:cursor",
                kind: AiAgentKind::Cursor,
                default_workspace: "Cursor",
                thinking_detail: "Cursor Agent 正在推理与编辑",
                idle_detail: "Cursor 运行中",
            },
            cursor_direct_win,
            mtimes.cursor,
            now_unix_secs,
        ));
    }

    // 5. Windsurf IDE (`windsurf.exe` or matching Windsurf window).
    let windsurf_direct_proc = procs.has_any(&["windsurf.exe"]);
    let windsurf_direct_win = select_direct_host_window(windows, AiAgentKind::Windsurf, procs);
    if windsurf_direct_proc || (has_host_runtime && windsurf_direct_win.is_some()) {
        signals.push(build_process_activity_hint(
            ProcessAgentSpec {
                session_id: "proc:windsurf",
                kind: AiAgentKind::Windsurf,
                default_workspace: "Windsurf",
                thinking_detail: "Windsurf Cascade 正在推理与编辑",
                idle_detail: "Windsurf 运行中",
            },
            windsurf_direct_win,
            mtimes.windsurf,
            now_unix_secs,
        ));
    }

    signals
}

/// Collects the raw running process snapshot and read-only local agent activity mtimes without
/// holding any watcher mutex. Callers should pass `mtimes` through [`MtimeActivityTracker`] before
/// invoking [`probe_agents_from_snapshot`] so startup & one-shot metadata touches never false-fire.
pub(crate) fn collect_local_agent_probe_raw(
    windows: &[ObservedWindow],
) -> (ProcessSnapshot, AgentActivityMtimes) {
    let procs = snapshot_running_processes();
    let has_host_runtime = procs.has_any(HOST_RUNTIME_EXES);
    let agy_candidate = procs.has_any(&["agy.exe", "antigravity.exe"]) || has_host_runtime;
    let claude_candidate = procs.has_any(&["claude.exe"]) || has_host_runtime;
    let codex_candidate = procs.has_any(&["codex.exe"]) || has_host_runtime;
    let cursor_candidate = procs.has_any(&["cursor.exe"])
        || (has_host_runtime && select_direct_host_window(windows, AiAgentKind::Cursor, &procs).is_some());
    let windsurf_candidate = procs.has_any(&["windsurf.exe"])
        || (has_host_runtime
            && select_direct_host_window(windows, AiAgentKind::Windsurf, &procs).is_some());

    let home = (agy_candidate || claude_candidate || codex_candidate)
        .then(user_home_dir)
        .flatten();
    let appdata = (cursor_candidate || windsurf_candidate)
        .then(appdata_dir)
        .flatten();

    let antigravity = agy_candidate
        .then(|| {
            home.as_ref().and_then(|h| {
                let root = h.join(".gemini").join("antigravity-cli");
                if !root.exists() {
                    return None;
                }
                latest_antigravity_turn_mtime_secs(&root)
            })
        })
        .flatten();
    let claude = claude_candidate
        .then(|| {
            home.as_ref().and_then(|h| {
                let root = h.join(".claude");
                if !root.exists() {
                    return None;
                }
                latest_activity_mtime_secs(&[(root.join("projects"), 2), (root.join("sessions"), 1)])
            })
        })
        .flatten();
    let codex = codex_candidate
        .then(|| {
            home.as_ref().and_then(|h| {
                let root = h.join(".codex");
                if !root.exists() {
                    return None;
                }
                latest_activity_mtime_secs(&[
                    (root.join("sessions"), 4),
                    (root.join("state_5.sqlite-wal"), 0),
                    (root.join("thread_history_1.sqlite-wal"), 0),
                ])
            })
        })
        .flatten();
    let cursor = cursor_candidate
        .then(|| {
            appdata.as_ref().and_then(|a| {
                let root = a.join("Cursor").join("User");
                if !root.exists() {
                    return None;
                }
                latest_activity_mtime_secs(&[
                    (root.join("workspaceStorage"), 2),
                    (root.join("globalStorage").join("state.vscdb-wal"), 0),
                ])
            })
        })
        .flatten();
    let windsurf = windsurf_candidate
        .then(|| {
            appdata.as_ref().and_then(|a| {
                let root = a.join("Windsurf").join("User");
                if !root.exists() {
                    return None;
                }
                latest_activity_mtime_secs(&[
                    (root.join("workspaceStorage"), 2),
                    (root.join("globalStorage").join("state.vscdb-wal"), 0),
                ])
            })
        })
        .flatten();

    (
        procs,
        AgentActivityMtimes {
            antigravity,
            claude,
            codex,
            cursor,
            windsurf,
        },
    )
}

/// Strictly read-only probe of running local AI CLI/IDE processes paired with local activity
/// mtimes and best host window HWNDs (one-shot stateless helper).
pub fn probe_local_agent_activity(
    windows: &[ObservedWindow],
    now_unix_secs: i64,
) -> Vec<AgentHintSignal> {
    let (procs, mtimes) = collect_local_agent_probe_raw(windows);
    probe_agents_from_snapshot(&procs, windows, mtimes, now_unix_secs)
}
