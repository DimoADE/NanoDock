//! Integration tests for Wave 1 P2 backends:
//! - `FS-P2-01` Remote protocols (WebDAV, FTP/FTPS, SFTP, profile/credential stores)
//! - `FS-P2-02` Portable MTP/WPD IPC protocol, Job Object guard, and circuit breaker
//! - `FS-P2-03` Zero-CLI Git (`.git/index` v2/v3/v4, `.gitignore`, anti-UNC, `VcsThrottle`) & SVN
//! - `FS-P2-04` Cross-directory color tags (JSONL journal, compaction, move tracking, NTFS ADS mtime preservation)

use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use encoding_rs::GBK;
use shell_files::model::{
    FileEntry, FileTagDef, FilterSpec, PortableUri, RemoteConnectionProfile, RemoteProtocol,
    RemoteUri, SortSpec, TagColor, VcsFileStatus, VcsKind, VolumeKind,
};
use shell_files::portable::{
    JobObjectGuard, PortableDeviceInfo, PortableHostClient, PortableHostConfig,
    PortableHostRequest, PortableHostResponse, PortableObjectInfo, decode_request_line,
    decode_response_line, encode_request_line, encode_response_line, portable_devices_to_volumes,
    portable_objects_to_entries,
};
use shell_files::remote::{
    CallbackCredentialStore, FtpClient, HostKeyDecision, KnownHostsStore, MemoryCredentialStore,
    RemoteCredentialStore, RemoteFilesystem, RemoteProfileStore, RemoteSecret, WebDavClient,
    build_basic_auth_header, decode_ftp_bytes, encode_webdav_path, ensure_transport_security,
    format_host_pattern, is_loopback_host, parse_epsv_port, parse_list_listing, parse_mlsd_listing,
    parse_pasv_port_ignoring_ip, parse_propfind_xml, parse_sftp_ls_output, parse_url_origin,
    resolve_passive_data_addr, resolve_redirect_url, should_forward_auth_header,
    validate_sftp_host, validate_sftp_path, validate_sftp_username, verify_expected_fingerprint,
};
use shell_files::tags::{
    TagStore, ads_stream_path, default_tag_defs, read_tags_ads, should_write_ads,
    write_tags_ads_preserving_mtime,
};
use shell_files::vcs::{
    GitIgnoreMatcher, VcsThrottle, decode_git_varint, find_git_repo, find_svn_root,
    is_unsafe_vcs_path, parse_git_head, parse_git_index, query_git_directory_status,
    query_svn_directory_status,
};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-p2-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample_profile(protocol: RemoteProtocol, host: &str, port: u16) -> RemoteConnectionProfile {
    RemoteConnectionProfile {
        id: "conn-1".to_owned(),
        name: "Test Server".to_owned(),
        protocol,
        host: host.to_owned(),
        port,
        username: "alice".to_owned(),
        root_path: "/".to_owned(),
        allow_insecure_plaintext: false,
        host_fingerprint: None,
    }
}

// ---------------------------------------------------------------------------
// FS-P2-01: WebDAV, FTP/FTPS, SFTP, and stores
// ---------------------------------------------------------------------------

#[test]
fn remote_profile_and_credential_stores_roundtrip_and_redact_secret() {
    let tmp = TempDirGuard::new("remote-store");
    let store_path = tmp.path().join("profiles.json");
    let mut store = RemoteProfileStore::load(store_path.clone()).expect("load empty");
    assert!(store.profiles().is_empty());

    let p = sample_profile(RemoteProtocol::WebDav, "nas.example.com", 443);
    store.upsert(p.clone()).expect("upsert");
    let reloaded = RemoteProfileStore::load(store_path).expect("reload");
    assert_eq!(reloaded.find("conn-1"), Some(&p));

    let secret = RemoteSecret::new("super-secret-pass");
    assert_eq!(format!("{secret:?}"), "RemoteSecret(***)");
    assert_eq!(secret.as_str(), "super-secret-pass");

    let mem = MemoryCredentialStore::new();
    mem.store_secret("conn-1", &secret).expect("store");
    assert_eq!(
        mem.load_secret("conn-1").expect("load").as_ref().map(RemoteSecret::as_str),
        Some("super-secret-pass")
    );
    mem.delete_secret("conn-1").expect("delete");
    assert!(mem.load_secret("conn-1").expect("load after del").is_none());

    let slot: Arc<Mutex<Option<RemoteSecret>>> = Arc::new(Mutex::new(None));
    let s1 = Arc::clone(&slot);
    let s2 = Arc::clone(&slot);
    let s3 = Arc::clone(&slot);
    let cb = CallbackCredentialStore::new(
        move |_| Ok(s1.lock().unwrap().clone()),
        move |_, sec| {
            *s2.lock().unwrap() = Some(sec.clone());
            Ok(())
        },
        move |_| {
            *s3.lock().unwrap() = None;
            Ok(())
        },
    );
    cb.store_secret("k", &secret).expect("cb store");
    assert_eq!(
        cb.load_secret("k").expect("cb load").as_ref().map(RemoteSecret::as_str),
        Some("super-secret-pass")
    );
    cb.delete_secret("k").expect("cb delete");
    assert!(cb.load_secret("k").expect("cb empty").is_none());
}

