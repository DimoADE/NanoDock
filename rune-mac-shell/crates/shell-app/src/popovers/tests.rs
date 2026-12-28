use shell_compositor::{PopoverAnchor, RectPx};
use shell_ui::{MENUBAR_HEIGHT_DIP, MenuBarTriggerKind};
use shell_win32::{PopoverToggleDecision, decide_toggle_transition};

use super::controller::{
    build_popover_dismiss_target, compute_initial_popover_placement,
    compute_submenu_region_geometry, submenu_needs_window_resize,
};
use shell_win32::HOVER_SWITCH_CLICK_GRACE_MS;

use crate::layout::compute_shell_layout;

use super::*;

#[test]
fn toggle_transition_matches_active_trigger_and_switches_cleanly() {
    let apple = ActivePopoverSource::MenuBar(MenuBarTriggerKind::AppleMenu);
    let window = ActivePopoverSource::MenuBar(MenuBarTriggerKind::WindowMenu);
    let dock_edge = ActivePopoverSource::DockApp("edge".to_string());

    assert_eq!(
        decide_toggle_transition(None, &apple, None),
        PopoverToggleDecision::Open
    );
    assert_eq!(
        decide_toggle_transition(Some(&apple), &apple, None),
        PopoverToggleDecision::ToggleOff
    );
    assert_eq!(
        decide_toggle_transition(Some(&apple), &window, None),
        PopoverToggleDecision::Open
    );
    // Clicking a trigger immediately after Hover-to-Switch (including Rune's synthetic
    // pointer_move -> pointer_down on click) keeps the switched menu open instead of
    // immediately toggling it closed.
    assert_eq!(
        decide_toggle_transition(Some(&apple), &apple, Some(0)),
        PopoverToggleDecision::KeepOpenAfterHoverSwitch
    );
    assert_eq!(
        decide_toggle_transition(Some(&apple), &apple, Some(HOVER_SWITCH_CLICK_GRACE_MS)),
        PopoverToggleDecision::KeepOpenAfterHoverSwitch
    );
    assert_eq!(
        decide_toggle_transition(
            Some(&apple),
            &apple,
            Some(HOVER_SWITCH_CLICK_GRACE_MS + 1)
        ),
        PopoverToggleDecision::ToggleOff
    );
    assert_eq!(
        decide_toggle_transition(Some(&dock_edge), &dock_edge, None),
        PopoverToggleDecision::ToggleOff
    );
    assert!(dock_edge.is_dock_popover());
    assert!(ActivePopoverSource::DockRecycleBin.is_dock_popover());
    assert!(!apple.is_dock_popover());
}

#[test]
fn dismiss_target_derives_tight_trigger_rects_for_menubar_and_dock() {
    let layout = compute_shell_layout((0, 0), (1920, 1080), 1.5);
    let pop_rect = RectPx::new(100, 42, 360, 320);

    let mb_target = build_popover_dismiss_target(
        0,
        pop_rect,
        &ActivePopoverSource::MenuBar(MenuBarTriggerKind::WindowMenu),
        PopoverAnchor::BelowMenuBar {
            anchor_x_dip: 140.0,
            menubar_height_dip: MENUBAR_HEIGHT_DIP,
        },
        0,
        0,
        layout,
        1.5,
    );
    let (resolved_pop, resolved_triggers) = mb_target.resolve_physical_rects();
    assert_eq!(resolved_pop, pop_rect);
    assert_eq!(resolved_triggers.len(), 1);
    // Must NOT blanket the entire 1920px MenuBar width — strictly bounded to the trigger!
    assert!(resolved_triggers[0].width() < 200);

    let dock_target = build_popover_dismiss_target(
        0,
        RectPx::new(600, 700, 860, 940),
        &ActivePopoverSource::DockApp("terminal".to_string()),
        PopoverAnchor::AboveDock {
            anchor_x_dip: 500.0,
            dock_top_y_dip: layout.dock_top_y_dip(),
        },
        0,
        0,
        layout,
        1.5,
    );
    let (_, dock_triggers) = dock_target.resolve_physical_rects();
    assert_eq!(dock_triggers.len(), 1);
    // Centered around x = 500 * 1.5 = 750 px.
    assert!(dock_triggers[0].contains(750, 1050));
    assert!(!dock_triggers[0].contains(200, 1050));
}

