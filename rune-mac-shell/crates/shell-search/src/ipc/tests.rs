//! Unit and loopback tests for `shell_search::ipc` protocol, `IpcClient`, and `service_ctl`.

use std::io::{self, Cursor};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::core::PCWSTR;

use super::client::IpcClient;
use super::protocol::{
    ClientFrame, IpcVolumeInfo, MAX_FRAME_BYTES, PIPE_NAME, PIPE_SDDL, PROTOCOL_VERSION,
    PackedMftRecord, PackedUsnRecord, SERVICE_NAME, ServerFrame, decode_client_body,
    decode_server_body, encode_client_frame, encode_server_frame, read_client_frame,
    read_server_frame, write_client_frame, write_server_frame,
};
use super::service_ctl::{
    ServiceStatus, install_service_elevated, map_shell_execute_error, query_named_service_status,
    query_service_status,
};
use crate::usn::types::{Fid, VolumeFsKind, file_attr, reason};

static PIPE_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_test_pipe(label: &str) -> String {
    let seq = PIPE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\NanoDock.Test.{label}.{}.{seq}", std::process::id())
}

struct SyncPipeServer(HANDLE);

unsafe impl Send for SyncPipeServer {}

impl SyncPipeServer {
    fn create(pipe_name: &str) -> io::Result<Self> {
        let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                4,
                64 * 1024,
                64 * 1024,
                1000,
                None,
            )
        };
        if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    fn accept(&self) -> io::Result<()> {
        let res = unsafe { ConnectNamedPipe(self.0, None) };
        match res {
            Ok(()) => Ok(()),
            Err(err) => {
                // ERROR_PIPE_CONNECTED (535) means client connected before ConnectNamedPipe.
                if err.code().0 as u32 & 0xFFFF == 535 {
                    Ok(())
                } else {
                    Err(io::Error::from_raw_os_error(err.code().0))
                }
            }
        }
    }

    fn read_frame(&self) -> io::Result<ClientFrame> {
        let mut len_buf = [0u8; 4];
        self.read_exact(&mut len_buf)?;
        let len = u32::from_le_bytes(len_buf) as usize;
        let mut body = vec![0u8; len];
        self.read_exact(&mut body)?;
        decode_client_body(&body)
    }

    fn write_frame(&self, frame: &ServerFrame) -> io::Result<()> {
        let raw = encode_server_frame(frame)?;
        let mut slice = raw.as_slice();
        while !slice.is_empty() {
            let mut written = 0u32;
            unsafe { WriteFile(self.0, Some(slice), Some(&mut written), None) }
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            slice = &slice[written as usize..];
        }
        Ok(())
    }

    fn read_exact(&self, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let mut read = 0u32;
            unsafe { ReadFile(self.0, Some(buf), Some(&mut read), None) }
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            if read == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
            }
            buf = &mut buf[read as usize..];
        }
        Ok(())
    }
}

