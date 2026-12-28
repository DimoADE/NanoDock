use super::*;

#[test]
fn pinned_zero_variance_and_overflow_clipped_left_of_divider_and_pinned() {
    let tray_right_edge = 1100.0_f32;
    let pinned_count = 6;
    let overflow_count = 16;
    let px_scale = 1.5_f32;

    let baseline = compute_tray_strip_geometry(
        tray_right_edge,
        pinned_count,
        overflow_count,
        true,
        0.0,
        px_scale,
    );
    assert_eq!(baseline.viewport_w, 0.0);
    assert!(baseline.divider.is_none());
    assert!(baseline.empty_collapsible_zone.is_none());
    assert!(baseline.empty_pinned_zone.is_none());
    assert!(baseline.clipped_overflow().iter().all(Option::is_none));

    let full = compute_tray_strip_geometry(
        tray_right_edge,
        pinned_count,
        overflow_count,
        true,
        1.0,
        px_scale,
    );
    let div = full.divider.expect("divider must be visible when expanded");
    assert!((div[2] - MENUBAR_TRAY_DIVIDER_W_DIP).abs() < 1e-5);
    assert!((div[3] - MENUBAR_TRAY_DIVIDER_H_DIP).abs() < 1e-5);
    assert!(div[0] + div[2] < full.pinned_left_edge);

    let full_clipped = full.clipped_overflow();
    assert_eq!(full_clipped.len(), overflow_count);
    for (idx, item) in full_clipped.iter().enumerate() {
        let r = item.unwrap_or_else(|| panic!("overflow item {idx} should be unclipped at p=1"));
        assert_eq!(r, full.overflow[idx]);
    }
    let last_full = full_clipped.last().unwrap().unwrap();
    assert!(
        (last_full[0] + last_full[2]
            - (full.pinned_left_edge - MENUBAR_TRAY_DIVIDER_SLOT_SPAN_DIP))
            .abs()
            < 1e-5
    );

    let mut pinned_xs: Vec<Vec<f32>> = vec![Vec::new(); pinned_count];
    let forward = (0..=20).map(|k| k as f32 * 0.05);
    let backward = (0..=20).rev().map(|k| k as f32 * 0.05);
    for p in forward.chain(backward) {
        let g = compute_tray_strip_geometry(
            tray_right_edge,
            pinned_count,
            overflow_count,
            true,
            p,
            px_scale,
        );
        for (i, r) in g.pinned.iter().enumerate() {
            pinned_xs[i].push(r[0]);
        }
        for r in g.clipped_overflow().into_iter().flatten() {
            assert!(r[0] >= g.viewport_x - 1e-6);
            assert!(r[0] + r[2] <= g.collapsible_clip_right + 1e-6);
            assert!(r[0] + r[2] <= g.pinned_left_edge + 1e-6);
            assert!(r[0] + r[2] <= g.tray_right_edge + 1e-6);
        }
        let chev = g.chevron.expect("chevron present");
        assert!(chev[0] + chev[2] <= g.viewport_x + 1e-6);
    }

    for (i, xs) in pinned_xs.iter().enumerate() {
        let first = xs[0];
        let mean = xs.iter().copied().sum::<f32>() / xs.len() as f32;
        let var = xs
            .iter()
            .map(|x| {
                let d = x - mean;
                d * d
            })
            .sum::<f32>()
            / xs.len() as f32;
        assert_eq!(var, 0.0, "pinned[{i}] X variance must be strictly 0.0");
        assert!(xs.iter().all(|&x| x == first));
    }
}

