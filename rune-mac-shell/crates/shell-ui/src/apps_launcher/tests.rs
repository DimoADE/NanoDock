use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use macos_kit::containers::scroll::SCROLLBAR_THUMB_EXPANDED_WIDTH_DIP;
use macos_kit::tokens::sizes::{SCROLLBAR_INSET_DIP, SCROLLBAR_THUMB_REST_WIDTH_DIP};

use super::*;

fn sample_catalog() -> Vec<AppsLauncherItem> {
    let cats = [
        AppsLauncherCategory::Productivity,
        AppsLauncherCategory::Utilities,
        AppsLauncherCategory::Developer,
        AppsLauncherCategory::Media,
        AppsLauncherCategory::Social,
        AppsLauncherCategory::Games,
        AppsLauncherCategory::System,
    ];
    (0..30)
        .map(|i| {
            let cat = cats[i % cats.len()];
            let kw = if i == 4 { "wx weixin" } else { "" };
            AppsLauncherItem::new(format!("app-{i:02}"), format!("App {i:02}"), cat)
                .with_keywords(kw)
                .with_pinned(i < 3)
        })
        .collect()
}

#[test]
fn apps_launcher_filtering_grid_navigation_wheel_scroll_and_pin_toggle() {
    let launched = Arc::new(Mutex::new(Vec::<String>::new()));
    let launched_cb = Arc::clone(&launched);
    let pinned_events = Arc::new(Mutex::new(Vec::<(String, bool)>::new()));
    let pinned_cb = Arc::clone(&pinned_events);
    let dismissed = Arc::new(AtomicUsize::new(0));
    let dismissed_cb = Arc::clone(&dismissed);

    let mut st = AppsLauncherState::new(AppsLauncherCallbacks {
        on_launch_app: Some(Arc::new(move |id| {
            launched_cb.lock().unwrap().push(id.to_string());
        })),
        on_toggle_pin_app: Some(Arc::new(move |id, pin| {
            pinned_cb.lock().unwrap().push((id.to_string(), pin));
        })),
        on_dismiss: Some(Arc::new(move || {
            dismissed_cb.fetch_add(1, Ordering::SeqCst);
        })),
        ..Default::default()
    });
    st.set_all_apps(sample_catalog());
    st.set_recent_apps(sample_catalog().into_iter().take(8).collect());
    assert_eq!(st.recent_apps.len(), APPS_LAUNCHER_MAX_RECENT);
    assert!(st.should_show_recent_row());
    assert_eq!(st.visible_apps().len(), 30);

    // Arrow-key 6-column navigation + auto-scroll when crossing below viewport.
    assert_eq!(st.selected_index, 0);
    st.move_right();
    assert_eq!(st.selected_index, 1);
    st.move_down();
    assert_eq!(st.selected_index, 1 + APPS_LAUNCHER_GRID_COLUMNS);
    st.move_down();
    st.move_down();
    st.move_down();
    assert!(st.scroll_offset_y > 0.0, "down-arrow navigation must auto-scroll grid");
    st.move_up();
    st.move_left();
    st.activate_selected();
    assert_eq!(launched.lock().unwrap().len(), 1);

    // Mouse-wheel scroll operates in DIPs (never 44x teleport) and clamps strictly to [0, max].
    let max_scroll = st.max_scroll_offset_y();
    st.scroll_by_wheel(-100.0);
    assert!(
        st.scroll_offset_y > 0.0 && st.scroll_offset_y <= max_scroll,
        "single 100 DIP wheel notch should move smoothly without exploding"
    );
    st.scroll_by_wheel(-5000.0);
    assert!((st.scroll_offset_y - max_scroll).abs() < 1e-3);
    st.scroll_by_wheel(5000.0);
    assert!(st.scroll_offset_y.abs() < 1e-3);

    // Category filtering narrows displayed apps & hides recent row.
    st.set_category(AppsLauncherCategory::Developer);
    assert!(!st.should_show_recent_row());
    assert!(
        st.visible_apps()
            .iter()
            .all(|it| it.category == AppsLauncherCategory::Developer)
    );
    assert!(!st.visible_apps().is_empty());

    // Instant query overrides category filter & matches keywords / Pinyin initials.
    st.set_query("wx");
    let vis = st.visible_apps();
    assert_eq!(vis.len(), 1);
    assert_eq!(vis[0].id, "app-04");

    // Reset to All + empty query -> render in Rune runtime and right-click pin toggle.
    st.set_category(AppsLauncherCategory::All);
    st.set_query("");
    st.snap_open_settled();
    let win_sz = st.window_size_dip();
    let mut rt = rune::Runtime::new(st, apps_launcher_view, win_sz, rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("apps-launcher-recent-row").is_some());
    assert!(rt.presented("apps-tile-app-04").is_some());

    // Right-click unpinned app-04 -> opens context menu -> click "Pin to Dock" without closing launcher.
    let (tx, ty) = rt.find("apps-tile-app-04").expect("tile app-04");
    rt.secondary_down(tx, ty);
    rt.secondary_up(tx, ty);
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("apps-launcher-ctx-pin-toggle").is_some());
    let (mx, my) = rt.find("apps-launcher-ctx-pin-toggle").expect("pin toggle");
    rt.pointer_down(mx, my);
    rt.pointer_up(mx, my);
    rt.frame(1.0 / 60.0);

    assert_eq!(*pinned_events.lock().unwrap(), vec![("app-04".to_string(), true)]);
    assert!(rt.state.is_app_pinned("app-04"));
    assert_eq!(dismissed.load(Ordering::SeqCst), 0, "Pin to Dock must not close launcher");

    // Escape dismisses the Apps Launcher cleanly.
    rt.key(KeyEvent::from(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert_eq!(dismissed.load(Ordering::SeqCst), 1);
}

#[test]
fn apps_launcher_reduce_motion_disables_scale_travel() {
    let mut st = AppsLauncherState::default();
    st.set_reduce_motion(true);
    st.reset_for_open();
    assert_eq!(st.enter_scale.get(), 1.0);
    assert_eq!(st.enter_opacity.get(), 0.0);
    assert!(st.motion_config.effective_reduce_motion_fade_ms() <= 80);
}

#[test]
fn apps_launcher_scroll_reports_visible_start_and_batch_updates_icons() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let last_vis = Arc::new(AtomicUsize::new(0));
    let vis_cb = Arc::clone(&last_vis);
    let mut st = AppsLauncherState::new(AppsLauncherCallbacks {
        on_visible_range_change: Some(Arc::new(move |idx| {
            vis_cb.store(idx, Ordering::SeqCst);
        })),
        ..AppsLauncherCallbacks::default()
    });
    let items: Vec<AppsLauncherItem> = (0..176)
        .map(|i| {
            AppsLauncherItem::new(
                format!("app-{i:03}"),
                format!("App {i}"),
                AppsLauncherCategory::Utilities,
            )
        })
        .collect();
    st.set_all_apps(items);
    assert_eq!(st.first_visible_item_index(), 0);

    // Scroll deeply toward the bottom (in DIPs) -> callback reports non-zero first visible grid index.
    st.scroll_by_wheel(-1200.0);
    let reported = last_vis.load(Ordering::SeqCst);
    assert!(
        reported >= APPS_LAUNCHER_GRID_COLUMNS * 10,
        "expected deep scroll visible index, got {reported}"
    );

    let applied = st.update_app_icons_batch(vec![
        ("app-170".into(), 2, 2, vec![255; 16]),
        ("app-175".into(), 2, 2, vec![255; 16]),
    ]);
    assert_eq!(applied, 2);
    assert!(st.all_apps[170].has_icon);
    assert!(st.all_apps[175].has_icon);
}

