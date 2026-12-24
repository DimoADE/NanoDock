//! Real Windows Named Pipe loopback integration tests for `nanosearch-svc`.

use std::io;
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use shell_search::ipc::{
    IpcClient, IpcVolumeInfo, PackedMftRecord, PackedUsnRecord, ServerFrame,
};
use shell_search::usn::types::{Fid, VolumeFsKind, file_attr, reason};
use windows::Win32::Foundation::ERROR_PIPE_BUSY;

use crate::pipe_server::{
    ConnectionLimiter, ERROR_SUBSCRIPTION_LIMIT_CODE, MAX_USN_SUBSCRIPTIONS_PER_CLIENT, PipeServer,
    is_pipe_busy_error, next_busy_backoff_ms,
};
use crate::security::{MAX_PIPE_INSTANCES, PipeSecurityDescriptor};
use crate::service_loop::decode_drive_mask;
use crate::volume_actor::{
    LiveVolumeSource, MftStreamSummary, MockVolumeSource, ServiceVolumeSource, UsnPollOutcome,
};
use crate::volume_whitelist::{
    LocalVolumeWhitelist, enumerate_local_fixed_ntfs_volumes, validate_strict_volume_guid,
};

static TEST_PIPE_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_pipe(tag: &str) -> String {
    let seq = TEST_PIPE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\NanoDock.SvcTest.{tag}.{}.{seq}", std::process::id())
}

fn spawn_test_server(
    pipe_name: &str,
    source: Arc<MockVolumeSource>,
) -> (Arc<PipeServer>, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let server = Arc::new(
        PipeServer::new(pipe_name, source, Arc::clone(&stop)).expect("create PipeServer"),
    );
    let srv_thread = Arc::clone(&server);
    let join_handle = thread::spawn(move || {
        srv_thread.run().expect("PipeServer::run exited cleanly");
    });
    // Give the server thread a brief moment to enter CreateNamedPipeW/ConnectNamedPipe.
    thread::sleep(Duration::from_millis(20));
    (server, stop, join_handle)
}

fn sample_fixed_volume() -> IpcVolumeInfo {
    IpcVolumeInfo {
        mount_point: "C:\\".into(),
        volume_guid: r"\\?\Volume{11111111-1111-1111-1111-111111111111}\".into(),
        label: "Windows".into(),
        fs_kind: VolumeFsKind::Ntfs,
        is_removable: false,
        usn_journal_id: 1001,
        lowest_valid_usn: 0,
        next_usn: 500,
    }
}

fn sample_removable_volume() -> IpcVolumeInfo {
    IpcVolumeInfo {
        mount_point: "E:\\".into(),
        volume_guid: r"\\?\Volume{22222222-2222-2222-2222-222222222222}\".into(),
        label: "USB-NTFS".into(),
        fs_kind: VolumeFsKind::Ntfs,
        is_removable: true,
        usn_journal_id: 2002,
        lowest_valid_usn: 128,
        next_usn: 1024,
    }
}

#[test]
fn sddl_security_descriptor_builds_and_rejects_malformed() {
    let sd = PipeSecurityDescriptor::default_pipe_acl().expect("parse frozen PIPE_SDDL");
    assert!(sd.byte_len() > 0);
    let sa = sd.as_security_attributes();
    assert_eq!(sa.nLength as usize, size_of::<windows::Win32::Security::SECURITY_ATTRIBUTES>());
    assert!(!sa.lpSecurityDescriptor.is_null());
    assert!(!sa.bInheritHandle.as_bool());

    let bad = PipeSecurityDescriptor::from_sddl("NOT_A_VALID_SDDL");
    assert!(bad.is_err());
}