#[test]
fn empty_collapsible_and_empty_pinned_zones_only_reserve_22dip_while_dragging() {
    let right = 1200.0_f32;

    // 1. Expanded at rest (dragging = false) with 0 collapsible icons -> NO empty drop zone,
    //    NO orphan divider, and total width matches collapsed baseline (zero 22 DIP placeholder).
    let collapsed_no_c = compute_dual_zone_tray_geometry(right, 3, 0, false, 0.0, 1.0, false);
    let expanded_no_c = compute_dual_zone_tray_geometry(right, 3, 0, false, 1.0, 1.0, false);
    assert!(expanded_no_c.empty_collapsible_zone.is_none());
    assert!(expanded_no_c.empty_pinned_zone.is_none());
    assert!(expanded_no_c.divider.is_none());
    assert_eq!(expanded_no_c.viewport_w, 0.0);
    assert!((expanded_no_c.total_w() - collapsed_no_c.total_w()).abs() < 1e-5);

    // 2. Expanded at rest (dragging = false) with 0 pinned icons -> NO empty pinned box.
    let expanded_no_p = compute_dual_zone_tray_geometry(right, 0, 3, true, 1.0, 1.0, false);
    assert!(expanded_no_p.empty_pinned_zone.is_none());
    assert!(expanded_no_p.empty_collapsible_zone.is_none());
    assert_eq!(expanded_no_p.pinned_left_edge, right);
    assert_eq!(expanded_no_p.overflow.len(), 3);

    // 3. Dragging (dragging = true) with empty collapsible zone -> reserves 22 DIP drop target + divider.
    for progress in [0.0_f32, 1.0_f32] {
        let g = compute_dual_zone_tray_geometry(right, 3, 0, true, progress, 1.0, true);
        let empty_c = g
            .empty_collapsible_zone
            .expect("empty collapsible zone must exist while dragging");
        assert!((empty_c[2] - MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP).abs() < 1e-5);
        assert!(g.empty_pinned_zone.is_none());
        let div = g.divider.expect("divider must exist while dragging");
        assert!(empty_c[0] + empty_c[2] < div[0]);
        assert!(div[0] + div[2] < g.pinned[0][0]);
    }

    // 4. Dragging (dragging = true) with empty pinned zone -> reserves 22 DIP drop target + divider.
    for progress in [0.0_f32, 1.0_f32] {
        let g = compute_dual_zone_tray_geometry(right, 0, 3, true, progress, 1.0, true);
        let empty_p = g
            .empty_pinned_zone
            .expect("empty pinned zone must exist while dragging");
        assert!((empty_p[2] - MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP).abs() < 1e-5);
        assert!((empty_p[0] + empty_p[2] - right).abs() < 1e-5);
        assert!(g.empty_collapsible_zone.is_none());
        let div = g.divider.expect("divider must exist while dragging");
        assert!(div[0] + div[2] < empty_p[0]);
        let last_c = g.overflow.last().unwrap();
        assert!(last_c[0] + last_c[2] < div[0]);
    }

    // 5. Collapsed at rest with 0 collapsible OR 0 pinned -> zero extra drop zone width occupied.
    assert!(collapsed_no_c.empty_collapsible_zone.is_none());
    assert!(collapsed_no_c.divider.is_none());
    assert_eq!(collapsed_no_c.viewport_w, 0.0);

    let collapsed_no_p = compute_dual_zone_tray_geometry(right, 0, 3, true, 0.0, 1.0, false);
    assert!(collapsed_no_p.empty_pinned_zone.is_none());
    assert!(collapsed_no_p.divider.is_none());
    assert_eq!(collapsed_no_p.viewport_w, 0.0);
    assert_eq!(collapsed_no_p.pinned_left_edge, right);
}

#[test]
fn drag_preview_layout_preserves_empty_drop_zones_during_expand_transition() {
    let right = 1200.0_f32;

    // A. Dragging a pinned icon while collapsible is empty and auto-expand is mid-transition (progress < 1.0).
    let session_empty_c = TrayDragSession {
        id: "p0".into(),
        origin_zone: TrayZone::Pinned,
        origin_index: 0,
        target_zone: TrayZone::Pinned,
        target_index: 0,
        down_x_dip: right - 60.0,
        down_y_dip: 11.0,
        tray_right_edge_dip: right,
        cursor_x_dip: right - 66.0,
        cursor_y_dip: 11.0,
        auto_expanded_for_drag: true,
        rest_collapsible_ids: Vec::new(),
        rest_pinned_ids: vec!["p1".into(), "p2".into()],
    };
    for progress in [0.0_f32, 0.5_f32, 0.8_f32] {
        let preview = compute_tray_drag_preview_layout(0.0, &session_empty_c, true, progress, 1.0);
        let empty_c = preview
            .geometry
            .empty_collapsible_zone
            .unwrap_or_else(|| {
                panic!("empty collapsible drop target must stay present at progress={progress}")
            });
        assert!(empty_c[2] > 0.0 && empty_c[2] <= MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP + 1e-5);
        assert!(preview.geometry.divider.is_some());
        assert!(preview.divider_target_x.is_some());
    }

    // B. Dragging a collapsible icon while pinned is empty during expand transition (progress < 1.0).
    let session_empty_p = TrayDragSession {
        id: "c0".into(),
        origin_zone: TrayZone::Collapsible,
        origin_index: 0,
        target_zone: TrayZone::Collapsible,
        target_index: 0,
        down_x_dip: right - 50.0,
        down_y_dip: 11.0,
        tray_right_edge_dip: right,
        cursor_x_dip: right - 56.0,
        cursor_y_dip: 11.0,
        auto_expanded_for_drag: true,
        rest_collapsible_ids: vec!["c1".into()],
        rest_pinned_ids: Vec::new(),
    };
    let preview_p = compute_tray_drag_preview_layout(0.0, &session_empty_p, true, 0.5, 1.0);
    let empty_p = preview_p
        .geometry
        .empty_pinned_zone
        .expect("empty pinned drop target must stay present during mid-expand drag");
    assert!((empty_p[2] - MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP * 0.5).abs() <= 1.0);
    assert!(preview_p.geometry.divider.is_some());
}

