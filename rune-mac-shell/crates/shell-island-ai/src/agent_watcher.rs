//! Local AI Coding Agent Watcher (`Claude Code`, `Codex CLI`, `Cursor`, `Antigravity`, `Windsurf`).
//!
//! Combines read-only top-level Win32 window title/class enumeration and optional read-only status
//! hint JSON files to track live agent sessions, emit high-visibility `AiAgentDone` banners upon
//! `Thinking -> Completed | NeedsApproval` transitions, and focus target terminal/IDE windows.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, IslandAlertBanner, IslandAlertKind,
};
use uuid::Uuid;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetClassNameW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SW_RESTORE, SW_SHOW,
    SetForegroundWindow, ShowWindow,
};
use windows::core::BOOL;

use crate::agent_probe_win::{
    AgentActivityMtimes, MtimeActivityTracker, collect_local_agent_probe_raw, is_dimo_window,
    probe_agents_from_snapshot,
};

const HINT_STALE_SECS: i64 = 15 * 60;
/// Abandoned `Thinking` hint files older than 90s must never stay armed and later emit a
/// phantom `Thinking -> Completed` alert when they expire.
const THINKING_HINT_STALE_SECS: i64 = 90;
/// Queued `AiAgentDone` alerts older than 30s are discarded before display so sessions that
/// finished while NanoIsland was hidden/disabled never resurrect as "newly completed".
pub const STALE_AGENT_ALERT_SECS: i64 = 30;
const COMPLETED_HOLD_SECS: i64 = 60;
const COMPLETED_ALERT_TTL_SECS: u32 = 12;
const APPROVAL_ALERT_TTL_SECS: u32 = 20;

const TERMINAL_CLASSES: &[&str] = &[
    "cascadia_hosting_window_class",
    "consolewindowclass",
    "org.wezfurlong.wezterm",
    "alacritty",
    "mintty",
    "virtualconsoleclass",
    "ghostty",
    "kitty",
];

const SPINNER_CHARS: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏', '✳', '⏳'];
const DONE_CHARS: &[char] = &['✓', '✔', '✅'];

/// Read-only snapshot of a visible top-level Win32 window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedWindow {
    pub hwnd: isize,
    pub title: String,
    pub class_name: String,
    pub process_id: u32,
}

/// Optional read-only status hint emitted by local AI coding agent hooks or wrappers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentHintSignal {
    pub session_id: String,
    pub kind: AiAgentKind,
    pub workspace_name: String,
    pub status: AiAgentStatus,
    #[serde(default)]
    pub status_detail: String,
    #[serde(default)]
    pub target_hwnd: Option<isize>,
    #[serde(default)]
    pub updated_unix_secs: i64,
}

/// Human-readable Chinese/English display label for [`AiAgentKind`].
pub const fn agent_kind_label(kind: AiAgentKind) -> &'static str {
    match kind {
        AiAgentKind::ClaudeCode => "Claude Code",
        AiAgentKind::CodexCli => "Codex CLI",
        AiAgentKind::OpenCode => "OpenCode",
        AiAgentKind::Cursor => "Cursor",
        AiAgentKind::Antigravity => "Antigravity",
        AiAgentKind::Windsurf => "Windsurf",
    }
}

pub(crate) fn is_terminal_class(class_name: &str) -> bool {
    let lower = class_name.trim().to_ascii_lowercase();
    TERMINAL_CLASSES.iter().any(|&cls| lower == cls)
}

fn detect_agent_kind(title: &str, class_name: &str) -> Option<AiAgentKind> {
    let lower = title.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let terminal = is_terminal_class(class_name);

    if lower.contains("claude code")
        || (terminal && (lower.contains("claude") || title.contains('✳')))
    {
        return Some(AiAgentKind::ClaudeCode);
    }
    if lower.contains("codex cli")
        || lower.starts_with("codex ")
        || lower == "codex"
        || (terminal && lower.contains("codex"))
    {
        return Some(AiAgentKind::CodexCli);
    }
    if lower.contains("antigravity")
        || is_dimo_window(title, None)
        || (terminal && (lower.contains("agy ") || lower.ends_with(" agy") || lower == "agy"))
    {
        return Some(AiAgentKind::Antigravity);
    }
    if lower == "cursor"
        || lower.ends_with(" - cursor")
        || lower.ends_with(" — cursor")
        || lower.contains("cursor ai")
    {
        return Some(AiAgentKind::Cursor);
    }
    if lower == "windsurf"
        || lower.ends_with(" - windsurf")
        || lower.ends_with(" — windsurf")
        || lower.contains("windsurf")
    {
        return Some(AiAgentKind::Windsurf);
    }
    None
}

