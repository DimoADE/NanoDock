//! End-to-end `FilesEngine` integration tests covering all Module 1 backend capabilities:
//! - `FS-P0-01`: Progressive streaming `DirSnapshotChunk` + final `DirLoaded` with tags
//! - `FS-P0-03`: Isolated local vs. network worker pools, fast SMB offline probe & retry
//! - `FS-P1-02`: Native IOCP incremental `DirDeltaApplied` (Upsert, Rename, Remove)
//! - `FS-P1-03`: Encrypted archive `ArchivePasswordRequired` + `unlock_archive` + async R/W edits
//! - `FS-P1-05`: VFS OS Shell safety guards on `FilesEngine` actions
//! - `FS-P2-01` / `FS-P2-02` / `FS-P2-03` / `FS-P2-04`: Remote connections & WebDAV listing,
//!   portable device refresh, adaptive zero-CLI VCS status push, and persistent color tags.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use shell_archive::codecs::create_archive as sa_create_archive;
use shell_archive::ops::queue::{CancelToken as ArchiveCancelToken, PauseFlag, ProgressReporter};
use shell_archive::{
    CompressFormat, CompressLevel, CompressSpec, EncryptionSpec, SplitPreset, TaskKind,
};
use shell_files::archive::{clear_archive_password, create_zip_from_paths};
use shell_files::win_shell::net_probe::global_net_probe;
use shell_files::{
    ArchiveUri, BrowseLocation, CancelToken, DirDeltaOp, FilesEngine, FilesEvent, FilterSpec,
    MemoryCredentialStore, RemoteConnectionProfile, RemoteProtocol, RemoteSecret, RemoteUri,
    SortSpec, TerminalKind, VcsFileStatus, VcsKind,
};

static E2E_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = E2E_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-e2e-m1-{}-{tag}-{seq}",
            std::process::id()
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

fn new_isolated_engine(tmp: &TempDir) -> FilesEngine {
    FilesEngine::with_data_dir(None, tmp.path().join("_engine_data"))
        .expect("FilesEngine::with_data_dir")
}

fn wait_for_event<T, F>(engine: &FilesEngine, timeout: Duration, mut pred: F) -> Option<T>
where
    F: FnMut(FilesEvent) -> Option<T>,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for ev in engine.poll_events() {
            if let Some(found) = pred(ev) {
                return Some(found);
            }
        }
        thread::sleep(Duration::from_millis(12));
    }
    None
}

fn create_archive_fixture(
    sources: Vec<PathBuf>,
    output_path: PathBuf,
    format: CompressFormat,
    encryption: Option<EncryptionSpec>,
) {
    let spec = CompressSpec {
        sources,
        output_path,
        format,
        level: CompressLevel::Normal,
        encryption,
        split: SplitPreset::None,
        exclude_os_junk: false,
        exclude_dev_build_dirs: false,
        comment: None,
        flatten_roots: false,
    };
    let cancel = ArchiveCancelToken::new();
    let pause = PauseFlag::new();
    let mut reporter = ProgressReporter::noop(TaskKind::Compress);
    sa_create_archive(&spec, &cancel, &pause, &mut reporter).expect("create archive fixture");
}

fn build_synthetic_git_index_v2(items: &[(&str, u32, u32)]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&2u32.to_be_bytes());
    buf.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for &(path, mtime_secs, size) in items {
        let start = buf.len();
        buf.extend_from_slice(&mtime_secs.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&mtime_secs.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0o100644u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&size.to_be_bytes());
        buf.extend_from_slice(&[0x11; 20]);
        let flags = path.len().min(0x0fff) as u16;
        buf.extend_from_slice(&flags.to_be_bytes());
        buf.extend_from_slice(path.as_bytes());
        buf.push(0);
        let rem = (buf.len() - start) % 8;
        if rem != 0 {
            buf.resize(buf.len() + (8 - rem), 0);
        }
    }
    buf
}

