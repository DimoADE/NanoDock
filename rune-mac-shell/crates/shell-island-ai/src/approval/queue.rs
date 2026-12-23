//! Full-duplex Coding Agent approval & terminal command completion queue (`ApprovalCenter`).
//!
//! Coordinates blocking hook requests arriving from `nanodock-bridge` over Named Pipe with
//! non-blocking UI decision clicks from NanoIsland:
//! - Hub wait timeouts (`100s` permission / `280s` ask/plan/elicitation) are strictly shorter
//!   than bridge (`110s` / `290s`) and agent hook (`120s` / `300s`) timeouts so agents never hang.
//! - Deduplicates Claude Code's parallel async `*` and blocking `ask` `PreToolUse` hooks by
//!   `tool_use_id` and remembers the last 32 settled IDs to prevent late resurrection.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use shell_island_core::{
    AgentApprovalCard, AgentApprovalKind, AgentHookEnvelope, AgentHookInstallStatus, AiAgentEntry,
    AiAgentKind, AiAgentStatus, BridgeProcessOrigin, BridgeResponse, IslandAlertBanner,
    IslandAlertKind, ShellFinishedReport, TerminalCommandNotice,
};

use crate::adapter::now_unix_secs;
use crate::secrets::mask_secrets;

use super::answer::{
    DEFAULT_DENY_MESSAGE, PermissionDecision, serialize_claude_questions, serialize_elicitation,
    serialize_opencode_questions, serialize_permission, serialize_plan_approved,
    serialize_plan_revised,
};
use super::card_builder::{
    PendingPayload, build_interactive_moment, extract_workspace_name, format_elapsed_secs,
    map_agent_kind,
};
use super::install::{HookTarget, detect_hook_install_status, toggle_hook_install};
use super::terminal::{focus_origin, is_origin_in_front, resolve_origin_hwnd};

/// Hub-side blocking timeout for permission requests (`100s < bridge 110s < hook 120s`).
pub const HUB_PERMISSION_TIMEOUT: Duration = Duration::from_secs(100);
/// Hub-side blocking timeout for interactive questions, plans & MCP forms (`280s < 290s < 300s`).
pub const HUB_INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(280);

const MAX_SETTLED_IDS: usize = 32;
const MAX_TERMINAL_NOTICES: usize = 8;
const MAX_HOOK_SESSIONS: usize = 16;

struct PendingWaiter {
    response: Mutex<Option<BridgeResponse>>,
    cond: Condvar,
}

impl PendingWaiter {
    fn new() -> Self {
        Self {
            response: Mutex::new(None),
            cond: Condvar::new(),
        }
    }

    fn resolve(&self, resp: BridgeResponse) {
        let mut guard = self.response.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(resp);
            self.cond.notify_all();
        }
    }

    fn wait_timeout(&self, timeout: Duration) -> BridgeResponse {
        let deadline = Instant::now() + timeout;
        let mut guard = self.response.lock().unwrap_or_else(PoisonError::into_inner);
        while guard.is_none() {
            let now = Instant::now();
            if now >= deadline {
                return BridgeResponse::NoDecision;
            }
            let (next, res) = self
                .cond
                .wait_timeout(guard, deadline.saturating_duration_since(now))
                .unwrap_or_else(PoisonError::into_inner);
            guard = next;
            if res.timed_out() && guard.is_none() {
                return BridgeResponse::NoDecision;
            }
        }
        guard.take().unwrap_or(BridgeResponse::NoDecision)
    }
}

struct PendingMoment {
    card: AgentApprovalCard,
    tool_use_id: Option<String>,
    origin: BridgeProcessOrigin,
    payload: PendingPayload,
    waiter: Option<Arc<PendingWaiter>>,
}

struct CenterState {
    seq: u64,
    pending: Vec<PendingMoment>,
    settled_tool_ids: VecDeque<String>,
    hook_sessions: Vec<AiAgentEntry>,
    terminal_notices: VecDeque<TerminalCommandNotice>,
    pending_alerts: Vec<IslandAlertBanner>,
    hook_status: AgentHookInstallStatus,
}