fn infer_status_from_title(title: &str) -> (AiAgentStatus, String) {
    let lower = title.to_ascii_lowercase();
    if lower.contains("approval")
        || lower.contains("approve")
        || lower.contains("permission")
        || lower.contains("confirm")
        || lower.contains("allow?")
        || title.contains("等待确认")
        || title.contains("需要审批")
        || title.contains("待批准")
    {
        return (AiAgentStatus::NeedsApproval, "等待用户审批操作".to_owned());
    }
    if SPINNER_CHARS.iter().any(|&c| title.contains(c))
        || lower.contains("thinking")
        || lower.contains("generating")
        || lower.contains("working")
        || lower.contains("running")
        || lower.contains("streaming")
        || title.contains("思考中")
        || title.contains("执行中")
    {
        return (AiAgentStatus::Thinking, "正在推理与编辑代码".to_owned());
    }
    if DONE_CHARS.iter().any(|&c| title.contains(c))
        || lower.contains("completed")
        || lower.contains("finished")
        || lower.contains("done")
        || title.contains("已完成")
        || title.contains("任务完成")
    {
        return (AiAgentStatus::Completed, "任务已完成，可切回查看".to_owned());
    }
    (AiAgentStatus::Idle, "会话就绪".to_owned())
}

fn extract_workspace_name(title: &str, kind: AiAgentKind) -> String {
    let cleaned = title.trim();
    let sep_parts: Vec<&str> = cleaned
        .split(['—', '–', '|'])
        .flat_map(|chunk| chunk.split(" - "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    if sep_parts.len() >= 2 {
        for part in sep_parts.iter().rev() {
            let lower = part.to_ascii_lowercase();
            let is_app_suffix = matches!(
                lower.as_str(),
                "cursor"
                    | "windsurf"
                    | "claude code"
                    | "codex"
                    | "codex cli"
                    | "antigravity"
                    | "dimo"
            );
            if !is_app_suffix {
                return (*part).to_owned();
            }
        }
    }
    if !cleaned.is_empty() {
        return cleaned.chars().take(48).collect();
    }
    agent_kind_label(kind).to_owned()
}

/// Classifies a single visible top-level window into an [`AiAgentEntry`] if it matches a
/// supported local AI Coding Agent.
pub fn classify_window(win: &ObservedWindow, now_unix_secs: i64) -> Option<AiAgentEntry> {
    let kind = detect_agent_kind(&win.title, &win.class_name)?;
    let (status, status_detail) = infer_status_from_title(&win.title);
    let workspace_name = extract_workspace_name(&win.title, kind);
    let session_id = format!("hwnd:{}:{:?}", win.hwnd, kind);
    Some(AiAgentEntry {
        session_id,
        kind,
        title: win.title.clone(),
        workspace_name,
        status,
        status_detail,
        target_hwnd: win.hwnd,
        updated_unix_secs: now_unix_secs,
    })
}

/// Strictly read-only scan of JSON status hint files inside `dir`.
pub fn read_hint_files_in_dir(dir: &Path, now_unix_secs: i64) -> Vec<AgentHintSignal> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut signals = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut signal) = serde_json::from_str::<AgentHintSignal>(&raw) else {
            continue;
        };
        if signal.session_id.trim().is_empty() {
            continue;
        }
        if signal.updated_unix_secs == 0 {
            signal.updated_unix_secs = now_unix_secs;
        }
        let max_age = if signal.status == AiAgentStatus::Thinking {
            THINKING_HINT_STALE_SECS
        } else {
            HINT_STALE_SECS
        };
        if now_unix_secs - signal.updated_unix_secs > max_age {
            continue;
        }
        signals.push(signal);
    }
    signals
}