fn spawn_mock_webdav_server(delay: Duration, file_name: &'static str) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock webdav");
    let port = listener.local_addr().expect("local_addr").port();
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
            let mut raw = Vec::new();
            let mut chunk = [0u8; 1024];
            let mut header_end = None;
            let mut expected_total = None;
            while let Ok(n) = stream.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
                if header_end.is_none()
                    && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let end = pos + 4;
                    header_end = Some(end);
                    let headers = String::from_utf8_lossy(&raw[..end]);
                    let content_len = headers
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    expected_total = Some(end + content_len);
                }
                if let Some(total) = expected_total
                    && raw.len() >= total
                {
                    break;
                }
            }
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            let body = format!(
                concat!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>",
                    "<D:multistatus xmlns:D=\"DAV:\">",
                    "<D:response><D:href>/</D:href><D:propstat><D:prop>",
                    "<D:resourcetype><D:collection/></D:resourcetype>",
                    "</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                    "<D:response><D:href>/{name}</D:href><D:propstat><D:prop>",
                    "<D:displayname>{name}</D:displayname>",
                    "<D:resourcetype/>",
                    "<D:getcontentlength>42</D:getcontentlength>",
                    "</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                    "</D:multistatus>"
                ),
                name = file_name
            );
            let resp = format!(
                "HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    (port, handle)
}

// ---------------------------------------------------------------------------
// 1. FS-P0-01: Progressive streaming DirSnapshotChunk + final DirLoaded
// ---------------------------------------------------------------------------

