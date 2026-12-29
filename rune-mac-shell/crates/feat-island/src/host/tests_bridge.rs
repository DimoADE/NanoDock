//! Unit tests for NanoIsland Liquid Bridge hysteresis, full-card detached windows,
//! EdgeNotch flush detection, hot-sync 14-page preferences, and network proxy summary.

use std::sync::atomic::Ordering;

use nano_config::{DetachedIslandSlot, NanoIslandPreferences, is_builtin_island_page_id};
use nano_i18n::UiLocale;
use shell_compositor::RectPx;
use shell_island_core::{DailyAction, IslandAction};
use shell_win32::{DisplayDescriptor, MonitorMetrics, MonitorTopology};

use crate::ui::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_SHADOW_PAD_DIP, ISLAND_DETACHED_W_DIP,
    ISLAND_MAIN_CANVAS_PAD_DIP, IslandDragPhase, IslandPhase, IslandStyleMode, NanoIslandState,
    nano_island_view,
};

use super::bridge::{BridgeSession, rect_px_origin_and_center_dip};
use super::config::{prefs_to_ui_config, prefs_to_v2_config};
use super::controller::NanoIslandController;
use super::detached_full_card::build_initial_detached_state;
use super::detached_pool::{
    DetachedPoolContext, card_rect_to_window_rect_px, clamp_detached_slots_for_topology,
    full_card_detached_size_px, slot_rect_px,
};
use super::media_bridge::format_volume_hud_payload;
use super::placement::{
    EDGE_NOTCH_MIN_PAD_DIP, IslandFrameSnapshot, build_frame_hit_and_backdrop_regions,
    compute_surface_pad_dip,
};
use super::tests::build_test_host;

#[test]
fn bridge_hysteresis_vram_contraction_and_cross_monitor_safety() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    let prefs = NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    };
    ctrl.set_test_prefs(prefs);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);

    let (fixed_rect, _, _) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);
    ctrl.reposition_main_window(host.as_ref(), true);
    let main_capsule = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule screen rect");
    let center_x = (main_capsule.left + main_capsule.right) / 2;
    let det_size = (ISLAND_DETACHED_W_DIP as i32, ISLAND_DETACHED_H_DIP as i32);
    let half_h = det_size.1 / 2;

    let far = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 120 + half_h),
        det_size,
        host.as_ref(),
    );
    assert!(!far.bridging);
    assert!(far.same_monitor);
    assert!(far.gap_dip > 80.0);
    assert_eq!(far.canvas_rect_px, fixed_rect);

    let near = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 40 + half_h),
        det_size,
        host.as_ref(),
    );
    assert!(near.bridging);
    assert!(near.gap_dip <= 64.0);
    assert!(near.canvas_rect_px.height() > main_capsule.height());
    assert!(ctrl.bridge_session().is_some_and(|s| s.bridging));

    let hyst = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 72 + half_h),
        det_size,
        host.as_ref(),
    );
    assert!(
        hyst.bridging,
        "bridge must remain active in 64..=80 DIP hysteresis band"
    );
    assert!(hyst.gap_dip > 64.0 && hyst.gap_dip <= 80.0);

    let released = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 96 + half_h),
        det_size,
        host.as_ref(),
    );
    assert!(!released.bridging);
    assert_eq!(released.canvas_rect_px, fixed_rect);
    assert_eq!(ctrl.last_window_rect_px(), Some(fixed_rect));

    let other_mon = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (-400, 60),
        det_size,
        host.as_ref(),
    );
    assert!(!other_mon.same_monitor);
    assert!(!other_mon.bridging);
    assert_eq!(other_mon.canvas_rect_px, fixed_rect);

    let _ = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 30 + half_h),
        det_size,
        host.as_ref(),
    );
    assert!(ctrl.finish_detached_drag("focus_pomodoro", host.as_ref()));
    assert!(ctrl.bridge_session().is_none());
}

