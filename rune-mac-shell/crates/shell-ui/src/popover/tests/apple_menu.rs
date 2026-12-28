#![allow(unused_imports)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use rune::{Env, Key, KeyEvent, Runtime};

use std::sync::Arc;

use rune::{Color, Cx, TextEdit, el, icon};

use crate::i18n::UiLocale;

use super::super::icons::DND_MOON_ICON;
use super::super::*;

#[test]
fn apple_menu_covers_all_win_x_entries_and_submenus_bilingually() {
    use crate::i18n::build_apple_menu_items_with_search_hotkey;
    use crate::state::ShellAction;

    let zh = build_apple_menu_items_with_search_hotkey(UiLocale::ZhCn, true, "Alt+Space");
    let en = build_apple_menu_items_with_search_hotkey(UiLocale::EnUs, false, "Win+S");
    assert_eq!(zh.len(), en.len());
    assert_eq!(zh[0].effective_id(false), Some("apple:about"));
    assert_eq!(zh[0].effective_id(true), Some("apple:system_info"));

    for id in [
        "apple:settings",
        "apple:taskmgr",
        "apple:explorer",
        "apple:terminal",
        "apple:terminal_admin",
        "apple:sub:system_tools",
        "apple:search",
        "apple:run",
        "apple:desktop",
        "apple:autohide",
        "apple:lock",
        "apple:sub:power",
        "apple:quit",
    ] {
        assert!(
            zh.iter().any(|it| it.effective_id(false) == Some(id)),
            "missing top-level zh item {id}"
        );
        assert!(
            en.iter().any(|it| it.effective_id(false) == Some(id)),
            "missing top-level en item {id}"
        );
    }

    let search_item = zh
        .iter()
        .find(|it| it.effective_id(false) == Some("apple:search"))
        .expect("apple:search");
    assert_eq!(search_item.effective_id(true), Some("apple:win_search"));

    let tools_sub = zh
        .iter()
        .find_map(|it| match it {
            PopoverMenuItem::Submenu { id, items, .. } if id == "apple:sub:system_tools" => {
                Some(items)
            }
            _ => None,
        })
        .expect("apple:sub:system_tools");
    for id in [
        "apple:installed_apps",
        "apple:power_options",
        "apple:system_about",
        "apple:network_connections",
        "apple:device_manager",
        "apple:disk_management",
        "apple:event_viewer",
        "apple:computer_management",
    ] {
        assert!(
            tools_sub.iter().any(|it| it.effective_id(false) == Some(id)),
            "missing system tools submenu item {id}"
        );
    }

    let power_sub = en
        .iter()
        .find_map(|it| match it {
            PopoverMenuItem::Submenu { id, items, .. } if id == "apple:sub:power" => Some(items),
            _ => None,
        })
        .expect("apple:sub:power");
    for id in ["apple:sleep", "apple:restart", "apple:shutdown", "apple:sign_out"] {
        assert!(
            power_sub.iter().any(|it| it.effective_id(false) == Some(id)),
            "missing power submenu item {id}"
        );
    }

    assert_eq!(
        ShellAction::from_menu_action_id("apple:sign_out", false),
        Some(ShellAction::SignOut { skip_confirm: false })
    );
    assert_eq!(
        ShellAction::from_menu_action_id("apple:sign_out", true),
        Some(ShellAction::SignOut { skip_confirm: true })
    );
    assert_eq!(
        ShellAction::from_menu_action_id("apple:restart", false),
        Some(ShellAction::Restart { skip_confirm: false })
    );
    assert_eq!(
        ShellAction::from_menu_action_id("apple:shutdown", true),
        Some(ShellAction::ShutDown { skip_confirm: true })
    );
}