#[test]
fn loopback_handshake_list_volumes_and_mft_chunk_streaming() {
    let pipe = unique_pipe("mft");
    let source = Arc::new(MockVolumeSource::new());
    let fixed = sample_fixed_volume();
    let removable = sample_removable_volume();
    source.add_volume(fixed.clone());
    source.add_volume(removable.clone());
    source.set_mft_chunks(
        &fixed.volume_guid,
        vec![
            vec![
                PackedMftRecord {
                    fid: Fid::from_ntfs(5),
                    parent_fid: Fid::from_ntfs(5),
                    usn: 100,
                    file_attributes: file_attr::DIRECTORY,
                    name: "Projects".into(),
                },
                PackedMftRecord {
                    fid: Fid::from_ntfs(10),
                    parent_fid: Fid::from_ntfs(5),
                    usn: 200,
                    file_attributes: 0,
                    name: "报告2026.docx".into(),
                },
            ],
            vec![PackedMftRecord {
                fid: Fid::from_ntfs(11),
                parent_fid: Fid::from_ntfs(5),
                usn: 300,
                file_attributes: 0,
                name: "Cargo.toml".into(),
            }],
        ],
        MftStreamSummary {
            journal_id: 1001,
            next_usn: 777,
        },
    );

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));

    let mut client = IpcClient::connect(&pipe, 2_000).expect("connect client");
    let pid = client.handshake().expect("handshake");
    assert_eq!(pid, std::process::id());

    let fixed_only = client.list_volumes(false).expect("list fixed volumes");
    assert_eq!(fixed_only.len(), 1);
    assert_eq!(fixed_only[0].mount_point, "C:\\");

    let all_vols = client.list_volumes(true).expect("list all volumes");
    assert_eq!(all_vols.len(), 2);

    let mut chunk_count = 0usize;
    let mut records = Vec::new();
    let (jid, next_usn) = client
        .request_mft(&fixed.volume_guid, |chunk| {
            chunk_count += 1;
            records.extend(chunk);
        })
        .expect("request_mft");
    assert_eq!(chunk_count, 2);
    assert_eq!(jid, 1001);
    assert_eq!(next_usn, 777);
    assert_eq!(records.len(), 3);
    assert_eq!(records[1].name, "报告2026.docx");

    drop(client);
    server.request_stop();
    join_handle.join().expect("server thread");
}

#[test]
fn loopback_usn_incremental_batches_and_journal_invalidation() {
    let pipe = unique_pipe("usn");
    let source = Arc::new(MockVolumeSource::new());
    let fixed = sample_fixed_volume();
    source.add_volume(fixed.clone());

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));
    let mut client = IpcClient::connect(&pipe, 2_000).expect("connect client");
    client.handshake().expect("handshake");

    client
        .subscribe_usn(&fixed.volume_guid, fixed.usn_journal_id, fixed.next_usn)
        .expect("subscribe_usn");

    source.push_usn_event(
        &fixed.volume_guid,
        UsnPollOutcome::Batch {
            next_usn: 600,
            records: vec![PackedUsnRecord {
                fid: Fid::from_ntfs(42),
                parent_fid: Fid::from_ntfs(5),
                usn: 600,
                timestamp_100ns: 133_500_000_000_000_000,
                reason: reason::FILE_CREATE | reason::CLOSE,
                file_attributes: 0,
                name: "notes.md".into(),
            }],
        },
    );
    source.push_usn_event(
        &fixed.volume_guid,
        UsnPollOutcome::JournalInvalidated {
            reason: "usn_wrapped_past_lowest_valid".into(),
        },
    );

    match client.recv_timeout(2_000).expect("receive UsnBatch") {
        ServerFrame::UsnBatch {
            volume_guid,
            next_usn,
            records,
        } => {
            assert_eq!(volume_guid, fixed.volume_guid);
            assert_eq!(next_usn, 600);
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].name, "notes.md");
        }
        other => panic!("expected UsnBatch, got {other:?}"),
    }

    match client.recv_timeout(2_000).expect("receive JournalInvalidated") {
        ServerFrame::JournalInvalidated {
            volume_guid,
            reason,
        } => {
            assert_eq!(volume_guid, fixed.volume_guid);
            assert_eq!(reason, "usn_wrapped_past_lowest_valid");
        }
        other => panic!("expected JournalInvalidated, got {other:?}"),
    }

    drop(client);
    server.request_stop();
    join_handle.join().expect("server thread");
}

