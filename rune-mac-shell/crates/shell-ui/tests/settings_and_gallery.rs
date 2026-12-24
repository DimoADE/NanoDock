use rune::{Env, Key, KeyEvent, Mods, Runtime};
use shell_ui::{
    RADIAL_CANVAS_SIZE_DIP, RadialMenuState, UiLocale,
    popover::gallery_window::{self, Gallery},
    radial_menu_view,
    settings_window::{
        self, Change, Control, Label, PAGE_COMPONENTS, PAGE_ISLAND_ADVANCED, PAGE_ISLAND_APPEARANCE,
    PAGE_ISLAND_GENERAL, PAGE_MONITOR_GENERAL,
        PAGE_MONITOR_GOVERNOR, PAGES, RadialOptionData, SettingsState, ShortcutControlData,
        ShortcutStatus, key_event_to_chord,
    },
    widget_renderer::WidgetGalleryTemplate,
};
use shell_widget_ir::{WidgetCardStyle, WidgetCategory, WidgetSize};
use std::sync::{Arc, Mutex};

fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.016);
}

#[test]
fn settings_list_and_slider_dispatch_selected_values() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let mut state = SettingsState {
        on_change: Some(Arc::new(move |event| log.lock().unwrap().push(event))),
        ..Default::default()
    };
    state.data.pages[0] = vec![
        (
            Label::MenuStyle,
            Control::Choice(0, vec!["Floating", "Tiled"]),
        ),
        (Label::Refresh, Control::Stops(60, vec![30, 60, 90, 144])),
    ];
    let mut rt = Runtime::new(
        state,
        settings_window::view,
        settings_window::SIZE,
        Env::new(false, 1.),
    );
    rt.frame(0.);
    click(&mut rt, "settings-MenuStyle-0-list");
    assert!(rt.state.open_list.is_some());
    click(&mut rt, "popup-opt-1");
    assert!(rt.state.open_list.is_none());
    let (x, y) = rt.find("settings-Refresh-1-slider").expect("slider");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 290., y);
    rt.frame(0.03);
    rt.pointer_up(x + 290., y);
    rt.frame(0.05);
    let events = events.lock().unwrap();
    assert!(
        matches!(events.first(), Some(Change::Set(Label::MenuStyle, 1))),
        "{events:?}"
    );
    assert!(
        matches!(events.last(), Some(Change::Set(Label::Refresh, 144))),
        "{events:?}"
    );
}

#[test]
fn gallery_drag_and_click_only_commit_on_save() {
    let saves = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&saves);
    let state = Gallery {
        templates: vec![WidgetGalleryTemplate {
            widget_id: "clock_calendar".into(),
            display_name: "Clock".into(),
            description: String::new(),
            category: WidgetCategory::Clock,
            supported_sizes: vec![WidgetSize::Small, WidgetSize::AccRect],
            default_size: WidgetSize::Small,
            builtin: true,
        }],
        save: Some(Arc::new(move |draft| {
            log.lock().unwrap().push(draft.clone());
            Ok(())
        })),
        ..Default::default()
    };
    let mut rt = Runtime::new(
        state,
        gallery_window::view,
        gallery_window::SIZE,
        Env::new(false, 1.),
    );
    rt.frame(0.);
    click(&mut rt, "add-0");
    assert_eq!(rt.state.draft.desktop.len(), 1);
    click(&mut rt, "remove-0");
    assert!(rt.state.draft.desktop.is_empty());
    for (key, target, expected) in [("library-0", 778., 1), ("placed-0", 300., 0)] {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_move(target, y);
        rt.frame(0.04);
        if key == "library-0" {
            assert!(rt.find("library-drop-space").is_some());
        }
        rt.pointer_up(target, y);
        rt.frame(0.06);
        assert_eq!(rt.state.draft.desktop.len(), expected, "{key}");
    }
    click(&mut rt, "add-0");
    click(&mut rt, "gallery-nc");
    assert!(rt.state.notifications);
    click(&mut rt, "add-0");
    for _ in 0..4 {
        click(&mut rt, "add-0");
    }
    assert_eq!(rt.state.draft.accessories.len(), 5);
    assert!(saves.lock().unwrap().is_empty());
    click(&mut rt, "gallery-save");
    let saved = saves.lock().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].desktop.len(), 1);
    assert_eq!(saved[0].accessories.len(), 5);
}

fn rect_of<S: 'static>(rt: &Runtime<S>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing presented rect for {key}"))
        .0
}

fn full_demo_templates() -> Vec<WidgetGalleryTemplate> {
    use WidgetCategory::*;
    let specs = [
        ("clock_calendar", "时钟与日程", Clock, vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::AccRect]),
        ("weather_air", "天气与空气", Weather, vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::AccRect]),
        ("focus_pomodoro", "专注番茄钟", Productivity, vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::AccRect]),
        ("reminders_tasks", "提醒与待办", Productivity, vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("system_pulse", "系统监控", System, vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::AccRect]),
        ("batteries_devices", "电池与设备", System, vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("desk_hub", "桌面媒体", Media, vec![WidgetSize::Medium, WidgetSize::AccRect]),
        ("stocks_crypto", "行情自选", Finance, vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("photos_memories", "精选影集", Photos, vec![WidgetSize::Small, WidgetSize::Large]),
        ("notes_quick", "快捷便签", Utilities, vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("shortcuts_quick", "快捷指令", Utilities, vec![WidgetSize::Small, WidgetSize::AccRect]),
    ];
    specs
        .into_iter()
        .map(|(id, name, category, supported_sizes)| WidgetGalleryTemplate {
            widget_id: id.into(),
            display_name: name.into(),
            description: String::new(),
            category,
            default_size: supported_sizes[0],
            supported_sizes,
            builtin: true,
        })
        .collect()
}

#[test]
fn gallery_sidebar_two_level_filtering_and_style_segment() {
    let saves = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&saves);
    let state = Gallery {
        templates: full_demo_templates(),
        save: Some(Arc::new(move |draft| {
            log.lock().unwrap().push(draft.clone());
            Ok(())
        })),
        ..Default::default()
    };
    let mut rt = Runtime::new(
        state,
        gallery_window::view,
        gallery_window::SIZE,
        Env::new(true, 1.),
    );
    rt.frame(0.);

    // Desktop has Photos subcategory; Notification Center does not (Photos has no accessory size).
    assert!(rt.find("gallery-desktop").is_some());
    assert!(rt.find("gallery-nc").is_some());
    assert!(rt.find("gallery-desktop-Photos").is_some());
    assert!(rt.find("gallery-nc-Photos").is_none());
    assert!(rt.find("gallery-nc-Weather").is_some());

    // Selecting a desktop subcategory filters to desktop widgets only and previews Desktop.
    click(&mut rt, "gallery-desktop-Weather");
    assert!(!rt.state.notifications);
    assert_eq!(rt.state.category, Some(WidgetCategory::Weather));
    assert!(rt.find("library-0").is_some());
    assert!(rt.find("library-1").is_some());
    assert!(rt.find("library-2").is_none());

    // Switching style segment on Desktop changes desktop_style only, leaving nc_style untouched.
    assert_eq!(rt.state.draft.desktop_style, WidgetCardStyle::LiquidGlass);
    assert_eq!(rt.state.draft.nc_style, WidgetCardStyle::LiquidGlass);
    let seg = rect_of(&rt, "gallery-style-segment");
    let orig_x = seg[0] + seg[2] * 0.78;
    let orig_y = seg[1] + seg[3] * 0.5;
    rt.pointer_move(orig_x, orig_y);
    rt.pointer_down(orig_x, orig_y);
    rt.pointer_up(orig_x, orig_y);
    rt.frame(0.03);
    assert_eq!(rt.state.draft.desktop_style, WidgetCardStyle::OriginalCard);
    assert_eq!(rt.state.draft.nc_style, WidgetCardStyle::LiquidGlass);

    // Selecting a Notification Center subcategory switches both library and preview to NC.
    click(&mut rt, "gallery-nc-Weather");
    assert!(rt.state.notifications);
    assert_eq!(rt.state.category, Some(WidgetCategory::Weather));
    assert_eq!(rt.state.active_card_style(), WidgetCardStyle::LiquidGlass);
    assert!(rt.find("library-0").is_some());
    assert!(rt.find("library-1").is_none());

    // Saving commits style change even without adding/removing items.
    click(&mut rt, "gallery-save");
    let saved = saves.lock().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].desktop_style, WidgetCardStyle::OriginalCard);
    assert_eq!(saved[0].nc_style, WidgetCardStyle::LiquidGlass);
}

