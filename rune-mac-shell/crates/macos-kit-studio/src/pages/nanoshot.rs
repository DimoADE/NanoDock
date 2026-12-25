//! `NanoShot` specimen page for `macos-kit-studio`:
//! 1. Full-viewport selection overlay, 16×16 color loupe, and dual-tier Liquid Glass toolbar;
//! 2. Live Text OCR overlay with highlighted lines and editable glass result panel;
//! 3. Borderless floating pinned screenshot window + 20-item editable history gallery.

use std::cell::RefCell;

use macos_kit::controls::{BadgeStyle, MacBadge};
use macos_kit::{ControlSize, MacLanguage};
use rune::{El, Pixels, Spring, SurfaceFit, TextEdit, col, el, row};
use feat_capture::ui::{
    ShotHistoryItemView, ShotHistoryState, ShotHudRipple, ShotOcrLineView, ShotOverlayState,
    ShotPhase, ShotPinState, ShotRecordHudState, ShotRecordState, ShotRectDip, ShotStitchState,
    ShotToolKind, ShotToolbarTooltip, shot_history_specimen_view, shot_overlay_view, shot_pin_view,
    shot_record_hud_view, shot_record_view, shot_stitch_view,
};
use shell_ui::{UiLocale, load_straight_rgba};

use crate::stage::{header_badge_theme, page_header, stage_card};
use crate::state::{StudioPageId, StudioState};

const STAGE_W_DIP: f32 = 1020.0;
const OVERLAY_STAGE_H_DIP: f32 = 480.0;
const OCR_STAGE_H_DIP: f32 = 336.0;

struct NanoShotSpecimenTextures {
    dark: bool,
    desktop_frozen: Pixels,
    ocr_doc: Pixels,
    loupe_grid: Pixels,
    pin_preview: Pixels,
    stitch_preview: Pixels,
    history_thumbs: [Pixels; 4],
}

thread_local! {
    static SPECIMEN_TEX_CACHE: RefCell<Option<NanoShotSpecimenTextures>> = const { RefCell::new(None) };
}

fn fill_rect_rgba(buf: &mut [u8], size: (u32, u32), rect: [u32; 4], rgba: [u8; 4]) {
    let (w, h) = size;
    let [rx, ry, rw, rh] = rect;
    let x1 = (rx + rw).min(w);
    let y1 = (ry + rh).min(h);
    for y in ry.min(h)..y1 {
        let row_off = (y * w) as usize * 4;
        for x in rx.min(w)..x1 {
            let i = row_off + (x as usize) * 4;
            buf[i..i + 4].copy_from_slice(&rgba);
        }
    }
}

fn build_desktop_pixels(dark: bool) -> Pixels {
    let (w, h) = (420u32, 230u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let (r, g, b) = if dark {
                (
                    (22.0 + fx * 38.0 + (1.0 - fy) * 18.0) as u8,
                    (30.0 + fy * 46.0 + fx * 22.0) as u8,
                    (58.0 + (1.0 - fx) * 62.0 + fy * 28.0) as u8,
                )
            } else {
                (
                    (178.0 + fx * 52.0) as u8,
                    (206.0 + (1.0 - fy) * 34.0) as u8,
                    (236.0 - fx * 18.0 + fy * 14.0) as u8,
                )
            };
            let grid = (x % 24 == 0 || y % 24 == 0) as u8;
            let i = ((y * w + x) * 4) as usize;
            rgba[i] = r.saturating_add(grid * 10);
            rgba[i + 1] = g.saturating_add(grid * 10);
            rgba[i + 2] = b.saturating_add(grid * 12);
            rgba[i + 3] = 255;
        }
    }

    // Simulated app window & colorful UI cards inside the selection area for rich glass refraction.
    let card_bg = if dark { [32, 36, 48, 255] } else { [248, 250, 255, 255] };
    let title_bg = if dark { [44, 49, 66, 255] } else { [232, 237, 246, 255] };
    let sz = (w, h);
    fill_rect_rgba(&mut rgba, sz, [62, 34, 256, 120], card_bg);
    fill_rect_rgba(&mut rgba, sz, [62, 34, 256, 18], title_bg);
    fill_rect_rgba(&mut rgba, sz, [74, 40, 6, 6], [255, 95, 86, 255]);
    fill_rect_rgba(&mut rgba, sz, [84, 40, 6, 6], [255, 189, 46, 255]);
    fill_rect_rgba(&mut rgba, sz, [94, 40, 6, 6], [39, 201, 63, 255]);
    fill_rect_rgba(&mut rgba, sz, [76, 64, 96, 44], [10, 132, 255, 255]);
    fill_rect_rgba(&mut rgba, sz, [182, 64, 122, 16], [175, 82, 222, 255]);
    fill_rect_rgba(&mut rgba, sz, [182, 88, 92, 12], [52, 199, 89, 255]);
    fill_rect_rgba(&mut rgba, sz, [76, 118, 228, 22], [255, 149, 0, 255]);

    let px = Pixels::new();
    let _ = load_straight_rgba(&px, w, h, rgba);
    px
}

