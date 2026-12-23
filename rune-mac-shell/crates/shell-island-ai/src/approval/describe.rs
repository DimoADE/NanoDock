//! Human-readable, secret-scrubbed summary builder for Claude Code, Codex, and OpenCode tool
//! permission requests (`Bash`, `PowerShell`, `Edit`, `MultiEdit`, `apply_patch`, `Write`,
//! `Read`, `WebFetch`, `WebSearch`, and MCP tools).
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

use std::path::Path;

use serde_json::Value;

use crate::secrets::mask_secrets;

const LONG_COMMAND_CHARS: usize = 48;
const MAX_BODY_LINES: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDescription {
    pub headline: String,
    pub detail: String,
    pub body_preview: String,
}

/// Builds a secret-scrubbed `(headline, detail, body_preview)` for any supported agent tool call.
pub fn describe_tool(tool: &str, input: &Value) -> ToolDescription {
    let raw = describe_raw(tool, input);
    ToolDescription {
        headline: mask_secrets(&raw.headline),
        detail: mask_secrets(&raw.detail),
        body_preview: mask_secrets(&raw.body_preview),
    }
}

fn describe_raw(tool: &str, input: &Value) -> ToolDescription {
    let text = |k: &str| match input.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    };
    let path = || {
        [text("file_path"), text("filePath"), text("path")]
            .into_iter()
            .find(|p| !p.is_empty())
            .unwrap_or_default()
    };
    let file = |p: &str| {
        Path::new(p)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.to_owned())
    };
    let folder = |p: &str| {
        Path::new(p)
            .parent()
            .and_then(Path::file_name)
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let description = || text("description");
    let facts = |parts: &[&str]| {
        parts
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · ")
    };

    match tool.to_ascii_lowercase().as_str() {
        "bash" | "powershell" | "shell" | "local_shell" | "exec_command" => {
            let cmd = text("command");
            let trimmed = cmd.trim();
            let first = trimmed
                .lines()
                .map(str::trim_end)
                .find(|l| !l.trim().is_empty())
                .unwrap_or_default()
                .to_owned();
            let lines = trimmed.lines().count();
            if lines <= 1 && first.chars().count() <= LONG_COMMAND_CHARS {
                return ToolDescription {
                    headline: if first.is_empty() {
                        tool.to_owned()
                    } else {
                        first
                    },
                    detail: description(),
                    body_preview: String::new(),
                };
            }
            let shell = match tool.to_ascii_lowercase().as_str() {
                "bash" => "Bash",
                "powershell" => "PowerShell",
                _ => "Shell",
            };
            let count = if lines > 1 {
                format!("{lines} lines")
            } else {
                String::new()
            };
            let desc = description();
            let (headline, detail) = if !desc.is_empty() {
                (desc, facts(&[shell, &count]))
            } else {
                (shell.to_owned(), facts(&[&count]))
            };
            ToolDescription {
                headline,
                detail,
                body_preview: first_lines(trimmed, MAX_BODY_LINES),
            }
        }
        "edit" | "multiedit" => {
            let p = path();
            let edits: Vec<(String, String)> = match input.get("edits").and_then(Value::as_array) {
                Some(items) => items
                    .iter()
                    .map(|e| (str_of(e, "old_string"), str_of(e, "new_string")))
                    .collect(),
                None => vec![(
                    text("old_string") + &text("oldString"),
                    text("new_string") + &text("newString"),
                )],
            };
            let (diff, added, removed) = match input.get("diff").and_then(Value::as_str) {
                Some(unified) => unified_lines(unified),
                None => changed_lines(&edits),
            };
            let counts = if added + removed > 0 {
                format!("+{added} \u{2212}{removed}")
            } else {
                String::new()
            };
            ToolDescription {
                headline: file(&p),
                detail: facts(&["Edit", &folder(&p), &counts]),
                body_preview: first_lines(&diff, MAX_BODY_LINES),
            }
        }
        "apply_patch" => {
            let patch = text("input") + &text("patch") + &text("command");
            let (files, body, added, removed) = patch_body(&patch);
            let headline = files
                .first()
                .map(|p| file(p))
                .unwrap_or_else(|| "Patch".to_owned());
            let place = match files.len() {
                0 => String::new(),
                1 => folder(&files[0]),
                n => format!("{n} files"),
            };
            let counts = if added + removed > 0 {
                format!("+{added} \u{2212}{removed}")
            } else {
                String::new()
            };
            ToolDescription {
                headline,
                detail: facts(&["Patch", &place, &counts]),
                body_preview: first_lines(&body, MAX_BODY_LINES),
            }
        }
        "write" => {
            let p = path();
            let content = text("content");
            let lines = match content.lines().count() {
                0 => String::new(),
                1 => "1 line".to_owned(),
                n => format!("{n} lines"),
            };
            ToolDescription {
                headline: file(&p),
                detail: facts(&["Write", &folder(&p), &lines]),
                body_preview: first_lines(&content, MAX_BODY_LINES),
            }
        }
        "read" => {
            let p = path();
            ToolDescription {
                headline: file(&p),
                detail: facts(&["Read", &folder(&p)]),
                body_preview: String::new(),
            }
        }
        "webfetch" => {
            let url = text("url");
            let host = url
                .split("://")
                .nth(1)
                .and_then(|r| r.split('/').next())
                .unwrap_or(&url)
                .to_owned();
            ToolDescription {
                headline: host,
                detail: "Fetch".to_owned(),
                body_preview: String::new(),
            }
        }
        "websearch" => ToolDescription {
            headline: text("query"),
            detail: "Web search".to_owned(),
            body_preview: String::new(),
        },
        _ => {
            let name = tool.rsplit("__").next().unwrap_or(tool).to_owned();
            let detail = match tool.strip_prefix("mcp__").and_then(|r| r.split("__").next()) {
                Some(server) => format!("{server} (MCP)"),
                None => description(),
            };
            ToolDescription {
                headline: name,
                detail,
                body_preview: String::new(),
            }
        }
    }
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn changed_lines(edits: &[(String, String)]) -> (String, usize, usize) {
    let mut out = Vec::new();
    let (mut added, mut removed) = (0usize, 0usize);
    for (old, new) in edits {
        let old_lines: Vec<&str> = old.lines().collect();
        let new_lines: Vec<&str> = new.lines().collect();
        let head = old_lines
            .iter()
            .zip(&new_lines)
            .take_while(|(a, b)| a == b)
            .count();
        let tail = old_lines[head..]
            .iter()
            .rev()
            .zip(new_lines[head..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let gone = &old_lines[head..old_lines.len() - tail];
        let came = &new_lines[head..new_lines.len() - tail];
        removed += gone.len();
        added += came.len();
        out.extend(gone.iter().map(|l| format!("- {l}")));
        out.extend(came.iter().map(|l| format!("+ {l}")));
    }
    (out.join("\n"), added, removed)
}

fn unified_lines(diff: &str) -> (String, usize, usize) {
    let (mut added, mut removed) = (0usize, 0usize);
    let mut out = Vec::new();
    for line in diff.lines() {
        if line.starts_with("+++")
            || line.starts_with("---")
            || line.starts_with("Index:")
            || line.starts_with("===")
        {
            continue;
        }
        if let Some(rest) = line.strip_prefix('+') {
            added += 1;
            out.push(format!("+ {rest}"));
        } else if let Some(rest) = line.strip_prefix('-') {
            removed += 1;
            out.push(format!("- {rest}"));
        }
    }
    (out.join("\n"), added, removed)
}

fn patch_body(patch: &str) -> (Vec<String>, String, usize, usize) {
    let header = |l: &str| {
        l.strip_prefix("*** ")
            .and_then(|r| r.split_once(" File: "))
            .map(|(_, p)| p.trim().to_owned())
    };
    let files: Vec<String> = patch.lines().filter_map(header).collect();
    let (mut added, mut removed) = (0usize, 0usize);
    let mut out = Vec::new();
    for line in patch.lines() {
        if let Some(path) = header(line) {
            if files.len() > 1 {
                out.push(path);
            }
            continue;
        }
        if line.starts_with("*** ") || (line.trim().is_empty() && out.is_empty()) {
            continue;
        }
        match line.chars().next() {
            Some('+') => added += 1,
            Some('-') => removed += 1,
            _ => {}
        }
        out.push(line.to_owned());
    }
    (files, out.join("\n").trim_end().to_owned(), added, removed)
}

fn first_lines(text: &str, max_lines: usize) -> String {
    text.lines().take(max_lines).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::secrets::SECRET_MASK;

    #[test]
    fn describes_bash_edit_patch_and_masks_secrets() {
        let bash = describe_tool("Bash", &json!({ "command": "cargo test -p shell-ui" }));
        assert_eq!(bash.headline, "cargo test -p shell-ui");

        let edit = describe_tool(
            "Edit",
            &json!({ "file_path": "C:\\repo\\src\\main.rs", "old_string": "a\nb", "new_string": "a\nB" }),
        );
        assert_eq!(edit.headline, "main.rs");
        assert!(edit.detail.contains("+1"));
        assert!(edit.body_preview.contains("+ B"));

        let tok = ["gh", "p_wWPw5k4aXcaT4fNP0UcnZwJUVFk6LO0pINUx"].concat();
        let secret = describe_tool("Bash", &json!({ "command": format!("echo {tok}") }));
        assert!(secret.headline.contains(SECRET_MASK));
        assert!(!secret.headline.contains(&tok[..8]));
    }
}