#[test]
fn rect_px_origin_and_center_dip_converts_high_dpi_without_mixing_units() {
    assert_eq!(
        rect_px_origin_and_center_dip(RectPx::new(400, 100, 600, 200), 1.0),
        (400, 100, 500, 150)
    );
    assert_eq!(
        rect_px_origin_and_center_dip(RectPx::new(800, 200, 1160, 344), 2.0),
        (400, 100, 490, 136)
    );
    assert_eq!(
        rect_px_origin_and_center_dip(RectPx::new(300, 150, 570, 258), 1.5),
        (200, 100, 290, 136)
    );
}

#[test]
fn recall_all_detached_filters_builtin_pages_out_of_mounted_plugins() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    let mut prefs = NanoIslandPreferences {
        enabled: true,
        mounted_plugins: vec!["weather_air".to_owned()],
        ..Default::default()
    };
    prefs.detached_plugins = vec![
        DetachedIslandSlot {
            widget_id: "__media__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 100,
            y_dip: 100,
            scale_percent: 100,
            pinned: false,
        },
        DetachedIslandSlot {
            widget_id: "__shelf_clip__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 200,
            y_dip: 100,
            scale_percent: 100,
            pinned: false,
        },
        DetachedIslandSlot {
            widget_id: "network".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 300,
            y_dip: 100,
            scale_percent: 100,
            pinned: false,
        },
        DetachedIslandSlot {
            widget_id: "focus_pomodoro".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 400,
            y_dip: 100,
            scale_percent: 100,
            pinned: true,
        },
    ];
    ctrl.set_test_prefs(prefs);
    ctrl.recall_all_detached(host.as_ref());

    assert!(ctrl.prefs.detached_plugins.is_empty());
    assert!(ctrl.prefs.mounted_plugins.iter().any(|id| id == "weather_air"));
    assert!(
        ctrl.prefs
            .mounted_plugins
            .iter()
            .any(|id| id == "focus_pomodoro")
    );
    assert!(
        !ctrl
            .prefs
            .mounted_plugins
            .iter()
            .any(|id| is_builtin_island_page_id(id)),
        "builtin pages must never pollute mounted_plugins: {:?}",
        ctrl.prefs.mounted_plugins
    );
}

#[test]
fn abort_active_bridge_and_drag_clears_sessions_and_restores_compact_phase() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(host.as_ref(), true);
    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule screen rect");
    let cx = (main_cap.left + main_cap.right) / 2;

    let det_size = (ISLAND_DETACHED_W_DIP as i32, ISLAND_DETACHED_H_DIP as i32);
    let outcome = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (cx, main_cap.bottom + 30 + det_size.1 / 2),
        det_size,
        host.as_ref(),
    );
    assert!(outcome.bridging);
    assert!(ctrl.bridge_session().is_some());

    ctrl.handle_drag_main_island_phase(IslandDragPhase::Down, (cx, 24), host.as_ref());
    assert!(ctrl.main_drag_active());

    ctrl.abort_active_bridge_and_drag(host.as_ref());
    assert!(ctrl.bridge_session().is_none());
    assert!(!ctrl.main_drag_active());
    assert_eq!(ctrl.phase, IslandPhase::Compact);
}

#[test]
fn push_hud_returns_false_when_user_hidden_or_ecology_suppressed() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    let app = rune::App::new(rune::AppSpec::new(
        "test-island",
        (420.0, 240.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    ctrl.bind_handle(app.handle());
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        show_system_hud: true,
        ..Default::default()
    });
    let hud_flag = ctrl.visible_for_hud_flag();
    assert!(hud_flag.load(Ordering::Acquire));

    let hud = format_volume_hud_payload(75, false, UiLocale::ZhCn);
    assert!(ctrl.push_hud(hud.clone(), host.as_ref()).0);

    ctrl.set_test_hidden_or_suppressed(true, false);
    assert!(!hud_flag.load(Ordering::Acquire));
    assert!(!ctrl.push_hud(hud.clone(), host.as_ref()).0);

    ctrl.set_test_hidden_or_suppressed(false, true);
    assert!(!hud_flag.load(Ordering::Acquire));
    assert!(!ctrl.push_hud(hud, host.as_ref()).0);
}

