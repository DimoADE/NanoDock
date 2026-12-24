use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::ERROR_PIPE_BUSY;
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::core::PCWSTR;

use super::*;

static TEST_PIPE_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_test_pipe_name(tag: &str) -> String {
    let seq = TEST_PIPE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(
        r"\\.\pipe\nanodock-bridge-test-{}-{}-{}",
        std::process::id(),
        seq,
        tag
    )
}

fn open_client_pipe_with_retry(pipe_name: &str, timeout: Duration) -> std::io::Result<std::fs::File> {
    let deadline = Instant::now() + timeout;
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    loop {
        match OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(0)
            .open(pipe_name)
        {
            Ok(file) => return Ok(file),
            Err(err) if Instant::now() < deadline => {
                if err.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) {
                    let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 50) };
                } else {
                    thread::sleep(Duration::from_millis(10));
                }
            }
            Err(err) => return Err(err),
        }
    }
}

fn send_bridge_request(pipe_name: &str, request: BridgeRequest) -> BridgeResponse {
    let mut client =
        open_client_pipe_with_retry(pipe_name, Duration::from_secs(3)).expect("connect test pipe");
    let frame = BridgeFrame {
        version: BRIDGE_PROTOCOL_VERSION,
        request,
    };
    let mut line = serde_json::to_string(&frame).expect("serialize frame");
    line.push('\n');
    client.write_all(line.as_bytes()).expect("write request");
    client.flush().expect("flush request");

    let mut reader = BufReader::new(client);
    let mut resp = String::new();
    let n = reader.read_line(&mut resp).expect("read response");
    assert!(n > 0, "expected non-empty bridge response");
    serde_json::from_str::<BridgeResponse>(resp.trim()).expect("parse bridge response")
}

fn make_connected_pipe_pair(tag: &str) -> (PipeHandle, std::fs::File) {
    let pipe_name = unique_test_pipe_name(tag);
    let sd = current_user_only_sd().expect("current_user_only_sd");
    let server_pipe = create_pipe_instance(&pipe_name, &sd).expect("create_pipe_instance");
    let stop_ev = OwnedEvent::new_manual_reset().expect("stop_ev");
    let connect_ev = OwnedEvent::new_manual_reset().expect("connect_ev");

    let client_pipe_name = pipe_name.clone();
    let join_handle = thread::spawn(move || {
        open_client_pipe_with_retry(&client_pipe_name, Duration::from_secs(2))
            .expect("client open pipe")
    });

    let outcome = connect_named_pipe_overlapped(server_pipe.raw(), &connect_ev, stop_ev.raw());
    assert_eq!(outcome, ConnectOutcome::Connected);
    let client_file = join_handle.join().expect("client thread");
    (server_pipe, client_file)
}

#[test]
fn cli_activity_board_merges_evicts_and_expires() {
    let bus = LiveActivityBus::new();
    let mut board = CliActivityBoard::default();
    let t0 = Instant::now();

    board
        .apply(
            CliActivityUpdate {
                id: "build".into(),
                source: Some("pwsh".into()),
                title: Some("Cargo Build".into()),
                detail: Some("Compiling".into()),
                progress: Some(0.42),
                phase: CliActivityPhase::Running,
                kind: Some(LiveActivityKind::Build),
                linger_ms: None,
                keep: false,
                end: false,
            },
            t0,
            &bus,
        )
        .unwrap();
    let snap = bus.snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].task_id, "cli:build");
    assert_eq!(snap[0].kind, LiveActivityKind::Build);
    assert!((snap[0].progress_01 - 0.42).abs() < 1e-4);

    board
        .apply(
            CliActivityUpdate {
                id: "build".into(),
                source: Some("pwsh".into()),
                title: None,
                detail: None,
                progress: None,
                phase: CliActivityPhase::Done,
                kind: None,
                linger_ms: Some(1_000),
                keep: false,
                end: false,
            },
            t0 + Duration::from_secs(2),
            &bus,
        )
        .unwrap();
    assert_eq!(bus.snapshot().len(), 1);
    board.expire_due(t0 + Duration::from_secs(4), &bus);
    assert!(bus.snapshot().is_empty());
}

#[test]
fn current_user_only_sd_constructs_valid_descriptor() {
    let sd = current_user_only_sd().expect("current user security descriptor must succeed");
    assert!(!sd.0.0.is_null(), "security descriptor pointer must be non-null");

    let pipe_name = unique_test_pipe_name("sd-valid");
    let pipe = create_pipe_instance(&pipe_name, &sd);
    assert!(pipe.is_some(), "CreateNamedPipeW with current-user SD should succeed");
}

