//! Deterministic Module 4 (`QL`) `--snap` visual verification scenes:
//! - `files-ql-v4-light`: 3 real cascading Miller Columns + active right-hand Inspector with
//!   photo preview & EXIF metadata + Toolbar Inspector toggle active (Light).
//! - `files-ql-v4-dark`: Interactive Quick Look syntax-highlighted Rust code stage with line
//!   numbers, "Load more lines" pill, and bottom Liquid Glass action bar (Dark).
//! - `files-ql-v4-rt`: Interactive Quick Look pure-Rust Office XLSX multi-sheet table preview
//!   in Reduce Transparency Dark.
//! - `files-photos-dark`: Photos Wall Masonry grouped by `2026-12` / `2026-11` preserving
//!   landscape/portrait aspect ratios with Year/Month Timeline Scrubber + Zoom control + EXIF.

use rune::Pixels;

use crate::ui::{
    FilesCloudState, FilesColumnLevel, FilesEntryIconKind, FilesEntryItem, FilesQuickLookState,
    FilesVcsStatus, FilesViewMode, NanoFilesState, PhotoEntryMeta, QlExifStrip, QlHighlightedLine,
    QlHighlightedSpan, QlOfficeDoc, QlOfficeSheet, QlSyntaxTokenKind, QuickLookPreviewKind,
};