#[test]
fn gallery_all_three_panes_scroll_to_last_item_without_truncation() {
    use shell_ui::popover::gallery_window::Item;

    let mut state = Gallery {
        templates: full_demo_templates(),
        ..Default::default()
    };
    for i in 0..10 {
        state.draft.desktop.push(Item {
            existing: None,
            widget: "clock_calendar".into(),
            size: WidgetSize::Small,
            name: format!("组件 {i}"),
        });
    }
    let mut rt = Runtime::new(
        state,
        gallery_window::view,
        gallery_window::SIZE,
        Env::new(true, 1.),
    );
    rt.frame(0.);

    // All 3 scroll viewports must stay strictly within window bounds (and preview above footer).
    let sb_vp = rect_of(&rt, "gallery-sidebar-scroll");
    let lib_vp = rect_of(&rt, "gallery-grid-None-false-");
    let prev_vp = rect_of(&rt, "preview-false");
    let save_rect = rect_of(&rt, "gallery-save");
    assert!(sb_vp[1] + sb_vp[3] <= gallery_window::SIZE.1 + 0.5, "sidebar vp {sb_vp:?}");
    assert!(lib_vp[1] + lib_vp[3] <= gallery_window::SIZE.1 + 0.5, "library vp {lib_vp:?}");
    assert!(prev_vp[1] + prev_vp[3] <= save_rect[1] + 0.5, "preview vp {prev_vp:?} overlaps save {save_rect:?}");
    assert!(save_rect[1] + save_rect[3] <= gallery_window::SIZE.1 + 0.5, "save clipped {save_rect:?}");

    // Scroll each pane all the way to the bottom and confirm its very last item is fully visible.
    let scroll_to_bottom = |rt: &mut Runtime<Gallery>, vp: [f32; 4]| {
        let cx = vp[0] + vp[2] * 0.5;
        let cy = vp[1] + vp[3] * 0.5;
        rt.pointer_move(cx, cy);
        for _ in 0..24 {
            rt.wheel(cx, cy, -320.0);
            rt.frame(0.016);
        }
        for _ in 0..8 {
            rt.frame(0.05);
        }
    };

    // 1. Sidebar: last item is gallery-nc-Utilities
    scroll_to_bottom(&mut rt, sb_vp);
    let last_sb = rect_of(&rt, "gallery-nc-Utilities");
    assert!(
        last_sb[1] + last_sb[3] <= sb_vp[1] + sb_vp[3] + 1.0,
        "sidebar last item clipped: item={last_sb:?} vp={sb_vp:?}"
    );

    // 2. Library: 16 desktop variants (indices 0..15)
    scroll_to_bottom(&mut rt, lib_vp);
    let last_lib = rect_of(&rt, "library-15");
    assert!(
        last_lib[1] + last_lib[3] <= lib_vp[1] + lib_vp[3] + 1.0,
        "library last card clipped: item={last_lib:?} vp={lib_vp:?}"
    );

    // 3. Preview: wheeling directly on top of a placed card also scrolls all the way to placed-9.
    let first_card = rect_of(&rt, "placed-0");
    let (card_cx, card_cy) = (first_card[0] + first_card[2] * 0.5, first_card[1] + first_card[3] * 0.5);
    rt.pointer_move(card_cx, card_cy);
    for _ in 0..24 { rt.wheel(card_cx, card_cy, -320.0); rt.frame(0.016); }
    for _ in 0..8 { rt.frame(0.05); }
    let last_prev = rect_of(&rt, "placed-9");
    assert!(last_prev[1] + last_prev[3] <= prev_vp[1] + prev_vp[3] + 1.0, "preview last card clipped: item={last_prev:?} vp={prev_vp:?}");
}

#[test]
fn settings_shortcuts_page_records_chords_and_toggles_radial_items() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let mut state = SettingsState {
        page: 17,
        on_change: Some(Arc::new(move |event| log.lock().unwrap().push(event))),
        ..Default::default()
    };
    state.data.pages[17] = vec![
        (
            Label::ShortcutOpenDock,
            Control::ShortcutBinding(ShortcutControlData {
                action_index: 0,
                enabled: true,
                chord: "Alt+D".into(),
                keycaps: vec!["Alt".into(), "D".into()],
                status: ShortcutStatus::Available,
                allows_middle_hold: false,
            }),
        ),
        (
            Label::RadialMenuSection,
            Control::RadialOption(RadialOptionData {
                id: "builtin:terminal".into(),
                title: "终端".into(),
                subtitle: None,
                slot_order: None,
                can_check: true,
                removable: false,
            }),
        ),
    ];

    let mut rt = Runtime::new(
        state,
        settings_window::view,
        settings_window::SIZE,
        Env::new(true, 1.),
    );
    rt.frame(0.);

    // Clicking recorder button enters recording state for action 0.
    click(&mut rt, "settings-ShortcutOpenDock-0-record");
    assert_eq!(rt.state.recording_shortcut, Some(0));

    // Chord conversion maps Alt+K cleanly and rejects bare keys.
    let bare = KeyEvent {
        key: Key::Text("k".into()),
        mods: Mods::default(),
    };
    assert_eq!(key_event_to_chord(&bare), None);
    let alt_k = KeyEvent {
        key: Key::Text("k".into()),
        mods: Mods {
            alt: true,
            ..Default::default()
        },
    };
    assert_eq!(key_event_to_chord(&alt_k).as_deref(), Some("Alt+K"));

    // Toggling the radial option checkbox emits ToggleRadialOption.
    click(&mut rt, "settings-RadialMenuSection-1-check");
    assert_eq!(rt.state.recording_shortcut, None);
    let captured = events.lock().unwrap();
    assert!(
        captured
            .iter()
            .any(|ev| matches!(ev, Change::ToggleRadialOption(id) if id == "builtin:terminal")),
        "{captured:?}"
    );
}

#[test]
fn radial_menu_view_renders_sectors_and_hub_across_appearances() {
    for (dark, rt_flag, active) in [
        (true, false, Some(0)),
        (false, false, Some(1)),
        (true, true, Some(2)),
        (true, false, None),
    ] {
        let state = RadialMenuState::demo_snapshot(dark, rt_flag, active);
        let mut rt = Runtime::new(
            state,
            radial_menu_view,
            (RADIAL_CANVAS_SIZE_DIP, RADIAL_CANVAS_SIZE_DIP),
            Env::new(dark, 1.),
        );
        rt.frame(0.);
        assert!(rt.find("radial-menu-disk").is_some());
        assert!(rt.find("radial-menu-hub").is_some());
        for i in 0..4 {
            assert!(rt.find(&format!("radial-sector-bg-{i}")).is_some());
            assert!(rt.find(&format!("radial-slot-content-{i}")).is_some());
        }
        if active.is_some() {
            assert!(rt.find("radial-hub-dir").is_some());
        } else {
            assert!(rt.find("radial-hub-cancel").is_some());
        }
    }
}

