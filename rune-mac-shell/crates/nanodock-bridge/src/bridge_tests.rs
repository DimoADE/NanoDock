//! Unit tests for `nanodock-bridge` CLI routing, hook classification, shell/activity parsing,
//! parent process resolution, protocol frame encoding, and pipe client error handling.

use std::io::{self, Cursor, Read, Write};
use std::time::{Duration, Instant};

use serde_json::json;
use shell_island_ai::HookTarget;
use shell_island_core::{
    BRIDGE_PROTOCOL_VERSION, BridgeAgentSource, BridgeFrame, BridgeProcessOrigin, BridgeRequest,
    BridgeResponse, CliActivityPhase, CliActivityUpdate, LiveActivityKind, ShellFinishedReport,
};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY};

use crate::activity_cli::{
    parse_cli_args, parse_duration_ms, parse_json_line, parse_kind, parse_phase, parse_progress,
};
use crate::parents::{resolve_parent_stem, walk_chain};
use crate::pipe_client::{
    PipeOpenErrorKind, classify_pipe_error, decode_response_line, encode_request_frame,
    exchange_over_stream, send_request_to_pipe,
};
use crate::{
    ASYNC_HOOK_TIMEOUT, BridgeSubcommand, INTERACTIVE_BRIDGE_TIMEOUT, PERMISSION_BRIDGE_TIMEOUT,
    USAGE_TEXT, classify_agent_hook, exit_code_for_install_result, parse_agent_hook_payload,
    parse_shell_finished_args, parse_subcommand, resolve_install_target,
};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

// ---------------------------------------------------------------------------
// Subcommand routing, usage & install/uninstall exit codes
// ---------------------------------------------------------------------------

#[test]
fn subcommand_routing_covers_all_commands_and_help_fallbacks() {
    assert_eq!(
        parse_subcommand(Some("claude")),
        BridgeSubcommand::AgentHook(BridgeAgentSource::Claude)
    );
    assert_eq!(
        parse_subcommand(Some("codex")),
        BridgeSubcommand::AgentHook(BridgeAgentSource::Codex)
    );
    assert_eq!(
        parse_subcommand(Some("opencode")),
        BridgeSubcommand::AgentHook(BridgeAgentSource::OpenCode)
    );
    assert_eq!(
        parse_subcommand(Some("finished")),
        BridgeSubcommand::ShellFinished
    );
    assert_eq!(
        parse_subcommand(Some("activity")),
        BridgeSubcommand::Activity
    );
    assert_eq!(parse_subcommand(Some("install")), BridgeSubcommand::Install);
    assert_eq!(
        parse_subcommand(Some("uninstall")),
        BridgeSubcommand::Uninstall
    );
    assert_eq!(parse_subcommand(Some("status")), BridgeSubcommand::Status);

    for help_arg in [None, Some(""), Some("--help"), Some("-h"), Some("Claude"), Some("bogus")] {
        assert_eq!(parse_subcommand(help_arg), BridgeSubcommand::Help);
    }

    for token in ["claude", "codex", "opencode", "finished", "activity", "install", "status"] {
        assert!(USAGE_TEXT.contains(token), "USAGE_TEXT missing {token}");
    }
}

#[test]
fn install_target_resolution_and_exit_code_mapping() {
    let valid = [
        ("claude", HookTarget::Claude),
        ("codex", HookTarget::Codex),
        ("opencode", HookTarget::OpenCode),
        ("powershell", HookTarget::PowerShell),
        ("bash", HookTarget::Bash),
    ];
    for (raw, expected) in valid {
        assert_eq!(resolve_install_target(&strings(&[raw])), Ok(expected));
    }

    assert_eq!(resolve_install_target(&[]), Err(2));
    assert_eq!(resolve_install_target(&strings(&["unknown"])), Err(2));
    assert_eq!(resolve_install_target(&strings(&[""])), Err(2));

    assert_eq!(exit_code_for_install_result::<&str, &str>(&Ok("installed")), 0);
    assert_eq!(exit_code_for_install_result::<&str, &str>(&Err("io denied")), 1);
}

// ---------------------------------------------------------------------------
// Agent hook timeout classification & payload parsing
// ---------------------------------------------------------------------------