#[test]
fn alert_rect_dip_is_included_in_hit_rects_and_backdrop_regions() {
    let alert = [72.0, 62.0, 276.0, 56.0];
    let snap = IslandFrameSnapshot {
        style_mode: IslandStyleMode::LiquidGlass,
        reduce_transparency: false,
        phase: IslandPhase::Compact,
        edge_notch_active: false,
        has_bridge_drag: false,
        capsule_rect_dip: [80.0, 16.0, 260.0, 40.0],
        capsule_radius_dip: 20.0,
        detached_rect_dip: None,
        alert_rect_dip: Some(alert),
        im_wing_rect_dip: Some([346.0, 16.0, 52.0, 34.0]),
        animating_bounds: false,
        can_shrink_compact: false,
        compact_size_dip: (260.0, 40.0),
        text_input_focused: false,
    };
    let (hits, regions) = build_frame_hit_and_backdrop_regions(&snap, None);
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[1], alert);
    assert_eq!(hits[2], [346.0, 16.0, 52.0, 34.0]);
    assert_eq!(regions.len(), 3);
    assert_eq!(regions[1].x, alert[0]);
    assert_eq!(regions[1].y, alert[1]);
    assert_eq!(regions[1].width, alert[2]);
    assert_eq!(regions[1].height, alert[3]);
    assert_eq!(regions[2].x, 346.0);
    assert_eq!(regions[2].width, 52.0);
}

#[test]
fn edge_notch_enforces_ear_padding_and_reports_actually_flush() {
    use shell_compositor::island_surface::IslandDockEdge;

    assert!(
        compute_surface_pad_dip(1, IslandDockEdge::TopMenubarFusion, IslandPhase::Compact)
            >= EDGE_NOTCH_MIN_PAD_DIP
    );

    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);

    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        shape_style: 1,
        dock_mode: 0,
        ..Default::default()
    });
    let (notch_rect, _, flush_top) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);
    assert!(flush_top);
    assert!(notch_rect.width() >= 220 + (ISLAND_MAIN_CANVAS_PAD_DIP as i32) * 2);

    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        shape_style: 1,
        dock_mode: 1,
        ..Default::default()
    });
    let (floating_rect, _, flush_floating) =
        ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);
    assert_eq!(floating_rect.top, 0);
    assert!(flush_floating);
}

#[test]
fn asymmetric_menubar_gap_never_shifts_physical_monitor_center() {
    use shell_compositor::island_surface::{
        IslandDockEdge, IslandHorizontalAlign, IslandPlacementInput, compute_island_window_rect_px,
        compute_symmetric_safe_width_px,
    };

    let mon = RectPx::new(0, 0, 1920, 1080);
    let asym_gap = Some([300, 1180]);
    assert_eq!(compute_symmetric_safe_width_px(mon, asym_gap), Some(440));

    let rect = compute_island_window_rect_px(&IslandPlacementInput {
        monitor_bounds_px: mon,
        work_area_px: mon,
        menubar_height_px: 28,
        menubar_safe_center_gap_px: asym_gap,
        dock_edge: None,
        dock_rect_px: None,
        surface_size_px: (532, 378),
        island_edge: IslandDockEdge::TopMenubarFusion,
        align: IslandHorizontalAlign::Center,
        scale_factor: 1.0,
        flush_to_edge: true,
    });
    assert_eq!((rect.left + rect.right) / 2, 960);
}