#[test]
fn cursor_within_tray_icon_checks_dip_bounds_at_fractional_scale() {
    // anchor_x_dip = 1000.0, scale = 1.5, menubar at (0, 0) -> center x = 1500px, half-width = 13 DIP = 19.5px
    assert!(cursor_within_tray_icon((1500, 21), (0, 0), 1.5, 1000.0));
    assert!(cursor_within_tray_icon((1518, 0), (0, 0), 1.5, 1000.0));
    // Outside horizontally (moved to volume pill)
    assert!(!cursor_within_tray_icon((1540, 21), (0, 0), 1.5, 1000.0));
    // Outside vertically (below 28 DIP = 42px)
    assert!(!cursor_within_tray_icon((1500, 45), (0, 0), 1.5, 1000.0));
}

#[test]
fn dismiss_target_for_control_center_and_clock_uses_real_rects_across_full_bar_height() {
    use rune::{Env, Runtime};
    use shell_ui::{
        MenuBarState,
        menubar::{
            clear_menubar_trigger_rects_for_monitor, hit_test_menubar_trigger_dip_for_monitor,
            menubar_trigger_rects_dip, menubar_view, migrate_menubar_trigger_rects,
        },
    };

    // Simulate Frame 0 primary MenuBar layout with `monitor_id == 0` and a wide Chinese clock
    // string so Control Center sits well left of the old hardcoded `bar_w - 150.0` fallback.
    let mb_state = MenuBarState {
        active_app_name: "NanoDock".to_string(),
        clock_text: "2026年12月19日 周六 05:10".to_string(),
        show_controls: true,
        show_clock: true,
        ..Default::default()
    };
    let mut rt = Runtime::new(
        mb_state,
        menubar_view,
        (1280.0, MENUBAR_HEIGHT_DIP),
        Env::new(true, 1.5),
    );
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);

    let cc_rect_0 = menubar_trigger_rects_dip(MenuBarTriggerKind::ControlCenter, f32::NAN);
    let clk_rect_0 = menubar_trigger_rects_dip(MenuBarTriggerKind::Clock, f32::NAN);
    assert_eq!(cc_rect_0.len(), 1);
    assert_eq!(clk_rect_0.len(), 1);

    let fake_primary_hmon: isize = 0x7777_0001;
    clear_menubar_trigger_rects_for_monitor(fake_primary_hmon);

    // Primary monitor (`origin == (0, 0)`) must still resolve real measured rects even before
    // per-monitor migration, covering full bar height (`y = 0` top edge to `y = 28 DIP`).
    let layout = compute_shell_layout((0, 0), (1920, 1080), 1.5);
    for (kind, rect_dip) in [
        (MenuBarTriggerKind::ControlCenter, cc_rect_0[0]),
        (MenuBarTriggerKind::Clock, clk_rect_0[0]),
    ] {
        let target = build_popover_dismiss_target(
            0,
            RectPx::new(1400, 52, 1908, 600),
            &ActivePopoverSource::MenuBar(kind),
            PopoverAnchor::TopRight {
                margin_right_dip: 8.0,
                menubar_height_dip: MENUBAR_HEIGHT_DIP,
            },
            0,
            fake_primary_hmon,
            layout,
            1.5,
        );
        let (_, triggers) = target.resolve_physical_rects();
        assert_eq!(triggers.len(), 1);
        let center_x_px = ((rect_dip[0] + rect_dip[2] * 0.5) * 1.5).round() as i32;
        assert!(
            triggers[0].contains(center_x_px, 0),
            "top screen edge (y=0) on {kind:?} must stay protected inside dismiss target: {:?}",
            triggers[0]
        );
        assert!(
            triggers[0].contains(center_x_px, 20),
            "button center on {kind:?} must stay protected inside dismiss target: {:?}",
            triggers[0]
        );
    }

    // After migrating `0 -> primary_hmon`, direct per-monitor hit-test matches Control Center
    // and Clock at both top edge (`y = 0.0`) and center (`y = 14.0`).
    migrate_menubar_trigger_rects(0, fake_primary_hmon);
    let cc_cx = cc_rect_0[0][0] + cc_rect_0[0][2] * 0.5;
    let clk_cx = clk_rect_0[0][0] + clk_rect_0[0][2] * 0.5;
    assert_eq!(
        hit_test_menubar_trigger_dip_for_monitor(fake_primary_hmon, cc_cx, 0.0).map(|t| t.kind()),
        Some(MenuBarTriggerKind::ControlCenter)
    );
    assert_eq!(
        hit_test_menubar_trigger_dip_for_monitor(fake_primary_hmon, clk_cx, 0.0).map(|t| t.kind()),
        Some(MenuBarTriggerKind::Clock)
    );
    clear_menubar_trigger_rects_for_monitor(fake_primary_hmon);
}

