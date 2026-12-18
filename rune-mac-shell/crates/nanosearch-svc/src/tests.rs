//! Real Windows Named Pipe loopback integration tests for `nanosearch-svc`.

use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use shell_search::ipc::{
    IpcClient, IpcVolumeInfo, PackedMftRecord, PackedUsnRecord, ServerFrame,
};
use shell_search::usn::types::{Fid, VolumeFsKind, file_attr, reason};

use crate::pipe_server::PipeServer;
use crate::security::PipeSecurityDescriptor;
use crate::service_loop::decode_drive_mask;
use crate::volume_actor::{MftStreamSummary, MockVolumeSource, UsnPollOutcome};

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