#[test]
fn engine_progressive_streaming_emits_chunk_before_final_dir_loaded_with_tags() {
    let tmp = TempDir::new("progressive");
    let big_dir = tmp.path().join("many_files");
    fs::create_dir_all(&big_dir).expect("mkdir");
    for idx in 0..320usize {
        fs::write(big_dir.join(format!("item_{idx:04}.txt")), b"x").expect("write item");
    }
    let tagged_file = big_dir.join("item_0005.txt");

    let mut engine = new_isolated_engine(&tmp);
    engine.add_file_tag(&tagged_file, "blue").expect("add tag");
    let _ = engine.poll_events();

    let gen_id = engine.navigate(
        BrowseLocation::Local(big_dir),
        SortSpec::default(),
        FilterSpec::default(),
    );

    let mut chunk_count = 0usize;
    let mut final_snap = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while final_snap.is_none() && Instant::now() < deadline {
        for ev in engine.poll_events() {
            match ev {
                FilesEvent::DirSnapshotChunk(chunk) if chunk.generation == gen_id => {
                    assert!(chunk.is_partial, "DirSnapshotChunk must have is_partial=true");
                    assert!(!chunk.entries.is_empty());
                    chunk_count += 1;
                }
                FilesEvent::DirLoaded(snap) if snap.generation == gen_id => {
                    assert!(!snap.is_partial, "DirLoaded must have is_partial=false");
                    final_snap = Some(snap);
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }

    assert!(
        chunk_count >= 1,
        "expected at least one DirSnapshotChunk before DirLoaded for 320-entry directory"
    );
    let snap = final_snap.expect("expected final DirLoaded");
    assert_eq!(snap.total_count, 320);
    let tagged_entry = snap
        .entries
        .iter()
        .find(|e| e.name == "item_0005.txt")
        .expect("tagged entry present");
    assert_eq!(tagged_entry.tags, vec!["blue".to_owned()]);
}

// ---------------------------------------------------------------------------
// 2. FS-P0-03: Isolated network worker pool + offline UNC fast-fail & retry
// ---------------------------------------------------------------------------

#[test]
fn engine_isolates_network_pool_from_local_pool_and_fast_fails_offline_unc() {
    let tmp = TempDir::new("net-iso");
    let local_dir = tmp.path().join("local_fast");
    fs::create_dir_all(&local_dir).expect("mkdir");
    fs::write(local_dir.join("fast.txt"), b"ok").expect("write");

    let mut engine = new_isolated_engine(&tmp);

    // Occupy both net_worker_pool threads with slow 600 ms loopback WebDAV servers.
    let (p1, handle1) = spawn_mock_webdav_server(Duration::from_millis(600), "slow1.txt");
    let (p2, handle2) = spawn_mock_webdav_server(Duration::from_millis(600), "slow2.txt");

    for (id, port) in [("slow-1", p1), ("slow-2", p2)] {
        engine
            .save_remote_connection(
                RemoteConnectionProfile {
                    id: id.to_owned(),
                    name: id.to_owned(),
                    protocol: RemoteProtocol::WebDav,
                    host: "127.0.0.1".to_owned(),
                    port,
                    username: String::new(),
                    root_path: "/".to_owned(),
                    allow_insecure_plaintext: true,
                    host_fingerprint: None,
                },
                None,
            )
            .expect("save slow remote");
    }

    let _ = engine.navigate(
        BrowseLocation::Remote(RemoteUri::new("slow-1", RemoteProtocol::WebDav, "127.0.0.1", p1, "/")),
        SortSpec::default(),
        FilterSpec::default(),
    );
    let _ = engine.navigate(
        BrowseLocation::Remote(RemoteUri::new("slow-2", RemoteProtocol::WebDav, "127.0.0.1", p2, "/")),
        SortSpec::default(),
        FilterSpec::default(),
    );

    // Immediately navigate to a local folder: must complete fast on local worker_pool even while
    // both net_worker_pool threads are blocked on slow remote I/O.
    let start = Instant::now();
    let local_gen = engine.navigate(
        BrowseLocation::Local(local_dir),
        SortSpec::default(),
        FilterSpec::default(),
    );
    let loaded = wait_for_event(&engine, Duration::from_secs(2), |ev| match ev {
        FilesEvent::DirLoaded(snap) if snap.generation == local_gen => Some(snap),
        _ => None,
    })
    .expect("local navigation should complete on isolated worker_pool");
    let local_elapsed = start.elapsed();
    assert_eq!(loaded.total_count, 1);
    assert!(
        local_elapsed < Duration::from_millis(450),
        "local navigation should not wait on 600 ms net_worker_pool jobs (took {local_elapsed:?})"
    );

    // Offline UNC fast-fail via global net_probe + retry_offline_host cache invalidation.
    let offline_host = "nanofiles-e2e-offline-nas";
    global_net_probe().mark_offline(offline_host, "e2e simulated offline");
    let unc_start = Instant::now();
    let unc_gen = engine.navigate(
        BrowseLocation::Local(PathBuf::from(format!(r"\\{offline_host}\share"))),
        SortSpec::default(),
        FilterSpec::default(),
    );
    let unc_err = wait_for_event(&engine, Duration::from_secs(2), |ev| match ev {
        FilesEvent::DirLoadError {
            generation, error, ..
        } if generation == unc_gen => Some(error),
        _ => None,
    })
    .expect("offline UNC must emit DirLoadError");
    assert!(
        unc_start.elapsed() < Duration::from_millis(300),
        "cached offline UNC must fail fast, took {:?}",
        unc_start.elapsed()
    );
    assert!(
        unc_err.to_ascii_lowercase().contains("offline"),
        "expected clear offline error, got: {unc_err}"
    );

    engine.retry_offline_host(offline_host);
    assert!(
        !global_net_probe().is_cached_offline(offline_host),
        "retry_offline_host must clear negative cache"
    );

    for handle in [handle1, handle2] {
        let _ = handle.join();
    }
}

// ---------------------------------------------------------------------------
// 3. FS-P1-02: Native IOCP DirDeltaApplied through FilesEngine
// ---------------------------------------------------------------------------

#[test]
fn engine_iocp_watcher_emits_dir_delta_applied_for_upsert_rename_delete() {
    let tmp = TempDir::new("iocp-e2e");
    let watch_dir = tmp.path().join("watched");
    fs::create_dir_all(&watch_dir).expect("mkdir");

    let mut engine = new_isolated_engine(&tmp);
    let gen_id = engine.navigate(
        BrowseLocation::Local(watch_dir.clone()),
        SortSpec::default(),
        FilterSpec::default(),
    );
    wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirLoaded(snap) if snap.generation == gen_id => Some(()),
        _ => None,
    })
    .expect("initial DirLoaded");

    let f1 = watch_dir.join("probe.txt");
    fs::write(&f1, b"hello iocp").expect("write probe");
    let saw_upsert = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirDeltaApplied(batch)
            if !batch.requires_rescan
                && batch
                    .ops
                    .iter()
                    .any(|op| matches!(op, DirDeltaOp::Upsert(e) if e.name == "probe.txt")) =>
        {
            Some(batch)
        }
        _ => None,
    });
    assert!(saw_upsert.is_some(), "expected DirDeltaApplied Upsert(probe.txt)");

    let f2 = watch_dir.join("probe_renamed.txt");
    fs::rename(&f1, &f2).expect("rename probe");
    let saw_rename = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirDeltaApplied(batch)
            if !batch.requires_rescan
                && batch.ops.iter().any(|op| {
                    matches!(
                        op,
                        DirDeltaOp::Rename { to, .. } if to.name == "probe_renamed.txt"
                    )
                }) =>
        {
            Some(batch)
        }
        _ => None,
    });
    assert!(saw_rename.is_some(), "expected DirDeltaApplied Rename(probe_renamed.txt)");

    fs::remove_file(&f2).expect("remove probe");
    let saw_remove = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirDeltaApplied(batch)
            if !batch.requires_rescan
                && batch.ops.iter().any(|op| {
                    matches!(
                        op,
                        DirDeltaOp::Remove { path }
                            if path.file_name().and_then(|n| n.to_str()) == Some("probe_renamed.txt")
                    )
                }) =>
        {
            Some(batch)
        }
        _ => None,
    });
    assert!(saw_remove.is_some(), "expected DirDeltaApplied Remove(probe_renamed.txt)");

    engine.stop_watching();
}

