//! Unit tests for `DesktopWidgetsState`, zero-idle poll scheduling, spring convergence,
//! skeleton loading transitions, and pointer hover cleanup.

use std::time::Duration;

use rune::{Env, Runtime};
use shell_widget_ir::{
    KeyedWidgetNode, WidgetBackground, WidgetHealthState, WidgetNode, WidgetSize, WidgetTree,
};

use super::{
    DesktopWidgetCardView, DesktopWidgetItemView, DesktopWidgetsState, desktop_widgets_poll,
    desktop_widgets_view,
};

fn make_clock_card(sweep_seconds: bool, x_dip: f32) -> DesktopWidgetCardView {
    let tree = WidgetTree {
        manifest_id: "clock_calendar".to_string(),
        size: WidgetSize::Small,
        background: WidgetBackground::SystemGlass,
        next_refresh_secs: 60,
        smart_relevance_score: 0.85,
        skeleton_loading: false,
        root: KeyedWidgetNode::new(
            "clk",
            WidgetNode::AnalogClock {
                hour: 10,
                minute: 30,
                second: 15,
                diameter_dip: 120.0,
                show_seconds: true,
                dial_style: "auto".to_string(),
                sweep_seconds,
                live: true,
            },
        ),
    };
    let entry = DesktopWidgetItemView {
        instance_id: 1,
        widget_id: "clock_calendar".to_string(),
        display_name: "时钟".to_string(),
        enabled: true,
        tree: Some(tree),
        health: WidgetHealthState::Ok { render_us: 100 },
        ui_issues: Vec::new(),
    };
    DesktopWidgetCardView {
        card_id: 1,
        x_dip,
        y_dip: 48.0,
        size: WidgetSize::Small,
        mode_override: None,
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![entry],
    }
}

#[test]
fn poll_wakes_on_vsync_for_sweep_clock_1hz_for_tick_and_sleeps_when_idle() {
    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.clock_live_enabled = true;
    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.poll = Some(desktop_widgets_poll);
    rt.frame(0.0);
    assert_eq!(rt.wake_deadline(), None);

    rt.update(|s, tx| {
        s.sync_cards_preserving_motion(vec![make_clock_card(true, 40.0)]);
        tx.wake_after(Duration::ZERO);
    });
    rt.frame(1.0 / 60.0);
    rt.frame(0.0);
    let sweep_due = rt
        .wake_deadline()
        .expect("sweep clock schedules ~30fps wake");
    let sweep_delta = sweep_due - rt.clock;
    assert!(
        (0.030..=0.036).contains(&sweep_delta),
        "expected ~33ms sweep wake delta, got {sweep_delta:.4}s"
    );
    assert!(rt.state.live_clock_secs_of_day.is_some());

    rt.update(|s, _| {
        assert!(s.set_occluded(true));
        assert!(!s.set_occluded(true));
    });
    rt.frame(0.05);
    assert_eq!(
        rt.wake_deadline(),
        None,
        "occluded sweep clock suspends to 0 fps"
    );
    assert_eq!(rt.state.live_clock_secs_of_day, None);

    rt.update(|s, _| {
        assert!(s.set_occluded(false));
    });
    rt.frame(0.05);
    assert!(rt.wake_deadline().is_some(), "uncovering resumes sweep clock");

    rt.update(|s, _| {
        s.sync_cards_preserving_motion(vec![make_clock_card(false, 40.0)]);
    });
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    let tick_due = rt.wake_deadline().expect("tick clock schedules 1Hz wake");
    assert!(tick_due >= rt.clock);
    assert!(tick_due <= rt.clock + 1.05);

    rt.update(|s, _| {
        s.aod_mode = true;
    });
    rt.frame(1.1);
    assert_eq!(rt.wake_deadline(), None);
    assert_eq!(rt.state.live_clock_secs_of_day, None);
}

#[test]
fn card_position_spring_converges_cleanly_to_new_target() {
    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.sync_cards_preserving_motion(vec![make_clock_card(false, 40.0)]);
    st.sync_cards_preserving_motion(vec![make_clock_card(false, 220.0)]);
    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.poll = Some(desktop_widgets_poll);

    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    let sp = rt
        .state
        .card_pos_springs
        .get(&1)
        .expect("card pos spring exists");
    assert!((sp.0.pos - 220.0).abs() < 1.0);
}

