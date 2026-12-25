//! Desktop widget canvas Smart Stack motion, disabled-entry wheel cycling, locale-aware
//! calendar rendering, and WCAG AA contrast regression tests.

use std::time::Duration;

use feat_widgets::ui::{
    DesktopWidgetCardView, DesktopWidgetItemView, DesktopWidgetsState, approx_linear_to_srgb_rgb,
    desktop_widgets_poll, desktop_widgets_view, resolve_role_color, resolve_widget_palette,
    wcag_contrast_ratio,
};
use rune::{Env, Runtime, WheelEvent};
use shell_ui::UiLocale;
use shell_widget_ir::{
    FontRole, KeyedWidgetNode, SemanticRole, WidgetBackground, WidgetHealthState, WidgetNode,
    WidgetRenderMode, WidgetSize, WidgetTree,
};

fn sample_tree(widget_id: &str, size: WidgetSize, bg: WidgetBackground, label: &str) -> WidgetTree {
    WidgetTree {
        manifest_id: widget_id.to_string(),
        size,
        background: bg,
        next_refresh_secs: 60,
        smart_relevance_score: 0.85,
        skeleton_loading: false,
        root: KeyedWidgetNode::new(
            format!("{widget_id}-root"),
            WidgetNode::Text {
                value: label.to_string(),
                font: FontRole::Body,
                size_dip: 14.0,
                bold: true,
                tabular_nums: false,
                max_lines: 1,
                role: SemanticRole::Primary,
            },
        ),
    }
}

fn sample_entry(instance_id: u64, widget_id: &str, bg: WidgetBackground) -> DesktopWidgetItemView {
    DesktopWidgetItemView {
        instance_id,
        widget_id: widget_id.to_string(),
        display_name: widget_id.to_string(),
        enabled: true,
        tree: Some(sample_tree(widget_id, WidgetSize::Small, bg, widget_id)),
        health: WidgetHealthState::Ok { render_us: 120 },
        ui_issues: Vec::new(),
    }
}

fn sample_stack_card(active_index: usize) -> DesktopWidgetCardView {
    DesktopWidgetCardView {
        card_id: 1,
        x_dip: 40.0,
        y_dip: 48.0,
        size: WidgetSize::Small,
        mode_override: None,
        smart_rotate_enabled: false,
        active_index,
        entries: vec![
            sample_entry(
                101,
                "weather_air",
                WidgetBackground::Gradient {
                    from_rgb: [26, 82, 158],
                    to_rgb: [61, 140, 224],
                    angle_deg: 135.0,
                },
            ),
            sample_entry(
                102,
                "notes_quick",
                WidgetBackground::Gradient {
                    from_rgb: [82, 65, 18],
                    to_rgb: [43, 34, 16],
                    angle_deg: 160.0,
                },
            ),
            sample_entry(103, "clock_calendar", WidgetBackground::SystemGlass),
        ],
    }
}

#[test]
fn smart_stack_dots_smooth_hover_fade_in_out_and_zero_idle_wakeups() {
    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.sync_cards_preserving_motion(vec![sample_stack_card(0)]);
    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.poll = Some(desktop_widgets_poll);
    rt.frame(0.0);

    let card0 = rt.state.cards[0].clone();
    assert!(rt.state.stack_dots_alpha(&card0) <= 0.01);
    assert!(!rt.state.dots_visible_for(&card0));
    assert_eq!(rt.wake_deadline(), None);

    rt.pointer_move(110.0, 120.0);
    let mut saw_mid_fade_in = false;
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
        let alpha = rt.state.stack_dots_alpha(&card0);
        if alpha > 0.05 && alpha < 0.95 {
            saw_mid_fade_in = true;
        }
    }
    assert_eq!(rt.state.hovered_card_id, Some(1));
    assert!(
        saw_mid_fade_in,
        "dots fade-in must traverse intermediate opacity"
    );
    assert!(rt.state.stack_dots_alpha(&card0) >= 0.98);
    assert!(rt.state.dots_visible_for(&card0));
    assert_eq!(
        rt.wake_deadline(),
        None,
        "settled hover emits zero idle wakeups"
    );

    rt.pointer_move(600.0, 600.0);
    let mut saw_mid_fade_out = false;
    for _ in 0..50 {
        rt.frame(1.0 / 60.0);
        let alpha = rt.state.stack_dots_alpha(&card0);
        if alpha > 0.05 && alpha < 0.95 {
            saw_mid_fade_out = true;
        }
    }
    assert_eq!(rt.state.hovered_card_id, None);
    assert!(
        saw_mid_fade_out,
        "dots fade-out must traverse intermediate opacity"
    );
    assert!(rt.state.stack_dots_alpha(&card0) <= 0.01);
    assert!(!rt.state.dots_visible_for(&card0));
    assert_eq!(
        rt.wake_deadline(),
        None,
        "settled rest emits zero idle wakeups"
    );
}

