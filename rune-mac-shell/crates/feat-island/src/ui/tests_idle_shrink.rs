//! Unit tests for T2.3: NanoIsland 30-second compact-state idle silent canvas shrink,
//! instant pre-animation unshrink, and exact screen-space capsule coordinate invariance across
//! all dock modes, horizontal alignments, shape styles, and DPI scales.

use shell_compositor::RectPx;
use shell_compositor::island_surface::{
    IslandDockEdge, IslandHorizontalAlign, IslandPlacementInput, compute_island_window_rect_px,
};
use shell_island_core::{
    ImAppKind, ImUnreadEntry, IslandAlertBanner, IslandAlertKind, IslandHubSnapshot,
};

use super::state::{
    ISLAND_COMPACT_IDLE_SHRINK_SECS, ISLAND_COMPACT_PARK_PAD_DIP, ISLAND_DETACHED_H_DIP,
    ISLAND_DETACHED_W_DIP, ISLAND_PAGE_CALENDAR, IslandAlign, IslandBridgeDragState,
    IslandDockMode, IslandHudKind, IslandNetworkActivity, IslandPhase, IslandShapeStyle,
    IslandSystemHudActivity, NanoIslandConfig, NanoIslandState, NanoIslandV2Config,
};

fn dock_mode_to_edge(mode: IslandDockMode) -> IslandDockEdge {
    match mode {
        IslandDockMode::TopMenubarFusion => IslandDockEdge::TopMenubarFusion,
        IslandDockMode::TopFloating => IslandDockEdge::TopFloating,
        IslandDockMode::LeftVertical => IslandDockEdge::LeftVertical,
        IslandDockMode::RightVertical => IslandDockEdge::RightVertical,
        IslandDockMode::BottomEdge => IslandDockEdge::BottomEdge,
    }
}

fn align_to_horiz(align: IslandAlign) -> IslandHorizontalAlign {
    match align {
        IslandAlign::Center => IslandHorizontalAlign::Center,
        IslandAlign::Left => IslandHorizontalAlign::Left,
        IslandAlign::Right => IslandHorizontalAlign::Right,
    }
}

fn screen_space_capsule_rect_dip(
    state: &NanoIslandState,
    canvas_dip: (f32, f32),
    mon_px: RectPx,
    menubar_h_px: i32,
    dpi: f32,
) -> [f32; 4] {
    let surf_w_px = ((canvas_dip.0 * dpi).ceil().max(1.0) as i32).min(mon_px.width().max(1));
    let surf_h_px = ((canvas_dip.1 * dpi).ceil().max(1.0) as i32).min(mon_px.height().max(1));
    let win_px = compute_island_window_rect_px(&IslandPlacementInput {
        monitor_bounds_px: mon_px,
        work_area_px: mon_px,
        menubar_height_px: menubar_h_px,
        menubar_safe_center_gap_px: None,
        dock_edge: None,
        dock_rect_px: None,
        surface_size_px: (surf_w_px, surf_h_px),
        island_edge: dock_mode_to_edge(state.config.dock_mode),
        align: align_to_horiz(state.config.horizontal_align),
        scale_factor: dpi,
        flush_to_edge: state.is_effective_edge_notch(),
    });
    let actual_cw = win_px.width() as f32 / dpi;
    let actual_ch = win_px.height() as f32 / dpi;
    let local = state.current_capsule_rect_dip(actual_cw, actual_ch);
    [
        win_px.left as f32 / dpi + local[0],
        win_px.top as f32 / dpi + local[1],
        local[2],
        local[3],
    ]
}

fn sample_alert() -> IslandAlertBanner {
    IslandAlertBanner {
        id: "otp-42".to_owned(),
        kind: IslandAlertKind::OtpVerification,
        title: "GitHub 验证码".to_owned(),
        body: "654321".to_owned(),
        action_label: Some("复制".to_owned()),
        action_payload: Some("654321".to_owned()),
        ttl_secs: 15,
    }
}