#[test]
fn fail_closed_when_security_descriptor_fails_exits_without_creating_pipe() {
    let pipe_name = unique_test_pipe_name("sd-fail-closed");
    let stop_ev = Arc::new(OwnedEvent::new_manual_reset().expect("stop_ev"));
    let running = Arc::new(AtomicBool::new(true));
    let approval = Arc::new(ApprovalCenter::new());
    let bus = Arc::new(LiveActivityBus::new());
    let board = Arc::new(Mutex::new(CliActivityBoard::default()));
    let active_conns = Arc::new(AtomicUsize::new(0));

    let pipe_name_cl = pipe_name.clone();
    let ctx = ServerContext {
        stop_event: Arc::clone(&stop_ev),
        running: Arc::clone(&running),
        approval,
        live_activities: bus,
        cli_board: board,
        active_conns,
    };
    let handle = thread::spawn(move || {
        accept_loop(&pipe_name_cl, ctx, || {
            Err("simulated SDDL failure".to_owned())
        });
    });

    handle.join().expect("listener must exit immediately on SD failure");
    assert!(
        !running.load(Ordering::Acquire),
        "running flag must be cleared on fail-closed exit"
    );
    let open_res = OpenOptions::new().read(true).write(true).open(&pipe_name);
    assert!(
        open_res.is_err(),
        "named pipe must never be created when security descriptor construction fails"
    );
}

#[test]
fn overlapped_named_pipe_roundtrip_ping_and_live_activity() {
    let pipe_name = unique_test_pipe_name("roundtrip");
    let approval = Arc::new(ApprovalCenter::new());
    let bus = Arc::new(LiveActivityBus::new());
    let server = IslandBridgeServer::with_pipe_name(
        pipe_name.clone(),
        Arc::clone(&approval),
        Arc::clone(&bus),
    );
    server.start();

    let ping_resp = send_bridge_request(&pipe_name, BridgeRequest::Ping);
    assert_eq!(ping_resp, BridgeResponse::Ack);

    let activity_resp = send_bridge_request(
        &pipe_name,
        BridgeRequest::LiveActivity(CliActivityUpdate {
            id: "unit-task".into(),
            source: Some("cargo".into()),
            title: Some("Overlapped Roundtrip".into()),
            detail: Some("Running".into()),
            progress: Some(0.75),
            phase: CliActivityPhase::Running,
            kind: Some(LiveActivityKind::Build),
            linger_ms: None,
            keep: false,
            end: false,
        }),
    );
    assert_eq!(activity_resp, BridgeResponse::Ack);

    let snap = bus.snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].task_id, "cli:unit-task");
    assert_eq!(snap[0].title, "Overlapped Roundtrip");
    assert!((snap[0].progress_01 - 0.75).abs() < 1e-4);

    server.stop();
    assert!(bus.snapshot().is_empty(), "stop() must clear CLI activities");
}

#[test]
fn exact_max_payload_with_trailing_newline_is_accepted_and_bounded() {
    let (server_pipe, mut client) = make_connected_pipe_pair("exact-max");
    let io_event = OwnedEvent::new_manual_reset().expect("io_event");
    let max_bytes = 20 * 1024;
    let mut payload = vec![b'x'; max_bytes - 1];
    payload.push(b'\n');

    let payload_cl = payload.clone();
    let handle = thread::spawn(move || {
        client.write_all(&payload_cl).expect("write exact payload");
        client.flush().expect("flush");
    });

    let received = read_bounded_line_overlapped(
        server_pipe.raw(),
        &io_event,
        None,
        max_bytes,
        Duration::from_secs(3),
    )
    .expect("exact max_bytes line with trailing newline must be accepted");
    handle.join().expect("writer thread");

    assert_eq!(received.len(), max_bytes);
    assert!(
        received.capacity() <= max_bytes,
        "buffer capacity {} exceeded max_bytes {max_bytes}",
        received.capacity()
    );
    assert_eq!(received, payload);
}

#[test]
fn malicious_oversized_no_newline_stream_aborts_immediately_with_bounded_memory() {
    let (server_pipe, mut client) = make_connected_pipe_pair("oversized-unit");
    let io_event = OwnedEvent::new_manual_reset().expect("io_event");

    // Stream BRIDGE_MAX_PAYLOAD_BYTES + 256 KiB with zero '\n' bytes.
    let total_to_send = BRIDGE_MAX_PAYLOAD_BYTES + 256 * 1024;
    let handle = thread::spawn(move || {
        let block = vec![b'A'; 32 * 1024];
        let mut sent = 0usize;
        let mut saw_disconnect = false;
        while sent < total_to_send {
            let chunk = (total_to_send - sent).min(block.len());
            match client.write(&block[..chunk]) {
                Ok(0) | Err(_) => {
                    saw_disconnect = true;
                    break;
                }
                Ok(n) => sent += n,
            }
        }
        (sent, saw_disconnect)
    });

    let err = read_bounded_line_overlapped(
        server_pipe.raw(),
        &io_event,
        None,
        BRIDGE_MAX_PAYLOAD_BYTES,
        Duration::from_secs(5),
    )
    .expect_err("oversized stream without newline must fail");
    assert_eq!(err, PipeIoError::PayloadTooLarge);

    // Dropping the server handle immediately disconnects the abusive peer.
    drop(server_pipe);
    let (sent, saw_disconnect) = handle.join().expect("malicious writer thread");
    assert!(
        saw_disconnect,
        "malicious peer should observe disconnect after server aborts (sent={sent})"
    );
}

