//! Comprehensive unit tests for `approval::card_builder` and secret scrubbing.

use serde_json::json;
use shell_island_core::{AgentApprovalKind, AiAgentKind, BridgeAgentSource};

use crate::approval::card_builder::{
    PendingPayload, build_interactive_moment, extract_workspace_name, format_elapsed_secs,
    map_agent_kind,
};
use crate::approval::queue::{HUB_INTERACTIVE_TIMEOUT, HUB_PERMISSION_TIMEOUT};
use crate::secrets::{SECRET_MASK, mask_secrets};

#[test]
fn maps_all_bridge_agent_sources() {
    assert_eq!(
        map_agent_kind(BridgeAgentSource::Claude),
        AiAgentKind::ClaudeCode
    );
    assert_eq!(
        map_agent_kind(BridgeAgentSource::Codex),
        AiAgentKind::CodexCli
    );
    assert_eq!(
        map_agent_kind(BridgeAgentSource::OpenCode),
        AiAgentKind::OpenCode
    );
}

#[test]
fn extracts_workspace_name_from_paths_and_edge_cases() {
    assert_eq!(
        extract_workspace_name(&json!({ "cwd": "C:\\Users\\dev\\NanoDock" })),
        "NanoDock"
    );
    assert_eq!(
        extract_workspace_name(&json!({ "cwd": "/home/dev/projects/my-app/" })),
        "my-app"
    );
    assert_eq!(
        extract_workspace_name(&json!({ "cwd": "   repo-root   " })),
        "repo-root"
    );
    assert_eq!(extract_workspace_name(&json!({ "cwd": "   " })), "");
    assert_eq!(extract_workspace_name(&json!({})), "");
}

#[test]
fn formats_elapsed_seconds_across_units() {
    assert_eq!(format_elapsed_secs(0), "0s");
    assert_eq!(format_elapsed_secs(59), "59s");
    assert_eq!(format_elapsed_secs(60), "1m0s");
    assert_eq!(format_elapsed_secs(75), "1m15s");
    assert_eq!(format_elapsed_secs(3599), "59m59s");
    assert_eq!(format_elapsed_secs(3600), "1h0m");
    assert_eq!(format_elapsed_secs(3665), "1h1m");
    assert_eq!(format_elapsed_secs(7380), "2h3m");
}

#[test]
fn permission_request_without_and_with_always_suggestion_and_secret_masking() {
    let tok = ["gh", "p_wWPw5k4aXcaT4fNP0UcnZwJUVFk6LO0pINUx"].concat();
    let event = json!({
        "tool_name": "Bash",
        "tool_input": { "command": format!("curl -H 'Authorization: Bearer {tok}' https://api.example.com") }
    });
    let (card, payload, timeout) = build_interactive_moment(
        AiAgentKind::ClaudeCode,
        "sess-1",
        "NanoDock",
        "PermissionRequest",
        &event,
        1_700_000_000,
    )
    .expect("permission moment");

    assert_eq!(timeout, HUB_PERMISSION_TIMEOUT);
    assert_eq!(card.kind, AgentApprovalKind::Permission);
    assert_eq!(card.session_id, "sess-1");
    assert_eq!(card.workspace_name, "NanoDock");
    assert_eq!(card.tool_name, "Bash");
    assert_eq!(card.created_unix_secs, 1_700_000_000);
    assert!(!card.body_preview.contains(&tok[..8]));
    assert!(card.body_preview.contains(SECRET_MASK));
    let ids: Vec<&str> = card.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec!["allow", "deny"]);
    match payload {
        PendingPayload::Permission { always_suggestion } => assert!(always_suggestion.is_none()),
        other => panic!("expected Permission payload, got {other:?}"),
    }

    // With permission_suggestions and empty tool_name fallback.
    let suggestion = json!({ "type": "addRules", "behavior": "allow", "rules": ["Bash(cargo test:*)"] });
    let with_always = json!({
        "tool_name": "",
        "tool_input": {},
        "permission_suggestions": [suggestion.clone(), { "type": "ignoredSecond" }]
    });
    let (card2, payload2, _) = build_interactive_moment(
        AiAgentKind::CodexCli,
        "sess-2",
        "ws",
        "PermissionRequest",
        &with_always,
        42,
    )
    .expect("permission with always");
    assert_eq!(card2.tool_name, "Permission");
    let ids2: Vec<&str> = card2.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids2, vec!["allow", "always", "deny"]);
    assert_eq!(card2.choices[0].tone, 1);
    assert_eq!(card2.choices[1].tone, 0);
    assert_eq!(card2.choices[2].tone, 2);
    match payload2 {
        PendingPayload::Permission { always_suggestion } => {
            assert_eq!(always_suggestion, Some(suggestion));
        }
        other => panic!("expected Permission payload, got {other:?}"),
    }
}

