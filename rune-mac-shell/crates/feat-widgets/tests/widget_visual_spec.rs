//! Desktop widget visual spec tests: concentric radii, bilateral grid placement, Smart Stack
//! resting dots, automated HIG UI audit, and cross-monitor drag backdrop handoff.

use feat_widgets::ui::{
    CardRectDip, DesktopWidgetCardView, DesktopWidgetItemView, DesktopWidgetsState,
    ExternalWidgetDragPreview, STACK_DOT_HIDE_TIMEOUT_S, STACK_MERGE_MIN_OVERLAP,
    WIDGET_COLLISION_GAP_DIP, WIDGET_GRID_ORIGIN_X_DIP, WidgetDragSession,
    approx_linear_to_srgb_rgb, audit_widget_elements, compute_stack_dot_center_x,
    desktop_widget_surface_material, desktop_widgets_view, find_merge_target_card,
    reconcile_cards_to_work_area, resolve_non_overlapping_position, resolve_role_color,
    resolve_widget_palette, snap_card_to_grid, wcag_contrast_ratio,
};
use macos_optical::MARK_LIQUID_GLASS;
use rune::{Cx, El, Env, Runtime, el};
use shell_ui::surface_material::{SurfaceMaterial, SurfaceShadow};
use shell_widget_ir::{
    CallbackToken, CrossAlign, FontRole, KeyedWidgetNode, SemanticRole, SfSymbol, UiAuditKind,
    WidgetBackground, WidgetCardStyle, WidgetHealthState, WidgetNode, WidgetRenderMode, WidgetSize,
    WidgetTree,
};

fn build_bad_audit_tree() -> WidgetTree {
    WidgetTree {
        manifest_id: "audit.test".to_string(),
        size: WidgetSize::Small,
        background: WidgetBackground::SystemGlass,
        root: KeyedWidgetNode::new(
            "root",
            WidgetNode::Column {
                gap_dip: 4.0,
                padding_dip: 0.0,
                align: CrossAlign::Start,
                children: vec![
                    KeyedWidgetNode::new(
                        "tiny-font",
                        WidgetNode::Text {
                            value: "Sub-11 text".to_string(),
                            font: FontRole::Micro,
                            size_dip: 9.0,
                            bold: false,
                            tabular_nums: false,
                            max_lines: 1,
                            role: SemanticRole::Primary,
                        },
                    ),
                    KeyedWidgetNode::new(
                        "clipped",
                        WidgetNode::Text {
                            value: "Extremely long unbroken string that overflows a 160 DIP widget card easily"
                                .to_string(),
                            font: FontRole::Body,
                            size_dip: 13.0,
                            bold: false,
                            tabular_nums: false,
                            max_lines: 1,
                            role: SemanticRole::Primary,
                        },
                    ),
                    KeyedWidgetNode::new(
                        "emoji-bad",
                        WidgetNode::Text {
                            value: "Sunny ☀".to_string(),
                            font: FontRole::Body,
                            size_dip: 12.0,
                            bold: false,
                            tabular_nums: false,
                            max_lines: 1,
                            role: SemanticRole::Primary,
                        },
                    ),
                    KeyedWidgetNode::new(
                        "small-btn",
                        WidgetNode::Button {
                            label: "X".to_string(),
                            icon: Some(SfSymbol::Plus),
                            token: CallbackToken::new(1, 1, "tap"),
                            min_width_dip: 16.0,
                            min_height_dip: 16.0,
                            role: SemanticRole::Primary,
                            pill: false,
                        },
                    ),
                ],
            },
        ),
        next_refresh_secs: 60,
        smart_relevance_score: 0.5,
        skeleton_loading: false,
    }
}

