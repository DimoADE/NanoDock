#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! `nanodock-bridge`: lightweight, zero-`tokio` hook & CLI bridge for NanoIsland.
//!
//! Always exits with code `0` on hook/finished/activity subcommands so coding agents and
//! shell prompts never fail when NanoDock is not running or a request times out.

mod activity_cli;
#[cfg(test)]
mod bridge_tests;
mod parents;
mod pipe_client;

use std::io::{self, Read};
use std::time::Duration;

use serde_json::Value;
use shell_island_ai::{HookTarget, detect_hook_install_status, toggle_hook_install};
use shell_island_core::{
    AgentHookEnvelope, BRIDGE_MAX_PAYLOAD_BYTES, BridgeAgentSource, BridgeProcessOrigin,
    BridgeRequest, BridgeResponse, ShellFinishedReport,
};

use crate::activity_cli::run_activity_cli;
use crate::parents::capture_origin;
use crate::pipe_client::send_request;

/// Bridge timeout for non-blocking hook forwarding.
pub(crate) const ASYNC_HOOK_TIMEOUT: Duration = Duration::from_secs(2);
/// Bridge timeout for blocking permission requests (`hub 100s < bridge 110s < hook 120s`).
pub(crate) const PERMISSION_BRIDGE_TIMEOUT: Duration = Duration::from_secs(110);
/// Bridge timeout for blocking questions / plans / MCP forms (`hub 280s < bridge 290s < hook 300s`).
pub(crate) const INTERACTIVE_BRIDGE_TIMEOUT: Duration = Duration::from_secs(290);

pub(crate) const USAGE_TEXT: &str = "nanodock-bridge: NanoIsland CLI & Hook Bridge\n\
Usage:\n\
\x20 nanodock-bridge claude [ask] | codex | opencode\n\
\x20 nanodock-bridge finished --exit <N> --seconds <S> --shell <powershell|bash>\n\
\x20 nanodock-bridge activity <id> [--title T] [--detail D] [--progress 42%] [--state running|done|failed] [--kind build|script] [--end]\n\
\x20 nanodock-bridge activity --json\n\
\x20 nanodock-bridge install|uninstall <claude|codex|opencode|powershell|bash>\n\
\x20 nanodock-bridge status";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BridgeSubcommand {
    AgentHook(BridgeAgentSource),
    ShellFinished,
    Activity,
    Install,
    Uninstall,
    Status,
    Help,
}

