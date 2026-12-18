use super::*;
use crate::{AppsLauncherCategory, AppsLauncherItem};
use rune::{Env, Key, KeyEvent, Runtime};
use std::sync::Arc;
use std::sync::Mutex;

fn fixture() -> AppsLauncherState {
    let mut s = AppsLauncherState::default();
    s.set_all_apps(
        (0..40)
            .map(|i| {
                AppsLauncherItem::new(
                    i.to_string(),
                    format!("App {i}"),
                    AppsLauncherCategory::Utilities,
                )
            })
            .collect(),
    );
    let tiles = s
        .all_apps
        .iter()
        .map(|app| Tile::App(app.id.clone()))
        .collect();
    s.classic = Some(ClassicState::new(7, 5, tiles, None));
    s.set_reduce_motion(true);
    s.snap_open_settled();
    s
}

#[test]
fn classic_grid_refresh_preserves_selection_and_folder_draft() {
    let mut old = fixture().classic.unwrap();
    old.tiles[35] = Tile::Folder {
        name: "Tools".into(),
        members: vec!["35".into(), "36".into()],
    };
    let mut next = ClassicState::new(4, 3, old.tiles.clone(), None);
    next.reflow(&old, 38);
    assert_eq!(next.page, 3);
    old.open_folder(35);
    old.title.replace_text("Draft");
    next.reflow(&old, 1);
    assert_eq!(next.page, 2);
    assert_eq!(next.folder, Some(35));
    assert_eq!(next.title.text, "Draft");
}