#[test]
fn cascading_submenu_layout_hit_test_hover_flash_and_layered_escape() {
    let items = crate::i18n::build_apple_menu_items(UiLocale::ZhCn, true);
    let tools_idx = items
        .iter()
        .position(|it| matches!(it, PopoverMenuItem::Submenu { id, .. } if id == "apple:sub:system_tools"))
        .expect("tools submenu index");

    let fired = Arc::new(Mutex::new(Vec::<String>::new()));
    let fired_cb = Arc::clone(&fired);
    let sub_events = Arc::new(Mutex::new(Vec::<Option<usize>>::new()));
    let sub_cb = Arc::clone(&sub_events);

    let mut st = PopoverState::new(
        PopoverContent::Menu { title: None, items },
        PopoverCallbacks::from_action(move |action| {
            if let PopoverAction::MenuAction(id) = action {
                fired_cb.lock().unwrap().push(id);
            }
        }),
    );
    st.set_shadow_margin_dip(20.0);
    st.set_on_submenu_changed(Some(Arc::new(move |idx| {
        sub_cb.lock().unwrap().push(idx);
    })));
    st.snap_open_settled();

    let base_layout = st.active_menu_layout_dip().expect("base layout");
    assert!(base_layout.submenu_rect.is_none());

    // Hovering onto submenu trigger row opens cascading submenu cleanly.
    let sub_hit = super::super::hit_test_menu_with_submenu_at(
        &st.content,
        None,
        MenuSubmenuSide::Right,
        base_layout.parent_rect[2] * 0.5,
        base_layout.trigger_row_y + 12.0,
        false,
    );
    // Compute exact trigger row y by opening once and checking hit-test row rect.
    st.open_submenu(tools_idx);
    let expanded = st.active_menu_layout_dip().expect("expanded layout");
    let sr = expanded.submenu_rect.expect("submenu_rect");
    let br = expanded.bridge_rect.expect("bridge_rect");
    assert!((sr[0] - (expanded.parent_rect[2] + POPOVER_SUBMENU_GAP_DIP)).abs() < 0.01);
    assert!((br[2] - POPOVER_SUBMENU_GAP_DIP).abs() < 0.01);
    assert_eq!(sub_events.lock().unwrap().as_slice(), &[Some(tools_idx)]);

    // Transparent air directly above submenu card must NOT count as inside card!
    let margin = 20.0;
    assert!(!st.is_point_in_card_dip(margin + sr[0] + 20.0, margin + 4.0));
    // Inside parent, bridge, and submenu cards MUST count as inside card.
    assert!(st.is_point_in_card_dip(margin + sr[0] + 20.0, margin + sr[1] + 20.0));
    assert!(st.is_point_in_card_dip(margin + br[0] + 2.0, margin + expanded.trigger_row_y + 10.0));

    // Clicking parent submenu trigger row MUST keep menu open without triggering flash!
    let parent_trig_hit = st
        .hit_test_menu_item_at(
            margin + expanded.parent_rect[0] + 40.0,
            margin + expanded.trigger_row_y + 10.0,
        )
        .expect("parent trigger hit");
    assert!(parent_trig_hit.is_submenu);
    assert!(!st.execute_menu_hit_with_flash(&parent_trig_hit));
    assert!(st.active_confirm_flash().is_none());

    // Dragging into submenu card highlights child item and leaves open_submenu_index intact.
    let child_hit = st
        .set_drag_hover_point(Some((margin + sr[0] + 40.0, margin + sr[1] + 15.0)))
        .expect("submenu first child");
    assert_eq!(child_hit.id, "apple:installed_apps");
    assert_eq!(child_hit.submenu_parent_index, Some(tools_idx));
    assert_eq!(st.hovered_menu_index, None);
    assert_eq!(st.hovered_submenu_item_index, Some(0));
    assert_eq!(st.open_submenu_index, Some(tools_idx));

    // Left-flips place submenu at x = 0 and shift parent to x = sr[2] + gap.
    st.set_submenu_side(MenuSubmenuSide::Left);
    let left_layout = st.active_menu_layout_dip().expect("left layout");
    let left_sr = left_layout.submenu_rect.expect("left sr");
    assert_eq!(left_sr[0], 0.0);
    assert!((left_layout.parent_rect[0] - (left_sr[2] + POPOVER_SUBMENU_GAP_DIP)).abs() < 0.01);

    // Layered Escape: first Escape collapses ONLY the submenu; second returns false.
    assert!(st.handle_escape_key(None));
    assert_eq!(st.open_submenu_index, None);
    assert_eq!(sub_events.lock().unwrap().as_slice(), &[Some(tools_idx), None]);
    assert!(!st.handle_escape_key(None));

    // Executing child item triggers 2-pulse confirmation flash and invokes action callback cleanly.
    st.set_submenu_side(MenuSubmenuSide::Right);
    assert!(st.execute_menu_hit_with_flash(&child_hit));
    assert!(st.advance_confirm_flash(1.0));
    assert!(!st.advance_confirm_flash(1.3));
    assert_eq!(fired.lock().unwrap().as_slice(), &["apple:installed_apps"]);
    let _ = sub_hit;
}