#[test]
fn loopback_disconnect_reconnect_and_concurrent_clients() {
    let pipe = unique_pipe("reconnect");
    let source = Arc::new(MockVolumeSource::new());
    source.add_volume(sample_fixed_volume());

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));

    // First client connects, queries, and disconnects.
    {
        let mut c1 = IpcClient::connect(&pipe, 2_000).expect("connect c1");
        assert_eq!(c1.handshake().expect("c1 handshake"), std::process::id());
        assert_eq!(c1.list_volumes(false).expect("c1 list").len(), 1);
    }

    // Two new clients connect simultaneously after c1 disconnected.
    let mut c2 = IpcClient::connect(&pipe, 2_000).expect("connect c2");
    let mut c3 = IpcClient::connect(&pipe, 2_000).expect("connect c3");
    assert_eq!(c2.handshake().expect("c2 handshake"), std::process::id());
    assert_eq!(c3.handshake().expect("c3 handshake"), std::process::id());
    assert_eq!(c2.list_volumes(false).expect("c2 list").len(), 1);
    assert_eq!(c3.list_volumes(false).expect("c3 list").len(), 1);

    drop(c2);
    drop(c3);
    server.request_stop();
    join_handle.join().expect("server thread");
}

#[test]
fn loopback_volume_hot_unplug_broadcast_and_fast_shutdown() {
    let pipe = unique_pipe("unplug");
    let source = Arc::new(MockVolumeSource::new());
    let usb = sample_removable_volume();
    source.add_volume(usb.clone());

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));

    let mut c1 = IpcClient::connect(&pipe, 2_000).expect("connect c1");
    let mut c2 = IpcClient::connect(&pipe, 2_000).expect("connect c2");
    c1.handshake().expect("c1 handshake");
    c2.handshake().expect("c2 handshake");

    c1.subscribe_usn(&usb.volume_guid, usb.usn_journal_id, usb.next_usn)
        .expect("c1 sub");
    c2.subscribe_usn(&usb.volume_guid, usb.usn_journal_id, usb.next_usn)
        .expect("c2 sub");

    // Wait briefly so both subscriptions are registered on the server.
    thread::sleep(Duration::from_millis(40));

    // Simulate SERVICE_CONTROL_DEVICEEVENT (DBT_DEVICEQUERYREMOVE) for the USB volume.
    server.notify_volume_removed(&usb.volume_guid);

    assert!(
        source
            .cancelled_volumes()
            .iter()
            .any(|g| g.eq_ignore_ascii_case(&usb.volume_guid)),
        "expected source.cancel_volume to be called"
    );

    match c1.recv_timeout(2_000).expect("c1 VolumeRemoved") {
        ServerFrame::VolumeRemoved { volume_guid } => assert_eq!(volume_guid, usb.volume_guid),
        other => panic!("c1 expected VolumeRemoved, got {other:?}"),
    }
    match c2.recv_timeout(2_000).expect("c2 VolumeRemoved") {
        ServerFrame::VolumeRemoved { volume_guid } => assert_eq!(volume_guid, usb.volume_guid),
        other => panic!("c2 expected VolumeRemoved, got {other:?}"),
    }

    // Verify stop signal shuts down cleanly within 200ms even while clients are still connected.
    let t0 = Instant::now();
    server.request_stop();
    join_handle.join().expect("server thread");
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(200),
        "expected fast shutdown < 200ms, took {elapsed:?}"
    );
    drop(c1);
    drop(c2);
}