#[test]
fn recent_outside_dismiss_guard_absorbs_only_matching_trigger_once() {
    let mut ctrl = PopoverController::new(String::new(), false);
    assert!(!ctrl.take_recent_outside_dismiss_for(MenuBarTriggerKind::ControlCenter));

    // Different trigger is NOT suppressed.
    ctrl.record_outside_menubar_dismiss(MenuBarTriggerKind::ControlCenter);
    assert!(!ctrl.take_recent_outside_dismiss_for(MenuBarTriggerKind::Clock));

    // Matching trigger IS suppressed once, then cleared so the next deliberate click opens.
    ctrl.record_outside_menubar_dismiss(MenuBarTriggerKind::Clock);
    assert!(ctrl.take_recent_outside_dismiss_for(MenuBarTriggerKind::Clock));
    assert!(!ctrl.take_recent_outside_dismiss_for(MenuBarTriggerKind::Clock));
}

#[test]
fn sync_outside_dismiss_slot_and_deferred_mist_reveal_lifecycle() {
    use std::time::Instant;

    let mut ctrl = PopoverController::new(String::new(), true);
    assert!(!ctrl.has_pending_mist_reveal());

    // Simulate hook thread recording an outside dismiss before UI-thread `close_with_state` runs.
    let sync_slot = ctrl.outside_dismiss_sync_slot();
    *sync_slot.lock().unwrap() = Some((MenuBarTriggerKind::ControlCenter, Instant::now()));
    assert!(!ctrl.take_recent_outside_dismiss_for(MenuBarTriggerKind::Clock));
    assert!(ctrl.take_recent_outside_dismiss_for(MenuBarTriggerKind::ControlCenter));
    assert!(!ctrl.take_recent_outside_dismiss_for(MenuBarTriggerKind::ControlCenter));

    // `on_frame_drawn()` clears a pending mist reveal cleanly even with no live HWND in tests.
    ctrl.set_pending_mist_reveal_for_test(true);
    assert!(ctrl.has_pending_mist_reveal());
    ctrl.on_frame_drawn();
    assert!(!ctrl.has_pending_mist_reveal());
}