#[test]
fn drag_threshold_and_cross_divider_and_same_zone_reorder_math() {
    // 4.0 DIP disambiguation boundary
    assert!(!should_activate_tray_drag(500.0, 503.99));
    assert!(!should_activate_tray_drag(500.0, 496.01));
    assert!(should_activate_tray_drag(500.0, 504.0));
    assert!(should_activate_tray_drag(500.0, 496.0));

    // Layout: collapsible = [A, B], pinned = [C, D] anchored at right = 1000.0.
    // Drag C (origin Pinned[0], rest_collapsible=[A,B], rest_pinned=[D]).
    let right = 1000.0_f32;
    let (z1, i1) = compute_tray_drag_target(right, 2, 1, TrayZone::Pinned, 0, 990.0);
    assert_eq!((z1, i1), (TrayZone::Pinned, 1), "dragging C right past D -> Pinned[1]");

    // Drag C left past divider (div_cx_if_pinned = 1000 - 49 - 4.5 = 946.5).
    let (z2, i2) = compute_tray_drag_target(right, 2, 1, TrayZone::Pinned, 0, 935.0);
    assert_eq!(
        (z2, i2),
        (TrayZone::Collapsible, 1),
        "dragging C across divider -> Collapsible"
    );

    // Once in Collapsible, hovering at 960.0 (between old 946.5 and new 971.5) stays Collapsible (zero oscillation!).
    let (z3, i3) = compute_tray_drag_target(right, 2, 1, z2, i2, 960.0);
    assert_eq!(z3, TrayZone::Collapsible);
    assert_eq!(i3, 2);

    // Crossing right past div_cx_if_collapsible (1000 - 24 - 4.5 = 971.5) flips back to Pinned.
    let (z4, i4) = compute_tray_drag_target(right, 2, 1, z3, i3, 980.0);
    assert_eq!(z4, TrayZone::Pinned);
    assert!(i4 <= 1);

    // Commit checks
    let session = TrayDragSession {
        id: "C".into(),
        origin_zone: TrayZone::Pinned,
        origin_index: 0,
        target_zone: TrayZone::Collapsible,
        target_index: 1,
        down_x_dip: 963.0,
        down_y_dip: 11.0,
        tray_right_edge_dip: right,
        cursor_x_dip: 930.0,
        cursor_y_dip: 11.0,
        auto_expanded_for_drag: true,
        rest_collapsible_ids: vec!["A".into(), "B".into()],
        rest_pinned_ids: vec!["D".into()],
    };
    let commit = build_tray_reorder_commit(&session).expect("commit expected");
    assert!(commit.crossed_divider);
    assert_eq!(commit.from_zone, TrayZone::Pinned);
    assert_eq!(commit.to_zone, TrayZone::Collapsible);
    assert_eq!(commit.collapsible_ids, vec!["A", "C", "B"]);
    assert_eq!(commit.pinned_ids, vec!["D"]);
    assert!(!commit.keep_expanded);
}