fn build_photo_pixels(width: u32, height: u32, hue_shift: f32) -> Pixels {
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    let wf = width.max(1) as f32;
    let hf = height.max(1) as f32;
    for y in 0..height {
        let ty = y as f32 / hf;
        for x in 0..width {
            let tx = x as f32 / wf;
            let dx = tx - 0.55;
            let dy = ty - 0.38;
            let sun = (1.0 - (dx * dx + dy * dy).sqrt() * 2.2).clamp(0.0, 1.0);
            let r = (38.0 + 165.0 * (tx * 0.7 + hue_shift * 0.3) + 65.0 * sun).clamp(0.0, 255.0) as u8;
            let g = (62.0 + 115.0 * (1.0 - ty) + 52.0 * (1.0 - hue_shift) + 50.0 * sun)
                .clamp(0.0, 255.0) as u8;
            let b = (92.0 + 135.0 * (1.0 - tx * 0.6) + 42.0 * ty).clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    Pixels::from_rgba(width, height, rgba)
}

fn dir_entry(id: &str, path: &str, name: &str) -> FilesEntryItem {
    FilesEntryItem {
        id: id.into(),
        path: path.into(),
        name: name.into(),
        display_name: name.into(),
        kind_label: "文件夹".into(),
        size_label: "--".into(),
        modified_label: "2026/12/28 14:20".into(),
        is_dir: true,
        is_archive: false,
        is_hidden: false,
        depth: 0,
        expanded: false,
        has_children: true,
        icon_kind: FilesEntryIconKind::Folder,
        thumbnail: None,
        cloud_state: FilesCloudState::Local,
        link_target: None,
        vcs_status: FilesVcsStatus::None,
        tag_ids: Vec::new(),
        match_spans: Vec::new(),
        content_snippet: None,
        parent_location: None,
    }
}

fn photo_entry(
    id: &str,
    path: &str,
    name: &str,
    size: &str,
    modified: &str,
    thumb: Pixels,
) -> FilesEntryItem {
    FilesEntryItem {
        id: id.into(),
        path: path.into(),
        name: name.into(),
        display_name: name.into(),
        kind_label: "JPEG".into(),
        size_label: size.into(),
        modified_label: modified.into(),
        is_dir: false,
        is_archive: false,
        is_hidden: false,
        depth: 0,
        expanded: false,
        has_children: false,
        icon_kind: FilesEntryIconKind::Image,
        thumbnail: Some(thumb),
        cloud_state: FilesCloudState::Local,
        link_target: None,
        vcs_status: FilesVcsStatus::None,
        tag_ids: Vec::new(),
        match_spans: Vec::new(),
        content_snippet: None,
        parent_location: None,
    }
}

/// `files-ql-v4-light`: 3 real cascading Miller Columns + right Inspector with image & EXIF.
pub(super) fn scene_ql_v4_light(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(false, false, false);
    state.view_mode = FilesViewMode::Columns;
    state.inspector_visible = true;
    state.column_widths = vec![186.0, 196.0, 212.0];

    let hero_path = r"C:\Users\Alex\Pictures\Kyoto-2026\DSC08412-sunrise.jpg".to_owned();
    let hero_px = build_photo_pixels(480, 320, 0.85);
    let col3_entries = vec![
        photo_entry(
            "kyoto-1",
            &hero_path,
            "DSC08412-sunrise.jpg",
            "8.4 MB",
            "2026/12/18 06:42",
            hero_px.clone(),
        ),
        photo_entry(
            "kyoto-2",
            r"C:\Users\Alex\Pictures\Kyoto-2026\DSC08419-arashiyama.jpg",
            "DSC08419-arashiyama.jpg",
            "7.1 MB",
            "2026/12/18 09:15",
            build_photo_pixels(360, 480, 0.35),
        ),
        photo_entry(
            "kyoto-3",
            r"C:\Users\Alex\Pictures\Kyoto-2026\DSC08427-kamo-river.jpg",
            "DSC08427-kamo-river.jpg",
            "6.9 MB",
            "2026/12/18 16:50",
            build_photo_pixels(480, 300, 0.62),
        ),
    ];

    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.title = "Kyoto-2026".into();
        tab.path = r"C:\Users\Alex\Pictures\Kyoto-2026".into();
        tab.entries = col3_entries.clone();
        tab.selected_ids = vec!["kyoto-1".into()];
        tab.focused_index = Some(0);
        tab.column_levels = vec![
            FilesColumnLevel {
                title: "Alex".into(),
                path: r"C:\Users\Alex".into(),
                entries: vec![
                    dir_entry("c1-desk", r"C:\Users\Alex\Desktop", "桌面"),
                    dir_entry("c1-dl", r"C:\Users\Alex\Downloads", "下载"),
                    dir_entry("c1-pic", r"C:\Users\Alex\Pictures", "图片"),
                    dir_entry("c1-doc", r"C:\Users\Alex\Documents", "文稿"),
                ],
                selected_path: Some(r"C:\Users\Alex\Pictures".into()),
            },
            FilesColumnLevel {
                title: "图片".into(),
                path: r"C:\Users\Alex\Pictures".into(),
                entries: vec![
                    dir_entry("c2-kyoto", r"C:\Users\Alex\Pictures\Kyoto-2026", "Kyoto-2026"),
                    dir_entry("c2-wall", r"C:\Users\Alex\Pictures\Wallpapers", "Wallpapers"),
                    dir_entry("c2-raw", r"C:\Users\Alex\Pictures\Studio-RAW", "Studio-RAW"),
                ],
                selected_path: Some(r"C:\Users\Alex\Pictures\Kyoto-2026".into()),
            },
            FilesColumnLevel {
                title: "Kyoto-2026".into(),
                path: r"C:\Users\Alex\Pictures\Kyoto-2026".into(),
                entries: col3_entries,
                selected_path: Some(hero_path.clone()),
            },
        ];
    }

    state.inline_preview = Some((
        hero_path.clone(),
        QuickLookPreviewKind::Image(Some(hero_px), 7008, 4672),
    ));
    state.inline_exif = Some((
        hero_path,
        QlExifStrip {
            camera: Some("Sony ILCE-7M4".into()),
            lens: Some("FE 35mm F1.4 GM".into()),
            settings_line: Some("35mm · f/2.0 · 1/500s · ISO 100".into()),
            dimensions: Some("7008 × 4672".into()),
        },
    ));
}

/// `files-ql-v4-dark`: Syntax-highlighted Rust code Quick Look with line numbers, "Load more
/// lines" button, and interactive Liquid Glass bottom action bar.
pub(super) fn scene_ql_v4_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    let span = |t: &str, kind: QlSyntaxTokenKind| QlHighlightedSpan {
        text: t.to_owned(),
        kind,
    };
    let lines = vec![
        QlHighlightedLine {
            line_no: 1,
            spans: vec![span("// Viewport-linked thumbnail scheduler for NanoFiles", QlSyntaxTokenKind::Comment)],
        },
        QlHighlightedLine {
            line_no: 2,
            spans: vec![
                span("pub fn ", QlSyntaxTokenKind::Keyword),
                span("compute_viewport_window", QlSyntaxTokenKind::Function),
                span("(total: ", QlSyntaxTokenKind::Plain),
                span("usize", QlSyntaxTokenKind::Type),
                span(", scroll: ", QlSyntaxTokenKind::Plain),
                span("f32", QlSyntaxTokenKind::Type),
                span(") -> (", QlSyntaxTokenKind::Plain),
                span("usize", QlSyntaxTokenKind::Type),
                span(", ", QlSyntaxTokenKind::Plain),
                span("usize", QlSyntaxTokenKind::Type),
                span(") {", QlSyntaxTokenKind::Plain),
            ],
        },
        QlHighlightedLine {
            line_no: 3,
            spans: vec![
                span("    let ", QlSyntaxTokenKind::Keyword),
                span("overscan = ", QlSyntaxTokenKind::Plain),
                span("24", QlSyntaxTokenKind::Number),
                span(";", QlSyntaxTokenKind::Plain),
            ],
        },
        QlHighlightedLine {
            line_no: 4,
            spans: vec![
                span("    let ", QlSyntaxTokenKind::Keyword),
                span("tier = ", QlSyntaxTokenKind::Plain),
                span("snap_thumbnail_tier_px", QlSyntaxTokenKind::Function),
                span("(", QlSyntaxTokenKind::Plain),
                span("192", QlSyntaxTokenKind::Number),
                span(");", QlSyntaxTokenKind::Plain),
            ],
        },
        QlHighlightedLine {
            line_no: 5,
            spans: vec![
                span("    let ", QlSyntaxTokenKind::Keyword),
                span("tag = ", QlSyntaxTokenKind::Plain),
                span("\"QL-P0-01\"", QlSyntaxTokenKind::String),
                span(";", QlSyntaxTokenKind::Plain),
            ],
        },
        QlHighlightedLine {
            line_no: 6,
            spans: vec![
                span("    (scroll.max(", QlSyntaxTokenKind::Plain),
                span("0.0", QlSyntaxTokenKind::Number),
                span(") as ", QlSyntaxTokenKind::Plain),
                span("usize", QlSyntaxTokenKind::Type),
                span(").saturating_sub(overscan).min(total);", QlSyntaxTokenKind::Plain),
            ],
        },
        QlHighlightedLine {
            line_no: 7,
            spans: vec![
                span("    (", QlSyntaxTokenKind::Plain),
                span("0", QlSyntaxTokenKind::Number),
                span(", total.min(overscan + tier as ", QlSyntaxTokenKind::Plain),
                span("usize", QlSyntaxTokenKind::Type),
                span("))", QlSyntaxTokenKind::Plain),
            ],
        },
        QlHighlightedLine {
            line_no: 8,
            spans: vec![span("}", QlSyntaxTokenKind::Plain)],
        },
    ];
    state.quick_look = FilesQuickLookState {
        visible: true,
        title: "preview_v4.rs".into(),
        path: r"C:\Projects\NanoDock\crates\feat-files\src\host\preview_v4.rs".into(),
        kind_label: "RS".into(),
        size_label: "42 KB".into(),
        modified_label: "2026/12/29 03:10".into(),
        preview_kind: QuickLookPreviewKind::HighlightedCode {
            lines,
            language: "rust".into(),
            encoding: "UTF-8".into(),
            has_more: true,
            total_bytes: 43_008,
        },
        can_prev: true,
        can_next: true,
        ..Default::default()
    };
}