#[test]
fn preallocated_submenu_canvas_keeps_parent_origin_and_renders_full_submenu_without_resize() {
    let items = crate::i18n::build_apple_menu_items(UiLocale::ZhCn, true);
    let tools_idx = items
        .iter()
        .position(|it| it.effective_id(false) == Some("apple:sub:system_tools"))
        .expect("system tools submenu index");
    let power_idx = items
        .iter()
        .position(|it| it.effective_id(false) == Some("apple:sub:power"))
        .expect("power submenu index");
    let content = PopoverContent::Menu { title: None, items };
    let margin = POPOVER_SHADOW_MARGIN_DIP;

    // 1. Both Right and Left modes keep `total_size` and `parent_rect` invariant across
    //    collapsed -> System Tools -> Power -> collapsed, while blank reserved space is non-card.
    for side in [MenuSubmenuSide::Right, MenuSubmenuSide::Left] {
        let mut st = PopoverState::new(content.clone(), PopoverCallbacks::default());
        st.set_shadow_margin_dip(margin);
        st.set_submenu_side(side);
        st.snap_open_settled();

        let base = st.active_menu_layout_dip().expect("base layout");
        assert!(base.has_reserved_submenu_space());
        assert!(base.submenu_rect.is_none());

        // Reserved blank area must NOT be treated as inside the visible card when collapsed.
        let blank_x_dip = match side {
            MenuSubmenuSide::Right => margin + base.parent_rect[2] + POPOVER_SUBMENU_GAP_DIP + 30.0,
            MenuSubmenuSide::Left => margin + 20.0,
        };
        assert!(!st.is_point_in_card_dip(blank_x_dip, margin + 40.0));
        assert!(st.hit_test_menu_item_at(blank_x_dip, margin + 40.0).is_none());

        // Inside parent card MUST still hit-test cleanly in both Right and Left modes.
        let parent_mid_x = margin + base.parent_rect[0] + base.parent_rect[2] * 0.5;
        assert!(st.is_point_in_card_dip(parent_mid_x, margin + 20.0));
        assert!(st.hit_test_menu_item_at(parent_mid_x, margin + 20.0).is_some());

        for sub_idx in [tools_idx, power_idx] {
            st.open_submenu(sub_idx);
            let exp = st.active_menu_layout_dip().expect("expanded layout");
            assert_eq!(exp.total_size, base.total_size);
            assert_eq!(exp.parent_rect, base.parent_rect);
            let sr = exp.submenu_rect.expect("submenu rect");
            if side == MenuSubmenuSide::Left {
                assert!(
                    (sr[0] + sr[2] + POPOVER_SUBMENU_GAP_DIP - exp.parent_rect[0]).abs() < 0.01,
                    "left submenu right edge must sit exactly one gap left of parent card"
                );
            } else {
                assert!(
                    (sr[0] - (exp.parent_rect[2] + POPOVER_SUBMENU_GAP_DIP)).abs() < 0.01
                );
            }
        }
        st.close_submenu();
        assert_eq!(st.active_menu_layout_dip().unwrap().total_size, base.total_size);
        assert_eq!(st.active_menu_layout_dip().unwrap().parent_rect, base.parent_rect);
    }

    // 2. Live Rune Runtime keeps its initial window size fixed (zero viewport resize!) while
    //    hovering "系统工具" expands the submenu completely inside the existing viewport.
    let mut st = PopoverState::new(content, PopoverCallbacks::default());
    st.set_shadow_margin_dip(margin);
    st.set_submenu_side(MenuSubmenuSide::Right);
    st.snap_open_settled();
    let initial_win_sz = st.window_size_dip();
    let mut rt = Runtime::new(st, popover_view, initial_win_sz, Env::new(true, 1.5));
    rt.frame(0.0);

    let parent_before = rt.presented("popover-card-0").expect("parent card").0;
    assert!(rt.find("popover-subitem-apple:installed_apps").is_none());

    let (tx, ty) = rt
        .find("popover-item-apple:sub:system_tools")
        .expect("system tools trigger row");
    rt.pointer_move(tx, ty);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.open_submenu_index, Some(tools_idx));
    let parent_after = rt.presented("popover-card-0").expect("parent card after").0;
    assert_eq!(parent_before, parent_after, "parent card must stay pinned in place");

    for sub_key in [
        "popover-subitem-apple:installed_apps",
        "popover-subitem-apple:power_options",
        "popover-subitem-apple:computer_management",
    ] {
        let rect = rt
            .presented(sub_key)
            .unwrap_or_else(|| panic!("missing submenu item {sub_key}"))
            .0;
        assert!(
            rect[0] + rect[2] <= initial_win_sz.0 - margin + 0.5,
            "{sub_key} rect {rect:?} must fit completely inside pre-allocated viewport {initial_win_sz:?}"
        );
    }
}