#[test]
fn card_rect_to_window_rect_px_adds_24_dip_shadow_margin() {
    let card = RectPx::new(
        400,
        200,
        400 + ISLAND_DETACHED_W_DIP as i32,
        200 + ISLAND_DETACHED_H_DIP as i32,
    );
    assert_eq!(ISLAND_DETACHED_SHADOW_PAD_DIP.round() as i32, 24);
    assert_eq!(card.width(), 460);
    assert_eq!(card.height(), 268);

    let win_1x = card_rect_to_window_rect_px(card, 1.0);
    assert_eq!(win_1x.width(), 508);
    assert_eq!(win_1x.height(), 316);
    assert_eq!(
        card_rect_to_window_rect_px(card, 1.5),
        RectPx::new(card.left - 36, card.top - 36, card.right + 36, card.bottom + 36)
    );
    assert_eq!(
        card_rect_to_window_rect_px(card, 2.0),
        RectPx::new(card.left - 48, card.top - 48, card.right + 48, card.bottom + 48)
    );
}

#[test]
fn on_detached_first_frame_ready_clears_awaiting_handoff_cleanly() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    let app = rune::App::new(rune::AppSpec::new(
        "test-island-handoff",
        (532.0, 378.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    ctrl.bind_handle(app.handle());
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    let (expected_fixed, _, _) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);

    ctrl.phase = IslandPhase::DraggingDetach;
    ctrl.bridge_session = Some(BridgeSession {
        widget_id: "focus_pomodoro".to_owned(),
        bridging: false,
        last_detached_rect_px: RectPx::new(730, 142, 1190, 410),
        canvas_rect_px: Some(RectPx::new(694, 0, 1226, 446)),
        animated_handoff: true,
        awaiting_detached_ready: true,
        canvas_expanded_for_bridge: true,
        pending_hide_detached: false,
    });

    ctrl.on_detached_first_frame_ready("weather_air", host.as_ref());
    assert!(
        ctrl.bridge_session()
            .is_some_and(|s| s.awaiting_detached_ready)
    );

    ctrl.on_detached_first_frame_ready("focus_pomodoro", host.as_ref());
    assert!(ctrl.bridge_session().is_none());
    assert_eq!(ctrl.phase, IslandPhase::Compact);
    assert_eq!(ctrl.last_window_rect_px(), Some(expected_fixed));
}

#[test]
fn detached_drag_measures_gap_from_main_capsule_and_updates_slot() {
    let host = build_test_host();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);
    let mut ctrl = ctrl_arc.lock().expect("test controller lock");
    let mut prefs = NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    };
    prefs.detached_plugins.push(DetachedIslandSlot {
        widget_id: "weather_air".to_owned(),
        monitor_id: "PRIMARY".to_owned(),
        x_dip: 320,
        y_dip: 280,
        scale_percent: 100,
        pinned: false,
    });
    ctrl.set_test_prefs(prefs);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(host.as_ref(), true);
    ctrl.reconcile_detached_pool(&host, &weak);

    let fixed_rect = ctrl.last_window_rect_px().expect("fixed main canvas");
    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("actual compact capsule rect");
    assert!(fixed_rect.bottom > main_cap.bottom + 100);

    let det_w = ISLAND_DETACHED_W_DIP as i32;
    let det_h = ISLAND_DETACHED_H_DIP as i32;
    let cx = (main_cap.left + main_cap.right) / 2;
    let target_top = main_cap.bottom + 110;
    let cy = target_top + det_h / 2;

    let out = ctrl.begin_or_update_detached_drag("weather_air", (cx, cy), (det_w, det_h), host.as_ref());
    assert!(!out.bridging);
    assert!((out.gap_dip - 110.0).abs() <= 1.5);

    assert!(!ctrl.finish_detached_drag("weather_air", host.as_ref()));
    let updated = ctrl
        .prefs
        .detached_plugins
        .iter()
        .find(|s| s.widget_id == "weather_air")
        .expect("detached slot persisted");
    assert_eq!(updated.x_dip, cx - det_w / 2);
    assert_eq!(updated.y_dip, target_top);
    assert_eq!(updated.scale_percent, 100);
}

