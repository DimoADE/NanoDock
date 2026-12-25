//! CLI argument & JSON-line stream parser for `nanodock-bridge activity`.
//!
//! Examples:
//! - `nanodock-bridge activity build --title "Cargo Build" --progress 42% --kind build`
//! - `nanodock-bridge activity build --state done --done-after 5s`
//! - `nanodock-bridge activity build --end`
//! - `echo '{"id":"sync","title":"Backup","progress":0.5}' | nanodock-bridge activity --json`

use std::io::{self, BufRead};
use std::time::Duration;

use serde::Deserialize;
use shell_island_core::{
    BridgeRequest, CliActivityPhase, CliActivityUpdate, LiveActivityKind, sanitize_bridge_text,
    sanitize_bridge_token,
};

use crate::parents::parent_process_stem;
use crate::pipe_client::send_request;

const ACTIVITY_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Deserialize)]
struct JsonActivityLine {
    id: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    progress: Option<f32>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    done_after: Option<String>,
    #[serde(default)]
    keep: bool,
    #[serde(default)]
    end: bool,
}

pub fn run_activity_cli(args: &[String]) {
    let default_source = parent_process_stem().unwrap_or_else(|| "script".to_owned());
    if args.iter().any(|a| a == "--json") {
        let stdin = io::stdin();
        for line in stdin.lock().lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(update) = parse_json_line(trimmed, &default_source) {
                let _ = send_request(BridgeRequest::LiveActivity(update), ACTIVITY_TIMEOUT);
            }
        }
        return;
    }

    if let Some(update) = parse_cli_args(args, &default_source) {
        let _ = send_request(BridgeRequest::LiveActivity(update), ACTIVITY_TIMEOUT);
    }
}

pub fn parse_progress(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if let Some(pct) = s.strip_suffix('%') {
        let val = pct.trim().parse::<f32>().ok()?;
        return val.is_finite().then_some((val / 100.0).clamp(0.0, 1.0));
    }
    let val = s.parse::<f32>().ok()?;
    if !val.is_finite() {
        return None;
    }
    Some(if val > 1.0 && val <= 100.0 {
        (val / 100.0).clamp(0.0, 1.0)
    } else {
        val.clamp(0.0, 1.0)
    })
}

pub fn parse_duration_ms(raw: &str) -> Option<u64> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(ms) = s.strip_suffix("ms") {
        return ms.trim().parse::<u64>().ok().map(|v| v.min(60_000));
    }
    if let Some(secs) = s.strip_suffix('s') {
        return secs
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| ((v * 1000.0).round() as u64).min(60_000));
    }
    s.parse::<u64>()
        .ok()
        .map(|v| v.saturating_mul(1000).min(60_000))
}

pub(crate) fn parse_phase(raw: &str) -> CliActivityPhase {
    match raw.trim().to_ascii_lowercase().as_str() {
        "done" | "ok" | "success" | "finished" => CliActivityPhase::Done,
        "failed" | "fail" | "error" => CliActivityPhase::Failed,
        _ => CliActivityPhase::Running,
    }
}

pub(crate) fn parse_kind(raw: &str) -> Option<LiveActivityKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "build" | "compile" | "test" | "cargo" => Some(LiveActivityKind::Build),
        "archive" | "zip" => Some(LiveActivityKind::Archive),
        "file" | "copy" | "file_copy" | "sync" | "backup" => Some(LiveActivityKind::FileCopy),
        "update" | "download" | "upgrade" => Some(LiveActivityKind::AppUpdate),
        "clean" | "cleanup" => Some(LiveActivityKind::AppClean),
        "script" => Some(LiveActivityKind::Script),
        _ => None,
    }
}

pub fn parse_json_line(raw: &str, default_source: &str) -> Option<CliActivityUpdate> {
    let parsed: JsonActivityLine = serde_json::from_str(raw).ok()?;
    let id = sanitize_bridge_token(&parsed.id, 48)?;
    let source = parsed
        .source
        .as_deref()
        .and_then(|s| sanitize_bridge_token(s, 32))
        .or_else(|| sanitize_bridge_token(default_source, 32));
    Some(CliActivityUpdate {
        id,
        source,
        title: parsed
            .title
            .map(|t| sanitize_bridge_text(&t, 64))
            .filter(|s| !s.is_empty()),
        detail: parsed
            .detail
            .map(|d| sanitize_bridge_text(&d, 96))
            .filter(|s| !s.is_empty()),
        progress: parsed
            .progress
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0)),
        phase: parsed
            .state
            .as_deref()
            .map(parse_phase)
            .unwrap_or(CliActivityPhase::Running),
        kind: parsed.kind.as_deref().and_then(parse_kind),
        linger_ms: parsed.done_after.as_deref().and_then(parse_duration_ms),
        keep: parsed.keep,
        end: parsed.end,
    })
}

pub fn parse_cli_args(args: &[String], default_source: &str) -> Option<CliActivityUpdate> {
    let raw_id = args.first()?.as_str();
    let id = sanitize_bridge_token(raw_id, 48)?;
    let mut update = CliActivityUpdate {
        id,
        source: sanitize_bridge_token(default_source, 32),
        title: None,
        detail: None,
        progress: None,
        phase: CliActivityPhase::Running,
        kind: None,
        linger_ms: None,
        keep: false,
        end: false,
    };

    let mut iter = args[1..].iter();
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--title" | "-t" => {
                if let Some(v) = iter.next() {
                    let s = sanitize_bridge_text(v, 64);
                    if !s.is_empty() {
                        update.title = Some(s);
                    }
                }
            }
            "--detail" | "-d" => {
                if let Some(v) = iter.next() {
                    let s = sanitize_bridge_text(v, 96);
                    if !s.is_empty() {
                        update.detail = Some(s);
                    }
                }
            }
            "--progress" | "-p" => {
                if let Some(v) = iter.next() {
                    update.progress = parse_progress(v);
                }
            }
            "--state" | "-s" => {
                if let Some(v) = iter.next() {
                    update.phase = parse_phase(v);
                }
            }
            "--kind" | "--glyph" => {
                if let Some(v) = iter.next() {
                    update.kind = parse_kind(v);
                }
            }
            "--source" => {
                if let Some(v) = iter.next() {
                    update.source = sanitize_bridge_token(v, 32);
                }
            }
            "--done-after" => {
                if let Some(v) = iter.next() {
                    update.linger_ms = parse_duration_ms(v);
                }
            }
            "--keep" => update.keep = true,
            "--end" => update.end = true,
            _ => {}
        }
    }
    Some(update)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_activity_flags_and_json_lines() {
        let args: Vec<String> = [
            "build",
            "--title",
            "Cargo Build",
            "--progress",
            "42%",
            "--kind",
            "build",
            "--done-after",
            "5s",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let u = parse_cli_args(&args, "pwsh").unwrap();
        assert_eq!(u.id, "build");
        assert_eq!(u.title.as_deref(), Some("Cargo Build"));
        assert!((u.progress.unwrap() - 0.42).abs() < 1e-4);
        assert_eq!(u.kind, Some(LiveActivityKind::Build));
        assert_eq!(u.linger_ms, Some(5_000));

        let j = parse_json_line(r#"{"id":"backup","state":"done","progress":1.0}"#, "bash").unwrap();
        assert_eq!(j.phase, CliActivityPhase::Done);
        assert_eq!(j.source.as_deref(), Some("bash"));
    }
}
