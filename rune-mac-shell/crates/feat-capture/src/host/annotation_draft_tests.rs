//! Unit tests for annotation style synchronization and live property mutation.

use std::sync::{Arc, Mutex};

use nano_config::NanoShotPreferences;
use shell_capture::{
    AnnotationItem, AnnotationStyle, CapturedMonitor, PointF, RectF, RgbaBuffer, RgbaColor,
    SelectionRect, VirtualCanvas,
};

use crate::ui::ShotToolKind;

use super::annotation_draft::SelectedStyleChange;
use super::session_state::ShotSessionState;

fn make_session(scale: f32, items: Vec<AnnotationItem>) -> ShotSessionState {
    let canvas = VirtualCanvas::from_monitors(vec![CapturedMonitor {
        hmonitor: 1,
        origin_x: 0,
        origin_y: 0,
        width: 1280,
        height: 720,
        dpi: (96.0 * scale) as u32,
        scale,
        is_primary: true,
        image: RgbaBuffer::new_filled(1280, 720, [20, 30, 40, 255]),
    }]);
    ShotSessionState::new(
        canvas,
        Vec::new(),
        Arc::new(Mutex::new(Vec::new())),
        NanoShotPreferences::default(),
        Some(SelectionRect::new(100, 100, 900, 600)),
        None,
        items,
        None,
        None,
        true,
    )
}

#[test]
fn selecting_existing_annotations_echoes_tool_and_all_style_attributes() {
    let custom = RgbaColor::rgba(12, 180, 210, 200);
    let items = vec![
        AnnotationItem::Rectangle {
            id: 1,
            rect: RectF::new(50.0, 50.0, 120.0, 80.0),
            style: AnnotationStyle {
                color: RgbaColor::MACOS_BLUE,
                stroke_width: 9.0,
                filled: true,
                corner_radius: 36.0,
                line_style: 3,
                ..AnnotationStyle::default()
            },
        },
        AnnotationItem::Arrow {
            id: 2,
            start: PointF::new(250.0, 80.0),
            end: PointF::new(380.0, 80.0),
            style: AnnotationStyle {
                color: custom,
                stroke_width: 3.0,
                arrow_style: 5,
                ..AnnotationStyle::default()
            },
        },
        AnnotationItem::StepMarker {
            id: 3,
            center: PointF::new(450.0, 120.0),
            number: 1,
            style: AnnotationStyle {
                color: RgbaColor::MACOS_GREEN,
                font_size: 39.0,
                marker_style: 4,
                ..AnnotationStyle::default()
            },
        },
        AnnotationItem::Mosaic {
            id: 4,
            rect: RectF::new(50.0, 200.0, 120.0, 80.0),
            block_size: 24,
        },
        AnnotationItem::Blur {
            id: 5,
            rect: RectF::new(220.0, 200.0, 120.0, 80.0),
            radius: 4,
        },
        AnnotationItem::Highlighter {
            id: 6,
            points: vec![PointF::new(400.0, 240.0), PointF::new(520.0, 240.0)],
            style: AnnotationStyle {
                color: RgbaColor::MACOS_YELLOW,
                stroke_width: 6.0,
                ..AnnotationStyle::default()
            },
        },
    ];
    let mut st = make_session(1.5, items);
    assert_eq!(
        (st.active_tool, st.selected_annotation_tool()),
        (ShotToolKind::Select, None)
    );

    assert!(st.on_pointer_down(0, 200.0 / 1.5, 190.0 / 1.5));
    assert_eq!(st.selected_annotation_tool(), Some(ShotToolKind::Rectangle));
    assert_eq!(
        (
            st.color_idx,
            st.custom_color_active,
            st.stroke_width_idx,
            st.filled,
            st.line_style_idx
        ),
        (4, false, 2, true, 3)
    );
    assert!((st.corner_radius - 24.0).abs() < 0.01);
    let _ = st.on_pointer_up();

    for (lx, ly, tool) in [
        (310.0, 80.0, ShotToolKind::Arrow),
        (450.0, 120.0, ShotToolKind::StepMarker),
        (100.0, 240.0, ShotToolKind::Mosaic),
        (280.0, 240.0, ShotToolKind::Blur),
        (460.0, 240.0, ShotToolKind::Highlighter),
    ] {
        assert!(st.on_pointer_down(0, (100.0 + lx) / 1.5, (100.0 + ly) / 1.5));
        assert_eq!(st.selected_annotation_tool(), Some(tool));
        let _ = st.on_pointer_up();
        match tool {
            ShotToolKind::Arrow => assert_eq!(
                (
                    st.custom_color_active,
                    st.custom_color_rgba,
                    st.stroke_width_idx,
                    st.arrow_style_idx
                ),
                (true, [12, 180, 210, 200], 0, 5)
            ),
            ShotToolKind::StepMarker => {
                assert_eq!(
                    (st.color_idx, st.stroke_width_idx, st.marker_style_idx),
                    (3, 2, 4)
                )
            }
            ShotToolKind::Mosaic => assert!((st.effect_strength - 1.0).abs() < 0.01),
            ShotToolKind::Blur => assert!(st.effect_strength.abs() < 0.01),
            ShotToolKind::Highlighter => assert_eq!((st.color_idx, st.stroke_width_idx), (2, 1)),
            _ => {}
        }
    }
}

