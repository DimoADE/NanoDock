//! Subprocess CLI integration tests for `nanodock-bridge`.
//!
//! Every test points `NANODOCK_BRIDGE_PIPE` at an isolated nonexistent pipe path so tests
//! never interfere with any running `shell-app.exe` instance.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use shell_island_core::AgentHookInstallStatus;

fn bridge_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nanodock-bridge")
}

fn isolated_pipe_name(tag: &str) -> String {
    format!(
        r"\\.\pipe\nanodock-bridge-it-{}-{tag}",
        std::process::id()
    )
}

fn run_bridge(args: &[&str], stdin_bytes: Option<&[u8]>, tag: &str) -> Output {
    let mut cmd = Command::new(bridge_bin());
    cmd.args(args)
        .env("NANODOCK_BRIDGE_PIPE", isolated_pipe_name(tag))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_bytes.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn().expect("spawn nanodock-bridge");
    if let Some(bytes) = stdin_bytes
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin.write_all(bytes).expect("write stdin");
    }
    child.wait_with_output().expect("wait nanodock-bridge")
}

#[test]
fn cli_help_and_unknown_subcommand_exit_zero_with_usage() {
    for (tag, args) in [
        ("no_args", Vec::<&str>::new()),
        ("unknown", vec!["--help"]),
        ("bogus", vec!["nonexistent-cmd"]),
    ] {
        let out = run_bridge(&args, None, tag);
        assert_eq!(out.status.code(), Some(0), "args={args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("Usage:"), "stderr={stderr}");
        assert!(stderr.contains("nanodock-bridge activity"));
    }
}

#[test]
fn cli_install_and_uninstall_reject_missing_or_invalid_target_with_exit_2() {
    let cases = [
        ("install_missing", vec!["install"]),
        ("install_bad", vec!["install", "invalid-target"]),
        ("uninstall_missing", vec!["uninstall"]),
        ("uninstall_bad", vec!["uninstall", "zsh"]),
    ];
    for (tag, args) in cases {
        let out = run_bridge(&args, None, tag);
        assert_eq!(out.status.code(), Some(2), "args={args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("unsupported target"),
            "unexpected stderr for {args:?}: {stderr}"
        );
    }
}

#[test]
fn cli_status_outputs_valid_hook_install_status_json() {
    let out = run_bridge(&["status"], None, "status");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: AgentHookInstallStatus =
        serde_json::from_str(&stdout).expect("status stdout must be valid AgentHookInstallStatus");
    // Deserializing succeeds with expected schema fields.
    let _ = (
        parsed.bridge_available,
        parsed.claude_installed,
        parsed.codex_installed,
        parsed.opencode_installed,
        parsed.powershell_installed,
        parsed.bash_installed,
    );
}

#[test]
fn cli_agent_hooks_never_fail_on_empty_invalid_or_offline_pipe() {
    for (tag, args, stdin_data) in [
        ("claude_empty", vec!["claude"], &b""[..]),
        ("claude_invalid", vec!["claude"], &b"{bad json"[..]),
        (
            "claude_async",
            vec!["claude"],
            &br#"{"hook_event_name":"Stop","session_id":"s1"}"#[..],
        ),
        (
            "codex_async",
            vec!["codex"],
            &br#"{"hook_event_name":"Notification","message":"done"}"#[..],
        ),
        (
            "opencode_async",
            vec!["opencode"],
            &br#"{"hook_event_name":"PostToolUse","tool_name":"Read"}"#[..],
        ),
    ] {
        let out = run_bridge(&args, Some(stdin_data), tag);
        assert_eq!(out.status.code(), Some(0), "tag={tag}");
        assert!(
            out.stdout.is_empty(),
            "offline hook should emit empty stdout for {tag}"
        );
    }
}

#[test]
fn cli_finished_and_activity_subcommands_exit_zero_offline() {
    let fin = run_bridge(
        &[
            "finished",
            "--exit",
            "1",
            "--seconds",
            "18",
            "--shell",
            "powershell",
            "--command",
            "cargo gc test",
            "--cwd",
            r"C:\Work",
        ],
        None,
        "finished",
    );
    assert_eq!(fin.status.code(), Some(0));

    let act = run_bridge(
        &[
            "activity",
            "build-test",
            "--title",
            "Cargo Test",
            "--detail",
            "Running unit tests",
            "--progress",
            "50%",
            "--state",
            "running",
            "--kind",
            "build",
            "--done-after",
            "3s",
        ],
        None,
        "activity_flags",
    );
    assert_eq!(act.status.code(), Some(0));

    let stream = b"\n{\"id\":\"job1\",\"title\":\"Step 1\",\"progress\":0.4}\n{broken}\n{\"id\":\"job1\",\"state\":\"done\",\"end\":true}\n";
    let act_json = run_bridge(&["activity", "--json"], Some(stream), "activity_json");
    assert_eq!(act_json.status.code(), Some(0));
}
