use super::*;

#[test]
fn spotlight_icon_lru_evicts_oldest_beyond_capacity_and_clears() {
    let mut lru = SpotlightIconLru::new(SPOTLIGHT_ICON_LRU_CAPACITY);
    assert_eq!(SPOTLIGHT_ICON_LRU_CAPACITY, 32);
    for i in 0..SPOTLIGHT_ICON_LRU_CAPACITY {
        lru.insert(format!("app-{i}"), Pixels::new(), true);
    }
    assert_eq!(lru.entries.len(), 32);

    // Touch `app-0` so `app-1` becomes the least recently used entry.
    assert!(lru.get("app-0").is_some());
    lru.insert("app-32".into(), Pixels::new(), true);
    assert_eq!(lru.entries.len(), 32);
    assert!(lru.get("app-0").is_some(), "recently touched key must stay");
    assert!(lru.get("app-1").is_none(), "oldest unaccessed key must evict");
    assert!(lru.get("app-32").is_some());

    lru.clear();
    assert!(lru.entries.is_empty());
}

#[test]
fn ui_icon_store_prunes_dead_dock_and_tray_pixels_on_one_for_one_replacement() {
    let store = UiIconStore::default();
    let mk_dock = |id: &str| DockAppEntry {
        app_id: id.into(),
        title: id.into(),
        exe_path: None,
        launch_path: None,
        hwnds: Vec::new(),
        windows: Vec::new(),
        is_pinned: false,
        is_running: true,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 1,
    };
    let mk_tray = |id: &str| TrayIconEntry {
        id: id.into(),
        hwnd: 0,
        uid: 1,
        callback_message: 0,
        version: 0,
        exe_name: String::new(),
        tooltip: id.into(),
        icon: None,
        guid: None,
        is_visible: true,
        is_promoted: true,
        frame_hash: 0,
        frame_revision: 0,
        is_blank_frame: false,
        is_blinking: false,
        source_toolbar_hwnd: 0,
        toolbar_command_id: 0,
    };

    let _ = store.build_dock_items(&[mk_dock("a"), mk_dock("b"), mk_dock("c")]);
    assert_eq!(store.dock_pixels.lock().unwrap().len(), 3);
    // 1-for-1 swap (`len == 3`) and expansion (`len == 4`) must immediately evict `"c"` and `"d"`.
    let _ = store.build_dock_items(&[mk_dock("a"), mk_dock("b"), mk_dock("d")]);
    {
        let guard = store.dock_pixels.lock().unwrap();
        assert_eq!(guard.len(), 3);
        assert!(!guard.contains_key("c"));
        assert!(guard.contains_key("d"));
    }
    let _ = store.build_dock_items(&[mk_dock("a"), mk_dock("b"), mk_dock("e"), mk_dock("f")]);
    {
        let guard = store.dock_pixels.lock().unwrap();
        assert_eq!(guard.len(), 4);
        assert!(!guard.contains_key("d"));
    }
    let many: Vec<_> = (0..100).map(|n| mk_dock(&format!("app-{n}"))).collect();
    assert_eq!(store.build_dock_items(&many).len(), many.len());
    assert_eq!(store.dock_pixels.lock().unwrap().len(), 96);
    store.build_dock_items(&[]);
    assert!(store.dock_pixels.lock().unwrap().is_empty());

    let _ = store.build_tray_items(&[mk_tray("t1"), mk_tray("t2"), mk_tray("t3")]);
    assert_eq!(store.tray_pixel_cache_len(), 3);
    let _ = store.build_tray_items(&[mk_tray("t1"), mk_tray("t2"), mk_tray("t4")]);
    assert_eq!(store.tray_pixel_cache_len(), 3);
    assert!(store.tray_pixel_signature((0, 1), "t3").is_none());
    assert!(store.tray_pixel_signature((0, 1), "t4").is_some());
}