#[test]
fn webdav_propfind_xml_parsing_and_encoding() {
    let base = RemoteUri::new("dav-1", RemoteProtocol::WebDav, "nas.local", 443, "/docs");
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/docs/</D:href>
    <D:propstat>
      <D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>/docs/Sub%20Folder/</D:href>
    <D:propstat>
      <D:prop>
        <D:displayname>Sub Folder</D:displayname>
        <D:resourcetype><D:collection/></D:resourcetype>
        <D:getlastmodified>Mon, 01 Jan 2024 00:00:00 GMT</D:getlastmodified>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>/docs/%E6%8A%A5%E5%91%8A.pdf</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype/>
        <D:getcontentlength>4096</D:getcontentlength>
        <D:getlastmodified>2024-05-10T12:30:00Z</D:getlastmodified>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#;

    let entries = parse_propfind_xml(xml, &base).expect("parse propfind");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "Sub Folder");
    assert!(entries[0].is_dir);
    assert_eq!(entries[0].size_bytes, None);
    assert!(entries[0].modified_unix_secs > 1_700_000_000);

    assert_eq!(entries[1].name, "报告.pdf");
    assert!(!entries[1].is_dir);
    assert_eq!(entries[1].size_bytes, Some(4096));
    assert_eq!(entries[1].extension, "pdf");

    assert_eq!(encode_webdav_path("/docs/hello world/a+b.txt"), "/docs/hello%20world/a%2Bb.txt");
    assert_eq!(build_basic_auth_header("alice", "secret"), "Basic YWxpY2U6c2VjcmV0");
}