#[test]
fn exit_plan_mode_extracts_headline_truncates_preview_and_masks_secrets() {
    let aws_key = ["AK", "IAIOSFODNN7EXAMPLE"].concat();
    let mut plan_lines = vec![
        String::new(),
        format!("## Deploy Plan using {aws_key}"),
    ];
    for idx in 1..=15 {
        plan_lines.push(format!("Step {idx}: execute task"));
    }
    let event = json!({
        "tool_name": "ExitPlanMode",
        "tool_input": { "plan": plan_lines.join("\n") }
    });
    let (card, payload, timeout) = build_interactive_moment(
        AiAgentKind::ClaudeCode,
        "s-plan",
        "NanoDock",
        "PreToolUse",
        &event,
        100,
    )
    .expect("plan moment");

    assert_eq!(timeout, HUB_INTERACTIVE_TIMEOUT);
    assert_eq!(card.kind, AgentApprovalKind::Plan);
    assert_eq!(card.tool_name, "Plan");
    assert!(card.headline.starts_with("Deploy Plan using "));
    assert!(card.headline.contains(SECRET_MASK));
    assert!(!card.headline.contains("AKIA"));
    assert_eq!(card.body_preview.lines().count(), 12);
    assert!(card.body_preview.contains(SECRET_MASK));
    let ids: Vec<&str> = card.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec!["allow", "deny"]);
    assert!(matches!(payload, PendingPayload::Plan { .. }));

    // Empty plan falls back to default Chinese headline.
    let empty_plan = json!({
        "tool_name": "ExitPlanMode",
        "tool_input": { "plan": "   \n  ###  \n" }
    });
    let (card_empty, _, _) = build_interactive_moment(
        AiAgentKind::ClaudeCode,
        "s-plan-2",
        "NanoDock",
        "PreToolUse",
        &empty_plan,
        101,
    )
    .expect("empty plan moment");
    assert_eq!(card_empty.headline, "执行计划审批");
}

#[test]
fn ask_user_question_single_multi_capped_options_and_missing_questions() {
    let tok = ["sk_li", "ve_51AbCdEfGhIjKlMnOpQrStUv"].concat();
    let single = json!({
        "tool_name": "AskUserQuestion",
        "tool_input": {
            "questions": [{
                "question": format!("Use token {tok}?"),
                "options": [
                    { "label": "Yes" },
                    { "label": "No" },
                    { "label": "Maybe" },
                    { "label": "Later" },
                    { "label": "FifthIgnored" }
                ]
            }]
        }
    });
    let (card, payload, timeout) = build_interactive_moment(
        AiAgentKind::ClaudeCode,
        "s-q1",
        "ws",
        "PreToolUse",
        &single,
        200,
    )
    .expect("single claude question");

    assert_eq!(timeout, HUB_INTERACTIVE_TIMEOUT);
    assert_eq!(card.kind, AgentApprovalKind::Question);
    assert!(card.headline.contains(SECRET_MASK));
    assert!(!card.headline.contains("sk_live_"));
    assert!(card.detail.is_empty());
    assert_eq!(card.choices.len(), 4);
    assert_eq!(card.choices[0].id, "opt:0");
    assert_eq!(card.choices[0].label, "Yes");
    assert_eq!(card.choices[0].tone, 1);
    assert_eq!(card.choices[1].tone, 0);
    assert_eq!(card.choices[3].id, "opt:3");
    match payload {
        PendingPayload::ClaudeQuestion { option_labels, .. } => {
            assert_eq!(option_labels, vec!["Yes", "No", "Maybe", "Later"]);
        }
        other => panic!("expected ClaudeQuestion, got {other:?}"),
    }

    // Multiple questions omit inline buttons and show count hint.
    let multi = json!({
        "tool_name": "AskUserQuestion",
        "tool_input": {
            "questions": [
                { "options": [{ "label": "A" }] },
                { "question": "Second?" }
            ]
        }
    });
    let (card_m, _, _) = build_interactive_moment(
        AiAgentKind::ClaudeCode,
        "s-q2",
        "ws",
        "PreToolUse",
        &multi,
        201,
    )
    .expect("multi claude question");
    assert_eq!(card_m.headline, "Agent 提问");
    assert!(card_m.choices.is_empty());
    assert_eq!(card_m.detail, "共 2 个问题 · 建议切回终端回复");

    // Empty or absent questions returns None.
    let empty_q = json!({
        "tool_name": "AskUserQuestion",
        "tool_input": { "questions": [] }
    });
    assert!(
        build_interactive_moment(
            AiAgentKind::ClaudeCode,
            "s-q3",
            "ws",
            "PreToolUse",
            &empty_q,
            202
        )
        .is_none()
    );
}