#[test]
fn nanofiles_settings_pages_render_switch_dispatch_and_search() {
    // Pages 0..17 remain strictly immutable; 18..=20 are NanoFiles, 21..=22 are NanoShot,
    // 23..=24 are NanoMonitor, 25..=26 are NanoSearch, 27..=28 are NanoArchive, 29 is NanoAppManager,
    // 30 is Components, and 31..=33 are NanoIsland General / Appearance / Advanced.
    assert_eq!(settings_window::PAGES.len(), 34);
    assert_eq!(settings_window::PAGES[0], Label::General);
    assert_eq!(settings_window::PAGES[17], Label::Shortcuts);
    assert_eq!(settings_window::PAGES[18], Label::FilesGeneral);
    assert_eq!(settings_window::PAGES[19], Label::FilesBehavior);
    assert_eq!(settings_window::PAGES[20], Label::FilesIntegration);
    assert_eq!(settings_window::PAGES[21], Label::ShotGeneral);
    assert_eq!(settings_window::PAGES[22], Label::ShotAnnotation);
    assert_eq!(settings_window::PAGES[23], Label::MonitorGeneral);
    assert_eq!(settings_window::PAGES[24], Label::MonitorGovernor);
    assert_eq!(settings_window::PAGES[25], Label::SearchGeneral);
    assert_eq!(settings_window::PAGES[26], Label::SearchIndex);
    assert_eq!(settings_window::PAGES[27], Label::ArchiveGeneral);
    assert_eq!(settings_window::PAGES[28], Label::ArchiveAssociation);
    assert_eq!(settings_window::PAGES[29], Label::AppMgrGeneral);
    assert_eq!(settings_window::PAGES[PAGE_COMPONENTS], Label::Components);
    assert_eq!(settings_window::PAGES[PAGE_ISLAND_GENERAL], Label::IslandGeneral);
    assert_eq!(settings_window::PAGES[PAGE_ISLAND_APPEARANCE], Label::IslandAppearance);
    assert_eq!(settings_window::PAGES[PAGE_ISLAND_ADVANCED], Label::IslandAdvanced);

    // Every new NanoFiles label translates cleanly across all 4 locales with no layout units.
    for &locale in UiLocale::ALL {
        for label in [
            Label::NanoFiles,
            Label::FilesGeneral,
            Label::FilesBehavior,
            Label::FilesIntegration,
            Label::FilesDefaultView,
            Label::FilesQuickLook,
            Label::FilesInterceptWinE,
            Label::FilesResetBookmarks,
            Label::ShortcutOpenFiles,
        ] {
            let text = label.text(locale);
            assert!(!text.trim().is_empty(), "{label:?} empty for {locale:?}");
            assert!(!text.contains("DIP") && !text.contains("::"));
        }
    }

    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let mut state = SettingsState {
        page: 18,
        on_change: Some(Arc::new(move |ev| log.lock().unwrap().push(ev))),
        ..Default::default()
    };
    state.data.locale = UiLocale::ZhCn;
    state.data.pages[18] = vec![
        (
            Label::FilesDefaultView,
            Control::Choice(0, vec!["列表", "图标", "分栏"]),
        ),
        (Label::FilesFoldersFirst, Control::Switch(true)),
    ];
    state.data.pages[19] = vec![
        (Label::FilesQuickLook, Control::Switch(true)),
        (Label::FilesClearThumbnailCache, Control::Command),
    ];
    state.data.pages[20] = vec![
        (Label::FilesEnabled, Control::Switch(true)),
        (Label::FilesCustomBookmarkCount, Control::Detail("2".into())),
        (Label::FilesResetBookmarks, Control::Command),
    ];

    for (dark, rt_flag) in [(false, false), (true, false), (true, true)] {
        let mut s = SettingsState {
            page: 18,
            ..Default::default()
        };
        s.data = state.data.clone();
        s.data.dark = dark;
        s.data.reduce_transparency = rt_flag;
        let mut rt = Runtime::new(
            s,
            settings_window::view,
            settings_window::SIZE,
            Env::new(dark, 1.),
        );
        rt.frame(0.);
        assert!(rt.find("settings-nav-NanoFiles").is_some());
        assert!(rt.find("settings-tab-18").is_some());
        assert!(rt.find("settings-tab-19").is_some());
        assert!(rt.find("settings-tab-20").is_some());
        assert!(rt.find("settings-FilesDefaultView-0-list").is_some());
    }

    let mut rt = Runtime::new(
        state,
        settings_window::view,
        settings_window::SIZE,
        Env::new(true, 1.),
    );
    rt.frame(0.);

    // Toggle switch on page 18, scroll sidebar to reveal NanoFiles section, and visit pages 19 & 20.
    click(&mut rt, "settings-FilesFoldersFirst-1-switch");
    rt.update(|_, tx| tx.scroll_into_view("settings-tab-19"));
    for _ in 0..6 {
        rt.frame(0.05);
    }
    click(&mut rt, "settings-tab-19");
    assert_eq!(rt.state.page, 19);
    click(&mut rt, "settings-FilesClearThumbnailCache-1");
    rt.update(|_, tx| tx.scroll_into_view("settings-tab-20"));
    for _ in 0..6 {
        rt.frame(0.05);
    }
    click(&mut rt, "settings-tab-20");
    assert_eq!(rt.state.page, 20);
    click(&mut rt, "settings-FilesResetBookmarks-2");

    // Search for a NanoFiles setting from page 19 and verify it hits & reveals page 19.
    rt.update(|s, tx| {
        s.page = 0;
        s.query = rune::TextEdit::new("Quick Look");
        tx.scroll_to_instant("settings-sidebar-scroll", 0., 0.);
    });
    rt.frame(0.016);
    assert!(rt.find("settings-results-19").is_some());
    click(&mut rt, "settings-hit-19-0");
    assert_eq!(rt.state.page, 19);
    assert_eq!(rt.state.search_target, Some((19, 0)));

    let captured = events.lock().unwrap();
    assert!(
        captured
            .iter()
            .any(|ev| matches!(ev, Change::Set(Label::FilesFoldersFirst, 0))),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|ev| matches!(ev, Change::Command(Label::FilesClearThumbnailCache))),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|ev| matches!(ev, Change::Command(Label::FilesResetBookmarks))),
        "{captured:?}"
    );
}

