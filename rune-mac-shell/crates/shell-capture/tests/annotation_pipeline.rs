use shell_capture::{
    AnnotationDocument, AnnotationItem, AnnotationStyle, PointF, RectF, RgbaBuffer, RgbaColor,
    composite_annotations, render_annotation_layer, snap_angle_45,
};

fn white_canvas(w: u32, h: u32) -> RgbaBuffer {
    RgbaBuffer::new_filled(w, h, [255, 255, 255, 255])
}

fn count_diff_pixels(a: &RgbaBuffer, b: &RgbaBuffer, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let mut diff = 0usize;
    for y in y0..y1.min(a.height) {
        for x in x0..x1.min(a.width) {
            if a.pixel_at(x, y) != b.pixel_at(x, y) {
                diff += 1;
            }
        }
    }
    diff
}

#[test]
fn arrow_line_freehand_rect_ellipse_step_text_render_pixels() {
    let base = white_canvas(360, 260);
    let mut doc = AnnotationDocument::new();

    // 1. Arrow (red)
    let arrow_style = AnnotationStyle {
        color: RgbaColor::MACOS_RED,
        stroke_width: 4.0,
        ..Default::default()
    };
    doc.push_item(AnnotationItem::Arrow {
        id: 0,
        start: PointF::new(20.0, 30.0),
        end: PointF::new(110.0, 30.0),
        style: arrow_style,
    });

    // 2. Line (blue) with 45-deg snap helper
    let snapped = snap_angle_45(PointF::new(20.0, 60.0), PointF::new(110.0, 65.0));
    assert!((snapped.y - 60.0).abs() < 0.01);
    let line_style = AnnotationStyle {
        color: RgbaColor::MACOS_BLUE,
        stroke_width: 4.0,
        ..Default::default()
    };
    doc.push_item(AnnotationItem::Line {
        id: 0,
        start: PointF::new(20.0, 60.0),
        end: snapped,
        style: line_style,
    });

    // 3. Freehand (green)
    let free_style = AnnotationStyle {
        color: RgbaColor::MACOS_GREEN,
        stroke_width: 4.0,
        ..Default::default()
    };
    doc.push_item(AnnotationItem::Freehand {
        id: 0,
        points: vec![
            PointF::new(20.0, 95.0),
            PointF::new(50.0, 82.0),
            PointF::new(80.0, 108.0),
            PointF::new(110.0, 95.0),
        ],
        style: free_style,
    });

    // 4. Rectangle (filled purple)
    let rect_style = AnnotationStyle {
        color: RgbaColor::MACOS_PURPLE,
        stroke_width: 3.0,
        filled: true,
        fill_opacity: 0.4,
        ..Default::default()
    };
    doc.push_item(AnnotationItem::Rectangle {
        id: 0,
        rect: RectF::new(140.0, 20.0, 70.0, 50.0),
        style: rect_style,
    });

    // 5. Ellipse (stroked orange)
    let ellipse_style = AnnotationStyle {
        color: RgbaColor::MACOS_ORANGE,
        stroke_width: 4.0,
        filled: false,
        ..Default::default()
    };
    doc.push_item(AnnotationItem::Ellipse {
        id: 0,
        rect: RectF::new(140.0, 90.0, 70.0, 50.0),
        style: ellipse_style,
    });

    // 6. StepMarker (auto-numbered 1, then 2)
    let step_style = AnnotationStyle {
        color: RgbaColor::MACOS_PINK,
        font_size: 20.0,
        ..Default::default()
    };
    let s1 = doc.push_item(AnnotationItem::StepMarker {
        id: 0,
        center: PointF::new(260.0, 45.0),
        number: 0,
        style: step_style,
    });
    let s2 = doc.push_item(AnnotationItem::StepMarker {
        id: 0,
        center: PointF::new(310.0, 45.0),
        number: 0,
        style: step_style,
    });
    assert_ne!(s1, s2);
    assert_eq!(doc.step_counter(), 3);

    // 7. Text (bubble with CJK + ASCII)
    let text_style = AnnotationStyle {
        color: RgbaColor::MACOS_BLUE,
        font_size: 18.0,
        text_bubble: true,
        ..Default::default()
    };
    doc.push_item(AnnotationItem::Text {
        id: 0,
        origin: PointF::new(20.0, 150.0),
        content: "NanoShot 中文测试".to_string(),
        style: text_style,
    });

    // 8. Text (no bubble)
    let plain_text_style = AnnotationStyle {
        color: RgbaColor::BLACK,
        font_size: 18.0,
        text_bubble: false,
        ..Default::default()
    };
    doc.push_item(AnnotationItem::Text {
        id: 0,
        origin: PointF::new(20.0, 205.0),
        content: "Plain Label".to_string(),
        style: plain_text_style,
    });

    let out = composite_annotations(&base, doc.items());

    // Arrow tip / neck should be strongly red.
    let arrow_px = out.pixel_at(95, 30).unwrap();
    assert!(arrow_px[0] > 200 && arrow_px[1] < 100 && arrow_px[2] < 100);

    // Line center should be blue.
    let line_px = out.pixel_at(65, 60).unwrap();
    assert!(line_px[2] > 200 && line_px[0] < 60);

    // Freehand region has green pixels.
    assert!(count_diff_pixels(&base, &out, 15, 78, 115, 115) > 80);

    // Rectangle interior is tinted purple (semi-transparent fill).
    let rect_center = out.pixel_at(175, 45).unwrap();
    assert!(rect_center != [255, 255, 255, 255]);
    assert!(rect_center[2] > rect_center[1]);

    // Ellipse top border is orange while center stays white (unfilled).
    let ellipse_top = out.pixel_at(175, 90).unwrap();
    assert!(ellipse_top[0] > 200 && ellipse_top[2] < 80);
    assert_eq!(out.pixel_at(175, 115).unwrap(), [255, 255, 255, 255]);

    // StepMarker badge has pink pixels and contrasting center ink.
    assert!(count_diff_pixels(&base, &out, 240, 25, 280, 65) > 200);
    assert!(count_diff_pixels(&base, &out, 290, 25, 330, 65) > 200);

    // Bubble text and plain text both draw ink pixels.
    assert!(count_diff_pixels(&base, &out, 20, 150, 240, 195) > 400);
    assert!(count_diff_pixels(&base, &out, 20, 205, 200, 245) > 50);

    // Separate transparent annotation layer has alpha == 0 on untouched corner.
    let layer = render_annotation_layer(&base, doc.items());
    assert_eq!(layer.pixel_at(355, 255).unwrap()[3], 0);
    assert!(layer.pixel_at(95, 30).unwrap()[3] > 200);
}