#[test]
fn opencode_question_builds_payload_and_fallbacks() {
    let single = json!({
        "questions": [{
            "question": "Select build target",
            "options": [{ "label": "Debug" }, { "label": "Release" }]
        }]
    });
    let (card, payload, timeout) = build_interactive_moment(
        AiAgentKind::OpenCode,
        "s-oc",
        "NanoDock",
        "Question",
        &single,
        300,
    )
    .expect("opencode question");

    assert_eq!(timeout, HUB_INTERACTIVE_TIMEOUT);
    assert_eq!(card.kind, AgentApprovalKind::Question);
    assert_eq!(card.headline, "Select build target");
    assert_eq!(card.choices.len(), 2);
    assert_eq!(card.choices[0].id, "opt:0");
    assert_eq!(card.choices[1].id, "opt:1");
    match payload {
        PendingPayload::OpenCodeQuestion { option_labels } => {
            assert_eq!(option_labels, vec!["Debug", "Release"]);
        }
        other => panic!("expected OpenCodeQuestion, got {other:?}"),
    }

    // Multi-question OpenCode event uses fallback title and empty detail.
    let multi = json!({
        "questions": [{}, { "question": "Two" }]
    });
    let (card2, _, _) = build_interactive_moment(
        AiAgentKind::OpenCode,
        "s-oc2",
        "NanoDock",
        "Question",
        &multi,
        301,
    )
    .expect("opencode multi");
    assert_eq!(card2.headline, "OpenCode 提问");
    assert!(card2.choices.is_empty());
    assert!(card2.detail.is_empty());

    assert!(
        build_interactive_moment(AiAgentKind::OpenCode, "s-oc3", "ws", "Question", &json!({}), 302)
            .is_none()
    );
}

#[test]
fn elicitation_builds_mcp_form_and_masks_secret_message() {
    let jwt = [
        "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
        "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
        "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c",
    ]
    .join(".");
    let event = json!({
        "mcp_server_name": "github",
        "message": format!("Authorize session {jwt}")
    });
    let (card, payload, timeout) = build_interactive_moment(
        AiAgentKind::ClaudeCode,
        "s-mcp",
        "NanoDock",
        "Elicitation",
        &event,
        400,
    )
    .expect("elicitation");

    assert_eq!(timeout, HUB_INTERACTIVE_TIMEOUT);
    assert_eq!(card.kind, AgentApprovalKind::McpForm);
    assert_eq!(card.tool_name, "github (MCP)");
    assert!(card.headline.contains(SECRET_MASK));
    assert!(!card.headline.contains("eyJhbGci"));
    let ids: Vec<&str> = card.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec!["accept", "decline"]);
    assert!(matches!(payload, PendingPayload::Elicitation));

    // Defaults when fields are missing.
    let (fallback, _, _) = build_interactive_moment(
        AiAgentKind::ClaudeCode,
        "s-mcp2",
        "NanoDock",
        "Elicitation",
        &json!({}),
        401,
    )
    .expect("elicitation defaults");
    assert_eq!(fallback.tool_name, "MCP (MCP)");
    assert_eq!(fallback.headline, "MCP 请求确认");
}

#[test]
fn unknown_and_non_interactive_events_return_none() {
    for (event_name, payload) in [
        ("PreToolUse", json!({ "tool_name": "Bash", "tool_input": { "command": "ls" } })),
        ("PostToolUse", json!({ "tool_name": "ExitPlanMode" })),
        ("Stop", json!({})),
        ("UnknownHookEvent", json!({})),
        ("", json!({})),
    ] {
        assert!(
            build_interactive_moment(
                AiAgentKind::ClaudeCode,
                "s-ign",
                "ws",
                event_name,
                &payload,
                500
            )
            .is_none(),
            "expected None for event {event_name}"
        );
    }
}

#[test]
fn mask_secrets_redacts_pem_private_key_blocks() {
    let pem = [
        "-----BEGIN RSA PRIVATE KEY-----",
        "MIIEowIBAAKCAQEAnFakeKeyBodyLineOne1234567890abcdef",
        "MIIEowIBAAKCAQEAnFakeKeyBodyLineTwo1234567890abcdef",
        "-----END RSA PRIVATE KEY-----",
    ]
    .join("\n");
    let masked = mask_secrets(&pem);
    assert!(masked.contains("-----BEGIN RSA PRIVATE KEY-----"));
    assert!(masked.contains("-----END RSA PRIVATE KEY-----"));
    assert!(masked.contains(SECRET_MASK));
    assert!(!masked.contains("FakeKeyBody"));
}