/// Enumerates visible top-level Win32 windows with non-empty titles (read-only title/class scan).
pub fn enumerate_top_level_windows() -> Vec<ObservedWindow> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<ObservedWindow>) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        // Skip own-process windows so background `GetWindowTextLengthW`/`GetWindowTextW` never
        // block on synchronous `WM_GETTEXT` to our UI thread.
        if pid == std::process::id() {
            return BOOL(1);
        }
        let title_len = unsafe { GetWindowTextLengthW(hwnd) };
        if title_len <= 0 {
            return BOOL(1);
        }
        let mut title_buf = vec![0u16; (title_len as usize).saturating_add(1)];
        let copied = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
        if copied <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&title_buf[..copied as usize]);

        let mut class_buf = [0u16; 128];
        let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) }.max(0) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..class_len]);

        out.push(ObservedWindow {
            hwnd: hwnd.0 as isize,
            title,
            class_name,
            process_id: pid,
        });
        BOOL(1)
    }

    let mut windows = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM(&mut windows as *mut Vec<ObservedWindow> as isize),
        );
    }
    windows
}

/// Restores and brings an AI Coding Agent's terminal or IDE window to the foreground.
pub fn focus_agent_window(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let handle = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(handle)) }.as_bool() {
        return false;
    }
    unsafe {
        if IsIconic(handle).as_bool() {
            let _ = ShowWindow(handle, SW_RESTORE);
        } else {
            let _ = ShowWindow(handle, SW_SHOW);
        }
        let _ = BringWindowToTop(handle);
        SetForegroundWindow(handle).as_bool()
    }
}

fn default_hint_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("NanoDock").join("agent-status"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        dirs.push(home.join(".claude").join("island-status"));
        dirs.push(home.join(".codex").join("island-status"));
    }
    dirs
}

fn status_rank(status: AiAgentStatus) -> u8 {
    match status {
        AiAgentStatus::NeedsApproval => 0,
        AiAgentStatus::Thinking => 1,
        AiAgentStatus::Completed => 2,
        AiAgentStatus::Idle => 3,
    }
}

fn build_transition_alert(entry: &AiAgentEntry) -> IslandAlertBanner {
    let kind_name = agent_kind_label(entry.kind);
    let (title, ttl_secs) = match entry.status {
        AiAgentStatus::NeedsApproval => (format!("{kind_name} 等待审批"), APPROVAL_ALERT_TTL_SECS),
        AiAgentStatus::Completed => (format!("{kind_name} 已完成"), COMPLETED_ALERT_TTL_SECS),
        _ => (format!("{kind_name} 状态更新"), COMPLETED_ALERT_TTL_SECS),
    };
    let body = if entry.status_detail.trim().is_empty() {
        entry.workspace_name.clone()
    } else {
        format!("{} · {}", entry.workspace_name, entry.status_detail)
    };
    let (action_label, action_payload) = if entry.target_hwnd != 0 {
        (
            Some("切回窗口".to_owned()),
            Some(format!("focus_hwnd:{}", entry.target_hwnd)),
        )
    } else {
        (None, None)
    };
    IslandAlertBanner {
        id: format!("ai-agent-{}", Uuid::new_v4()),
        kind: IslandAlertKind::AiAgentDone,
        title,
        body,
        action_label,
        action_payload,
        ttl_secs,
    }
}

/// Combines explicit read-only hint files with heuristic process/mtime probes, giving explicit
/// file hints precedence whenever both cover the same [`AiAgentKind`].
pub(crate) fn merge_file_and_probe_hints(
    mut file_hints: Vec<AgentHintSignal>,
    probe_hints: Vec<AgentHintSignal>,
) -> Vec<AgentHintSignal> {
    let explicit_kinds: HashSet<AiAgentKind> = file_hints.iter().map(|h| h.kind).collect();
    for probe in probe_hints {
        if !explicit_kinds.contains(&probe.kind) {
            file_hints.push(probe);
        }
    }
    file_hints
}

