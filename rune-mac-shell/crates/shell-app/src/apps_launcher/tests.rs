use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use shell_ui::{
    AppsLauncherCallbacks, AppsLauncherCategory, AppsLauncherItem, AppsLauncherState, UiLocale,
};
use shell_win32::{AppCategory, MonitorMetrics, SpotlightEntry};

use crate::state::ShellRuntime;

use super::*;

#[test]
fn closing_apps_launcher_releases_catalog_and_ui_item_vectors_and_reopens_cleanly() {
    let mut ctrl = AppsLauncherController::new(true);
    ctrl.catalog = (0..12)
        .map(|i| SpotlightEntry {
            id: format!("app-{i}"),
            title: format!("App {i}"),
            subtitle: String::new(),
            kind: shell_win32::SpotlightItemKind::Application,
            category: AppCategory::Utilities,
            launch_path: Some(PathBuf::from(format!("C:\\Apps\\app-{i}.exe"))),
            hwnd: None,
            command_id: None,
            icon_path: None,
            aumid: None,
        })
        .collect();
    assert_eq!(ctrl.catalog.len(), 12);

    let mut state = AppsLauncherState::new(AppsLauncherCallbacks::default());
    let mut item = AppsLauncherItem::new("app-0", "App 0", AppsLauncherCategory::Utilities);
    item.set_straight_rgba(4, 4, vec![255u8; 4 * 4 * 4]);
    state.set_all_apps(vec![item.clone()]);
    state.set_recent_apps(vec![item.clone()]);
    state.set_filtered_apps(vec![item]);
    assert!(state.is_open);
    assert_eq!(state.all_apps.len(), 1);
    assert_eq!(state.recent_apps.len(), 1);
    assert!(state.filtered_apps.is_some());
    assert!(state.external_filtering);

    ctrl.clear_closed_catalog();
    clear_closed_launcher_state(&mut state);

    assert!(ctrl.catalog.is_empty());
    assert_eq!(ctrl.catalog.capacity(), 0);
    assert!(!state.is_open);
    assert!(state.all_apps.is_empty());
    assert!(state.recent_apps.is_empty());
    assert!(state.filtered_apps.is_none());
    assert!(!state.external_filtering);

    // Reopening repopulates cleanly without stale external filtering flags.
    state.reset_for_open();
    state.set_all_apps(vec![AppsLauncherItem::new(
        "app-reopened",
        "Reopened App",
        AppsLauncherCategory::Productivity,
    )]);
    assert!(state.is_open);
    assert_eq!(state.visible_apps().len(), 1);
    assert_eq!(state.visible_apps()[0].id, "app-reopened");
}

#[test]
fn hydrator_priority_serves_recents_then_scrolled_viewport_then_all_176_items() {
    let mut pending: Vec<LauncherIconMiss> = (0..176)
        .map(|i| LauncherIconMiss {
            grid_idx: Some(i),
            app_id: format!("app-{i}"),
            icon_path: None,
            launch_path: None,
            aumid: None,
        })
        .collect();
    pending.push(LauncherIconMiss {
        grid_idx: None,
        app_id: "recent-0".into(),
        icon_path: None,
        launch_path: None,
        aumid: None,
    });

    // 1. Recent item always wins even when scrolled to bottom (index 162).
    let (pos, prio) = pick_next_hydration_index(&pending, 162).expect("recent item");
    assert!(prio);
    assert_eq!(pending.remove(pos).app_id, "recent-0");

    // 2. While scrolled to bottom (`visible_start = 162`), all 14 bottom items (162..176)
    //    are prioritized immediately ahead of offscreen items 0..161!
    let mut bottom_order = Vec::new();
    for _ in 0..14 {
        let (p, is_prio) = pick_next_hydration_index(&pending, 162).expect("bottom item");
        assert!(is_prio);
        bottom_order.push(pending.remove(p).app_id);
    }
    assert_eq!(bottom_order.first().map(String::as_str), Some("app-162"));
    assert_eq!(bottom_order.last().map(String::as_str), Some("app-175"));

    // 3. Remaining 162 offscreen items still drain completely (zero truncation at 36).
    let mut rest = 0usize;
    while let Some((p, is_prio)) = pick_next_hydration_index(&pending, 162) {
        assert!(!is_prio);
        pending.remove(p);
        rest += 1;
    }
    assert_eq!(rest, 162);
    assert!(pending.is_empty());
}

