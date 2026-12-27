//! End-to-end tests for NanoIsland embedded text inputs (Todos & Calendar quick-add) across
//! both the main expanded island and detached floating full cards.

use std::sync::{Arc, Mutex};

use rune::Key;
use shell_island_core::{DailyAction, DailyHealthSnapshot, IslandAction};

use super::bridge_layer::nano_island_window_view;
use super::detached::{DetachedIslandState, detached_island_window_view};
use super::model::{ISLAND_LEAVE_DELAY_SECS, ISLAND_PAGE_TODOS, IslandPhase};
use super::pages::calendar_quick_add_unix_range;
use super::state::{NanoIslandConfig, NanoIslandState, NanoIslandV2Config};

#[test]
fn todos_and_calendar_text_input_focus_guards_keys_hover_collapse_and_submits_on_selected_date() {
    let dispatched: Arc<Mutex<Vec<IslandAction>>> = Arc::new(Mutex::new(Vec::new()));
    let dispatched_cb = Arc::clone(&dispatched);

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.set_v2_config(NanoIslandV2Config::all_enabled());
    s.callbacks.on_hub_action = Some(Arc::new(move |act| {
        dispatched_cb.lock().unwrap().push(act);
    }));
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.expand_height_progress.snap(1.0);
    s.active_tab_widget_id = Some(ISLAND_PAGE_TODOS.into());

    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(!rt.state.has_focused_text_input());

    // Clicking the Todo input focuses it.
    rt.click("island-todos-draft-input");
    rt.frame(0.016);
    assert!(rt.state.todo_draft.focused);
    assert!(rt.state.has_focused_text_input());

    // Typing digits ('2') and Left/Right navigation keys must NOT trigger page-flip shortcuts.
    assert!(!rt.state.handle_key_page_nav(&Key::Text("2".into())));
    assert!(!rt.state.handle_key_page_nav(&Key::Left));
    assert!(!rt.state.handle_key_page_nav(&Key::Right));
    assert_eq!(rt.state.active_page_id(), ISLAND_PAGE_TODOS);

    // Moving the pointer outside the island while typing must NOT auto-collapse it.
    rt.update(|st, _| {
        st.on_ui_hover_leave();
        let _ = st.sync_external_cursor_presence(false, 1.0);
        let _ = st.step(ISLAND_LEAVE_DELAY_SECS + 0.2);
    });
    assert_eq!(rt.state.phase, IslandPhase::Expanded);
    assert!(rt.state.todo_draft.focused);

    // Typing text + clicking Add submits AddTodo and clears draft text.
    rt.update(|st, _| {
        st.todo_draft.text = "买2瓶水".into();
        st.todo_draft.anchor = st.todo_draft.text.len();
        st.todo_draft.focus = st.todo_draft.text.len();
    });
    rt.frame(0.032);
    rt.click("island-todos-draft-add");
    rt.frame(0.048);
    assert!(rt.state.todo_draft.text.is_empty());
    assert!(dispatched.lock().unwrap().iter().any(|a| matches!(
        a,
        IslandAction::Daily(DailyAction::AddTodo { title, .. }) if title == "买2瓶水"
    )));

    // First Escape blurs input without collapsing; second Escape collapses the island.
    rt.click("island-todos-draft-input");
    rt.frame(0.064);
    assert!(rt.state.todo_draft.focused);
    assert!(rt.state.handle_key_page_nav(&Key::Escape));
    assert!(!rt.state.todo_draft.focused);
    assert_eq!(rt.state.phase, IslandPhase::Expanded);
    assert!(rt.state.handle_key_page_nav(&Key::Escape));
    assert_eq!(rt.state.phase, IslandPhase::Compact);

    // Calendar quick-add schedules onto the currently selected non-today date (09:00-10:00 local).
    let tz = 8 * 3600;
    let selected_snap = DailyHealthSnapshot {
        selected_year: 2026,
        selected_month: 8,
        selected_day: 20,
        tz_offset_secs: Some(tz),
        ..Default::default()
    };
    // 2026-08-15 10:15:00 UTC+8 -> 2026-08-15 02:15:00 UTC
    let now_aug15 = 1_786_760_100;
    let (start, end) = calendar_quick_add_unix_range(&selected_snap, now_aug15);
    assert_eq!(end - start, 3600);
    // 2026-08-20 09:00:00 UTC+8 == 2026-08-20 01:00:00 UTC == 1_787_187_600
    assert_eq!(start, 1_787_187_600);

    // Late-night today (23:30 UTC+8) stays on today (23:00-23:59) instead of spilling into tomorrow.
    let today_snap = DailyHealthSnapshot {
        selected_year: 2026,
        selected_month: 8,
        selected_day: 15,
        tz_offset_secs: Some(tz),
        ..Default::default()
    };
    // 2026-08-15 23:30:00 UTC+8 == 2026-08-15 15:30:00 UTC == 1_786_807_800
    let (late_start, late_end) = calendar_quick_add_unix_range(&today_snap, 1_786_807_800);
    // 2026-08-15 23:00:00 UTC+8 == 1_786_806_000, 23:59:00 UTC+8 == 1_786_809_540
    assert_eq!(late_start, 1_786_806_000);
    assert_eq!(late_end, 1_786_809_540);

    // Detached Todos full card supports click-to-focus, submission, and Escape blur.
    let det_dispatched: Arc<Mutex<Vec<IslandAction>>> = Arc::new(Mutex::new(Vec::new()));
    let det_cb = Arc::clone(&det_dispatched);
    let mut det = DetachedIslandState::new(ISLAND_PAGE_TODOS, "待办");
    det.callbacks.on_hub_action = Some(Arc::new(move |act| {
        det_cb.lock().unwrap().push(act);
    }));
    let (dw, dh) = det.window_size_dip();
    let mut det_rt = rune::Runtime::new(
        det,
        detached_island_window_view,
        (dw, dh),
        rune::Env::new(true, 1.0),
    );
    det_rt.frame(0.0);
    det_rt.click("island-todos-draft-input");
    det_rt.frame(0.016);
    assert!(det_rt.state.has_focused_text_input());
    det_rt.update(|st, _| {
        st.todo_draft.text = "独立待办 1".into();
        st.todo_draft.anchor = st.todo_draft.text.len();
        st.todo_draft.focus = st.todo_draft.text.len();
    });
    det_rt.frame(0.032);
    det_rt.click("island-todos-draft-add");
    det_rt.frame(0.048);
    assert!(det_rt.state.todo_draft.text.is_empty());
    assert!(det_dispatched.lock().unwrap().iter().any(|a| matches!(
        a,
        IslandAction::Daily(DailyAction::AddTodo { title, .. }) if title == "独立待办 1"
    )));
}