#[test]
fn top_edge_exclusion_isolates_island_wake_zone_and_bridge_canvas_stays_frozen() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        dock_mode: 0,
        enable_liquid_bridge: true,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(host.as_ref(), true);

    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule rect");
    let excl = *ctrl.top_edge_exclusion_handle().read().unwrap();
    let (_hmon, ex_l, ex_r) = excl.expect("top-docked visible island must reserve top-edge exclusion");
    assert!(ex_l <= main_cap.left && ex_r >= main_cap.right);

    let det_size = (ISLAND_DETACHED_W_DIP as i32, ISLAND_DETACHED_H_DIP as i32);
    let cx = (main_cap.left + main_cap.right) / 2;
    let fixed_rect = ctrl.last_window_rect_px().expect("fixed main canvas");
    let first = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (cx, main_cap.bottom + 32 + det_size.1 / 2),
        det_size,
        host.as_ref(),
    );
    assert!(first.bridging);
    assert_eq!(
        first.canvas_rect_px, fixed_rect,
        "bridge entry must reuse fixed main canvas with zero HWND resize/teleport"
    );

    let second = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (cx + 12, main_cap.bottom + 46 + det_size.1 / 2),
        det_size,
        host.as_ref(),
    );
    assert!(second.bridging);
    assert_eq!(second.canvas_rect_px, first.canvas_rect_px);

    // Dragging far left outside fixed_canvas exits bridge cleanly instead of clipping or resizing.
    let far_left = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (fixed_rect.left - 40, main_cap.bottom + 24 + det_size.1 / 2),
        det_size,
        host.as_ref(),
    );
    assert!(!far_left.bridging);
    assert_eq!(ctrl.last_window_rect_px(), Some(fixed_rect));

    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        dock_mode: 2,
        ..Default::default()
    });
    ctrl.reposition_main_window(host.as_ref(), true);
    assert!(ctrl.top_edge_exclusion_handle().read().unwrap().is_none());
}

#[test]
fn full_card_detached_slot_clamping_and_rect_px_lock_scale_to_one() {
    assert_eq!(ISLAND_DETACHED_W_DIP, 460.0);
    assert_eq!(ISLAND_DETACHED_H_DIP, 268.0);
    assert_eq!(ISLAND_DETACHED_SHADOW_PAD_DIP, 24.0);
    assert_eq!(full_card_detached_size_px(1.0), (460, 268));
    assert_eq!(full_card_detached_size_px(1.5), (690, 402));

    let slot_legacy = DetachedIslandSlot {
        widget_id: "__mail__".to_owned(),
        monitor_id: "PRIMARY".to_owned(),
        x_dip: 300,
        y_dip: 200,
        scale_percent: 140,
        pinned: true,
    };
    let card_1x = slot_rect_px(&slot_legacy, 1.0);
    assert_eq!(card_1x, RectPx::new(300, 200, 760, 468));
    let win_1x = card_rect_to_window_rect_px(card_1x, 1.0);
    assert_eq!(win_1x, RectPx::new(276, 176, 784, 492));
    assert_eq!(slot_rect_px(&slot_legacy, 1.5).width(), 690);

    let mut prefs = NanoIslandPreferences {
        scale_percent: 140,
        detached_plugins: vec![DetachedIslandSlot {
            widget_id: "__daily__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 1850,
            y_dip: 1020,
            scale_percent: 140,
            pinned: false,
        }],
        ..Default::default()
    };
    let topo = MonitorTopology::from_descriptors(vec![DisplayDescriptor {
        hmonitor: 1,
        is_primary: true,
        metrics: MonitorMetrics::from_raw(0, 0, 1920, 1080, 96),
    }]);
    assert!(clamp_detached_slots_for_topology(&mut prefs, &topo));
    let clamped = &prefs.detached_plugins[0];
    assert!(clamped.x_dip >= 0 && clamped.x_dip <= 1920 - 460);
    assert!(clamped.y_dip >= 0 && clamped.y_dip <= 1080 - 268);
}