#[test]
fn preallocated_submenu_right_and_left_avoid_window_resize_and_keep_blank_area_click_through() {
    use shell_compositor::{
        MonitorBoundsPx, should_dismiss_outside_click_any_rect,
    };
    use shell_ui::{
        MenuSubmenuSide, POPOVER_SHADOW_MARGIN_DIP, PopoverContent, UiLocale,
        build_apple_menu_items_with_search_hotkey, compute_menu_submenu_layout_dip,
        compute_popover_size_dip, popover_corner_radius_dip,
    };

    let items = build_apple_menu_items_with_search_hotkey(UiLocale::ZhCn, true, "Alt+Space");
    let tools_idx = items
        .iter()
        .position(|it| it.effective_id(false) == Some("apple:sub:system_tools"))
        .expect("system tools submenu");
    let power_idx = items
        .iter()
        .position(|it| it.effective_id(false) == Some("apple:sub:power"))
        .expect("power submenu");
    let content = PopoverContent::Menu { title: None, items };
    let parent_size = compute_popover_size_dip(&content);
    let radius = popover_corner_radius_dip(&content);
    let scale = 1.5_f32;

    // 1. Issue #8 environment (2026x1220 @ 150%, Apple menu top-left -> Right expansion).
    let monitor = MonitorBoundsPx::new(0, 0, 2026, 1220);
    let anchor = PopoverAnchor::BelowMenuBar {
        anchor_x_dip: 8.0,
        menubar_height_dip: MENUBAR_HEIGHT_DIP,
    };
    let init = compute_initial_popover_placement(
        anchor,
        Some(&content),
        parent_size,
        None,
        monitor,
        scale,
        POPOVER_SHADOW_MARGIN_DIP,
    );
    assert_eq!(init.submenu_side, MenuSubmenuSide::Right);
    assert!(init.outer_rect_px.width() > init.card_rect_px.width() + 200);
    assert_eq!(
        init.outer_rect_px.left + init.inner_card_client_rect_px.left,
        init.card_rect_px.left
    );

    let base_layout = compute_menu_submenu_layout_dip(&content, None, init.submenu_side).unwrap();
    let collapsed = compute_submenu_region_geometry(
        init.card_rect_px,
        &base_layout,
        radius,
        scale,
        POPOVER_SHADOW_MARGIN_DIP,
    );
    assert_eq!(collapsed.outer_rect_px, init.outer_rect_px);
    assert_eq!(collapsed.backdrop_regions.len(), 1);
    assert_eq!(collapsed.interactive_client_rects.len(), 1);
    assert_eq!(collapsed.interactive_client_rects[0], init.inner_card_client_rect_px);

    // Reserved blank area right of the parent card is click-through (outside interactive rect)
    // and outside-click dismissible while no submenu is open.
    let blank_client_x = init.inner_card_client_rect_px.right + 40;
    let blank_client_y = init.inner_card_client_rect_px.top + 80;
    assert!(!collapsed.interactive_client_rects[0].contains(blank_client_x, blank_client_y));
    let blank_screen_x = init.outer_rect_px.left + blank_client_x;
    let blank_screen_y = init.outer_rect_px.top + blank_client_y;
    let layout_150 = compute_shell_layout((0, 0), (2026, 1220), 1.5);
    let dismiss_target = build_popover_dismiss_target(
        0,
        init.card_rect_px,
        &ActivePopoverSource::MenuBar(MenuBarTriggerKind::AppleMenu),
        anchor,
        0,
        0,
        layout_150,
        scale,
    );
    let (pop_rects, trig_rects) = dismiss_target.resolve_all_physical_rects();
    assert!(should_dismiss_outside_click_any_rect(
        blank_screen_x,
        blank_screen_y,
        &pop_rects,
        &trig_rects,
    ));

    // Expanding System Tools, switching to Power, and collapsing back NEVER trigger HWND resize.
    for open_idx in [Some(tools_idx), Some(power_idx), None] {
        let lay = compute_menu_submenu_layout_dip(&content, open_idx, init.submenu_side).unwrap();
        let geom = compute_submenu_region_geometry(
            init.card_rect_px,
            &lay,
            radius,
            scale,
            POPOVER_SHADOW_MARGIN_DIP,
        );
        assert!(
            !submenu_needs_window_resize(Some(init.outer_rect_px), geom.outer_rect_px),
            "open_idx={open_idx:?} must reuse pre-allocated outer rect without HWND resize"
        );
        assert_eq!(geom.outer_rect_px, init.outer_rect_px);
        if open_idx.is_some() {
            assert_eq!(geom.backdrop_regions.len(), 2);
            assert_eq!(geom.interactive_client_rects.len(), 3);
            let sub_px = geom.submenu_screen_px.expect("submenu screen rect");
            assert!(sub_px.left > init.card_rect_px.right);
            assert!(sub_px.right <= init.outer_rect_px.right);
        } else {
            assert_eq!(geom.backdrop_regions.len(), 1);
            assert_eq!(geom.interactive_client_rects.len(), 1);
        }
    }

    // 2. Right screen edge & negative-origin secondary monitor -> Left expansion inside monitor.
    for mon in [
        MonitorBoundsPx::new(0, 0, 1920, 1080),
        MonitorBoundsPx::new(-1920, 0, 0, 1080),
    ] {
        let right_anchor = PopoverAnchor::BelowMenuBar {
            anchor_x_dip: 1180.0,
            menubar_height_dip: MENUBAR_HEIGHT_DIP,
        };
        let left_init = compute_initial_popover_placement(
            right_anchor,
            Some(&content),
            parent_size,
            None,
            mon,
            scale,
            POPOVER_SHADOW_MARGIN_DIP,
        );
        assert_eq!(left_init.submenu_side, MenuSubmenuSide::Left);
        assert!(left_init.outer_rect_px.left < left_init.card_rect_px.left);
        assert_eq!(
            left_init.outer_rect_px.left + left_init.inner_card_client_rect_px.left,
            left_init.card_rect_px.left
        );
        assert!(left_init.card_offset_dip.0 > POPOVER_SHADOW_MARGIN_DIP + 100.0);

        let left_tools_lay =
            compute_menu_submenu_layout_dip(&content, Some(tools_idx), MenuSubmenuSide::Left)
                .unwrap();
        let left_geom = compute_submenu_region_geometry(
            left_init.card_rect_px,
            &left_tools_lay,
            radius,
            scale,
            POPOVER_SHADOW_MARGIN_DIP,
        );
        assert!(!submenu_needs_window_resize(
            Some(left_init.outer_rect_px),
            left_geom.outer_rect_px,
        ));
        let sub_px = left_geom.submenu_screen_px.expect("left submenu rect");
        assert!(sub_px.right < left_init.card_rect_px.left);
        assert!(sub_px.left >= mon.left);
        assert!(left_init.card_rect_px.right <= mon.right);
    }
}