fn merge_hint_signal(
    merged: &mut HashMap<String, AiAgentEntry>,
    hint: &AgentHintSignal,
    now_unix_secs: i64,
) {
    let matching_key = merged
        .iter()
        .find(|(_, e)| {
            e.kind == hint.kind
                && (hint.target_hwnd.is_some_and(|h| h != 0 && e.target_hwnd == h)
                    || e.workspace_name
                        .eq_ignore_ascii_case(hint.workspace_name.trim()))
        })
        .map(|(k, _)| k.clone());

    if let Some(key) = matching_key
        && let Some(existing) = merged.get_mut(&key)
    {
        existing.status = hint.status;
        if !hint.status_detail.trim().is_empty() {
            existing.status_detail = hint.status_detail.clone();
        }
        existing.updated_unix_secs = hint.updated_unix_secs.max(now_unix_secs);
        return;
    }

    let detail = if hint.status_detail.trim().is_empty() {
        match hint.status {
            AiAgentStatus::Thinking => "正在推理与编辑代码".to_owned(),
            AiAgentStatus::NeedsApproval => "等待用户审批操作".to_owned(),
            AiAgentStatus::Completed => "任务已完成，可切回查看".to_owned(),
            AiAgentStatus::Idle => "会话就绪".to_owned(),
        }
    } else {
        hint.status_detail.clone()
    };
    merged.insert(
        hint.session_id.clone(),
        AiAgentEntry {
            session_id: hint.session_id.clone(),
            kind: hint.kind,
            title: format!("{} - {}", agent_kind_label(hint.kind), hint.workspace_name),
            workspace_name: hint.workspace_name.clone(),
            status: hint.status,
            status_detail: detail,
            target_hwnd: hint.target_hwnd.unwrap_or(0),
            updated_unix_secs: if hint.updated_unix_secs > 0 {
                hint.updated_unix_secs
            } else {
                now_unix_secs
            },
        },
    );
}

/// Stateful local AI Coding Agent monitor tracking state transitions and emitting completion alerts.
#[derive(Debug)]
pub struct AiAgentWatcher {
    hint_dirs: Vec<PathBuf>,
    mtime_tracker: MtimeActivityTracker,
    previous_states: HashMap<String, AiAgentStatus>,
    completed_hold_until: HashMap<String, i64>,
    entries: Vec<AiAgentEntry>,
    dismissed_completed: HashSet<String>,
    pending_alerts: Vec<(i64, IslandAlertBanner)>,
}

impl AiAgentWatcher {
    /// Creates a watcher using default read-only hint directories.
    pub fn new() -> Self {
        Self::with_hint_dirs(default_hint_dirs())
    }

    /// Creates a watcher scanning custom read-only hint directories (useful for tests).
    pub fn with_hint_dirs(hint_dirs: Vec<PathBuf>) -> Self {
        Self {
            hint_dirs,
            mtime_tracker: MtimeActivityTracker::default(),
            previous_states: HashMap::new(),
            completed_hold_until: HashMap::new(),
            entries: Vec::new(),
            dismissed_completed: HashSet::new(),
            pending_alerts: Vec::new(),
        }
    }

    /// Returns the configured read-only status hint directories.
    pub fn hint_dirs(&self) -> &[PathBuf] {
        &self.hint_dirs
    }

    /// Filters raw filesystem activity timestamps through the sustained-activity tracker so
    /// startup baselines and one-shot metadata/checkpoint touches never enter `Thinking`.
    pub(crate) fn filter_sustained_mtimes(
        &mut self,
        raw: AgentActivityMtimes,
        now_unix_secs: i64,
    ) -> AgentActivityMtimes {
        self.mtime_tracker.filter_sustained(raw, now_unix_secs)
    }

    /// Polls live Win32 top-level windows, read-only hint directories, and running local CLI
    /// agent processes, returning any newly emitted completion/approval alerts.
    pub fn poll_system(&mut self, now_unix_secs: i64) -> Vec<IslandAlertBanner> {
        let windows = enumerate_top_level_windows();
        let mut file_hints = Vec::new();
        for dir in &self.hint_dirs {
            file_hints.extend(read_hint_files_in_dir(dir, now_unix_secs));
        }
        let (procs, raw_mtimes) = collect_local_agent_probe_raw(&windows);
        let filtered_mtimes = self.filter_sustained_mtimes(raw_mtimes, now_unix_secs);
        let probe_hints = probe_agents_from_snapshot(&procs, &windows, filtered_mtimes, now_unix_secs);
        let hints = merge_file_and_probe_hints(file_hints, probe_hints);
        self.ingest_observations(&windows, &hints, now_unix_secs)
    }