#[test]
fn highlighter_multiply_preserves_dark_text_while_tinting_white() {
    let mut base = white_canvas(120, 60);
    // Draw a dark black vertical stroke at x=50..55.
    for y in 10..50 {
        for x in 50..55 {
            base.set_pixel(x, y, [15, 15, 15, 255]);
        }
    }

    let style = AnnotationStyle {
        color: RgbaColor::MACOS_YELLOW,
        stroke_width: 5.0,
        ..Default::default()
    };
    let items = vec![AnnotationItem::Highlighter {
        id: 1,
        points: vec![PointF::new(15.0, 30.0), PointF::new(105.0, 30.0)],
        style,
    }];

    let out = composite_annotations(&base, &items);
    // White background under highlighter becomes yellowish (B drops noticeably).
    let bg_hl = out.pixel_at(30, 30).unwrap();
    assert!(bg_hl[0] > 220 && bg_hl[1] > 200 && bg_hl[2] < 190);

    // Black ink stays very dark under Multiply blend.
    let ink_hl = out.pixel_at(52, 30).unwrap();
    assert!(ink_hl[0] < 35 && ink_hl[1] < 35 && ink_hl[2] < 35);
}

#[test]
fn spotlight_union_dims_outside_and_preserves_overlapping_cutouts() {
    let base = white_canvas(200, 120);
    let items = vec![
        AnnotationItem::Spotlight {
            id: 1,
            rect: RectF::new(20.0, 20.0, 60.0, 60.0),
            dim_opacity: 0.6,
        },
        AnnotationItem::Spotlight {
            id: 2,
            rect: RectF::new(50.0, 30.0, 60.0, 60.0),
            dim_opacity: 0.6,
        },
    ];

    let out = composite_annotations(&base, &items);

    // Outside spotlight is significantly dimmed.
    let outside = out.pixel_at(5, 5).unwrap();
    assert!(outside[0] < 130 && outside[1] < 130 && outside[2] < 130);

    // Inside first spotlight stays bright white.
    assert_eq!(out.pixel_at(30, 40).unwrap(), [255, 255, 255, 255]);
    // Inside overlapping union of both spotlights stays bright white (NOT re-dimmed!).
    assert_eq!(out.pixel_at(65, 55).unwrap(), [255, 255, 255, 255]);
    // Inside second spotlight stays bright white.
    assert_eq!(out.pixel_at(95, 70).unwrap(), [255, 255, 255, 255]);
}