#[test]
fn compact_idle_shrink_activates_after_30s_and_reduces_canvas_area_dramatically() {
    assert!((ISLAND_COMPACT_IDLE_SHRINK_SECS - 30.0).abs() < 1e-4);
    assert!((ISLAND_COMPACT_PARK_PAD_DIP - 24.0).abs() < 1e-4);

    for (use_v2, dock_mode, shape_style) in [
        (false, IslandDockMode::TopMenubarFusion, IslandShapeStyle::EdgeNotch),
        (true, IslandDockMode::TopMenubarFusion, IslandShapeStyle::EdgeNotch),
        (true, IslandDockMode::TopFloating, IslandShapeStyle::Capsule),
        (true, IslandDockMode::BottomEdge, IslandShapeStyle::Capsule),
        (true, IslandDockMode::LeftVertical, IslandShapeStyle::EdgeNotch),
        (true, IslandDockMode::RightVertical, IslandShapeStyle::Capsule),
    ] {
        let mut s = NanoIslandState::new(NanoIslandConfig {
            dock_mode,
            shape_style,
            ..Default::default()
        });
        if use_v2 {
            s.set_v2_config(NanoIslandV2Config::all_enabled());
        }
        s.actually_flush = shape_style.is_edge_notch();
        s.sync_compact_width_target(true);

        assert!(s.can_shrink_compact_canvas());
        assert!(!s.compact_idle_shrunk);
        let fixed = s.fixed_canvas_size_dip();
        assert_eq!(s.effective_canvas_size_dip(), fixed);

        // 28s elapsed: still below the 30s threshold, must NOT shrink yet.
        for _ in 0..14 {
            assert!(!s.advance_compact_idle(2.0));
        }
        assert!(!s.compact_idle_shrunk);
        assert_eq!(s.effective_canvas_size_dip(), fixed);

        // Reaching 30s flips compact_idle_shrunk = true and returns true exactly once.
        assert!(s.advance_compact_idle(2.0));
        assert!(s.compact_idle_shrunk);

        // Subsequent ticks while settled remain 0-FPS no-ops (return false).
        assert!(!s.advance_compact_idle(2.0));
        assert!(!s.advance_compact_idle(60.0));

        // `fixed_canvas_size_dip()` itself is strictly untouched.
        assert_eq!(s.fixed_canvas_size_dip(), fixed);

        let parked = s.effective_canvas_size_dip();
        assert_eq!(parked, s.compact_parked_canvas_size_dip());
        let fixed_area = fixed.0 * fixed.1;
        let parked_area = parked.0 * parked.1;
        let area_ratio = parked_area / fixed_area;
        assert!(
            area_ratio <= 0.35,
            "v2={use_v2} mode={dock_mode:?} shape={shape_style:?}: parked {parked:?} ({parked_area:.0}) must be <= 35% of fixed {fixed:?} ({fixed_area:.0}), got {:.1}%",
            area_ratio * 100.0
        );
    }
}