#[test]
fn loopback_usn_poll_volume_removed_and_unsubscribe() {
    let pipe = unique_pipe("usn_vol_rem");
    let source = Arc::new(MockVolumeSource::new());
    let usb = sample_removable_volume();
    source.add_volume(usb.clone());

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));
    let mut client = IpcClient::connect(&pipe, 2_000).expect("connect client");
    client.handshake().expect("handshake");

    client
        .subscribe_usn(&usb.volume_guid, usb.usn_journal_id, usb.next_usn)
        .expect("subscribe");
    source.push_usn_event(&usb.volume_guid, UsnPollOutcome::VolumeRemoved);

    match client.recv_timeout(2_000).expect("receive VolumeRemoved") {
        ServerFrame::VolumeRemoved { volume_guid } => assert_eq!(volume_guid, usb.volume_guid),
        other => panic!("expected VolumeRemoved, got {other:?}"),
    }

    // Re-subscribe and cleanly unsubscribe; verify no spurious frames arrive.
    client
        .subscribe_usn(&usb.volume_guid, usb.usn_journal_id, usb.next_usn)
        .expect("re-subscribe");
    client.unsubscribe(&usb.volume_guid).expect("unsubscribe");
    let err = client.recv_timeout(60).expect_err("expected idle timeout");
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);

    drop(client);
    server.request_stop();
    join_handle.join().expect("server thread");
}

#[test]
fn decode_drive_mask_handles_single_and_multiple_letters() {
    assert_eq!(decode_drive_mask(0), Vec::<char>::new());
    assert_eq!(decode_drive_mask(1 << 2), vec!['C']);
    assert_eq!(decode_drive_mask((1 << 2) | (1 << 4) | (1 << 25)), vec!['C', 'E', 'Z']);
}

#[test]
fn volume_whitelist_rejects_unc_device_traversal_and_malformed_guid() {
    let whitelist = LocalVolumeWhitelist::from_entries([
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\",
        r"\\?\Volume{abcdef01-2345-6789-abcd-ef0123456789}",
        // Malformed entries passed to from_entries must be ignored.
        r"\\attacker\share\x",
        r"\\.\PhysicalDrive0",
    ]);

    // Whitelisted volumes match with/without trailing backslash and regardless of hex case.
    assert_eq!(
        whitelist
            .authorize_volume(r"\\?\Volume{11111111-1111-1111-1111-111111111111}\")
            .expect("exact match with trailing slash"),
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}"
    );
    assert_eq!(
        whitelist
            .authorize_volume(r"\\?\Volume{11111111-1111-1111-1111-111111111111}")
            .expect("exact match without trailing slash"),
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}"
    );
    assert_eq!(
        whitelist
            .authorize_volume(r"\\?\Volume{ABCDEF01-2345-6789-ABCD-EF0123456789}\")
            .expect("case-insensitive hex match"),
        r"\\?\Volume{ABCDEF01-2345-6789-ABCD-EF0123456789}"
    );

    let malformed_inputs = [
        "",
        "..",
        r"C:\",
        r"\\.\C:",
        r"\\attacker\share\x",
        r"\\.\PhysicalDrive0",
        r"\\?\PhysicalDrive0",
        r"\\?\UNC\attacker\share\x",
        r"\\?\GLOBALROOT\Device\Harddisk0\DR0",
        r"\\?\Volume{1234-5678}",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\subpath",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\..\other",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\\",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}/",
        r"\\?\Volume{gggggggg-1111-1111-1111-111111111111}",
        r" \\?\Volume{11111111-1111-1111-1111-111111111111}",
    ];
    for bad in malformed_inputs {
        let Err(err) = whitelist.authorize_volume(bad) else {
            panic!("whitelist must reject malformed input: {bad:?}");
        };
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "input: {bad:?}");
    }

    // Valid GUID format that is NOT in the whitelist must be rejected with PermissionDenied.
    let Err(unlisted_err) =
        whitelist.authorize_volume(r"\\?\Volume{99999999-9999-9999-9999-999999999999}\")
    else {
        panic!("whitelist must reject unwhitelisted GUID");
    };
    assert_eq!(unlisted_err.kind(), io::ErrorKind::PermissionDenied);
}

