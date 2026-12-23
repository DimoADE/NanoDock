//! Hook response JSON builders matching Claude Code, Codex, and OpenCode hook specifications.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

use serde_json::{Map, Value, json};

pub const DEFAULT_DENY_MESSAGE: &str = "Denied from NanoIsland.";

#[derive(Debug, PartialEq)]
pub enum PermissionDecision {
    Allow,
    Always(Value),
    Deny(String),
}

pub fn serialize_permission(answer: PermissionDecision) -> String {
    let decision = match answer {
        PermissionDecision::Always(suggestion) => {
            json!({ "behavior": "allow", "updatedPermissions": [suggestion] })
        }
        PermissionDecision::Allow => json!({ "behavior": "allow" }),
        PermissionDecision::Deny(message) => json!({ "behavior": "deny", "message": message }),
    };
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision
        }
    })
    .to_string()
}

pub fn serialize_claude_questions(input: &Value, answers: &[(String, String)]) -> String {
    let mut updated = input.as_object().cloned().unwrap_or_default();
    let answer_map: Map<String, Value> = answers
        .iter()
        .map(|(q, a)| (q.clone(), Value::String(a.clone())))
        .collect();
    updated.insert("answers".to_owned(), Value::Object(answer_map));
    serialize_pre_tool_allow(Value::Object(updated))
}

pub fn serialize_opencode_questions(answers: &[Vec<String>]) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "Question",
            "answers": answers
        }
    })
    .to_string()
}

pub fn serialize_plan_approved(input: &Value) -> String {
    serialize_pre_tool_allow(if input.is_object() {
        input.clone()
    } else {
        json!({})
    })
}

pub fn serialize_plan_revised(feedback: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": feedback
        }
    })
    .to_string()
}

pub fn serialize_elicitation(accept: bool, content: Option<Map<String, Value>>) -> String {
    let out = match (accept, content) {
        (true, Some(map)) => json!({
            "hookEventName": "Elicitation",
            "action": "accept",
            "content": map
        }),
        (true, None) => json!({
            "hookEventName": "Elicitation",
            "action": "accept"
        }),
        (false, _) => json!({
            "hookEventName": "Elicitation",
            "action": "decline"
        }),
    };
    json!({ "hookSpecificOutput": out }).to_string()
}

fn serialize_pre_tool_allow(updated_input: Value) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "updatedInput": updated_input
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_permission_plan_question_and_elicitation_shapes() {
        let allow: Value =
            serde_json::from_str(&serialize_permission(PermissionDecision::Allow)).unwrap();
        assert_eq!(
            allow["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );

        let suggestion = json!({ "type": "addRules", "behavior": "allow" });
        let always: Value = serde_json::from_str(&serialize_permission(
            PermissionDecision::Always(suggestion.clone()),
        ))
        .unwrap();
        assert_eq!(
            always["hookSpecificOutput"]["decision"]["updatedPermissions"][0],
            suggestion
        );

        let q_in = json!({ "questions": [{ "question": "Framework?" }] });
        let q_out: Value = serde_json::from_str(&serialize_claude_questions(
            &q_in,
            &[("Framework?".into(), "Rust".into())],
        ))
        .unwrap();
        assert_eq!(
            q_out["hookSpecificOutput"]["updatedInput"]["answers"]["Framework?"],
            "Rust"
        );

        let oc: Value =
            serde_json::from_str(&serialize_opencode_questions(&[vec!["Rust".into()]])).unwrap();
        assert_eq!(oc["hookSpecificOutput"]["answers"][0][0], "Rust");

        let plan_no: Value =
            serde_json::from_str(&serialize_plan_revised("Keep API stable")).unwrap();
        assert_eq!(plan_no["hookSpecificOutput"]["permissionDecision"], "deny");

        let el: Value = serde_json::from_str(&serialize_elicitation(false, None)).unwrap();
        assert_eq!(el["hookSpecificOutput"]["action"], "decline");
    }
}