#[test]
fn compact_idle_shrink_aborts_immediately_on_hover_alert_expand_or_drag() {
    let make_shrunk = || {
        let mut s = NanoIslandState::default();
        s.set_v2_config(NanoIslandV2Config::all_enabled());
        s.sync_compact_width_target(true);
        assert!(s.advance_compact_idle(ISLAND_COMPACT_IDLE_SHRINK_SECS));
        assert!(s.compact_idle_shrunk);
        assert_ne!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());
        s
    };

    // 1. Hover enter immediately unshrinks before hover swell/expand runs.
    let mut s = make_shrunk();
    s.on_pointer_enter();
    assert!(!s.compact_idle_shrunk);
    assert_eq!(s.compact_idle_elapsed_secs, 0.0);
    assert!(!s.can_shrink_compact_canvas());
    assert_eq!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());

    // 2. Toggle expand & open_page_and_expand immediately unshrink.
    let mut s = make_shrunk();
    s.toggle_expand();
    assert!(!s.compact_idle_shrunk);
    assert_eq!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());

    let mut s = make_shrunk();
    assert!(s.open_page_and_expand(ISLAND_PAGE_CALENDAR));
    assert!(!s.compact_idle_shrunk);
    assert_eq!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());

    // 3. Active alert arrival via hub snapshot immediately unshrinks.
    let mut s = make_shrunk();
    let snap = IslandHubSnapshot {
        active_alert: Some(sample_alert()),
        ..Default::default()
    };
    s.set_hub_snapshot(snap);
    assert!(!s.compact_idle_shrunk);
    assert!(!s.can_shrink_compact_canvas());
    assert_eq!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());

    // 4. IM side-wing unread arrival immediately unshrinks & blocks shrink.
    let mut s = make_shrunk();
    let mut snap = IslandHubSnapshot::default();
    snap.devices.im_unreads.push(ImUnreadEntry {
        id: "wx-idle-test".to_owned(),
        app: ImAppKind::WeChat,
        account_label: "WeChat".to_owned(),
        unread_count: 3,
        preview_text: Some("Hi".to_owned()),
        target_hwnd: 1,
    });
    s.set_hub_snapshot(snap);
    assert!(!s.compact_idle_shrunk);
    assert!(!s.can_shrink_compact_canvas());
    assert!(!s.advance_compact_idle(40.0));
    assert!(!s.compact_idle_shrunk);

    // 5. System HUD arrival immediately unshrinks.
    let mut s = make_shrunk();
    s.trigger_system_hud(IslandSystemHudActivity {
        kind: IslandHudKind::Volume,
        title: "Volume".to_owned(),
        detail: "70%".to_owned(),
        level_01: Some(0.7),
        expires_in_secs: 2.0,
    });
    assert!(!s.compact_idle_shrunk);
    assert!(!s.can_shrink_compact_canvas());

    // 6. Bridge detach drag immediately unshrinks.
    let mut s = make_shrunk();
    s.begin_detach_drag("__media__".to_owned(), [100.0, 20.0, 220.0, 36.0]);
    assert!(!s.compact_idle_shrunk);
    assert!(!s.can_shrink_compact_canvas());
    assert_eq!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());

    // 7. File drag to shelf immediately unshrinks.
    let mut s = make_shrunk();
    assert!(s.begin_file_drag_to_shelf());
    assert!(!s.compact_idle_shrunk);
    assert!(!s.can_shrink_compact_canvas());

    // 8. Hiding to edge (HiddenEdge phase) immediately unshrinks.
    let mut s = make_shrunk();
    s.config.auto_hide = true;
    s.auto_hide_timer_secs = Some(0.5);
    let _ = s.step(1.0);
    assert_eq!(s.phase, IslandPhase::HiddenEdge);
    assert!(!s.compact_idle_shrunk);
    assert_eq!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());

    // 9. Active geometry spring motion blocks shrink until settled.
    let mut s = NanoIslandState::default();
    s.compact_width_spring.set_target(320.0);
    assert!(s.is_bounds_animating());
    assert!(!s.can_shrink_compact_canvas());
    assert!(!s.advance_compact_idle(60.0));
    assert!(!s.compact_idle_shrunk);

    // 10. Direct external mutation breaking eligibility causes advance_compact_idle to unshrink.
    let mut s = make_shrunk();
    s.hub.active_alert = Some(sample_alert());
    assert!(!s.can_shrink_compact_canvas());
    assert_eq!(s.effective_canvas_size_dip(), s.fixed_canvas_size_dip());
    assert!(s.advance_compact_idle(0.0));
    assert!(!s.compact_idle_shrunk);
}