#[test]
fn full_card_liquid_bridge_animated_detach_and_merge_proximity() {
    let host = build_test_host();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);
    let app = rune::App::new(rune::AppSpec::new(
        "test-full-card-bridge",
        (644.0, 340.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let mut ctrl = ctrl_arc.lock().expect("test controller lock");
    ctrl.bind_handle(app.handle());
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        scale_percent: 130,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(host.as_ref(), true);

    ctrl.request_animated_detach_from_main("__mail__", &host, &weak);
    let sess = ctrl
        .bridge_session()
        .expect("animated detach bridge session active");
    assert!(sess.animated_handoff);
    assert_eq!(sess.last_detached_rect_px.width(), 460);
    assert_eq!(sess.last_detached_rect_px.height(), 268);
    let detach_canvas = sess.canvas_rect_px.expect("bridge canvas rect");
    assert!(detach_canvas.left <= sess.last_detached_rect_px.left);

    ctrl.detach_module_from_main("__mail__", [120.0, 140.0], &host, &weak);
    let slot = ctrl
        .prefs
        .detached_plugins
        .iter()
        .find(|s| s.widget_id == "__mail__")
        .expect("detached mail slot persisted");
    assert_eq!(slot.scale_percent, 100);
    assert_eq!(ctrl.detached_pool_len(), 1);

    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule rect");
    let cx = (main_cap.left + main_cap.right) / 2;
    let merge_approach = ctrl.begin_or_update_detached_drag(
        "__mail__",
        (cx, main_cap.bottom + 40 + 134),
        (460, 268),
        host.as_ref(),
    );
    assert!(merge_approach.bridging);
    assert!(merge_approach.gap_dip <= 64.0);
    assert!(ctrl.finish_detached_drag("__mail__", host.as_ref()));
    assert!(
        ctrl.bridge_session()
            .is_some_and(|s| s.animated_handoff && s.widget_id == "__mail__")
    );
    ctrl.merge_detached_module_back("__mail__", host.as_ref());
    assert!(ctrl.bridge_session().is_none());
    assert_eq!(ctrl.detached_pool_len(), 0);
    assert!(ctrl.prefs.detached_plugins.is_empty());
}

#[test]
fn detached_full_card_initial_state_hydrates_hub_and_interactive_callbacks() {
    let host = build_test_host();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);

    let (initial_state, hub) = {
        let mut ctrl = ctrl_arc.lock().expect("test controller lock");
        let prefs = NanoIslandPreferences {
            enabled: true,
            enable_shelf_clip: true,
            enable_daily: true,
            show_media_lyrics: true,
            show_network_speed: true,
            ..Default::default()
        };
        ctrl.set_test_prefs(prefs.clone());
        let hub = ctrl.module_hub();
        hub.sync_preferences(&prefs);
        let _ = hub.add_dropped_files(vec!["C:\\Temp\\full_card.txt".to_owned()]);
        let hub_snap = hub.snapshot();
        let live_hwnds = ctrl.live_hwnds_handle();
        let ctx = DetachedPoolContext {
            appearance: ctrl.current_appearance(),
            is_headless: true,
            host: &host,
            controller_weak: &weak,
            module_hub: hub.as_ref(),
            last_media: None,
            last_network: None,
            live_hwnds: &live_hwnds,
        };
        let slot = DetachedIslandSlot {
            widget_id: "__daily__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 320,
            y_dip: 240,
            scale_percent: 130,
            pinned: true,
        };
        let state = build_initial_detached_state(&slot, &ctx, &hub_snap, &prefs);
        (state, hub)
    };

    assert_eq!(initial_state.size_dip(), (460.0, 268.0));
    assert_eq!(initial_state.window_size_dip(), (508.0, 316.0));
    assert_eq!(initial_state.scale_percent, 100);
    assert_eq!(initial_state.hub.shelf.files.len(), 1);
    assert!(initial_state.show_media_lyrics);
    assert!(initial_state.show_network_speed);

    assert!(initial_state.callbacks.on_merge_back.is_some());
    assert!(initial_state.callbacks.on_toggle_pin.is_some());
    assert!(initial_state.callbacks.on_drag_delta.is_some());
    assert!(initial_state.callbacks.on_drag_phase.is_some());
    assert!(initial_state.callbacks.on_widget_action.is_some());
    assert!(initial_state.callbacks.on_hub_action.is_some());
    assert!(initial_state.callbacks.on_media_prev.is_some());
    assert!(initial_state.callbacks.on_media_play_pause.is_some());
    assert!(initial_state.callbacks.on_media_next.is_some());

    let on_hub = initial_state
        .callbacks
        .on_hub_action
        .as_ref()
        .expect("on_hub_action wired");
    on_hub(IslandAction::Daily(DailyAction::LogWater(300)));
    assert_eq!(hub.snapshot().daily.health.water_drank_ml, 300);
    hub.shutdown();
}

#[test]
fn hot_sync_preferences_clears_legacy_catalog_backfills_14_pages_and_falls_back_active_tab() {
    let host = build_test_host();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);

    let mut ui_rt = rune::Runtime::new(
        NanoIslandState::default(),
        |s, _| nano_island_view(s),
        (460.0, 268.0),
        rune::Env::new(false, 1.0),
    );
    let app = rune::App::new(rune::AppSpec::new(
        "test-hot-sync-14",
        (460.0, 268.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let handle = app.handle();

    let mut ctrl = ctrl_arc.lock().expect("test controller lock");
    ctrl.bind_handle(handle);

    let mut legacy_prefs: NanoIslandPreferences = serde_json::from_str(
        r#"{
            "enabled": true,
            "enabled_catalog_cards": [
                "basic.music",
                "sched.calendar",
                "sched.todos",
                "util.shelf",
                "util.clipboard",
                "ai.quota",
                "msg.wechat",
                "ctrl.bluetooth"
            ],
            "page_order": [
                "__media__",
                "__calendar__",
                "__mail__",
                "__ai_quota__",
                "__performance__",
                "__devices__"
            ]
        }"#,
    )
    .expect("legacy preferences JSON must deserialize cleanly");
    legacy_prefs.normalize();
    assert_eq!(legacy_prefs.page_order.len(), 14);

    let _ = ctrl.sync_preferences(&legacy_prefs, &host, &weak);
    let ui_cfg = prefs_to_ui_config(&legacy_prefs);
    let v2_cfg = prefs_to_v2_config(&legacy_prefs);
    ui_rt.state.apply_config(ui_cfg);
    ui_rt.state.set_v2_config(v2_cfg);
    let pages = ui_rt.state.available_page_ids();
    assert_eq!(pages.len(), 14, "all 14 enabled built-in islands must appear");
    for expected in [
        "__health__",
        "__messages__",
        "__ai_agents__",
        "__privacy__",
        "__network__",
    ] {
        assert!(pages.iter().any(|p| p == expected), "missing {expected}");
    }

    ui_rt.state.active_tab_widget_id = Some("__health__".into());
    legacy_prefs.enable_health = false;
    ui_rt.state.set_v2_config(prefs_to_v2_config(&legacy_prefs));
    assert_ne!(
        ui_rt.state.active_tab_widget_id.as_deref(),
        Some("__health__")
    );
    assert!(ui_rt.state.active_tab_widget_id.is_some());
}

#[test]
fn build_network_proxy_summary_populates_network_name_and_geo_with_tun_and_direct() {
    use super::ecosystem_bridge::build_network_proxy_summary;
    use super::network_probe::NetworkProbeSnapshot;
    use shell_sysmon::{NetworkAdapterSummary, SystemSnapshot};

    let mut snap = SystemSnapshot::default();
    snap.network.adapters = vec![
        NetworkAdapterSummary {
            name: "vEthernet (WSL)".into(),
            is_up: true,
            is_connected: true,
            ipv4: "172.24.0.1".into(),
            ..Default::default()
        },
        NetworkAdapterSummary {
            name: "Intel(R) Wi-Fi 6E AX211".into(),
            is_up: true,
            is_connected: true,
            ipv4: "192.168.1.25".into(),
            rx_bytes_per_sec: 1024,
            ..Default::default()
        },
        NetworkAdapterSummary {
            name: "Mihomo-TUN".into(),
            is_up: true,
            is_connected: true,
            ipv4: "198.18.0.1".into(),
            ..Default::default()
        },
    ];
    let probe = NetworkProbeSnapshot {
        latency_ms: Some(38),
        public_ip: "203.0.113.42".into(),
        ip_location: "日本 · 东京".into(),
    };
    let tun_summary = build_network_proxy_summary(&snap, None, &probe);
    assert!(tun_summary.tun_active);
    assert_eq!(tun_summary.proxy_label, "Mihomo-TUN");
    assert_eq!(tun_summary.exit_region, "TUN");
    assert_eq!(tun_summary.network_name, "Intel(R) Wi-Fi 6E AX211");
    assert_eq!(tun_summary.latency_ms, Some(38));
    assert_eq!(tun_summary.public_ip, "203.0.113.42");
    assert_eq!(tun_summary.ip_location, "日本 · 东京");

    snap.network.adapters.pop();
    let direct_summary = build_network_proxy_summary(&snap, None, &probe);
    assert_eq!(direct_summary.network_name, "Intel(R) Wi-Fi 6E AX211");
    assert_eq!(direct_summary.public_ip, "203.0.113.42");
    assert_eq!(direct_summary.ip_location, "日本 · 东京");
}

#[test]
fn liquid_bridge_preserves_live_hwnd_and_zero_center_drift_across_dpi_and_oled_shift() {
    let host = build_test_host();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);
    let app = rune::App::new(rune::AppSpec::new(
        "test-bridge-zero-drift",
        (644.0, 340.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let mut ctrl = ctrl_arc.lock().expect("test controller lock");
    ctrl.bind_handle(app.handle());
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        dock_mode: 0,
        horizontal_align: 0,
        ..Default::default()
    });

    // 1. Across all fractional and integer DPI scales, Center-aligned fixed and parked canvases
    //    must share the exact same physical monitor center (`left + right == mon.left + mon.right`)
    //    so unshrinking on detached-drag start never shifts the capsule left/right by 1 px.
    let mon = RectPx::new(0, 0, 1920, 1080);
    for dpi in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        ctrl.set_test_monitor_bounds(mon, dpi);
        ctrl.compact_idle.shrunk = false;
        let (fixed_rect, _, _) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);
        ctrl.compact_idle.shrunk = true;
        let (parked_rect, _, _) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);
        ctrl.compact_idle.shrunk = false;
        assert_eq!(
            fixed_rect.left + fixed_rect.right,
            mon.left + mon.right,
            "fixed canvas center drifted at dpi={dpi}: {fixed_rect:?}"
        );
        assert_eq!(
            parked_rect.left + parked_rect.right,
            mon.left + mon.right,
            "parked canvas center drifted at dpi={dpi}: {parked_rect:?}"
        );
    }

    // 2. `request_animated_detach_from_main` must keep an already-positioned live HWND rect
    //    (e.g. OLED-shifted by +3 px) intact instead of overwriting `last_window_rect_px` with an
    //    unshifted rect and causing a horizontal jump on detach/handoff.
    ctrl.set_test_monitor_bounds(mon, 1.0);
    ctrl.reposition_main_window(host.as_ref(), true);
    let base_rect = ctrl.last_window_rect_px().expect("live main window rect");
    let oled_shifted = RectPx::new(
        base_rect.left + 3,
        base_rect.top,
        base_rect.right + 3,
        base_rect.bottom,
    );
    ctrl.last_window_rect_px = Some(oled_shifted);
    ctrl.request_animated_detach_from_main("__mail__", &host, &weak);
    let sess = ctrl.bridge_session().expect("bridge session active");
    assert!(!sess.canvas_expanded_for_bridge);
    assert_eq!(sess.canvas_rect_px, Some(oled_shifted));
    assert_eq!(ctrl.last_window_rect_px(), Some(oled_shifted));
}