pub(crate) fn parse_subcommand(cmd: Option<&str>) -> BridgeSubcommand {
    match cmd {
        Some("claude") => BridgeSubcommand::AgentHook(BridgeAgentSource::Claude),
        Some("codex") => BridgeSubcommand::AgentHook(BridgeAgentSource::Codex),
        Some("opencode") => BridgeSubcommand::AgentHook(BridgeAgentSource::OpenCode),
        Some("finished") => BridgeSubcommand::ShellFinished,
        Some("activity") => BridgeSubcommand::Activity,
        Some("install") => BridgeSubcommand::Install,
        Some("uninstall") => BridgeSubcommand::Uninstall,
        Some("status") => BridgeSubcommand::Status,
        _ => BridgeSubcommand::Help,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = if args.len() > 1 { &args[1..] } else { &[] };

    match parse_subcommand(args.first().map(String::as_str)) {
        BridgeSubcommand::AgentHook(source) => run_agent_hook(source, rest),
        BridgeSubcommand::ShellFinished => run_shell_finished(rest),
        BridgeSubcommand::Activity => run_activity_cli(rest),
        BridgeSubcommand::Install => run_install_cmd(true, rest),
        BridgeSubcommand::Uninstall => run_install_cmd(false, rest),
        BridgeSubcommand::Status => {
            let status = detect_hook_install_status(String::new());
            if let Ok(json) = serde_json::to_string_pretty(&status) {
                println!("{json}");
            }
        }
        BridgeSubcommand::Help => print_usage(),
    }
}

fn print_usage() {
    eprintln!("{USAGE_TEXT}");
}

pub(crate) fn resolve_install_target(rest: &[String]) -> Result<HookTarget, i32> {
    rest.first()
        .and_then(|s| HookTarget::parse(s))
        .ok_or(2)
}

pub(crate) fn exit_code_for_install_result<T, E>(res: &Result<T, E>) -> i32 {
    if res.is_ok() { 0 } else { 1 }
}

fn run_install_cmd(enable: bool, rest: &[String]) {
    let target = match resolve_install_target(rest) {
        Ok(target) => target,
        Err(code) => {
            eprintln!("unsupported target; expected one of: claude, codex, opencode, powershell, bash");
            std::process::exit(code);
        }
    };
    let current = std::env::current_exe().ok();
    let result = toggle_hook_install(target, enable, current.as_deref());
    let code = exit_code_for_install_result(&result);
    match result {
        Ok(msg) => println!("{msg}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(code);
        }
    }
}

pub(crate) fn classify_agent_hook(event: &Value, mode: Option<&str>) -> (bool, Duration) {
    let event_name = event
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or_default();

    match event_name {
        "PermissionRequest" => (true, PERMISSION_BRIDGE_TIMEOUT),
        "PreToolUse" if mode == Some("ask") => (true, INTERACTIVE_BRIDGE_TIMEOUT),
        "Elicitation" => (true, INTERACTIVE_BRIDGE_TIMEOUT),
        "Question" if event.get("answerable").and_then(Value::as_bool) == Some(true) => {
            (true, INTERACTIVE_BRIDGE_TIMEOUT)
        }
        _ => (false, ASYNC_HOOK_TIMEOUT),
    }
}

pub(crate) fn parse_agent_hook_payload(
    agent: BridgeAgentSource,
    rest: &[String],
    raw: &[u8],
    origin: BridgeProcessOrigin,
) -> Option<(AgentHookEnvelope, Duration)> {
    if raw.is_empty() {
        return None;
    }
    let event = serde_json::from_slice::<Value>(raw).ok()?;
    let mode = rest.first().cloned();
    let (blocking, timeout) = classify_agent_hook(&event, mode.as_deref());
    let envelope = AgentHookEnvelope {
        agent,
        blocking,
        mode,
        event,
        origin,
    };
    Some((envelope, timeout))
}

fn run_agent_hook(agent: BridgeAgentSource, rest: &[String]) {
    let mut raw = Vec::new();
    let mut limited = io::stdin().take(BRIDGE_MAX_PAYLOAD_BYTES as u64);
    if limited.read_to_end(&mut raw).is_err() {
        return;
    }
    let Some((envelope, timeout)) =
        parse_agent_hook_payload(agent, rest, &raw, capture_origin())
    else {
        return;
    };
    if let Some(BridgeResponse::AgentDecision { output_json }) =
        send_request(BridgeRequest::AgentHook(envelope), timeout)
    {
        println!("{output_json}");
    }
}

pub(crate) fn parse_shell_finished_args(
    args: &[String],
    default_command: String,
    default_cwd: String,
    origin: BridgeProcessOrigin,
) -> ShellFinishedReport {
    let mut exit_code: i32 = 0;
    let mut duration_secs: u64 = 0;
    let mut shell = "shell".to_owned();
    let mut command = default_command;
    let mut cwd = default_cwd;

    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--exit" => {
                if let Some(v) = iter.next().and_then(|s| s.parse::<i32>().ok()) {
                    exit_code = v;
                }
            }
            "--seconds" => {
                if let Some(v) = iter.next().and_then(|s| s.parse::<u64>().ok()) {
                    duration_secs = v;
                }
            }
            "--shell" => {
                if let Some(v) = iter.next() {
                    shell = v.clone();
                }
            }
            "--command" => {
                if let Some(v) = iter.next() {
                    command = v.clone();
                }
            }
            "--cwd" => {
                if let Some(v) = iter.next() {
                    cwd = v.clone();
                }
            }
            _ => {}
        }
    }

    ShellFinishedReport {
        shell,
        command,
        exit_code,
        duration_secs,
        cwd,
        origin,
    }
}

fn run_shell_finished(args: &[String]) {
    let default_command = std::env::var("NANODOCK_COMMAND").unwrap_or_default();
    let default_cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let report = parse_shell_finished_args(args, default_command, default_cwd, capture_origin());
    let _ = send_request(BridgeRequest::ShellFinished(report), ASYNC_HOOK_TIMEOUT);
}
