//! Integration tests for `FS-P0-03` (fast SMB reachability probing & negative cache) and
//! `FS-P1-02` (dual-isolated Windows IOCP watcher with `ReadDirectoryChangesExW` incremental
//! `DirDeltaBatch` patching and per-volume plain fallback).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::{
    FILE_ACTION_ADDED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_ACTION_RENAMED_OLD_NAME, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_NOTIFY_EXTENDED_INFORMATION,
};

use shell_files::watcher::{
    WatchChannel, classify_watch_channel, is_volume_plain_only, mark_volume_plain_only,
    parse_extended_notify_buffer, volume_prefix_key,
};
use shell_files::win_shell::net_probe::{
    NetProbeCache, extract_unc_host, global_net_probe, invalidate_host, probe_smb_host,
};
use shell_files::win_shell::enumerate_unc_server_shares;
use shell_files::{
    CloudFileState, DebouncedDirWatcher, DirDeltaBatch, DirDeltaOp, FilterSpec, SortSpec,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-iocp-net-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_for_delta<F>(
    batches: &Arc<Mutex<Vec<DirDeltaBatch>>>,
    timeout: Duration,
    predicate: F,
) -> Option<DirDeltaBatch>
where
    F: Fn(&DirDeltaBatch) -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(guard) = batches.lock()
            && let Some(found) = guard.iter().find(|b| predicate(b))
        {
            return Some(found.clone());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    None
}

fn encode_extended_record(
    action: windows::Win32::Storage::FileSystem::FILE_ACTION,
    file_size: i64,
    attrs: u32,
    name: &str,
    has_next: bool,
) -> Vec<u8> {
    let header_len = std::mem::offset_of!(FILE_NOTIFY_EXTENDED_INFORMATION, FileName);
    let name_utf16: Vec<u16> = name.encode_utf16().collect();
    let name_bytes_len = name_utf16.len() * 2;
    let raw_len = header_len + name_bytes_len;
    let aligned_len = if has_next { (raw_len + 7) & !7 } else { raw_len };

    let info = FILE_NOTIFY_EXTENDED_INFORMATION {
        NextEntryOffset: if has_next { aligned_len as u32 } else { 0 },
        Action: action,
        CreationTime: 133_500_000_000_000_000,
        LastModificationTime: 133_500_000_000_000_000,
        FileSize: file_size,
        FileAttributes: attrs,
        FileNameLength: name_bytes_len as u32,
        ..Default::default()
    };

    let mut buf = vec![0u8; aligned_len];
    // SAFETY: `header_len <= size_of::<FILE_NOTIFY_EXTENDED_INFORMATION>()` and `buf.len() >= header_len`.
    unsafe {
        std::ptr::copy_nonoverlapping(
            std::ptr::from_ref(&info).cast::<u8>(),
            buf.as_mut_ptr(),
            header_len,
        );
    }
    for (idx, code_unit) in name_utf16.into_iter().enumerate() {
        let le = code_unit.to_le_bytes();
        buf[header_len + idx * 2] = le[0];
        buf[header_len + idx * 2 + 1] = le[1];
    }
    buf
}

#[test]
fn extract_unc_host_parses_standard_extended_and_excludes_wsl_and_local() {
    assert_eq!(
        extract_unc_host(Path::new(r"\\NAS-01\Media")),
        Some("NAS-01".to_owned())
    );
    assert_eq!(
        extract_unc_host(Path::new(r"\\192.168.1.10")),
        Some("192.168.1.10".to_owned())
    );
    assert_eq!(
        extract_unc_host(Path::new(r"\\192.168.1.10\")),
        Some("192.168.1.10".to_owned())
    );
    assert_eq!(
        extract_unc_host(Path::new(r"\\?\UNC\FileSrv\Projects\Docs")),
        Some("FileSrv".to_owned())
    );
    assert_eq!(
        extract_unc_host(Path::new(r"\\?\unc\FileSrv\Projects")),
        Some("FileSrv".to_owned())
    );
    assert_eq!(
        extract_unc_host(Path::new("//nas-02/public/sub")),
        Some("nas-02".to_owned())
    );

    assert_eq!(extract_unc_host(Path::new(r"\\wsl$\Ubuntu\home")), None);
    assert_eq!(
        extract_unc_host(Path::new(r"\\WSL.LOCALHOST\Ubuntu-24.04\root")),
        None
    );
    assert_eq!(
        extract_unc_host(Path::new(r"\\?\UNC\wsl.localhost\Ubuntu")),
        None
    );
    assert_eq!(extract_unc_host(Path::new(r"C:\Users\Demo")), None);
    assert_eq!(extract_unc_host(Path::new(r"\\?\C:\Deep\Folder")), None);
    assert_eq!(extract_unc_host(Path::new(r"\\.\pipe\demo")), None);
}

#[test]
fn net_probe_cache_bypasses_local_fast_fails_offline_and_invalidates() {
    let cache = NetProbeCache::new(Duration::from_secs(15));

    // Local loopback & WSL virtual hosts must pass immediately without probing port 445.
    for host in ["localhost", "127.0.0.1", "::1", "wsl$", "WSL.LOCALHOST"] {
        let start = Instant::now();
        assert!(
            cache.probe_smb_host(host, Duration::from_millis(50)).is_ok(),
            "expected local/virtual host '{host}' to bypass TCP 445 probe"
        );
        assert!(start.elapsed() < Duration::from_millis(100));
    }

    // Bind and immediately drop a loopback listener to obtain a deterministically closed port
    // that fails fast even when transparent TUN/Fake-IP proxies intercept external ranges.
    let closed_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        listener.local_addr().expect("local addr").port()
    };
    let offline_host = "127.0.0.1";
    let start = Instant::now();
    let err = cache
        .probe_host_port(offline_host, closed_port, Duration::from_millis(250))
        .expect_err("closed loopback port should fail fast on TCP probe");
    assert!(
        start.elapsed() < Duration::from_millis(1200),
        "offline SMB probe took too long: {:?} ({err})",
        start.elapsed()
    );
    assert!(cache.is_cached_offline(offline_host));

    // Second probe hits negative cache in sub-millisecond time even with a long timeout budget.
    let cached_start = Instant::now();
    let cached_err = cache
        .probe_host_port(offline_host, closed_port, Duration::from_secs(10))
        .expect_err("cached offline host must fail immediately");
    assert!(
        cached_start.elapsed() < Duration::from_millis(50),
        "cached negative probe should return immediately, took {:?}",
        cached_start.elapsed()
    );
    assert!(
        cached_err.to_string().contains("cached"),
        "expected cached offline error message, got: {cached_err}"
    );

    // Case-insensitive invalidation lets "Retry" re-probe cleanly.
    cache.mark_offline("OFFLINE-NAS-TEST", "simulated offline");
    assert!(cache.is_cached_offline("offline-nas-test"));
    cache.invalidate_host("Offline-Nas-Test");
    assert!(!cache.is_cached_offline("offline-nas-test"));

    // Short TTL expires automatically.
    let short_cache = NetProbeCache::new(Duration::from_millis(40));
    short_cache.mark_offline("ttl-nas", "down");
    assert!(short_cache.is_cached_offline("ttl-nas"));
    std::thread::sleep(Duration::from_millis(65));
    assert!(!short_cache.is_cached_offline("ttl-nas"));
}

#[test]
fn network_share_enumeration_uses_global_net_probe_fast_fail() {
    let host = "nanofiles-offline-share-guard-test";
    global_net_probe().mark_offline(host, "offline for fast-fail verification");

    let start = Instant::now();
    let res = enumerate_unc_server_shares(
        Path::new(&format!(r"\\{host}")),
        SortSpec::default(),
        &FilterSpec::default(),
        1,
    );
    assert!(res.is_err(), "offline UNC server must fail fast");
    assert!(
        start.elapsed() < Duration::from_millis(100),
        "cached offline UNC server enumeration took {:?}",
        start.elapsed()
    );

    // Verify global free helpers match the shared instance.
    assert!(probe_smb_host(host, Duration::from_secs(5)).is_err());
    invalidate_host(host);
    assert!(!global_net_probe().is_cached_offline(host));
}

#[test]
fn iocp_channel_classification_volume_prefix_and_extended_parser() {
    assert_eq!(
        classify_watch_channel(Path::new(r"C:\Users\Demo")),
        WatchChannel::Local
    );
    assert_eq!(
        classify_watch_channel(Path::new(r"\\NAS\Share\Docs")),
        WatchChannel::Network
    );
    assert_eq!(
        classify_watch_channel(Path::new(r"\\?\UNC\NAS\Share\Docs")),
        WatchChannel::Network
    );
    assert_eq!(
        classify_watch_channel(Path::new(r"\\wsl$\Ubuntu\home")),
        WatchChannel::Network
    );

    assert_eq!(volume_prefix_key(Path::new(r"C:\Users\Demo")), r"c:\");
    assert_eq!(volume_prefix_key(Path::new(r"\\?\D:\Deep\Path")), r"d:\");
    assert_eq!(
        volume_prefix_key(Path::new(r"\\NAS\Share\Sub")),
        r"\\nas\share"
    );
    assert_eq!(
        volume_prefix_key(Path::new(r"\\?\UNC\NAS\Share\Sub")),
        r"\\nas\share"
    );

    // Per-volume plain_only degradation is scoped strictly to the volume prefix.
    let share_a = Path::new(r"\\synthetic-plain-test\vol-a\nested");
    let share_a_sibling = Path::new(r"\\SYNTHETIC-PLAIN-TEST\VOL-A\other");
    let share_b = Path::new(r"\\synthetic-plain-test\vol-b\nested");
    assert!(!is_volume_plain_only(share_b));
    mark_volume_plain_only(share_a);
    assert!(is_volume_plain_only(share_a_sibling));
    assert!(!is_volume_plain_only(share_b));

    // Verify zero-stat extended record parsing including rename pairing, cloud attrs, and 1-char name.
    let base = Path::new(r"C:\DemoDir");
    let mut stream = Vec::new();
    stream.extend_from_slice(&encode_extended_record(
        FILE_ACTION_RENAMED_OLD_NAME,
        0,
        FILE_ATTRIBUTE_ARCHIVE.0,
        "old.txt",
        true,
    ));
    stream.extend_from_slice(&encode_extended_record(
        FILE_ACTION_RENAMED_NEW_NAME,
        4096,
        FILE_ATTRIBUTE_ARCHIVE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0,
        "new.txt",
        true,
    ));
    stream.extend_from_slice(&encode_extended_record(
        FILE_ACTION_REMOVED,
        0,
        FILE_ATTRIBUTE_ARCHIVE.0,
        "gone.txt",
        true,
    ));
    // Last record is a 1-character filename ("a") whose raw byte length (86) < padded struct size (88).
    stream.extend_from_slice(&encode_extended_record(
        FILE_ACTION_ADDED,
        7,
        FILE_ATTRIBUTE_ARCHIVE.0,
        "a",
        false,
    ));

    let ops = parse_extended_notify_buffer(base, &stream);
    assert_eq!(ops.len(), 3, "unexpected ops: {ops:?}");
    match &ops[0] {
        DirDeltaOp::Rename { from, to } => {
            assert_eq!(from, &base.join("old.txt"));
            assert_eq!(to.name, "new.txt");
            assert_eq!(to.size_bytes, Some(4096));
            assert_eq!(to.cloud_state, CloudFileState::OnlineOnly);
        }
        other => panic!("expected Rename op, got {other:?}"),
    }
    assert_eq!(
        ops[1],
        DirDeltaOp::Remove {
            path: base.join("gone.txt"),
        }
    );
    match &ops[2] {
        DirDeltaOp::Upsert(entry) => {
            assert_eq!(entry.name, "a");
            assert_eq!(entry.size_bytes, Some(7));
        }
        other => panic!("expected 1-char Upsert op, got {other:?}"),
    }
}

#[test]
fn iocp_watcher_emits_incremental_upsert_rename_delete_and_isolates_offline_network() {
    let tmp = TempDir::new("delta-ops");
    let batches = Arc::new(Mutex::new(Vec::<DirDeltaBatch>::new()));
    let batches_cb = Arc::clone(&batches);
    let fallback_rescans = Arc::new(AtomicUsize::new(0));
    let fallback_cb = Arc::clone(&fallback_rescans);

    let mut watcher = DebouncedDirWatcher::with_delta_callback(
        Box::new(move |_| {
            fallback_cb.fetch_add(1, Ordering::AcqRel);
        }),
        Box::new(move |batch| {
            batches_cb.lock().unwrap().push(batch);
        }),
        Duration::from_millis(50),
    );
    watcher.watch(tmp.path().to_path_buf()).unwrap();

    // 1. Single-file create + write -> coalesced Upsert with exact byte size.
    let alpha = tmp.path().join("alpha.txt");
    fs::write(&alpha, b"hello iocp").unwrap();
    let batch = wait_for_delta(&batches, Duration::from_secs(2), |b| {
        !b.requires_rescan
            && b.ops.iter().any(|op| {
                matches!(
                    op,
                    DirDeltaOp::Upsert(e) if e.name == "alpha.txt" && e.size_bytes == Some(10)
                )
            })
    })
    .unwrap_or_else(|| {
        panic!(
            "expected Upsert(alpha.txt, 10 bytes), batches={:?}",
            *batches.lock().unwrap()
        )
    });
    assert!(!batch.requires_rescan);
    assert_eq!(
        fallback_rescans.load(Ordering::Acquire),
        0,
        "clean incremental file write must not trigger full-dir fallback rescan"
    );

    // 2. Rename alpha.txt -> beta.txt -> Rename op.
    batches.lock().unwrap().clear();
    let beta = tmp.path().join("beta.txt");
    fs::rename(&alpha, &beta).unwrap();
    let rename_batch = wait_for_delta(&batches, Duration::from_secs(2), |b| {
        !b.requires_rescan
            && b.ops.iter().any(|op| {
                matches!(
                    op,
                    DirDeltaOp::Rename { from, to }
                        if from.file_name().and_then(|n| n.to_str()) == Some("alpha.txt")
                            && to.name == "beta.txt"
                )
            })
    })
    .unwrap_or_else(|| {
        panic!(
            "expected Rename(alpha.txt -> beta.txt), batches={:?}",
            *batches.lock().unwrap()
        )
    });
    assert!(!rename_batch.requires_rescan);

    // 3. Delete beta.txt -> Remove op.
    batches.lock().unwrap().clear();
    fs::remove_file(&beta).unwrap();
    let remove_batch = wait_for_delta(&batches, Duration::from_secs(2), |b| {
        !b.requires_rescan
            && b.ops.iter().any(|op| {
                matches!(
                    op,
                    DirDeltaOp::Remove { path }
                        if path.file_name().and_then(|n| n.to_str()) == Some("beta.txt")
                )
            })
    })
    .unwrap_or_else(|| {
        panic!(
            "expected Remove(beta.txt), batches={:?}",
            *batches.lock().unwrap()
        )
    });
    assert!(!remove_batch.requires_rescan);

    // 4. Attempting to watch an offline UNC share on the network channel fails fast and never
    //    disrupts the local IOCP channel.
    let offline_host = "nanofiles-iocp-isolated-offline";
    global_net_probe().mark_offline(offline_host, "offline for isolation test");
    watcher.set_extra_dirs(vec![PathBuf::from(format!(r"\\{offline_host}\share"))]);
    invalidate_host(offline_host);

    batches.lock().unwrap().clear();
    let folder = tmp.path().join("child_dir");
    fs::create_dir(&folder).unwrap();
    let dir_batch = wait_for_delta(&batches, Duration::from_secs(2), |b| {
        !b.requires_rescan
            && b.ops
                .iter()
                .any(|op| matches!(op, DirDeltaOp::Upsert(e) if e.name == "child_dir" && e.is_dir))
    })
    .unwrap_or_else(|| {
        panic!(
            "local IOCP loop must remain responsive after offline network watch attempt, got {:?}",
            *batches.lock().unwrap()
        )
    });
    assert!(!dir_batch.requires_rescan);

    // 5. Rewatch & graceful stop/drop.
    watcher.rewatch(tmp.path().to_path_buf()).unwrap();
    batches.lock().unwrap().clear();
    fs::write(tmp.path().join("after_rewatch.txt"), b"ok").unwrap();
    assert!(
        wait_for_delta(&batches, Duration::from_secs(2), |b| {
            b.ops
                .iter()
                .any(|op| matches!(op, DirDeltaOp::Upsert(e) if e.name == "after_rewatch.txt"))
        })
        .is_some(),
        "expected delta after rewatch"
    );

    watcher.stop();
    assert!(!watcher.is_active());
}
