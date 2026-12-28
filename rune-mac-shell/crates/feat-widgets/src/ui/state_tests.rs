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

#[test]
fn photo_cache_evicts_oldest_entries_beyond_12_entry_cap() {
    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    let rgba = vec![255u8; 4 * 4 * 4];
    for i in 0..16 {
        st.set_photo_rgba(format!("C:/photos/img_{i}.png"), 4, 4, rgba.clone());
    }
    assert_eq!(st.photo_cache.len(), 12);
    assert_eq!(st.photo_cache_order.len(), 12);
    for i in 0..4 {
        assert!(!st.photo_cache.contains_key(&format!("C:/photos/img_{i}.png")));
    }
    for i in 4..16 {
        assert!(st.photo_cache.contains_key(&format!("C:/photos/img_{i}.png")));
    }
}

#[test]
fn coordinate_roundtrip_and_hit_backdrop_regions_respect_canvas_origin_dip() {
    let mut card = make_clock_card(false, 420.0);
    card.y_dip = 180.0;

    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1920.0, 1080.0], true, false);
    st.canvas_origin_dip = [380.0, 140.0];
    st.canvas_size_dip = [244.0, 244.0];
    st.sync_cards_preserving_motion(vec![card]);

    let (sx, sy) = st.work_to_surface_dip(420.0, 180.0);
    assert!((sx - 40.0).abs() < 1e-4);
    assert!((sy - 40.0).abs() < 1e-4);
    let (wx, wy) = st.surface_to_work_dip(sx, sy);
    assert!((wx - 420.0).abs() < 1e-4);
    assert!((wy - 180.0).abs() < 1e-4);

    let hits = st.compute_hit_rects_dip();
    assert_eq!(hits.len(), 1);
    assert!((hits[0][0] - 40.0).abs() < 1e-4);
    assert!((hits[0][1] - 40.0).abs() < 1e-4);

    let backdrops = st.compute_backdrop_regions();
    assert_eq!(backdrops.len(), 1);
    assert!((backdrops[0].0[0] - 40.0).abs() < 1e-4);
    assert!((backdrops[0].0[1] - 40.0).abs() < 1e-4);
}

#[test]
fn live_surface_wake_pins_canvas_origin_to_actual_hwnd_rect_without_drift() {
    let mut card = make_clock_card(false, 600.0);
    card.y_dip = 300.0;

    let wake = shell_compositor::DesktopWidgetsSurfaceWakeHandle::new(1.5);
    let tight_rect = shell_compositor::RectPx::new(840, 390, 1206, 756); // (560, 260) @ 1.5x
    wake.set_live_rect_px(Some(tight_rect));

    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1920.0, 1080.0], true, false);
    st.bind_live_surface_wake(wake.clone(), (0, 0));
    st.sync_cards_preserving_motion(vec![card]);

    // Even if stored `canvas_origin_dip` is stale (`[0, 0]`), live HWND rect keeps card pinned at (40, 40).
    st.canvas_origin_dip = [0.0, 0.0];
    assert_eq!(st.effective_canvas_origin_dip(), [560.0, 260.0]);
    let (sx, sy) = st.work_to_surface_dip(600.0, 300.0);
    assert!((sx - 40.0).abs() < 1e-4);
    assert!((sy - 40.0).abs() < 1e-4);

    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (244.0, 244.0),
        Env::new(true, 1.5),
    );
    rt.poll = Some(desktop_widgets_poll);
    rt.frame(0.016);
    assert_eq!(rt.state.canvas_origin_dip, [560.0, 260.0]);

    // Once `SetWindowPos` expands the HWND to full work area (`WM_WINDOWPOSCHANGED`),
    // coordinates immediately track `(0, 0)` and `poll` marks the frame dirty.
    wake.set_live_rect_px(Some(shell_compositor::RectPx::new(0, 0, 2880, 1620)));
    assert_eq!(rt.state.effective_canvas_origin_dip(), [0.0, 0.0]);
    let (ex, ey) = rt.state.work_to_surface_dip(600.0, 300.0);
    assert!((ex - 600.0).abs() < 1e-4);
    assert!((ey - 300.0).abs() < 1e-4);
    rt.frame(0.016);
    assert_eq!(rt.state.canvas_origin_dip, [0.0, 0.0]);
    assert_eq!(rt.state.canvas_size_dip, [1920.0, 1080.0]);

    // Shrinking back to tight bounds immediately realigns to `(40, 40)`.
    wake.set_live_rect_px(Some(tight_rect));
    rt.frame(0.016);
    assert_eq!(rt.state.canvas_origin_dip, [560.0, 260.0]);
    assert_eq!(rt.state.canvas_size_dip, [244.0, 244.0]);
}

#[test]
fn drag_settle_waits_for_position_spring_and_cooldown_before_contracting() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let settled_calls = Arc::new(AtomicUsize::new(0));
    let settled_calls_cb = Arc::clone(&settled_calls);

    let mut st = DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false);
    st.callbacks.on_card_drag_settled = Some(Arc::new(move || {
        settled_calls_cb.fetch_add(1, Ordering::AcqRel);
    }));
    st.sync_cards_preserving_motion(vec![make_clock_card(false, 40.0)]);
    st.sync_cards_preserving_motion(vec![make_clock_card(false, 220.0)]);
    st.drag_contract_pending = true;

    let mut rt = Runtime::new(
        st,
        desktop_widgets_view,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.poll = Some(desktop_widgets_poll);

    // While grid-snap spring is actively moving, surface must stay expanded (0 settle calls).
    rt.frame(0.016);
    assert!(rt.state.has_active_card_position_motion());
    assert_eq!(settled_calls.load(Ordering::Acquire), 0);

    // Advance until spring finishes settling; cooldown timer should be armed, not yet fired.
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
        if !rt.state.has_active_card_position_motion() {
            break;
        }
    }
    assert!(!rt.state.has_active_card_position_motion());
    assert_eq!(settled_calls.load(Ordering::Acquire), 0);
    assert!(
        rt.wake_deadline().is_some(),
        "post-drag cooldown must schedule an exact wake deadline"
    );

    // Advance past the 0.45s grace window -> settle callback fires exactly once.
    rt.frame(0.5);
    assert_eq!(settled_calls.load(Ordering::Acquire), 1);
    assert!(!rt.state.drag_contract_pending);

    // Extra ticks never re-fire.
    rt.frame(1.0);
    assert_eq!(settled_calls.load(Ordering::Acquire), 1);
}
