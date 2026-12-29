use super::*;
use std::time::{Duration, Instant};

use crate::icons::DOCK_ICON_SIZE;

fn unique_test_dir(tag: &str) -> PathBuf {
    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "rune-icon-cache-{tag}-{}-{seq}",
        std::process::id()
    ))
}

#[test]
fn disk_icon_cache_roundtrip_hit_miss_and_corrupt_rejection() {
    let dir = unique_test_dir("roundtrip");
    let _ = fs::remove_dir_all(&dir);
    let cache = DiskIconCache::new(dir.clone());

    let key = IconCacheKey::from_file_parts(r"c:\apps\demo.exe", 123_456_789, 4096, 64, true);
    assert!(cache.read_straight(key).is_none(), "cold cache must miss");

    let icon = StraightIconRgba {
        width: 64,
        height: 64,
        pixels: vec![0xAA; 64 * 64 * 4],
    };
    cache
        .write_straight(key, &icon)
        .expect("write_straight should succeed");

    let loaded = cache
        .read_straight(key)
        .expect("warm cache must hit immediately");
    assert_eq!(loaded, icon);

    // Corrupt magic header must fail cleanly as cache miss (no panic).
    let entry_path = cache.entry_path(key);
    let mut raw = fs::read(&entry_path).expect("read cached bytes");
    assert_eq!(raw.len(), ICON_CACHE_HEADER_BYTES + 64 * 64 * 4);
    raw[0] = b'X';
    fs::write(&entry_path, &raw).expect("corrupt magic");
    assert!(cache.read_straight(key).is_none());

    // Truncated file must fail cleanly as cache miss.
    raw[0] = ICON_CACHE_MAGIC[0];
    raw.truncate(ICON_CACHE_HEADER_BYTES + 16);
    fs::write(&entry_path, &raw).expect("write truncated");
    assert!(cache.read_straight(key).is_none());

    // Trailing garbage must fail cleanly as cache miss.
    cache.write_straight(key, &icon).unwrap();
    let mut extended = fs::read(&entry_path).unwrap();
    extended.push(0xFF);
    fs::write(&entry_path, &extended).unwrap();
    assert!(cache.read_straight(key).is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn disk_icon_cache_version_5_invalidates_stale_older_files() {
    assert_eq!(ICON_CACHE_VERSION, 5);

    let dir = unique_test_dir("version-mismatch");
    let _ = fs::remove_dir_all(&dir);
    let cache = DiskIconCache::new(dir.clone());

    let key = IconCacheKey::from_file_parts(r"c:\apps\legacy.exe", 999, 1024, 256, true);
    let icon = StraightIconRgba {
        width: 32,
        height: 32,
        pixels: vec![0xCC; 32 * 32 * 4],
    };
    cache
        .write_straight(key, &icon)
        .expect("write v3 icon cache entry");
    assert_eq!(cache.read_straight(key), Some(icon));

    // Rewrite header version field (bytes 8..12) to old v2 and v1 -> must miss so stale small
    // or CPU-clipped stamps are regenerated cleanly with 256px SHIL_JUMBO + bleed.
    let entry_path = cache.entry_path(key);
    let mut raw = fs::read(&entry_path).expect("read cached entry");
    assert_eq!(
        u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]),
        5,
        "header must store ICON_CACHE_VERSION == 5"
    );
    // v3 entries may hold nearest-neighbour blow-ups; v4 entries hold streaked full-bleed corners.
    for old_ver in [4u32, 3u32, 2u32, 1u32] {
        raw[8..12].copy_from_slice(&old_ver.to_le_bytes());
        fs::write(&entry_path, &raw).expect("write old header version");
        assert!(
            cache.read_straight(key).is_none(),
            "stale v{old_ver} icon cache entry must automatically miss under v5"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn disk_icon_cache_invalidates_on_mtime_or_size_change() {
    let dir = unique_test_dir("invalidate");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    // Pure key part sensitivity: mtime, size, icon_tiles, target_px, path normalization.
    let k1 = IconCacheKey::from_file_parts(r"C:\Apps\Demo.exe", 1000, 500, 256, true);
    let k1_case = IconCacheKey::from_file_parts(r"c:\apps\demo.exe", 1000, 500, 256, true);
    let k_mtime = IconCacheKey::from_file_parts(r"C:\Apps\Demo.exe", 1001, 500, 256, true);
    let k_size = IconCacheKey::from_file_parts(r"C:\Apps\Demo.exe", 1000, 501, 256, true);
    let k_tiles = IconCacheKey::from_file_parts(r"C:\Apps\Demo.exe", 1000, 500, 256, false);
    let k_px = IconCacheKey::from_file_parts(r"C:\Apps\Demo.exe", 1000, 500, 128, true);

    assert_eq!(k1, k1_case, "path hash must be ASCII case-insensitive");
    assert_ne!(k1, k_mtime, "mtime change must invalidate cache key");
    assert_ne!(k1, k_size, "file size change must invalidate cache key");
    assert_ne!(k1, k_tiles, "icon_tiles toggle must invalidate cache key");
    assert_ne!(k1, k_px, "target_px change must invalidate cache key");

    // Live file modification test: writing new size invalidates cache lookup automatically.
    let cache = DiskIconCache::new(dir.join("cache"));
    let exe_stub = dir.join("fake_app.exe");
    fs::write(&exe_stub, b"v1-binary").expect("write v1");
    let key_v1 = IconCacheKey::for_path(&exe_stub, 64, true);
    let icon_v1 = StraightIconRgba {
        width: 64,
        height: 64,
        pixels: vec![42u8; 64 * 64 * 4],
    };
    cache.write_straight(key_v1, &icon_v1).unwrap();
    assert_eq!(cache.read_straight(key_v1), Some(icon_v1));

    fs::write(&exe_stub, b"v2-updated-binary-payload").expect("write v2");
    let key_v2 = IconCacheKey::for_path(&exe_stub, 64, true);
    assert_ne!(key_v1, key_v2, "updated file must produce a new cache key");
    assert!(
        cache.read_straight(key_v2).is_none(),
        "stale v1 icon must NOT match updated v2 file"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn disk_icon_cache_warm_read_16_dock_icons_under_15ms() {
    let dir = unique_test_dir("warm-speed");
    let _ = fs::remove_dir_all(&dir);
    let cache = DiskIconCache::new(dir.clone());

    let mut keys = Vec::with_capacity(16);
    let sample = StraightIconRgba {
        width: DOCK_ICON_SIZE,
        height: DOCK_ICON_SIZE,
        pixels: vec![0x77; (DOCK_ICON_SIZE * DOCK_ICON_SIZE * 4) as usize],
    };
    for i in 0..16u32 {
        let k = IconCacheKey::from_file_parts(
            &format!(r"C:\Apps\DockApp{i}\app{i}.exe"),
            1_700_000_000_000_000_000 + u128::from(i),
            100_000 + u64::from(i),
            DOCK_ICON_SIZE,
            true,
        );
        cache.write_straight(k, &sample).expect("seed icon");
        keys.push(k);
    }

    // Prime OS file cache once, then measure warm read of all 16 x 256x256 Dock icons.
    for &k in &keys {
        assert!(cache.read_straight(k).is_some());
    }
    let start = Instant::now();
    let mut total_bytes = 0usize;
    for &k in &keys {
        let icon = cache.read_straight(k).expect("warm icon hit");
        assert_eq!((icon.width, icon.height), (DOCK_ICON_SIZE, DOCK_ICON_SIZE));
        total_bytes += icon.pixels.len();
    }
    let elapsed = start.elapsed();
    assert_eq!(total_bytes, 16 * (DOCK_ICON_SIZE * DOCK_ICON_SIZE * 4) as usize);
    assert!(
        elapsed < Duration::from_millis(15),
        "warm read of 16x256px Dock icons took {:?} (budget < 15ms)",
        elapsed
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_dock_icon_loader_returns_placeholder_on_miss_persists_and_hits_warm_cache() {
    let _gui_serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let notepad = PathBuf::from(r"C:\Windows\System32\notepad.exe");
    if !notepad.exists() {
        return;
    }

    let dir = unique_test_dir("async-loader");
    let _ = fs::remove_dir_all(&dir);
    let loader = AsyncDockIconLoader::start_with_cache(DiskIconCache::new(dir.clone()));

    let woke = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let woke_flag = Arc::clone(&woke);
    loader.set_on_ready_wake(Arc::new(move || {
        woke_flag.store(true, Ordering::Release);
    }));

    let entry = DockAppEntry {
        app_id: "test.notepad".into(),
        title: "Notepad".into(),
        exe_path: Some(notepad),
        launch_path: None,
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 0,
    };

    // Cold call must return immediately with built-in placeholder (no blocking COM on caller).
    let t0 = Instant::now();
    let first = loader.resolve_or_enqueue_app(&entry, DOCK_ICON_SIZE, true, None, 1);
    let cold_lookup_elapsed = t0.elapsed();
    match first {
        DockIconLookup::Pending(ph) => {
            assert_eq!(ph.width, crate::icons::DEFAULT_PLACEHOLDER_ICON_SIZE);
            assert_eq!(ph.height, crate::icons::DEFAULT_PLACEHOLDER_ICON_SIZE);
        }
        DockIconLookup::Hit(_) => panic!("cold empty cache must return Pending placeholder"),
    }
    assert!(
        cold_lookup_elapsed < Duration::from_millis(50),
        "cold lookup must be non-blocking, took {:?}",
        cold_lookup_elapsed
    );

    // Wait for background STA COM worker to extract, persist, and publish over mpsc.
    let mut received = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(item) = loader.drain_ready().into_iter().next() {
            received = Some(item);
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }

    let ready = received.expect("STA worker must deliver extracted icon over mpsc");
    assert!(woke.load(Ordering::Acquire), "wake callback must have fired");
    assert_eq!(
        ready.kind,
        DockIconReadyKind::App {
            app_id: "test.notepad".into(),
            style_hash: 1,
        }
    );
    let extracted = ready.icon.expect("notepad icon extraction must succeed");
    assert_eq!((extracted.width, extracted.height), (DOCK_ICON_SIZE, DOCK_ICON_SIZE));

    // Second lookup must hit the binary disk cache immediately with identical bytes!
    let second = loader.resolve_or_enqueue_app(&entry, DOCK_ICON_SIZE, true, None, 1);
    match second {
        DockIconLookup::Hit(cached) => {
            assert_eq!(cached, extracted);
        }
        DockIconLookup::Pending(_) => panic!("persisted icon must hit warm disk cache"),
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_dock_icon_loader_handles_virtual_apps_launcher_and_recycle_bin() {
    let _gui_serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = unique_test_dir("async-special");
    let _ = fs::remove_dir_all(&dir);
    let loader = AsyncDockIconLoader::start_with_cache(DiskIconCache::new(dir.clone()));

    let apps_entry = DockAppEntry {
        app_id: APPS_LAUNCHER_APP_ID.into(),
        title: "Apps".into(),
        exe_path: None,
        launch_path: Some(PathBuf::from(APPS_LAUNCHER_APP_ID)),
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 0,
    };

    assert!(matches!(
        loader.resolve_or_enqueue_app(&apps_entry, DOCK_ICON_SIZE, true, None, 7),
        DockIconLookup::Pending(_)
    ));
    assert!(matches!(
        loader.resolve_or_enqueue_recycle_bin(true, DOCK_ICON_SIZE),
        DockIconLookup::Pending(_)
    ));

    let mut got_apps = false;
    let mut got_trash = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !(got_apps && got_trash) {
        for item in loader.drain_ready() {
            match item.kind {
                DockIconReadyKind::App { ref app_id, .. } if app_id == APPS_LAUNCHER_APP_ID => {
                    let ic = item.icon.expect("apps launcher icon");
                    assert_eq!((ic.width, ic.height), (DOCK_ICON_SIZE, DOCK_ICON_SIZE));
                    got_apps = true;
                }
                DockIconReadyKind::RecycleBin { is_empty: true } => {
                    let ic = item.icon.expect("recycle bin icon");
                    assert!(ic.width >= 32 && ic.height >= 32);
                    got_trash = true;
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(got_apps && got_trash, "both virtual & recycle icons must complete");

    // Warm hits after persistence.
    assert!(matches!(
        loader.resolve_or_enqueue_app(&apps_entry, DOCK_ICON_SIZE, true, None, 7),
        DockIconLookup::Hit(_)
    ));
    assert!(matches!(
        loader.resolve_or_enqueue_recycle_bin(true, DOCK_ICON_SIZE),
        DockIconLookup::Hit(_)
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_dock_icon_loader_handles_cjk_launch_paths_without_stalling_subsequent_jobs() {
    let _gui_serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let notepad = PathBuf::from(r"C:\Windows\System32\notepad.exe");
    if !notepad.exists() {
        return;
    }

    let dir = unique_test_dir("async-cjk");
    let _ = fs::remove_dir_all(&dir);
    let loader = AsyncDockIconLoader::start_with_cache(DiskIconCache::new(dir.clone()));

    let apps_entry = DockAppEntry {
        app_id: APPS_LAUNCHER_APP_ID.into(),
        title: "Apps".into(),
        exe_path: None,
        launch_path: Some(PathBuf::from(APPS_LAUNCHER_APP_ID)),
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 0,
    };
    let cjk_entry = DockAppEntry {
        app_id: "test.cjk.qq".into(),
        title: "QQ".into(),
        exe_path: Some(notepad),
        launch_path: Some(PathBuf::from(
            r"C:\Users\张三丰\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\QQ.lnk",
        )),
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 0,
    };
    let folder_path = Path::new(r"C:\Windows");

    assert!(matches!(
        loader.resolve_or_enqueue_app(&apps_entry, DOCK_ICON_SIZE, true, None, 1),
        DockIconLookup::Pending(_)
    ));
    assert!(matches!(
        loader.resolve_or_enqueue_app(&cjk_entry, DOCK_ICON_SIZE, true, None, 2),
        DockIconLookup::Pending(_)
    ));
    assert!(matches!(
        loader.resolve_or_enqueue_folder("downloads", folder_path, DOCK_ICON_SIZE),
        DockIconLookup::Pending(_)
    ));
    assert!(matches!(
        loader.resolve_or_enqueue_recycle_bin(true, DOCK_ICON_SIZE),
        DockIconLookup::Pending(_)
    ));

    let mut got_apps = false;
    let mut got_cjk = false;
    let mut got_folder = false;
    let mut got_trash = false;
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline && !(got_apps && got_cjk && got_folder && got_trash) {
        for item in loader.drain_ready() {
            match item.kind {
                DockIconReadyKind::App { ref app_id, .. } if app_id == APPS_LAUNCHER_APP_ID => {
                    assert!(item.icon.is_some());
                    got_apps = true;
                }
                DockIconReadyKind::App { ref app_id, .. } if app_id == "test.cjk.qq" => {
                    let ic = item.icon.expect("CJK path fallback must produce notepad icon");
                    assert_eq!((ic.width, ic.height), (DOCK_ICON_SIZE, DOCK_ICON_SIZE));
                    got_cjk = true;
                }
                DockIconReadyKind::Folder { ref key } if key == "downloads" => {
                    let ic = item.icon.expect("folder icon");
                    assert!(ic.width >= 32 && ic.height >= 32);
                    got_folder = true;
                }
                DockIconReadyKind::RecycleBin { is_empty: true } => {
                    let ic = item.icon.expect("recycle bin icon");
                    assert!(ic.width >= 32 && ic.height >= 32);
                    got_trash = true;
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(5));
    }

    assert!(
        got_apps && got_cjk && got_folder && got_trash,
        "all 4 jobs (apps={got_apps}, cjk={got_cjk}, folder={got_folder}, trash={got_trash}) must finish"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_dock_icon_loader_wakes_immediately_when_ready_items_precede_wake_registration() {
    let _gui_serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = unique_test_dir("async-early-wake");
    let _ = fs::remove_dir_all(&dir);
    let loader = AsyncDockIconLoader::start_with_cache(DiskIconCache::new(dir.clone()));

    let apps_entry = DockAppEntry {
        app_id: APPS_LAUNCHER_APP_ID.into(),
        title: "Apps".into(),
        exe_path: None,
        launch_path: Some(PathBuf::from(APPS_LAUNCHER_APP_ID)),
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 0,
    };
    assert!(matches!(
        loader.resolve_or_enqueue_app(&apps_entry, DOCK_ICON_SIZE, true, None, 11),
        DockIconLookup::Pending(_)
    ));

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && loader.ready_count.load(Ordering::Acquire) == 0 {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        loader.ready_count.load(Ordering::Acquire) > 0,
        "worker must push ready item before wake callback registration"
    );

    let woke = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let woke_flag = Arc::clone(&woke);
    loader.set_on_ready_wake(Arc::new(move || {
        woke_flag.store(true, Ordering::Release);
    }));
    assert!(
        woke.load(Ordering::Acquire),
        "set_on_ready_wake must immediately invoke wake callback when ready items are already queued"
    );

    let drained = loader.drain_ready();
    assert_eq!(drained.len(), 1);
    assert_eq!(loader.ready_count.load(Ordering::Acquire), 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_dock_icon_loader_panic_isolation_preserves_worker_for_subsequent_jobs() {
    let _gui_serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = unique_test_dir("async-panic-isolation");
    let _ = fs::remove_dir_all(&dir);
    let loader = AsyncDockIconLoader::start_with_cache(DiskIconCache::new(dir.clone()));

    loader.enqueue_panic_probe_for_test("panic.probe", 99);
    let apps_entry = DockAppEntry {
        app_id: APPS_LAUNCHER_APP_ID.into(),
        title: "Apps".into(),
        exe_path: None,
        launch_path: Some(PathBuf::from(APPS_LAUNCHER_APP_ID)),
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 0,
    };
    assert!(matches!(
        loader.resolve_or_enqueue_app(&apps_entry, DOCK_ICON_SIZE, true, None, 100),
        DockIconLookup::Pending(_)
    ));

    let mut saw_panic_none = false;
    let mut saw_apps_icon = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !(saw_panic_none && saw_apps_icon) {
        for item in loader.drain_ready() {
            match item.kind {
                DockIconReadyKind::App { ref app_id, .. } if app_id == "panic.probe" => {
                    assert!(item.icon.is_none(), "panicking job must emit icon: None");
                    saw_panic_none = true;
                }
                DockIconReadyKind::App { ref app_id, .. } if app_id == APPS_LAUNCHER_APP_ID => {
                    assert!(item.icon.is_some(), "worker must survive panic for subsequent jobs");
                    saw_apps_icon = true;
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(5));
    }

    assert!(saw_panic_none && saw_apps_icon);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn launcher_icon_cache_keys_are_deterministic_and_invalidate_on_source_change() {
    let dir = unique_test_dir("launcher-key");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("Tool.exe");
    fs::write(&exe, b"MZ01").unwrap();

    let k1 = IconCacheKey::for_launcher_paths("App.Tool", Some(&exe), Some(&exe), 128);
    let k1_case = IconCacheKey::for_launcher_paths("app.tool", Some(&exe), None, 128);
    assert_eq!(k1, k1_case, "identical icon/launch path must dedupe case-insensitively");

    fs::write(&exe, b"MZ01-updated-size").unwrap();
    let k2 = IconCacheKey::for_launcher_paths("App.Tool", Some(&exe), Some(&exe), 128);
    assert_ne!(k1, k2, "file size change must invalidate launcher disk cache key");

    let u1 = IconCacheKey::for_launcher_uwp("uwp:demo", "Vendor.Demo_123!App", 128);
    let u2 = IconCacheKey::for_launcher_uwp("UWP:DEMO", "vendor.demo_123!app", 128);
    let u3 = IconCacheKey::for_launcher_uwp("uwp:demo", "Vendor.Other_123!App", 128);
    assert_eq!(u1, u2);
    assert_ne!(u1, u3);

    // Icon mask style (Native vs Light tile vs Dark tile) must produce distinct launcher cache keys.
    let k_native = IconCacheKey::for_launcher_paths_with_style("App.Tool", Some(&exe), None, 128, false, false);
    let k_native_dark_ignored = IconCacheKey::for_launcher_paths_with_style("App.Tool", Some(&exe), None, 128, false, true);
    let k_light = IconCacheKey::for_launcher_paths_with_style("App.Tool", Some(&exe), None, 128, true, false);
    let k_dark = IconCacheKey::for_launcher_paths_with_style("App.Tool", Some(&exe), None, 128, true, true);
    assert_eq!(k_native, k_native_dark_ignored);
    assert_ne!(k_native, k_light);
    assert_ne!(k_native, k_dark);
    assert_ne!(k_light, k_dark);

    let u_native = IconCacheKey::for_launcher_uwp_with_style("uwp:demo", "Vendor.Demo_123!App", 128, false, false);
    let u_light = IconCacheKey::for_launcher_uwp_with_style("uwp:demo", "Vendor.Demo_123!App", 128, true, false);
    let u_dark = IconCacheKey::for_launcher_uwp_with_style("uwp:demo", "Vendor.Demo_123!App", 128, true, true);
    assert_eq!(u1, u_native);
    assert_ne!(u_native, u_light);
    assert_ne!(u_native, u_dark);
    assert_ne!(u_light, u_dark);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn byte_bounded_lru_cache_enforces_hard_byte_ceiling_and_lru_eviction() {
    assert_eq!(DEFAULT_THUMBNAIL_LRU_MAX_BYTES, 20 * 1024 * 1024);

    // Budget = 2 icons of 16x16 RGBA (1024 bytes each => 2048 bytes total).
    let mut lru = ByteBoundedLruCache::new(2048);
    let mk_icon = |fill: u8| StraightIconRgba {
        width: 16,
        height: 16,
        pixels: vec![fill; 16 * 16 * 4],
    };
    let k1 = IconCacheKey(1);
    let k2 = IconCacheKey(2);
    let k3 = IconCacheKey(3);

    lru.insert(k1, mk_icon(1));
    lru.insert(k2, mk_icon(2));
    assert_eq!(lru.current_bytes(), 2048);
    assert_eq!(lru.len(), 2);

    // Touch k1 so k2 becomes the least-recently-used item.
    assert_eq!(lru.get_cloned(k1).unwrap().pixels[0], 1);

    // Inserting k3 must evict k2 (not k1) and stay strictly <= 2048 bytes.
    lru.insert(k3, mk_icon(3));
    assert!(lru.current_bytes() <= lru.max_bytes());
    assert_eq!(lru.current_bytes(), 2048);
    assert_eq!(lru.len(), 2);
    assert!(lru.get_cloned(k2).is_none(), "LRU item k2 must be evicted");
    assert_eq!(lru.get_cloned(k1).unwrap().pixels[0], 1);
    assert_eq!(lru.get_cloned(k3).unwrap().pixels[0], 3);

    // Oversized item (> max_bytes) must never breach ceiling.
    let huge = StraightIconRgba {
        width: 32,
        height: 32,
        pixels: vec![9; 32 * 32 * 4],
    };
    lru.insert(IconCacheKey(99), huge);
    assert!(lru.current_bytes() <= lru.max_bytes());
    assert!(lru.get_cloned(IconCacheKey(99)).is_none());
}

#[test]
fn file_thumbnail_loader_deduplicates_extensions_caps_workers_pauses_and_clears_cache() {
    let _gui_serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = unique_test_dir("file-thumbnails");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    // Requesting >2 workers must clamp to MAX_THUMBNAIL_WORKERS (2).
    let loader = FileThumbnailLoader::start_with_config(
        DiskIconCache::new(dir.join("disk")),
        DEFAULT_THUMBNAIL_LRU_MAX_BYTES,
        8,
    );
    assert_eq!(loader.worker_count(), MAX_THUMBNAIL_WORKERS);
    assert_eq!(loader.memory_limit_bytes(), DEFAULT_THUMBNAIL_LRU_MAX_BYTES);

    // Extension keys normalize leading dots and casing identically.
    let ext_a = IconCacheKey::for_file_extension(".TXT", 32);
    let ext_b = IconCacheKey::for_file_extension("txt", 32);
    let ext_c = IconCacheKey::for_file_extension("  .Txt ", 32);
    assert_eq!(ext_a, ext_b);
    assert_eq!(ext_b, ext_c);

    // Paused submissions must not enqueue new jobs on cache miss.
    loader.pause_submissions(true);
    assert!(loader.is_submissions_paused());
    assert_eq!(
        loader.resolve_or_enqueue_folder(48),
        FileIconLookup::Pending
    );
    assert_eq!(loader.in_flight_len(), 0);
    loader.pause_submissions(false);

    // Enqueue duplicate extension variants + folder + recycle bin + real PNG thumbnail.
    let mut px = Vec::with_capacity(96 * 48 * 4);
    for y in 0..48u8 {
        for x in 0..96u8 {
            px.extend_from_slice(&[x.saturating_mul(2), y.saturating_mul(4), 210, 255]);
        }
    }
    let png = crate::encode_rgba_png_wic(96, 48, &px).expect("encode test PNG");
    let img_path = dir.join("sample_thumb.png");
    fs::write(&img_path, png).expect("write test PNG");

    let woke = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let woke_flag = Arc::clone(&woke);
    loader.set_on_ready_wake(Arc::new(move || {
        woke_flag.store(true, Ordering::Release);
    }));

    assert_eq!(
        loader.resolve_or_enqueue_extension(".TXT", 32),
        FileIconLookup::Pending
    );
    assert_eq!(
        loader.resolve_or_enqueue_extension("txt", 32),
        FileIconLookup::Pending
    );
    assert_eq!(
        loader.resolve_or_enqueue_folder(48),
        FileIconLookup::Pending
    );
    assert_eq!(
        loader.resolve_or_enqueue_recycle_bin(true, 48),
        FileIconLookup::Pending
    );
    assert_eq!(
        loader.resolve_or_enqueue_thumbnail(&img_path, 42, 64),
        FileIconLookup::Pending
    );

    let mut ready_items = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline && ready_items.len() < 4 {
        ready_items.extend(loader.drain_ready());
        thread::sleep(Duration::from_millis(5));
    }
    assert!(woke.load(Ordering::Acquire));
    assert!(
        ready_items.len() >= 4,
        "expected extension, folder, recycle bin, and thumbnail results, got {}",
        ready_items.len()
    );
    assert!(
        ready_items.iter().all(|item| item.icon.is_some()),
        "all 4 requests should decode successfully"
    );

    // Extension variants hit memory LRU immediately even while submissions are paused.
    loader.pause_submissions(true);
    assert!(matches!(
        loader.resolve_or_enqueue_extension("TXT", 32),
        FileIconLookup::Hit(_)
    ));
    assert!(matches!(
        loader.resolve_or_enqueue_extension(".txt", 32),
        FileIconLookup::Hit(_)
    ));
    assert!(matches!(
        loader.resolve_or_enqueue_thumbnail(&img_path, 42, 64),
        FileIconLookup::Hit(_)
    ));
    assert!(loader.memory_usage_bytes() > 0);
    assert!(loader.memory_usage_bytes() <= loader.memory_limit_bytes());

    // Clear cache wipes both RAM LRU and segmented disk entries.
    loader.clear_cache();
    assert_eq!(loader.memory_usage_bytes(), 0);
    assert_eq!(loader.memory_entry_count(), 0);
    let thumb_key = IconCacheKey::for_file_thumbnail(&img_path, 42, crate::snap_thumbnail_tier_px(64));
    assert!(loader.disk_cache().read_straight(thumb_key).is_none());
    assert!(loader.segmented_cache().read_straight(thumb_key).is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn snap_thumbnail_tier_px_maps_to_discrete_buckets() {
    assert_eq!(crate::THUMBNAIL_TIERS_PX, [96, 192, 384]);
    assert_eq!(crate::snap_thumbnail_tier_px(0), 96);
    assert_eq!(crate::snap_thumbnail_tier_px(32), 96);
    assert_eq!(crate::snap_thumbnail_tier_px(96), 96);
    assert_eq!(crate::snap_thumbnail_tier_px(97), 192);
    assert_eq!(crate::snap_thumbnail_tier_px(128), 192);
    assert_eq!(crate::snap_thumbnail_tier_px(192), 192);
    assert_eq!(crate::snap_thumbnail_tier_px(193), 384);
    assert_eq!(crate::snap_thumbnail_tier_px(256), 384);
    assert_eq!(crate::snap_thumbnail_tier_px(512), 384);
}

#[test]
fn decode_memory_budget_enforces_contention_and_raii_release() {
    assert_eq!(crate::MAX_DECODE_ALLOC_BYTES, 96 * 1024 * 1024);

    let budget = Arc::new(crate::DecodeMemoryBudget::new(1024));
    assert_eq!(budget.max_bytes(), 1024);
    assert_eq!(budget.in_use_bytes(), 0);

    let p1 = budget.acquire(700);
    assert_eq!(p1.reserved_bytes(), 700);
    assert_eq!(budget.in_use_bytes(), 700);
    assert!(budget.try_acquire(400).is_none(), "must refuse over-budget non-blocking request");

    let p2 = budget.try_acquire(300).expect("fits in remaining 324 bytes");
    assert_eq!(budget.in_use_bytes(), 1000);
    drop(p2);
    assert_eq!(budget.in_use_bytes(), 700);

    // Spawn waiter requiring 600 bytes; must block until p1 drops.
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let acquired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let budget_bg = Arc::clone(&budget);
    let entered_bg = Arc::clone(&entered);
    let acquired_bg = Arc::clone(&acquired);
    let handle = thread::spawn(move || {
        entered_bg.store(true, Ordering::Release);
        let permit = budget_bg.acquire(600);
        acquired_bg.store(true, Ordering::Release);
        assert_eq!(permit.reserved_bytes(), 600);
        thread::sleep(Duration::from_millis(10));
    });

    while !entered.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(2));
    }
    thread::sleep(Duration::from_millis(20));
    assert!(
        !acquired.load(Ordering::Acquire),
        "waiter must remain blocked while budget is held"
    );

    drop(p1);
    handle.join().expect("budget waiter thread should finish cleanly");
    assert!(acquired.load(Ordering::Acquire));
    assert_eq!(budget.in_use_bytes(), 0);

    // Oversized single request clamps to max_bytes instead of deadlocking.
    let oversized = budget.acquire(4096);
    assert_eq!(oversized.reserved_bytes(), 1024);
    drop(oversized);
    assert_eq!(budget.in_use_bytes(), 0);
}

#[test]
fn jpeg_exif_embedded_thumbnail_extraction_letterbox_trim_and_bytes_decode() {
    let dir = unique_test_dir("jpeg-exif-thumb");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    // Encode a 160x120 embedded JPEG thumbnail with 16px black letterbox bars top & bottom.
    let mut rgb = Vec::with_capacity(160 * 120 * 3);
    for y in 0..120u32 {
        for x in 0..160u32 {
            if !(16..104).contains(&y) {
                rgb.extend_from_slice(&[0, 0, 0]);
            } else {
                rgb.extend_from_slice(&[220, (x % 256) as u8, 80]);
            }
        }
    }
    let mut embedded_jpg = Vec::new();
    {
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut embedded_jpg, 95);
        enc.encode(&rgb, 160, 120, image::ExtendedColorType::Rgb8)
            .expect("encode embedded jpeg");
    }

    // Build a synthetic JPEG with APP1 Exif TIFF (LE): IFD0 Orientation=6 + IFD1 thumbnail.
    // TIFF layout:
    //   0..8:   "II" 42 ifd0_off=8
    //   8..26:  IFD0 (1 entry: 0x0112 = 6) + next_ifd_off = 26
    //   26..56: IFD1 (2 entries: 0x0201 = 56, 0x0202 = thumb.len()) + next_ifd_off = 0
    //   56..:   embedded_jpg bytes
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    // IFD0 at offset 8
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112u16.to_le_bytes());
    tiff.extend_from_slice(&3u16.to_le_bytes()); // SHORT
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&6u16.to_le_bytes()); // Rotate 90 CW
    tiff.extend_from_slice(&0u16.to_le_bytes());
    tiff.extend_from_slice(&26u32.to_le_bytes()); // IFD1 offset
    // IFD1 at offset 26
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&0x0201u16.to_le_bytes()); // JPEGInterchangeFormat
    tiff.extend_from_slice(&4u16.to_le_bytes()); // LONG
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&56u32.to_le_bytes());
    tiff.extend_from_slice(&0x0202u16.to_le_bytes()); // JPEGInterchangeFormatLength
    tiff.extend_from_slice(&4u16.to_le_bytes()); // LONG
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&(embedded_jpg.len() as u32).to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(tiff.len(), 56);
    tiff.extend_from_slice(&embedded_jpg);

    let mut app1 = Vec::with_capacity(6 + tiff.len());
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&tiff);
    let mut full_jpeg = Vec::new();
    full_jpeg.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE1]);
    full_jpeg.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
    full_jpeg.extend_from_slice(&app1);
    full_jpeg.extend_from_slice(&[0xFF, 0xD9]);

    let jpg_path = dir.join("camera_photo.jpg");
    fs::write(&jpg_path, &full_jpeg).expect("write synthetic exif jpeg");

    let (extracted, orientation) =
        crate::extract_jpeg_exif_thumbnail_bytes(&jpg_path).expect("extract IFD1 thumbnail");
    assert_eq!(orientation, 6);
    assert_eq!(extracted, embedded_jpg);

    // Fast path at target_px=192 decodes embedded thumbnail, applies Rotate90 (120x160), and
    // trims the 16px symmetric black bars on left/right (resulting width ~88, height 160).
    let fast = crate::decode_photo_file_rgba(&jpg_path, 192).expect("decode via EXIF fast path");
    assert_eq!(fast.height, 160);
    assert!(
        fast.width < 110 && fast.width >= 80,
        "expected black letterbox bars trimmed, got {}x{}",
        fast.width,
        fast.height
    );

    // Public in-memory bytes decoder downscales JPEG via WIC DCT path cleanly.
    let scaled = crate::decode_photo_bytes_rgba(&embedded_jpg, 96).expect("decode bytes");
    assert_eq!((scaled.width, scaled.height), (96, 72));
    assert_eq!(scaled.rgba.len(), 96 * 72 * 4);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn segmented_disk_cache_roundtrip_crc_tail_replay_eviction_and_legacy_cleanup() {
    let dir = unique_test_dir("segmented-cache");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    // Seed legacy .rgba files before open -> startup migration must clean them up.
    fs::write(dir.join("legacy_a.rgba"), b"old-rgba-1").unwrap();
    fs::write(dir.join("legacy_b.rgba"), b"old-rgba-2").unwrap();

    let opaque = StraightIconRgba {
        width: 16,
        height: 16,
        pixels: vec![0xFF; 16 * 16 * 4],
    };
    let mut translucent_px = vec![0x80; 16 * 16 * 4];
    translucent_px[3] = 128;
    let translucent = StraightIconRgba {
        width: 16,
        height: 16,
        pixels: translucent_px,
    };

    let k1 = IconCacheKey(0x1111);
    let k2 = IconCacheKey(0x2222);
    let k3 = IconCacheKey(0x3333);

    {
        let cache = SegmentedDiskCache::open_with_config(dir.clone(), 4, 64 * 1024);
        assert!(!dir.join("legacy_a.rgba").exists(), "legacy .rgba cleaned on open");
        assert!(!dir.join("legacy_b.rgba").exists(), "legacy .rgba cleaned on open");

        cache.write_straight(k1, &opaque).expect("write opaque");
        cache.flush_index().expect("checkpoint index after k1");
        cache.write_straight(k2, &translucent).expect("write translucent after checkpoint");
        assert_eq!(cache.read_straight(k1), Some(opaque.clone()));
        assert_eq!(cache.read_straight(k2), Some(translucent.clone()));

        // Simulate crash mid-write: append half-written garbage record to seg_00000001.pack
        // without flushing index.bin (also rewrite index.bin checkpoint to before k2).
        let seg1 = cache.segment_path(1);
        let mut raw = fs::read(&seg1).expect("read seg1");
        raw.extend_from_slice(&RECORD_MAGIC.to_le_bytes());
        raw.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02]);
        fs::write(&seg1, &raw).expect("append truncated tail");
        // Forget cache without Drop flushing index so reopen exercises tail replay!
        std::mem::forget(cache);
    }

    // Reopen must replay k2 past checkpoint, trim partial tail, and accept fresh k3 cleanly.
    let reopened = SegmentedDiskCache::open_with_config(dir.clone(), 4, 64 * 1024);
    assert_eq!(reopened.read_straight(k1), Some(opaque.clone()));
    assert_eq!(reopened.read_straight(k2), Some(translucent.clone()));
    reopened.write_straight(k3, &opaque).expect("write k3 after tail trim");
    assert_eq!(reopened.read_straight(k3), Some(opaque.clone()));

    // Corrupt a payload byte inside seg_00000001.pack -> CRC32 must reject k1 cleanly.
    let seg1 = reopened.segment_path(1);
    let mut raw = fs::read(&seg1).expect("read seg1 for corruption");
    let target_byte = SEGMENT_HEADER_BYTES + RECORD_HEADER_BYTES + 10;
    raw[target_byte] ^= 0x55;
    fs::write(&seg1, &raw).expect("write corrupted byte");
    assert!(
        reopened.read_straight(k1).is_none(),
        "CRC32 mismatch must reject corrupted record cleanly"
    );

    // Whole-segment eviction: max_segments = 2, small segment size (~900B fits 1 record of 16x16 RGB24).
    let evict_dir = unique_test_dir("segmented-evict");
    let _ = fs::remove_dir_all(&evict_dir);
    let small = SegmentedDiskCache::open_with_config(evict_dir.clone(), 2, 900);
    for i in 1..=5u128 {
        small
            .write_straight(IconCacheKey(i), &opaque)
            .expect("write rolling segment entry");
    }
    assert!(small.segment_count() <= 2, "must cap segment files to <= 2");
    assert!(!small.segment_path(1).exists(), "oldest segment 1 must be deleted");
    assert!(!small.segment_path(2).exists(), "oldest segment 2 must be deleted");
    assert!(small.read_straight(IconCacheKey(1)).is_none(), "evicted key 1 must miss");
    assert_eq!(small.read_straight(IconCacheKey(5)), Some(opaque));

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&evict_dir);
}

#[test]
fn file_thumbnail_loader_viewport_window_prunes_offscreen_and_sorts_by_distance() {
    let dir = unique_test_dir("viewport-priority");
    let _ = fs::remove_dir_all(&dir);
    let loader = FileThumbnailLoader::start_with_config(
        DiskIconCache::new(dir.join("disk")),
        DEFAULT_THUMBNAIL_LRU_MAX_BYTES,
        1,
    );

    let p_far = PathBuf::from(r"C:\Photos\far.jpg");
    let p_mid = PathBuf::from(r"C:\Photos\mid.jpg");
    let p_near = PathBuf::from(r"C:\Photos\near.jpg");
    let p_gone = PathBuf::from(r"C:\Photos\scrolled_away.jpg");

    loader.push_pending_thumbnail_for_test(p_far.clone(), 1, 128, 50);
    loader.push_pending_thumbnail_for_test(p_mid.clone(), 2, 128, 12);
    loader.push_pending_thumbnail_for_test(p_near.clone(), 3, 64, 2);
    loader.push_pending_thumbnail_for_test(p_gone.clone(), 4, 256, 0);
    assert_eq!(loader.in_flight_len(), 4);

    let active: std::collections::HashSet<PathBuf> =
        [p_mid.clone(), p_near.clone()].into_iter().collect();
    loader.update_viewport_window(&active);

    // Scrolled-away far & gone paths must be dropped from both pending queue and in_flight,
    // and surviving visible jobs must be ordered by ascending distance_from_viewport.
    let remaining = loader.snapshot_pending_thumbnails_for_test();
    assert_eq!(remaining, vec![(p_near, 2), (p_mid, 12)]);
    assert_eq!(loader.in_flight_len(), 2);

    let _ = fs::remove_dir_all(&dir);
}
