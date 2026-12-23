//! Pure hook-event to [`AgentApprovalCard`] / [`PendingPayload`] builders and formatting
//! helpers shared by [`super::queue::ApprovalCenter`].

use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use shell_island_core::{
    AgentApprovalCard, AgentApprovalChoice, AgentApprovalKind, AiAgentKind, BridgeAgentSource,
};

use crate::secrets::mask_secrets;

use super::describe::describe_tool;
use super::queue::{HUB_INTERACTIVE_TIMEOUT, HUB_PERMISSION_TIMEOUT};

#[derive(Debug, Clone)]
pub(super) enum PendingPayload {
    Permission {
        always_suggestion: Option<Value>,
    },
    ClaudeQuestion {
        raw_input: Value,
        question_text: String,
        option_labels: Vec<String>,
    },
    OpenCodeQuestion {
        option_labels: Vec<String>,
    },
    Plan {
        raw_input: Value,
    },
    Elicitation,
    ReadOnly,
}

pub(super) fn map_agent_kind(source: BridgeAgentSource) -> AiAgentKind {
    match source {
        BridgeAgentSource::Claude => AiAgentKind::ClaudeCode,
        BridgeAgentSource::Codex => AiAgentKind::CodexCli,
        BridgeAgentSource::OpenCode => AiAgentKind::OpenCode,
    }
}

pub(super) fn extract_workspace_name(event: &Value) -> String {
    let cwd = event
        .get("cwd")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if cwd.is_empty() {
        return String::new();
    }
    Path::new(cwd)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| cwd.to_owned())
}