#[test]
fn settings_nanomonitor_pages_render_and_dispatch_changes() {
    assert_eq!(PAGES.len(), 34);
    assert_eq!(PAGE_MONITOR_GENERAL, 23);
    assert_eq!(PAGE_MONITOR_GOVERNOR, 24);
    assert_eq!(settings_window::PAGE_SEARCH_GENERAL, 25);
    assert_eq!(settings_window::PAGE_SEARCH_INDEX, 26);
    assert_eq!(settings_window::PAGE_ARCHIVE_GENERAL, 27);
    assert_eq!(settings_window::PAGE_ARCHIVE_ASSOCIATION, 28);
    assert_eq!(settings_window::PAGE_APPMGR_GENERAL, 29);
    assert_eq!(
        &PAGES[..18],
        &[
            Label::General,
            Label::Common,
            Label::Common,
            Label::Launcher,
            Label::Advanced,
            Label::Notifications,
            Label::Exclusions,
            Label::About,
            Label::DockItems,
            Label::Services,
            Label::Features,
            Label::Controls,
            Label::Time,
            Label::Data,
            Label::DockBlock,
            Label::NotificationBlock,
            Label::DockContextMenu,
            Label::Shortcuts,
        ]
    );
    assert_eq!(PAGES[18], Label::FilesGeneral);
    assert_eq!(PAGES[19], Label::FilesBehavior);
    assert_eq!(PAGES[20], Label::FilesIntegration);
    assert_eq!(PAGES[21], Label::ShotGeneral);
    assert_eq!(PAGES[22], Label::ShotAnnotation);
    assert_eq!(PAGES[PAGE_MONITOR_GENERAL], Label::MonitorGeneral);
    assert_eq!(PAGES[PAGE_MONITOR_GOVERNOR], Label::MonitorGovernor);

    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let mut state = SettingsState {
        page: PAGE_MONITOR_GENERAL,
        on_change: Some(Arc::new(move |event| log.lock().unwrap().push(event))),
        ..Default::default()
    };
    state.data.locale = UiLocale::ZhCn;
    state.data.pages[PAGE_MONITOR_GENERAL] = vec![
        (Label::MonitorSectionGeneral, Control::Section),
        (Label::MonitorEnabled, Control::Switch(true)),
        (
            Label::MonitorProtectCriticalProcesses,
            Control::LockedSwitch(true),
        ),
        (Label::MonitorOpenNow, Control::Command),
        (
            Label::MonitorDefaultTab,
            Control::Choice(
                0,
                vec![
                    Label::MonitorTabOverview.text(UiLocale::ZhCn),
                    Label::MonitorTabProcesses.text(UiLocale::ZhCn),
                    Label::MonitorTabStartup.text(UiLocale::ZhCn),
                    Label::MonitorTabServices.text(UiLocale::ZhCn),
                ],
            ),
        ),
        (Label::MonitorDefaultGroupByApp, Control::Switch(false)),
        (Label::MonitorShowHeatShading, Control::Switch(true)),
        (Label::MonitorShowDeviceDrawer, Control::Switch(true)),
        (Label::MonitorSectionTakeover, Control::Section),
        (Label::MonitorReplaceTaskMgrIfeo, Control::Switch(false)),
        (Label::MonitorInterceptCtrlShiftEsc, Control::Switch(true)),
        (
            Label::MonitorTakeoverStatus,
            Control::Detail("IFEO 已就绪".into()),
        ),
        (Label::MonitorRestoreNativeTaskMgr, Control::ConfirmAction),
        (Label::MonitorLaunchNativeTaskMgr, Control::Command),
    ];
    state.data.pages[PAGE_MONITOR_GOVERNOR] = vec![
        (Label::MonitorGovernorSection, Control::Section),
        (
            Label::MonitorGovernorCpuThreshold,
            Control::Step(85, 50, 98, 1),
        ),
        (Label::MonitorRulesSection, Control::Section),
        (
            Label::MonitorRulesSection,
            Control::ProcessRule {
                process_name: "chrome.exe".into(),
                action_summary: Label::MonitorRuleEcoQos.text(UiLocale::ZhCn).into(),
                enabled: true,
            },
        ),
    ];

    let mut rt = Runtime::new(
        state,
        settings_window::view,
        settings_window::SIZE,
        Env::new(true, 1.),
    );
    rt.frame(0.);

    // Sidebar exposes the NanoMonitor group and both pages.
    assert!(rt.find("settings-nav-NanoMonitor").is_some());
    assert!(rt.find("settings-tab-23").is_some());
    assert!(rt.find("settings-tab-24").is_some());

    // Page 23: Switch dispatches Set, LockedSwitch stays non-interactive, Command dispatches OpenNow.
    click(&mut rt, "settings-MonitorEnabled-1-switch");
    let before_locked = events.lock().unwrap().len();
    click(&mut rt, "settings-MonitorProtectCriticalProcesses-2-locked-switch");
    assert_eq!(events.lock().unwrap().len(), before_locked);
    click(&mut rt, "settings-MonitorOpenNow-3");

    // NanoMonitor v2 view preference switches and Argus takeover section controls on page 23.
    click(&mut rt, "settings-MonitorDefaultGroupByApp-5-switch");
    click(&mut rt, "settings-MonitorShowHeatShading-6-switch");
    click(&mut rt, "settings-MonitorShowDeviceDrawer-7-switch");

    // Scroll page 23 content down so the takeover section rows sit cleanly inside the viewport.
    let page_vp = rect_of(&rt, "settings-page-23");
    let pg_cx = page_vp[0] + page_vp[2] * 0.5;
    let pg_cy = page_vp[1] + page_vp[3] * 0.5;
    rt.pointer_move(pg_cx, pg_cy);
    for _ in 0..16 {
        rt.wheel(pg_cx, pg_cy, -240.0);
        rt.frame(0.016);
    }
    for _ in 0..6 {
        rt.frame(0.05);
    }
    assert!(rt.find("settings-group-23-MonitorSectionTakeover").is_some());
    assert!(rt.find("settings-MonitorTakeoverStatus-11").is_some());
    click(&mut rt, "settings-MonitorReplaceTaskMgrIfeo-9-switch");
    click(&mut rt, "settings-MonitorInterceptCtrlShiftEsc-10-switch");
    click(&mut rt, "settings-MonitorRestoreNativeTaskMgr-12");
    assert_eq!(rt.state.confirming, Some(Label::MonitorRestoreNativeTaskMgr));
    click(&mut rt, "settings-MonitorRestoreNativeTaskMgr-12-Confirm");
    assert_eq!(rt.state.confirming, None);
    click(&mut rt, "settings-MonitorLaunchNativeTaskMgr-13");

    // Scroll the sidebar down to reveal the NanoMonitor section, then click page 24.
    let sb = rect_of(&rt, "settings-sidebar-scroll");
    let sb_cx = sb[0] + sb[2] * 0.5;
    let sb_cy = sb[1] + sb[3] * 0.5;
    rt.pointer_move(sb_cx, sb_cy);
    for _ in 0..24 {
        rt.wheel(sb_cx, sb_cy, -240.0);
        rt.frame(0.016);
    }
    for _ in 0..6 {
        rt.frame(0.05);
    }
    click(&mut rt, "settings-tab-24");
    assert_eq!(rt.state.page, PAGE_MONITOR_GOVERNOR);
    let (sx, sy) = rt
        .find("settings-MonitorGovernorCpuThreshold-1-slider")
        .expect("threshold slider");
    rt.pointer_move(sx, sy);
    rt.pointer_down(sx, sy);
    rt.pointer_move(sx + 200., sy);
    rt.frame(0.03);
    rt.pointer_up(sx + 200., sy);
    rt.frame(0.05);

    click(&mut rt, "settings-MonitorRulesSection-3-enabled");
    click(&mut rt, "settings-MonitorRulesSection-3-remove");

    {
        let captured = events.lock().unwrap();
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Set(Label::MonitorEnabled, 0))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Command(Label::MonitorOpenNow))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Set(Label::MonitorDefaultGroupByApp, 1))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Set(Label::MonitorShowHeatShading, 0))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Set(Label::MonitorShowDeviceDrawer, 0))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Set(Label::MonitorReplaceTaskMgrIfeo, 1))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Set(Label::MonitorInterceptCtrlShiftEsc, 0))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Command(Label::MonitorRestoreNativeTaskMgr))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Command(Label::MonitorLaunchNativeTaskMgr))),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|ev| matches!(ev, Change::Set(Label::MonitorGovernorCpuThreshold, 98))),
            "{captured:?}"
        );
        assert!(
            captured.iter().any(|ev| matches!(
                ev,
                Change::ToggleMonitorRule(name, false) if name == "chrome.exe"
            )),
            "{captured:?}"
        );
        assert!(
            captured.iter().any(|ev| matches!(
                ev,
                Change::RemoveMonitorRule(name) if name == "chrome.exe"
            )),
            "{captured:?}"
        );
    }

    // Search locates LockedSwitch on page 23 and navigates to it.
    rt.update(|s, tx| {
        s.query = rune::TextEdit::new("保护关键");
        tx.scroll_to_instant("settings-sidebar-scroll", 0., 0.);
    });
    rt.frame(0.016);
    click(&mut rt, "settings-hit-23-2");
    assert_eq!(rt.state.page, PAGE_MONITOR_GENERAL);
    assert_eq!(rt.state.search_target, Some((PAGE_MONITOR_GENERAL, 2)));

    // Search locates takeover controls and detail status on page 23.
    rt.update(|s, tx| {
        s.query = rune::TextEdit::new("Ctrl+Shift+Esc");
        tx.scroll_to_instant("settings-sidebar-scroll", 0., 0.);
    });
    rt.frame(0.016);
    click(&mut rt, "settings-hit-23-10");
    assert_eq!(rt.state.page, PAGE_MONITOR_GENERAL);
    assert_eq!(rt.state.search_target, Some((PAGE_MONITOR_GENERAL, 10)));

    rt.update(|s, tx| {
        s.query = rune::TextEdit::new("IFEO");
        tx.scroll_to_instant("settings-sidebar-scroll", 0., 0.);
    });
    rt.frame(0.016);
    click(&mut rt, "settings-hit-23-11");
    assert_eq!(rt.state.page, PAGE_MONITOR_GENERAL);
    assert_eq!(rt.state.search_target, Some((PAGE_MONITOR_GENERAL, 11)));

    // Search locates ProcessRule by process name on page 24 and navigates to it.
    rt.update(|s, tx| {
        s.query = rune::TextEdit::new("chrome.exe");
        tx.scroll_to_instant("settings-sidebar-scroll", 0., 0.);
    });
    rt.frame(0.016);
    click(&mut rt, "settings-hit-24-3");
    assert_eq!(rt.state.page, PAGE_MONITOR_GOVERNOR);
    assert_eq!(rt.state.search_target, Some((PAGE_MONITOR_GOVERNOR, 3)));

    // Search by "NanoMonitor" matches items across both page 23 and page 24.
    rt.update(|s, tx| {
        s.query = rune::TextEdit::new("NanoMonitor");
        tx.scroll_to_instant("settings-sidebar-scroll", 0., 0.);
    });
    rt.frame(0.016);
    assert!(rt.find("settings-hit-23-1").is_some());
    assert!(rt.find("settings-hit-24-1").is_some());

    // All four locales for NanoMonitor labels must be non-empty and pass Gate 26 copy rules.
    for label in [
        Label::NanoMonitor,
        Label::MonitorGeneral,
        Label::MonitorGovernor,
        Label::MonitorEnabled,
        Label::MonitorSampleInterval,
        Label::MonitorDefaultTab,
        Label::MonitorProtectCriticalProcesses,
        Label::MonitorOpenNow,
        Label::MonitorGovernorEnabled,
        Label::MonitorGovernorCpuThreshold,
        Label::MonitorRulesSection,
        Label::MonitorRulesEmpty,
        Label::MonitorRulesClearAll,
        Label::ShortcutOpenMonitor,
        Label::MonitorProtectedBadge,
        Label::MonitorSectionTakeover,
        Label::MonitorReplaceTaskMgrIfeo,
        Label::MonitorInterceptCtrlShiftEsc,
        Label::MonitorTakeoverStatus,
        Label::MonitorRestoreNativeTaskMgr,
        Label::MonitorLaunchNativeTaskMgr,
        Label::MonitorDefaultGroupByApp,
        Label::MonitorShowHeatShading,
        Label::MonitorShowDeviceDrawer,
        Label::MonitorTabOverview,
        Label::MonitorTabStartup,
        Label::MonitorTabServices,
    ] {
        for locale in [UiLocale::ZhCn, UiLocale::ZhTw, UiLocale::ZhHk, UiLocale::EnUs] {
            let text = label.text(locale);
            assert!(!text.trim().is_empty(), "{label:?} {locale:?} empty");
            assert!(!text.contains("DIP"), "{label:?} {locale:?}: {text}");
            assert!(!text.contains("::"), "{label:?} {locale:?}: {text}");
            let has_px = text
                .match_indices("px")
                .any(|(i, _)| text[..i].trim_end().ends_with(|c: char| c.is_ascii_digit()));
            assert!(!has_px, "{label:?} {locale:?} contains px unit: {text}");
        }
    }
}