#[test]
fn live_local_fixed_volume_whitelist_enumerates_real_windows_volumes() {
    let fixed_volumes =
        enumerate_local_fixed_ntfs_volumes().expect("enumerate local fixed NTFS/ReFS volumes");
    assert!(
        !fixed_volumes.is_empty(),
        "expected at least one local fixed NTFS/ReFS volume on Windows"
    );
    for vol in &fixed_volumes {
        assert!(
            validate_strict_volume_guid(vol).is_ok(),
            "enumerated whitelist entry must satisfy strict GUID format: {vol}"
        );
    }

    let live = LiveVolumeSource::new();
    let sample = fixed_volumes.iter().next().expect("at least one volume");
    assert!(live.authorize_volume(sample).is_ok());
    assert!(live.authorize_volume(&format!(r"{sample}\")).is_ok());

    let Err(unc_err) = live.authorize_volume(r"\\attacker\share\x") else {
        panic!("LiveVolumeSource must reject UNC paths");
    };
    assert_eq!(unc_err.kind(), io::ErrorKind::InvalidInput);

    let Err(dev_err) = live.authorize_volume(r"\\.\PhysicalDrive0") else {
        panic!("LiveVolumeSource must reject PhysicalDrive0");
    };
    assert_eq!(dev_err.kind(), io::ErrorKind::InvalidInput);

    let Err(unlisted_err) =
        live.authorize_volume(r"\\?\Volume{00000000-0000-0000-0000-000000000000}")
    else {
        panic!("LiveVolumeSource must reject unwhitelisted GUID");
    };
    assert_eq!(unlisted_err.kind(), io::ErrorKind::PermissionDenied);
}

#[test]
fn loopback_rejects_unsafe_and_unwhitelisted_volume_requests() {
    let pipe = unique_pipe("sec_reject");
    let source = Arc::new(MockVolumeSource::new());
    source.add_volume(sample_fixed_volume());

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));
    let mut client = IpcClient::connect(&pipe, 2_000).expect("connect client");
    client.handshake().expect("handshake");

    let invalid_targets = [
        r"\\attacker\share\x",
        r"\\.\PhysicalDrive0",
        "..",
        r"\\?\Volume{1234-5678}",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\subpath",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\..\other",
    ];
    for target in invalid_targets {
        let mft_err = client.request_mft(target, |_| {});
        assert!(
            mft_err.is_err(),
            "EnumMft must reject unsafe target: {target:?}"
        );

        client
            .subscribe_usn(target, 1001, 0)
            .expect("send unsafe SubscribeUsn");
        match client
            .recv_timeout(2_000)
            .expect("receive error for unsafe SubscribeUsn")
        {
            ServerFrame::Error { code, .. } => assert_eq!(code, 87),
            other => panic!("expected ServerFrame::Error(87) for {target:?}, got {other:?}"),
        }
    }

    // Valid GUID format not present in the server whitelist must return access denied (5).
    let unwhitelisted = r"\\?\Volume{99999999-9999-9999-9999-999999999999}\";
    assert!(client.request_mft(unwhitelisted, |_| {}).is_err());

    client
        .subscribe_usn(unwhitelisted, 9999, 0)
        .expect("send unwhitelisted SubscribeUsn");
    match client
        .recv_timeout(2_000)
        .expect("receive error for unwhitelisted SubscribeUsn")
    {
        ServerFrame::Error { code, .. } => assert_eq!(code, 5),
        other => panic!("expected ServerFrame::Error(5), got {other:?}"),
    }

    // Connection and server remain healthy after rejecting malicious requests.
    assert_eq!(client.list_volumes(false).expect("list after rejects").len(), 1);

    drop(client);
    server.request_stop();
    join_handle.join().expect("server thread");
}

#[test]
fn connection_limiter_bounds_concurrency_and_wakes_on_release_or_stop() {
    let limiter = ConnectionLimiter::new(2);
    let stop = Arc::new(AtomicBool::new(false));

    let p1 = limiter.acquire(&stop).expect("permit 1");
    let p2 = limiter.acquire(&stop).expect("permit 2");
    assert_eq!(limiter.active_count(), 2);

    // 3rd permit blocks until one is released.
    let lim_wait = Arc::clone(&limiter);
    let stop_wait = Arc::clone(&stop);
    let waiter = thread::spawn(move || {
        let p3 = lim_wait.acquire(&stop_wait).expect("permit 3 after release");
        assert!(lim_wait.active_count() <= 2);
        drop(p3);
    });
    thread::sleep(Duration::from_millis(30));
    drop(p1);
    waiter.join().expect("waiter acquired permit after release");

    // Stopping wakes a blocked waiter immediately with None.
    let p_fill = limiter.acquire(&stop).expect("refill permit");
    let lim_stop = Arc::clone(&limiter);
    let stop_flag = Arc::clone(&stop);
    let stop_waiter = thread::spawn(move || lim_stop.acquire(&stop_flag).is_none());
    thread::sleep(Duration::from_millis(20));
    stop.store(true, Ordering::Release);
    limiter.notify_all();
    assert!(stop_waiter.join().expect("stop waiter"));
    drop(p_fill);
    drop(p2);
    assert_eq!(limiter.active_count(), 0);

    // Verify ERROR_PIPE_BUSY detection (both Win32 raw code and HRESULT) and capped backoff.
    assert!(is_pipe_busy_error(&io::Error::from_raw_os_error(
        ERROR_PIPE_BUSY.0 as i32
    )));
    assert!(is_pipe_busy_error(&io::Error::from_raw_os_error(
        ERROR_PIPE_BUSY.to_hresult().0
    )));
    assert!(!is_pipe_busy_error(&io::Error::new(
        io::ErrorKind::PermissionDenied,
        "other"
    )));
    assert_eq!(next_busy_backoff_ms(5), 10);
    assert_eq!(next_busy_backoff_ms(20), 40);
    assert_eq!(next_busy_backoff_ms(40), 50);
    assert_eq!(next_busy_backoff_ms(50), 50);
}

#[test]
fn loopback_high_concurrency_17_plus_clients_survives_and_recovers() {
    let pipe = unique_pipe("conc17");
    let source = Arc::new(MockVolumeSource::new());
    source.add_volume(sample_fixed_volume());

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));

    // Occupy all MAX_PIPE_INSTANCES (16) concurrent slots simultaneously.
    let mut held_clients = Vec::with_capacity(MAX_PIPE_INSTANCES as usize);
    for _ in 0..MAX_PIPE_INSTANCES {
        let mut client = IpcClient::connect(&pipe, 3_000).expect("connect initial client");
        assert_eq!(
            client.handshake().expect("initial handshake"),
            std::process::id()
        );
        held_clients.push(client);
    }

    // With all 16 slots busy, a short-timeout 17th connection times out cleanly while server stays up.
    let busy_err = IpcClient::connect(&pipe, 100)
        .err()
        .expect("17th client with short timeout should time out while 16 slots are held");
    assert_eq!(busy_err.kind(), io::ErrorKind::TimedOut);

    // Existing connected clients remain responsive.
    assert_eq!(
        held_clients[0]
            .list_volumes(false)
            .expect("held client still healthy")
            .len(),
        1
    );

    // Queue 4 additional concurrent clients (#17..=#20) waiting for slots to open.
    let mut queued_handles = Vec::new();
    for _ in 0..4 {
        let pipe_clone = pipe.clone();
        queued_handles.push(thread::spawn(move || {
            let mut client = IpcClient::connect(&pipe_clone, 5_000).expect("queued client connect");
            assert_eq!(
                client.handshake().expect("queued handshake"),
                std::process::id()
            );
            assert_eq!(client.list_volumes(false).expect("queued list").len(), 1);
        }));
    }

    thread::sleep(Duration::from_millis(50));
    for _ in 0..4 {
        drop(held_clients.pop());
    }

    for h in queued_handles {
        h.join().expect("queued client succeeded after slot release");
    }

    drop(held_clients);
    server.request_stop();
    join_handle.join().expect("server thread exited cleanly");
}

