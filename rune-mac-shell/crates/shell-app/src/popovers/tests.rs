use shell_compositor::{PopoverAnchor, RectPx};
use shell_ui::{MENUBAR_HEIGHT_DIP, MenuBarTriggerKind};
use shell_win32::{PopoverToggleDecision, decide_toggle_transition};

use super::controller::build_popover_dismiss_target;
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
