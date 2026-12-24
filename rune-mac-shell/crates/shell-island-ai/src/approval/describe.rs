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

fn input_text(input: &Value, key: &str) -> String {
    match input.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn input_path(input: &Value) -> String {
    [
        input_text(input, "file_path"),
        input_text(input, "filePath"),
        input_text(input, "path"),
    ]
    .into_iter()
    .find(|p| !p.is_empty())
    .unwrap_or_default()
}

fn file_name_or_raw(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_owned())
}

fn parent_folder_name(p: &str) -> String {
    Path::new(p)
        .parent()
        .and_then(Path::file_name)
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn join_facts(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn describe_raw(tool: &str, input: &Value) -> ToolDescription {
    match tool.to_ascii_lowercase().as_str() {
        "bash" | "powershell" | "shell" | "local_shell" | "exec_command" => {
            describe_shell_tool(tool, input)
        }
        "edit" | "multiedit" => describe_edit_tool(input),
        "apply_patch" => describe_patch_tool(input),
        "write" => {
            let p = input_path(input);
            let content = input_text(input, "content");
            let lines = match content.lines().count() {
                0 => String::new(),
                1 => "1 line".to_owned(),
                n => format!("{n} lines"),
            };
            ToolDescription {
                headline: file_name_or_raw(&p),
                detail: join_facts(&["Write", &parent_folder_name(&p), &lines]),
                body_preview: first_lines(&content, MAX_BODY_LINES),
            }
        }
        "read" => {
            let p = input_path(input);
            ToolDescription {
                headline: file_name_or_raw(&p),
                detail: join_facts(&["Read", &parent_folder_name(&p)]),
                body_preview: String::new(),
            }
        }
        "webfetch" => {
            let url = input_text(input, "url");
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
            headline: input_text(input, "query"),
            detail: "Web search".to_owned(),
            body_preview: String::new(),
        },
        _ => {
            let name = tool.rsplit("__").next().unwrap_or(tool).to_owned();
            let detail = match tool.strip_prefix("mcp__").and_then(|r| r.split("__").next()) {
                Some(server) => format!("{server} (MCP)"),
                None => input_text(input, "description"),
            };
            ToolDescription {
                headline: name,
                detail,
                body_preview: String::new(),
            }
        }
    }
}

fn describe_shell_tool(tool: &str, input: &Value) -> ToolDescription {
    let cmd = input_text(input, "command");
    let trimmed = cmd.trim();
    let first = trimmed
        .lines()
        .map(str::trim_end)
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .to_owned();
    let lines = trimmed.lines().count();
    let desc = input_text(input, "description");
    if lines <= 1 && first.chars().count() <= LONG_COMMAND_CHARS {
        return ToolDescription {
            headline: if first.is_empty() {
                tool.to_owned()
            } else {
                first
            },
            detail: desc,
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
    let (headline, detail) = if !desc.is_empty() {
        (desc, join_facts(&[shell, &count]))
    } else {
        (shell.to_owned(), join_facts(&[&count]))
    };
    ToolDescription {
        headline,
        detail,
        body_preview: first_lines(trimmed, MAX_BODY_LINES),
    }
}

fn describe_edit_tool(input: &Value) -> ToolDescription {
    let p = input_path(input);
    let edits: Vec<(String, String)> = match input.get("edits").and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .map(|e| (str_of(e, "old_string"), str_of(e, "new_string")))
            .collect(),
        None => vec![(
            input_text(input, "old_string") + &input_text(input, "oldString"),
            input_text(input, "new_string") + &input_text(input, "newString"),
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
        headline: file_name_or_raw(&p),
        detail: join_facts(&["Edit", &parent_folder_name(&p), &counts]),
        body_preview: first_lines(&diff, MAX_BODY_LINES),
    }
}

fn describe_patch_tool(input: &Value) -> ToolDescription {
    let patch = input_text(input, "input")
        + &input_text(input, "patch")
        + &input_text(input, "command");
    let (files, body, added, removed) = patch_body(&patch);
    let headline = files
        .first()
        .map(|p| file_name_or_raw(p))
        .unwrap_or_else(|| "Patch".to_owned());
    let place = match files.len() {
        0 => String::new(),
        1 => parent_folder_name(&files[0]),
        n => format!("{n} files"),
    };
    let counts = if added + removed > 0 {
        format!("+{added} \u{2212}{removed}")
    } else {
        String::new()
    };
    ToolDescription {
        headline,
        detail: join_facts(&["Patch", &place, &counts]),
        body_preview: first_lines(&body, MAX_BODY_LINES),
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