#[test]
fn editing_selected_annotation_updates_live_supports_undo_redo_and_preserves_selection() {
    let items = vec![
        AnnotationItem::Rectangle {
            id: 1,
            rect: RectF::new(40.0, 40.0, 120.0, 80.0),
            style: AnnotationStyle::default(),
        },
        AnnotationItem::Arrow {
            id: 2,
            start: PointF::new(10.0, 10.0),
            end: PointF::new(80.0, 10.0),
            style: AnnotationStyle::default(),
        },
        AnnotationItem::StepMarker {
            id: 3,
            center: PointF::new(200.0, 60.0),
            number: 1,
            style: AnnotationStyle::default(),
        },
        AnnotationItem::Text {
            id: 4,
            origin: PointF::new(220.0, 60.0),
            content: "Hello".to_owned(),
            style: AnnotationStyle::default(),
        },
        AnnotationItem::Freehand {
            id: 5,
            points: vec![PointF::new(50.0, 200.0), PointF::new(160.0, 220.0)],
            style: AnnotationStyle::default(),
        },
        AnnotationItem::Mosaic {
            id: 6,
            rect: RectF::new(40.0, 240.0, 80.0, 60.0),
            block_size: 12,
        },
        AnnotationItem::Watermark {
            id: 7,
            text: "DRAFT".to_owned(),
            offset: PointF::new(0.0, 0.0),
            style: AnnotationStyle::default(),
        },
    ];
    let mut st = make_session(1.0, items);

    st.selected_annotation_id = Some(1);
    st.sync_style_from_selected_annotation(1.0);
    st.color_idx = 4;
    st.custom_color_active = false;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::Color));
    st.stroke_width_idx = 2;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::StrokeWidth));
    st.filled = true;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::Filled));
    st.corner_radius = 999.0;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::CornerRadius));
    st.line_style_idx = 2;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::LineStyle));
    assert_eq!(st.selected_annotation_id, Some(1));
    let r = st.doc.item_by_id(1).unwrap().style().unwrap();
    assert_eq!(
        (
            r.color,
            r.stroke_width,
            r.filled,
            r.corner_radius,
            r.line_style
        ),
        (RgbaColor::MACOS_BLUE, 6.0, true, 999.0, 2)
    );

    assert!(st.doc.undo());
    st.sync_selected_annotation_valid();
    assert_eq!(st.line_style_idx, 0);
    assert!(st.doc.undo());
    st.sync_selected_annotation_valid();
    assert!(st.corner_radius.abs() < 0.01);
    assert!(st.doc.redo());
    st.sync_selected_annotation_valid();
    assert!((st.corner_radius - 999.0).abs() < 0.01);

    st.selected_annotation_id = Some(2);
    st.arrow_style_idx = 6;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::ArrowStyle));
    assert_eq!(
        st.doc.item_by_id(2).unwrap().style().unwrap().arrow_style,
        6
    );

    st.selected_annotation_id = Some(3);
    st.marker_style_idx = 3;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::MarkerStyle));
    assert_eq!(
        st.doc.item_by_id(3).unwrap().style().unwrap().marker_style,
        3
    );

    st.selected_annotation_id = Some(4);
    st.sync_style_from_selected_annotation(1.0);
    assert!(st.on_wheel(1.0));
    assert_eq!(
        st.doc.item_by_id(4).unwrap().style().unwrap().font_size,
        26.0
    );
    st.custom_color_rgba = [90, 40, 200, 220];
    st.custom_color_active = true;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::Color));
    assert_eq!(
        st.doc.item_by_id(4).unwrap().primary_color(),
        Some(RgbaColor::rgba(90, 40, 200, 220))
    );

    st.selected_annotation_id = Some(5);
    st.stroke_width_idx = 0;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::StrokeWidth));
    assert_eq!(
        st.doc.item_by_id(5).unwrap().style().unwrap().stroke_width,
        2.0
    );

    st.selected_annotation_id = Some(6);
    st.effect_strength = 1.0;
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::EffectStrength));
    assert!(matches!(
        st.doc.item_by_id(6),
        Some(AnnotationItem::Mosaic { block_size: 24, .. })
    ));

    st.selected_annotation_id = Some(7);
    assert!(st.apply_style_change_to_selected(SelectedStyleChange::EffectStrength));
    assert!(
        (st.doc
            .item_by_id(7)
            .unwrap()
            .style()
            .unwrap()
            .watermark_opacity
            - 0.90)
            .abs()
            < 1e-4
    );

    let _ = st.handle_step_back();
    assert_eq!(
        (st.selected_annotation_id, st.selected_annotation_tool()),
        (None, None)
    );
}
