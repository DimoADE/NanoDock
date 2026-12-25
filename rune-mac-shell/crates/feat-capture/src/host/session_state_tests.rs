//! Unit tests for [`ShotSessionState`] selection, polyline, direct-pick drag, and multi-monitor snap.

use std::sync::{Arc, Mutex};

use nano_config::NanoShotPreferences;
use shell_capture::{AnnotationItem, CapturedMonitor, RgbaBuffer, SelectionRect, VirtualCanvas};
use shell_win32::{ScreenRectPx, VisibleWindowRect};

use crate::ui::{ShotPhase, ShotToolKind};

use super::session_state::ShotSessionState;

fn test_canvas() -> VirtualCanvas {
    VirtualCanvas::from_monitors(vec![CapturedMonitor {
        hmonitor: 1,
        origin_x: 0,
        origin_y: 0,
        width: 1280,
        height: 720,
        dpi: 96,
        scale: 1.0,
        is_primary: true,
        image: RgbaBuffer::new_filled(1280, 720, [30, 40, 50, 255]),
    }])
}

#[test]
fn releasing_selection_enters_annotating_for_toolbar_instead_of_auto_finishing() {
    let prefs = NanoShotPreferences {
        finish_on_release: true,
        ..NanoShotPreferences::default()
    };
    let mut st = ShotSessionState::new(
        test_canvas(),
        Vec::new(),
        Arc::new(Mutex::new(Vec::new())),
        prefs,
        None,
        None,
        Vec::new(),
        None,
        None,
        false,
    );
    assert_eq!(st.phase, ShotPhase::Selecting);
    st.on_pointer_down(0, 100.0, 120.0);
    st.on_pointer_move(0, 420.0, 360.0);
    let up = st.on_pointer_up();
    assert!(!up.finish_immediately);
    assert_eq!(st.phase, ShotPhase::Annotating);
    assert!(st.selection.is_some());
}

#[test]
fn esc_finish_active_polyline_commits_segments_and_returns_to_idle() {
    let mut st = ShotSessionState::new(
        test_canvas(),
        Vec::new(),
        Arc::new(Mutex::new(Vec::new())),
        NanoShotPreferences::default(),
        Some(SelectionRect::new(100, 100, 500, 400)),
        None,
        Vec::new(),
        None,
        None,
        false,
    );
    st.active_tool = ShotToolKind::Polyline;
    assert!(st.on_pointer_down(0, 140.0, 140.0));
    assert!(st.is_drawing_polyline());
    let _ = st.on_pointer_move(0, 220.0, 180.0);
    assert!(st.on_pointer_down(0, 220.0, 180.0));
    let _ = st.on_pointer_move(0, 300.0, 240.0);
    assert!(st.on_pointer_down(0, 300.0, 240.0));
    let _ = st.on_pointer_move(0, 340.0, 260.0);

    assert!(st.finish_active_polyline());
    assert!(!st.is_drawing_polyline());
    assert_eq!(st.doc.items().len(), 1);
    assert!(!st.finish_active_polyline());
}

#[test]
fn drawn_shapes_can_be_selected_and_dragged_even_with_shape_tool_active() {
    let mut st = ShotSessionState::new(
        test_canvas(),
        Vec::new(),
        Arc::new(Mutex::new(Vec::new())),
        NanoShotPreferences::default(),
        Some(SelectionRect::new(100, 100, 700, 500)),
        None,
        Vec::new(),
        None,
        None,
        false,
    );
    st.active_tool = ShotToolKind::Rectangle;
    assert!(st.on_pointer_down(0, 150.0, 150.0));
    let _ = st.on_pointer_move(0, 250.0, 230.0);
    let up = st.on_pointer_up();
    assert!(up.annotations_changed);
    assert_eq!(st.doc.items().len(), 1);
    let rect_id = st.selected_annotation_id.expect("rect should be selected");

    assert!(st.on_pointer_down(0, 200.0, 150.0));
    assert!(st.is_dragging_annotation());
    let mv = st.on_pointer_move(0, 240.0, 180.0);
    assert!(mv.annotations_changed);
    let up2 = st.on_pointer_up();
    assert!(up2.annotations_changed);
    assert_eq!(st.doc.items().len(), 1);
    assert_eq!(st.selected_annotation_id, Some(rect_id));
    if let AnnotationItem::Rectangle { rect, .. } = &st.doc.items()[0] {
        let n = rect.normalized();
        assert!((n.x - 90.0).abs() < 1.0);
        assert!((n.y - 80.0).abs() < 1.0);
    } else {
        panic!("expected rectangle");
    }
}

#[test]
fn pointer_hover_snap_and_resize_work_across_scaled_multi_monitor_without_cloning_canvas() {
    let canvas = VirtualCanvas::from_monitors(vec![
        CapturedMonitor {
            hmonitor: 101,
            origin_x: -1920,
            origin_y: 0,
            width: 1920,
            height: 1080,
            dpi: 96,
            scale: 1.0,
            is_primary: false,
            image: RgbaBuffer::new_filled(1920, 1080, [10, 20, 30, 255]),
        },
        CapturedMonitor {
            hmonitor: 202,
            origin_x: 0,
            origin_y: 0,
            width: 1500,
            height: 900,
            dpi: 144,
            scale: 1.5,
            is_primary: true,
            image: RgbaBuffer::new_filled(1500, 900, [40, 80, 120, 255]),
        },
    ]);
    let ptr_before = canvas.monitors[1].image.pixels.as_ptr();
    let win_rects = vec![VisibleWindowRect {
        hwnd: 55,
        title: "Demo Window".into(),
        rect: ScreenRectPx::new(150, 90, 750, 540),
    }];
    let mut st = ShotSessionState::new(
        canvas,
        win_rects,
        Arc::new(Mutex::new(Vec::new())),
        NanoShotPreferences::default(),
        None,
        None,
        Vec::new(),
        None,
        None,
        false,
    );

    let mv = st.on_pointer_move(1, 200.0, 120.0);
    assert!(mv.snap_changed);
    assert_eq!(st.snap_monitor_hmon, Some(202));
    assert_eq!(st.snap_rect_phys, Some(SelectionRect::new(150, 90, 750, 540)));
    assert_eq!(st.snap_title, "Demo Window");
    assert!(mv.loupe_sample.is_some());

    let _ = st.toggle_snap_mode();
    assert_eq!(st.snap_rect_phys, Some(SelectionRect::new(150, 90, 750, 540)));

    st.on_pointer_down(1, 200.0, 120.0);
    let up = st.on_pointer_up();
    assert!(up.selection_changed);
    assert_eq!(st.phase, ShotPhase::Annotating);
    assert_eq!(st.selection, Some(SelectionRect::new(150, 90, 750, 540)));

    st.on_pointer_down(1, 500.0, 360.0);
    let resize_mv = st.on_pointer_move(1, 600.0, 420.0);
    assert!(resize_mv.selection_changed);
    st.on_pointer_up();
    assert_eq!(st.selection, Some(SelectionRect::new(150, 90, 900, 630)));

    assert!(!st.on_pointer_down(99, 10.0, 10.0));
    assert_eq!(st.canvas.monitors[1].image.pixels.as_ptr(), ptr_before);
}