#[test]
fn smart_stack_dual_layer_relay_and_reduce_motion() {
    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.sync_cards_preserving_motion(vec![sample_stack_card(0)]);
    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.poll = Some(desktop_widgets_poll);
    rt.frame(0.0);

    rt.update(|s, tx| {
        s.sync_cards_preserving_motion(vec![sample_stack_card(1)]);
        tx.wake_after(Duration::ZERO);
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    let tr = rt
        .state
        .stack_relay_transitions
        .get(&1)
        .expect("relay transition active mid-slide");
    assert!(tr.spring.pos > 0.0 && tr.spring.pos < 1.0);
    assert!(rt.presented("w1-chrome-body").is_some());
    assert!(rt.presented("w1-relay-out").is_some());
    assert!(rt.presented("w1-relay-in").is_some());
    let (_, out_y) = rt.find("w1-relay-out").expect("relay out pos");
    let (_, in_y) = rt.find("w1-relay-in").expect("relay in pos");
    assert!(
        (out_y - in_y).abs() > 1.0,
        "relay faces should be offset vertically"
    );

    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.stack_relay_transitions.contains_key(&1));
    assert_eq!(rt.wake_deadline(), None);

    rt.update(|s, _| {
        s.reduce_motion = true;
        s.sync_cards_preserving_motion(vec![sample_stack_card(2)]);
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.stack_relay_transitions.contains_key(&1));
    assert!(rt.presented("w1-relay-out").is_none());
    assert!(rt.presented("w1-relay-in").is_none());
}

#[test]
fn calendar_grid_on_desktop_canvas_respects_locale() {
    let cal_tree = WidgetTree {
        manifest_id: "clock_calendar".to_string(),
        size: WidgetSize::Medium,
        background: WidgetBackground::SystemGlass,
        next_refresh_secs: 60,
        smart_relevance_score: 0.9,
        skeleton_loading: false,
        root: KeyedWidgetNode::new(
            "cal",
            WidgetNode::CalendarGrid {
                year: 2026,
                month: 12,
                today: 10,
                first_weekday_sun0: 2,
                days_in_month: 31,
                compact: false,
            },
        ),
    };
    let card = DesktopWidgetCardView {
        card_id: 1,
        x_dip: 24.0,
        y_dip: 24.0,
        size: WidgetSize::Medium,
        mode_override: None,
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![DesktopWidgetItemView {
            instance_id: 1,
            widget_id: "clock_calendar".to_string(),
            display_name: "Calendar".to_string(),
            enabled: true,
            tree: Some(cal_tree),
            health: WidgetHealthState::Ok { render_us: 100 },
            ui_issues: Vec::new(),
        }],
    };
    let mut dw = DesktopWidgetsState::new([0.0, 0.0, 640.0, 480.0], true, false);
    dw.cards = vec![card];
    let mut rt = Runtime::new(dw, desktop_widgets_view, (640.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let zh_texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(zh_texts.iter().any(|t| t == "日") && zh_texts.iter().any(|t| t == "六"));

    let mut dw_en = DesktopWidgetsState::new([0.0, 0.0, 640.0, 480.0], true, false);
    dw_en.locale = UiLocale::EnUs;
    dw_en.cards = rt.state.cards.clone();
    let mut rt_en = Runtime::new(
        dw_en,
        desktop_widgets_view,
        (640.0, 480.0),
        Env::new(true, 1.0),
    );
    rt_en.frame(0.0);
    let en_texts: Vec<String> = rt_en
        .elements()
        .iter()
        .filter_map(|e| e.text.clone())
        .collect();
    assert!(en_texts.iter().any(|t| t == "M") && en_texts.iter().any(|t| t == "W"));
    assert!(!en_texts.iter().any(|t| t == "日"));
}

#[test]
fn disabled_smart_stack_entries_skipped_by_active_entry_wheel_and_dots() {
    let mut card = sample_stack_card(1);
    card.entries[1].enabled = false;
    assert!(card.is_stack(), "disabled entries keep stack editor accessible");
    assert_eq!(card.enabled_entry_indices(), vec![0, 2]);
    assert_eq!(card.effective_active_index(), Some(2));
    assert_eq!(card.active_entry().expect("active entry").instance_id, 103);

    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.sync_cards_preserving_motion(vec![card]);
    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.poll = Some(desktop_widgets_poll);
    rt.frame(0.0);

    rt.pointer_move(100.0, 100.0);
    for _ in 0..36 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.presented("w1-chrome-dot-0").is_some());
    assert!(
        rt.presented("w1-chrome-dot-1").is_none(),
        "disabled page must not render dot"
    );
    assert!(rt.presented("w1-chrome-dot-2").is_some());

    rt.wheel_event(WheelEvent::new(0.0, -120.0).at(100.0, 100.0));
    rt.frame(0.20);
    assert_eq!(rt.state.cards[0].effective_active_index(), Some(0));

    rt.wheel_event(WheelEvent::new(0.0, -120.0).at(100.0, 100.0));
    rt.frame(0.20);
    assert_eq!(rt.state.cards[0].effective_active_index(), Some(2));

    rt.update(|s, _| {
        s.cards[0].entries[2].enabled = false;
    });
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.cards[0].is_stack());
    assert!(!rt.state.cards[0].has_multiple_enabled_pages());
    assert!(!rt.state.dots_visible_for(&rt.state.cards[0]));
}

#[test]
fn four_render_modes_guarantee_wcag_aa_foreground_contrast_across_dark_and_light() {
    let backgrounds = [
        WidgetBackground::SystemGlass,
        WidgetBackground::Gradient {
            from_rgb: [26, 82, 158],
            to_rgb: [61, 140, 224],
            angle_deg: 135.0,
        },
    ];
    let modes = [
        WidgetRenderMode::FullColor,
        WidgetRenderMode::Vibrant,
        WidgetRenderMode::Clear,
        WidgetRenderMode::Tinted,
    ];
    let roles = [
        SemanticRole::Primary,
        SemanticRole::Secondary,
        SemanticRole::Accent,
        SemanticRole::Positive,
        SemanticRole::Warning,
        SemanticRole::Critical,
    ];

    for bg in &backgrounds {
        for mode in modes {
            for dark in [true, false] {
                let palette = resolve_widget_palette(bg, mode, dark, false, false, false);
                for role in roles {
                    let fg = resolve_role_color(&palette, role, dark);
                    let fg_rgb = approx_linear_to_srgb_rgb(fg);
                    let ratio = wcag_contrast_ratio(fg_rgb, palette.effective_bg_rgb);
                    assert!(
                        ratio >= 4.5,
                        "mode={mode:?} dark={dark} bg={bg:?} role={role:?} fg={fg_rgb:?} bg_rgb={:?} ratio={ratio:.2}",
                        palette.effective_bg_rgb
                    );
                }
            }
        }
    }
}