#[test]
fn launcher_icon_lru_retains_large_catalog_and_evicts_least_recently_used() {
    const { assert!(APPS_LAUNCHER_ICON_CACHE_CAPACITY == 192) };
    const { assert!(APPS_LAUNCHER_IDLE_RETAIN_ICONS == 80) };
    let mut lru = LauncherIconLru::new(3);
    lru.insert("a".into(), 2, 2, vec![1; 16], None);
    lru.insert("b".into(), 2, 2, vec![2; 16], None);
    lru.insert("c".into(), 2, 2, vec![3; 16], None);
    // Touch "a" so "b" becomes least-recently-used.
    assert!(lru.get("a").is_some());
    lru.insert("d".into(), 2, 2, vec![4; 16], None);
    assert!(lru.get("a").is_some());
    assert!(lru.get("b").is_none());
    assert!(lru.get("c").is_some());
    assert!(lru.get("d").is_some());
}

#[test]
fn launcher_icon_lru_serves_prebuilt_mips_without_rebuilding() {
    let mips = shell_ui::build_straight_rgba_mip_payload(2, 2, vec![200; 16]);
    assert!(mips.is_some(), "2x2 straight RGBA must produce a mip chain");
    let mut lru = LauncherIconLru::new(4);
    lru.insert("app".into(), 2, 2, vec![200; 16], mips.clone());
    let served = lru.get_mips("app").expect("prebuilt mips cached");
    assert!(
        std::sync::Arc::ptr_eq(&served, mips.as_ref().unwrap()),
        "reopening Apps Launcher must reuse the cached mip chain instead of regenerating it"
    );
    assert!(lru.get_mips("missing").is_none());
}

#[test]
fn launcher_icon_lru_trim_to_evicts_oldest_and_preserves_mru() {
    let mut lru = LauncherIconLru::new(APPS_LAUNCHER_ICON_CACHE_CAPACITY);
    for i in 0..8 {
        lru.insert(format!("app-{i}"), 2, 2, vec![i as u8; 16], None);
    }
    // Touch `app-0` and `app-2` so they become most recently used alongside `app-7`.
    assert!(lru.get("app-0").is_some());
    assert!(lru.get("app-2").is_some());

    // No-op when `max_entries >= len`.
    assert_eq!(lru.trim_to(8), 0);
    assert_eq!(lru.len(), 8);

    // Trim down to 3 entries: `app-7`, `app-0`, and `app-2` must survive; `1,3,4,5,6` evict.
    assert_eq!(lru.trim_to(3), 5);
    assert_eq!(lru.len(), 3);
    assert!(lru.get("app-0").is_some());
    assert!(lru.get("app-2").is_some());
    assert!(lru.get("app-7").is_some());
    for evicted in ["app-1", "app-3", "app-4", "app-5", "app-6"] {
        assert!(lru.get(evicted).is_none(), "{evicted} should have been evicted");
    }

    // Trimming to 0 clears everything cleanly.
    assert_eq!(lru.trim_to(0), 3);
    assert_eq!(lru.len(), 0);
    assert_eq!(lru.trim_to(0), 0);
}