#[test]
fn gallery_workshop_tab_creates_reviews_and_adds_custom_widget() {
    use shell_ui::popover::gallery_workshop::{
        CustomWidgetStatusView, WorkshopAction, WorkshopCatalogItemView, WorkshopPendingReview,
        WorkshopState, WorkshopSyncResult,
    };

    let actions = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&actions);
    let mut state = Gallery {
        locale: UiLocale::ZhCn,
        workshop: WorkshopState {
            catalog: vec![WorkshopCatalogItemView {
                id: "workshop_habit_counter".into(),
                name: "习惯打卡计数器".into(),
                description: "本地持久化打卡".into(),
                author: "NanoDock".into(),
                version: "1.0.0".into(),
                permissions: vec!["storage.kv".into()],
                allow_domains: Vec::new(),
                sizes: vec![WidgetSize::Small],
                installed: false,
                script_url: "https://example.com/counter.rn".into(),
            }],
            on_action: Some(Arc::new(move |act| {
                log.lock().unwrap().push(act.clone());
                match act {
                    WorkshopAction::CreateStarter { .. } => Ok(WorkshopSyncResult {
                        custom_widgets: Some(vec![CustomWidgetStatusView {
                            widget_id: "diy_habit_counter".into(),
                            display_name: "打卡计数器".into(),
                            description: "DIY 模板".into(),
                            sizes: vec![WidgetSize::Small],
                            permissions: vec!["storage.kv".into()],
                            compile_error: None,
                        }]),
                        notice: Some("已创建".into()),
                        ..Default::default()
                    }),
                    WorkshopAction::ReviewCatalogItem { catalog_id } => Ok(WorkshopSyncResult {
                        pending_review: Some(WorkshopPendingReview {
                            widget_id: catalog_id.clone(),
                            display_name: "习惯打卡计数器".into(),
                            author: "NanoDock".into(),
                            description: "本地持久化打卡".into(),
                            permissions: vec!["storage.kv".into()],
                            allow_domains: Vec::new(),
                            source_ref: catalog_id,
                            is_url: false,
                        }),
                        ..Default::default()
                    }),
                    WorkshopAction::ConfirmInstall { .. } => Ok(WorkshopSyncResult {
                        clear_review: true,
                        notice: Some("已安全安装".into()),
                        ..Default::default()
                    }),
                    _ => Ok(WorkshopSyncResult::default()),
                }
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    state.select(false, None);

    let mut rt = Runtime::new(
        state,
        gallery_window::view,
        gallery_window::SIZE,
        Env::new(false, 1.0),
    );
    rt.frame(0.0);
    click(&mut rt, "gallery-workshop");
    assert!(rt.state.workshop.active);
    assert!(rt.find("gallery-workshop-pane").is_some());

    click(&mut rt, "ws-new-tpl-0");
    assert_eq!(rt.state.workshop.custom_widgets.len(), 1);

    click(&mut rt, "ws-add-custom-0");
    assert_eq!(rt.state.draft.desktop.len(), 1);
    assert_eq!(rt.state.draft.desktop[0].widget, "diy_habit_counter");

    click(&mut rt, "ws-install-cat-0");
    assert!(rt.state.workshop.pending_review.is_some());
    assert!(rt.find("ws-security-review").is_some());

    click(&mut rt, "ws-review-confirm");
    assert!(rt.state.workshop.pending_review.is_none());
    assert_eq!(actions.lock().unwrap().len(), 3);
}

#[test]
fn settings_components_first_run_locks_tabs_until_save_and_supports_direct_close() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let mut state = SettingsState {
        on_change: Some(Arc::new(move |ev| log.lock().unwrap().push(ev))),
        ..Default::default()
    };
    state.data.locale = UiLocale::ZhCn;
    state.data.pages[0] = vec![(Label::Animations, Control::Switch(true))];
    state.enter_first_run_components();

    let mut rt = Runtime::new(
        state,
        settings_window::view,
        settings_window::SIZE,
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    // First-run entry lands on PAGE_COMPONENTS above Global Style (page 0) with intro text.
    assert_eq!(rt.state.page, PAGE_COMPONENTS);
    assert!(rt.find("settings-tab-30").is_some());
    assert!(rt.find("settings-components-first-run-header").is_some());
    assert!(rt.find("settings-components-lock-notice").is_none());
    assert!(rt.find("settings-component-switch-nanocenter").is_some());
    assert!(rt.find("settings-component-switch-nanoisland").is_some());
    assert!(rt.find("settings-component-switch-nanosearch").is_some());
    assert!(rt.find("settings-component-switch-nanofiles").is_some());
    assert!(rt.find("settings-components-save").is_some());

    // Clicking another sidebar menu while locked keeps PAGE_COMPONENTS and shows lock prompt.
    click(&mut rt, "settings-tab-0");
    assert_eq!(rt.state.page, PAGE_COMPONENTS);
    assert_eq!(
        rt.state.lock_notice.as_deref(),
        Some("请先选择启用的组件并点击 保存并启用")
    );
    assert!(rt.find("settings-components-lock-notice").is_some());

    // Toggling NanoIsland, NanoFiles & NanoSearch updates draft without dispatching SaveComponents yet.
    click(&mut rt, "settings-component-switch-nanoisland");
    click(&mut rt, "settings-component-switch-nanofiles");
    click(&mut rt, "settings-component-switch-nanosearch");
    assert!(!rt.state.component_draft.nanoisland);
    assert!(!rt.state.component_draft.nanofiles);
    assert!(!rt.state.component_draft.nanosearch);
    assert!(events.lock().unwrap().is_empty());

    // Clicking "保存并启用" dispatches SaveComponents, unlocks tabs, and hides first-run text.
    click(&mut rt, "settings-components-save");
    assert!(!rt.state.first_run_setup_locked);
    assert!(rt.state.lock_notice.is_none());
    assert!(rt.find("settings-components-first-run-header").is_none());
    {
        let evs = events.lock().unwrap();
        assert_eq!(evs.len(), 1);
        match &evs[0] {
            Change::SaveComponents(sel) => {
                assert!(sel.nanodock_taskbar);
                assert!(sel.nanocenter_start_menu);
                assert!(!sel.nanoisland);
                assert!(!sel.nanosearch);
                assert!(!sel.nanofiles);
            }
            other => panic!("expected Change::SaveComponents, got {other:?}"),
        }
    }

    // After unlocking, navigating to Global Style (page 0) succeeds normally.
    click(&mut rt, "settings-tab-0");
    assert_eq!(rt.state.page, 0);

    // Direct close during first-run locked mode emits DismissFirstRunSetup.
    let close_events = Arc::new(Mutex::new(Vec::new()));
    let close_log = Arc::clone(&close_events);
    let mut locked_state = SettingsState {
        on_change: Some(Arc::new(move |ev| close_log.lock().unwrap().push(ev))),
        ..Default::default()
    };
    locked_state.enter_first_run_components();
    let mut rt_close = Runtime::new(
        locked_state,
        settings_window::view,
        settings_window::SIZE,
        Env::new(false, 1.0),
    );
    rt_close.frame(0.0);
    click(&mut rt_close, "settings-win-close");
    assert!(!rt_close.state.first_run_setup_locked);
    assert!(matches!(
        close_events.lock().unwrap().as_slice(),
        [Change::DismissFirstRunSetup]
    ));
}

#[test]
fn gallery_island_fourteen_islands_config_and_account_forms_work_cleanly() {
    use shell_island_core::{
        AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
        MailAccountSummary, MailProviderKind,
    };
    use shell_ui::popover::{
        gallery_island::{GalleryIslandAction, GalleryIslandState},
        gallery_island_catalog::IslandCatalogCategory,
    };

    let actions = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&actions);
    let state = Gallery {
        locale: UiLocale::ZhCn,
        island_studio: GalleryIslandState {
            on_action: Some(Arc::new(move |act| log.lock().unwrap().push(act))),
            mail_accounts: vec![MailAccountSummary {
                account_id: "mail:demo@qq.com".into(),
                label: "QQ 主邮箱".into(),
                provider: MailProviderKind::Qq,
                email: "demo@qq.com".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                use_windows_proxy: false,
                enabled: true,
                status_text: "已同步".into(),
                healthy: true,
            }],
            calendar_accounts: vec![CalendarAccountSummary {
                account_id: "cal:feishu:me".into(),
                label: "飞书日历".into(),
                provider: CalendarProviderKind::Feishu,
                endpoint_url: "https://caldav.feishu.cn/".into(),
                username: "me@corp.cn".into(),
                enabled: true,
                status_text: "已同步".into(),
                healthy: true,
            }],
            ai_accounts: vec![AiAccountSummary {
                account_id: "ai:claude:max".into(),
                label: "Claude Max".into(),
                provider: AiProviderKind::Claude,
                endpoint_url: String::new(),
                enabled: true,
                pin_on_resident_bar: true,
                auto_discovered: true,
                status_text: "78%".into(),
                healthy: true,
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(
        state.island_studio.settings.mounted_plugins.is_empty(),
        "desk_hub must never be mounted by default"
    );
    assert_eq!(state.island_studio.settings.page_order.len(), 14);

    let mut rt = Runtime::new(
        state,
        gallery_window::view,
        gallery_window::SIZE,
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    // Sidebar lists root NanoIsland + all 14 real islands 1:1.
    assert!(rt.find("gallery-island").is_some());
    for cat in IslandCatalogCategory::ALL {
        let key = format!("gallery-island-cat-{}", cat.key_slug());
        rt.update(|_, tx| tx.scroll_into_view(&key));
        rt.frame(0.016);
        assert!(rt.find(&key).is_some(), "missing sidebar island {key}");
    }

    // Root overview renders 14-island ordering & MacSwitch toggles (no fake 36 catalog cards).
    rt.update(|g, _| g.select_island());
    rt.frame(0.016);
    assert!(rt.find("gallery-island-overview-pane").is_some());
    assert!(rt.find("island-overview-list-form").is_some());
    assert!(rt.find("island-overview-row-media").is_some());
    assert!(rt.find("island-card-ai.dimo").is_none());
    click(&mut rt, "island-overview-toggle-calendar");
    assert!(!rt.state.island_studio.settings.enable_calendar);
    click(&mut rt, "island-overview-toggle-calendar");
    assert!(rt.state.island_studio.settings.enable_calendar);

    // Media island config: MacSegmentedControl font size, offset (-0.5s / reset / +0.5s), MacSwitch lyrics.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Media)));
    rt.frame(0.016);
    assert!(rt.find("gallery-island-config-pane-media").is_some());
    assert!(rt.find("island-preview-live-host").is_some());
    assert!(rt.find("island-full-cards-section").is_none());
    let media_pane = rect_of(&rt, "gallery-island-config-pane-media");
    for i in 0..7 {
        let chip_r = rect_of(&rt, &format!("island-media-source-{i}"));
        assert!(
            chip_r[0] + chip_r[2] <= media_pane[0] + media_pane[2] + 1.0,
            "media source chip {i} overflows left pane: chip={chip_r:?} pane={media_pane:?}"
        );
    }
    click(&mut rt, "island-media-source-2"); // NetEase
    assert_eq!(rt.state.island_studio.settings.media_source_mode, 2);
    rt.update(|_, tx| tx.scroll_into_view("island-media-font-size-segment-2"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-media-font-size-segment-2"); // 14
    assert_eq!(rt.state.island_studio.settings.media_lyric_font_size, 14);
    rt.update(|_, tx| tx.scroll_into_view("island-media-offset-plus"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-media-offset-plus");
    assert_eq!(rt.state.island_studio.settings.media_lyric_offset_ms, 500);
    click(&mut rt, "island-media-offset-reset");
    assert_eq!(rt.state.island_studio.settings.media_lyric_offset_ms, 0);
    rt.update(|_, tx| tx.scroll_into_view("island-media-island-lyrics"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-media-island-lyrics");
    assert!(rt.state.island_studio.settings.resident_lyric_takeover);

    // Health island config: header MacSwitch + 4 MacSegmentedControl rows.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Health)));
    rt.frame(0.016);
    click(&mut rt, "island-config-enable-health");
    assert!(!rt.state.island_studio.settings.enable_health);
    click(&mut rt, "island-config-enable-health");
    assert!(rt.state.island_studio.settings.enable_health);
    click(&mut rt, "island-health-goal-segment-2"); // 2.5L -> 2500 ml
    assert_eq!(rt.state.island_studio.settings.health_water_goal_ml, 2500);
    click(&mut rt, "island-health-cup-segment-2"); // 350 ml
    assert_eq!(rt.state.island_studio.settings.health_water_cup_ml, 350);
    click(&mut rt, "island-health-sedentary-segment-2"); // 60m
    assert_eq!(rt.state.island_studio.settings.health_sedentary_mins, 60);
    click(&mut rt, "island-health-eyecare-segment-1"); // 30m
    assert_eq!(rt.state.island_studio.settings.health_eye_care_mins, 30);

    // Messages & Devices config: MacSwitch + MacSegmentedControl dispatch Update.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Messages)));
    rt.frame(0.016);
    click(&mut rt, "island-im-show-preview");
    assert!(rt.state.island_studio.settings.im_show_preview);
    click(&mut rt, "island-im-wechat");
    assert!(!rt.state.island_studio.settings.im_enable_wechat);
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Devices)));
    rt.frame(0.016);
    click(&mut rt, "island-devices-threshold-segment-3"); // 30%
    assert_eq!(rt.state.island_studio.settings.wireless_low_battery_threshold, 30);

    // Mail island config: Outlook OAuth2 tip, zero-overflow preset grid, MacSecureField reveal,
    // quick OTP toggle instant projection, Upsert/Sync/Delete.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Mail)));
    rt.frame(0.016);
    assert!(rt.find("gallery-island-config-pane-mail").is_some());
    assert!(rt.find("island-mail-otp-card").is_some());
    let mail_pane = rect_of(&rt, "gallery-island-config-pane-mail");
    for i in 0..8 {
        rt.update(|_, tx| tx.scroll_into_view(format!("island-mail-provider-{i}")));
        rt.frame(0.016);
        let chip_r = rect_of(&rt, &format!("island-mail-provider-{i}"));
        assert!(
            chip_r[0] + chip_r[2] <= mail_pane[0] + mail_pane[2] + 1.0,
            "mail provider chip {i} overflows left pane: chip={chip_r:?} pane={mail_pane:?}"
        );
    }
    click(&mut rt, "island-mail-provider-4"); // Outlook preset
    assert_eq!(rt.state.island_studio.mail_draft.provider, MailProviderKind::Outlook);
    assert_eq!(rt.state.island_studio.mail_draft.imap_host.text, "outlook.office365.com");
    assert!(rt.find("island-mail-outlook-oauth-tip").is_some());
    rt.update(|_, tx| tx.scroll_into_view("island-mail-input-password"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "reveal");
    assert!(rt.state.island_studio.mail_draft.password_revealed);
    assert!(rt.state.island_studio.mail_draft.password.is_revealed());
    rt.update(|g, _| {
        g.island_studio.mail_draft.email = rune::TextEdit::new("alice@outlook.com");
        g.island_studio.mail_draft.password = rune::TextEdit::new("app-code-1234");
    });
    rt.frame(0.016);
    rt.update(|_, tx| tx.scroll_into_view("island-mail-submit-btn"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-submit-btn");
    assert!(!rt.state.island_studio.mail_draft.password_revealed);
    rt.update(|_, tx| tx.scroll_into_view("island-mail-otp-enabled"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-otp-enabled");
    assert!(!rt.state.island_studio.settings.mail_otp_enabled);
    assert!(
        rt.find("island-mail-otp-card").is_none(),
        "turning off mail_otp_enabled must immediately hide the preview OTP side card"
    );
    rt.update(|_, tx| tx.scroll_into_view("island-mail-otp-hide-segment-2"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-otp-hide-segment-2"); // 5m -> 300s
    assert_eq!(rt.state.island_studio.settings.mail_otp_auto_hide_secs, 300);
    rt.update(|_, tx| tx.scroll_into_view("island-mail-acct-sync-0"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-acct-sync-0");
    click(&mut rt, "island-mail-acct-del-0");

    // Mail quick-jump authorization link + Calendar & AI Quota onboarding forms emit typed actions.
    rt.update(|g, _| {
        g.select_island_category(Some(IslandCatalogCategory::Mail));
        g.island_studio.mail_draft.apply_provider_preset(shell_island_core::MailProviderKind::Gmail);
    });
    rt.frame(0.016);
    assert!(rt.find("island-mail-provider-guide").is_some() && rt.find("island-mail-auth-link-btn").is_some());
    rt.update(|_, tx| tx.scroll_into_view("island-mail-auth-link-btn"));
    for _ in 0..4 { rt.frame(0.05); }
    click(&mut rt, "island-mail-auth-link-btn");
    rt.update(|g, _| g.island_studio.mail_draft.apply_provider_preset(shell_island_core::MailProviderKind::CustomImap));
    rt.frame(0.016);
    assert!(rt.find("island-mail-auth-link-btn").is_none());

    rt.update(|g, _| {
        g.select_island_category(Some(IslandCatalogCategory::Calendar));
        g.island_studio.calendar_draft.username = rune::TextEdit::new("bob@feishu.cn");
        g.island_studio.calendar_draft.password = rune::TextEdit::new("cal-token");
        g.island_studio.submit_calendar_draft(UiLocale::ZhCn);
        g.select_island_category(Some(IslandCatalogCategory::AiQuota));
    });
    rt.frame(0.016);
    assert!(rt.find("island-ai-input-endpoint").is_none() && rt.find("island-ai-input-key").is_none());
    rt.update(|g, _| {
        assert!(g.island_studio.submit_ai_draft(UiLocale::ZhCn));
        g.island_studio.ai_draft.apply_connect_mode(shell_ui::popover::gallery_island::AiProviderConnectMode::OfficialApiKey);
    });
    rt.frame(0.016);
    assert!(rt.find("island-ai-input-endpoint").is_none() && rt.find("island-ai-input-key").is_some());
    rt.update(|g, _| {
        assert!(!g.island_studio.submit_ai_draft(UiLocale::ZhCn));
        g.island_studio.ai_draft.api_key = rune::TextEdit::new("sk-test-key");
        assert!(g.island_studio.submit_ai_draft(UiLocale::ZhCn));
        g.island_studio.ai_draft.apply_connect_mode(shell_ui::popover::gallery_island::AiProviderConnectMode::CustomRelay);
    });
    rt.frame(0.016);
    assert!(rt.find("island-ai-input-endpoint").is_some() && rt.find("island-ai-input-key").is_some());
    rt.update(|g, _| {
        assert!(!g.island_studio.submit_ai_draft(UiLocale::ZhCn));
        g.island_studio.ai_draft.endpoint_url = rune::TextEdit::new("https://relay.example.com");
        assert!(!g.island_studio.submit_ai_draft(UiLocale::ZhCn));
        g.island_studio.ai_draft.api_key = rune::TextEdit::new("sk-relay-key");
        assert!(g.island_studio.submit_ai_draft(UiLocale::ZhCn));
    });
    rt.frame(0.016);
    click(&mut rt, "island-action-settings");

    // All edits stay staged in draft until Save is clicked, keeping live preview updated immediately.
    assert!(rt.state.island_studio.is_dirty());
    assert!(
        actions
            .lock()
            .unwrap()
            .iter()
            .all(|a| !matches!(a, GalleryIslandAction::Update(_))),
        "draft edits must not commit to desktop NanoIsland before clicking Save"
    );
    click(&mut rt, "gallery-island-save");
    assert!(!rt.state.island_studio.is_dirty());

    let captured = actions.lock().unwrap();
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::Update(s) if s.media_source_mode == 2 && s.media_lyric_font_size == 14 && s.health_water_goal_ml == 2500 && s.health_water_cup_ml == 350 && s.health_sedentary_mins == 60 && s.health_eye_care_mins == 30 && s.im_show_preview && !s.im_enable_wechat && s.wireless_low_battery_threshold == 30 && !s.mail_otp_enabled && s.mail_otp_auto_hide_secs == 300)));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertMailAccount { config, .. } if config.email == "alice@outlook.com")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::SyncMailNow)));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::DeleteMailAccount(id) if id == "mail:demo@qq.com")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::OpenExternalUrl(url) if url == "https://myaccount.google.com/apppasswords")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertCalendarAccount { username, .. } if username == "bob@feishu.cn")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertAiAccount { provider: shell_island_core::AiProviderKind::Claude, endpoint_url, api_key, .. } if endpoint_url.is_empty() && api_key.is_empty())));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertAiAccount { provider: shell_island_core::AiProviderKind::GlmCodingPlan, endpoint_url, api_key, .. } if endpoint_url.is_empty() && api_key == "sk-test-key")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertAiAccount { provider: shell_island_core::AiProviderKind::RelayCustom, endpoint_url, api_key, .. } if endpoint_url == "https://relay.example.com" && api_key == "sk-relay-key")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::OpenIslandSettings)));

    // Render overview and representative config panels cleanly across Light, Dark, and Reduce Transparency.
    for (dark, reduced) in [(false, false), (true, false), (true, true)] {
        for target in [
            None,
            Some(IslandCatalogCategory::Media),
            Some(IslandCatalogCategory::Mail),
            Some(IslandCatalogCategory::Health),
            Some(IslandCatalogCategory::Messages),
            Some(IslandCatalogCategory::AiQuota),
        ] {
            let mut g = Gallery { locale: UiLocale::ZhCn, dark, reduced, ..Default::default() };
            g.select_island_category(target);
            let mut prt = Runtime::new(g, gallery_window::view, gallery_window::SIZE, Env::new(dark, 1.0));
            prt.frame(0.0);
            if let Some(cat) = target {
                assert!(prt.find(&format!("gallery-island-config-pane-{}", cat.key_slug())).is_some());
            } else {
                assert!(prt.find("gallery-island-overview-pane").is_some());
                assert!(prt.find("island-overview-list-form").is_some());
            }
            assert!(prt.find("island-right-live-capsule").is_some());
        }
    }
}

#[test]
fn gallery_island_interactive_preview_page_flip_reorder_and_poll_idle() {
    use shell_ui::island::{
        ISLAND_PAGE_CALENDAR, ISLAND_PAGE_MESSAGES, IslandPhase, IslandStyleMode,
    };
    use shell_ui::popover::gallery_island::{GalleryIslandAction, GalleryIslandState};

    let actions = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&actions);
    let mut state = Gallery {
        locale: UiLocale::ZhCn,
        dark: true,
        island_studio: GalleryIslandState {
            on_action: Some(Arc::new(move |act| log.lock().unwrap().push(act))),
            ..Default::default()
        },
        ..Default::default()
    };
    state.select_island();
    let mut rt = Runtime::new(state, gallery_window::view, gallery_window::SIZE, Env::new(true, 1.0));
    rt.frame(0.0);

    // Real interactive NanoIsland stage: no bottom full-cards section, top-right material switcher,
    // scrollable preview container, sidebar icons, and Cancel/Save buttons.
    assert!(rt.find("island-full-cards-section").is_none());
    assert!(rt.find("island-preview-material-segment").is_some());
    assert!(rt.find("gallery-island-preview-scroll").is_some());
    assert!(rt.find("gallery-island-cancel").is_some() && rt.find("gallery-island-save").is_some());
    assert!(rt.find("gallery-island-cat-media-icon").is_some());

    // Clicking the real IM side-wing capsule expands the live NanoIsland directly onto IM Messages.
    assert_eq!(rt.state.island_studio.live_island.phase, IslandPhase::Compact);
    assert!(rt.find("island-im-side-wing").is_some());
    click(&mut rt, "island-im-side-wing");
    assert_eq!(rt.state.island_studio.live_island.phase, IslandPhase::Expanded);
    assert_eq!(rt.state.island_studio.active_preview_page_id(), ISLAND_PAGE_MESSAGES);

    let mut t = 0.05;
    let step_poll = |rt: &mut Runtime<Gallery>, t: &mut f64, n: usize| {
        for _ in 0..n {
            *t += 1.0 / 60.0;
            let now = *t;
            rt.update(move |s, tx| {
                let _ = gallery_window::gallery_poll(s, now, tx);
            });
        }
        rt.frame(*t);
    };
    // Step expand animation to completion while pointer stays on the island, then collapse via real button.
    step_poll(&mut rt, &mut t, 45);
    assert_eq!(rt.state.island_studio.live_island.phase, IslandPhase::Expanded);
    click(&mut rt, "island-action-collapse");
    assert_eq!(rt.state.island_studio.live_island.phase, IslandPhase::Compact);

    // Top-right material switcher updates draft + live preview immediately without committing yet.
    click(&mut rt, "island-preview-material-segment-segment-0");
    assert_eq!(rt.state.island_studio.settings.style_mode, 0);
    assert_eq!(rt.state.island_studio.live_island.config.style_mode, IslandStyleMode::LiquidGlass);
    assert!(actions.lock().unwrap().is_empty());

    // Clicking the real compact capsule expands it again, and clicking Detach triggers liquid bridge.
    step_poll(&mut rt, &mut t, 45);
    click(&mut rt, "island-primary-shell");
    assert_eq!(rt.state.island_studio.live_island.phase, IslandPhase::Expanded);
    step_poll(&mut rt, &mut t, 45);
    click(&mut rt, "island-action-detach");
    assert!(matches!(
        rt.state.island_studio.live_island.phase,
        IslandPhase::BridgingMerge | IslandPhase::DraggingDetach
    ));
    for _ in 0..90 {
        t += 1.0 / 60.0;
        let now = t;
        rt.update(move |s, tx| {
            let _ = gallery_window::gallery_poll(s, now, tx);
        });
        if rt.state.island_studio.preview_detached.is_some() { break; }
    }
    assert!(rt.state.island_studio.preview_detached.is_some());
    rt.frame(t);
    click(&mut rt, "island-preview-detached-recall");
    assert!(rt.state.island_studio.preview_detached.is_none());
    assert_eq!(rt.state.island_studio.live_island.phase, IslandPhase::BridgingMerge);

    // Overview reorder updates draft; Cancel discards; re-applying + Save commits Update.
    click(&mut rt, "island-overview-up-calendar");
    assert_eq!(rt.state.island_studio.settings.page_order[0], ISLAND_PAGE_CALENDAR);
    assert!(actions.lock().unwrap().is_empty());
    click(&mut rt, "gallery-island-cancel");
    assert_ne!(rt.state.island_studio.settings.page_order[0], ISLAND_PAGE_CALENDAR);
    assert!(actions.lock().unwrap().is_empty());

    click(&mut rt, "island-overview-up-calendar");
    click(&mut rt, "gallery-island-save");
    assert!(actions.lock().unwrap().iter().any(|a| matches!(a, GalleryIslandAction::Update(s) if s.page_order[0] == ISLAND_PAGE_CALENDAR)));

    // Leaving NanoIsland stops gallery_poll immediately (strict 0-FPS idle).
    let mut tx = rune::Tx::default();
    rt.state.select(false, None);
    assert!(!gallery_window::gallery_poll(&mut rt.state, t + 0.15, &mut tx));
}