#[test]
fn webdav_cross_host_redirect_strips_authorization_and_blocks_plaintext() {
    let origin = parse_url_origin("https://dav.example.com/files/a.txt").expect("origin");
    let same = parse_url_origin("https://DAV.EXAMPLE.COM:443/other").expect("same");
    let diff_host = parse_url_origin("https://cdn.other.com/files/a.txt").expect("diff host");
    let diff_port = parse_url_origin("https://dav.example.com:8443/files/a.txt").expect("diff port");
    let downgrade = parse_url_origin("http://dav.example.com/files/a.txt").expect("downgrade");

    assert!(should_forward_auth_header(&origin, &same));
    assert!(!should_forward_auth_header(&origin, &diff_host));
    assert!(!should_forward_auth_header(&origin, &diff_port));
    assert!(!should_forward_auth_header(&origin, &downgrade));

    assert_eq!(
        resolve_redirect_url("https://dav.example.com/a/b", "/c/d").expect("root rel"),
        "https://dav.example.com/c/d"
    );
    assert_eq!(
        resolve_redirect_url("https://dav.example.com/a/b", "sibling").expect("rel"),
        "https://dav.example.com/a/sibling"
    );

    // Non-loopback plaintext refused unless explicitly allowed.
    let mut prof = sample_profile(RemoteProtocol::WebDav, "nas.example.com", 80);
    assert!(ensure_transport_security(&prof, false).is_err());
    prof.allow_insecure_plaintext = true;
    assert!(ensure_transport_security(&prof, false).is_ok());
    assert!(is_loopback_host("localhost"));
    assert!(is_loopback_host("127.0.0.1"));
    assert!(is_loopback_host("::1"));
    assert!(!is_loopback_host("192.168.1.10"));

    // Live loopback cross-origin (different port) redirect test verifying wire Authorization stripping.
    let target_listener = TcpListener::bind("127.0.0.1:0").expect("bind target");
    let target_port = target_listener.local_addr().unwrap().port();
    let origin_listener = TcpListener::bind("127.0.0.1:0").expect("bind origin");
    let origin_port = origin_listener.local_addr().unwrap().port();

    let origin_saw_auth = Arc::new(Mutex::new(None::<bool>));
    let origin_saw_clone = Arc::clone(&origin_saw_auth);
    let target_saw_auth = Arc::new(Mutex::new(None::<bool>));
    let target_saw_clone = Arc::clone(&target_saw_auth);

    let t_handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = target_listener.accept() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            *target_saw_clone.lock().unwrap() = Some(req.contains("authorization:"));
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
            );
        }
    });

    let o_handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = origin_listener.accept() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            *origin_saw_clone.lock().unwrap() = Some(req.contains("authorization:"));
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{target_port}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let client = WebDavClient::with_timeout(Duration::from_secs(3));
    let mut req_profile = sample_profile(RemoteProtocol::WebDav, "127.0.0.1", origin_port);
    req_profile.allow_insecure_plaintext = true;
    let creds = MemoryCredentialStore::new();
    creds
        .store_secret("conn-1", &RemoteSecret::new("topsecret"))
        .expect("store");
    let uri = RemoteUri::new(
        "conn-1",
        RemoteProtocol::WebDav,
        "127.0.0.1",
        origin_port,
        "/start",
    );
    let body = client
        .read_bytes(&uri, &req_profile, &creds, 1024)
        .expect("redirected WebDAV GET succeeds");
    assert_eq!(body, b"ok");
    let _ = o_handle.join();
    let _ = t_handle.join();
    assert_eq!(
        *origin_saw_auth.lock().unwrap(),
        Some(true),
        "origin server must receive Basic Authorization"
    );
    assert_eq!(
        *target_saw_auth.lock().unwrap(),
        Some(false),
        "cross-origin redirect target MUST NOT receive Authorization header"
    );
}

#[test]
fn ftp_passive_anti_bounce_mlsd_list_and_gbk_decoding() {
    assert_eq!(
        parse_epsv_port("229 Entering Extended Passive Mode (|||6446|)"),
        Some(6446)
    );
    // Server attempts FTP bounce by advertising AWS metadata IP 169.254.169.254 on port 5000 (19*256+136).
    let port = parse_pasv_port_ignoring_ip("227 Entering Passive Mode (169,254,169,254,19,136)")
        .expect("parse pasv port");
    assert_eq!(port, 5000);
    let control_ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 42));
    let data_addr = resolve_passive_data_addr(control_ip, port);
    assert_eq!(data_addr.ip(), control_ip);
    assert_eq!(data_addr.port(), 5000);

    // Non-loopback plaintext FTP must be blocked by default.
    let ftp = FtpClient::new();
    let creds = MemoryCredentialStore::new();
    let remote_ftp = sample_profile(RemoteProtocol::Ftp, "ftp.example.com", 21);
    let uri = RemoteUri::new("conn-1", RemoteProtocol::Ftp, "ftp.example.com", 21, "/");
    let err = ftp
        .list_dir(&uri, &remote_ftp, &creds)
        .expect_err("non-loopback plaintext FTP must be refused");
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

    // MLSD parsing
    let mlsd = b"type=cdir;modify=20240101000000; .\r\ntype=dir;modify=20240501120000; Photos\r\ntype=file;size=2048;modify=20240501123045; readme.md\r\n";
    let mlsd_entries = parse_mlsd_listing(mlsd, &uri);
    assert_eq!(mlsd_entries.len(), 2);
    assert_eq!(mlsd_entries[0].name, "Photos");
    assert!(mlsd_entries[0].is_dir);
    assert_eq!(mlsd_entries[1].name, "readme.md");
    assert_eq!(mlsd_entries[1].size_bytes, Some(2048));

    // Unix & DOS LIST parsing
    let unix_list = b"total 12\ndrwxr-xr-x 2 root root 4096 Jan 10 2024 archive\n-rw-r--r-- 1 user grp 12345 May 04 14:20 report.txt\nlrwxrwxrwx 1 user grp 7 May 04 14:20 link -> target\n";
    let unix_entries = parse_list_listing(unix_list, &uri);
    assert_eq!(unix_entries.len(), 3);
    assert!(unix_entries[0].is_dir);
    assert_eq!(unix_entries[1].name, "report.txt");
    assert_eq!(unix_entries[1].size_bytes, Some(12345));
    assert_eq!(unix_entries[2].name, "link");

    let dos_list = b"05-12-24  03:15PM       <DIR>          Backups\r\n05-12-24  09:05AM               98765 data.bin\r\n";
    let dos_entries = parse_list_listing(dos_list, &uri);
    assert_eq!(dos_entries.len(), 2);
    assert!(dos_entries[0].is_dir);
    assert_eq!(dos_entries[0].name, "Backups");
    assert_eq!(dos_entries[1].name, "data.bin");
    assert_eq!(dos_entries[1].size_bytes, Some(98765));

    // GBK fallback decoding
    let (gbk_bytes, _, _) = GBK.encode("财务报表.xlsx");
    assert_eq!(decode_ftp_bytes(&gbk_bytes), "财务报表.xlsx");
}