#[test]
fn apps_launcher_native_wheel_and_draggable_scrollbar_scroll_smoothly() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let last_vis = Arc::new(AtomicUsize::new(0));
    let vis_cb = Arc::clone(&last_vis);
    let mut st = AppsLauncherState::new(AppsLauncherCallbacks {
        on_visible_range_change: Some(Arc::new(move |idx| {
            vis_cb.store(idx, Ordering::SeqCst);
        })),
        ..AppsLauncherCallbacks::default()
    });
    let items: Vec<AppsLauncherItem> = (0..72)
        .map(|i| {
            AppsLauncherItem::new(
                format!("item-{i:03}"),
                format!("Item {i:03}"),
                AppsLauncherCategory::Utilities,
            )
        })
        .collect();
    st.set_all_apps(items);
    st.snap_open_settled();

    let win_sz = st.window_size_dip();
    let mut rt = rune::Runtime::new(st, apps_launcher_view, win_sz, rune::Env::new(true, 1.0));
    rt.frame(0.0);

    let initial_pos = *rt.state.live_scroll_pos.lock().unwrap();
    assert!(
        initial_pos.max[1] > 400.0,
        "72 items must overflow scroll viewport, got max_y={}",
        initial_pos.max[1]
    );
    assert!(
        rt.state.scrollbar_opacity.get() > 0.5,
        "overflowing grid must show interactive scrollbar"
    );

    // 1. Single Windows wheel notch (-100 DIP) scrolls smoothly to an intermediate offset,
    //    NEVER teleporting straight to `max_scroll` (which caused top/bottom strobing).
    let (gx, gy) = rt.find(APPS_LAUNCHER_SCROLL_KEY).expect("scroll viewport");
    rt.wheel_event(rune::WheelEvent::new(0.0, -100.0).at(gx, gy));
    for step in 1..=30 {
        rt.frame(step as f64 / 60.0);
    }
    let after_wheel = *rt.state.live_scroll_pos.lock().unwrap();
    assert!(
        after_wheel.offset[1] > 40.0 && after_wheel.offset[1] < initial_pos.max[1] * 0.5,
        "single wheel notch must move smoothly to an intermediate offset (got {}, max={})",
        after_wheel.offset[1],
        initial_pos.max[1]
    );

    // 2. Manual scrollbar drag from thumb down toward track bottom moves the viewport smoothly
    //    to the bottom and notifies `on_visible_range_change`.
    let (track_rect, _) = rt
        .presented("apps-launcher-scrollbar-track")
        .expect("draggable scrollbar track");
    let track_cx = track_rect[0] + track_rect[2] * 0.5;
    let thumb_rect = rt.state.scrollbar_thumb_rect.get();
    let thumb_grab_y = track_rect[1] + thumb_rect[1] + thumb_rect[3] * 0.5;
    let mid_y = track_rect[1] + track_rect[3] * 0.55;
    let bottom_y = track_rect[1] + track_rect[3] - 4.0;

    rt.pointer_down(track_cx, thumb_grab_y);
    rt.frame(31.0 / 60.0);
    rt.pointer_move(track_cx, mid_y);
    rt.frame(32.0 / 60.0);
    let after_mid_drag = *rt.state.live_scroll_pos.lock().unwrap();
    assert!(
        after_mid_drag.offset[1] > after_wheel.offset[1] + 80.0,
        "dragging scrollbar thumb down must scroll viewport further (was {}, now {})",
        after_wheel.offset[1],
        after_mid_drag.offset[1]
    );

    rt.pointer_move(track_cx, bottom_y);
    rt.frame(33.0 / 60.0);
    rt.pointer_up(track_cx, bottom_y);
    rt.frame(34.0 / 60.0);
    let after_bottom_drag = *rt.state.live_scroll_pos.lock().unwrap();
    assert!(
        (after_bottom_drag.offset[1] - initial_pos.max[1]).abs() <= 4.0,
        "dragging scrollbar thumb to bottom must reach max scroll (got {}, max={})",
        after_bottom_drag.offset[1],
        initial_pos.max[1]
    );
    assert!(
        last_vis.load(Ordering::SeqCst) > 0,
        "dragging scrollbar must update visible range for background icon hydration"
    );

    // 3. Clicking near the top of the scrollbar track jumps straight back toward the top.
    let top_click_y = track_rect[1] + 8.0;
    rt.pointer_down(track_cx, top_click_y);
    rt.frame(35.0 / 60.0);
    rt.pointer_up(track_cx, top_click_y);
    rt.frame(36.0 / 60.0);
    let after_top_click = *rt.state.live_scroll_pos.lock().unwrap();
    assert!(
        after_top_click.offset[1] < 40.0,
        "clicking top of scrollbar track must jump near 0.0 (got {})",
        after_top_click.offset[1]
    );
}