#[test]
fn hydration_queue_matches_pick_next_hydration_index_across_scroll_changes() {
    let make_items = || {
        let mut items: Vec<LauncherIconMiss> = (0..176)
            .map(|i| LauncherIconMiss {
                grid_idx: Some(i),
                app_id: format!("app-{i}"),
                icon_path: None,
                launch_path: None,
                aumid: None,
            })
            .collect();
        items.push(LauncherIconMiss {
            grid_idx: None,
            app_id: "recent-0".into(),
            icon_path: None,
            launch_path: None,
            aumid: None,
        });
        items.push(LauncherIconMiss {
            grid_idx: None,
            app_id: "recent-1".into(),
            icon_path: None,
            launch_path: None,
            aumid: None,
        });
        items
    };

    let mut reference = make_items();
    let mut queue = super::hydration::HydrationQueue::from_misses(make_items());

    for step in 0..178usize {
        let vis_start = match step {
            0..=5 => 162,
            6..=15 => 20,
            _ => 162,
        };
        let (pos, ref_prio) =
            pick_next_hydration_index(&reference, vis_start).expect("ref item");
        let ref_item = reference.remove(pos);
        let (q_item, q_prio) = queue.pop_next(vis_start).expect("queue item");
        assert_eq!(q_item.app_id, ref_item.app_id, "mismatch at step {step}");
        assert_eq!(q_prio, ref_prio, "priority mismatch at step {step}");
        assert_eq!(queue.is_empty(), reference.is_empty());
    }
    assert!(queue.pop_next(0).is_none());
}

#[test]
fn remap_misses_to_tile_order_prioritizes_page_one_and_folder_previews() {
    use shell_ui::apps_launcher_classic::Tile;

    let tiles = vec![
        Tile::Folder {
            name: "Tools".into(),
            members: vec!["late-folder-member".into()],
        },
        Tile::App("late-page1-app".into()),
        Tile::App("other-app".into()),
    ];
    let mut misses = vec![
        LauncherIconMiss {
            grid_idx: Some(0),
            app_id: "other-app".into(),
            icon_path: None,
            launch_path: None,
            aumid: None,
        },
        LauncherIconMiss {
            grid_idx: Some(120),
            app_id: "late-page1-app".into(),
            icon_path: None,
            launch_path: None,
            aumid: None,
        },
        LauncherIconMiss {
            grid_idx: Some(150),
            app_id: "late-folder-member".into(),
            icon_path: None,
            launch_path: None,
            aumid: None,
        },
    ];
    super::hydration::remap_misses_to_tile_order(&mut misses, &tiles);
    let ordered: Vec<&str> = misses.iter().map(|m| m.app_id.as_str()).collect();
    assert_eq!(ordered, vec!["late-folder-member", "late-page1-app", "other-app"]);
    assert_eq!(misses[0].grid_idx, Some(0));
    assert_eq!(misses[1].grid_idx, Some(1));
    assert_eq!(misses[2].grid_idx, Some(2));
}