#[test]
fn loopback_pipe_busy_kernel_error_recovery() {
    let pipe = unique_pipe("pipe_busy");
    let source = Arc::new(MockVolumeSource::new());
    source.add_volume(sample_fixed_volume());

    let stop = Arc::new(AtomicBool::new(false));
    let server = Arc::new(
        PipeServer::new(
            &pipe,
            Arc::clone(&source) as Arc<dyn ServiceVolumeSource>,
            Arc::clone(&stop),
        )
            .expect("create PipeServer")
            .with_max_concurrent_sessions(MAX_PIPE_INSTANCES as usize + 4),
    );
    let srv_thread = Arc::clone(&server);
    let join_handle = thread::spawn(move || {
        srv_thread
            .run()
            .expect("PipeServer::run must recover from ERROR_PIPE_BUSY without crashing");
    });
    thread::sleep(Duration::from_millis(20));

    // Fill all 16 kernel instances so the 17th CreateNamedPipeW hits real Win32 ERROR_PIPE_BUSY.
    let mut held_clients = Vec::with_capacity(MAX_PIPE_INSTANCES as usize);
    for _ in 0..MAX_PIPE_INSTANCES {
        let mut client = IpcClient::connect(&pipe, 3_000).expect("connect client");
        assert_eq!(client.handshake().expect("handshake"), std::process::id());
        held_clients.push(client);
    }

    // Allow the accept loop to observe ERROR_PIPE_BUSY and back off safely.
    thread::sleep(Duration::from_millis(80));

    // Release 2 instances and verify clients #17 and #18 connect and operate normally.
    drop(held_clients.pop());
    drop(held_clients.pop());

    for _ in 0..2 {
        let mut extra = IpcClient::connect(&pipe, 3_000).expect("connect recovered client");
        assert_eq!(
            extra.handshake().expect("recovered handshake"),
            std::process::id()
        );
        assert_eq!(extra.list_volumes(false).expect("recovered list").len(), 1);
    }

    drop(held_clients);
    server.request_stop();
    join_handle.join().expect("server thread exited cleanly");
}