#[test]
fn tooltip_fsm_sweep_dwell_switch_leave_and_suppression() {
    // 1. Rapid sweep across 8 icons at 25ms/icon then leave_zone -> 0 Show events across 500ms.
    let mut fsm = TrayTooltipFsm::default();
    let mut t = 0.0_f64;
    let mut shows = 0usize;
    for i in 0..8 {
        let _ = fsm.enter(&format!("icon-{i}"), t);
        if matches!(fsm.tick(t), Some(TrayTooltipCommand::Show { .. })) {
            shows += 1;
        }
        t += 0.025;
        if matches!(fsm.tick(t), Some(TrayTooltipCommand::Show { .. })) {
            shows += 1;
        }
    }
    assert_eq!(fsm.leave_zone(), None);
    for step in 1..=100 {
        let now = t + (step as f64) * 0.005;
        if matches!(fsm.tick(now), Some(TrayTooltipCommand::Show { .. })) {
            shows += 1;
        }
    }
    assert_eq!(shows, 0);

    // 2. Cold dwell on single icon: 400ms / 549ms -> None, 550ms -> Show once, further ticks -> None.
    let mut fsm = TrayTooltipFsm::default();
    assert_eq!(fsm.enter("clash", 1.0), None);
    assert!((fsm.next_deadline().unwrap() - 1.550).abs() < 1e-9);
    assert_eq!(fsm.tick(1.400), None);
    assert_eq!(fsm.tick(1.549), None);
    assert_eq!(
        fsm.tick(1.550),
        Some(TrayTooltipCommand::Show {
            id: "clash".to_string()
        })
    );
    assert_eq!(fsm.shown_id(), Some("clash"));
    assert_eq!(fsm.next_deadline(), None);
    assert_eq!(fsm.tick(1.800), None);

    // 3. Adjacent cross-icon slide while visible: MUST immediately emit HardHide (no 0ms/50ms
    //    scrub!) and reset timer to 480ms.
    assert_eq!(fsm.enter("wechat", 2.0), Some(TrayTooltipCommand::HardHide));
    assert!(!fsm.tooltip_visible());
    assert_eq!(fsm.shown_id(), None);
    assert!((fsm.next_deadline().unwrap() - 2.480).abs() < 1e-9);
    assert_eq!(fsm.tick(2.050), None);
    assert_eq!(fsm.tick(2.479), None);
    assert_eq!(
        fsm.tick(2.480),
        Some(TrayTooltipCommand::Show {
            id: "wechat".to_string()
        })
    );
    assert_eq!(fsm.shown_id(), Some("wechat"));

    // 4. leave_zone when visible emits Hide immediately.
    assert_eq!(fsm.leave_zone(), Some(TrayTooltipCommand::Hide));
    assert!(!fsm.tooltip_visible());
    assert_eq!(fsm.shown_id(), None);

    // 5. Suppressed hides and restarts 550ms cold dwell timer when lifted.
    assert_eq!(fsm.enter("steam", 3.0), None);
    assert_eq!(
        fsm.tick(3.550),
        Some(TrayTooltipCommand::Show {
            id: "steam".to_string()
        })
    );
    assert_eq!(fsm.set_suppressed(true, 3.8), Some(TrayTooltipCommand::Hide));
    assert_eq!(fsm.tick(4.5), None);
    assert_eq!(fsm.set_suppressed(false, 4.6), None);
    assert_eq!(fsm.tick(5.140), None);
    assert_eq!(
        fsm.tick(5.150),
        Some(TrayTooltipCommand::Show {
            id: "steam".to_string()
        })
    );
}