fn build_ocr_doc_pixels(dark: bool) -> Pixels {
    let (w, h) = (420u32, 150u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let bg = if dark { [24, 28, 38, 255] } else { [244, 246, 252, 255] };
    let line_ink = if dark { [214, 222, 238, 255] } else { [38, 44, 58, 255] };
    let muted_ink = if dark { [138, 150, 174, 255] } else { [108, 118, 138, 255] };
    let sz = (w, h);
    fill_rect_rgba(&mut rgba, sz, [0, 0, w, h], bg);
    fill_rect_rgba(&mut rgba, sz, [26, 26, 140, 9], [10, 132, 255, 255]);
    fill_rect_rgba(&mut rgba, sz, [26, 48, 184, 7], line_ink);
    fill_rect_rgba(&mut rgba, sz, [26, 66, 162, 7], muted_ink);
    fill_rect_rgba(&mut rgba, sz, [26, 86, 196, 7], line_ink);
    fill_rect_rgba(&mut rgba, sz, [26, 106, 130, 7], muted_ink);

    let px = Pixels::new();
    let _ = load_straight_rgba(&px, w, h, rgba);
    px
}

fn build_loupe_grid_pixels() -> Pixels {
    let (w, h) = (64u32, 64u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let cy = y / 4;
        for x in 0..w {
            let cx = x / 4;
            let border = x % 4 == 0 || y % 4 == 0;
            let (r, g, b) = if cx == 8 && cy == 8 {
                (10u8, 132u8, 255u8)
            } else {
                let r = (24 + cx * 12).min(255) as u8;
                let g = (96 + cy * 9).min(255) as u8;
                let b = (210u32.saturating_sub(cx * 5) + cy * 3).min(255) as u8;
                if border {
                    (r.saturating_sub(24), g.saturating_sub(24), b.saturating_sub(24))
                } else {
                    (r, g, b)
                }
            };
            let i = ((y * w + x) * 4) as usize;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
    let px = Pixels::new();
    let _ = load_straight_rgba(&px, w, h, rgba);
    px
}

fn build_card_thumb_pixels(accent: [u8; 3], dark: bool) -> Pixels {
    let (w, h) = (180u32, 104u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let base = if dark { 26.0 } else { 216.0 };
            let r = (base + (f32::from(accent[0]) - base) * (0.35 + 0.45 * fx)) as u8;
            let g = (base + (f32::from(accent[1]) - base) * (0.35 + 0.45 * fy)) as u8;
            let b = (base + (f32::from(accent[2]) - base) * (0.45 + 0.35 * (1.0 - fx))) as u8;
            let i = ((y * w + x) * 4) as usize;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
    let panel = if dark { [28, 32, 42, 235] } else { [252, 253, 255, 235] };
    let sz = (w, h);
    fill_rect_rgba(&mut rgba, sz, [20, 18, 140, 68], panel);
    fill_rect_rgba(
        &mut rgba,
        sz,
        [30, 30, 56, 14],
        [accent[0], accent[1], accent[2], 255],
    );
    fill_rect_rgba(&mut rgba, sz, [30, 52, 116, 8], [142, 150, 168, 255]);
    fill_rect_rgba(&mut rgba, sz, [30, 66, 88, 8], [142, 150, 168, 255]);

    let px = Pixels::new();
    let _ = load_straight_rgba(&px, w, h, rgba);
    px
}

fn build_stitch_preview_pixels(dark: bool) -> Pixels {
    let (w, h) = (210u32, 380u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let bg = if dark { [28, 32, 44, 255] } else { [248, 250, 255, 255] };
    let header_bg = if dark { [40, 45, 62, 255] } else { [232, 237, 246, 255] };
    let line_fg = if dark { [156, 166, 188, 255] } else { [108, 118, 138, 255] };
    let card_bg = if dark { [38, 43, 58, 255] } else { [238, 242, 250, 255] };
    let sz = (w, h);
    fill_rect_rgba(&mut rgba, sz, [0, 0, w, h], bg);
    fill_rect_rgba(&mut rgba, sz, [0, 0, w, 24], header_bg);
    fill_rect_rgba(&mut rgba, sz, [10, 8, 8, 8], [255, 95, 86, 255]);
    fill_rect_rgba(&mut rgba, sz, [22, 8, 8, 8], [255, 189, 46, 255]);
    fill_rect_rgba(&mut rgba, sz, [34, 8, 8, 8], [39, 201, 63, 255]);
    let accents = [
        [10, 132, 255, 255],
        [175, 82, 222, 255],
        [52, 199, 89, 255],
        [255, 149, 0, 255],
        [0, 199, 190, 255],
    ];
    for (idx, accent) in accents.iter().enumerate() {
        let y = 34 + (idx as u32) * 66;
        fill_rect_rgba(&mut rgba, sz, [12, y, w - 24, 54], card_bg);
        fill_rect_rgba(&mut rgba, sz, [20, y + 10, 68, 14], *accent);
        fill_rect_rgba(&mut rgba, sz, [20, y + 30, w - 48, 6], line_fg);
        fill_rect_rgba(&mut rgba, sz, [20, y + 40, w - 76, 6], line_fg);
    }

    let px = Pixels::new();
    let _ = load_straight_rgba(&px, w, h, rgba);
    px
}

fn with_specimen_textures<R>(dark: bool, f: impl FnOnce(&NanoShotSpecimenTextures) -> R) -> R {
    SPECIMEN_TEX_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let needs_rebuild = guard.as_ref().is_none_or(|t| t.dark != dark);
        if needs_rebuild {
            *guard = Some(NanoShotSpecimenTextures {
                dark,
                desktop_frozen: build_desktop_pixels(dark),
                ocr_doc: build_ocr_doc_pixels(dark),
                loupe_grid: build_loupe_grid_pixels(),
                pin_preview: build_card_thumb_pixels([10, 132, 255], dark),
                stitch_preview: build_stitch_preview_pixels(dark),
                history_thumbs: [
                    build_card_thumb_pixels([10, 132, 255], dark),
                    build_card_thumb_pixels([52, 199, 89], dark),
                    build_card_thumb_pixels([175, 82, 222], dark),
                    build_card_thumb_pixels([255, 149, 0], dark),
                ],
            });
        }
        f(guard.as_ref().expect("specimen textures initialized"))
    })
}

fn studio_locale(lang: MacLanguage) -> UiLocale {
    match lang {
        MacLanguage::Zh => UiLocale::ZhCn,
        MacLanguage::En => UiLocale::EnUs,
    }
}

fn build_selection_and_toolbar_specimen(
    state: &StudioState,
    tex: &NanoShotSpecimenTextures,
) -> El {
    let theme = &state.theme;
    let locale = studio_locale(theme.language);
    let mut overlay = ShotOverlayState {
        phase: ShotPhase::Annotating,
        viewport_w_dip: STAGE_W_DIP,
        viewport_h_dip: OVERLAY_STAGE_H_DIP,
        dpi_scale: 1.5,
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        locale,
        frozen_pixels: Some(tex.desktop_frozen.clone()),
        selection: Some(ShotRectDip::new(104.0, 56.0, 520.0, 268.0)),
        active_tool: ShotToolKind::Rectangle,
        stroke_width_idx: 1,
        color_idx: 0,
        filled: false,
        corner_radius: 8.0,
        ruler_enabled: true,
        show_shortcut_hints: true,
        cursor_dip: Some((626.0, 62.0)),
        hovered_tooltip: Some(ShotToolbarTooltip {
            label: if locale.is_chinese() {
                "箭头 (3)".into()
            } else {
                "Arrow (3)".into()
            },
            anchor_x_in_bar: 97.0,
        }),
        color_history_hex: vec!["#0A84FF".into(), "#FF3B30".into(), "#34C759".into()],
        can_undo: true,
        can_redo: false,
        annotation_count: 3,
        ..ShotOverlayState::default()
    };
    overlay.loupe.visible = true;
    overlay.loupe.cursor_x_dip = 626.0;
    overlay.loupe.cursor_y_dip = 62.0;
    overlay.loupe.phys_x = 939;
    overlay.loupe.phys_y = 93;
    overlay.loupe.hex_label = "#0A84FF".into();
    overlay.loupe.rgb_label = "RGB(10, 132, 255)".into();
    overlay.loupe.grid_pixels = Some(tex.loupe_grid.clone());

    let frame = el()
        .key("nanoshot-specimen-overlay-stage")
        .size(STAGE_W_DIP, OVERLAY_STAGE_H_DIP)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .motion(Spring::NONE)
        .inert()
        .child(shot_overlay_view(&overlay));

    stage_card(
        theme.tr(
            "1 · Selection, 16×16 Color Loupe & Dual-Tier Liquid Glass Toolbar",
            "1 · 选区、16×16 取色放大镜与双层液态玻璃标注工具栏",
        ),
        Some(theme.tr(
            "4-band non-destructive dim mask, 8 resize handles, size pill, live pixel magnifier, and 12-tool + property capsules.",
            "四块无损暗化遮罩、八向锚点、物理尺寸微胶囊、像素取色放大镜与主/二级液态玻璃胶囊条。",
        )),
        theme,
        frame,
    )
}

fn build_ocr_specimen(state: &StudioState, tex: &NanoShotSpecimenTextures) -> El {
    let theme = &state.theme;
    let locale = studio_locale(theme.language);
    let mut overlay = ShotOverlayState {
        phase: ShotPhase::OcrOverlay,
        viewport_w_dip: STAGE_W_DIP,
        viewport_h_dip: OCR_STAGE_H_DIP,
        dpi_scale: 1.5,
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        locale,
        frozen_pixels: Some(tex.ocr_doc.clone()),
        selection: Some(ShotRectDip::new(36.0, 28.0, 420.0, 212.0)),
        active_tool: ShotToolKind::Select,
        can_undo: false,
        can_redo: false,
        ..ShotOverlayState::default()
    };
    overlay.ocr.provider_label = "Windows OCR".into();
    overlay.ocr.language_tag = if theme.language == MacLanguage::Zh {
        "zh-Hans".into()
    } else {
        "en-US".into()
    };
    let sample_text = if theme.language == MacLanguage::Zh {
        "NanoShot 实时文字识别\n支持多引擎 OCR 与按需双语对照翻译\n一键复制原文或译文覆盖"
    } else {
        "NanoShot Live Text OCR\nMulti-engine OCR with on-demand bilingual translation\nCopy original text or overlay translations"
    };
    overlay.ocr.full_text = sample_text.into();
    overlay.ocr.text_edit = TextEdit::new(sample_text);
    overlay.ocr.show_translation = true;
    overlay.ocr.translated_text = if theme.language == MacLanguage::Zh {
        "NanoShot Live Text OCR\nSupports multi-engine OCR & on-demand translation".into()
    } else {
        "NanoShot 实时文字识别\n支持多引擎 OCR 与按需译文对照".into()
    };
    overlay.ocr.lines = vec![
        ShotOcrLineView {
            text: "Line 1".into(),
            translated_text: Some("NanoShot Live Text OCR".into()),
            x_dip: 16.0,
            y_dip: 22.0,
            width_dip: 278.0,
            height_dip: 26.0,
        },
        ShotOcrLineView {
            text: "Line 2".into(),
            translated_text: Some("Multi-engine OCR & Translation".into()),
            x_dip: 16.0,
            y_dip: 64.0,
            width_dip: 364.0,
            height_dip: 24.0,
        },
        ShotOcrLineView {
            text: "Line 3".into(),
            translated_text: Some("One-click copy".into()),
            x_dip: 16.0,
            y_dip: 104.0,
            width_dip: 320.0,
            height_dip: 24.0,
        },
    ];

    let frame = el()
        .key("nanoshot-specimen-ocr-stage")
        .size(STAGE_W_DIP, OCR_STAGE_H_DIP)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .motion(Spring::NONE)
        .inert()
        .child(shot_overlay_view(&overlay));

    stage_card(
        theme.tr("2 · Live Text OCR Overlay", "2 · Live Text OCR 识别结果浮层"),
        Some(theme.tr(
            "Detected text line highlights anchored over the selection alongside a floating Liquid Glass editable text panel.",
            "选区原图叠加文本行微弱高亮框，侧边弹出液态玻璃可编辑文字结果面板与一键复制按钮。",
        )),
        theme,
        frame,
    )
}

fn build_history_specimen_states(
    state: &StudioState,
    locale: UiLocale,
    tex: &NanoShotSpecimenTextures,
) -> (ShotHistoryState, ShotHistoryState) {
    let theme = &state.theme;
    let history_nested = ShotHistoryState {
        items: vec![
            ShotHistoryItemView {
                id: "shot-01".into(),
                source_app: "VS Code".into(),
                timestamp_label: "14:22".into(),
                resolution_label: "1920 × 1080".into(),
                thumbnail: Some(tex.history_thumbs[0].clone()),
                annotated_children: vec![
                    ShotHistoryItemView {
                        id: "shot-01-ann-2".into(),
                        parent_id: Some("shot-01".into()),
                        source_app: "VS Code".into(),
                        timestamp_label: "14:24".into(),
                        resolution_label: "1920 × 1080".into(),
                        annotation_count: 3,
                        is_annotated_image: true,
                        thumbnail: Some(tex.history_thumbs[1].clone()),
                        ..ShotHistoryItemView::default()
                    },
                    ShotHistoryItemView {
                        id: "shot-01-ann-1".into(),
                        parent_id: Some("shot-01".into()),
                        source_app: "VS Code".into(),
                        timestamp_label: "14:23".into(),
                        resolution_label: "1920 × 1080".into(),
                        annotation_count: 1,
                        is_annotated_image: true,
                        thumbnail: Some(tex.history_thumbs[2].clone()),
                        ..ShotHistoryItemView::default()
                    },
                ],
                ..ShotHistoryItemView::default()
            },
            ShotHistoryItemView {
                id: "shot-02".into(),
                source_app: "Figma".into(),
                timestamp_label: "14:15".into(),
                resolution_label: "1280 × 720".into(),
                thumbnail: Some(tex.history_thumbs[1].clone()),
                ..ShotHistoryItemView::default()
            },
            ShotHistoryItemView {
                id: "shot-03".into(),
                source_app: "Arc".into(),
                timestamp_label: "13:58".into(),
                resolution_label: "960 × 540".into(),
                thumbnail: Some(tex.history_thumbs[2].clone()),
                ..ShotHistoryItemView::default()
            },
            ShotHistoryItemView {
                id: "shot-04".into(),
                source_app: String::new(),
                timestamp_label: "13:40".into(),
                resolution_label: "2560 × 1440".into(),
                thumbnail: Some(tex.history_thumbs[3].clone()),
                ..ShotHistoryItemView::default()
            },
        ],
        expanded_ids: vec!["shot-01".into()],
        hovered_id: Some("shot-01".into()),
        selected_id: Some("shot-01".into()),
        menu_target_id: Some("shot-02".into()),
        menu_pos_dip: (126.0, 224.0),
        panel_width_dip: 304.0,
        panel_height_dip: 480.0,
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        use_external_backdrop: false,
        locale,
        ..ShotHistoryState::default()
    };

    let history_flat = ShotHistoryState {
        items: vec![
            ShotHistoryItemView {
                id: "flat-ann-1".into(),
                parent_id: Some("shot-01".into()),
                source_app: "VS Code".into(),
                timestamp_label: "14:24".into(),
                resolution_label: "1920 × 1080".into(),
                annotation_count: 3,
                is_annotated_image: true,
                thumbnail: Some(tex.history_thumbs[1].clone()),
                ..ShotHistoryItemView::default()
            },
            ShotHistoryItemView {
                id: "flat-cap-1".into(),
                source_app: "VS Code".into(),
                timestamp_label: "14:22".into(),
                resolution_label: "1920 × 1080".into(),
                thumbnail: Some(tex.history_thumbs[0].clone()),
                ..ShotHistoryItemView::default()
            },
            ShotHistoryItemView {
                id: "flat-cap-2".into(),
                source_app: "Figma".into(),
                timestamp_label: "14:15".into(),
                resolution_label: "1280 × 720".into(),
                thumbnail: Some(tex.history_thumbs[2].clone()),
                ..ShotHistoryItemView::default()
            },
        ],
        show_annotated_directly: true,
        selected_id: Some("flat-ann-1".into()),
        panel_width_dip: 304.0,
        panel_height_dip: 480.0,
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        use_external_backdrop: false,
        locale,
        ..ShotHistoryState::default()
    };

    (history_nested, history_flat)
}

fn build_pro_specimen_row(
    state: &StudioState,
    locale: UiLocale,
    tex: &NanoShotSpecimenTextures,
) -> El {
    let theme = &state.theme;
    let stitch_state = ShotStitchState {
        frame_count: 6,
        output_width: 420,
        output_height: 760,
        viewport_w_dip: 520.0,
        viewport_h_dip: 320.0,
        selection_dip: Some(ShotRectDip::new(32.0, 28.0, 280.0, 210.0)),
        thumbnail: Some(tex.stitch_preview.clone()),
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        use_external_backdrop: false,
        locale,
        ..ShotStitchState::default()
    };

    let rec_state = ShotRecordState {
        recording: true,
        elapsed_secs: 18.4,
        region_w: 1280,
        region_h: 720,
        show_hud: true,
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        locale,
        ..ShotRecordState::default()
    };

    let hud_state = ShotRecordHudState {
        width_dip: 340.0,
        height_dip: 140.0,
        key_badges: vec!["Ctrl + Shift + S".into(), "F2".into()],
        ripples: vec![
            ShotHudRipple {
                x_dip: 110.0,
                y_dip: 54.0,
                progress: 0.35,
                is_right: false,
            },
            ShotHudRipple {
                x_dip: 230.0,
                y_dip: 64.0,
                progress: 0.55,
                is_right: true,
            },
        ],
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
    };

    let stitch_stage = el()
        .key("nanoshot-specimen-stitch-stage")
        .size(520.0, 320.0)
        .radius(12.0)
        .continuous_corners()
        .clip_rounded(12.0)
        .inert()
        .child(
            el().absolute(0.0, 0.0)
                .size(520.0, 320.0)
                .pixels_fit(&tex.desktop_frozen, SurfaceFit::Fill)
                .a11y_hidden(),
        )
        .child(shot_stitch_view(&stitch_state));

    row()
        .key("nanoshot-specimen-pro-row")
        .w_full()
        .gap(16.0)
        .items_start()
        .flex_wrap()
        .child(stitch_stage)
        .child(
            col()
                .gap(12.0)
                .inert()
                .child(shot_record_view(&rec_state))
                .child(
                    el().key("nanoshot-specimen-hud-box")
                        .size(340.0, 140.0)
                        .radius(12.0)
                        .continuous_corners()
                        .clip_rounded(12.0)
                        .child(shot_record_hud_view(&hud_state)),
                ),
        )
}

fn build_pin_and_history_specimen(state: &StudioState, tex: &NanoShotSpecimenTextures) -> El {
    let theme = &state.theme;
    let locale = studio_locale(theme.language);
    let hud_label = if theme.language == MacLanguage::Zh {
        "125% · 透明度 90%".to_owned()
    } else {
        "125% · Opacity 90%".to_owned()
    };

    let pin_hover = ShotPinState {
        image_pixels: Some(tex.pin_preview.clone()),
        width_dip: 340.0,
        height_dip: 204.0,
        zoom_percent: 125,
        opacity_percent: 90,
        keep_shadow: true,
        hovered: true,
        hud_text: Some(hud_label),
        menu_open: false,
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        locale,
        ..ShotPinState::default()
    };

    let pin_with_menu = ShotPinState {
        image_pixels: Some(tex.history_thumbs[1].clone()),
        width_dip: 340.0,
        height_dip: 204.0,
        zoom_percent: 100,
        opacity_percent: 100,
        keep_shadow: true,
        hovered: false,
        hud_text: None,
        menu_open: true,
        menu_pos_dip: (110.0, 14.0),
        theme_dark: theme.dark,
        reduce_transparency: theme.reduce_transparency,
        locale,
        ..ShotPinState::default()
    };

    let pin_row = row()
        .key("nanoshot-specimen-pin-row")
        .w_full()
        .padding(24.0)
        .gap(32.0)
        .flex_wrap()
        .items_start()
        .child(el().key("nanoshot-pin-hover-slot").inert().child(shot_pin_view(&pin_hover)))
        .child(el().key("nanoshot-pin-menu-slot").inert().child(shot_pin_view(&pin_with_menu)));

    let (history_nested, history_flat) = build_history_specimen_states(state, locale, tex);
    let pro_row = build_pro_specimen_row(state, locale, tex);

    let body = col()
        .w_full()
        .gap(16.0)
        .child(pin_row)
        .child(pro_row)
        .child(
            el().key("nanoshot-history-wallpaper-stage")
                .w_full()
                .radius(18.0)
                .continuous_corners()
                .clip_rounded(18.0)
                .child(
                    el().absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .pixels_fit(&tex.desktop_frozen, SurfaceFit::Fill)
                        .a11y_hidden(),
                )
                .child(
                    row()
                        .key("nanoshot-history-rail-row")
                        .w_full()
                        .padding(20.0)
                        .gap(20.0)
                        .flex_wrap()
                        .items_start()
                        .child(
                            el().key("nanoshot-history-nested-slot")
                                .size(304.0, 480.0)
                                .inert()
                                .child(shot_history_specimen_view(&history_nested)),
                        )
                        .child(
                            el().key("nanoshot-history-flat-slot")
                                .size(304.0, 480.0)
                                .inert()
                                .child(shot_history_specimen_view(&history_flat)),
                        ),
                ),
        );

    stage_card(
        theme.tr(
            "3 · Borderless Pinned Screenshot & 20-Item Editable History",
            "3 · 桌面置顶贴图浮窗与 20 条可编辑历史面板",
        ),
        Some(theme.tr(
            "Floating borderless pin with WindowActive shadow, hover controls, zoom/opacity HUD, context menu, and editable history cards.",
            "无边框连续圆角贴图、悬停液态玻璃微控制条、缩放/透明度 HUD、右键菜单及含可编辑标注徽章的历史卡片网格。",
        )),
        theme,
        body,
    )
}

/// Builds the complete `StudioPageId::NanoShot` showcase page.
pub fn build(state: &StudioState) -> El {
    let theme = &state.theme;
    let mode_label = if theme.reduce_transparency {
        theme.tr("Reduce Transparency", "降低透明度")
    } else if theme.dark {
        theme.tr("Dark · Liquid Glass", "暗色 · 液态玻璃")
    } else {
        theme.tr("Light · Liquid Glass", "亮色 · 液态玻璃")
    };
    let badge_theme = header_badge_theme(state.backdrop, theme);
    let mode_badge = MacBadge::new(mode_label)
        .key("nanoshot-mode-badge")
        .badge_style(BadgeStyle::OverGlass)
        .size(ControlSize::Medium)
        .build(&badge_theme);

    let header = page_header(
        StudioPageId::NanoShot,
        theme,
        state.backdrop,
        Some(mode_badge),
    );

    with_specimen_textures(theme.dark, |tex| {
        col()
            .key("nanoshot-page-content")
            .w_full()
            .gap(16.0)
            .child(header)
            .child(build_selection_and_toolbar_specimen(state, tex))
            .child(build_ocr_specimen(state, tex))
            .child(build_pin_and_history_specimen(state, tex))
    })
}