#[test]
fn tall_submenu_clamps_inside_monitor_and_plain_menu_adds_zero_slack_with_resize_fallback() {
    use shell_compositor::{MonitorBoundsPx, expand_card_rect_with_shadow_margin_px};
    use shell_ui::{
        POPOVER_SHADOW_MARGIN_DIP, PopoverContent, PopoverMenuItem,
        compute_menu_submenu_layout_dip, compute_popover_size_dip, popover_corner_radius_dip,
    };

    let monitor = MonitorBoundsPx::new(0, 0, 1920, 1080);
    let scale = 1.5_f32;

    // 1. Short parent menu with a taller 12-item submenu anchored near screen bottom:
    //    vertical headroom is pre-allocated & clamped inside monitor with zero resize on open.
    let tall_sub: Vec<PopoverMenuItem> = (0..12)
        .map(|i| PopoverMenuItem::action(format!("sub:{i}"), format!("Submenu Item {i}")))
        .collect();
    let short_parent = PopoverContent::Menu {
        title: None,
        items: vec![
            PopoverMenuItem::action("a", "Top Action"),
            PopoverMenuItem::submenu("sub", "Tall Submenu", tall_sub),
        ],
    };
    let tall_init = compute_initial_popover_placement(
        PopoverAnchor::AboveDock {
            anchor_x_dip: 200.0,
            dock_top_y_dip: 680.0,
        },
        Some(&short_parent),
        compute_popover_size_dip(&short_parent),
        None,
        monitor,
        scale,
        POPOVER_SHADOW_MARGIN_DIP,
    );
    let tall_exp =
        compute_menu_submenu_layout_dip(&short_parent, Some(1), tall_init.submenu_side).unwrap();
    let tall_geom = compute_submenu_region_geometry(
        tall_init.card_rect_px,
        &tall_exp,
        popover_corner_radius_dip(&short_parent),
        scale,
        POPOVER_SHADOW_MARGIN_DIP,
    );
    assert!(!submenu_needs_window_resize(
        Some(tall_init.outer_rect_px),
        tall_geom.outer_rect_px,
    ));
    let tall_sub_px = tall_geom.submenu_screen_px.expect("tall submenu rect");
    assert!(tall_sub_px.bottom <= monitor.bottom);
    assert!(tall_sub_px.top >= monitor.top);

    // 2. Plain menu without submenus must NOT waste any extra width or height.
    let plain = PopoverContent::Menu {
        title: None,
        items: vec![
            PopoverMenuItem::action("one", "First"),
            PopoverMenuItem::action("two", "Second"),
        ],
    };
    let plain_init = compute_initial_popover_placement(
        PopoverAnchor::BelowMenuBar {
            anchor_x_dip: 20.0,
            menubar_height_dip: MENUBAR_HEIGHT_DIP,
        },
        Some(&plain),
        compute_popover_size_dip(&plain),
        None,
        monitor,
        scale,
        POPOVER_SHADOW_MARGIN_DIP,
    );
    let (expected_outer, expected_inner) = expand_card_rect_with_shadow_margin_px(
        plain_init.card_rect_px,
        POPOVER_SHADOW_MARGIN_DIP,
        scale,
    );
    assert_eq!(plain_init.outer_rect_px, expected_outer);
    assert_eq!(plain_init.inner_card_client_rect_px, expected_inner);

    // 3. Fallback resize predicate returns true if allocated rect is absent or smaller.
    assert!(submenu_needs_window_resize(None, tall_geom.outer_rect_px));
    let narrower = RectPx::new(
        tall_geom.outer_rect_px.left,
        tall_geom.outer_rect_px.top,
        tall_geom.outer_rect_px.right - 20,
        tall_geom.outer_rect_px.bottom,
    );
    assert!(submenu_needs_window_resize(
        Some(narrower),
        tall_geom.outer_rect_px,
    ));
}