#[test]
fn agent_hook_timeout_and_blocking_classification_matrix() {
    assert_eq!(
        classify_agent_hook(&json!({"hook_event_name": "PermissionRequest"}), None),
        (true, PERMISSION_BRIDGE_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(&json!({"hook_event_name": "PreToolUse"}), Some("ask")),
        (true, INTERACTIVE_BRIDGE_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(&json!({"hook_event_name": "PreToolUse"}), Some("auto")),
        (false, ASYNC_HOOK_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(&json!({"hook_event_name": "PreToolUse"}), None),
        (false, ASYNC_HOOK_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(&json!({"hook_event_name": "Elicitation"}), None),
        (true, INTERACTIVE_BRIDGE_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(
            &json!({"hook_event_name": "Question", "answerable": true}),
            None
        ),
        (true, INTERACTIVE_BRIDGE_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(
            &json!({"hook_event_name": "Question", "answerable": false}),
            None
        ),
        (false, ASYNC_HOOK_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(
            &json!({"hook_event_name": "Question", "answerable": "true"}),
            None
        ),
        (false, ASYNC_HOOK_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(&json!({"hook_event_name": "Stop"}), None),
        (false, ASYNC_HOOK_TIMEOUT)
    );
    assert_eq!(
        classify_agent_hook(&json!({"other": 1}), None),
        (false, ASYNC_HOOK_TIMEOUT)
    );
}

#[test]
fn agent_hook_payload_handles_empty_invalid_and_valid_inputs() {
    let origin = BridgeProcessOrigin {
        parents: vec![101, 55],
        console_hwnd: 4096,
    };

    assert!(parse_agent_hook_payload(BridgeAgentSource::Claude, &[], b"", origin.clone()).is_none());
    assert!(
        parse_agent_hook_payload(BridgeAgentSource::Claude, &[], b"{not-json", origin.clone())
            .is_none()
    );

    let raw = br#"{"hook_event_name":"PreToolUse","tool_name":"Bash"}"#;
    let (env, timeout) = parse_agent_hook_payload(
        BridgeAgentSource::Claude,
        &strings(&["ask"]),
        raw,
        origin.clone(),
    )
    .expect("valid ask PreToolUse");
    assert_eq!(env.agent, BridgeAgentSource::Claude);
    assert!(env.blocking);
    assert_eq!(env.mode.as_deref(), Some("ask"));
    assert_eq!(env.origin, origin);
    assert_eq!(timeout, INTERACTIVE_BRIDGE_TIMEOUT);
}

// ---------------------------------------------------------------------------
// Shell finished CLI argument parsing
// ---------------------------------------------------------------------------

#[test]
fn shell_finished_args_parsing_and_error_resilience() {
    let origin = BridgeProcessOrigin {
        parents: vec![200],
        console_hwnd: 0,
    };

    let full = parse_shell_finished_args(
        &strings(&[
            "--exit",
            "-1073741510",
            "--seconds",
            "47",
            "--shell",
            "powershell",
            "--command",
            "cargo gc test",
            "--cwd",
            r"C:\Repo",
            "--unknown-flag",
        ]),
        "fallback_cmd".to_owned(),
        r"C:\Fallback".to_owned(),
        origin.clone(),
    );
    assert_eq!(
        full,
        ShellFinishedReport {
            shell: "powershell".to_owned(),
            command: "cargo gc test".to_owned(),
            exit_code: -1_073_741_510,
            duration_secs: 47,
            cwd: r"C:\Repo".to_owned(),
            origin: origin.clone(),
        }
    );

    // Invalid numbers & dangling flags preserve defaults without panicking.
    let resilient = parse_shell_finished_args(
        &strings(&["--exit", "nan", "--seconds", "-3", "--shell"]),
        "env_cmd".to_owned(),
        r"C:\Default".to_owned(),
        origin.clone(),
    );
    assert_eq!(resilient.exit_code, 0);
    assert_eq!(resilient.duration_secs, 0);
    assert_eq!(resilient.shell, "shell");
    assert_eq!(resilient.command, "env_cmd");
    assert_eq!(resilient.cwd, r"C:\Default");
    assert_eq!(resilient.origin, origin);
}

// ---------------------------------------------------------------------------
// Activity CLI & JSON-line parsing
// ---------------------------------------------------------------------------

#[test]
fn activity_progress_and_duration_boundary_parsing() {
    // Progress
    assert!((parse_progress("0%").unwrap() - 0.0).abs() < 1e-6);
    assert!((parse_progress(" 42.5% ").unwrap() - 0.425).abs() < 1e-6);
    assert!((parse_progress("150%").unwrap() - 1.0).abs() < 1e-6);
    assert!((parse_progress("-20%").unwrap() - 0.0).abs() < 1e-6);
    assert!((parse_progress("0.65").unwrap() - 0.65).abs() < 1e-6);
    assert!((parse_progress("1.0").unwrap() - 1.0).abs() < 1e-6);
    assert!((parse_progress("75").unwrap() - 0.75).abs() < 1e-6);
    assert!((parse_progress("100").unwrap() - 1.0).abs() < 1e-6);
    assert!((parse_progress("250").unwrap() - 1.0).abs() < 1e-6);
    assert!((parse_progress("-0.5").unwrap() - 0.0).abs() < 1e-6);
    for invalid in ["", "NaN", "inf", "-inf", "NaN%", "abc", "%"] {
        assert_eq!(parse_progress(invalid), None, "expected None for {invalid:?}");
    }

    // Duration (clamped at 60_000 ms)
    assert_eq!(parse_duration_ms("0ms"), Some(0));
    assert_eq!(parse_duration_ms("250MS"), Some(250));
    assert_eq!(parse_duration_ms("90000ms"), Some(60_000));
    assert_eq!(parse_duration_ms("1.5s"), Some(1_500));
    assert_eq!(parse_duration_ms("120s"), Some(60_000));
    assert_eq!(parse_duration_ms("7"), Some(7_000));
    assert_eq!(parse_duration_ms("999"), Some(60_000));
    assert_eq!(parse_duration_ms("18446744073709551615"), Some(60_000));
    for invalid in ["", "-5s", "NaNs", "infs", "abc", "-10ms"] {
        assert_eq!(parse_duration_ms(invalid), None, "expected None for {invalid:?}");
    }
}

#[test]
fn activity_phase_kind_cli_flags_and_json_line_edge_cases() {
    for done in ["done", "OK", " success ", "finished"] {
        assert_eq!(parse_phase(done), CliActivityPhase::Done);
    }
    for fail in ["failed", "FAIL", "error"] {
        assert_eq!(parse_phase(fail), CliActivityPhase::Failed);
    }
    for running in ["running", "unknown", ""] {
        assert_eq!(parse_phase(running), CliActivityPhase::Running);
    }

    let kind_cases = [
        ("build", Some(LiveActivityKind::Build)),
        ("COMPILE", Some(LiveActivityKind::Build)),
        ("test", Some(LiveActivityKind::Build)),
        ("cargo", Some(LiveActivityKind::Build)),
        ("archive", Some(LiveActivityKind::Archive)),
        ("zip", Some(LiveActivityKind::Archive)),
        ("file", Some(LiveActivityKind::FileCopy)),
        ("copy", Some(LiveActivityKind::FileCopy)),
        ("file_copy", Some(LiveActivityKind::FileCopy)),
        ("sync", Some(LiveActivityKind::FileCopy)),
        ("backup", Some(LiveActivityKind::FileCopy)),
        ("update", Some(LiveActivityKind::AppUpdate)),
        ("download", Some(LiveActivityKind::AppUpdate)),
        ("upgrade", Some(LiveActivityKind::AppUpdate)),
        ("clean", Some(LiveActivityKind::AppClean)),
        ("cleanup", Some(LiveActivityKind::AppClean)),
        ("script", Some(LiveActivityKind::Script)),
        ("unknown", None),
    ];
    for (raw, expected) in kind_cases {
        assert_eq!(parse_kind(raw), expected, "kind {raw:?}");
    }

    assert!(parse_cli_args(&[], "pwsh").is_none());
    assert!(parse_cli_args(&strings(&["!!!"]), "pwsh").is_none());

    let short = parse_cli_args(
        &strings(&[
            "Job_1.0",
            "-t",
            "  Build\nNow  ",
            "-d",
            "Step\t1",
            "-p",
            "80",
            "-s",
            "failed",
            "--glyph",
            "cargo",
            "--source",
            "CI_Runner!",
            "--done-after",
            "2500ms",
            "--keep",
            "--end",
            "--ignored",
        ]),
        "pwsh",
    )
    .expect("short flags");
    assert_eq!(short.id, "job_1.0");
    assert_eq!(short.source.as_deref(), Some("ci_runner"));
    assert_eq!(short.title.as_deref(), Some("BuildNow"));
    assert_eq!(short.detail.as_deref(), Some("Step1"));
    assert!((short.progress.unwrap() - 0.8).abs() < 1e-6);
    assert_eq!(short.phase, CliActivityPhase::Failed);
    assert_eq!(short.kind, Some(LiveActivityKind::Build));
    assert_eq!(short.linger_ms, Some(2_500));
    assert!(short.keep);
    assert!(short.end);

    // JSON line invalid & fallback cases
    assert!(parse_json_line("not json", "bash").is_none());
    assert!(parse_json_line(r#"{"id":"   "}"#, "bash").is_none());
    let fallback = parse_json_line(
        r#"{"id":"Sync_2","source":"***","title":"\n\t","detail":"ok","progress":1.5,"done_after":"3s","keep":true}"#,
        "Python3",
    )
    .expect("json fallback");
    assert_eq!(fallback.id, "sync_2");
    assert_eq!(fallback.source.as_deref(), Some("python3"));
    assert_eq!(fallback.title, None);
    assert_eq!(fallback.detail.as_deref(), Some("ok"));
    assert!((fallback.progress.unwrap() - 1.0).abs() < 1e-6);
    assert_eq!(fallback.linger_ms, Some(3_000));
    assert!(fallback.keep);
}

// ---------------------------------------------------------------------------
// Parent process ancestry & stem helpers
// ---------------------------------------------------------------------------

#[test]
fn parent_walk_chain_handles_depth_limit_cycles_and_missing_entries() {
    // Missing start PID -> empty
    assert!(walk_chain(&[(10, 5)], 99).is_empty());
    // Parent == 0 stops immediately
    assert!(walk_chain(&[(10, 0)], 10).is_empty());
    // Direct self-cycle stops immediately
    assert!(walk_chain(&[(10, 10)], 10).is_empty());
    // Cycle back to start PID
    assert_eq!(walk_chain(&[(40, 30), (30, 40)], 40), vec![30]);

    // Chain longer than MAX_DEPTH (12) is truncated cleanly at 12.
    let deep: Vec<(u32, u32)> = (2..=25).map(|pid| (pid, pid - 1)).collect();
    let chain = walk_chain(&deep, 25);
    assert_eq!(chain.len(), 12);
    assert_eq!(chain.first(), Some(&24));
    assert_eq!(chain.last(), Some(&13));
}

#[test]
fn resolve_parent_stem_handles_exe_casing_and_missing_parents() {
    let table = vec![
        (100, 50, "nanodock-bridge.exe".to_owned()),
        (50, 10, "PWSH.EXE".to_owned()),
        (200, 60, "nanodock-bridge.exe".to_owned()),
        (60, 10, "python3".to_owned()),
        (300, 999, "orphan.exe".to_owned()),
        (400, 0, "root.exe".to_owned()),
    ];
    assert_eq!(resolve_parent_stem(&table, 100).as_deref(), Some("pwsh"));
    assert_eq!(resolve_parent_stem(&table, 200).as_deref(), Some("python3"));
    assert_eq!(resolve_parent_stem(&table, 300), None);
    assert_eq!(resolve_parent_stem(&table, 400), None);
    assert_eq!(resolve_parent_stem(&table, 777), None);
}

// ---------------------------------------------------------------------------
// Pipe client framing, stream exchange & error classification
// ---------------------------------------------------------------------------

struct MockPipeStream {
    written: Vec<u8>,
    response: Cursor<Vec<u8>>,
    fail_write: bool,
    fail_flush: bool,
    fail_read: bool,
}

impl MockPipeStream {
    fn with_response(resp: &[u8]) -> Self {
        Self {
            written: Vec::new(),
            response: Cursor::new(resp.to_vec()),
            fail_write: false,
            fail_flush: false,
            fail_read: false,
        }
    }
}

impl Write for MockPipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.fail_write {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "write failed"));
        }
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.fail_flush {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "flush failed"));
        }
        Ok(())
    }
}

impl Read for MockPipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.fail_read {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "read failed"));
        }
        self.response.read(buf)
    }
}