#[test]
fn tall_submenu_reserves_vertical_headroom_and_plain_menu_reserves_zero_extra_space() {
    let tall_sub_items: Vec<PopoverMenuItem> = (0..12)
        .map(|i| PopoverMenuItem::action(format!("sub:{i}"), format!("Item {i}")))
        .collect();
    let short_parent = PopoverContent::Menu {
        title: None,
        items: vec![
            PopoverMenuItem::action("a", "Top"),
            PopoverMenuItem::submenu("sub", "More", tall_sub_items),
        ],
    };
    let collapsed =
        compute_menu_submenu_layout_dip(&short_parent, None, MenuSubmenuSide::Right).unwrap();
    let expanded =
        compute_menu_submenu_layout_dip(&short_parent, Some(1), MenuSubmenuSide::Right).unwrap();
    assert_eq!(collapsed.total_size, expanded.total_size);
    assert!(collapsed.total_size.1 > collapsed.parent_rect[3]);

    let mut tall_st = PopoverState::new(short_parent, PopoverCallbacks::default());
    tall_st.set_shadow_margin_dip(POPOVER_SHADOW_MARGIN_DIP);
    tall_st.snap_open_settled();
    // Blank vertical headroom below the short parent card is NOT inside the card while collapsed.
    assert!(!tall_st.is_point_in_card_dip(
        POPOVER_SHADOW_MARGIN_DIP + 20.0,
        POPOVER_SHADOW_MARGIN_DIP + collapsed.parent_rect[3] + 24.0,
    ));

    // Plain menu without enabled non-empty submenus wastes zero extra space.
    let plain = PopoverContent::Menu {
        title: None,
        items: vec![
            PopoverMenuItem::action("copy", "Copy"),
            PopoverMenuItem::submenu("empty", "Empty", Vec::new()),
            PopoverMenuItem::submenu(
                "disabled",
                "Disabled",
                vec![PopoverMenuItem::action("x", "X")],
            )
            .enabled(false),
        ],
    };
    let plain_layout =
        compute_menu_submenu_layout_dip(&plain, None, MenuSubmenuSide::Left).unwrap();
    assert!(!plain_layout.has_reserved_submenu_space());
    assert_eq!(plain_layout.parent_rect[0], 0.0);
    assert_eq!(plain_layout.total_size, compute_popover_size_dip(&plain));
}