#[test]
fn mosaic_solid_redact_and_magnifier_pixel_effects() {
    // Build a 160x120 checkerboard pattern (black/white alternating pixels) + red target at (120, 60).
    let mut base = RgbaBuffer::new_filled(160, 120, [255, 255, 255, 255]);
    for y in 0..120 {
        for x in 0..80 {
            let color = if (x + y) % 2 == 0 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            };
            base.set_pixel(x, y, color);
        }
    }
    for y in 52..68 {
        for x in 112..128 {
            base.set_pixel(x, y, [240, 20, 20, 255]);
        }
    }

    let items = vec![
        // Mosaic over checkerboard (10..50, 10..50) with block_size=10 -> averaged mid-gray (~127)
        AnnotationItem::Mosaic {
            id: 1,
            rect: RectF::new(10.0, 10.0, 40.0, 40.0),
            block_size: 10,
        },
        // SolidRedact over checkerboard (10..50, 65..105) with solid black
        AnnotationItem::SolidRedact {
            id: 2,
            rect: RectF::new(10.0, 65.0, 40.0, 40.0),
            color: RgbaColor::rgb(12, 34, 56),
        },
        // Magnifier centered at (120, 25) sampling offset (0, +35) -> zooms the red square at (120, 60)
        AnnotationItem::Magnifier {
            id: 3,
            center: PointF::new(120.0, 25.0),
            radius: 18.0,
            zoom: 2.5,
            source_offset: PointF::new(0.0, 35.0),
        },
    ];

    let out = composite_annotations(&base, &items);

    // Mosaic tile (10..20, 10..20) must be uniform ~127 gray.
    let m0 = out.pixel_at(10, 10).unwrap();
    let m1 = out.pixel_at(15, 17).unwrap();
    assert_eq!(m0, m1);
    assert!((120..=135).contains(&m0[0]));

    // Outside mosaic still retains untouched checkerboard.
    assert_eq!(out.pixel_at(0, 0).unwrap(), [0, 0, 0, 255]);
    assert_eq!(out.pixel_at(1, 0).unwrap(), [255, 255, 255, 255]);

    // SolidRedact irreversibly writes exact color.
    assert_eq!(out.pixel_at(25, 80).unwrap(), [12, 34, 56, 255]);

    // Magnifier center at (120, 25) should show the zoomed red target from (120, 60).
    let mag_center = out.pixel_at(120, 25).unwrap();
    assert!(mag_center[0] > 220 && mag_center[1] < 40 && mag_center[2] < 40);
}

#[test]
fn undo_redo_hit_test_and_drag_move_reediting() {
    let base = white_canvas(200, 140);
    let mut doc = AnnotationDocument::new();

    let style = AnnotationStyle {
        color: RgbaColor::MACOS_RED,
        stroke_width: 4.0,
        filled: true,
        fill_opacity: 1.0,
        ..Default::default()
    };
    let rect_id = doc.push_item(AnnotationItem::Rectangle {
        id: 0,
        rect: RectF::new(10.0, 10.0, 40.0, 40.0),
        style,
    });
    assert!(doc.can_undo());
    assert!(!doc.can_redo());

    // Hit test locates rectangle before move.
    assert_eq!(doc.hit_test(25.0, 25.0), Some(rect_id));
    assert_eq!(doc.hit_test(140.0, 90.0), None);

    // Drag-move rectangle by (+100, +60).
    assert!(doc.move_item(rect_id, 100.0, 60.0));
    assert_eq!(doc.hit_test(25.0, 25.0), None);
    assert_eq!(doc.hit_test(125.0, 85.0), Some(rect_id));

    let moved_img = composite_annotations(&base, doc.items());
    assert_eq!(moved_img.pixel_at(25, 25).unwrap(), [255, 255, 255, 255]);
    assert!(moved_img.pixel_at(125, 85).unwrap()[0] > 200);
    assert!(moved_img.pixel_at(125, 85).unwrap()[2] < 80);

    // Undo restores original position.
    assert!(doc.undo());
    assert!(doc.can_redo());
    assert_eq!(doc.hit_test(25.0, 25.0), Some(rect_id));
    assert_eq!(doc.hit_test(125.0, 85.0), None);

    // Redo re-applies moved position.
    assert!(doc.redo());
    assert_eq!(doc.hit_test(125.0, 85.0), Some(rect_id));

    // Update item & remove item.
    assert!(doc.update_item(AnnotationItem::Rectangle {
        id: rect_id,
        rect: RectF::new(110.0, 70.0, 50.0, 50.0),
        style: AnnotationStyle {
            color: RgbaColor::MACOS_BLUE,
            ..style
        },
    }));
    let updated_img = composite_annotations(&base, doc.items());
    assert!(updated_img.pixel_at(130, 90).unwrap()[2] > 200);

    assert!(doc.remove_item(rect_id).is_some());
    assert!(doc.items().is_empty());
    assert!(doc.undo());
    assert_eq!(doc.items().len(), 1);
}