#[test]
fn pipe_frame_encoding_and_response_decoding_contracts() {
    let frame_line = encode_request_frame(BridgeRequest::LiveActivity(CliActivityUpdate {
        id: "build".to_owned(),
        source: Some("cargo".to_owned()),
        title: Some("Compile".to_owned()),
        detail: None,
        progress: Some(0.5),
        phase: CliActivityPhase::Running,
        kind: Some(LiveActivityKind::Build),
        linger_ms: None,
        keep: false,
        end: false,
    }))
    .expect("encode frame");
    assert!(frame_line.ends_with('\n'));
    assert_eq!(frame_line.matches('\n').count(), 1);

    let decoded: BridgeFrame = serde_json::from_str(frame_line.trim()).expect("decode frame");
    assert_eq!(decoded.version, BRIDGE_PROTOCOL_VERSION);
    assert!(matches!(decoded.request, BridgeRequest::LiveActivity(_)));

    assert_eq!(decode_response_line("{\"status\":\"ack\"}\r\n"), Some(BridgeResponse::Ack));
    assert_eq!(
        decode_response_line("{\"status\":\"no_decision\"}\n"),
        Some(BridgeResponse::NoDecision)
    );
    assert_eq!(
        decode_response_line("{\"status\":\"agent_decision\",\"output_json\":\"{}\"}\n"),
        Some(BridgeResponse::AgentDecision {
            output_json: "{}".to_owned()
        })
    );
    assert_eq!(
        decode_response_line("{\"status\":\"error\",\"message\":\"bad\"}"),
        Some(BridgeResponse::Error {
            message: "bad".to_owned()
        })
    );
    assert_eq!(decode_response_line(""), None);
    assert_eq!(decode_response_line("   \r\n"), None);
    assert_eq!(decode_response_line("{invalid"), None);
}