#[test]
fn server_disconnects_oversized_malicious_client_and_stays_healthy() {
    let pipe_name = unique_test_pipe_name("oversized-e2e");
    let approval = Arc::new(ApprovalCenter::new());
    let bus = Arc::new(LiveActivityBus::new());
    let server = IslandBridgeServer::with_pipe_name(pipe_name.clone(), approval, bus);
    server.start();

    let mut bad_client =
        open_client_pipe_with_retry(&pipe_name, Duration::from_secs(3)).expect("connect bad");
    let block = vec![b'Z'; 32 * 1024];
    let target = BRIDGE_MAX_PAYLOAD_BYTES + 256 * 1024;
    let mut sent = 0usize;
    let mut disconnected = false;
    while sent < target {
        let chunk = (target - sent).min(block.len());
        match bad_client.write(&block[..chunk]) {
            Ok(0) | Err(_) => {
                disconnected = true;
                break;
            }
            Ok(n) => sent += n,
        }
    }
    drop(bad_client);
    assert!(
        disconnected,
        "server must disconnect peer sending > BRIDGE_MAX_PAYLOAD_BYTES without newline"
    );

    // Subsequent valid client must still succeed cleanly.
    let ping_resp = send_bridge_request(&pipe_name, BridgeRequest::Ping);
    assert_eq!(ping_resp, BridgeResponse::Ack);

    server.stop();
}

#[test]
fn read_timeout_cancels_and_drains_overlapped_io_safely() {
    // Verify both GetOverlappedResultEx direct timeout path (stop_event = None) and
    // WaitForMultipleObjects + GetOverlappedResultEx path (stop_event = Some).
    for use_stop_event in [false, true] {
        let (server_pipe, client_hold) = make_connected_pipe_pair(if use_stop_event {
            "timeout-with-stop"
        } else {
            "timeout-direct"
        });
        let io_event = OwnedEvent::new_manual_reset().expect("io_event");
        let stop_ev = OwnedEvent::new_manual_reset().expect("stop_ev");
        let stop_raw = use_stop_event.then(|| stop_ev.raw());

        let started = Instant::now();
        let err = read_bounded_line_overlapped(
            server_pipe.raw(),
            &io_event,
            stop_raw,
            4096,
            Duration::from_millis(120),
        )
        .expect_err("silent peer must time out");
        let elapsed = started.elapsed();

        assert_eq!(err, PipeIoError::TimedOut);
        assert!(
            elapsed < Duration::from_secs(2),
            "timeout should complete promptly, elapsed={elapsed:?}"
        );

        // If the previous stack OVERLAPPED were not cancelled & drained, writing after the frame
        // returned could corrupt the stack. Exercise follow-up write + drop to confirm safety.
        let mut client_write = client_hold;
        let _ = client_write.write_all(b"late-bytes\n");
        drop(client_write);
        drop(server_pipe);
    }
}

#[test]
fn stop_event_cancels_and_drains_pending_connect_and_read() {
    // 1. Pending ConnectNamedPipe cancelled and drained by stop_event.
    let pipe_name = unique_test_pipe_name("cancel-connect");
    let sd = current_user_only_sd().expect("sd");
    let server_pipe = create_pipe_instance(&pipe_name, &sd).expect("pipe");
    let connect_ev = OwnedEvent::new_manual_reset().expect("connect_ev");
    let stop_ev = Arc::new(OwnedEvent::new_manual_reset().expect("stop_ev"));

    let stop_cl = Arc::clone(&stop_ev);
    let handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        stop_cl.signal();
    });

    let started = Instant::now();
    let outcome = connect_named_pipe_overlapped(server_pipe.raw(), &connect_ev, stop_ev.raw());
    handle.join().expect("signal thread");
    assert_eq!(outcome, ConnectOutcome::Stopped);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "ConnectNamedPipe must unblock promptly on stop_event"
    );
    drop(server_pipe);

    // 2. Pending ReadFile cancelled and drained by stop_event well before read timeout.
    let (read_pipe, _silent_client) = make_connected_pipe_pair("cancel-read");
    let io_event = OwnedEvent::new_manual_reset().expect("io_event");
    let read_stop = Arc::new(OwnedEvent::new_manual_reset().expect("read_stop"));
    let read_stop_cl = Arc::clone(&read_stop);
    let join_handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        read_stop_cl.signal();
    });

    let read_started = Instant::now();
    let err = read_bounded_line_overlapped(
        read_pipe.raw(),
        &io_event,
        Some(read_stop.raw()),
        4096,
        Duration::from_secs(10),
    )
    .expect_err("pending read must cancel on stop_event");
    join_handle.join().expect("read cancel signal thread");
    assert_eq!(err, PipeIoError::Cancelled);
    assert!(
        read_started.elapsed() < Duration::from_secs(2),
        "pending read must cancel immediately instead of waiting for 10s timeout"
    );
}