#[test]
fn out_of_bounds_coordinates_never_panic() {
    let base = white_canvas(32, 32);
    let items = vec![
        AnnotationItem::Mosaic {
            id: 1,
            rect: RectF::new(-50.0, -50.0, 200.0, 200.0),
            block_size: 8,
        },
        AnnotationItem::SolidRedact {
            id: 2,
            rect: RectF::new(100.0, 100.0, 20.0, 20.0),
            color: RgbaColor::BLACK,
        },
        AnnotationItem::Magnifier {
            id: 3,
            center: PointF::new(-5.0, 40.0),
            radius: 30.0,
            zoom: 4.0,
            source_offset: PointF::new(500.0, -500.0),
        },
        AnnotationItem::Spotlight {
            id: 4,
            rect: RectF::new(-10.0, -10.0, 5.0, 5.0),
            dim_opacity: 0.5,
        },
    ];
    let out = composite_annotations(&base, &items);
    assert_eq!(out.width, 32);
    assert_eq!(out.height, 32);
}

#[test]
fn short_and_degenerate_arrows_never_panic_across_all_styles() {
    let base = white_canvas(120, 80);
    let lengths = [0.0_f32, 0.5, 1.0, 1.5, 4.0, 10.0, 18.0, 18.4, 24.0];
    for arrow_style in 0..=6u8 {
        for len in lengths {
            let style = AnnotationStyle {
                color: RgbaColor::MACOS_RED,
                stroke_width: 4.0,
                arrow_style,
                ..Default::default()
            };
            let items = vec![AnnotationItem::Arrow {
                id: 1,
                start: PointF::new(20.0, 40.0),
                end: PointF::new(20.0 + len, 40.0),
                style,
            }];
            let out = render_annotation_layer(&base, &items);
            assert_eq!(out.width, 120);
        }
    }
    // Non-finite coordinates must also be ignored safely.
    let bad = vec![AnnotationItem::Arrow {
        id: 2,
        start: PointF::new(f32::NAN, 10.0),
        end: PointF::new(50.0, f32::INFINITY),
        style: AnnotationStyle::default(),
    }];
    let out = render_annotation_layer(&base, &bad);
    assert_eq!(out.width, 120);
}

#[test]
fn hit_test_scaled_and_bounds_cover_shapes_without_watermark_shadowing() {
    let mut doc = AnnotationDocument::new();
    let style = AnnotationStyle {
        color: RgbaColor::MACOS_RED,
        stroke_width: 2.0,
        ..Default::default()
    };
    let rect_id = doc.push_item(AnnotationItem::Rectangle {
        id: 0,
        rect: RectF::new(20.0, 20.0, 80.0, 60.0),
        style,
    });
    let ellipse_id = doc.push_item(AnnotationItem::Ellipse {
        id: 0,
        rect: RectF::new(140.0, 20.0, 80.0, 60.0),
        style,
    });
    let poly_id = doc.push_item(AnnotationItem::Polyline {
        id: 0,
        points: vec![
            PointF::new(20.0, 120.0),
            PointF::new(100.0, 120.0),
            PointF::new(100.0, 180.0),
        ],
        style,
    });
    // Watermark added on top must not swallow clicks on shapes beneath it.
    let wm_id = doc.push_item(AnnotationItem::Watermark {
        id: 0,
        text: "CONFIDENTIAL".to_owned(),
        offset: PointF::new(0.0, 0.0),
        style,
    });

    // Click near hollow rectangle top edge at 2.0 DPI scale.
    assert_eq!(doc.hit_test_scaled(60.0, 32.0, 2.0, false), Some(rect_id));
    // Click near ellipse top edge.
    assert_eq!(doc.hit_test_scaled(180.0, 22.0, 2.0, false), Some(ellipse_id));
    // Click near polyline segment.
    assert_eq!(doc.hit_test_scaled(60.0, 128.0, 2.0, false), Some(poly_id));
    // Blank space with watermark enabled falls back to watermark; disabled returns None.
    assert_eq!(doc.hit_test_scaled(240.0, 200.0, 1.0, true), Some(wm_id));
    assert_eq!(doc.hit_test_scaled(240.0, 200.0, 1.0, false), None);

    assert!(doc.item_bounds(rect_id).is_some());
    assert!(doc.item_bounds(ellipse_id).is_some());
    assert!(doc.item_bounds(poly_id).is_some());
    assert!(doc.item_bounds(wm_id).is_none());
}