#[test]
fn pipe_error_classification_and_stream_exchange_edge_cases() {
    assert_eq!(
        classify_pipe_error(&io::Error::from_raw_os_error(ERROR_PIPE_BUSY.0 as i32)),
        PipeOpenErrorKind::Busy
    );
    assert_eq!(
        classify_pipe_error(&io::Error::from_raw_os_error(ERROR_FILE_NOT_FOUND.0 as i32)),
        PipeOpenErrorKind::NotFound
    );
    assert_eq!(
        classify_pipe_error(&io::Error::new(io::ErrorKind::NotFound, "missing")),
        PipeOpenErrorKind::NotFound
    );
    assert_eq!(
        classify_pipe_error(&io::Error::from_raw_os_error(ERROR_ACCESS_DENIED.0 as i32)),
        PipeOpenErrorKind::AccessDenied
    );
    assert_eq!(
        classify_pipe_error(&io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
        PipeOpenErrorKind::AccessDenied
    );
    assert_eq!(
        classify_pipe_error(&io::Error::other("other")),
        PipeOpenErrorKind::Other
    );

    let payload = encode_request_frame(BridgeRequest::Ping).unwrap();

    // Happy path with trailing second line ignored.
    let mut ok_stream =
        MockPipeStream::with_response(b"{\"status\":\"ack\"}\r\n{\"status\":\"no_decision\"}\n");
    assert_eq!(
        exchange_over_stream(&mut ok_stream, &payload),
        Some(BridgeResponse::Ack)
    );
    assert_eq!(ok_stream.written, payload.as_bytes());

    // EOF, invalid JSON, and I/O failures all return None cleanly.
    let mut eof_stream = MockPipeStream::with_response(b"");
    assert_eq!(exchange_over_stream(&mut eof_stream, &payload), None);

    let mut bad_json_stream = MockPipeStream::with_response(b"not-json\n");
    assert_eq!(exchange_over_stream(&mut bad_json_stream, &payload), None);

    let mut write_err = MockPipeStream::with_response(b"{\"status\":\"ack\"}\n");
    write_err.fail_write = true;
    assert_eq!(exchange_over_stream(&mut write_err, &payload), None);

    let mut flush_err = MockPipeStream::with_response(b"{\"status\":\"ack\"}\n");
    flush_err.fail_flush = true;
    assert_eq!(exchange_over_stream(&mut flush_err, &payload), None);

    let mut read_err = MockPipeStream::with_response(b"{\"status\":\"ack\"}\n");
    read_err.fail_read = true;
    assert_eq!(exchange_over_stream(&mut read_err, &payload), None);

    // Nonexistent pipe fails fast without hanging for the full timeout.
    let missing_pipe = format!(r"\\.\pipe\nanodock-bridge-nonexistent-{}", std::process::id());
    let started = Instant::now();
    let res = send_request_to_pipe(&missing_pipe, BridgeRequest::Ping, Duration::from_secs(2));
    assert_eq!(res, None);
    assert!(started.elapsed() < Duration::from_secs(1));
}