#[test]
fn apps_launcher_sync_filter_increments_query_gen_and_resolves_stale_catalog_and_uwp() {
    use shell_ui::{DockState, MenuBarState, PopoverState, SpotlightState};
    use shell_win32::{PinStore, ShellSettingsStore, SpotlightIndexer};

    let pid = std::process::id();
    let base = std::env::temp_dir().join(format!("rune_apps_launcher_test_{pid}"));
    let pin_path = base.with_extension("pins.json");
    let settings_path = base.with_extension("settings.json");
    let _ = std::fs::remove_file(&pin_path);
    let _ = std::fs::remove_file(&settings_path);

    let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
        0, 0, 1920, 1080, 96,
    ));
    let mb_app = rune::App::new(rune::AppSpec::new(
        "Test MB",
        layout.menubar_size_dip,
        MenuBarState::default,
        shell_ui::menubar_view,
    ));
    let dock_app = rune::App::new(rune::AppSpec::new(
        "Test Dock",
        layout.dock_size_dip,
        DockState::default,
        shell_ui::dock_view,
    ));
    let pop_app = rune::App::new(rune::AppSpec::new(
        "Test Pop",
        (320.0, 240.0),
        PopoverState::default,
        shell_ui::popover_view,
    ));
    let sp_app = rune::App::new(rune::AppSpec::new(
        "Test Spotlight",
        (640.0, 64.0),
        SpotlightState::default,
        shell_ui::spotlight_view,
    ));

    let indexed_app = SpotlightEntry {
        id: "app:c:\\apps\\alpha.exe".into(),
        title: "AlphaTool".into(),
        subtitle: "Application".into(),
        kind: shell_win32::SpotlightItemKind::Application,
        category: AppCategory::Utilities,
        launch_path: Some(PathBuf::from(r"C:\Apps\alpha.exe")),
        hwnd: None,
        command_id: None,
        icon_path: None,
        aumid: None,
    };
    let indexer = SpotlightIndexer::with_preloaded_apps(vec![indexed_app.clone()]);
    let settings_store = ShellSettingsStore::load_or_default_at(settings_path.clone());
    let runtime = Arc::new(ShellRuntime::new(
        layout,
        true,
        Arc::new(crate::state::UiIconStore::default()),
        mb_app.handle(),
        dock_app.handle(),
        pop_app.handle(),
        sp_app.handle(),
        Vec::new(),
        PinStore::load_or_seed_at(pin_path.clone(), Vec::new),
        settings_store,
        UiLocale::EnUs,
        false,
        Some(indexer),
    ));

    // Inject a UWP app into `discovered_uwp_apps` AFTER `ctrl.catalog` is empty/stale.
    runtime.set_discovered_uwp_apps(vec![crate::os_services::AppLaunchEntry {
        aumid: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(),
        display_name: "Terminal".into(),
        description: "Modern Terminal".into(),
        package_family_name: "Microsoft.WindowsTerminal_8wekyb3d8bbwe".into(),
        install_dir: None,
        shell_launch_path: PathBuf::from(
            r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
        ),
        logo_rgba: None,
    }]);

    let mut ctrl = AppsLauncherController::new(true);
    assert!(ctrl.catalog.is_empty());
    let gen0 = ctrl.query_gen.load(Ordering::Acquire);

    // Filtering with 0 icon misses (already cached or iconless) still increments `query_gen`.
    let filtered =
        ctrl.apply_query_or_category_sync("terminal", AppsLauncherCategory::All, &runtime);
    let gen1 = ctrl.query_gen.load(Ordering::Acquire);
    assert!(gen1 > gen0, "0-miss filter must increment query_gen");
    assert_eq!(filtered.len(), 1);
    assert_eq!(
        filtered[0].id,
        "uwp:microsoft.windowsterminal_8wekyb3d8bbwe!app"
    );

    // Even with empty `ctrl.catalog` AND empty `last_ranked_entries`, `resolve_entry_by_id`
    // finds both the live UWP entry and synthesized `uwp:<AUMID>`.
    ctrl.catalog.clear();
    ctrl.last_ranked_entries.clear();
    let resolved_uwp = ctrl
        .resolve_entry_by_id("uwp:microsoft.windowsterminal_8wekyb3d8bbwe!app", &runtime)
        .expect("live merged UWP entry");
    assert_eq!(
        resolved_uwp.aumid.as_deref(),
        Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App")
    );

    let synth_uwp = ctrl
        .resolve_entry_by_id("uwp:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", &runtime)
        .expect("synthesized uwp fallback");
    assert_eq!(
        synth_uwp.launch_path.as_deref(),
        Some(std::path::Path::new(
            r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        ))
    );
    assert_eq!(
        ctrl.resolve_entry_by_id(&indexed_app.id, &runtime)
            .map(|e| e.id),
        Some(indexed_app.id)
    );

    let _ = std::fs::remove_file(pin_path);
    let _ = std::fs::remove_file(settings_path);
}

#[test]
fn classic_layout_cache_serves_warm_opens_and_invalidates_cleanly() {
    use shell_win32::dock_store::launchpad_layout::Layout;

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("launchpad_cache_test_{stamp}.json"));
    let mut initial = Layout::default();
    initial.reconcile(["app.alpha", "app.beta"]);
    initial.save(&path, 35).expect("save initial layout");

    classic::invalidate_layout_cache();
    let loaded = classic::load_cached_layout(&path);
    assert_eq!(loaded.items().len(), 2);

    // Mutate file on disk directly; cache hit serves warm RAM copy with zero disk read.
    let mut disk_updated = Layout::default();
    disk_updated.reconcile(["app.alpha", "app.beta", "app.gamma"]);
    disk_updated.save(&path, 35).expect("save updated layout");
    let cached = classic::load_cached_layout(&path);
    assert_eq!(cached.items().len(), 2);

    // Invalidating cache forces reload of the updated disk layout.
    classic::invalidate_layout_cache();
    let reloaded = classic::load_cached_layout(&path);
    assert_eq!(reloaded.items().len(), 3);

    classic::invalidate_layout_cache();
    let _ = std::fs::remove_file(path);
}