#[test]
fn skeleton_screen_covers_loading_and_mismatch_without_hover_gear() {
    let make_card = |tree: Option<WidgetTree>, size: WidgetSize| DesktopWidgetCardView {
        card_id: 7,
        x_dip: 24.0,
        y_dip: 44.0,
        size,
        mode_override: None,
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![DesktopWidgetItemView {
            instance_id: 70,
            widget_id: "weather_air".to_string(),
            display_name: "天气".to_string(),
            enabled: true,
            tree,
            health: WidgetHealthState::Ok { render_us: 10 },
            ui_issues: Vec::new(),
        }],
    };

    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.hovered_card_id = Some(7);
    st.sync_cards_preserving_motion(vec![make_card(None, WidgetSize::Medium)]);
    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.poll = Some(desktop_widgets_poll);
    rt.frame(0.016);
    assert!(
        rt.find("w70-skeleton-root").is_some(),
        "unhydrated card must render skeleton"
    );
    assert!(
        rt.find("w7-chrome-settings").is_none(),
        "floating hover gear button must be removed"
    );
    assert!(
        rt.wake_deadline().is_some_and(|d| d <= rt.clock + 0.025),
        "shimmer wakes on VSync"
    );

    let mismatched = make_clock_card(false, 24.0).entries[0].tree.clone();
    rt.update(|s, _| s.sync_cards_preserving_motion(vec![make_card(mismatched, WidgetSize::Medium)]));
    rt.frame(0.016);
    assert!(
        rt.find("w70-skeleton-root").is_some(),
        "mismatched resize tree shows skeleton"
    );

    let mut explicit_skel = make_clock_card(false, 24.0).entries[0].tree.clone().unwrap();
    explicit_skel.size = WidgetSize::Medium;
    explicit_skel.skeleton_loading = true;
    rt.update(|s, _| {
        s.sync_cards_preserving_motion(vec![make_card(Some(explicit_skel.clone()), WidgetSize::Medium)])
    });
    rt.frame(0.016);
    assert!(
        rt.find("w70-skeleton-root").is_some(),
        "skeleton_loading tree renders skeleton"
    );

    explicit_skel.skeleton_loading = false;
    rt.update(|s, _| {
        s.sync_cards_preserving_motion(vec![make_card(Some(explicit_skel), WidgetSize::Medium)])
    });
    for _ in 0..4 {
        rt.frame(0.05);
    }
    assert!(
        rt.find("w70-skeleton-root").is_none(),
        "hydrated card replaces skeleton"
    );
    assert!(
        rt.find("w70-clk").is_some(),
        "hydrated clock widget becomes live"
    );
    assert_eq!(
        rt.wake_deadline(),
        None,
        "idle hydrated static card causes zero wakeups"
    );
}

#[test]
fn clear_pointer_hover_resets_dots_and_bridges_dot_gap() {
    let mut stack = make_clock_card(false, 24.0);
    let mut second = stack.entries[0].clone();
    second.instance_id = 2;
    stack.entries.push(second);

    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.sync_cards_preserving_motion(vec![stack]);
    st.hovered_card_id = Some(1);
    st.dots_visible_until.insert(1, 5.0);
    st.stack_dots_opacity.get_mut(&1).unwrap().snap_to(1.0);

    let rects = st.compute_hit_rects_dip();
    assert_eq!(rects.len(), 2);
    assert!(
        rects[1][0] <= rects[0][0] + rects[0][2],
        "dot hit rect must bridge gap from card right edge"
    );

    assert!(st.clear_pointer_hover());
    assert!(!st.clear_pointer_hover());
    assert_eq!(st.hovered_card_id, None);
    assert_eq!(st.dots_hovered_card_id, None);
    assert!(!st.dots_visible_until.contains_key(&1));
    assert_eq!(st.stack_dots_opacity.get(&1).unwrap().target, 0.0);
}