/// `files-ql-v4-rt`: Pure-Rust Office XLSX multi-sheet preview in Reduce Transparency Dark.
pub(super) fn scene_ql_v4_rt(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, true, false);
    let doc = QlOfficeDoc::Xlsx {
        sheets: vec![
            QlOfficeSheet {
                name: "Q4 预算总览".into(),
                rows: vec![
                    vec!["模块".into(), "负责人".into(), "耗时 (ms)".into(), "状态".into()],
                    vec!["QL-P0-01 视口缩略图".into(), "NanoFiles".into(), "4.2".into(), "已验收".into()],
                    vec!["QL-P1-02 WinRT PDF".into(), "NanoFiles".into(), "28.5".into(), "已验收".into()],
                    vec!["QL-P1-03 纯 Rust Office".into(), "NanoFiles".into(), "11.8".into(), "已验收".into()],
                    vec!["QL-P2-02 照片墙瀑布流".into(), "NanoFiles".into(), "6.1".into(), "已验收".into()],
                ],
            },
            QlOfficeSheet {
                name: "性能基准".into(),
                rows: vec![
                    vec!["指标".into(), "目标".into(), "实测".into()],
                    vec!["10K 缩略图首屏".into(), "< 120ms".into(), "64ms".into()],
                ],
            },
            QlOfficeSheet {
                name: "发布清单".into(),
                rows: vec![vec!["版本".into(), "v4.0".into()]],
            },
        ],
        active_sheet: 0,
    };
    state.quick_look = FilesQuickLookState {
        visible: true,
        title: "2026-Q4-Release-Metrics.xlsx".into(),
        path: r"C:\Users\Alex\Downloads\2026-Q4-Release-Metrics.xlsx".into(),
        kind_label: "XLSX".into(),
        size_label: "148 KB".into(),
        modified_label: "2026/12/28 21:45".into(),
        preview_kind: QuickLookPreviewKind::Office(doc),
        can_prev: true,
        can_next: true,
        ..Default::default()
    };
}