#[test]
fn launcher_icon_priority_protects_page_one_and_disk_cache_warms_without_com() {
    use shell_win32::{AsyncDockIconLoader, DiskIconCache, IconCacheKey, StraightIconRgba};

    let dir = std::env::temp_dir().join(format!(
        "rune_launcher_disk_warm_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let disk = DiskIconCache::new(dir.clone());
    let fake_exe = dir.join("demo.exe");
    fs::create_dir_all(&dir).unwrap();
    fs::write(&fake_exe, b"MZ").unwrap();

    let key = IconCacheKey::for_launcher_paths("app-page1-0", Some(&fake_exe), None, 128);
    let cached_img = StraightIconRgba {
        width: 128,
        height: 128,
        pixels: vec![0x99; 128 * 128 * 4],
    };
    disk.write_straight(key, &cached_img)
        .expect("write launcher disk cache entry");

    let loader = Arc::new(AsyncDockIconLoader::start_with_cache(disk));
    let store = UiIconStore::with_async_loader(loader);

    // Cold RAM cache must warm immediately from disk cache without COM extraction.
    assert!(store.get_cached_launcher_icon_mips("app-page1-0").is_none());
    assert!(store.try_warm_launcher_icon_from_disk(
        "app-page1-0",
        Some(&fake_exe),
        None,
        None,
    ));
    assert!(store.get_cached_launcher_icon_mips("app-page1-0").is_some());

    // Populate additional icons in forward order, then protect Page 1 IDs ahead of tail pages.
    let mut ids = vec!["app-page1-0".to_string()];
    for i in 1..20 {
        let id = format!("app-page-tail-{i}");
        let k = IconCacheKey::for_launcher_uwp(&id, &format!("Pkg.{i}!App"), 128);
        let d = DiskIconCache::new(dir.clone());
        let _ = d.write_straight(k, &cached_img);
        assert!(store.try_warm_launcher_icon_from_disk(
            &id,
            None,
            None,
            Some(&format!("Pkg.{i}!App")),
        ));
        ids.push(id);
    }
    store.prioritize_launcher_icon_lru(&ids);
    assert_eq!(store.trim_launcher_icons_to(5), 15);
    assert!(
        store.get_cached_launcher_icon_mips("app-page1-0").is_some(),
        "Page 1 tile 0 must survive LRU trim ahead of tail pages"
    );
    assert!(
        store.get_cached_launcher_icon_mips("app-page-tail-19").is_none(),
        "tail page tile must evict before Page 1"
    );

    // Changing Dock's icon mask style (`原生图标` -> `亮色背景` -> `暗色背景`) must clear RAM cache,
    // bump invalidation epoch, and prevent stale cross-style disk hits.
    assert_eq!(store.launcher_tile_style(), (false, false));
    let epoch0 = store.launcher_icon_epoch();
    assert!(!store.set_launcher_tile_style(false, true), "dark_tiles has no effect when icon_tiles=false");
    assert_eq!(store.launcher_icon_epoch(), epoch0);
    assert!(store.set_launcher_tile_style(true, false));
    assert_eq!(store.launcher_tile_style(), (true, false));
    assert_eq!(store.launcher_icon_epoch(), epoch0 + 1);
    assert!(
        store.get_cached_launcher_icon_mips("app-page1-0").is_none(),
        "style switch must evict cached native icons from RAM"
    );
    assert!(
        !store.try_warm_launcher_icon_from_disk("app-page1-0", Some(&fake_exe), None, None),
        "light-tile mode must not reuse native disk-cached icon"
    );
    let light_key = IconCacheKey::for_launcher_paths_with_style(
        "app-page1-0",
        Some(&fake_exe),
        None,
        128,
        true,
        false,
    );
    DiskIconCache::new(dir.clone())
        .write_straight(light_key, &cached_img)
        .expect("write light tile cache");
    assert!(store.try_warm_launcher_icon_from_disk("app-page1-0", Some(&fake_exe), None, None));
    assert!(store.set_launcher_tile_style(true, true));
    assert_eq!(store.launcher_tile_style(), (true, true));
    assert_eq!(store.launcher_icon_epoch(), epoch0 + 2);
    assert!(store.get_cached_launcher_icon_mips("app-page1-0").is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn decide_app_launch_plan_covers_all_six_shortcut_and_uwp_branches() {
    // 1. Classic `.lnk` without AUMID (present on disk) -> ShellPathThenAumid(None).
    let lnk = Path::new(r"C:\StartMenu\NotepadPlus.lnk");
    assert_eq!(
        decide_app_launch_plan(Some(lnk), None, true),
        AppLaunchPlan::ShellPathThenAumid {
            path: lnk.to_path_buf(),
            fallback_aumid: None,
        }
    );

    // 2. Classic `.lnk` with Win32 PKEY_AppUserModel_ID (VS Code/Chrome, present on disk)
    //    must launch via `.lnk` first and keep AUMID as fallback.
    let vscode = Path::new(r"C:\Users\me\Desktop\Visual Studio Code.lnk");
    assert_eq!(
        decide_app_launch_plan(Some(vscode), Some("Microsoft.VisualStudioCode"), true),
        AppLaunchPlan::ShellPathThenAumid {
            path: vscode.to_path_buf(),
            fallback_aumid: Some("Microsoft.VisualStudioCode".to_string()),
        }
    );

    // 3. Desktop `.lnk` merged with packaged UWP AUMID (present on disk)
    //    must still honor the `.lnk` first with AUMID fallback.
    let term_lnk = Path::new(r"C:\Users\me\Desktop\Terminal.lnk");
    assert_eq!(
        decide_app_launch_plan(
            Some(term_lnk),
            Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
            true
        ),
        AppLaunchPlan::ShellPathThenAumid {
            path: term_lnk.to_path_buf(),
            fallback_aumid: Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".to_string()),
        }
    );

    // 4. Pure UWP virtual `shell:AppsFolder\<AUMID>` path -> AumidThenShellFolder(fallback_path: None).
    let virtual_uwp = Path::new(r"shell:AppsFolder\Microsoft.WindowsStore_8wekyb3d8bbwe!App");
    assert_eq!(
        decide_app_launch_plan(Some(virtual_uwp), None, false),
        AppLaunchPlan::AumidThenShellFolder {
            aumid: "Microsoft.WindowsStore_8wekyb3d8bbwe!App".to_string(),
            fallback_path: None,
        }
    );

    // 5. Missing/stale `.lnk` in recent history + valid AUMID -> AumidThenShellFolder(Some(path)).
    let stale_lnk = Path::new(r"C:\Users\me\Desktop\OldTerminal.lnk");
    assert_eq!(
        decide_app_launch_plan(
            Some(stale_lnk),
            Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
            false
        ),
        AppLaunchPlan::AumidThenShellFolder {
            aumid: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".to_string(),
            fallback_path: Some(stale_lnk.to_path_buf()),
        }
    );

    // 6. Both empty -> Unlaunchable.
    assert_eq!(
        decide_app_launch_plan(None, Some("   "), false),
        AppLaunchPlan::Unlaunchable
    );
    assert_eq!(
        decide_app_launch_plan(Some(Path::new("   ")), None, false),
        AppLaunchPlan::Unlaunchable
    );
}

#[test]
fn ui_icon_store_async_retries_failed_slot_after_entry_enrichment() {
    use shell_win32::{AsyncDockIconLoader, DiskIconCache};
    use std::time::{Duration, Instant};

    let notepad = PathBuf::from(r"C:\Windows\System32\notepad.exe");
    if !notepad.exists() {
        return;
    }

    let dir = std::env::temp_dir().join(format!("rune_icon_store_retry_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let loader = Arc::new(AsyncDockIconLoader::start_with_cache(DiskIconCache::new(
        dir.clone(),
    )));
    let store = UiIconStore::with_async_loader(loader);

    let cold_bad = DockAppEntry {
        app_id: "test.cold.retry".into(),
        title: "MissingOnFrame0".into(),
        exe_path: None,
        launch_path: None,
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 1,
    };

    let items0 = store.build_dock_items_with_options(std::slice::from_ref(&cold_bad), false, None);
    assert_eq!(items0.len(), 1);
    assert!(items0[0].has_icon, "Frame 0 displays procedural placeholder");
    let ph_gen = items0[0].gpu_icon.generation();
    assert!(ph_gen >= 1);

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = store.drain_async_dock_icons();
        if store.dock_slot_is_failed("test.cold.retry") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        store.dock_slot_is_failed("test.cold.retry"),
        "unresolved cold icon must record Failed state rather than staying stuck as Resolved"
    );

    let enriched = DockAppEntry {
        exe_path: Some(notepad),
        is_running: true,
        ..cold_bad
    };
    let items1 = store.build_dock_items_with_options(&[enriched], false, None);
    assert_eq!(items1.len(), 1);

    let mut swapped = false;
    let deadline2 = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline2 {
        if store.drain_async_dock_icons() {
            swapped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    assert!(swapped, "enriched entry must trigger retry and hot-swap real icon");
    assert!(items1[0].gpu_icon.generation() > ph_gen);
    assert!(store.dock_fallback_rgba("test.cold.retry").is_some());
    assert!(store.dock_slot_is_resolved("test.cold.retry"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn idle_trim_evicts_launcher_icons_to_16_invokes_release_cb_and_respects_spotlight_open_state() {
    use std::sync::atomic::AtomicUsize;

    let (runtime, _, _, _, temp_files) = make_test_headless_runtime("idle_trim_spotlight");
    let release_calls = Arc::new(AtomicUsize::new(0));
    let release_calls_cb = Arc::clone(&release_calls);
    runtime.set_apps_launcher_idle_release(Arc::new(move || {
        release_calls_cb.fetch_add(1, Ordering::AcqRel);
    }));

    // Seed `APPS_LAUNCHER_IDLE_RETAIN_ICONS + 8` launcher icons and 3 Spotlight icons.
    {
        let mut cache = runtime.icon_store.launcher_icons.lock().unwrap();
        for i in 0..(APPS_LAUNCHER_IDLE_RETAIN_ICONS + 8) {
            cache.insert(format!("app-{i}"), 2, 2, vec![i as u8; 16], None);
        }
    }
    for i in 0..3 {
        runtime
            .icon_store
            .insert_test_spotlight_icon(&format!("sp-{i}"));
    }
    assert_eq!(runtime.icon_store.spotlight_icon_count(), 3);

    // While Spotlight is open (`spotlight_hwnd != 0`), idle eviction must NOT clear Spotlight icons.
    runtime.set_spotlight_hwnd(0x1234);
    assert!(!runtime.evict_idle_spotlight_icons_if_closed());
    assert_eq!(runtime.icon_store.spotlight_icon_count(), 3);

    runtime.force_apps_launcher_idle_trim_due_now();
    assert_eq!(runtime.poll_due_apps_launcher_icon_trim(), Some(8));
    assert_eq!(
        runtime.icon_store.launcher_icons.lock().unwrap().len(),
        APPS_LAUNCHER_IDLE_RETAIN_ICONS
    );
    assert_eq!(release_calls.load(Ordering::Acquire), 1);
    assert_eq!(
        runtime.icon_store.spotlight_icon_count(),
        3,
        "Spotlight icons must stay cached while Spotlight is open"
    );

    // Once Spotlight closes (`spotlight_hwnd == 0`), idle trim evicts unused Spotlight icons.
    runtime.set_spotlight_hwnd(0);
    runtime.force_apps_launcher_idle_trim_due_now();
    assert_eq!(runtime.poll_due_apps_launcher_icon_trim(), Some(0));
    assert_eq!(release_calls.load(Ordering::Acquire), 2);
    assert_eq!(
        runtime.icon_store.spotlight_icon_count(),
        0,
        "closed Spotlight icons must evict on idle trim"
    );

    for path in temp_files {
        let _ = fs::remove_file(path);
    }
}

#[test]
fn shared_icon_payload_table_deduplicates_separates_same_size_and_prunes_dead() {
    use crate::state::icons::SharedIconPayloadTable;

    let mut table = SharedIconPayloadTable::new();
    let rgba_a = vec![0x42u8; 32 * 32 * 4];
    let mut rgba_b = rgba_a.clone();
    rgba_b[128] ^= 0x01; // Single-bit difference at identical dimensions.

    // Identical RGBA payloads share the exact same Arc<[u8]> allocation.
    let dock_arc = table.intern_rgba(32, 32, rgba_a.clone());
    let launcher_arc = table.intern_rgba(32, 32, rgba_a.clone());
    let spotlight_arc = table.intern_rgba(32, 32, rgba_a.clone());
    assert!(Arc::ptr_eq(&dock_arc, &launcher_arc));
    assert!(Arc::ptr_eq(&dock_arc, &spotlight_arc));
    assert_eq!(table.len(), 1);

    // Different pixels with the same dimensions must NEVER alias.
    let other_arc = table.intern_rgba(32, 32, rgba_b.clone());
    assert!(!Arc::ptr_eq(&dock_arc, &other_arc));
    assert_ne!(dock_arc.as_ref(), other_arc.as_ref());
    assert_eq!(table.len(), 2);

    // Identical mipmap chains also share one Arc<MipmapIconPayload> and reject distinct pixels.
    let mip_dock = table.intern_mipmaps(32, 32, rgba_a.clone()).expect("mip a");
    let mip_launcher = table
        .intern_mipmaps(32, 32, rgba_a)
        .expect("mip a dedup hit");
    let mip_other = table.intern_mipmaps(32, 32, rgba_b).expect("mip b");
    assert!(Arc::ptr_eq(&mip_dock, &mip_launcher));
    assert!(!Arc::ptr_eq(&mip_dock, &mip_other));
    assert_eq!(table.len(), 4);

    // Dropping all strong refs + prune_dead() reclaims every weak slot cleanly.
    drop((dock_arc, launcher_arc, spotlight_arc, other_arc));
    drop((mip_dock, mip_launcher, mip_other));
    table.prune_dead();
    assert_eq!(table.len(), 0);
}

#[test]
fn ui_icon_store_shares_allocations_across_dock_launcher_and_spotlight() {
    use shell_win32::{AsyncDockIconLoader, DiskIconCache, IconCacheKey, StraightIconRgba};

    let dir = std::env::temp_dir().join(format!(
        "rune_icon_dedup_cross_surface_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let fake_exe = dir.join("shared_demo.exe");
    fs::write(&fake_exe, b"MZ").unwrap();

    let mut pixels_128 = vec![0u8; 128 * 128 * 4];
    for (idx, chunk) in pixels_128.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *chunk = [(idx % 251) as u8, ((idx * 7) % 251) as u8, 180, 255];
    }
    let straight_128 = StraightIconRgba {
        width: 128,
        height: 128,
        pixels: pixels_128.clone(),
    };

    let entry = DockAppEntry {
        app_id: "demo.shared.icon".into(),
        title: "SharedDemo".into(),
        exe_path: Some(fake_exe.clone()),
        launch_path: None,
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 1,
    };

    let disk = DiskIconCache::new(dir.clone());
    let dock_key = IconCacheKey::for_dock_entry(&entry, 128, false, None);
    let launcher_key =
        IconCacheKey::for_launcher_paths_with_style(&entry.app_id, Some(&fake_exe), None, 128, false, false);
    disk.write_straight(dock_key, &straight_128).unwrap();
    disk.write_straight(launcher_key, &straight_128).unwrap();

    let loader = Arc::new(AsyncDockIconLoader::start_with_cache(disk));
    let store = UiIconStore::with_async_loader(loader);
    assert_eq!(store.set_dock_icon_resolution(1.0, 48.0, 72.0), 128);

    // 1. Dock loads the 128x128 icon from warm disk cache.
    let dock_items = store.build_dock_items_with_options(std::slice::from_ref(&entry), false, None);
    assert_eq!(dock_items.len(), 1);
    let dock_mips = dock_items[0]
        .gpu_icon
        .snapshot()
        .expect("Dock slot must hold mipmap payload");

    // 2. Launchpad warms the exact same 128x128 icon and must share Dock's Arc<MipmapIconPayload>.
    assert!(store.try_warm_launcher_icon_from_disk(
        &entry.app_id,
        Some(&fake_exe),
        None,
        None,
    ));
    let launcher_mips = store
        .get_cached_launcher_icon_mips(&entry.app_id)
        .expect("Launcher slot must hold mipmap payload");
    assert!(
        Arc::ptr_eq(&dock_mips, &launcher_mips),
        "Dock and Launchpad must share one single Arc<MipmapIconPayload> allocation"
    );

    // 3. Spotlight straight-RGBA Pixels intern through the same SharedIconPayloadTable.
    let rgba_64 = vec![0x7Au8; 64 * 64 * 4];
    let sp_pixels_a = Pixels::new();
    let sp_pixels_b = Pixels::new();
    assert!(store.load_shared_straight_rgba(&sp_pixels_a, 64, 64, rgba_64.clone()));
    assert!(store.load_shared_straight_rgba(&sp_pixels_b, 64, 64, rgba_64.clone()));
    let shared_probe = store.intern_rgba_payload(64, 64, rgba_64);
    assert_eq!(
        Arc::strong_count(&shared_probe),
        3,
        "both Spotlight Pixels handles and probe must share one Arc<[u8]> allocation"
    );

    // Dropping all surfaces and pruning empties the weak table completely.
    drop((dock_items, dock_mips, launcher_mips, sp_pixels_a, sp_pixels_b, shared_probe));
    store.invalidate_all_dock_icons();
    store.invalidate_all_launcher_icons();
    store.clear_spotlight_icons();
    assert_eq!(store.payload_dedup.lock().unwrap().len(), 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dock_icon_resolution_tiers_and_style_hash_invalidate_128_to_256_upgrade() {
    use crate::state::icons::dock_icon_style_hash;
    use shell_win32::{
        AsyncDockIconLoader, DiskIconCache, IconCacheKey, StraightIconRgba,
        icons::dock_icon_target_px,
    };

    // Pure policy cases from T2.2 specification.
    assert_eq!(dock_icon_target_px(1.0, 48.0, 72.0), 128);
    assert_eq!(dock_icon_target_px(1.25, 48.0, 80.0), 128);
    assert_eq!(dock_icon_target_px(1.5, 48.0, 80.0), 128);
    assert_eq!(dock_icon_target_px(1.5, 64.0, 100.0), 256);
    assert_eq!(dock_icon_target_px(2.0, 48.0, 64.0), 256);

    // Style hash must differ between 128 and 256 tiers across native/tiled/custom variants.
    assert_ne!(
        dock_icon_style_hash(false, false, true, 128, None),
        dock_icon_style_hash(false, false, true, 256, None)
    );
    assert_ne!(
        dock_icon_style_hash(true, false, true, 128, None),
        dock_icon_style_hash(true, false, true, 256, None)
    );
    assert_ne!(
        dock_icon_style_hash(true, true, false, 128, Some(Path::new(r"C:\custom.png"))),
        dock_icon_style_hash(true, true, false, 256, Some(Path::new(r"C:\custom.png")))
    );

    // End-to-end DPI upgrade (1.0x -> 2.0x) must replace a cached 128px Dock slot with 256px.
    let dir = std::env::temp_dir().join(format!(
        "rune_icon_dpi_tier_upgrade_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let fake_exe = dir.join("tier_demo.exe");
    fs::write(&fake_exe, b"MZ").unwrap();

    let entry = DockAppEntry {
        app_id: "demo.tier.upgrade".into(),
        title: "TierDemo".into(),
        exe_path: Some(fake_exe),
        launch_path: None,
        hwnds: vec![],
        windows: vec![],
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 1,
    };

    let disk = DiskIconCache::new(dir.clone());
    let key_128 = IconCacheKey::for_dock_entry(&entry, 128, false, None);
    let key_256 = IconCacheKey::for_dock_entry(&entry, 256, false, None);
    assert_ne!(key_128, key_256);
    disk.write_straight(
        key_128,
        &StraightIconRgba {
            width: 128,
            height: 128,
            pixels: vec![0x33; 128 * 128 * 4],
        },
    )
    .unwrap();
    disk.write_straight(
        key_256,
        &StraightIconRgba {
            width: 256,
            height: 256,
            pixels: vec![0xCC; 256 * 256 * 4],
        },
    )
    .unwrap();

    let loader = Arc::new(AsyncDockIconLoader::start_with_cache(disk));
    let store = UiIconStore::with_async_loader(loader);

    // 100% DPI -> 128px tier.
    assert_eq!(store.set_dock_icon_resolution(1.0, 48.0, 72.0), 128);
    assert_eq!(store.dock_icon_target_px(), 128);
    let items_128 = store.build_dock_items_with_options(std::slice::from_ref(&entry), false, None);
    let snap_128 = items_128[0].gpu_icon.snapshot().expect("128px mip payload");
    assert_eq!((snap_128.width, snap_128.height), (128, 128));

    // Switch monitor to 200% DPI -> 256px tier; slot must upgrade in-place and never serve stale 128px.
    assert_eq!(store.set_dock_icon_resolution(2.0, 48.0, 64.0), 256);
    assert_eq!(store.dock_icon_target_px(), 256);
    let items_256 = store.build_dock_items_with_options(&[entry], false, None);
    let snap_256 = items_256[0].gpu_icon.snapshot().expect("256px mip payload");
    assert_eq!((snap_256.width, snap_256.height), (256, 256));

    let _ = fs::remove_dir_all(&dir);
}