#[test]
fn apps_launcher_shares_canonical_macos27_scrollbar_width_and_inset() {
    assert_eq!(SCROLLBAR_THUMB_REST_WIDTH_DIP, 6.0);
    assert_eq!(SCROLLBAR_INSET_DIP, 3.0);
    assert_eq!(SCROLLBAR_THUMB_EXPANDED_WIDTH_DIP, 10.0);

    let rest = scrollbar_thumb_rect_for(SCROLLBAR_INSET_DIP, 48.0, false);
    assert!((rest[2] - 6.0).abs() < 1e-5);
    assert!((rest[0] - (APPS_LAUNCHER_SCROLLBAR_GUTTER_DIP - 3.0 - 6.0)).abs() < 1e-5);

    let active = scrollbar_thumb_rect_for(SCROLLBAR_INSET_DIP, 48.0, true);
    assert!((active[2] - 10.0).abs() < 1e-5);
    assert!((active[0] - (APPS_LAUNCHER_SCROLLBAR_GUTTER_DIP - 3.0 - 10.0)).abs() < 1e-5);
}

#[test]
fn apps_launcher_sync_query_updates_filtered_apps_before_immediate_enter() {
    let launched = Arc::new(Mutex::new(Vec::<String>::new()));
    let launched_cb = Arc::clone(&launched);

    let mut st = AppsLauncherState::new(AppsLauncherCallbacks {
        on_query_or_category_change_sync: Some(Arc::new(|q, _cat| match q {
            "steam" => vec![AppsLauncherItem::new(
                "app:steam",
                "Steam",
                AppsLauncherCategory::Games,
            )],
            _ => vec![AppsLauncherItem::new(
                "app:calc",
                "Calculator",
                AppsLauncherCategory::Utilities,
            )],
        })),
        on_launch_app: Some(Arc::new(move |id| {
            launched_cb.lock().unwrap().push(id.to_string());
        })),
        ..Default::default()
    });
    st.set_all_apps(vec![AppsLauncherItem::new(
        "app:calc",
        "Calculator",
        AppsLauncherCategory::Utilities,
    )]);
    st.set_query("steam");
    st.activate_selected();

    assert_eq!(launched.lock().unwrap().as_slice(), &["app:steam"]);
}