/// `files-photos-dark`: Photos Wall Masonry grouped by `2026-12` / `2026-11` preserving
/// landscape/portrait aspect ratios with Year/Month Timeline Scrubber + Zoom pill + EXIF.
pub(super) fn scene_photos_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    state.view_mode = FilesViewMode::Photos;
    state.photos_row_height = 176.0;

    // 2026-12-18 UTC (~1797552000) and 2026-11-12 UTC (~1794441600)
    let specs: [(&str, &str, u32, u32, i64, f32, &str); 7] = [
        ("ph-1", "IMG_4021-alps.jpg", 2400, 1350, 1_797_600_000, 0.90, "24mm · f/2.0 · ISO 100"),
        ("ph-2", "IMG_4022-portrait.jpg", 1200, 1800, 1_797_580_000, 0.45, "50mm · f/1.4 · ISO 200"),
        ("ph-3", "IMG_4025-sunset.jpg", 2000, 1333, 1_797_560_000, 0.72, "35mm · f/2.8 · ISO 160"),
        ("ph-4", "IMG_4030-pano.jpg", 3200, 1280, 1_797_540_000, 0.25, "16mm · f/4.0 · ISO 100"),
        ("ph-5", "IMG_3810-autumn.jpg", 1800, 1200, 1_794_500_000, 0.80, "85mm · f/1.8 · ISO 400"),
        ("ph-6", "IMG_3814-street.jpg", 1200, 1600, 1_794_470_000, 0.15, "28mm · f/2.0 · ISO 640"),
        ("ph-7", "IMG_3820-harbor.jpg", 2200, 1400, 1_794_440_000, 0.55, "35mm · f/2.8 · ISO 125"),
    ];

    let mut entries = Vec::with_capacity(specs.len());
    state.photo_meta.clear();
    for (id, name, w, h, ts, hue, exif) in specs {
        let path = format!(r"C:\Users\Alex\Pictures\2026\{name}");
        let thumb_w = ((w as f32 / h as f32) * 180.0).clamp(110.0, 320.0) as u32;
        let thumb = build_photo_pixels(thumb_w, 180, hue);
        entries.push(photo_entry(id, &path, name, "5.2 MB", "2026/12/18 09:00", thumb));
        state.photo_meta.insert(
            path.to_ascii_lowercase(),
            PhotoEntryMeta {
                width: w,
                height: h,
                taken_unix_secs: Some(ts),
                modified_unix_secs: ts,
                exif_summary: Some(exif.to_owned()),
            },
        );
    }

    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.title = "图片".into();
        tab.path = r"C:\Users\Alex\Pictures\2026".into();
        tab.entries = entries;
        tab.selected_ids = vec!["ph-1".into()];
        tab.focused_index = Some(0);
    }
}