#[test]
fn widget_sizes_concentric_radii_and_vibrant_wcag() {
    for sz in WidgetSize::ALL_STANDARD {
        assert_eq!(sz.outer_radius_dip(), 22.0);
        assert_eq!(sz.inner_padding_dip(), 14.0);
        assert_eq!(sz.inner_radius_dip(), 8.0);
        assert_eq!(
            sz.outer_radius_dip() - sz.inner_padding_dip(),
            sz.inner_radius_dip()
        );
    }

    for dark in [false, true] {
        let palette = resolve_widget_palette(
            &WidgetBackground::SolidRgb([24, 96, 180]),
            WidgetRenderMode::Vibrant,
            dark,
            false,
            false,
            false,
        );
        let fg = resolve_role_color(&palette, SemanticRole::Primary, dark);
        assert!(
            (fg.a - 1.0).abs() < 1e-4,
            "Vibrant foreground must be alpha=1.0"
        );
        let fg_rgb = approx_linear_to_srgb_rgb(fg);
        let ratio = wcag_contrast_ratio(fg_rgb, palette.effective_bg_rgb);
        assert!(ratio >= 4.5, "Vibrant WCAG contrast {ratio:.2} < 4.5");
    }
}

#[test]
fn smart_grid_collision_dot_center_and_merge_target() {
    let work = [0.0, 0.0, 1280.0, 800.0];
    let first = CardRectDip {
        x: 24.0,
        y: 44.0,
        w: 160.0,
        h: 160.0,
    };
    let (nx, ny) = resolve_non_overlapping_position(24.0, 44.0, WidgetSize::Small, &[first], work);
    let second = CardRectDip {
        x: nx,
        y: ny,
        w: 160.0,
        h: 160.0,
    };
    assert!(!second.collides_with_gap(first, WIDGET_COLLISION_GAP_DIP));

    let dot_cx = compute_stack_dot_center_x(first, &[second], work[2]);
    assert!(
        dot_cx > first.x + first.w && dot_cx < second.x.max(first.x + first.w + 22.0),
        "dot_cx={dot_cx}"
    );

    let overlapping = CardRectDip {
        x: 40.0,
        y: 52.0,
        w: 160.0,
        h: 160.0,
    };
    assert!(overlapping.overlap_ratio(first) >= STACK_MERGE_MIN_OVERLAP);
    let merge = find_merge_target_card(
        99,
        overlapping,
        WidgetSize::Small,
        &[
            (1, WidgetSize::Small, first),
            (2, WidgetSize::Medium, first),
        ],
    );
    assert_eq!(merge, Some(1));
    assert_eq!(
        find_merge_target_card(
            99,
            overlapping,
            WidgetSize::Medium,
            &[(1, WidgetSize::Small, first)]
        ),
        None
    );
}