#[test]
fn loopback_subscribe_usn_deduplicates_and_enforces_limit_32() {
    let pipe = unique_pipe("sub_limit");
    let source = Arc::new(MockVolumeSource::new());

    let mut guids = Vec::with_capacity(MAX_USN_SUBSCRIPTIONS_PER_CLIENT + 1);
    for idx in 1..=(MAX_USN_SUBSCRIPTIONS_PER_CLIENT + 1) {
        let guid = format!(r"\\?\Volume{{00000000-0000-0000-abcd-{idx:012x}}}\");
        source.add_volume(IpcVolumeInfo {
            mount_point: format!("V{idx}:\\"),
            volume_guid: guid.clone(),
            label: format!("Vol{idx}"),
            fs_kind: VolumeFsKind::Ntfs,
            is_removable: false,
            usn_journal_id: 1000 + idx as u64,
            lowest_valid_usn: 0,
            next_usn: 100,
        });
        guids.push(guid);
    }

    let (server, _stop, join_handle) = spawn_test_server(&pipe, Arc::clone(&source));
    let mut client = IpcClient::connect(&pipe, 2_000).expect("connect client");
    client.handshake().expect("handshake");

    // Subscribe to 32 distinct whitelisted volumes (fills quota to 32/32).
    for (i, guid) in guids
        .iter()
        .take(MAX_USN_SUBSCRIPTIONS_PER_CLIENT)
        .enumerate()
    {
        client
            .subscribe_usn(guid, 1001 + i as u64, 100)
            .expect("subscribe within limit");
    }

    // Duplicate subscriptions to volume #1 (same string, without trailing slash, uppercase hex)
    // must deduplicate in place without consuming extra quota even at 32/32.
    let v1_with_slash = &guids[0];
    let v1_no_slash = v1_with_slash.trim_end_matches('\\');
    let v1_upper_hex = r"\\?\Volume{00000000-0000-0000-ABCD-000000000001}\";
    client
        .subscribe_usn(v1_with_slash, 1001, 110)
        .expect("resubscribe exact");
    client
        .subscribe_usn(v1_no_slash, 1001, 120)
        .expect("resubscribe without trailing slash");
    client
        .subscribe_usn(v1_upper_hex, 1001, 130)
        .expect("resubscribe uppercase hex");

    // Synchronous round-trip barrier: ensures the server has processed all 32 unique + 3
    // duplicate SubscribeUsn frames without emitting any ServerFrame::Error beforehand.
    assert_eq!(
        client
            .list_volumes(false)
            .expect("list_volumes barrier after 32 unique + 3 duplicate subscribes")
            .len(),
        MAX_USN_SUBSCRIPTIONS_PER_CLIENT + 1
    );

    // Push one event to volume #1 to confirm the deduplicated subscription is active.
    source.push_usn_event(
        v1_with_slash,
        UsnPollOutcome::Batch {
            next_usn: 140,
            records: vec![PackedUsnRecord {
                fid: Fid::from_ntfs(7),
                parent_fid: Fid::from_ntfs(5),
                usn: 140,
                timestamp_100ns: 133_500_000_000_000_000,
                reason: reason::FILE_CREATE | reason::CLOSE,
                file_attributes: 0,
                name: "dedup.txt".into(),
            }],
        },
    );
    match client.recv_timeout(2_000).expect("receive UsnBatch for v1") {
        ServerFrame::UsnBatch {
            next_usn, records, ..
        } => {
            assert_eq!(next_usn, 140);
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].name, "dedup.txt");
        }
        other => panic!("expected UsnBatch for deduplicated v1, got {other:?}"),
    }

    // 33rd distinct volume must be rejected with controlled quota error (1816).
    let v33 = &guids[MAX_USN_SUBSCRIPTIONS_PER_CLIENT];
    client
        .subscribe_usn(v33, 2000, 100)
        .expect("send 33rd subscribe");
    match client.recv_timeout(2_000).expect("receive quota error") {
        ServerFrame::Error { code, message } => {
            assert_eq!(code, ERROR_SUBSCRIPTION_LIMIT_CODE);
            assert!(
                message.contains("32"),
                "expected limit 32 in error message, got: {message}"
            );
        }
        other => panic!("expected ServerFrame::Error for 33rd subscription, got {other:?}"),
    }

    // Unsubscribing one volume frees a slot so the 33rd volume can now subscribe cleanly.
    client
        .unsubscribe(&guids[MAX_USN_SUBSCRIPTIONS_PER_CLIENT - 1])
        .expect("unsubscribe vol 32");
    client
        .subscribe_usn(v33, 2000, 100)
        .expect("subscribe vol 33 after freeing slot");

    source.push_usn_event(
        v33,
        UsnPollOutcome::Batch {
            next_usn: 200,
            records: vec![PackedUsnRecord {
                fid: Fid::from_ntfs(99),
                parent_fid: Fid::from_ntfs(5),
                usn: 200,
                timestamp_100ns: 133_500_000_000_000_000,
                reason: reason::FILE_CREATE | reason::CLOSE,
                file_attributes: 0,
                name: "recovered.txt".into(),
            }],
        },
    );
    match client
        .recv_timeout(2_000)
        .expect("receive UsnBatch for vol 33")
    {
        ServerFrame::UsnBatch {
            volume_guid,
            next_usn,
            records,
        } => {
            assert_eq!(volume_guid, *v33);
            assert_eq!(next_usn, 200);
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].name, "recovered.txt");
        }
        other => panic!("expected UsnBatch for vol 33, got {other:?}"),
    }

    drop(client);
    server.request_stop();
    join_handle.join().expect("server thread");
}