// ---------------------------------------------------------------------------
// 4. FS-P1-03: Encrypted archive unlock & async in-place ZIP add/rename/delete
// ---------------------------------------------------------------------------

#[test]
fn engine_archive_password_required_unlock_and_async_rw_mutations() {
    let tmp = TempDir::new("arch-e2e");
    let secret_src = tmp.path().join("vault_note.txt");
    fs::write(&secret_src, b"classified").expect("write secret");
    let sevenz = tmp.path().join("locked.7z");
    create_archive_fixture(
        vec![secret_src],
        sevenz.clone(),
        CompressFormat::SevenZ,
        Some(EncryptionSpec {
            password: "e2e-7z-password".to_owned(),
            use_aes256: true,
            encrypt_file_names: true,
        }),
    );
    clear_archive_password(&sevenz);

    let mut engine = new_isolated_engine(&tmp);
    let uri = ArchiveUri::new(sevenz.clone(), "");
    let locked_gen = engine.navigate(
        BrowseLocation::Archive(uri.clone()),
        SortSpec::default(),
        FilterSpec::default(),
    );
    let prompt_reason = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::ArchivePasswordRequired {
            generation, reason, ..
        } if generation == locked_gen => Some(reason),
        _ => None,
    })
    .expect("locked 7z must emit ArchivePasswordRequired");
    assert!(!prompt_reason.is_empty());

    let unlock_gen = engine.unlock_archive(
        uri,
        "e2e-7z-password".to_owned(),
        SortSpec::default(),
        FilterSpec::default(),
    );
    let unlocked = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirLoaded(snap) if snap.generation == unlock_gen => Some(snap),
        _ => None,
    })
    .expect("unlock_archive must load archive snapshot");
    assert_eq!(unlocked.entries.len(), 1);
    assert_eq!(unlocked.entries[0].name, "vault_note.txt");
    clear_archive_password(&sevenz);

    // Writable ZIP: async add, rename, delete, and failure -> ActionError.
    let base_src = tmp.path().join("keep.txt");
    let extra_src = tmp.path().join("added.txt");
    fs::write(&base_src, b"keep").expect("write keep");
    fs::write(&extra_src, b"added").expect("write added");
    let zip_path = tmp.path().join("work.zip");
    create_zip_from_paths(&[base_src], &zip_path, 1, &CancelToken::new(), |_| {})
        .expect("create zip");

    let add_task = engine.add_paths_to_archive_async(
        zip_path.clone(),
        "docs".to_owned(),
        vec![extra_src],
    );
    let add_done = wait_for_event(&engine, Duration::from_secs(4), |ev| match ev {
        FilesEvent::TransferUpdated(p) if p.task_id == add_task && p.finished => Some(p),
        _ => None,
    })
    .expect("add_paths_to_archive_async finished");
    assert!(add_done.error.is_none());
    assert_eq!(add_done.dest_dir.as_deref(), Some(tmp.path()));

    let ren_task = engine.rename_archive_entry_async(
        zip_path.clone(),
        "docs/added.txt".to_owned(),
        "docs/final.txt".to_owned(),
    );
    let ren_done = wait_for_event(&engine, Duration::from_secs(4), |ev| match ev {
        FilesEvent::TransferUpdated(p) if p.task_id == ren_task && p.finished => Some(p),
        _ => None,
    })
    .expect("rename_archive_entry_async finished");
    assert!(ren_done.error.is_none());

    let docs_gen = engine.navigate(
        BrowseLocation::Archive(ArchiveUri::new(zip_path.clone(), "docs")),
        SortSpec::default(),
        FilterSpec::default(),
    );
    let docs_snap = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirLoaded(snap) if snap.generation == docs_gen => Some(snap),
        _ => None,
    })
    .expect("list docs inside zip");
    assert_eq!(docs_snap.entries.len(), 1);
    assert_eq!(docs_snap.entries[0].name, "final.txt");

    let del_task = engine.delete_archive_entries_async(
        zip_path.clone(),
        vec!["docs/final.txt".to_owned()],
    );
    let del_done = wait_for_event(&engine, Duration::from_secs(4), |ev| match ev {
        FilesEvent::TransferUpdated(p) if p.task_id == del_task && p.finished => Some(p),
        _ => None,
    })
    .expect("delete_archive_entries_async finished");
    assert!(del_done.error.is_none());

    // Invalid path-traversal rename emits ActionError.
    let _ = engine.rename_archive_entry_async(
        zip_path,
        "keep.txt".to_owned(),
        "../escape.txt".to_owned(),
    );
    let action_err = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::ActionError { action, error } if action == "rename_archive_entry" => {
            Some(error)
        }
        _ => None,
    });
    assert!(action_err.is_some(), "expected ActionError on traversal rename");
}