#[test]
fn start_menu_three_view_modes_and_unified_local_search_render_cleanly() {
    use crate::UiLocale;
    use super::{
        StartMenuViewMode, StartSearchAction, StartSearchItem, StartSearchResultKind,
        StartSearchScope,
    };

    let actions_fired = Arc::new(Mutex::new(Vec::<(String, StartSearchAction)>::new()));
    let actions_cb = Arc::clone(&actions_fired);
    let view_changes = Arc::new(Mutex::new(Vec::<StartMenuViewMode>::new()));
    let view_cb = Arc::clone(&view_changes);

    let sample_apps = vec![
        AppsLauncherItem::new("app:vscode", "Visual Studio Code", AppsLauncherCategory::Developer),
        AppsLauncherItem::new("app:cursor", "Cursor", AppsLauncherCategory::Developer),
        AppsLauncherItem::new("app:wechat", "微信", AppsLauncherCategory::Social),
        AppsLauncherItem::new("app:chrome", "Google Chrome", AppsLauncherCategory::Productivity),
        AppsLauncherItem::new("app:control", "控制面板", AppsLauncherCategory::System),
        AppsLauncherItem::new("app:regedit", "注册表编辑器", AppsLauncherCategory::System),
        AppsLauncherItem::new("app:devmgmt", "设备管理器", AppsLauncherCategory::System),
        AppsLauncherItem::new("app:services", "服务", AppsLauncherCategory::System),
    ];

    let mut st = AppsLauncherState::new(AppsLauncherCallbacks {
        on_start_search_sync: Some(Arc::new(|q| {
            if q.trim() == "none" {
                return Vec::new();
            }
            let mut calc = StartSearchItem::new(
                "start:calc:16384 MB",
                "16384 MB",
                "= 16gb to mb",
                StartSearchResultKind::Calculator,
            );
            calc.copy_payload = Some("16384 MB".to_owned());
            let mut setting = StartSearchItem::new(
                "winsetting:bluetooth",
                "蓝牙和其他设备",
                "设备设置",
                StartSearchResultKind::Setting,
            );
            setting.detail_path = "ms-settings:bluetooth".to_owned();
            let mut app = StartSearchItem::new(
                "app:vscode",
                "Visual Studio Code",
                "Developer",
                StartSearchResultKind::App,
            );
            app.can_run_as_admin = true;
            app.can_open_location = true;
            app.can_pin = true;
            vec![calc, setting, app]
        })),
        on_start_search_action: Some(Arc::new(move |id, act| {
            actions_cb.lock().unwrap().push((id.to_owned(), act));
        })),
        on_view_mode_change: Some(Arc::new(move |m| {
            view_cb.lock().unwrap().push(m);
        })),
        ..Default::default()
    });
    st.locale = UiLocale::ZhCn;
    st.set_all_apps(sample_apps);
    st.snap_open_settled();

    let win_sz = st.window_size_dip();
    let mut rt = rune::Runtime::new(st, apps_launcher_view, win_sz, rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("start-menu-view-switcher").is_some());
    // Toolbar `⋮` menu inside Nano Start Menu exposes "Add Applications…".
    rt.update(|s, _| s.toolbar_menu_open = true);
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("apps-launcher-toolbar-menu").is_some());
    assert!(rt.presented("apps-tb-add-apps").is_some());
    rt.update(|s, _| s.toolbar_menu_open = false);
    rt.frame(1.0 / 60.0);

    // 1. Switch to Grouped (Category) view -> verify Launchpad-style folder tiles, zoom overlay,
    //    and inline editable group title.
    rt.update(|s, _| s.set_view_mode(StartMenuViewMode::Grouped));
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("start-menu-grouped-scroll").is_some());
    assert!(rt.presented("start-cat-folder-system").is_some());

    rt.update(|s, _| {
        s.open_category_group_for_rename(AppsLauncherCategory::System, [-120.0, 40.0]);
        s.snap_open_settled();
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("start-group-folder-overlay").is_some());
    assert!(rt.presented("start-group-folder-panel").is_some());
    assert!(rt.presented("start-group-folder-name").is_some());
    rt.update(|s, _| {
        s.category_group_title.replace_text("系统工具箱");
        s.close_category_group();
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.category_group_display_name(AppsLauncherCategory::System),
        "系统工具箱"
    );
    assert!(rt.presented("start-group-folder-overlay").is_some());

    // 2. Switch to List view -> verify right-side A-Z + 中 jump rail and click-to-jump.
    rt.update(|s, _| s.set_view_mode(StartMenuViewMode::List));
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("start-menu-list-viewport").is_some());
    let list_scroll_pt = rt.find("start-menu-list-scroll").expect("list scroll");
    let jump_bar_pt = rt.find("start-list-jump-bar").expect("right jump bar");
    assert!(
        jump_bar_pt.0 > list_scroll_pt.0,
        "A-Z/中 jump bar must sit to the right of the list scroll area: {jump_bar_pt:?} vs {list_scroll_pt:?}"
    );
    assert!(rt.presented("start-list-jump-中").is_some());
    assert!(rt.presented("start-list-row-app:vscode").is_some());

    // 3. Enter unified local search -> verify scope tabs, left results, right detail pane,
    //    hovering another row does NOT hijack Enter from the first result, and keyboard nav works.
    rt.update(|s, _| s.set_query("16gb to mb"));
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("start-search-view").is_some());
    assert!(rt.presented("start-search-scope-tabs").is_some());
    assert!(rt.presented("start-search-detail-pane").is_some());
    let third_row_pt = rt
        .find("start-search-row-2-app:vscode")
        .expect("third search result row");
    rt.pointer_move(third_row_pt.0, third_row_pt.1);
    rt.frame(2.0 / 60.0);
    assert_eq!(
        rt.state.start_search_selected, 0,
        "hovering another search row must NOT hijack Enter away from the first result"
    );

    rt.update(|s, _| {
        s.activate_selected();
        s.move_down();
        s.activate_selected();
        s.cycle_start_search_scope();
        assert_eq!(s.start_search_scope, StartSearchScope::Apps);
    });
    let fired = actions_fired.lock().unwrap().clone();
    assert_eq!(
        fired,
        vec![
            ("start:calc:16384 MB".to_owned(), StartSearchAction::CopyText),
            ("winsetting:bluetooth".to_owned(), StartSearchAction::Open),
        ]
    );

    // 4. Empty search state shows local empty view (never web search).
    rt.update(|s, _| s.set_query("none"));
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("start-search-empty").is_some());
    assert_eq!(
        view_changes.lock().unwrap().as_slice(),
        &[StartMenuViewMode::Grouped, StartMenuViewMode::List]
    );

    // Optional GPU snapshot export across 3 themes for visual QA (`SHELL_UI_SNAPSHOT_DIR`).
    let Ok(out_dir) = std::env::var("SHELL_UI_SNAPSHOT_DIR") else {
        return;
    };
    let Some(gpu) = rune::render::Gpu::test_headless() else {
        return;
    };
    let mut renderer = rune::render::Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
    let out_path = std::path::PathBuf::from(out_dir);
    let _ = std::fs::create_dir_all(&out_path);
    for (tag, dark, rt_flag) in [
        ("light", false, false),
        ("dark", true, false),
        ("rt", false, true),
    ] {
        for (mode_tag, mode, query, expand_group, expand_grid_folder) in [
            ("grid_folder", StartMenuViewMode::Grid, "", false, true),
            ("grouped", StartMenuViewMode::Grouped, "", false, false),
            ("grouped_expanded", StartMenuViewMode::Grouped, "", true, false),
            ("list", StartMenuViewMode::List, "", false, false),
            ("search", StartMenuViewMode::Grid, "微信", false, false),
        ] {
            let mut snap_st = AppsLauncherState::new(AppsLauncherCallbacks {
                on_start_search_sync: Some(Arc::new(|_| {
                    let mut calc = StartSearchItem::new(
                        "start:calc:16384 MB",
                        "16384 MB",
                        "= 16gb to mb",
                        StartSearchResultKind::Calculator,
                    );
                    calc.copy_payload = Some("16384 MB".to_owned());
                    let mut setting = StartSearchItem::new(
                        "winsetting:bluetooth",
                        "蓝牙和其他设备",
                        "设备设置",
                        StartSearchResultKind::Setting,
                    );
                    setting.detail_path = "ms-settings:bluetooth".to_owned();
                    let mut app = StartSearchItem::new(
                        "app:wechat",
                        "微信",
                        "社交通讯",
                        StartSearchResultKind::App,
                    );
                    app.can_run_as_admin = true;
                    app.can_open_location = true;
                    app.can_start_pin = true;
                    app.can_pin = true;
                    app.can_properties = true;
                    app.can_uninstall = true;
                    let mut file = StartSearchItem::new(
                        "start:file:1",
                        "NanoDock-v0.2.3-Release.md",
                        "文件 · D:\\Projects\\NanoDock",
                        StartSearchResultKind::File,
                    );
                    file.detail_path = r"D:\Projects\NanoDock\NanoDock-v0.2.3-Release.md".to_owned();
                    file.can_open_location = true;
                    file.can_properties = true;
                    file.copy_payload = Some(file.detail_path.clone());
                    vec![app, setting, file, calc]
                })),
                ..Default::default()
            });
            snap_st.locale = UiLocale::ZhCn;
            snap_st.dark = dark;
            snap_st.set_reduce_transparency(rt_flag);
            let snap_apps = vec![
                AppsLauncherItem::new("app:vscode", "Visual Studio Code", AppsLauncherCategory::Developer),
                AppsLauncherItem::new("app:cursor", "Cursor", AppsLauncherCategory::Developer),
                AppsLauncherItem::new("app:wechat", "微信", AppsLauncherCategory::Social),
                AppsLauncherItem::new("app:chrome", "Google Chrome", AppsLauncherCategory::Productivity),
                AppsLauncherItem::new("app:wps", "WPS Office", AppsLauncherCategory::Productivity),
                AppsLauncherItem::new("app:steam", "Steam", AppsLauncherCategory::Games),
                AppsLauncherItem::new("app:control", "控制面板", AppsLauncherCategory::System),
                AppsLauncherItem::new("app:regedit", "注册表编辑器", AppsLauncherCategory::System),
                AppsLauncherItem::new("app:devmgmt", "设备管理器", AppsLauncherCategory::System),
                AppsLauncherItem::new("app:services", "服务", AppsLauncherCategory::System),
            ];
            snap_st.set_all_apps(snap_apps);
            snap_st.set_view_mode(mode);
            if expand_grid_folder {
                use crate::apps_launcher_classic::Tile;
                snap_st.set_floating_layout(
                    vec![
                        Tile::Folder {
                            name: "系统工具".into(),
                            members: vec![
                                "app:control".into(),
                                "app:regedit".into(),
                                "app:devmgmt".into(),
                                "app:services".into(),
                            ],
                        },
                        Tile::App("app:vscode".into()),
                        Tile::App("app:chrome".into()),
                        Tile::App("app:wechat".into()),
                    ],
                    None,
                );
                snap_st.open_floating_folder(0, [-120.0, -40.0]);
            }
            if expand_group {
                snap_st.open_category_group(AppsLauncherCategory::System, [-120.0, 20.0]);
            }
            if !query.is_empty() {
                snap_st.set_query(query);
            }
            snap_st.snap_open_settled();
            let sz = snap_st.window_size_dip();
            let mut snap_rt =
                rune::Runtime::new(snap_st, apps_launcher_view, sz, rune::Env::new(dark, 1.0));
            snap_rt.frame(0.0);
            snap_rt.frame(0.05);
            let target = rune::render::Offscreen::new(&gpu.device, sz.0 as u32, sz.1 as u32);
            macos_optical::render_runtime_to_offscreen(
                &mut renderer,
                &gpu.device,
                &gpu.queue,
                &target,
                &mut snap_rt,
            );
            let rgba = target.read(&gpu.device);
            let file = std::fs::File::create(
                out_path.join(format!("start_menu_{mode_tag}_{tag}.png")),
            )
            .expect("create png");
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), sz.0 as u32, sz.1 as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().expect("hdr").write_image_data(&rgba).expect("data");
        }
    }
}