    /// Pure state-machine update over observed windows and hint signals.
    ///
    /// Emits [`IslandAlertBanner`] (`IslandAlertKind::AiAgentDone`) whenever any tracked session
    /// transitions from [`AiAgentStatus::Thinking`] to [`AiAgentStatus::Completed`],
    /// [`AiAgentStatus::NeedsApproval`], or [`AiAgentStatus::Idle`] (promoted to `Completed` for
    /// 60s so headless CLI sessions stopping activity still surface a completion alert).
    pub fn ingest_observations(
        &mut self,
        windows: &[ObservedWindow],
        hints: &[AgentHintSignal],
        now_unix_secs: i64,
    ) -> Vec<IslandAlertBanner> {
        let mut merged: HashMap<String, AiAgentEntry> = HashMap::new();
        for win in windows {
            if let Some(entry) = classify_window(win, now_unix_secs) {
                merged.insert(entry.session_id.clone(), entry);
            }
        }

        for hint in hints {
            merge_hint_signal(&mut merged, hint, now_unix_secs);
        }

        self.completed_hold_until
            .retain(|id, &mut until| merged.contains_key(id) && now_unix_secs <= until);

        let mut new_alerts = Vec::new();
        let mut next_entries = Vec::with_capacity(merged.len());
        let mut next_states = HashMap::with_capacity(merged.len());

        for (id, mut entry) in merged {
            let prev = self.previous_states.get(&id).copied();
            if entry.status == AiAgentStatus::Idle {
                if prev == Some(AiAgentStatus::Thinking) {
                    entry.status = AiAgentStatus::Completed;
                    entry.status_detail = "任务已完成，可切回查看".to_owned();
                    self.completed_hold_until
                        .insert(id.clone(), now_unix_secs + COMPLETED_HOLD_SECS);
                } else if self
                    .completed_hold_until
                    .get(&id)
                    .is_some_and(|&until| now_unix_secs <= until)
                {
                    entry.status = AiAgentStatus::Completed;
                    entry.status_detail = "任务已完成，可切回查看".to_owned();
                } else {
                    self.completed_hold_until.remove(&id);
                }
            } else {
                self.completed_hold_until.remove(&id);
            }

            if entry.status == AiAgentStatus::Thinking {
                self.dismissed_completed.remove(&id);
            }
            if prev == Some(AiAgentStatus::Thinking)
                && matches!(
                    entry.status,
                    AiAgentStatus::Completed | AiAgentStatus::NeedsApproval
                )
            {
                self.dismissed_completed.remove(&id);
                new_alerts.push(build_transition_alert(&entry));
            }
            next_states.insert(id.clone(), entry.status);
            if !(entry.status == AiAgentStatus::Completed
                && self.dismissed_completed.contains(&id))
            {
                next_entries.push(entry);
            }
        }

        next_entries.sort_by(|a, b| {
            status_rank(a.status)
                .cmp(&status_rank(b.status))
                .then_with(|| b.updated_unix_secs.cmp(&a.updated_unix_secs))
                .then_with(|| a.session_id.cmp(&b.session_id))
        });

        self.previous_states = next_states;
        self.entries = next_entries;
        self.pending_alerts
            .retain(|(ts, _)| now_unix_secs.saturating_sub(*ts) <= STALE_AGENT_ALERT_SECS);
        self.pending_alerts
            .extend(new_alerts.iter().cloned().map(|a| (now_unix_secs, a)));
        new_alerts
    }

    /// Dismisses a completed agent session from the visible list until it runs again.
    pub fn dismiss_completed(&mut self, session_id: &str) -> bool {
        let trimmed = session_id.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.dismissed_completed.insert(trimmed.to_owned());
        let before = self.entries.len();
        self.entries.retain(|e| {
            !(e.session_id == trimmed && e.status == AiAgentStatus::Completed)
        });
        self.entries.len() < before
    }

    /// Returns the currently visible detected AI coding agent entries.
    pub fn entries(&self) -> &[AiAgentEntry] {
        &self.entries
    }

    /// Drains all queued completion/approval alert banners, discarding any that aged past
    /// [`STALE_AGENT_ALERT_SECS`] relative to `now_unix_secs`.
    pub fn take_alerts_at(&mut self, now_unix_secs: i64) -> Vec<IslandAlertBanner> {
        std::mem::take(&mut self.pending_alerts)
            .into_iter()
            .filter_map(|(ts, banner)| {
                (now_unix_secs.saturating_sub(ts) <= STALE_AGENT_ALERT_SECS).then_some(banner)
            })
            .collect()
    }

    /// Drains all currently queued completion/approval alert banners.
    pub fn take_alerts(&mut self) -> Vec<IslandAlertBanner> {
        std::mem::take(&mut self.pending_alerts)
            .into_iter()
            .map(|(_, banner)| banner)
            .collect()
    }
}

impl Default for AiAgentWatcher {
    fn default() -> Self {
        Self::new()
    }
}