#[test]
fn classic_pages_follow_keyboard_search_and_launch_in_persisted_order() {
    let mut s = fixture();
    let launched = Arc::new(Mutex::new(Vec::new()));
    let out = Arc::clone(&launched);
    s.callbacks.on_launch_app = Some(Arc::new(move |id| out.lock().unwrap().push(id.to_string())));
    s.classic.as_mut().unwrap().tiles.swap(35, 37);
    let mut rt = Runtime::new(s, launcher_view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.key(KeyEvent::from(Key::PageDown));
    rt.frame(0.02);
    assert_eq!(rt.state.classic.as_ref().unwrap().page, 1);
    rt.key(KeyEvent::from(Key::Enter));
    rt.frame(0.02);
    assert_eq!(&*launched.lock().unwrap(), &["37"]);
    rt.state.query.replace_text("App 19");
    gestures::search(&mut rt.state);
    rt.frame(0.02);
    rt.key(KeyEvent::from(Key::Enter));
    rt.frame(0.02);
    assert_eq!(&*launched.lock().unwrap(), &["37", "19"]);
    rt.state.close();
    rt.state.reset_for_open();
    rt.state.snap_open_settled();
    let size = rt.state.window_size_dip();
    let mut rt = Runtime::new(rt.state, launcher_view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("apps-launcher-search-input").is_some());
    assert!(rt.presented("apps-tile-0").is_some());
    assert!(rt.state.classic.is_none());
}

#[test]
fn classic_drag_uses_the_same_grid_at_fractional_dpi() {
    let mut s = fixture();
    let edits = Arc::new(Mutex::new(Vec::new()));
    let out = Arc::clone(&edits);
    s.classic.as_mut().unwrap().edit = Some(Arc::new(move |edit| {
        out.lock().unwrap().push(edit);
        None
    }));
    let mut rt = Runtime::new(s, launcher_view, (1080.0, 720.0), Env::new(true, 1.5));
    rt.frame(0.0);
    let (x, y) = rt.find("classic-desktop-0").unwrap();
    let (tx, ty) = rt.find("classic-desktop-1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(tx, ty);
    rt.pointer_up(tx, ty);
    rt.frame(0.02);
    assert!(matches!(
        edits.lock().unwrap().as_slice(),
        [Edit::Merge {
            from: 0,
            onto: 1,
            ..
        }]
    ));
}

#[test]
fn classic_edit_mode_hides_delete_on_folders_and_exits_on_blank_click() {
    let mut s = fixture();
    s.classic.as_mut().unwrap().tiles[1] = Tile::Folder {
        name: "系统设置".into(),
        members: vec!["1".into(), "2".into()],
    };
    s.editing = true;
    let mut rt = Runtime::new(s, launcher_view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("classic-rm-desktop-0").is_some());
    assert!(rt.presented("classic-rm-desktop-1").is_none());
    assert!(rt.presented("apps-launcher-search-more-btn").is_some());
    assert!(rt.presented("classic-gray-backdrop-mask").is_some());

    // Clicking empty margin exits edit mode instead of dismissing Launchpad.
    rt.pointer_down(12.0, 12.0);
    rt.pointer_up(12.0, 12.0);
    rt.frame(0.02);
    assert!(!rt.state.editing);
}

#[test]
fn classic_toolbar_menu_context_menu_and_background_swipe_work() {
    let s = fixture();
    let mut rt = Runtime::new(s, launcher_view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // Click `⋮` toolbar menu button inside the search bar.
    let (bx, by) = rt.find("apps-launcher-search-more-btn").unwrap();
    rt.pointer_down(bx, by);
    rt.pointer_up(bx, by);
    rt.frame(0.02);
    assert!(rt.presented("apps-launcher-toolbar-menu").is_some());
    assert!(rt.presented("apps-tb-auto-organize").is_some());
    assert!(rt.presented("apps-tb-toggle-mode").is_some());

    // Open 7-item right-click context menu.
    rt.update(|st, _| st.open_tile_context_menu("0", 120.0, 120.0));
    rt.frame(0.02);
    assert!(rt.presented("apps-launcher-tile-context-menu").is_some());
    assert!(rt.presented("apps-launcher-ctx-open").is_some());
    assert!(rt.presented("apps-launcher-ctx-open-folder").is_some());
    assert!(rt.presented("apps-launcher-ctx-rename").is_some());
    assert!(rt.presented("apps-launcher-ctx-properties").is_some());
    assert!(rt.presented("apps-launcher-ctx-remove").is_some());
    assert!(rt.presented("apps-launcher-ctx-uninstall").is_some());

    // Drag blank margin left > 60 DIP flips from page 0 to page 1.
    rt.update(|st, _| st.dismiss_tile_context_menu());
    rt.frame(0.02);
    rt.pointer_down(200.0, 740.0);
    rt.pointer_move(80.0, 740.0);
    rt.pointer_up(80.0, 740.0);
    rt.frame(0.02);
    assert_eq!(rt.state.classic.as_ref().unwrap().page, 1);
}

#[test]
fn classic_drag_makes_way_live_and_records_drop_key() {
    let mut s = fixture();
    s.set_reduce_motion(false);
    s.classic.as_mut().unwrap().edit = Some(Arc::new(|edit| match edit {
        Edit::Move { .. } => None,
        _ => None,
    }));
    let mut rt = Runtime::new(s, launcher_view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    let (x0, y0) = rt.find("classic-desktop-0").unwrap();
    let (x1, _y1) = rt.find("classic-desktop-1").unwrap();
    let (x2, y2) = rt.find("classic-desktop-2").unwrap();

    // Drag tile 0 toward the right edge of tile 2 (outside tile 2's merge center) so tiles 1 & 2 make way.
    rt.pointer_down(x0, y0);
    rt.pointer_move(x2 + 62.0, y2);
    rt.frame(0.02);
    assert_eq!(
        rt.state.classic.as_ref().unwrap().drag.as_ref().unwrap().preview_target,
        Some(2),
        "dragging past tile 2 edge must set live make-way preview target"
    );
    assert!(
        rt.presented("classic-drop-guide-desktop").is_some(),
        "live drop-slot guide must render while dragging"
    );
    let (x1_after, _) = rt.find("classic-desktop-1").unwrap();
    assert!(
        x1_after < x1,
        "sibling tile 1 should glide left toward slot 0 while tile 0 hovers over slot 2 (before={x1}, after={x1_after})"
    );

    // Releasing records `just_dropped_key` so the unified keyed tile springs from cursor to target slot.
    rt.pointer_up(x2 + 62.0, y2);
    rt.frame(0.02);
    assert_eq!(
        rt.state.classic.as_ref().unwrap().just_dropped_key.as_deref(),
        Some("classic-desktop-0")
    );
}

#[test]
fn classic_rubber_band_scroll_momentum_and_folder_anim_settle_cleanly() {
    assert_eq!(gestures::visual_slot_index(1, 0, Some(3)), 0);
    assert_eq!(gestures::visual_slot_index(3, 0, Some(3)), 2);
    assert_eq!(gestures::visual_slot_index(4, 0, Some(3)), 4);
    assert_eq!(gestures::visual_slot_index(2, 4, Some(1)), 3);

    let damped = gestures::rubber_band(200.0, 140.0);
    assert!(damped > 0.0 && damped < 140.0);

    // Enlarged desktop & folder grids expand cleanly on 1080p screens.
    let c = ClassicState::new(7, 5, Vec::new(), None);
    let g1080 = gestures::Grid::desktop((1920.0, 1080.0), &c, false);
    assert!(g1080.w > 1700.0, "1080p desktop grid should use wide area, got {}", g1080.w);
    assert!(g1080.h > 920.0, "1080p desktop grid should use tall area, got {}", g1080.h);
    let gf = gestures::Grid::folder((1920.0, 1080.0));
    assert!(gf.w >= 600.0 && gf.h >= 480.0);

    // Folder open/close spring animates smoothly and settles with zero lingering closing folder.
    let mut s = fixture();
    s.set_reduce_motion(false);
    s.classic.as_mut().unwrap().tiles[0] = Tile::Folder {
        name: "Tools".into(),
        members: vec!["0".into(), "1".into()],
    };
    let mut tx = rune::Tx::default();
    s.classic.as_mut().unwrap().open_folder_with_motion(0, false);
    assert!(!s.classic.as_ref().unwrap().folder_anim.settled);
    let mut open_rebuilds = 0usize;
    for step in 1..=120 {
        if launcher_poll(&mut s, step as f64 * (1.0 / 60.0), &mut tx) {
            open_rebuilds += 1;
        }
        if s.classic.as_ref().unwrap().last_poll_at.is_none() {
            break;
        }
    }
    assert_eq!(open_rebuilds, 0, "folder open spring should animate via Live handles with 0 rebuilds");
    assert!(s.classic.as_ref().unwrap().folder_anim.settled);
    assert!((s.classic.as_ref().unwrap().folder_anim.pos - 1.0).abs() < 1e-3);

    let closed = s.classic.as_mut().unwrap().close_folder_with_motion(false);
    assert_eq!(closed, Some(0));
    assert_eq!(s.classic.as_ref().unwrap().closing_folder, Some(0));
    let mut close_rebuilds = 0usize;
    for step in 121..=260 {
        if launcher_poll(&mut s, step as f64 * (1.0 / 60.0), &mut tx) {
            close_rebuilds += 1;
        }
        if s.classic.as_ref().unwrap().last_poll_at.is_none() {
            break;
        }
    }
    assert_eq!(close_rebuilds, 1, "folder close should only rebuild once on unmount");
    assert!(s.classic.as_ref().unwrap().folder_anim.settled);
    assert_eq!(s.classic.as_ref().unwrap().closing_folder, None);
    assert!(s.classic.as_ref().unwrap().last_poll_at.is_none());

    // Scroll-mode momentum & overscroll bounce settle cleanly with zero idle polling.
    s.scroll_mode = true;
    {
        let c = s.classic.as_mut().unwrap();
        c.scroll_max_y = 600.0;
        c.scroll_y = -60.0;
        c.scroll_spring.pos = -60.0;
        c.scroll_spring.retarget(0.0);
        let _ = c.sync_scroll_live();
    }
    let mut scroll_rebuilds = 0usize;
    for step in 261..=400 {
        if launcher_poll(&mut s, step as f64 * (1.0 / 60.0), &mut tx) {
            scroll_rebuilds += 1;
        }
        if s.classic.as_ref().unwrap().last_poll_at.is_none() {
            break;
        }
    }
    assert_eq!(scroll_rebuilds, 0, "in-row overscroll rebound should animate via Live offset with 0 rebuilds");
    assert!(s.classic.as_ref().unwrap().scroll_spring.settled);
    assert_eq!(s.classic.as_ref().unwrap().scroll_y, 0.0);
    assert!(s.classic.as_ref().unwrap().last_poll_at.is_none());
}

#[test]
fn classic_fast_enter_and_liquid_glass_materials_cover_search_and_folders() {
    use crate::surface_material::GlobalSurfaceStyle;

    let mut s = fixture();
    s.set_reduce_motion(false);
    s.reset_for_open();
    s.arm_classic_fast_enter();
    assert!(
        s.enter_opacity.get() >= crate::motion::LAUNCHPAD_ENTER_INITIAL_OPACITY - 1e-4,
        "Frame 0 fullscreen Launchpad opacity should be immediately visible"
    );
    assert!(
        (s.enter_scale.get() - crate::motion::LAUNCHPAD_ENTER_INITIAL_SCALE).abs() < 1e-4
    );

    s.classic.as_mut().unwrap().tiles[0] = Tile::Folder {
        name: "Productivity".into(),
        members: vec!["0".into(), "1".into(), "2".into()],
    };
    s.snap_open_settled();

    for (style, dark, reduced) in [
        (GlobalSurfaceStyle::from_flags(false, true, 25), true, false),
        (GlobalSurfaceStyle::from_flags(false, false, 25), false, false),
        (GlobalSurfaceStyle::from_flags(true, true, 25), true, false),
        (GlobalSurfaceStyle::from_flags(false, true, 25), true, true),
    ] {
        let mut st = fixture();
        st.dark = dark;
        st.set_reduce_transparency(reduced);
        st.set_surface_style(style);
        st.classic.as_mut().unwrap().tiles[0] = Tile::Folder {
            name: "Productivity".into(),
            members: vec!["0".into(), "1".into(), "2".into()],
        };
        st.snap_open_settled();
        let mut rt = Runtime::new(st, launcher_view, (1280.0, 800.0), Env::new(dark, 1.0));
        rt.frame(0.0);
        assert!(rt.presented("classic-search").is_some());
        if !reduced {
            assert!(rt.presented("classic-gray-backdrop-mask").is_some());
        } else {
            assert!(rt.presented("classic-gray-backdrop-mask").is_none());
        }

        // Open folder and render expanded Liquid Glass folder panel.
        rt.update(|state, _| {
            if let Some(c) = &mut state.classic {
                c.open_folder(0);
            }
        });
        rt.frame(0.02);
        assert!(rt.presented("classic-folder-name").is_some());
    }
}

#[test]
fn classic_multipage_folder_icons_stay_centered_inside_panel_across_pages_and_dpi() {
    for (size, scale) in [((1280.0, 800.0), 1.0), ((1536.0, 864.0), 1.25), ((1280.0, 720.0), 1.5)] {
        let mut s = AppsLauncherState::default();
        s.set_all_apps(
            (0..45)
                .map(|i| {
                    AppsLauncherItem::new(
                        i.to_string(),
                        format!("Utility App {i}"),
                        AppsLauncherCategory::Utilities,
                    )
                })
                .collect(),
        );
        let tiles = vec![Tile::Folder {
            name: "实用程序与工具".into(),
            members: (0..45).map(|i| i.to_string()).collect(),
        }];
        s.classic = Some(ClassicState::new(7, 5, tiles, None));
        s.set_reduce_motion(false);
        s.snap_open_settled();

        let mut rt = Runtime::new(s, launcher_view, size, Env::new(false, scale));
        rt.frame(0.0);

        // Open folder with live animation and settle.
        rt.update(|st, _| {
            if let Some(c) = &mut st.classic {
                c.open_folder_with_motion(0, false);
            }
        });
        let mut t = 0.0;
        let mut tx = rune::Tx::default();
        for _ in 0..90 {
            t += 1.0 / 60.0;
            launcher_poll(&mut rt.state, t, &mut tx);
            rt.frame(1.0 / 60.0);
        }

        // Flip to Page 3 (index 2 of 5) and settle spring.
        rt.update(|st, _| gestures::page(st, 2));
        for _ in 0..90 {
            rt.frame(1.0 / 60.0);
        }

        let grid = gestures::Grid::folder(size);
        let (cell_w, _) = grid.cell();
        let (x0, _) = rt.find("classic-folder-18").expect("col 0 on page 3");
        let (x1, _) = rt.find("classic-folder-19").expect("col 1 on page 3");
        let (x2, _) = rt.find("classic-folder-20").expect("col 2 on page 3");

        let expected_c0 = grid.x + 0.5 * cell_w;
        let expected_c1 = grid.x + 1.5 * cell_w;
        let expected_c2 = grid.x + 2.5 * cell_w;
        assert!(
            (x0 - expected_c0).abs() < 2.0
                && (x1 - expected_c1).abs() < 2.0
                && (x2 - expected_c2).abs() < 2.0,
            "folder page 3 icons must stay strictly centered inside panel for size={size:?} scale={scale}: got=({x0:.1}, {x1:.1}, {x2:.1}) expected=({expected_c0:.1}, {expected_c1:.1}, {expected_c2:.1})"
        );
        assert!(
            (x1 - size.0 * 0.5).abs() < 2.0,
            "middle column must align with window/panel horizontal center"
        );
    }
}