impl Default for CenterState {
    fn default() -> Self {
        Self {
            seq: 0,
            pending: Vec::new(),
            settled_tool_ids: VecDeque::with_capacity(MAX_SETTLED_IDS),
            hook_sessions: Vec::new(),
            terminal_notices: VecDeque::with_capacity(MAX_TERMINAL_NOTICES),
            pending_alerts: Vec::new(),
            hook_status: detect_hook_install_status(String::new()),
        }
    }
}

/// Thread-safe full-duplex coordinator for Coding Agent approvals, hook sessions, and shell
/// long-command notifications.
pub struct ApprovalCenter {
    state: Mutex<CenterState>,
    on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Default for ApprovalCenter {
    fn default() -> Self {
        Self::new()
    }
}

impl ApprovalCenter {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(CenterState::default()),
            on_change: Mutex::new(None),
        }
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.on_change.lock().unwrap_or_else(PoisonError::into_inner) = Some(cb);
    }

    fn notify(&self) {
        let cb = self
            .on_change
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    /// Handles a Coding Agent hook event arriving from `nanodock-bridge`.
    /// For blocking hooks (`PermissionRequest`, `PreToolUse` with `ask`, `Elicitation`, OpenCode
    /// `Question`), blocks the calling IPC worker thread until the user resolves it in NanoIsland
    /// or the Hub timeout expires (returning [`BridgeResponse::NoDecision`]).
    pub fn handle_hook_event(&self, envelope: AgentHookEnvelope) -> BridgeResponse {
        self.handle_hook_event_with_timeout(envelope, None)
    }

    /// Testable variant allowing an explicit blocking timeout override.
    pub fn handle_hook_event_with_timeout(
        &self,
        envelope: AgentHookEnvelope,
        timeout_override: Option<Duration>,
    ) -> BridgeResponse {
        let now = now_unix_secs();
        let kind = map_agent_kind(envelope.agent);
        let event_name = envelope
            .event
            .get("hook_event_name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let session_id = envelope
            .event
            .get("session_id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("default")
            .to_owned();
        let workspace = extract_workspace_name(&envelope.event);
        let tool_use_id = envelope
            .event
            .get("tool_use_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let origin_hwnd = resolve_origin_hwnd(&envelope.origin).unwrap_or(0);

        // Update lightweight hook-derived session activity board.
        self.record_hook_session(
            kind,
            &session_id,
            &workspace,
            event_name,
            &envelope.event,
            origin_hwnd,
            now,
        );

        // Non-blocking lifecycle events settle matching moments or update state and return Ack.
        match event_name {
            "PostToolUse" | "SessionEnd" => {
                if let Some(ref tid) = tool_use_id {
                    self.settle_by_tool_use_id(tid);
                } else if event_name == "SessionEnd" {
                    self.clear_session_moments(&session_id);
                }
                self.notify();
                return BridgeResponse::Ack;
            }
            "StopFailure" => {
                let err_msg = envelope
                    .event
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("Agent turn failed");
                self.push_failed_turn_card(
                    kind,
                    session_id,
                    workspace,
                    mask_secrets(err_msg),
                    envelope.origin,
                    now,
                );
                self.notify();
                return BridgeResponse::Ack;
            }
            "PermissionRequest" => {}
            "PreToolUse" if envelope.blocking || envelope.mode.as_deref() == Some("ask") => {}
            "Elicitation" | "Question" if envelope.blocking => {}
            _ => {
                self.notify();
                return BridgeResponse::Ack;
            }
        }

        let Some((card_stub, payload, default_timeout)) =
            build_interactive_moment(kind, &session_id, &workspace, event_name, &envelope.event, now)
        else {
            self.notify();
            return BridgeResponse::NoDecision;
        };

        let waiter = Arc::new(PendingWaiter::new());
        let moment_id = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(ref tid) = tool_use_id
                && st.settled_tool_ids.iter().any(|s| s == tid)
            {
                return BridgeResponse::NoDecision;
            }
            st.seq = st.seq.wrapping_add(1);
            let id = format!("apr-{}-{}", envelope.agent.as_str(), st.seq);
            let mut card = card_stub;
            card.moment_id = id.clone();
            card.can_focus_terminal =
                !envelope.origin.parents.is_empty() || envelope.origin.console_hwnd != 0;

            if let Some(ref tid) = tool_use_id {
                st.pending.retain(|m| m.tool_use_id.as_deref() != Some(tid));
            }
            st.pending_alerts.push(IslandAlertBanner {
                id: format!("alert:approval:{id}"),
                kind: IslandAlertKind::AiAgentApproval,
                title: format!(
                    "{} · {}",
                    envelope.agent.display_name(),
                    if workspace.is_empty() {
                        &card.tool_name
                    } else {
                        &workspace
                    }
                ),
                body: card.headline.clone(),
                action_label: Some("审批".to_owned()),
                action_payload: Some("open_page:__ai_agents__".to_owned()),
                ttl_secs: 25,
            });
            st.pending.push(PendingMoment {
                card,
                tool_use_id: tool_use_id.clone(),
                origin: envelope.origin,
                payload,
                waiter: Some(Arc::clone(&waiter)),
            });
            id
        };

        self.notify();

        let timeout = timeout_override.unwrap_or(default_timeout);
        let response = waiter.wait_timeout(timeout);

        // Ensure timed-out moments are removed from the UI card list.
        {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let before = st.pending.len();
            st.pending.retain(|m| m.card.moment_id != moment_id);
            if st.pending.len() != before {
                drop(st);
                self.notify();
            }
        }
        response
    }

    /// Resolves a pending approval card from NanoIsland UI (`"allow"`, `"always"`, `"deny"`,
    /// `"accept"`, `"decline"`, `"terminal"`, or `"opt:<idx>"`).
    pub fn resolve_approval(&self, moment_id: &str, decision_id: &str) -> bool {
        let removed = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(pos) = st
                .pending
                .iter()
                .position(|m| m.card.moment_id == moment_id)
            else {
                return false;
            };
            let moment = st.pending.remove(pos);
            if let Some(ref tid) = moment.tool_use_id {
                record_settled(&mut st.settled_tool_ids, tid);
            }
            moment
        };

        if decision_id == "terminal" {
            let _ = focus_origin(&removed.origin);
            if let Some(waiter) = removed.waiter {
                waiter.resolve(BridgeResponse::NoDecision);
            }
            self.notify();
            return true;
        }

        let response = match &removed.payload {
            PendingPayload::Permission { always_suggestion } => match decision_id {
                "allow" => BridgeResponse::AgentDecision {
                    output_json: serialize_permission(PermissionDecision::Allow),
                },
                "always" => {
                    let decision = match always_suggestion {
                        Some(s) => PermissionDecision::Always(s.clone()),
                        None => PermissionDecision::Allow,
                    };
                    BridgeResponse::AgentDecision {
                        output_json: serialize_permission(decision),
                    }
                }
                "deny" => BridgeResponse::AgentDecision {
                    output_json: serialize_permission(PermissionDecision::Deny(
                        DEFAULT_DENY_MESSAGE.to_owned(),
                    )),
                },
                _ => BridgeResponse::NoDecision,
            },
            PendingPayload::ClaudeQuestion {
                raw_input,
                question_text,
                option_labels,
            } => decision_id
                .strip_prefix("opt:")
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|idx| option_labels.get(idx))
                .map_or(BridgeResponse::NoDecision, |label| {
                    BridgeResponse::AgentDecision {
                        output_json: serialize_claude_questions(
                            raw_input,
                            &[(question_text.clone(), label.clone())],
                        ),
                    }
                }),
            PendingPayload::OpenCodeQuestion { option_labels } => decision_id
                .strip_prefix("opt:")
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|idx| option_labels.get(idx))
                .map_or(BridgeResponse::NoDecision, |label| {
                    BridgeResponse::AgentDecision {
                        output_json: serialize_opencode_questions(&[vec![label.clone()]]),
                    }
                }),
            PendingPayload::Plan { raw_input } => match decision_id {
                "allow" => BridgeResponse::AgentDecision {
                    output_json: serialize_plan_approved(raw_input),
                },
                "deny" => BridgeResponse::AgentDecision {
                    output_json: serialize_plan_revised(DEFAULT_DENY_MESSAGE),
                },
                _ => BridgeResponse::NoDecision,
            },
            PendingPayload::Elicitation => match decision_id {
                "accept" => BridgeResponse::AgentDecision {
                    output_json: serialize_elicitation(true, None),
                },
                "decline" => BridgeResponse::AgentDecision {
                    output_json: serialize_elicitation(false, None),
                },
                _ => BridgeResponse::NoDecision,
            },
            PendingPayload::ReadOnly => BridgeResponse::NoDecision,
        };

        if let Some(waiter) = removed.waiter {
            waiter.resolve(response);
        }
        self.notify();
        true
    }

    /// Focuses the originating terminal window for a pending approval without resolving it.
    pub fn focus_approval_terminal(&self, moment_id: &str) -> bool {
        let origin = {
            let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.pending
                .iter()
                .find(|m| m.card.moment_id == moment_id)
                .map(|m| m.origin.clone())
        };
        origin.is_some_and(|o| focus_origin(&o))
    }

    /// Ingests a completed long-running shell command from `nanodock-bridge finished`.
    /// Silently ignores the report when the user is already looking at that terminal window.
    pub fn ingest_shell_finished(&self, report: ShellFinishedReport) -> bool {
        self.ingest_shell_finished_inner(report, true)
    }

    pub fn ingest_shell_finished_inner(
        &self,
        report: ShellFinishedReport,
        skip_if_in_front: bool,
    ) -> bool {
        if skip_if_in_front && is_origin_in_front(&report.origin) {
            return false;
        }
        let target_hwnd = resolve_origin_hwnd(&report.origin).unwrap_or(0);
        let masked_cmd = mask_secrets(report.command.trim());
        let cmd_text = if masked_cmd.is_empty() {
            format!("{} command", report.shell)
        } else {
            masked_cmd.chars().take(120).collect()
        };
        let now = now_unix_secs();
        let ok = report.exit_code == 0;
        let dur_label = format_elapsed_secs(report.duration_secs);
        let status_prefix = if ok { "命令已完成" } else { "命令执行失败" };

        {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.seq = st.seq.wrapping_add(1);
            let notice_id = format!("cmd-{}", st.seq);
            if st.terminal_notices.len() >= MAX_TERMINAL_NOTICES {
                st.terminal_notices.pop_back();
            }
            st.terminal_notices.push_front(TerminalCommandNotice {
                notice_id: notice_id.clone(),
                shell: report.shell.clone(),
                command: cmd_text.clone(),
                exit_code: report.exit_code,
                duration_secs: report.duration_secs,
                target_hwnd,
                finished_unix_secs: now,
            });
            let action_payload = if target_hwnd != 0 {
                Some(format!("focus_hwnd:{target_hwnd}"))
            } else {
                Some("open_page:__ai_agents__".to_owned())
            };
            st.pending_alerts.push(IslandAlertBanner {
                id: format!("alert:term:{notice_id}"),
                kind: IslandAlertKind::TerminalCommandDone,
                title: format!("{status_prefix} · {dur_label}"),
                body: cmd_text,
                action_label: Some(if target_hwnd != 0 {
                    "切回终端".to_owned()
                } else {
                    "查看".to_owned()
                }),
                action_payload,
                ttl_secs: if ok { 10 } else { 18 },
            });
        }
        self.notify();
        true
    }

    pub fn dismiss_terminal_notice(&self, notice_id: &str) -> bool {
        let removed = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let before = st.terminal_notices.len();
            st.terminal_notices.retain(|n| n.notice_id != notice_id);
            st.terminal_notices.len() != before
        };
        if removed {
            self.notify();
        }
        removed
    }

    pub fn toggle_hook(&self, target_name: &str, enable: bool, bridge_exe: Option<&Path>) -> bool {
        let Some(target) = HookTarget::parse(target_name) else {
            return false;
        };
        let msg = match toggle_hook_install(target, enable, bridge_exe) {
            Ok(ok) => ok,
            Err(err) => err,
        };
        {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.hook_status = detect_hook_install_status(msg);
        }
        self.notify();
        true
    }

    pub fn refresh_hook_status(&self) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let msg = st.hook_status.last_message.clone();
        st.hook_status = detect_hook_install_status(msg);
    }

    pub fn pending_approvals(&self) -> Vec<AgentApprovalCard> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending
            .iter()
            .map(|m| m.card.clone())
            .collect()
    }

    pub fn terminal_notices(&self) -> Vec<TerminalCommandNotice> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .terminal_notices
            .iter()
            .cloned()
            .collect()
    }

    pub fn hook_sessions(&self) -> Vec<AiAgentEntry> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hook_sessions
            .clone()
    }

    pub fn hook_status(&self) -> AgentHookInstallStatus {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hook_status
            .clone()
    }

    pub fn take_alerts(&self) -> Vec<IslandAlertBanner> {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.pending_alerts)
    }

    /// Unblocks all waiting IPC connections cleanly during shutdown.
    pub fn cancel_all_waiters(&self) {
        let waiters: Vec<Arc<PendingWaiter>> = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.pending
                .drain(..)
                .filter_map(|m| m.waiter)
                .collect()
        };
        for waiter in waiters {
            waiter.resolve(BridgeResponse::NoDecision);
        }
    }

    fn settle_by_tool_use_id(&self, tid: &str) {
        let waiters: Vec<Arc<PendingWaiter>> = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            record_settled(&mut st.settled_tool_ids, tid);
            let mut out = Vec::new();
            let mut idx = 0;
            while idx < st.pending.len() {
                if st.pending[idx].tool_use_id.as_deref() == Some(tid) {
                    let m = st.pending.remove(idx);
                    if let Some(w) = m.waiter {
                        out.push(w);
                    }
                } else {
                    idx += 1;
                }
            }
            out
        };
        for w in waiters {
            w.resolve(BridgeResponse::NoDecision);
        }
    }

    fn clear_session_moments(&self, session_id: &str) {
        let waiters: Vec<Arc<PendingWaiter>> = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.hook_sessions.retain(|s| s.session_id != session_id);
            let mut out = Vec::new();
            let mut idx = 0;
            while idx < st.pending.len() {
                if st.pending[idx].card.session_id == session_id {
                    let m = st.pending.remove(idx);
                    if let Some(w) = m.waiter {
                        out.push(w);
                    }
                } else {
                    idx += 1;
                }
            }
            out
        };
        for w in waiters {
            w.resolve(BridgeResponse::NoDecision);
        }
    }

    fn push_failed_turn_card(
        &self,
        agent: AiAgentKind,
        session_id: String,
        workspace: String,
        error_text: String,
        origin: BridgeProcessOrigin,
        now: i64,
    ) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.seq = st.seq.wrapping_add(1);
        let id = format!("fail-{}", st.seq);
        let can_focus = !origin.parents.is_empty() || origin.console_hwnd != 0;
        st.pending.push(PendingMoment {
            card: AgentApprovalCard {
                moment_id: id,
                session_id,
                agent,
                kind: AgentApprovalKind::FailedTurn,
                workspace_name: workspace,
                tool_name: "Failed".to_owned(),
                headline: error_text,
                detail: String::new(),
                body_preview: String::new(),
                choices: Vec::new(),
                can_focus_terminal: can_focus,
                created_unix_secs: now,
            },
            tool_use_id: None,
            origin,
            payload: PendingPayload::ReadOnly,
            waiter: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn record_hook_session(
        &self,
        kind: AiAgentKind,
        session_id: &str,
        workspace: &str,
        event_name: &str,
        event: &Value,
        target_hwnd: isize,
        now: i64,
    ) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if event_name == "SessionEnd" {
            st.hook_sessions.retain(|s| s.session_id != session_id);
            return;
        }
        let (status, detail) = match event_name {
            "PermissionRequest" | "Elicitation" | "Question" => {
                (AiAgentStatus::NeedsApproval, "等待在灵动岛审批".to_owned())
            }
            "PreToolUse" => {
                let tool = event
                    .get("tool_name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool");
                (AiAgentStatus::Thinking, format!("正在执行 {tool}"))
            }
            "UserPromptSubmit" | "SubagentStart" | "PostToolUse" => {
                (AiAgentStatus::Thinking, "处理任务中".to_owned())
            }
            "Stop" | "StopFailure" => (AiAgentStatus::Completed, "本轮任务已结束".to_owned()),
            _ => (AiAgentStatus::Idle, "已连接 Hook".to_owned()),
        };
        let key = format!("hook:{session_id}");
        if let Some(entry) = st.hook_sessions.iter_mut().find(|e| e.session_id == key) {
            entry.status = status;
            entry.status_detail = detail;
            if !workspace.is_empty() {
                entry.workspace_name = workspace.to_owned();
            }
            if target_hwnd != 0 {
                entry.target_hwnd = target_hwnd;
            }
            entry.updated_unix_secs = now;
        } else {
            if st.hook_sessions.len() >= MAX_HOOK_SESSIONS {
                st.hook_sessions.remove(0);
            }
            st.hook_sessions.push(AiAgentEntry {
                session_id: key,
                kind,
                title: workspace.to_owned(),
                workspace_name: workspace.to_owned(),
                status,
                status_detail: detail,
                target_hwnd,
                updated_unix_secs: now,
            });
        }
    }
}