#[test]
fn sftp_known_hosts_validation_and_ls_parsing() {
    let tmp = TempDirGuard::new("sftp-kh");
    let kh_path = tmp.path().join("known_hosts");
    let mut store = KnownHostsStore::load(kh_path.clone()).expect("load new kh");

    assert_eq!(format_host_pattern("NAS.Local", 22), "nas.local");
    assert_eq!(format_host_pattern("NAS.Local", 2222), "[nas.local]:2222");

    assert_eq!(
        store.verify("nas.local", 2222, "SHA256:abc123"),
        HostKeyDecision::Unknown
    );
    store
        .trust_and_save("nas.local", 2222, "ssh-ed25519", "SHA256:abc123")
        .expect("trust");
    assert_eq!(
        store.verify("nas.local", 2222, "SHA256:abc123"),
        HostKeyDecision::Trusted
    );
    assert_eq!(
        store.verify("nas.local", 2222, "SHA256:evil999"),
        HostKeyDecision::Mismatch {
            expected: "SHA256:abc123".to_owned(),
            actual: "SHA256:evil999".to_owned()
        }
    );

    let reloaded = KnownHostsStore::load(kh_path).expect("reload kh");
    assert_eq!(
        reloaded.verify("nas.local", 2222, "SHA256:abc123"),
        HostKeyDecision::Trusted
    );
    assert_eq!(
        verify_expected_fingerprint(Some("SHA256:xyz"), "SHA256:xyz"),
        HostKeyDecision::Trusted
    );
    assert!(matches!(
        verify_expected_fingerprint(Some("SHA256:xyz"), "SHA256:bad"),
        HostKeyDecision::Mismatch { .. }
    ));

    // Argument injection guards
    assert!(validate_sftp_host("-oProxyCommand=calc").is_err());
    assert!(validate_sftp_host("good.example.com").is_ok());
    assert!(validate_sftp_username("-baduser").is_err());
    assert!(validate_sftp_username("alice").is_ok());
    assert!(validate_sftp_path("/tmp/a\n!calc").is_err());
    assert!(validate_sftp_path("/home/alice/docs").is_ok());

    let uri = RemoteUri::new("s1", RemoteProtocol::Sftp, "good.example.com", 22, "/home/alice");
    let ls_out = "sftp> ls -la /home/alice\ndrwxr-xr-x 2 alice alice 4096 Jan 05 2024 projects\n-rw-r--r-- 1 alice alice 512 Jan 05 2024 notes.txt\n";
    let entries = parse_sftp_ls_output(ls_out, &uri);
    assert_eq!(entries.len(), 2);
    assert!(entries[0].is_dir);
    assert_eq!(entries[1].name, "notes.txt");
    assert_eq!(entries[1].size_bytes, Some(512));
}

// ---------------------------------------------------------------------------
// FS-P2-02: Portable MTP/WPD protocol & Job Object isolation
// ---------------------------------------------------------------------------

