//! Tests for DropShelf dedup & pruning, Known Folders & Volumes enumeration, Quick Look previews,
//! debounced directory watcher, and end-to-end `FilesEngine` async lifecycle.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use shell_files::preview::{MAX_TEXT_PREVIEW_BYTES, load_preview};
use shell_files::win_shell::{default_quick_actions, enumerate_known_folders, enumerate_volumes};
use shell_files::{
    BrowseLocation, DebouncedDirWatcher, DropShelf, FilesEngine, FilesEvent, FilterSpec,
    KnownFolderKind, PreviewContent, SortSpec, TransferKind, VolumeKind,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-shell-{}-{tag}-{}",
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

#[test]
fn drop_shelf_dedup_prune_and_plans() {
    let tmp = TempDir::new("shelf");
    let f1 = tmp.path().join("Alpha.txt");
    let f2 = tmp.path().join("Beta.txt");
    fs::write(&f1, b"abc").unwrap();
    fs::write(&f2, b"12345").unwrap();

    let mut shelf = DropShelf::new();
    assert!(shelf.is_empty());
    assert!(shelf.add_path(f1.clone()));
    // Duplicate with different casing and forward slashes must be deduplicated on Windows.
    let dup_variant = PathBuf::from(f1.to_string_lossy().replace('\\', "/").to_ascii_lowercase());
    assert!(!shelf.add_path(dup_variant));
    assert!(shelf.add_path(f2.clone()));
    assert_eq!(shelf.len(), 2);
    assert!(shelf.contains(&f1));

    let copy_plan = shelf.build_copy_plan(tmp.path().join("dest"));
    assert_eq!(copy_plan.kind, TransferKind::Copy);
    assert_eq!(copy_plan.sources.len(), 2);

    let zip_plan = shelf.build_zip_plan(tmp.path().join("pack.zip"));
    assert_eq!(zip_plan.kind, TransferKind::CreateZip);
    assert_eq!(zip_plan.sources.len(), 2);

    // Delete f1 on disk and verify prune_missing removes it.
    fs::remove_file(&f1).unwrap();
    assert_eq!(shelf.prune_missing(), 1);
    assert_eq!(shelf.len(), 1);
    assert!(!shelf.contains(&f1));
    assert!(shelf.contains(&f2));

    assert!(shelf.remove(&f2));
    assert!(shelf.is_empty());
}

#[test]
fn known_folders_volumes_and_quick_actions() {
    let folders = enumerate_known_folders();
    assert!(folders.iter().any(|f| f.kind == KnownFolderKind::Desktop));
    assert!(folders.iter().any(|f| f.kind == KnownFolderKind::Downloads));
    assert!(folders.iter().any(|f| f.kind == KnownFolderKind::Documents));
    assert!(folders.iter().any(|f| f.kind == KnownFolderKind::Home));
    assert!(folders.iter().any(|f| f.kind == KnownFolderKind::RecycleBin));

    let volumes = enumerate_volumes();
    let has_fixed = volumes
        .iter()
        .any(|v| v.kind == VolumeKind::LocalFixed && v.total_bytes > 0);
    assert!(has_fixed, "expected at least one LocalFixed volume: {volumes:?}");

    let actions = default_quick_actions(true, true);
    assert!(actions.iter().any(|a| a.id == "open_in_terminal"));
    assert!(actions.iter().any(|a| a.id == "extract_here"));
    assert!(actions.iter().any(|a| a.id == "delete_to_trash"));
}

#[test]
fn quick_look_preview_text_utf8_truncation_png_and_dir() {
    let tmp = TempDir::new("preview");

    // Multi-byte UTF-8 text exceeding 64 KiB must truncate cleanly without invalid UTF-8.
    let big_rs = tmp.path().join("large.rs");
    let unit = "你好NanoFiles\n"; // 16 bytes per line
    let repeated = unit.repeat((MAX_TEXT_PREVIEW_BYTES / unit.len()) + 50);
    fs::write(&big_rs, repeated.as_bytes()).unwrap();

    let PreviewContent::Text {
        text,
        truncated,
        line_count,
        language_hint,
    } = load_preview(&big_rs).unwrap()
    else {
        panic!("expected text preview");
    };
    assert!(truncated);
    assert!(text.len() <= MAX_TEXT_PREVIEW_BYTES);
    assert!(line_count > 100);
    assert_eq!(language_hint, "rust");

    // Minimal valid PNG header (320x240).
    let png_path = tmp.path().join("sample.png");
    let mut png_header = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png_header.extend_from_slice(&13u32.to_be_bytes());
    png_header.extend_from_slice(b"IHDR");
    png_header.extend_from_slice(&320u32.to_be_bytes());
    png_header.extend_from_slice(&240u32.to_be_bytes());
    fs::write(&png_path, &png_header).unwrap();

    let PreviewContent::Image { width, height, .. } = load_preview(&png_path).unwrap() else {
        panic!("expected image preview");
    };
    assert_eq!((width, height), (320, 240));

    // Directory preview summary.
    let PreviewContent::Directory {
        item_count,
        total_bytes,
    } = load_preview(tmp.path()).unwrap()
    else {
        panic!("expected directory preview");
    };
    assert_eq!(item_count, 2);
    assert!(total_bytes > MAX_TEXT_PREVIEW_BYTES as u64);
}

#[test]
fn debounced_watcher_and_files_engine_end_to_end() {
    let tmp = TempDir::new("engine");
    let sub = tmp.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(tmp.path().join("hello.txt"), b"hello engine").unwrap();

    // Test DebouncedDirWatcher switch & stop lifecycle.
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);
    let mut watcher = DebouncedDirWatcher::with_debounce(
        Duration::from_millis(60),
        Box::new(move |_| {
            hits_clone.fetch_add(1, Ordering::AcqRel);
        }),
    );
    watcher.watch(tmp.path().to_path_buf()).unwrap();
    assert!(watcher.is_active());
    fs::write(tmp.path().join("trigger.txt"), b"1").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while hits.load(Ordering::Acquire) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(hits.load(Ordering::Acquire) >= 1);
    watcher.watch(sub.clone()).unwrap();
    assert_eq!(watcher.watched_dir(), Some(sub.as_path()));
    watcher.stop();
    assert!(!watcher.is_active());

    // Test FilesEngine end-to-end navigation, preview, volumes, undo/redo, and wakeup callback.
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let mut engine = FilesEngine::new(Some(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::AcqRel);
    })))
    .expect("FilesEngine::new");

    let generation = engine.navigate(
        BrowseLocation::Local(tmp.path().to_path_buf()),
        SortSpec::default(),
        FilterSpec::default(),
    );
    engine.refresh_volumes();
    let preview_id = engine.request_preview(tmp.path().join("hello.txt"));

    let mut saw_dir = false;
    let mut saw_volumes = false;
    let mut saw_preview = false;
    let wait_until = Instant::now() + Duration::from_secs(3);
    while !(saw_dir && saw_volumes && saw_preview) && Instant::now() < wait_until {
        for ev in engine.poll_events() {
            match ev {
                FilesEvent::DirLoaded(snap) if snap.generation == generation => {
                    assert!(snap.total_count >= 2);
                    saw_dir = true;
                }
                FilesEvent::VolumesRefreshed {
                    volumes,
                    known_folders,
                } => {
                    assert!(!volumes.is_empty());
                    assert!(!known_folders.is_empty());
                    saw_volumes = true;
                }
                FilesEvent::PreviewReady {
                    request_id,
                    content: PreviewContent::Text { text, .. },
                    ..
                } if request_id == preview_id => {
                    assert_eq!(text, "hello engine");
                    saw_preview = true;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    assert!(saw_dir, "expected DirLoaded event");
    assert!(saw_volumes, "expected VolumesRefreshed event");
    assert!(saw_preview, "expected PreviewReady event");
    assert!(wakes.load(Ordering::Acquire) >= 3);

    // Engine undo/redo smoke test.
    let made = engine.create_directory(tmp.path(), "CreatedByEngine").unwrap();
    assert!(made.is_dir());
    assert!(engine.can_undo());
    engine.undo().unwrap();
    assert!(!made.exists());
    assert!(engine.can_redo());
    engine.redo().unwrap();
    assert!(made.is_dir());

    engine.stop_watching();
}

#[test]
fn watcher_extra_dirs_bounded_max_wait_and_transfer_dir_notifications() {
    use shell_files::ConflictPolicy;
    use std::sync::Mutex;

    let tmp = TempDir::new("watcher-extra-and-transfers");
    let sub = tmp.path().join("expanded_sub");
    fs::create_dir_all(&sub).unwrap();
    let src_file = tmp.path().join("cut_me.txt");
    fs::write(&src_file, b"v1").unwrap();

    // 1. Extra watched dir notifies with the exact modified subdir path, and continuous writes
    //    never starve delivery past max_wait.
    let notified = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let notified_cb = Arc::clone(&notified);
    let mut watcher = DebouncedDirWatcher::with_debounce(
        Duration::from_millis(70),
        Box::new(move |dir| {
            notified_cb.lock().unwrap().push(dir);
        }),
    );
    watcher.watch(tmp.path().to_path_buf()).unwrap();
    watcher.set_extra_dirs(vec![sub.clone()]);

    fs::write(sub.join("inside.txt"), b"hello").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if notified
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.to_string_lossy().eq_ignore_ascii_case(&sub.to_string_lossy()))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        notified
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.to_string_lossy().eq_ignore_ascii_case(&sub.to_string_lossy())),
        "expected extra watched subdir notification, got {:?}",
        *notified.lock().unwrap()
    );

    // Continuous rapid writes (< debounce interval) must still flush within bounded max_wait.
    notified.lock().unwrap().clear();
    let stream_file = tmp.path().join("stream.log");
    let start = Instant::now();
    for i in 0..14 {
        fs::write(&stream_file, format!("tick-{i}")).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        if !notified.lock().unwrap().is_empty() {
            break;
        }
    }
    assert!(
        !notified.lock().unwrap().is_empty(),
        "continuous writes starved watcher for {:?}",
        start.elapsed()
    );
    watcher.stop();

    // 2. Async move & permanent delete emit DirectoryChanged for both source parent and dest dir.
    let engine = FilesEngine::new(None).expect("FilesEngine::new");
    engine.move_items_async(vec![src_file.clone()], sub.clone(), ConflictPolicy::KeepBoth);
    let mut saw_root = false;
    let mut saw_sub = false;
    let wait = Instant::now() + Duration::from_secs(3);
    while !(saw_root && saw_sub) && Instant::now() < wait {
        for ev in engine.poll_events() {
            if let FilesEvent::DirectoryChanged(dir) = ev {
                if dir == tmp.path() {
                    saw_root = true;
                }
                if dir == sub {
                    saw_sub = true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(saw_root && saw_sub, "expected move to notify both root and sub");

    let moved = sub.join("cut_me.txt");
    assert!(moved.is_file());
    engine.permanent_delete_async(vec![moved.clone()]);
    let mut saw_del = false;
    let wait = Instant::now() + Duration::from_secs(3);
    while !saw_del && Instant::now() < wait {
        for ev in engine.poll_events() {
            if let FilesEvent::DirectoryChanged(dir) = ev
                && dir == sub
            {
                saw_del = true;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(saw_del && !moved.exists(), "expected delete to notify sub");
}