pub(super) fn format_elapsed_secs(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h{}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m{}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

pub(super) fn build_interactive_moment(
    agent: AiAgentKind,
    session_id: &str,
    workspace: &str,
    event_name: &str,
    event: &Value,
    now: i64,
) -> Option<(AgentApprovalCard, PendingPayload, Duration)> {
    let tool = event
        .get("tool_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let input = event.get("tool_input").unwrap_or(&Value::Null);

    match event_name {
        "PermissionRequest" => {
            let described = describe_tool(tool, input);
            let always_suggestion = event
                .get("permission_suggestions")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .cloned();
            let mut choices = vec![AgentApprovalChoice {
                id: "allow".to_owned(),
                label: "允许".to_owned(),
                tone: 1,
            }];
            if always_suggestion.is_some() {
                choices.push(AgentApprovalChoice {
                    id: "always".to_owned(),
                    label: "始终允许".to_owned(),
                    tone: 0,
                });
            }
            choices.push(AgentApprovalChoice {
                id: "deny".to_owned(),
                label: "拒绝".to_owned(),
                tone: 2,
            });
            Some((
                AgentApprovalCard {
                    moment_id: String::new(),
                    session_id: session_id.to_owned(),
                    agent,
                    kind: AgentApprovalKind::Permission,
                    workspace_name: workspace.to_owned(),
                    tool_name: if tool.is_empty() {
                        "Permission".to_owned()
                    } else {
                        tool.to_owned()
                    },
                    headline: described.headline,
                    detail: described.detail,
                    body_preview: described.body_preview,
                    choices,
                    can_focus_terminal: false,
                    created_unix_secs: now,
                },
                PendingPayload::Permission { always_suggestion },
                HUB_PERMISSION_TIMEOUT,
            ))
        }
        "PreToolUse" if tool == "ExitPlanMode" => {
            let plan = input
                .get("plan")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let headline = plan
                .lines()
                .map(|l| l.trim().trim_start_matches('#').trim())
                .find(|l| !l.is_empty())
                .unwrap_or("执行计划审批")
                .to_owned();
            let preview: String = plan.lines().take(12).collect::<Vec<_>>().join("\n");
            Some((
                AgentApprovalCard {
                    moment_id: String::new(),
                    session_id: session_id.to_owned(),
                    agent,
                    kind: AgentApprovalKind::Plan,
                    workspace_name: workspace.to_owned(),
                    tool_name: "Plan".to_owned(),
                    headline: mask_secrets(&headline),
                    detail: "审批计划后继续执行".to_owned(),
                    body_preview: mask_secrets(&preview),
                    choices: vec![
                        AgentApprovalChoice {
                            id: "allow".to_owned(),
                            label: "批准计划".to_owned(),
                            tone: 1,
                        },
                        AgentApprovalChoice {
                            id: "deny".to_owned(),
                            label: "退回修改".to_owned(),
                            tone: 2,
                        },
                    ],
                    can_focus_terminal: false,
                    created_unix_secs: now,
                },
                PendingPayload::Plan {
                    raw_input: input.clone(),
                },
                HUB_INTERACTIVE_TIMEOUT,
            ))
        }
        "PreToolUse" if tool == "AskUserQuestion" => {
            let questions = input.get("questions").and_then(Value::as_array)?;
            let first_q = questions.first()?;
            let q_text = first_q
                .get("question")
                .and_then(Value::as_str)
                .unwrap_or("Agent 提问")
                .to_owned();
            let option_labels: Vec<String> = first_q
                .get("options")
                .and_then(Value::as_array)
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| o.get("label").and_then(Value::as_str).map(str::to_owned))
                        .take(4)
                        .collect()
                })
                .unwrap_or_default();
            let choices: Vec<AgentApprovalChoice> =
                if questions.len() == 1 && !option_labels.is_empty() {
                    option_labels
                        .iter()
                        .enumerate()
                        .map(|(i, label)| AgentApprovalChoice {
                            id: format!("opt:{i}"),
                            label: label.clone(),
                            tone: usize::from(i == 0) as u8,
                        })
                        .collect()
                } else {
                    Vec::new()
                };
            Some((
                AgentApprovalCard {
                    moment_id: String::new(),
                    session_id: session_id.to_owned(),
                    agent,
                    kind: AgentApprovalKind::Question,
                    workspace_name: workspace.to_owned(),
                    tool_name: "Question".to_owned(),
                    headline: mask_secrets(&q_text),
                    detail: if questions.len() > 1 {
                        format!("共 {} 个问题 · 建议切回终端回复", questions.len())
                    } else {
                        String::new()
                    },
                    body_preview: String::new(),
                    choices,
                    can_focus_terminal: false,
                    created_unix_secs: now,
                },
                PendingPayload::ClaudeQuestion {
                    raw_input: input.clone(),
                    question_text: q_text,
                    option_labels,
                },
                HUB_INTERACTIVE_TIMEOUT,
            ))
        }
        "Question" => {
            let questions = event.get("questions").and_then(Value::as_array)?;
            let first_q = questions.first()?;
            let q_text = first_q
                .get("question")
                .and_then(Value::as_str)
                .unwrap_or("OpenCode 提问")
                .to_owned();
            let option_labels: Vec<String> = first_q
                .get("options")
                .and_then(Value::as_array)
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| o.get("label").and_then(Value::as_str).map(str::to_owned))
                        .take(4)
                        .collect()
                })
                .unwrap_or_default();
            let choices: Vec<AgentApprovalChoice> =
                if questions.len() == 1 && !option_labels.is_empty() {
                    option_labels
                        .iter()
                        .enumerate()
                        .map(|(i, label)| AgentApprovalChoice {
                            id: format!("opt:{i}"),
                            label: label.clone(),
                            tone: usize::from(i == 0) as u8,
                        })
                        .collect()
                } else {
                    Vec::new()
                };
            Some((
                AgentApprovalCard {
                    moment_id: String::new(),
                    session_id: session_id.to_owned(),
                    agent,
                    kind: AgentApprovalKind::Question,
                    workspace_name: workspace.to_owned(),
                    tool_name: "Question".to_owned(),
                    headline: mask_secrets(&q_text),
                    detail: String::new(),
                    body_preview: String::new(),
                    choices,
                    can_focus_terminal: false,
                    created_unix_secs: now,
                },
                PendingPayload::OpenCodeQuestion { option_labels },
                HUB_INTERACTIVE_TIMEOUT,
            ))
        }
        "Elicitation" => {
            let message = event
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("MCP 请求确认");
            let server = event
                .get("mcp_server_name")
                .and_then(Value::as_str)
                .unwrap_or("MCP");
            Some((
                AgentApprovalCard {
                    moment_id: String::new(),
                    session_id: session_id.to_owned(),
                    agent,
                    kind: AgentApprovalKind::McpForm,
                    workspace_name: workspace.to_owned(),
                    tool_name: format!("{server} (MCP)"),
                    headline: mask_secrets(message),
                    detail: "MCP 交互请求".to_owned(),
                    body_preview: String::new(),
                    choices: vec![
                        AgentApprovalChoice {
                            id: "accept".to_owned(),
                            label: "同意".to_owned(),
                            tone: 1,
                        },
                        AgentApprovalChoice {
                            id: "decline".to_owned(),
                            label: "拒绝".to_owned(),
                            tone: 2,
                        },
                    ],
                    can_focus_terminal: false,
                    created_unix_secs: now,
                },
                PendingPayload::Elicitation,
                HUB_INTERACTIVE_TIMEOUT,
            ))
        }
        _ => None,
    }
}