#[test]
fn portable_ipc_codec_job_object_and_client_ping() {
    let req = PortableHostRequest::ListObjects {
        device_id: r"\\?\usb#vid_18d1&pid_4ee1".to_owned(),
        parent_object_id: "DEVICE".to_owned(),
    };
    let req_line = encode_request_line(&req).expect("encode req");
    assert!(req_line.ends_with('\n'));
    assert_eq!(decode_request_line(&req_line).expect("decode req"), req);

    let dev = PortableDeviceInfo {
        device_id: "dev-1".to_owned(),
        friendly_name: "Pixel 9".to_owned(),
        manufacturer: "Google".to_owned(),
        description: "MTP Device".to_owned(),
    };
    let resp = PortableHostResponse::Devices {
        devices: vec![dev.clone()],
    };
    let resp_line = encode_response_line(&resp).expect("encode resp");
    assert_eq!(decode_response_line(&resp_line).expect("decode resp"), resp);

    let vols = portable_devices_to_volumes(&[dev]);
    assert_eq!(vols.len(), 1);
    assert_eq!(vols[0].kind, VolumeKind::PortableDevice);
    assert_eq!(vols[0].label, "Pixel 9");

    let root_uri = PortableUri::device_root("dev-1", "Pixel 9");
    let objs = vec![
        PortableObjectInfo {
            object_id: "s10001".to_owned(),
            parent_id: "DEVICE".to_owned(),
            name: "DCIM".to_owned(),
            is_dir: true,
            size_bytes: None,
            modified_unix_secs: 0,
        },
        PortableObjectInfo {
            object_id: "o20002".to_owned(),
            parent_id: "s10001".to_owned(),
            name: "IMG_001.jpg".to_owned(),
            is_dir: false,
            size_bytes: Some(250_000),
            modified_unix_secs: 1_700_000_000,
        },
    ];
    let entries = portable_objects_to_entries(&root_uri, &objs);
    assert_eq!(entries.len(), 2);
    assert!(entries[0].is_dir);
    assert_eq!(entries[0].id, "s10001");
    assert_eq!(entries[1].size_bytes, Some(250_000));

    // Verify Windows Job Object with KILL_ON_JOB_CLOSE can be created cleanly.
    let job = JobObjectGuard::new_kill_on_close().expect("create JobObjectGuard");
    drop(job);

    // Verify in-process probe client responds to Ping cleanly.
    let client = PortableHostClient::new(PortableHostConfig::default());
    let pong = client
        .send_request(PortableHostRequest::Ping)
        .expect("ping portable host");
    assert_eq!(pong, PortableHostResponse::Pong);
    assert!(!client.circuit_state().is_open);
}

// ---------------------------------------------------------------------------
// FS-P2-03: Zero-CLI Git (.git/index v2/v4, .gitignore, anti-UNC, throttle) & SVN
// ---------------------------------------------------------------------------

fn encode_git_varint(mut n: usize, out: &mut Vec<u8>) {
    let mut stack = vec![(n & 0x7f) as u8];
    n >>= 7;
    while n > 0 {
        n -= 1;
        stack.push(0x80 | ((n & 0x7f) as u8));
        n >>= 7;
    }
    stack.reverse();
    out.extend_from_slice(&stack);
}

fn build_synthetic_git_index(version: u32, items: &[(&str, u32, u32, u8, bool)]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&version.to_be_bytes());
    buf.extend_from_slice(&(items.len() as u32).to_be_bytes());

    let mut prev_path = String::new();
    for &(path, mtime_secs, size, stage, intent_to_add) in items {
        let entry_start = buf.len();
        buf.extend_from_slice(&mtime_secs.to_be_bytes()); // ctime_s
        buf.extend_from_slice(&0u32.to_be_bytes()); // ctime_ns
        buf.extend_from_slice(&mtime_secs.to_be_bytes()); // mtime_s
        buf.extend_from_slice(&0u32.to_be_bytes()); // mtime_ns
        buf.extend_from_slice(&0u32.to_be_bytes()); // dev
        buf.extend_from_slice(&0u32.to_be_bytes()); // ino
        buf.extend_from_slice(&0o100644u32.to_be_bytes()); // mode
        buf.extend_from_slice(&0u32.to_be_bytes()); // uid
        buf.extend_from_slice(&0u32.to_be_bytes()); // gid
        buf.extend_from_slice(&size.to_be_bytes()); // size
        buf.extend_from_slice(&[0xab; 20]); // sha1 oid

        let mut flags: u16 = (path.len().min(0x0fff) as u16) | (u16::from(stage & 0x03) << 12);
        if version >= 3 && intent_to_add {
            flags |= 0x4000;
        }
        buf.extend_from_slice(&flags.to_be_bytes());
        if version >= 3 && intent_to_add {
            buf.extend_from_slice(&0x2000u16.to_be_bytes());
        }

        if version == 4 {
            let common = prev_path
                .bytes()
                .zip(path.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let strip_len = prev_path.len() - common;
            encode_git_varint(strip_len, &mut buf);
            buf.extend_from_slice(&path.as_bytes()[common..]);
            buf.push(0);
            prev_path = path.to_owned();
        } else {
            buf.extend_from_slice(path.as_bytes());
            buf.push(0);
            let rem = (buf.len() - entry_start) % 8;
            if rem != 0 {
                buf.resize(buf.len() + (8 - rem), 0);
            }
        }
    }
    buf
}