fn record_settled(queue: &mut VecDeque<String>, tid: &str) {
    if queue.iter().any(|existing| existing == tid) {
        return;
    }
    if queue.len() >= MAX_SETTLED_IDS {
        queue.pop_front();
    }
    queue.push_back(tid.to_owned());
}

#[cfg(test)]
mod tests {
    use std::thread;

    use serde_json::json;
    use shell_island_core::BridgeAgentSource;

    use super::*;

    #[test]
    fn blocking_permission_request_roundtrips_decision_json() {
        let center = Arc::new(ApprovalCenter::new());
        let bg = Arc::clone(&center);
        let worker = thread::spawn(move || {
            bg.handle_hook_event_with_timeout(
                AgentHookEnvelope {
                    agent: BridgeAgentSource::Claude,
                    blocking: true,
                    mode: None,
                    event: json!({
                        "hook_event_name": "PermissionRequest",
                        "session_id": "s1",
                        "cwd": "C:\\work\\NanoDock",
                        "tool_name": "Bash",
                        "tool_input": { "command": "cargo test -p shell-island-ai" }
                    }),
                    origin: BridgeProcessOrigin::default(),
                },
                Some(Duration::from_secs(5)),
            )
        });

        // Wait until card appears then approve it.
        let mut moment_id = String::new();
        for _ in 0..50 {
            let cards = center.pending_approvals();
            if let Some(first) = cards.first() {
                moment_id = first.moment_id.clone();
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!moment_id.is_empty());
        assert!(center.resolve_approval(&moment_id, "allow"));

        let resp = worker.join().unwrap();
        match resp {
            BridgeResponse::AgentDecision { output_json } => {
                let v: Value = serde_json::from_str(&output_json).unwrap();
                assert_eq!(v["hookSpecificOutput"]["decision"]["behavior"], "allow");
            }
            other => panic!("expected AgentDecision, got {other:?}"),
        }
        assert!(center.pending_approvals().is_empty());
    }

    #[test]
    fn shell_finished_masks_secrets_and_emits_alert() {
        let center = ApprovalCenter::new();
        let tok = ["gh", "p_wWPw5k4aXcaT4fNP0UcnZwJUVFk6LO0pINUx"].concat();
        assert!(center.ingest_shell_finished_inner(
            ShellFinishedReport {
                shell: "powershell".into(),
                command: format!("gh release view --token {tok}"),
                exit_code: 0,
                duration_secs: 75,
                cwd: String::new(),
                origin: BridgeProcessOrigin::default(),
            },
            false,
        ));
        let notices = center.terminal_notices();
        assert_eq!(notices.len(), 1);
        assert!(!notices[0].command.contains(&tok[..8]));
        let alerts = center.take_alerts();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kind, IslandAlertKind::TerminalCommandDone);
    }
}
