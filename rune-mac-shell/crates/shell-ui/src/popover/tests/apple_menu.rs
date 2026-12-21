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
fn submenu_switches_keep_window_and_parent_fixed_without_expanding_hit_area() {
    let items = vec![
        PopoverMenuItem::submenu("small", "Small", vec![PopoverMenuItem::action("a", "A")]),
        PopoverMenuItem::submenu(
            "large",
            "Large",
            vec![PopoverMenuItem::action("b", "A much wider submenu action than usual"); 6],
        ),
    ];
    let mut st = PopoverState::new(PopoverContent::Menu { title: None, items }, Default::default());
    let margin = 36.0;
    st.set_shadow_margin_dip(margin);
    for side in [MenuSubmenuSide::Right, MenuSubmenuSide::Left] {
        st.set_submenu_side(side);
        let initial = st.active_menu_layout_dip().unwrap();
        let [px, py, pw, ph] = initial.parent_rect;
        let window = st.window_size_dip();
        for index in [0, 1, 0] {
            st.open_submenu(index);
            let layout = st.active_menu_layout_dip().unwrap();
            assert_eq!(st.window_size_dip(), window);
            assert_eq!(layout.parent_rect, initial.parent_rect);
            let [x, y, w, h] = layout.submenu_rect.unwrap();
            let gap = match side {
                MenuSubmenuSide::Right => x - (px + pw),
                MenuSubmenuSide::Left => px - (x + w),
            };
            assert_eq!(gap, POPOVER_SUBMENU_GAP_DIP);
            assert_eq!(layout.bridge_rect.unwrap()[2], gap);
            assert!(x >= 0.0 && y >= 0.0);
            assert!(x + w <= layout.total_size.0 && y + h <= layout.total_size.1);
            assert!(st.is_point_in_card_dip(margin + x + 10.0, margin + y + 10.0));
            assert!(!st.is_point_in_card_dip(margin + px + pw / 2.0, margin + py + ph + 1.0));
        }
        let [x, y, ..] = st.active_menu_layout_dip().unwrap().submenu_rect.unwrap();
        assert!(st.handle_escape_key(None));
        assert_eq!(st.active_menu_layout_dip().unwrap(), initial);
        assert!(!st.is_point_in_card_dip(margin + x + 10.0, margin + y + 10.0));
    }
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
        PopoverCallbacks {
            on_menu_action: Some(Arc::new(move |id| {
                fired_cb.lock().unwrap().push(id.to_string());
            })),
            ..Default::default()
        },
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

    // Left-opening children align their right edge to the fixed parent.
    st.set_submenu_side(MenuSubmenuSide::Left);
    let left_layout = st.active_menu_layout_dip().expect("left layout");
    let left_sr = left_layout.submenu_rect.expect("left sr");
    assert_eq!(left_layout.parent_rect[0] - (left_sr[0] + left_sr[2]), POPOVER_SUBMENU_GAP_DIP);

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