#[test]
fn gitignore_rules_and_hierarchy_matching() {
    let mut matcher = GitIgnoreMatcher::new();
    matcher.add_rules_from_str(
        "",
        "# comment\n*.log\n!important.log\nbuild/\n**/cache/*.tmp\nfile[0-9].txt\n/root-only.dat\n",
    );
    matcher.add_rules_from_str("sub", "*.bak\n");

    assert!(matcher.is_ignored("debug.log", false));
    assert!(matcher.is_ignored("nested/app.log", false));
    assert!(!matcher.is_ignored("important.log", false));
    assert!(matcher.is_ignored("build", true));
    assert!(matcher.is_ignored("build/output.exe", false));
    assert!(!matcher.is_ignored("build", false));
    assert!(matcher.is_ignored("a/b/cache/foo.tmp", false));
    assert!(matcher.is_ignored("file7.txt", false));
    assert!(!matcher.is_ignored("fileX.txt", false));
    assert!(matcher.is_ignored("root-only.dat", false));
    assert!(!matcher.is_ignored("nested/root-only.dat", false));
    assert!(matcher.is_ignored("sub/old.bak", false));
    assert!(!matcher.is_ignored("other/old.bak", false));
}

#[test]
fn git_index_v2_v4_status_unc_rejection_and_throttle() {
    // Parse v2 and v4 binary index formats (including v4 prefix compression).
    let v2 = build_synthetic_git_index(
        2,
        &[
            ("Cargo.toml", 1_700_000_000, 128, 0, false),
            ("src/lib.rs", 1_700_000_001, 512, 0, false),
            ("src/main.rs", 1_700_000_002, 256, 2, false),
        ],
    );
    let parsed_v2 = parse_git_index(&v2).expect("parse v2 index");
    assert_eq!(parsed_v2.len(), 3);
    assert_eq!(parsed_v2[0].path, "Cargo.toml");
    assert_eq!(parsed_v2[2].path, "src/main.rs");
    assert_eq!(parsed_v2[2].stage, 2);

    let v4 = build_synthetic_git_index(
        4,
        &[
            ("crates/shell-files/src/lib.rs", 100, 10, 0, false),
            ("crates/shell-files/src/model/entries.rs", 101, 20, 0, false),
            ("crates/shell-files/src/model/location.rs", 102, 30, 0, true),
        ],
    );
    let parsed_v4 = parse_git_index(&v4).expect("parse v4 index");
    assert_eq!(parsed_v4.len(), 3);
    assert_eq!(parsed_v4[1].path, "crates/shell-files/src/model/entries.rs");
    assert_eq!(parsed_v4[2].path, "crates/shell-files/src/model/location.rs");
    assert!(parsed_v4[2].intent_to_add);

    let mut enc = Vec::new();
    encode_git_varint(300, &mut enc);
    assert_eq!(decode_git_varint(&enc), Some((300, enc.len())));

    // End-to-end local repo directory status test without spawning git.exe.
    let tmp = TempDirGuard::new("git-repo");
    let dot_git = tmp.path().join(".git");
    fs::create_dir_all(&dot_git).expect("mkdir .git");
    fs::write(dot_git.join("HEAD"), "ref: refs/heads/feature/p2\n").expect("write HEAD");
    assert_eq!(parse_git_head(&dot_git), "feature/p2");
    fs::write(tmp.path().join(".gitignore"), "*.tmp\n").expect("write gitignore");

    let clean_path = tmp.path().join("clean.txt");
    let mod_path = tmp.path().join("modified.txt");
    let untracked_path = tmp.path().join("new.txt");
    let ignored_path = tmp.path().join("scratch.tmp");
    let conflict_path = tmp.path().join("conflict.txt");

    fs::write(&clean_path, b"hello").expect("write clean");
    fs::write(&mod_path, b"changed-content").expect("write mod");
    fs::write(&untracked_path, b"u").expect("write untracked");
    fs::write(&ignored_path, b"i").expect("write ignored");
    fs::write(&conflict_path, b"c").expect("write conflict");

    let clean_mtime = fs::metadata(&clean_path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as u32;

    let idx_bytes = build_synthetic_git_index(
        4,
        &[
            ("clean.txt", clean_mtime, 5, 0, false),
            ("conflict.txt", clean_mtime, 1, 1, false),
            ("modified.txt", clean_mtime, 3, 0, false),
        ],
    );
    fs::write(dot_git.join("index"), idx_bytes).expect("write index");

    let make_entry = |p: &Path| -> FileEntry {
        let meta = fs::metadata(p).unwrap();
        let mtime = meta
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        FileEntry::new(
            p.to_path_buf(),
            p.file_name().unwrap().to_string_lossy().into_owned(),
            false,
            false,
            Some(meta.len()),
            mtime,
            mtime,
            false,
            false,
            false,
        )
    };
    let entries = vec![
        make_entry(&clean_path),
        make_entry(&mod_path),
        make_entry(&untracked_path),
        make_entry(&ignored_path),
        make_entry(&conflict_path),
    ];

    let status = query_git_directory_status(tmp.path(), &entries).expect("git status");
    assert_eq!(status.summary.kind, VcsKind::Git);
    assert_eq!(status.summary.branch, "feature/p2");
    assert_eq!(status.statuses.get(&clean_path), Some(&VcsFileStatus::Clean));
    assert_eq!(status.statuses.get(&mod_path), Some(&VcsFileStatus::Modified));
    assert_eq!(status.statuses.get(&untracked_path), Some(&VcsFileStatus::Untracked));
    assert_eq!(status.statuses.get(&ignored_path), Some(&VcsFileStatus::Ignored));
    assert_eq!(status.statuses.get(&conflict_path), Some(&VcsFileStatus::Conflict));
    assert_eq!(status.summary.dirty_count, 3);

    // Anti-UNC / anti-NTLM security checks.
    assert!(is_unsafe_vcs_path(Path::new(r"\\evil-server\share\repo")));
    assert!(is_unsafe_vcs_path(Path::new("//evil-server/share/repo")));
    assert!(is_unsafe_vcs_path(Path::new(r"\\?\UNC\evil-server\share\repo")));
    assert!(find_git_repo(Path::new(r"\\evil-server\share\repo")).is_none());
    assert!(find_svn_root(Path::new(r"\\evil-server\share\repo")).is_none());

    // Malicious `.git` pointer file redirecting to UNC MUST be rejected!
    let evil_worktree = TempDirGuard::new("evil-gitdir");
    fs::write(
        evil_worktree.path().join(".git"),
        "gitdir: \\\\attacker.example\\share\\leak.git\n",
    )
    .expect("write pointer");
    assert!(find_git_repo(evil_worktree.path()).is_none());

    // Adaptive backoff throttle check.
    let mut throttle = VcsThrottle::new(Duration::from_millis(200), Duration::from_secs(10));
    let t0 = Instant::now();
    assert!(throttle.should_refresh(tmp.path(), t0));
    let cd = throttle.record_scan(tmp.path(), Duration::from_millis(500), t0);
    assert_eq!(cd, Duration::from_secs(4));
    assert!(!throttle.should_refresh(tmp.path(), t0 + Duration::from_secs(1)));
    assert!(throttle.should_refresh(tmp.path(), t0 + Duration::from_secs(4)));
    throttle.invalidate(tmp.path());
    assert!(throttle.should_refresh(tmp.path(), t0));

    // SVN gracefully returns None outside an SVN working copy.
    assert!(query_svn_directory_status(tmp.path(), &entries).is_none());
}

// ---------------------------------------------------------------------------
// FS-P2-04: Cross-directory color tags (JSONL + NTFS ADS preserving mtime)
// ---------------------------------------------------------------------------

#[test]
fn tags_store_jsonl_compaction_move_and_ads_mtime_preservation() {
    let tmp = TempDirGuard::new("tags-store");
    let journal = tmp.path().join("tags.jsonl");
    let file_a = tmp.path().join("alpha.txt");
    let file_b = tmp.path().join("beta.txt");
    let sub_dir = tmp.path().join("folder");
    let nested = sub_dir.join("child.txt");
    fs::create_dir_all(&sub_dir).expect("mkdir");
    fs::write(&file_a, b"alpha-body").expect("write a");
    fs::write(&file_b, b"beta-body").expect("write b");
    fs::write(&nested, b"child-body").expect("write nested");

    assert_eq!(default_tag_defs().len(), 7);

    // Record exact mtime before ADS tag write.
    let mtime_before = fs::metadata(&file_a).unwrap().modified().unwrap();
    thread::sleep(Duration::from_millis(40));

    let wrote_ads = write_tags_ads_preserving_mtime(
        &file_a,
        &["red".to_owned(), "blue".to_owned()],
        false,
    )
    .expect("write ads");
    if wrote_ads {
        let mtime_after = fs::metadata(&file_a).unwrap().modified().unwrap();
        assert_eq!(
            mtime_after, mtime_before,
            "NTFS ADS write MUST preserve the original file mtime"
        );
        let read_back = read_tags_ads(&file_a).expect("read ads");
        assert_eq!(read_back, vec!["red".to_owned(), "blue".to_owned()]);
        assert!(
            ads_stream_path(&file_a)
                .to_string_lossy()
                .ends_with(":nanofiles.tags")
        );
    }

    // Cloud & UNC exclusion guards.
    assert!(!should_write_ads(&file_a, true));
    assert!(!should_write_ads(Path::new(r"\\nas\share\file.txt"), false));
    assert!(!should_write_ads(Path::new(r"C:\Users\Alice\OneDrive\doc.txt"), false));
    assert!(!should_write_ads(Path::new(r"C:\Users\Alice\Dropbox\doc.txt"), false));

    // TagStore JSONL persistence, O(1) lookup, batch ops, move tracking, and compaction.
    let mut store = TagStore::open(journal.clone()).expect("open tag store");
    store
        .upsert_tag_def(FileTagDef {
            id: "urgent".to_owned(),
            name: "Urgent".to_owned(),
            color: TagColor::Red,
        })
        .expect("upsert def");
    store
        .batch_add_tag(&[file_a.clone(), file_b.clone()], "red")
        .expect("batch add");
    store.add_tag(&nested, "green").expect("tag nested");
    store.remove_tag(&file_b, "red").expect("remove red");
    store.add_tag(&file_b, "urgent").expect("add urgent");

    assert_eq!(store.tags_for_path(&file_a), vec!["red".to_owned()]);
    assert_eq!(store.paths_for_tag("red"), vec![file_a.clone()]);
    assert_eq!(store.tag_counts().get("urgent"), Some(&1));

    // Directory rename migrates descendant tags automatically.
    let moved_dir = tmp.path().join("folder-renamed");
    fs::rename(&sub_dir, &moved_dir).expect("rename dir");
    let moved_count = store
        .notify_path_moved(&sub_dir, &moved_dir)
        .expect("notify move");
    assert_eq!(moved_count, 1);
    let moved_child = moved_dir.join("child.txt");
    assert!(store.tags_for_path(&nested).is_empty());
    assert_eq!(store.tags_for_path(&moved_child), vec!["green".to_owned()]);

    // Snapshot aggregation for a color tag.
    let snap = store.build_tag_snapshot("red", SortSpec::default(), &FilterSpec::default(), 7);
    assert_eq!(snap.generation, 7);
    assert_eq!(snap.entries.len(), 1);
    assert_eq!(snap.entries[0].path, file_a);
    assert_eq!(snap.entries[0].tags, vec!["red".to_owned()]);

    // Compact journal and reload from disk to verify lossless state recovery.
    let before_compact_lines = store.journal_line_count();
    store.compact().expect("compact");
    let reopened = TagStore::open(journal).expect("reopen");
    assert!(reopened.journal_line_count() >= 8);
    assert!(before_compact_lines > 0);
    assert_eq!(reopened.tags_for_path(&file_a), vec!["red".to_owned()]);
    assert_eq!(reopened.tags_for_path(&file_b), vec!["urgent".to_owned()]);
    assert_eq!(reopened.tags_for_path(&moved_child), vec!["green".to_owned()]);
}