#[test]
fn closing_apps_launcher_retains_priority_gpu_icon_handles_for_zero_upload_reopen() {
    assert_eq!(super::catalog::APPS_LAUNCHER_WARM_GPU_ICONS, 36);
    let mut ctrl = AppsLauncherController::new(true);
    let mut priority = Vec::new();
    {
        let mut map = ctrl.session_icons.lock().unwrap_or_else(|e| e.into_inner());
        for i in 0..120 {
            let id = format!("app-{i}");
            map.insert(id.clone(), shell_ui::MipmapIconHandle::new());
            priority.push(id);
        }
    }
    ctrl.warm_priority_ids = priority;
    ctrl.clear_closed_catalog();

    let map = ctrl.session_icons.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(map.len(), 36, "closing retains up to 36 Page 1 GPU icon handles");
    assert!(map.contains_key("app-0"));
    assert!(map.contains_key("app-35"));
    assert!(!map.contains_key("app-36"));
}

#[test]
fn start_menu_dismiss_target_protects_card_and_dismisses_shadow_margin_and_desktop() {
    use shell_compositor::should_dismiss_outside_click_any_rect;

    let mon = MonitorMetrics::from_raw(0, 0, 1920, 1080, 96);
    let card = super::window::compute_apps_launcher_card_rect_px(mon, 64.0);
    let floating_target = super::window::compute_apps_launcher_dismiss_target(mon, 64.0, false);
    assert_eq!(floating_target.popover_hwnd, 0);
    let (rects, triggers) = floating_target.resolve_all_physical_rects();
    assert_eq!(rects, vec![card]);
    assert!(triggers.is_empty());

    // Inside Start Menu card -> keep open.
    assert!(!should_dismiss_outside_click_any_rect(
        card.left + card.width() / 2,
        card.top + card.height() / 2,
        &rects,
        &triggers,
    ));
    // Transparent 20 DIP shadow margin directly outside card -> dismiss immediately.
    assert!(should_dismiss_outside_click_any_rect(
        card.left - 8,
        card.top + card.height() / 2,
        &rects,
        &triggers,
    ));
    // Blank desktop / Wallpaper Engine / Desktop Widgets / Dock -> dismiss immediately.
    assert!(should_dismiss_outside_click_any_rect(40, 40, &rects, &triggers));
    assert!(should_dismiss_outside_click_any_rect(960, 1060, &rects, &triggers));

    // Fullscreen Launchpad protects its active monitor and dismisses clicks on other displays.
    let fs_target = super::window::compute_apps_launcher_dismiss_target(mon, 64.0, true);
    let (fs_rects, fs_triggers) = fs_target.resolve_all_physical_rects();
    assert!(!should_dismiss_outside_click_any_rect(960, 540, &fs_rects, &fs_triggers));
    assert!(should_dismiss_outside_click_any_rect(2200, 540, &fs_rects, &fs_triggers));
}