impl Drop for SyncPipeServer {
    fn drop(&mut self) {
        unsafe {
            let _ = DisconnectNamedPipe(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[test]
fn protocol_constants_match_frozen_contract() {
    assert_eq!(PIPE_NAME, r"\\.\pipe\NanoDock.NanoSearch.v1");
    assert_eq!(SERVICE_NAME, "NanoSearchService");
    assert_eq!(PIPE_SDDL, "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)");
    assert_eq!(PROTOCOL_VERSION, 2);
    assert_eq!(MAX_FRAME_BYTES, 16 * 1024 * 1024);
}

#[test]
fn client_and_server_frames_roundtrip() {
    let client_frames = [
        ClientFrame::Hello {
            version: PROTOCOL_VERSION,
        },
        ClientFrame::ListVolumes {
            include_removable: true,
        },
        ClientFrame::EnumMft {
            volume_guid: r"\\?\Volume{1111-2222}\".into(),
        },
        ClientFrame::SubscribeUsn {
            volume_guid: r"\\?\Volume{1111-2222}\".into(),
            journal_id: 0xABCD_1234,
            start_usn: 42_000,
        },
        ClientFrame::Unsubscribe {
            volume_guid: r"\\?\Volume{1111-2222}\".into(),
        },
    ];
    for frame in &client_frames {
        let mut wire = Vec::new();
        write_client_frame(&mut wire, frame).expect("write client frame");
        let decoded = read_client_frame(&mut Cursor::new(&wire)).expect("read client frame");
        assert_eq!(&decoded, frame);
    }

    let server_frames = [
        ServerFrame::HelloAck {
            version: PROTOCOL_VERSION,
            service_pid: 4242,
        },
        ServerFrame::VolumeList(vec![IpcVolumeInfo {
            mount_point: "C:\\".into(),
            volume_guid: r"\\?\Volume{aaaa}\".into(),
            label: "System".into(),
            fs_kind: VolumeFsKind::Ntfs,
            is_removable: false,
            usn_journal_id: 99,
            lowest_valid_usn: 100,
            next_usn: 200,
        }]),
        ServerFrame::MftChunk {
            volume_guid: r"\\?\Volume{aaaa}\".into(),
            records: vec![PackedMftRecord {
                fid: Fid::from_ntfs(5),
                parent_fid: Fid::from_ntfs(5),
                usn: 128,
                file_attributes: file_attr::DIRECTORY,
                name: "项目计划.docx".into(),
            }],
        },
        ServerFrame::MftDone {
            volume_guid: r"\\?\Volume{aaaa}\".into(),
            journal_id: 99,
            next_usn: 256,
        },
        ServerFrame::UsnBatch {
            volume_guid: r"\\?\Volume{aaaa}\".into(),
            next_usn: 512,
            records: vec![PackedUsnRecord {
                fid: Fid::from_ntfs(77),
                parent_fid: Fid::from_ntfs(5),
                usn: 512,
                timestamp_100ns: 133_500_000_000_000_000,
                reason: reason::FILE_CREATE | reason::CLOSE,
                file_attributes: 0,
                name: "readme.md".into(),
            }],
        },
        ServerFrame::JournalInvalidated {
            volume_guid: r"\\?\Volume{aaaa}\".into(),
            reason: "wrapped".into(),
        },
        ServerFrame::VolumeRemoved {
            volume_guid: r"\\?\Volume{aaaa}\".into(),
        },
        ServerFrame::Error {
            code: 5,
            message: "denied".into(),
        },
    ];
    for frame in &server_frames {
        let mut wire = Vec::new();
        write_server_frame(&mut wire, frame).expect("write server frame");
        let decoded = read_server_frame(&mut Cursor::new(&wire)).expect("read server frame");
        assert_eq!(&decoded, frame);
    }

    // Sanity check raw body decoder rejects unknown opcodes.
    assert!(decode_client_body(&[0x77]).is_err());
    assert!(decode_server_body(&[0x77]).is_err());
    let _ = encode_client_frame(&ClientFrame::Hello { version: 1 }).expect("encode");
}

#[test]
fn query_service_status_handles_missing_and_known_services() {
    assert_eq!(
        query_named_service_status("NanoSearch_DefinitelyMissing_TestSvc_94721"),
        ServiceStatus::NotInstalled
    );
    // Probing the real service name must never panic regardless of installation state.
    let status = query_service_status();
    assert!(matches!(
        status,
        ServiceStatus::NotInstalled
            | ServiceStatus::Stopped
            | ServiceStatus::Running
            | ServiceStatus::AccessDenied
    ));
}

#[test]
fn install_service_rejects_missing_executable_and_error_mapping() {
    let err = install_service_elevated(Path::new(r"Z:\nonexistent\nanosearch-svc.exe"))
        .expect_err("missing exe must fail before elevation");
    assert_eq!(err.kind(), io::ErrorKind::NotFound);

    assert_eq!(map_shell_execute_error(2).kind(), io::ErrorKind::NotFound);
    assert_eq!(
        map_shell_execute_error(5).kind(),
        io::ErrorKind::PermissionDenied
    );
}

#[test]
fn ipc_client_named_pipe_handshake_mft_and_timeout_loopback() {
    let pipe_name = unique_test_pipe("client");
    let server = SyncPipeServer::create(&pipe_name).expect("create test pipe");

    let handle = std::thread::spawn(move || {
        server.accept().expect("accept client");

        // 1. Handshake
        assert_eq!(
            server.read_frame().expect("read hello"),
            ClientFrame::Hello {
                version: PROTOCOL_VERSION
            }
        );
        server
            .write_frame(&ServerFrame::HelloAck {
                version: PROTOCOL_VERSION,
                service_pid: 1337,
            })
            .expect("write ack");

        // 2. ListVolumes
        assert_eq!(
            server.read_frame().expect("read list"),
            ClientFrame::ListVolumes {
                include_removable: false
            }
        );
        server
            .write_frame(&ServerFrame::VolumeList(vec![IpcVolumeInfo {
                mount_point: "C:\\".into(),
                volume_guid: r"\\?\Volume{test}\".into(),
                label: "OS".into(),
                fs_kind: VolumeFsKind::Ntfs,
                is_removable: false,
                usn_journal_id: 7,
                lowest_valid_usn: 0,
                next_usn: 100,
            }]))
            .expect("write vols");

        // 3. EnumMft (2 chunks + done)
        assert_eq!(
            server.read_frame().expect("read mft"),
            ClientFrame::EnumMft {
                volume_guid: r"\\?\Volume{test}\".into(),
            }
        );
        server
            .write_frame(&ServerFrame::MftChunk {
                volume_guid: r"\\?\Volume{test}\".into(),
                records: vec![PackedMftRecord {
                    fid: Fid::from_ntfs(10),
                    parent_fid: Fid::from_ntfs(5),
                    usn: 100,
                    file_attributes: 0,
                    name: "a.rs".into(),
                }],
            })
            .expect("chunk 1");
        server
            .write_frame(&ServerFrame::MftChunk {
                volume_guid: r"\\?\Volume{test}\".into(),
                records: vec![PackedMftRecord {
                    fid: Fid::from_ntfs(11),
                    parent_fid: Fid::from_ntfs(5),
                    usn: 110,
                    file_attributes: 0,
                    name: "b.rs".into(),
                }],
            })
            .expect("chunk 2");
        server
            .write_frame(&ServerFrame::MftDone {
                volume_guid: r"\\?\Volume{test}\".into(),
                journal_id: 7,
                next_usn: 200,
            })
            .expect("mft done");

        // 4. Subscribe + Unsubscribe (don't send anything so client recv_timeout triggers cleanly)
        assert!(matches!(
            server.read_frame().expect("read sub"),
            ClientFrame::SubscribeUsn { .. }
        ));
        assert!(matches!(
            server.read_frame().expect("read unsub"),
            ClientFrame::Unsubscribe { .. }
        ));
    });

    let mut client = IpcClient::connect(&pipe_name, 1_500).expect("connect client");
    assert_eq!(client.handshake().expect("handshake"), 1337);

    let vols = client.list_volumes(false).expect("list_volumes");
    assert_eq!(vols.len(), 1);
    assert_eq!(vols[0].mount_point, "C:\\");

    let mut collected = Vec::new();
    let (jid, next_usn) = client
        .request_mft(r"\\?\Volume{test}\", |chunk| collected.extend(chunk))
        .expect("request_mft");
    assert_eq!(jid, 7);
    assert_eq!(next_usn, 200);
    assert_eq!(collected.len(), 2);
    assert_eq!(collected[0].name, "a.rs");
    assert_eq!(collected[1].name, "b.rs");

    client
        .subscribe_usn(r"\\?\Volume{test}\", 7, 200)
        .expect("subscribe");
    let timeout_err = client
        .recv_timeout(80)
        .expect_err("expected recv_timeout to time out");
    assert_eq!(timeout_err.kind(), io::ErrorKind::TimedOut);

    client.unsubscribe(r"\\?\Volume{test}\").expect("unsubscribe");
    drop(client);
    handle.join().expect("server thread");
}