#[test]
fn tooltip_fsm_known_flyout_750ms_and_preemption_and_click_lock() {
    // 1. Sliding from a visible normal icon ("wechat") across a 1 DIP gap onto a known custom
    //    flyout icon ("argus") MUST immediately HardHide "wechat" and wait 750ms (not 480ms).
    let mut fsm = TrayTooltipFsm::default();
    assert_eq!(fsm.enter_with_profile("wechat", 0.0, false), None);
    assert_eq!(
        fsm.tick(0.550),
        Some(TrayTooltipCommand::Show {
            id: "wechat".to_string()
        })
    );
    fsm.leave_icon("wechat");
    assert_eq!(fsm.shown_id(), Some("wechat"));

    assert_eq!(
        fsm.enter_with_profile("argus", 1.0, true),
        Some(TrayTooltipCommand::HardHide)
    );
    assert_eq!(fsm.shown_id(), None);
    assert!(!fsm.is_suppressed_for_current_hover());
    assert!((fsm.next_deadline().unwrap() - 1.750).abs() < 1e-9);
    assert_eq!(fsm.tick(1.480), None);
    assert_eq!(fsm.tick(1.550), None);
    assert_eq!(fsm.tick(1.749), None);

    // 2. External custom flyout appears before 750ms -> suppress_current_hover locks out
    //    current hover so tick() never fires Show even past 750ms.
    assert_eq!(fsm.suppress_current_hover(), None);
    assert!(fsm.is_suppressed_for_current_hover());
    assert_eq!(fsm.next_deadline(), None);
    assert_eq!(fsm.tick(1.750), None);
    assert_eq!(fsm.tick(3.000), None);
    // Redundant enter on the same hovered icon must NOT break the per-hover lock.
    assert_eq!(fsm.enter_with_profile("argus", 3.1, true), None);
    assert!(fsm.is_suppressed_for_current_hover());
    assert_eq!(fsm.tick(4.000), None);

    // 3. Sliding onto another known flyout resets lock and falls back to 750ms Show if no
    //    custom flyout preempts it; then late slow-panel preemption emits HardHide and locks.
    assert_eq!(fsm.enter_with_profile("slow-panel", 5.0, true), None);
    assert!(!fsm.is_suppressed_for_current_hover());
    assert_eq!(fsm.tick(5.749), None);
    assert_eq!(
        fsm.tick(5.750),
        Some(TrayTooltipCommand::Show {
            id: "slow-panel".to_string()
        })
    );
    assert_eq!(fsm.shown_id(), Some("slow-panel"));
    assert_eq!(
        fsm.suppress_current_hover(),
        Some(TrayTooltipCommand::HardHide)
    );
    assert_eq!(fsm.shown_id(), None);
    assert!(fsm.is_suppressed_for_current_hover());
    assert_eq!(fsm.tick(8.0), None);

    // 4. Mouse button down while tooltip is visible immediately HardHides and locks hover;
    //    subsequent mouse down is idempotent; moving to next icon unlocks and waits 480ms.
    assert_eq!(fsm.enter_with_profile("clash", 10.0, false), None);
    assert_eq!(
        fsm.tick(10.480),
        Some(TrayTooltipCommand::Show {
            id: "clash".to_string()
        })
    );
    assert_eq!(
        fsm.on_mouse_button_down(),
        Some(TrayTooltipCommand::HardHide)
    );
    assert_eq!(fsm.shown_id(), None);
    assert!(fsm.is_suppressed_for_current_hover());
    assert_eq!(fsm.on_mouse_button_down(), None);
    assert_eq!(fsm.tick(12.0), None);
    // Animation suppress lifting while mouse-down lock is held must NOT re-arm pending timer.
    assert_eq!(fsm.set_suppressed(true, 12.1), None);
    assert_eq!(fsm.set_suppressed(false, 12.2), None);
    assert_eq!(fsm.next_deadline(), None);
    assert_eq!(fsm.tick(14.0), None);

    // Leaving tray zone clears lock & adjacent state so re-entry starts a fresh 550ms cold dwell.
    assert_eq!(fsm.leave_zone(), None);
    assert!(!fsm.is_suppressed_for_current_hover());
    assert_eq!(fsm.enter_with_profile("clash", 15.0, false), None);
    assert!((fsm.next_deadline().unwrap() - 15.550).abs() < 1e-9);
}

#[test]
fn auto_peek_geometry_suppresses_empty_drop_zones_and_keeps_pinned_stationary() {
    let right = 1200.0_f32;
    let baseline =
        compute_dual_zone_tray_geometry_ex(right, 3, 0, true, 0.0, 1.5, false, false);
    assert!(baseline.divider.is_none());
    assert!(baseline.empty_collapsible_zone.is_none());
    assert!(baseline.empty_pinned_zone.is_none());

    for step in 0..=20 {
        let p = step as f32 * 0.05;
        let g = compute_dual_zone_tray_geometry_ex(right, 3, 1, true, p, 1.5, false, false);
        assert!(g.empty_collapsible_zone.is_none());
        assert!(g.empty_pinned_zone.is_none());
        assert_eq!(
            g.pinned, baseline.pinned,
            "pinned icons must have 0.0 px drift at auto-peek progress={p}"
        );
        if g.viewport_w > MENUBAR_TRAY_DIVIDER_SIDE_MARGIN_DIP {
            let div = g.divider.expect("divider visible once auto-peek clears divider margin");
            assert!(div[0] + div[2] < g.pinned[0][0]);
        }
        if p > 0.0 {
            let chev = g.chevron.expect("chevron visible");
            assert!(chev[0] + chev[2] <= g.viewport_x + 1e-5);
        }
    }

    // Even with 0 pinned icons, collapsed auto-peek never reserves an empty pinned drop zone.
    let g_no_pin =
        compute_dual_zone_tray_geometry_ex(right, 0, 1, true, 1.0, 1.5, false, false);
    assert!(g_no_pin.empty_pinned_zone.is_none());
    assert!(g_no_pin.empty_collapsible_zone.is_none());
    assert!(g_no_pin.divider.is_some());
    assert_eq!(g_no_pin.overflow.len(), 1);
}