#[test]
fn start_menu_and_launchpad_search_find_msix_claude_even_when_source_is_desktop_only() {
    use shell_ui::{DockState, MenuBarState, PopoverState, SpotlightState};
    use shell_win32::{PinStore, ShellSettingsStore, SpotlightIndexer, SpotlightItemKind};

    let pid = std::process::id();
    let base = std::env::temp_dir().join(format!("rune_claude_search_test_{pid}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create temp dir");

    let mut settings_store = ShellSettingsStore::load_or_default_at(base.join("settings.json"));
    // User restricted Launchpad grid to Desktop-only (`source == 3`); Start Menu & Launchpad
    // search must still find installed MSIX apps such as `Claude`.
    settings_store.settings_mut().preferences.source = 3;
    let _ = settings_store.save();

    let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
        0, 0, 1920, 1080, 96,
    ));
    let mb_app = rune::App::new(rune::AppSpec::new(
        "Test MB",
        layout.menubar_size_dip,
        MenuBarState::default,
        shell_ui::menubar_view,
    ));
    let dock_app = rune::App::new(rune::AppSpec::new(
        "Test Dock",
        layout.dock_size_dip,
        DockState::default,
        shell_ui::dock_view,
    ));
    let pop_app = rune::App::new(rune::AppSpec::new(
        "Test Pop",
        (320.0, 240.0),
        PopoverState::default,
        shell_ui::popover_view,
    ));
    let sp_app = rune::App::new(rune::AppSpec::new(
        "Test Spotlight",
        (640.0, 64.0),
        SpotlightState::default,
        shell_ui::spotlight_view,
    ));

    let pin_store = PinStore::load_or_seed_at(base.join("pins.json"), Vec::new);
    let desktop_app = SpotlightEntry {
        id: "app:desktop_note".into(),
        title: "Desktop Note".into(),
        subtitle: "Application".into(),
        kind: SpotlightItemKind::Application,
        category: AppCategory::Utilities,
        launch_path: Some(PathBuf::from(r"C:\Users\demo\Desktop\Desktop Note.lnk")),
        hwnd: None,
        command_id: None,
        icon_path: None,
        aumid: None,
    };
    let indexer = SpotlightIndexer::with_preloaded_apps(vec![desktop_app.clone()]);
    let runtime = Arc::new(ShellRuntime::new(
        layout,
        true,
        Arc::new(crate::state::UiIconStore::default()),
        mb_app.handle(),
        dock_app.handle(),
        pop_app.handle(),
        sp_app.handle(),
        Vec::new(),
        pin_store,
        settings_store,
        UiLocale::ZhCn,
        false,
        Some(indexer),
    ));

    runtime.set_discovered_uwp_apps(vec![crate::os_services::AppLaunchEntry {
        aumid: "Claude_pzs8sxrjxfjjc!Claude".into(),
        display_name: "Claude".into(),
        description: "Desktop application for Claude.ai".into(),
        package_family_name: "Claude_pzs8sxrjxfjjc".into(),
        install_dir: Some(PathBuf::from(
            r"C:\Program Files\WindowsApps\Claude_19.39161.4.0_x64__pzs8sxrjxfjjc",
        )),
        shell_launch_path: PathBuf::from(r"shell:AppsFolder\Claude_pzs8sxrjxfjjc!Claude"),
        logo_rgba: None,
    }]);

    // 1. Nano Start Menu search finds Claude even when `fallback_catalog` only has Desktop Note.
    let session_icons = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let (start_items, _, _) = super::start_search::run_start_menu_search(
        "claude",
        &runtime,
        std::slice::from_ref(&desktop_app),
        &session_icons,
    );
    assert!(
        start_items.iter().any(|i| i.title == "Claude"),
        "Nano Start Menu search must find MSIX Claude even under source=3; got {:?}",
        start_items.iter().map(|i| &i.title).collect::<Vec<_>>()
    );

    // 2. Launchpad search also finds Claude under source=3.
    let lp_hits = super::catalog::filter_apps_for_launcher(
        &runtime,
        &[desktop_app],
        "claude",
        AppsLauncherCategory::All,
        true,
    );
    assert!(
        lp_hits.iter().any(|e| e.title == "Claude"),
        "Launchpad search must find MSIX Claude even under source=3; got {:?}",
        lp_hits.iter().map(|e| &e.title).collect::<Vec<_>>()
    );

    // 3. Dock FileExplorer title localization checks.
    let exp_entry = shell_win32::DockAppEntry {
        app_id: r"c:\windows\explorer.exe".into(),
        title: "FileExplorer".into(),
        exe_path: Some(PathBuf::from(r"C:\Windows\explorer.exe")),
        launch_path: Some(PathBuf::from(r"C:\Windows\explorer.exe")),
        hwnds: Vec::new(),
        windows: Vec::new(),
        is_pinned: true,
        is_running: false,
        is_active: false,
        is_flashing: false,
        unread_count: 0,
        first_seen_seq: 0,
    };
    assert_eq!(
        crate::state::localized_dock_entry_title(&exp_entry, shell_ui::UiLocale::ZhCn),
        "文件资源管理器"
    );
    assert_eq!(
        crate::state::localized_dock_entry_title(&exp_entry, shell_ui::UiLocale::ZhTw),
        "檔案總管"
    );
    assert_eq!(
        crate::state::localized_dock_entry_title(&exp_entry, shell_ui::UiLocale::EnUs),
        "File Explorer"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn settings_launcher_mode_restores_floating_and_fullscreen_behavior() {
    use shell_ui::{
        DockState, MenuBarState, PopoverState, SpotlightState,
        settings_window::{Change, Control, Label},
    };
    use shell_win32::dock_store::LauncherMode;
    use shell_win32::{PinStore, ShellSettingsStore, SpotlightIndexer};

    let pid = std::process::id();
    let base = std::env::temp_dir().join(format!("rune_launcher_mode_test_{pid}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create temp dir");

    let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
        0, 0, 1920, 1080, 96,
    ));
    let mb_app = rune::App::new(rune::AppSpec::new(
        "Test MB",
        layout.menubar_size_dip,
        MenuBarState::default,
        shell_ui::menubar_view,
    ));
    let dock_app = rune::App::new(rune::AppSpec::new(
        "Test Dock",
        layout.dock_size_dip,
        DockState::default,
        shell_ui::dock_view,
    ));
    let pop_app = rune::App::new(rune::AppSpec::new(
        "Test Pop",
        (320.0, 240.0),
        PopoverState::default,
        shell_ui::popover_view,
    ));
    let sp_app = rune::App::new(rune::AppSpec::new(
        "Test Spotlight",
        (640.0, 64.0),
        SpotlightState::default,
        shell_ui::spotlight_view,
    ));

    let settings_store = ShellSettingsStore::load_or_default_at(base.join("settings.json"));
    let pin_store = PinStore::load_or_seed_at(base.join("pins.json"), Vec::new);
    let runtime = Arc::new(ShellRuntime::new(
        layout,
        true,
        Arc::new(crate::state::UiIconStore::default()),
        mb_app.handle(),
        dock_app.handle(),
        pop_app.handle(),
        sp_app.handle(),
        Vec::new(),
        pin_store,
        settings_store,
        UiLocale::ZhCn,
        false,
        Some(SpotlightIndexer::with_preloaded_apps(Vec::new())),
    ));

    // 1. Settings page 3 (`启动台`) exposes `Label::Mode` right below `Label::Visible`.
    let initial = runtime.settings_data();
    assert_eq!(initial.pages[3][0].0, Label::Visible);
    assert_eq!(initial.pages[3][1].0, Label::Mode);
    assert!(matches!(
        &initial.pages[3][1].1,
        Control::Choice(1, opts) if opts == &["浮窗", "经典全屏"]
    ));

    // 2. Switching `Label::Mode` to 0 (`浮窗`) persists `FloatingMacOS26` and opens floating Launchpad.
    runtime
        .change_preference(Change::Set(Label::Mode, 0))
        .expect("set floating mode");
    let floating_data = runtime.settings_data();
    assert!(matches!(
        &floating_data.pages[3][1].1,
        Control::Choice(0, opts) if opts == &["浮窗", "经典全屏"]
    ));
    assert_eq!(
        runtime.stores.settings_store.lock().unwrap().settings().launcher_mode,
        LauncherMode::FloatingMacOS26
    );

    let popovers = Arc::new(std::sync::Mutex::new(
        crate::popovers::PopoverController::new(String::new(), true),
    ));
    let mut ctrl = AppsLauncherController::new(true);
    let mut state = AppsLauncherState::new(AppsLauncherCallbacks::default());
    ctrl.toggle_with_state(&mut state, None, &runtime, &popovers);
    assert!(ctrl.is_open());
    assert!(!ctrl.fullscreen);
    assert!(!ctrl.opened_as_start_menu);
    assert!(state.classic.is_none());

    // 3. Footer `OpenLaunchpad` override opens fullscreen even while `launcher_mode` is Floating.
    ctrl.open_fullscreen_launchpad_with_state(&mut state, None, &runtime, &popovers);
    assert!(ctrl.is_open());
    assert!(ctrl.fullscreen);
    assert!(state.classic.is_some());

    // 4. Pressing Launchpad toggle again closes it instead of re-opening floating.
    ctrl.toggle_with_state(&mut state, None, &runtime, &popovers);
    assert!(!ctrl.is_open());

    // 5. Switching `Label::Mode` back to 1 (`经典全屏`) opens fullscreen Launchpad while Start Menu stays floating.
    runtime
        .change_preference(Change::Set(Label::Mode, 1))
        .expect("set classic fullscreen mode");
    assert_eq!(
        runtime.stores.settings_store.lock().unwrap().settings().launcher_mode,
        LauncherMode::ClassicFullscreen
    );
    ctrl.toggle_with_state(&mut state, None, &runtime, &popovers);
    assert!(ctrl.is_open());
    assert!(ctrl.fullscreen);
    assert!(state.classic.is_some());

    ctrl.toggle_start_menu_with_state(&mut state, None, &runtime, &popovers);
    assert!(ctrl.is_open());
    assert!(!ctrl.fullscreen);
    assert!(ctrl.opened_as_start_menu);
    assert!(state.classic.is_none());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn release_idle_gpu_resources_guards_active_states_and_releases_when_closed_idle() {
    use shell_ui::{DockState, MenuBarState, PopoverState, SpotlightState};
    use shell_win32::{PinStore, ShellSettingsStore};

    let pid = std::process::id();
    let base = std::env::temp_dir().join(format!("rune_apps_idle_release_{pid}"));
    let pin_path = base.with_extension("pins.json");
    let settings_path = base.with_extension("settings.json");
    let _ = std::fs::remove_file(&pin_path);
    let _ = std::fs::remove_file(&settings_path);

    let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
        0, 0, 1920, 1080, 96,
    ));
    let mb_app = rune::App::new(rune::AppSpec::new(
        "Test MB",
        layout.menubar_size_dip,
        MenuBarState::default,
        shell_ui::menubar_view,
    ));
    let dock_app = rune::App::new(rune::AppSpec::new(
        "Test Dock",
        layout.dock_size_dip,
        DockState::default,
        shell_ui::dock_view,
    ));
    let pop_app = rune::App::new(rune::AppSpec::new(
        "Test Pop",
        (320.0, 240.0),
        PopoverState::default,
        shell_ui::popover_view,
    ));
    let sp_app = rune::App::new(rune::AppSpec::new(
        "Test Spotlight",
        (640.0, 64.0),
        SpotlightState::default,
        shell_ui::spotlight_view,
    ));
    let runtime = ShellRuntime::new(
        layout,
        true,
        Arc::new(crate::state::UiIconStore::default()),
        mb_app.handle(),
        dock_app.handle(),
        pop_app.handle(),
        sp_app.handle(),
        Vec::new(),
        PinStore::load_or_seed_at(pin_path.clone(), Vec::new),
        ShellSettingsStore::load_or_default_at(settings_path.clone()),
        UiLocale::EnUs,
        false,
        None,
    );

    let mut ctrl = AppsLauncherController::new(true);
    {
        let mut map = ctrl.session_icons.lock().unwrap_or_else(|e| e.into_inner());
        map.insert("app-0".into(), shell_ui::MipmapIconHandle::new());
        map.insert("app-1".into(), shell_ui::MipmapIconHandle::new());
    }
    ctrl.warm_priority_ids = vec!["app-0".into(), "app-1".into()];

    // Must never release while open, closing, or pending_open.
    ctrl.is_open = true;
    assert!(!ctrl.release_idle_gpu_resources(&runtime));
    assert_eq!(ctrl.session_icons.lock().unwrap().len(), 2);
    ctrl.is_open = false;

    ctrl.closing_anim = true;
    assert!(!ctrl.release_idle_gpu_resources(&runtime));
    assert_eq!(ctrl.session_icons.lock().unwrap().len(), 2);
    ctrl.closing_anim = false;

    ctrl.pending_open = true;
    assert!(!ctrl.release_idle_gpu_resources(&runtime));
    assert_eq!(ctrl.session_icons.lock().unwrap().len(), 2);
    ctrl.pending_open = false;

    // Closed & idle: releases session GPU handles and warm priority IDs cleanly.
    assert!(ctrl.release_idle_gpu_resources(&runtime));
    assert!(ctrl.session_icons.lock().unwrap().is_empty());
    assert!(ctrl.warm_priority_ids.is_empty());

    // Subsequent call when already empty & detached is a no-op.
    assert!(!ctrl.release_idle_gpu_resources(&runtime));

    let _ = std::fs::remove_file(pin_path);
    let _ = std::fs::remove_file(settings_path);
}