#[test]
fn start_menu_grid_and_grouped_folders_expand_inside_all_apps_with_centered_title_and_blank_shrink() {
    use crate::apps_launcher_classic::{Tile, launcher_poll};
    use crate::UiLocale;

    let apps = sample_catalog();
    let tiles = vec![
        Tile::Folder {
            name: "系统工具".into(),
            members: vec!["app-00".into(), "app-01".into(), "app-02".into()],
        },
        Tile::App("app-03".into()),
        Tile::App("app-04".into()),
        Tile::App("app-05".into()),
    ];

    let mut st = AppsLauncherState {
        locale: UiLocale::ZhCn,
        ..Default::default()
    };
    st.set_reduce_motion(false);
    st.set_all_apps(apps);
    st.set_floating_layout(tiles, None);
    st.snap_open_settled();

    let win_sz = st.window_size_dip();
    let mut rt = rune::Runtime::new(st, apps_launcher_view, win_sz, rune::Env::new(true, 1.0));
    rt.frame(0.0);

    let (vp_rect, _) = rt
        .presented("apps-launcher-grid-viewport")
        .expect("All Apps grid viewport");
    let (search_rect, _) = rt
        .presented("apps-launcher-search-bar")
        .expect("search bar");

    // 1. Click custom folder tile in Grid mode -> zooms open strictly inside "All Apps" viewport.
    let (fx, fy) = rt.find("flt-folder-app-00-0").expect("floating folder tile");
    rt.pointer_down(fx, fy);
    rt.pointer_up(fx, fy);
    rt.frame(0.0);
    assert_eq!(rt.state.floating_folder, Some(0));
    assert!(
        rt.state.group_folder_origin_offset[0].hypot(rt.state.group_folder_origin_offset[1]) > 20.0,
        "folder should animate from its off-center tile origin"
    );

    let step_poll = |rt: &mut rune::Runtime<AppsLauncherState>, t: &mut f64| {
        for _ in 0..90 {
            *t += 1.0 / 60.0;
            let now = *t;
            rt.update(|st, tx| {
                launcher_poll(st, now, tx);
            });
            rt.frame(1.0 / 60.0);
        }
    };

    let mut t = 0.0;
    step_poll(&mut rt, &mut t);
    assert_eq!(
        rt.state.group_grid_live_opacity.get(),
        0.0,
        "other apps must disappear while folder is expanded"
    );
    let (panel_rect, _) = rt
        .presented("flt-folder-panel")
        .expect("expanded floating folder panel");
    // Folder stays strictly inside the "All Apps" viewport and never covers the search bar.
    assert!(
        panel_rect[1] >= vp_rect[1] - 1.0
            && panel_rect[1] + panel_rect[3] <= vp_rect[1] + vp_rect[3] + 1.0,
        "expanded folder panel {panel_rect:?} must fit inside All Apps viewport {vp_rect:?}"
    );
    assert!(
        panel_rect[1] > search_rect[1] + search_rect[3],
        "expanded folder panel must not cover search bar"
    );

    // Folder title input is horizontally centered inside the panel.
    let (title_rect, _) = rt
        .presented("flt-folder-name")
        .expect("floating folder title input");
    let panel_cx = panel_rect[0] + panel_rect[2] * 0.5;
    let title_cx = title_rect[0] + title_rect[2] * 0.5;
    assert!(
        (panel_cx - title_cx).abs() < 1.5,
        "folder title must be centered in panel (panel_cx={panel_cx}, title_cx={title_cx})"
    );

    // Clicking title input focuses editing and does NOT close the folder.
    rt.pointer_down(title_cx, title_rect[1] + title_rect[3] * 0.5);
    rt.pointer_up(title_cx, title_rect[1] + title_rect[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.floating_folder, Some(0));

    // Clicking blank space inside "All Apps" outside the panel shrinks the folder smoothly back.
    let blank_x = vp_rect[0] + 6.0;
    let blank_y = vp_rect[1] + vp_rect[3] * 0.5;
    assert!(blank_x < panel_rect[0]);
    rt.pointer_down(blank_x, blank_y);
    rt.pointer_up(blank_x, blank_y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.floating_folder, None);
    assert_eq!(rt.state.closing_floating_folder, Some(0));
    step_poll(&mut rt, &mut t);
    assert_eq!(rt.state.closing_floating_folder, None);
    assert!(
        (rt.state.group_grid_live_opacity.get() - 1.0).abs() < 1e-3,
        "other apps must reappear after folder shrinks back"
    );

    // Re-open folder and verify clicking blank space INSIDE the panel (empty slot) also shrinks it.
    rt.pointer_down(fx, fy);
    rt.pointer_up(fx, fy);
    rt.frame(0.0);
    step_poll(&mut rt, &mut t);
    assert_eq!(rt.state.floating_folder, Some(0));
    let (panel_rect2, _) = rt.presented("flt-folder-panel").expect("reopened panel");
    // Empty 4th column slot inside the 3-item folder panel.
    let empty_slot_x = panel_rect2[0] + panel_rect2[2] - 28.0;
    let empty_slot_y = panel_rect2[1] + panel_rect2[3] - 28.0;
    rt.pointer_down(empty_slot_x, empty_slot_y);
    rt.pointer_up(empty_slot_x, empty_slot_y);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.floating_folder,
        None,
        "clicking empty space inside folder panel must shrink/close the folder"
    );
    step_poll(&mut rt, &mut t);

    // 2. Switch to Grouped view -> expanding a category stays inside "All Apps" viewport too.
    rt.update(|s, _| s.set_view_mode(StartMenuViewMode::Grouped));
    rt.frame(1.0 / 60.0);
    let (gvp_rect, _) = rt
        .presented("start-menu-grouped-viewport")
        .expect("grouped viewport");
    let (cfx, cfy) = rt
        .find("start-cat-folder-system")
        .expect("system category folder");
    rt.pointer_down(cfx, cfy);
    rt.pointer_up(cfx, cfy);
    rt.frame(0.0);
    step_poll(&mut rt, &mut t);
    assert_eq!(rt.state.group_grid_live_opacity.get(), 0.0);
    let (gpanel_rect, _) = rt
        .presented("start-group-folder-panel")
        .expect("expanded category panel");
    assert!(
        gpanel_rect[1] >= gvp_rect[1] - 1.0
            && gpanel_rect[1] + gpanel_rect[3] <= gvp_rect[1] + gvp_rect[3] + 1.0,
        "expanded category folder {gpanel_rect:?} must fit inside grouped All Apps viewport {gvp_rect:?}"
    );
    rt.pointer_down(gvp_rect[0] + 6.0, gvp_rect[1] + gvp_rect[3] * 0.5);
    rt.pointer_up(gvp_rect[0] + 6.0, gvp_rect[1] + gvp_rect[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.expanded_category_group, None);
    step_poll(&mut rt, &mut t);
    assert!((rt.state.group_grid_live_opacity.get() - 1.0).abs() < 1e-3);
}

#[test]
fn start_menu_list_view_scrolls_by_wheel_and_jumps_via_right_index_rail() {
    let apps = vec![
        AppsLauncherItem::new("app:a1", "Alpha One", AppsLauncherCategory::Productivity),
        AppsLauncherItem::new("app:a2", "Alpha Two", AppsLauncherCategory::Productivity),
        AppsLauncherItem::new("app:b1", "Bravo One", AppsLauncherCategory::Productivity),
        AppsLauncherItem::new("app:c1", "Charlie One", AppsLauncherCategory::Developer),
        AppsLauncherItem::new("app:d1", "Delta One", AppsLauncherCategory::Developer),
        AppsLauncherItem::new("app:e1", "Echo One", AppsLauncherCategory::Media),
        AppsLauncherItem::new("app:f1", "Foxtrot One", AppsLauncherCategory::Media),
        AppsLauncherItem::new("app:g1", "Golf One", AppsLauncherCategory::Games),
        AppsLauncherItem::new("app:h1", "Hotel One", AppsLauncherCategory::Utilities),
        AppsLauncherItem::new("app:i1", "India One", AppsLauncherCategory::Utilities),
        AppsLauncherItem::new("app:j1", "Juliet One", AppsLauncherCategory::System),
        AppsLauncherItem::new("app:k1", "Kilo One", AppsLauncherCategory::System),
        AppsLauncherItem::new("app:m1", "Mike One", AppsLauncherCategory::Social),
        AppsLauncherItem::new("app:z1", "Zulu One", AppsLauncherCategory::Social),
        AppsLauncherItem::new("app:zh1", "微信", AppsLauncherCategory::Social),
        AppsLauncherItem::new("app:zh2", "飞书", AppsLauncherCategory::Social),
    ];

    let mut st = AppsLauncherState {
        locale: crate::UiLocale::ZhCn,
        ..Default::default()
    };
    st.set_all_apps(apps);
    st.set_view_mode(StartMenuViewMode::List);
    st.snap_open_settled();

    let win_sz = st.window_size_dip();
    let mut rt = rune::Runtime::new(st, apps_launcher_view, win_sz, rune::Env::new(true, 1.0));
    rt.frame(0.0);

    let (scroll_rect, _) = rt
        .presented("start-menu-list-scroll")
        .expect("list scroll viewport");
    let (a_rect_before, _) = rt
        .presented("start-list-sec-A")
        .expect("section A before scroll");

    // 1. Mouse wheel over the list scroll viewport must scroll the list down.
    let cx = scroll_rect[0] + scroll_rect[2] * 0.5;
    let cy = scroll_rect[1] + scroll_rect[3] * 0.5;
    rt.pointer_move(cx, cy);
    rt.wheel(cx, cy, -120.0);
    for i in 1..=10 {
        rt.frame(i as f64 / 60.0);
    }
    let a_y_after_wheel = rt
        .presented("start-list-sec-A")
        .map(|(r, _)| r[1])
        .unwrap_or(-9999.0);
    assert!(
        a_y_after_wheel < a_rect_before[1] - 20.0,
        "list view failed to scroll on mouse wheel! scroll_rect={scroll_rect:?} a_before={a_rect_before:?} a_after={a_y_after_wheel}"
    );

    // 2. Clicking '中' on the right-side index rail must jump directly to section '中'.
    let (zh_btn_x, zh_btn_y) = rt
        .find("start-list-jump-中")
        .expect("right rail '中' button");
    rt.pointer_move(zh_btn_x, zh_btn_y);
    rt.pointer_down(zh_btn_x, zh_btn_y);
    rt.pointer_up(zh_btn_x, zh_btn_y);
    rt.frame(12.0 / 60.0);
    let (zh_sec_rect, _) = rt
        .presented("start-list-sec-中")
        .expect("section 中 must become visible after clicking right index rail");
    assert!(
        zh_sec_rect[1] >= scroll_rect[1] - 2.0
            && zh_sec_rect[1] < scroll_rect[1] + scroll_rect[3],
        "clicking '中' did not scroll section into view: zh_sec={zh_sec_rect:?} scroll_rect={scroll_rect:?}"
    );

    // 3. Clicking 'A' on the right-side index rail must jump cleanly back to the top.
    let (a_btn_x, a_btn_y) = rt
        .find("start-list-jump-A")
        .expect("right rail 'A' button");
    rt.pointer_move(a_btn_x, a_btn_y);
    rt.pointer_down(a_btn_x, a_btn_y);
    rt.pointer_up(a_btn_x, a_btn_y);
    rt.frame(13.0 / 60.0);
    let (a_rect_after_jump, _) = rt
        .presented("start-list-sec-A")
        .expect("section A after jumping back");
    assert!(
        (a_rect_after_jump[1] - a_rect_before[1]).abs() < 2.0,
        "clicking 'A' did not jump back to top: after={a_rect_after_jump:?} before={a_rect_before:?}"
    );
}