#[test]
fn compact_idle_shrink_preserves_exact_screen_space_capsule_rect_across_all_dock_modes() {
    let modes = [
        IslandDockMode::TopMenubarFusion,
        IslandDockMode::TopFloating,
        IslandDockMode::BottomEdge,
        IslandDockMode::LeftVertical,
        IslandDockMode::RightVertical,
    ];
    let aligns = [IslandAlign::Center, IslandAlign::Left, IslandAlign::Right];
    let shapes = [IslandShapeStyle::Capsule, IslandShapeStyle::EdgeNotch];
    let dpis = [1.0_f32, 1.25_f32, 1.5_f32, 2.0_f32];
    let compact_widths = [240.0_f32, 253.4_f32, 315.7_f32];

    for &dpi in &dpis {
        let mon_px = RectPx::new(0, 0, (1920.0 * dpi) as i32, (1080.0 * dpi) as i32);
        let menubar_h_px = (28.0 * dpi).round() as i32;
        for &mode in &modes {
            let align_slice: &[IslandAlign] = if mode.is_vertical() {
                &[IslandAlign::Center]
            } else {
                &aligns
            };
            for &align in align_slice {
                for &shape in &shapes {
                    for &cw in &compact_widths {
                        let mut s = NanoIslandState::new(NanoIslandConfig {
                            dock_mode: mode,
                            horizontal_align: align,
                            shape_style: shape,
                            ..Default::default()
                        });
                        s.set_v2_config(NanoIslandV2Config::all_enabled());
                        s.actually_flush = shape.is_edge_notch();
                        s.compact_width_spring.snap(cw);

                        let before = screen_space_capsule_rect_dip(
                            &s,
                            s.fixed_canvas_size_dip(),
                            mon_px,
                            menubar_h_px,
                            dpi,
                        );
                        assert!(s.advance_compact_idle(ISLAND_COMPACT_IDLE_SHRINK_SECS));
                        let after = screen_space_capsule_rect_dip(
                            &s,
                            s.effective_canvas_size_dip(),
                            mon_px,
                            menubar_h_px,
                            dpi,
                        );

                        for axis in 0..4 {
                            let delta = (before[axis] - after[axis]).abs();
                            assert!(
                                delta < 0.5,
                                "screen-space capsule axis {axis} shifted by {delta:.3} DIP (>= 0.5) for mode={mode:?} align={align:?} shape={shape:?} dpi={dpi} cw={cw}: before={before:?}, after={after:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn liquid_bridge_detach_and_merge_keep_main_capsule_x_invariant() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        dock_mode: IslandDockMode::TopMenubarFusion,
        enable_liquid_bridge: true,
        ..Default::default()
    });
    let (cw, ch) = (1212.5_f32, 460.0_f32);
    s.canvas_size_dip = (cw, ch);
    s.network = Some(IslandNetworkActivity {
        down_kbps: 1024.0,
        up_kbps: 128.0,
    });
    s.v2.show_resident_performance = true;
    s.config.show_network_speed = true;
    s.sync_compact_width_target(true);
    let baseline = s.settled_compact_rect_dip(cw, ch);

    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.expand_height_progress.snap(1.0);
    s.hover_swell.snap(0.75);
    s.start_animated_detach_anchored(
        "__mail__".into(),
        None,
        [baseline[0] - 80.0, baseline[1] + 140.0],
        (ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP),
    );
    assert_eq!(s.current_capsule_rect_dip(cw, ch), baseline);
    for _ in 0..120 {
        let _ = s.step(1.0 / 60.0);
        let cur = s.current_capsule_rect_dip(cw, ch);
        assert!(
            (cur[0] - baseline[0]).abs() < 1e-4 && (cur[2] - baseline[2]).abs() < 1e-4,
            "detach frame shifted main capsule horizontally: cur={cur:?}, baseline={baseline:?}"
        );
        if s.bridge_drag
            .as_ref()
            .is_some_and(IslandBridgeDragState::is_awaiting_handoff)
        {
            break;
        }
    }
    assert!(s.complete_detached_handoff("__mail__"));
    assert_eq!(s.current_capsule_rect_dip(cw, ch), baseline);

    s.hover_swell.snap(0.5);
    s.begin_detach_drag_anchored(
        "__mail__".into(),
        [baseline[0] - 60.0, baseline[1] + 72.0, 460.0, 268.0],
        None,
    );
    s.update_bridge_proximity([baseline[0] - 40.0, baseline[1] + 50.0, 460.0, 268.0], 24.0);
    assert_eq!(s.current_capsule_rect_dip(cw, ch), baseline);
    assert!(s.start_animated_merge());
    for _ in 0..120 {
        let _ = s.step(1.0 / 60.0);
        let cur = s.current_capsule_rect_dip(cw, ch);
        assert!(
            (cur[0] - baseline[0]).abs() < 1e-4 && (cur[2] - baseline[2]).abs() < 1e-4,
            "merge frame shifted main capsule horizontally: cur={cur:?}, baseline={baseline:?}"
        );
    }
    assert_eq!(s.phase, IslandPhase::Compact);
    assert_eq!(s.current_capsule_rect_dip(cw, ch), baseline);
}
