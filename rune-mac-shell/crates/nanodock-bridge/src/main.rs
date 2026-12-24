#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! `nanodock-bridge`: lightweight, zero-`tokio` hook & CLI bridge for NanoIsland.
//!
//! Always exits with code `0` on hook/finished/activity subcommands so coding agents and
//! shell prompts never fail when NanoDock is not running or a request times out.

mod activity_cli;
mod parents;
mod pipe_client;

use std::io::{self, Read};
use std::time::Duration;

use serde_json::Value;
use shell_island_ai::{HookTarget, detect_hook_install_status, toggle_hook_install};
use shell_island_core::{
    AgentHookEnvelope, BRIDGE_MAX_PAYLOAD_BYTES, BridgeAgentSource, BridgeRequest, BridgeResponse,
    ShellFinishedReport,
};

use crate::activity_cli::run_activity_cli;
use crate::parents::capture_origin;
use crate::pipe_client::send_request;

/// Bridge timeout for non-blocking hook forwarding.
const ASYNC_HOOK_TIMEOUT: Duration = Duration::from_secs(2);
/// Bridge timeout for blocking permission requests (`hub 100s < bridge 110s < hook 120s`).
const PERMISSION_BRIDGE_TIMEOUT: Duration = Duration::from_secs(110);
/// Bridge timeout for blocking questions / plans / MCP forms (`hub 280s < bridge 290s < hook 300s`).
const INTERACTIVE_BRIDGE_TIMEOUT: Duration = Duration::from_secs(290);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return;
    };

    match cmd {
        "claude" => run_agent_hook(BridgeAgentSource::Claude, &args[1..]),
        "codex" => run_agent_hook(BridgeAgentSource::Codex, &args[1..]),
        "opencode" => run_agent_hook(BridgeAgentSource::OpenCode, &args[1..]),
        "finished" => run_shell_finished(&args[1..]),
        "activity" => run_activity_cli(&args[1..]),
        "install" => run_install_cmd(true, &args[1..]),
        "uninstall" => run_install_cmd(false, &args[1..]),
        "status" => {
            let status = detect_hook_install_status(String::new());
            if let Ok(json) = serde_json::to_string_pretty(&status) {
                println!("{json}");
            }
        }
        _ => print_usage(),
    }
}

fn print_usage() {
    eprintln!(
        "nanodock-bridge: NanoIsland CLI & Hook Bridge\n\
         Usage:\n\
         \x20 nanodock-bridge claude [ask] | codex | opencode\n\
         \x20 nanodock-bridge finished --exit <N> --seconds <S> --shell <powershell|bash>\n\
         \x20 nanodock-bridge activity <id> [--title T] [--detail D] [--progress 42%] [--state running|done|failed] [--kind build|script] [--end]\n\
         \x20 nanodock-bridge activity --json\n\
         \x20 nanodock-bridge install|uninstall <claude|codex|opencode|powershell|bash>\n\
         \x20 nanodock-bridge status"
    );
}

fn run_install_cmd(enable: bool, rest: &[String]) {
    let Some(target) = rest.first().and_then(|s| HookTarget::parse(s)) else {
        eprintln!("unsupported target; expected one of: claude, codex, opencode, powershell, bash");
        std::process::exit(2);
    };
    let current = std::env::current_exe().ok();
    match toggle_hook_install(target, enable, current.as_deref()) {
        Ok(msg) => println!("{msg}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

fn run_agent_hook(agent: BridgeAgentSource, rest: &[String]) {
    let mode = rest.first().cloned();
    let mut raw = Vec::new();
    let mut limited = io::stdin().take(BRIDGE_MAX_PAYLOAD_BYTES as u64);
    if limited.read_to_end(&mut raw).is_err() || raw.is_empty() {
        return;
    }
    let Ok(event) = serde_json::from_slice::<Value>(&raw) else {
        return;
    };
    let event_name = event
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or_default();

    let (blocking, timeout) = match event_name {
        "PermissionRequest" => (true, PERMISSION_BRIDGE_TIMEOUT),
        "PreToolUse" if mode.as_deref() == Some("ask") => (true, INTERACTIVE_BRIDGE_TIMEOUT),
        "Elicitation" => (true, INTERACTIVE_BRIDGE_TIMEOUT),
        "Question" if event.get("answerable").and_then(Value::as_bool) == Some(true) => {
            (true, INTERACTIVE_BRIDGE_TIMEOUT)
        }
        _ => (false, ASYNC_HOOK_TIMEOUT),
    };

    let envelope = AgentHookEnvelope {
        agent,
        blocking,
        mode,
        event,
        origin: capture_origin(),
    };
    if let Some(BridgeResponse::AgentDecision { output_json }) =
        send_request(BridgeRequest::AgentHook(envelope), timeout)
    {
        println!("{output_json}");
    }
}

fn run_shell_finished(args: &[String]) {
    let mut exit_code: i32 = 0;
    let mut duration_secs: u64 = 0;
    let mut shell = "shell".to_owned();
    let mut command = std::env::var("NANODOCK_COMMAND").unwrap_or_default();
    let mut cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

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

    let report = ShellFinishedReport {
        shell,
        command,
        exit_code,
        duration_secs,
        cwd,
        origin: capture_origin(),
    };
    let _ = send_request(BridgeRequest::ShellFinished(report), ASYNC_HOOK_TIMEOUT);
}