// ---------------------------------------------------------------------------
// 5. FS-P2-04: TagFilter navigation, tag persistence & move synchronization
// ---------------------------------------------------------------------------

#[test]
fn engine_tag_filter_navigation_move_sync_and_persistence() {
    let tmp = TempDir::new("tags-e2e");
    let data_dir = tmp.path().join("store");
    let file_a = tmp.path().join("report.txt");
    let file_b = tmp.path().join("notes.txt");
    fs::write(&file_a, b"report").expect("write a");
    fs::write(&file_b, b"notes").expect("write b");

    let renamed = {
        let mut engine = FilesEngine::with_data_dir(None, data_dir.clone()).expect("engine 1");
        assert_eq!(engine.tag_defs().len(), 7);

        engine.add_file_tag(&file_a, "red").expect("add red tag");
        let saw_tags_ev = wait_for_event(&engine, Duration::from_secs(1), |ev| match ev {
            FilesEvent::TagsUpdated { tags } if tags.len() == 7 => Some(()),
            _ => None,
        });
        assert!(saw_tags_ev.is_some(), "expected TagsUpdated event");
        assert_eq!(engine.file_tags_for_path(&file_a), vec!["red".to_owned()]);

        let tag_gen = engine.navigate(
            BrowseLocation::TagFilter {
                tag_id: "red".to_owned(),
            },
            SortSpec::default(),
            FilterSpec::default(),
        );
        let tag_snap = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
            FilesEvent::DirLoaded(snap) if snap.generation == tag_gen => Some(snap),
            _ => None,
        })
        .expect("TagFilter DirLoaded");
        assert_eq!(tag_snap.entries.len(), 1);
        assert_eq!(tag_snap.entries[0].path, file_a);
        assert_eq!(tag_snap.entries[0].tags, vec!["red".to_owned()]);

        let target = engine
            .rename_item(&file_a, "report_final.txt")
            .expect("rename tagged file");
        assert!(engine.file_tags_for_path(&file_a).is_empty());
        assert_eq!(engine.file_tags_for_path(&target), vec!["red".to_owned()]);
        target
    };

    // Reopen a fresh FilesEngine on the same data_dir and verify JSONL persistence.
    let engine2 = FilesEngine::with_data_dir(None, data_dir).expect("engine 2");
    assert_eq!(engine2.file_tags_for_path(&renamed), vec!["red".to_owned()]);
    engine2
        .remove_file_tag(&renamed, "red")
        .expect("remove red tag");
    assert!(engine2.file_tags_for_path(&renamed).is_empty());
}