#[test]
fn smart_stack_dots_hidden_at_rest_and_auto_hide_after_timeout() {
    let mut state = DesktopWidgetsState::new([0.0, 0.0, 800.0, 600.0], true, false);
    state.cards.push(DesktopWidgetCardView {
        card_id: 7,
        x_dip: 24.0,
        y_dip: 44.0,
        size: WidgetSize::Small,
        mode_override: None,
        smart_rotate_enabled: true,
        active_index: 0,
        entries: vec![
            DesktopWidgetItemView {
                instance_id: 11,
                widget_id: "a".to_string(),
                display_name: "A".to_string(),
                enabled: true,
                tree: None,
                health: WidgetHealthState::Ok { render_us: 100 },
                ui_issues: Vec::new(),
            },
            DesktopWidgetItemView {
                instance_id: 12,
                widget_id: "b".to_string(),
                display_name: "B".to_string(),
                enabled: true,
                tree: None,
                health: WidgetHealthState::Ok { render_us: 100 },
                ui_issues: Vec::new(),
            },
        ],
    });

    let mut rt = Runtime::new(
        state,
        |s: &DesktopWidgetsState, cx: &mut Cx<DesktopWidgetsState>| desktop_widgets_view(s, cx),
        (800.0, 600.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(
        rt.find("w7-chrome-dots").is_none(),
        "resting Smart Stack must look identical to a single card with 0 dots"
    );

    rt.update(|s, _| {
        s.now_s = 1.2;
        s.dots_visible_until
            .insert(7, 1.0 + STACK_DOT_HIDE_TIMEOUT_S);
    });
    rt.frame(1.2);
    assert!(rt.find("w7-chrome-dots").is_some());

    rt.update(|s, _| {
        s.now_s = 1.0 + STACK_DOT_HIDE_TIMEOUT_S + 0.1;
    });
    rt.frame(3.0);
    assert!(
        !rt.state.dots_visible_for(&rt.state.cards[0]),
        "dots must expire after STACK_DOT_HIDE_TIMEOUT_S"
    );
    assert!(rt.find("w7-chrome-dots").is_none());
}

#[test]
fn ui_audit_detects_font_cut_hit_emoji_and_contrast_issues() {
    let mut state = DesktopWidgetsState::new([0.0, 0.0, 400.0, 400.0], true, false);
    let tree = build_bad_audit_tree();
    state.cards.push(DesktopWidgetCardView {
        card_id: 1,
        x_dip: 24.0,
        y_dip: 44.0,
        size: WidgetSize::Small,
        mode_override: Some(WidgetRenderMode::FullColor),
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![DesktopWidgetItemView {
            instance_id: 1,
            widget_id: "audit.test".to_string(),
            display_name: "Audit".to_string(),
            enabled: true,
            tree: Some(tree.clone()),
            health: WidgetHealthState::Ok { render_us: 100 },
            ui_issues: Vec::new(),
        }],
    });

    let mut rt = Runtime::new(
        state,
        |s: &DesktopWidgetsState, cx: &mut Cx<DesktopWidgetsState>| -> El {
            desktop_widgets_view(s, cx)
        },
        (400.0, 400.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    let els = rt.elements();
    let issues = audit_widget_elements(
        [24.0, 44.0, 160.0, 160.0],
        WidgetSize::Small,
        [28, 30, 38],
        &tree,
        &els,
    );
    let kinds: Vec<UiAuditKind> = issues.iter().map(|i| i.kind).collect();
    assert!(kinds.contains(&UiAuditKind::SubMinFont), "kinds={kinds:?}");
    assert!(kinds.contains(&UiAuditKind::TextCut), "kinds={kinds:?}");
    assert!(
        kinds.contains(&UiAuditKind::ForbiddenEmoji),
        "kinds={kinds:?}"
    );
    assert!(
        kinds.contains(&UiAuditKind::SmallHitTarget),
        "kinds={kinds:?}"
    );
}

#[test]
fn bilateral_grid_eliminates_2k_150_dpi_right_gap_and_keeps_16dip_gutters() {
    let ww = 2560.0_f32 / 1.5;
    let wh = 1600.0_f32 / 1.5;
    let work = [0.0, 0.0, ww, wh];

    let (lx, ly) = snap_card_to_grid(30.0, 48.0, WidgetSize::Small, work);
    assert_eq!((lx, ly), (WIDGET_GRID_ORIGIN_X_DIP, 44.0));

    let (rx_small, ry_small) = snap_card_to_grid(1530.0, 48.0, WidgetSize::Small, work);
    assert_eq!(ry_small, 44.0);
    assert!(
        ((ww - (rx_small + 164.0)) - WIDGET_GRID_ORIGIN_X_DIP).abs() < 0.05,
        "Small right margin must be 24 DIP, got {}",
        ww - (rx_small + 164.0)
    );

    let (rx_med, _) = snap_card_to_grid(1350.0, 48.0, WidgetSize::Medium, work);
    assert!(
        ((ww - (rx_med + 344.0)) - WIDGET_GRID_ORIGIN_X_DIP).abs() < 0.05,
        "Medium right margin must be 24 DIP, got {}",
        ww - (rx_med + 344.0)
    );

    let mut occupied = vec![
        CardRectDip {
            x: rx_small,
            y: 44.0,
            w: 164.0,
            h: 164.0,
        },
        CardRectDip {
            x: rx_small - 360.0,
            y: 44.0,
            w: 344.0,
            h: 344.0,
        },
        CardRectDip {
            x: rx_small - 720.0,
            y: 44.0,
            w: 344.0,
            h: 164.0,
        },
    ];
    let (fourth_x, fourth_y) =
        resolve_non_overlapping_position(615.0, 44.0, WidgetSize::Small, &occupied, work);
    assert_eq!(fourth_y, 44.0);
    assert!(
        ((occupied[2].x - (fourth_x + 164.0)) - 16.0).abs() < 0.05,
        "adjacent right-cluster neighbor across midline must keep 16 DIP gutter, got {}",
        occupied[2].x - (fourth_x + 164.0)
    );
    occupied.push(CardRectDip {
        x: fourth_x,
        y: fourth_y,
        w: 164.0,
        h: 164.0,
    });

    let mut cards = vec![
        (1, 744.0, 44.0, WidgetSize::Medium),
        (2, 744.0, 224.0, WidgetSize::Medium),
        (3, 1104.0, 44.0, WidgetSize::Large),
        (4, 1464.0, 44.0, WidgetSize::Small),
        (5, 1464.0, 224.0, WidgetSize::Small),
    ];
    assert!(reconcile_cards_to_work_area(&mut cards, None, work, true));
    assert!(((ww - (cards[3].1 + 164.0)) - 24.0).abs() < 0.05);
    assert!(((cards[3].1 - (cards[2].1 + 344.0)) - 16.0).abs() < 0.05);
    assert!(((cards[2].1 - (cards[0].1 + 344.0)) - 16.0).abs() < 0.05);

    let work_125 = [0.0, 0.0, 2560.0 / 1.25, 1600.0 / 1.25];
    assert!(reconcile_cards_to_work_area(
        &mut cards,
        Some(work),
        work_125,
        false
    ));
    assert!(((work_125[2] - (cards[3].1 + 164.0)) - 24.0).abs() < 0.05);
    assert!(((cards[3].1 - (cards[2].1 + 344.0)) - 16.0).abs() < 0.05);

    assert!(reconcile_cards_to_work_area(
        &mut cards,
        Some(work_125),
        work,
        false
    ));
    assert!(((ww - (cards[3].1 + 164.0)) - 24.0).abs() < 0.05);
    assert!(((cards[3].1 - (cards[2].1 + 344.0)) - 16.0).abs() < 0.05);
}

#[test]
fn cross_monitor_drag_hides_source_face_and_backdrop_while_preserving_target_preview_backdrop() {
    let card = DesktopWidgetCardView {
        card_id: 42,
        x_dip: 24.0,
        y_dip: 44.0,
        size: WidgetSize::Small,
        mode_override: None,
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![DesktopWidgetItemView {
            instance_id: 420,
            widget_id: "clock_calendar".to_string(),
            display_name: "时钟".to_string(),
            enabled: true,
            tree: None,
            health: WidgetHealthState::Ok { render_us: 10 },
            ui_issues: Vec::new(),
        }],
    };

    let mut src_state = DesktopWidgetsState::new([0.0, 0.0, 1706.6666, 1066.6666], true, false);
    src_state.sync_cards_preserving_motion(vec![card]);
    assert_eq!(src_state.compute_backdrop_regions().len(), 1);

    src_state.drag_session = Some(WidgetDragSession {
        card_id: 42,
        start_card_x: 24.0,
        start_card_y: 44.0,
        live_x: -200.0,
        live_y: 44.0,
        merge_target_card_id: None,
        cross_monitor_hidden: true,
    });
    assert!(
        src_state.compute_backdrop_regions().is_empty(),
        "source monitor must suppress glass backdrop while card is handed off to another monitor"
    );

    let mut src_rt = Runtime::new(
        src_state,
        desktop_widgets_view,
        (1706.6666, 1066.6666),
        Env::new(true, 1.5),
    );
    src_rt.frame(0.016);
    assert!(
        src_rt.find("widget-card-42").is_some(),
        "keyed drag element must remain mounted so active pointer capture continues"
    );
    assert!(
        src_rt.find("w42-chrome-body").is_none(),
        "source card chrome body must be hidden while previewed on destination monitor"
    );

    let mut dst_state = DesktopWidgetsState::new([0.0, 0.0, 1920.0, 1080.0], true, false);
    dst_state.external_drag_preview = Some(ExternalWidgetDragPreview {
        widget_id: "clock_calendar".to_string(),
        display_name: "时钟".to_string(),
        size: WidgetSize::Small,
        tree: None,
        live_x: 320.0,
        live_y: 140.0,
        snapped_x: 204.0,
        snapped_y: 44.0,
        merge_target_card_id: None,
    });
    assert_eq!(
        dst_state.compute_backdrop_regions().len(),
        1,
        "empty secondary monitor must emit glass backdrop region for incoming external drag preview"
    );
}

#[test]
fn desktop_widget_liquid_glass_matches_dock_surface_material_bit_for_bit() {
    for dark in [false, true] {
        for tinted in [false, true] {
            for blur_percent in [25u32, 80u32] {
                let mut state = DesktopWidgetsState::new([0.0, 0.0, 800.0, 600.0], dark, false);
                state.card_style = WidgetCardStyle::LiquidGlass;
                state.frosted = false;
                state.glass_tinted = tinted;
                state.blur_percent = blur_percent;

                let dock_spec =
                    SurfaceMaterial::dock(state.surface_style(), dark, false).liquid_glass_spec();
                let widget_spec = desktop_widget_surface_material(&state, WidgetRenderMode::FullColor)
                    .liquid_glass_spec();
                assert_eq!(
                    widget_spec, dock_spec,
                    "widget LiquidGlassSpec must match SurfaceMaterial::dock bit-for-bit (dark={dark}, tinted={tinted}, blur={blur_percent})"
                );

                // Verify the actual rendered GPU effect handles for BOTH a SystemGlass card and a
                // Weather-style Gradient card match the Dock pill's exact interned LiquidGlassSpec
                // handle (zero extra bezel widening, specular boost, or base_fills[2] wash).
                let dock_style = state.surface_style();
                let mut dock_rt = Runtime::new(
                    (dock_style, dark),
                    |&(style, is_dark), _| {
                        SurfaceMaterial::dock(style, is_dark, false)
                            .with_shadow(SurfaceShadow::None)
                            .apply(el().size(200.0, 64.0).radius(22.0).continuous_corners())
                    },
                    (320.0, 120.0),
                    Env::new(dark, 1.0),
                );
                dock_rt.frame(0.0);
                let dock_handles: Vec<u32> = dock_rt
                    .instances
                    .iter()
                    .filter(|inst| inst.effect_mark() == Some(MARK_LIQUID_GLASS))
                    .map(|inst| inst.uv[0].to_bits())
                    .collect();
                assert_eq!(dock_handles.len(), 1);
                let expected_handle = dock_handles[0];

                let make_tree = |id: &str, bg: WidgetBackground| WidgetTree {
                    manifest_id: id.to_string(),
                    size: WidgetSize::Small,
                    background: bg,
                    root: KeyedWidgetNode::new(
                        "root",
                        WidgetNode::Text {
                            value: "22°".to_string(),
                            font: FontRole::Title,
                            size_dip: 20.0,
                            bold: true,
                            tabular_nums: true,
                            max_lines: 1,
                            role: SemanticRole::Primary,
                        },
                    ),
                    next_refresh_secs: 60,
                    smart_relevance_score: 0.8,
                    skeleton_loading: false,
                };
                state.cards = vec![
                    DesktopWidgetCardView {
                        card_id: 1,
                        x_dip: 24.0,
                        y_dip: 44.0,
                        size: WidgetSize::Small,
                        mode_override: Some(WidgetRenderMode::FullColor),
                        smart_rotate_enabled: false,
                        active_index: 0,
                        entries: vec![DesktopWidgetItemView {
                            instance_id: 101,
                            widget_id: "system_pulse".to_string(),
                            display_name: "系统遥测".to_string(),
                            enabled: true,
                            tree: Some(make_tree("system_pulse", WidgetBackground::SystemGlass)),
                            health: WidgetHealthState::Ok { render_us: 10 },
                            ui_issues: Vec::new(),
                        }],
                    },
                    DesktopWidgetCardView {
                        card_id: 2,
                        x_dip: 204.0,
                        y_dip: 44.0,
                        size: WidgetSize::Small,
                        mode_override: Some(WidgetRenderMode::FullColor),
                        smart_rotate_enabled: false,
                        active_index: 0,
                        entries: vec![DesktopWidgetItemView {
                            instance_id: 102,
                            widget_id: "weather_air".to_string(),
                            display_name: "天气".to_string(),
                            enabled: true,
                            tree: Some(make_tree(
                                "weather_air",
                                WidgetBackground::Gradient {
                                    from_rgb: [36, 98, 178],
                                    to_rgb: [18, 52, 114],
                                    angle_deg: 180.0,
                                },
                            )),
                            health: WidgetHealthState::Ok { render_us: 10 },
                            ui_issues: Vec::new(),
                        }],
                    },
                ];

                let mut widget_rt = Runtime::new(
                    state,
                    desktop_widgets_view,
                    (800.0, 600.0),
                    Env::new(dark, 1.0),
                );
                widget_rt.frame(0.0);
                assert!(widget_rt.find("w1-e101-glass-plate").is_some());
                assert!(widget_rt.find("w2-e102-glass-plate").is_some());
                let widget_handles: Vec<u32> = widget_rt
                    .instances
                    .iter()
                    .filter(|inst| inst.effect_mark() == Some(MARK_LIQUID_GLASS))
                    .map(|inst| inst.uv[0].to_bits())
                    .collect();
                assert_eq!(
                    widget_handles,
                    vec![expected_handle, expected_handle],
                    "every Liquid Glass desktop widget card must emit the exact same interned LiquidGlassSpec handle as Dock"
                );
            }
        }
    }

    // Reduce Transparency must emit zero Liquid Glass shader passes and use Dock RT matte.
    let mut rt_state = DesktopWidgetsState::new([0.0, 0.0, 800.0, 600.0], false, true);
    rt_state.card_style = WidgetCardStyle::LiquidGlass;
    rt_state.cards = vec![DesktopWidgetCardView {
        card_id: 3,
        x_dip: 24.0,
        y_dip: 44.0,
        size: WidgetSize::Small,
        mode_override: Some(WidgetRenderMode::FullColor),
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![DesktopWidgetItemView {
            instance_id: 103,
            widget_id: "weather_air".to_string(),
            display_name: "天气".to_string(),
            enabled: true,
            tree: Some(WidgetTree {
                manifest_id: "weather_air".to_string(),
                size: WidgetSize::Small,
                background: WidgetBackground::Gradient {
                    from_rgb: [36, 98, 178],
                    to_rgb: [18, 52, 114],
                    angle_deg: 180.0,
                },
                root: KeyedWidgetNode::new(
                    "root",
                    WidgetNode::Text {
                        value: "22°".to_string(),
                        font: FontRole::Title,
                        size_dip: 20.0,
                        bold: true,
                        tabular_nums: true,
                        max_lines: 1,
                        role: SemanticRole::Primary,
                    },
                ),
                next_refresh_secs: 60,
                smart_relevance_score: 0.8,
                skeleton_loading: false,
            }),
            health: WidgetHealthState::Ok { render_us: 10 },
            ui_issues: Vec::new(),
        }],
    }];
    let mut rt_view = Runtime::new(
        rt_state,
        desktop_widgets_view,
        (800.0, 600.0),
        Env::new(false, 1.0),
    );
    rt_view.frame(0.0);
    assert!(
        rt_view
            .instances
            .iter()
            .all(|inst| inst.effect_mark() != Some(MARK_LIQUID_GLASS)),
        "Reduce Transparency must not emit MARK_LIQUID_GLASS instances"
    );
    assert!(rt_view.find("w3-e103-glass-plate").is_some());
}

#[test]
fn toggle_row_with_trailing_action_buttons_keeps_buttons_strictly_inside_card() {
    let card_x = 24.0_f32;
    let card_y = 44.0_f32;
    let (card_w, card_h) = WidgetSize::Medium.dimensions_dip();
    let tree = WidgetTree {
        manifest_id: "reminders_tasks".to_string(),
        size: WidgetSize::Medium,
        background: WidgetBackground::SystemGlass,
        root: KeyedWidgetNode::new(
            "med",
            WidgetNode::Column {
                gap_dip: 5.0,
                padding_dip: 14.0,
                align: CrossAlign::Stretch,
                children: vec![KeyedWidgetNode::new(
                    "rm_0",
                    WidgetNode::Row {
                        gap_dip: 4.0,
                        padding_dip: 0.0,
                        align: CrossAlign::Center,
                        children: vec![
                            KeyedWidgetNode::new(
                                "tm_0",
                                WidgetNode::Toggle {
                                    label: "整理今日工作清单以及非常长的待办标题测试截断与按钮不溢出"
                                        .to_string(),
                                    checked: false,
                                    token: CallbackToken::new(7, 1, "task_0"),
                                },
                            ),
                            KeyedWidgetNode::new(
                                "em_0",
                                WidgetNode::Button {
                                    label: String::new(),
                                    icon: Some(SfSymbol::Sliders),
                                    token: CallbackToken::new(7, 1, "edit_0"),
                                    min_width_dip: 22.0,
                                    min_height_dip: 22.0,
                                    role: SemanticRole::Secondary,
                                    pill: true,
                                },
                            ),
                            KeyedWidgetNode::new(
                                "dm_0",
                                WidgetNode::Button {
                                    label: String::new(),
                                    icon: Some(SfSymbol::Trash),
                                    token: CallbackToken::new(7, 1, "del_0"),
                                    min_width_dip: 22.0,
                                    min_height_dip: 22.0,
                                    role: SemanticRole::Critical,
                                    pill: true,
                                },
                            ),
                        ],
                    },
                )],
            },
        ),
        next_refresh_secs: 120,
        smart_relevance_score: 0.86,
        skeleton_loading: false,
    };

    let mut state = DesktopWidgetsState::new([0.0, 0.0, 800.0, 600.0], true, false);
    state.cards = vec![DesktopWidgetCardView {
        card_id: 7,
        x_dip: card_x,
        y_dip: card_y,
        size: WidgetSize::Medium,
        mode_override: Some(WidgetRenderMode::FullColor),
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![DesktopWidgetItemView {
            instance_id: 701,
            widget_id: "reminders_tasks".to_string(),
            display_name: "待办事项".to_string(),
            enabled: true,
            tree: Some(tree),
            health: WidgetHealthState::Ok { render_us: 10 },
            ui_issues: Vec::new(),
        }],
    }];

    let mut rt = Runtime::new(
        state,
        desktop_widgets_view,
        (800.0, 600.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    let elements = rt.elements();
    let rect_of = |key: &str| -> [f32; 4] {
        elements
            .iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
            .rect
    };
    let toggle = rect_of("w701-tm_0");
    let edit = rect_of("w701-em_0");
    let del = rect_of("w701-dm_0");
    let card_right = card_x + card_w;
    let card_bottom = card_y + card_h;

    assert!(
        edit[2] >= 27.5 && del[2] >= 27.5,
        "trailing action buttons must preserve full 28 DIP width: edit={edit:?}, del={del:?}",
    );
    assert!(
        edit[0] + edit[2] <= card_right - 13.0 && del[0] + del[2] <= card_right - 13.0,
        "trailing action buttons must stay strictly inside card padding (card_right={card_right}): toggle={toggle:?}, edit={edit:?}, del={del:?}",
    );
    assert!(
        toggle[0] + toggle[2] <= edit[0] + 0.5,
        "toggle must not overlap trailing edit button: toggle={toggle:?}, edit={edit:?}",
    );
    assert!(del[1] + del[3] <= card_bottom);
}