// ---------------------------------------------------------------------------
// 6. FS-P2-03: Zero-CLI VCS background status push & anti-UNC/WSL guard
// ---------------------------------------------------------------------------

#[test]
fn engine_vcs_scan_pushes_git_statuses_and_rejects_unc_and_wsl() {
    let tmp = TempDir::new("vcs-e2e");
    let repo = tmp.path().join("repo");
    let dot_git = repo.join(".git");
    fs::create_dir_all(&dot_git).expect("mkdir .git");
    fs::write(dot_git.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
    fs::write(repo.join(".gitignore"), "*.log\n").expect("gitignore");

    let clean_f = repo.join("clean.rs");
    let dirty_f = repo.join("dirty.rs");
    let untracked_f = repo.join("draft.rs");
    let ignored_f = repo.join("trace.log");
    fs::write(&clean_f, b"fn a(){}").expect("write clean");
    fs::write(&dirty_f, b"fn modified_body(){}").expect("write dirty");
    fs::write(&untracked_f, b"new").expect("write untracked");
    fs::write(&ignored_f, b"log").expect("write ignored");

    let clean_mtime = fs::metadata(&clean_f)
        .expect("meta")
        .modified()
        .expect("mtime")
        .duration_since(UNIX_EPOCH)
        .expect("epoch")
        .as_secs() as u32;
    let index = build_synthetic_git_index_v2(&[
        ("clean.rs", clean_mtime, 8),
        ("dirty.rs", clean_mtime, 4),
    ]);
    fs::write(dot_git.join("index"), index).expect("write index");

    let mut engine = new_isolated_engine(&tmp);
    let gen_id = engine.navigate(
        BrowseLocation::Local(repo.clone()),
        SortSpec::default(),
        FilterSpec::default(),
    );

    let mut saw_loaded = false;
    let mut vcs_update = None;
    let deadline = Instant::now() + Duration::from_secs(4);
    while !(saw_loaded && vcs_update.is_some()) && Instant::now() < deadline {
        for ev in engine.poll_events() {
            match ev {
                FilesEvent::DirLoaded(snap) if snap.generation == gen_id => {
                    saw_loaded = true;
                }
                FilesEvent::VcsStatusesUpdated {
                    dir,
                    statuses,
                    summary,
                } if dir == repo => {
                    vcs_update = Some((statuses, summary));
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(12));
    }

    assert!(saw_loaded, "expected DirLoaded");
    let (statuses, summary) = vcs_update.expect("expected VcsStatusesUpdated");
    let summary = summary.expect("expected VcsRepoSummary");
    assert_eq!(summary.kind, VcsKind::Git);
    assert_eq!(summary.branch, "main");
    assert_eq!(statuses.get(&clean_f), Some(&VcsFileStatus::Clean));
    assert_eq!(statuses.get(&dirty_f), Some(&VcsFileStatus::Modified));
    assert_eq!(statuses.get(&untracked_f), Some(&VcsFileStatus::Untracked));
    assert_eq!(statuses.get(&ignored_f), Some(&VcsFileStatus::Ignored));

    // Unsafe UNC / WSL paths must never trigger VCS scans.
    engine.trigger_vcs_scan(PathBuf::from(r"\\attacker-smb\share\repo"));
    engine.trigger_vcs_scan(PathBuf::from(r"\\wsl.localhost\Ubuntu\home\dev"));
    thread::sleep(Duration::from_millis(80));
    let unsafe_vcs = engine
        .poll_events()
        .into_iter()
        .any(|ev| matches!(ev, FilesEvent::VcsStatusesUpdated { .. }));
    assert!(!unsafe_vcs, "UNC/WSL paths must never emit VcsStatusesUpdated");
}

// ---------------------------------------------------------------------------
// 7. FS-P2-01 / FS-P2-02 / FS-P1-05: Remote CRUD + WebDAV + Portable + VFS Guard
// ---------------------------------------------------------------------------

#[test]
fn engine_remote_webdav_portable_refresh_and_os_shell_guards() {
    let tmp = TempDir::new("remote-vfs-e2e");
    let mut engine = new_isolated_engine(&tmp);

    let custom_creds = Arc::new(MemoryCredentialStore::new());
    engine.set_remote_credential_store(custom_creds);

    let (port, handle) = spawn_mock_webdav_server(Duration::ZERO, "hello_dav.txt");
    let profile = RemoteConnectionProfile {
        id: "dav-e2e".to_owned(),
        name: "Local WebDAV".to_owned(),
        protocol: RemoteProtocol::WebDav,
        host: "127.0.0.1".to_owned(),
        port,
        username: "demo".to_owned(),
        root_path: "/".to_owned(),
        allow_insecure_plaintext: true,
        host_fingerprint: None,
    };
    engine
        .save_remote_connection(profile.clone(), Some(RemoteSecret::new("pw123")))
        .expect("save remote connection");
    assert_eq!(engine.remote_connections(), vec![profile]);

    let saw_remote_ev = wait_for_event(&engine, Duration::from_secs(1), |ev| match ev {
        FilesEvent::RemoteConnectionsUpdated(list) if list.len() == 1 => Some(()),
        _ => None,
    });
    assert!(saw_remote_ev.is_some(), "expected RemoteConnectionsUpdated");

    let dav_gen = engine.navigate(
        BrowseLocation::Remote(RemoteUri::new(
            "dav-e2e",
            RemoteProtocol::WebDav,
            "127.0.0.1",
            port,
            "/",
        )),
        SortSpec::default(),
        FilterSpec::default(),
    );
    let dav_res = wait_for_event(&engine, Duration::from_secs(4), |ev| match ev {
        FilesEvent::DirLoaded(snap) if snap.generation == dav_gen => Some(Ok(snap)),
        FilesEvent::DirLoadError { generation, error, .. } if generation == dav_gen => {
            Some(Err(error))
        }
        _ => None,
    })
    .expect("WebDAV Remote navigation event");
    let dav_snap = dav_res.expect("WebDAV Remote navigation DirLoaded");
    assert_eq!(dav_snap.entries.len(), 1);
    assert_eq!(dav_snap.entries[0].name, "hello_dav.txt");
    assert_eq!(dav_snap.entries[0].size_bytes, Some(42));
    let _ = handle.join();

    engine
        .remove_remote_connection("dav-e2e")
        .expect("remove remote connection");
    assert!(engine.remote_connections().is_empty());

    // MTP/WPD portable device refresh emits PortableDevicesUpdated cleanly.
    engine.refresh_portable_devices();
    let saw_portable = wait_for_event(&engine, Duration::from_secs(4), |ev| match ev {
        FilesEvent::PortableDevicesUpdated(_) => Some(()),
        _ => None,
    });
    assert!(saw_portable.is_some(), "expected PortableDevicesUpdated");

    // VFS OS Shell safety guards on FilesEngine STA actions block non-local paths cleanly.
    assert_eq!(
        engine
            .open_file(PathBuf::from(r"\\wsl.localhost\Ubuntu\home\a.txt"))
            .expect_err("WSL open_file blocked")
            .kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        engine
            .show_properties(PathBuf::from("webdav://nas.local:443/docs"))
            .expect_err("remote show_properties blocked")
            .kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        engine
            .query_system_context_menu(PathBuf::from(r"C:\archive.zip\inner\item.txt"))
            .expect_err("archive inner context menu blocked")
            .kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        engine
            .open_in_terminal(
                PathBuf::from("nanofiles:tag/red"),
                TerminalKind::PowerShell,
            )
            .expect_err("virtual tag open_in_terminal blocked")
            .kind(),
        ErrorKind::InvalidInput
    );

    let trash_task =
        engine.delete_to_trash_async(vec![PathBuf::from(r"\\wsl$\Debian\etc\hosts")]);
    let blocked_trash = wait_for_event(&engine, Duration::from_secs(2), |ev| match ev {
        FilesEvent::TransferUpdated(p) if p.task_id == trash_task && p.finished => Some(p),
        _ => None,
    })
    .expect("blocked delete_to_trash_async must emit finished TransferUpdated");
    assert!(blocked_trash.error.is_some());
}
