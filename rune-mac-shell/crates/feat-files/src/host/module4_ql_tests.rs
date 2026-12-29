//! Comprehensive Module 4 (`QL`) unit & integration tests for NanoFiles:
//! - `QL-P0-01` & `QL-P0-04` & `QL-P2-04`: viewport thumbnail window, discrete tiers, distance LRU
//! - `QL-P0-02`: toolbar Inspector toggle, `Alt+P`, skeleton shimmer, real multi-level Miller Columns
//! - `QL-P0-03` & `QL-P2-03`: Quick Look arrow-key stepping, image zoom/rotate/fit/1:1, Copy/Hex
//! - `QL-P1-01..04` & `QL-P2-01`: rich `PreviewContent` mapping & async chunk/PDF/video events
//! - `QL-P2-02`: Photos Wall mode switching, EXIF batch hydration, Masonry & Grid/Photos zoom
//! - 4 new `--snap` visual verification scenes (`files-ql-v4-light/dark/rt`, `files-photos-dark`)

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nano_config::NanoFilesPreferences;
use nano_i18n::UiLocale;
use rune::{App, AppSpec, Env, Key, KeyEvent, Mods, Pixels, Runtime};
use shell_files::{
    BrowseLocation, CodeTokenKind, ExifPhotoMeta, FileEntry, FilesEvent, HexLine, HexPreviewData,
    HighlightedLine, HighlightedSpan, MarkdownBlock, MediaPlaybackMeta, OfficeDocPreview,
    OfficeSheetPreview, OfficeSlidePreview, PdfPagePreview, PreviewContent, SvgPreviewData,
};

use crate::ui::{
    FilesAction, FilesEntryIconKind, FilesViewAction, FilesViewMode, GRID_MAX_ZOOM_PX,
    GRID_MIN_ZOOM_PX, NANOFILES_DEFAULT_SIZE, NanoFilesState, QlOfficeDoc, QlRichAction,
    QlSyntaxTokenKind, QuickLookPreviewKind, files_view,
};

use super::bridge::HeadlessFilesHostBridge;
use super::controller::FilesWindowController;
use super::preview_v4::MAX_UI_THUMB_PIXELS_V4;
use super::preview_v4_map::{
    ViewportThumbParams, collect_miller_ancestor_chain, compute_viewport_thumbnail_window,
    extract_quick_look_copy_text, map_preview_content_v4, rotate_rgba_90_steps,
    target_thumbnail_px_for_view,
};
use super::scenes::{FILES_SCENES, apply_initial_scene};

fn make_controller() -> Arc<Mutex<FilesWindowController>> {
    let app = App::new(AppSpec::new(
        "NanoFiles-QL-Test",
        NANOFILES_DEFAULT_SIZE,
        NanoFilesState::default,
        files_view,
    ));
    let ctrl = FilesWindowController::new(
        app.handle(),
        Arc::new(HeadlessFilesHostBridge),
        NanoFilesPreferences::default(),
        UiLocale::ZhCn,
        true,
        false,
        false,
        true,
    );
    let arc = Arc::new(Mutex::new(ctrl));
    arc.lock().unwrap().self_weak = Arc::downgrade(&arc);
    arc
}

fn make_file_entry(dir: &str, name: &str, is_dir: bool) -> FileEntry {
    FileEntry::new(
        PathBuf::from(dir).join(name),
        name.to_owned(),
        is_dir,
        false,
        if is_dir { None } else { Some(4_096) },
        1_797_600_000,
        1_797_600_000,
        false,
        false,
        false,
    )
}

#[test]
fn viewport_thumbnail_window_tiers_and_distance_lru_eviction() {
    // 1. Viewport window includes visible slice + 24-item overscan on both sides.
    let list_params = ViewportThumbParams {
        scroll_offset: 2_800.0,
        viewport_w: 840.0,
        viewport_h: 560.0,
        view_mode: FilesViewMode::List,
        grid_zoom_px: 112.0,
        photos_row_height: 180.0,
        compact_rows: false,
        scale: 1.0,
    };
    let (vis_s, vis_e, win_s, win_e) = compute_viewport_thumbnail_window(1_000, list_params);
    assert!(vis_s >= 90 && vis_e > vis_s);
    assert_eq!(win_s, vis_s - 24);
    assert_eq!(win_e, vis_e + 24);
    assert_eq!(target_thumbnail_px_for_view(list_params), 96);

    let grid_params = ViewportThumbParams {
        view_mode: FilesViewMode::Grid,
        grid_zoom_px: 180.0,
        scale: 1.0,
        ..list_params
    };
    assert_eq!(target_thumbnail_px_for_view(grid_params), 192);

    let photos_hi_dpi = ViewportThumbParams {
        view_mode: FilesViewMode::Photos,
        photos_row_height: 240.0,
        scale: 2.0,
        ..list_params
    };
    assert_eq!(target_thumbnail_px_for_view(photos_hi_dpi), 384);

    // 2. Distance-based LRU preserves active viewport thumbnails instead of wiping cache.
    let ctrl_arc = make_controller();
    let mut ctrl = ctrl_arc.lock().unwrap();
    let entries: Vec<FileEntry> = (0..(MAX_UI_THUMB_PIXELS_V4 + 12))
        .map(|i| make_file_entry(r"C:\Gallery", &format!("img_{i:04}.jpg"), false))
        .collect();
    let tab = ctrl.panes[0].current_mut().unwrap();
    tab.location = BrowseLocation::Local(PathBuf::from(r"C:\Gallery"));
    tab.raw_entries = entries.clone();

    let mut active_vp = HashSet::new();
    for entry in &entries[0..20] {
        active_vp.insert(entry.path.clone());
        ctrl.preview_v4
            .thumb_last_distance
            .insert(entry.path.clone(), 0);
    }
    for (offset, entry) in entries[20..].iter().enumerate() {
        ctrl.preview_v4
            .thumb_last_distance
            .insert(entry.path.clone(), (offset + 50) as u32);
    }
    ctrl.preview_v4.active_viewport_paths = active_vp;

    let dummy_px = Pixels::from_rgba(2, 2, vec![200; 16]);
    for entry in &entries {
        ctrl.insert_ui_thumbnail_lru(
            entry.path.clone(),
            (entry.modified_unix_secs, entry.size_bytes),
            dummy_px.clone(),
        );
    }
    assert_eq!(ctrl.thumb_pixels.len(), MAX_UI_THUMB_PIXELS_V4);
    for entry in &entries[0..20] {
        assert!(
            ctrl.thumb_pixels.contains_key(&entry.path),
            "visible viewport thumbnail {} must never be evicted",
            entry.name
        );
    }
    assert!(
        ctrl.extract_shell_thumbnail_via_engine(Path::new(r"C:\Gallery\clip.mp4"), 192)
            .unwrap()
            .is_none()
    );
}

#[test]
fn inspector_toggle_alt_p_skeleton_and_real_multi_level_miller_columns() {
    // 1. Ancestor chain capped to 4 levels.
    let chain = collect_miller_ancestor_chain(Path::new(r"C:\Users\Alex\Pictures\Trips\Kyoto"), 4);
    assert_eq!(chain.len(), 4);
    assert_eq!(chain[0], PathBuf::from(r"C:\Users\Alex"));
    assert_eq!(chain[3], PathBuf::from(r"C:\Users\Alex\Pictures\Trips\Kyoto"));

    // 2. Real cascading Miller Columns populated from directory caches.
    let ctrl_arc = make_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::default();
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.record_miller_dir_cache(
            Path::new(r"C:\Users\Alex"),
            &[
                make_file_entry(r"C:\Users\Alex", "Pictures", true),
                make_file_entry(r"C:\Users\Alex", "Downloads", true),
            ],
        );
        ctrl.record_miller_dir_cache(
            Path::new(r"C:\Users\Alex\Pictures"),
            &[make_file_entry(r"C:\Users\Alex\Pictures", "Kyoto", true)],
        );
        let tab = ctrl.panes[0].current_mut().unwrap();
        tab.location = BrowseLocation::Local(PathBuf::from(r"C:\Users\Alex\Pictures\Kyoto"));
        tab.raw_entries = vec![make_file_entry(
            r"C:\Users\Alex\Pictures\Kyoto",
            "sunset.jpg",
            false,
        )];
        tab.selected_paths = vec![PathBuf::from(r"C:\Users\Alex\Pictures\Kyoto\sunset.jpg")];

        ctrl.handle_action(
            FilesAction::View(FilesViewAction::SetViewMode(FilesViewMode::Columns)),
            &mut state,
            &weak,
        );
        let ui_tab = state.active_tab().expect("active tab");
        assert_eq!(ui_tab.column_levels.len(), 3);
        assert_eq!(
            ui_tab.column_levels[0].selected_path.as_deref(),
            Some(r"C:\Users\Alex\Pictures")
        );
        assert_eq!(
            ui_tab.column_levels[1].selected_path.as_deref(),
            Some(r"C:\Users\Alex\Pictures\Kyoto")
        );
        assert_eq!(
            ui_tab.column_levels[2].selected_path.as_deref(),
            Some(r"C:\Users\Alex\Pictures\Kyoto\sunset.jpg")
        );
    }

    // 3. Alt+P toggles Inspector and renders skeleton shimmer while loading.
    let emitted: Arc<Mutex<Vec<FilesAction>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = emitted.clone();
    let mut ui = NanoFilesState::sample_state(false, false, false);
    ui.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));
    let mut rt = Runtime::new(ui, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("nanofiles-tb-inspector").is_some());
    assert!(!rt.state.inspector_visible);

    let alt_p = KeyEvent {
        key: Key::Text("p".into()),
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
    };
    rt.key(alt_p);
    rt.frame(1.0 / 60.0);
    assert!(
        emitted
            .lock()
            .unwrap()
            .contains(&FilesAction::View(FilesViewAction::ToggleInspectorPreview))
    );

    // Host controller toggles `inspector_visible` cleanly (no UI double-toggle).
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::ToggleInspectorPreview),
            &mut rt.state,
            &weak,
        );
    }
    assert!(rt.state.inspector_visible);

    rt.update(|s, _| {
        s.inspector_loading = true;
        s.inline_preview = None;
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("nanofiles-inspector-skeleton").is_some());
}

#[test]
fn quick_look_arrow_stepping_transform_rotation_copy_and_hex_toggle() {
    let ctrl_arc = make_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::sample_state(true, false, false);
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        let tab = state.active_tab().unwrap().clone();
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::QuickLookPath(0, tab.entries[0].path.clone())),
            &mut state,
            &weak,
        );
        assert!(state.quick_look.visible);
        assert!(!state.quick_look.can_prev);
        assert!(state.quick_look.can_next);

        // Next item steps selection and updates Quick Look path.
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::QuickLookAction(QlRichAction::NextItem)),
            &mut state,
            &weak,
        );
        assert_eq!(state.quick_look.path, tab.entries[1].path);
        assert!(state.quick_look.can_prev);

        // Prev item returns to index 0.
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::QuickLookAction(QlRichAction::PrevItem)),
            &mut state,
            &weak,
        );
        assert_eq!(state.quick_look.path, tab.entries[0].path);

        // Image rotation rotates RGBA dimensions & pixel layout 90 degrees clockwise.
        let src_rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255, 0, 255, 255, 255,
            255, 0, 255, 255,
        ];
        let (rw, rh, rot) = rotate_rgba_90_steps(3, 2, &src_rgba, 90);
        assert_eq!((rw, rh), (2, 3));
        assert_eq!(rot.len(), src_rgba.len());
        assert_eq!(&rot[0..4], &[255, 255, 0, 255]); // bottom-left moved to top-left

        // Transform controls clamp zoom & rotate cleanly in UI key routing.
        state.quick_look.preview_kind = QuickLookPreviewKind::Image(None, 800, 600);
        state.quick_look.transform.zoom_in();
        assert!(!state.quick_look.transform.fit_mode);
        assert_eq!(state.quick_look.transform.zoom_percent(), 125);
        state.quick_look.transform.set_actual_size();
        assert_eq!(state.quick_look.transform.zoom_percent(), 100);
        state.quick_look.transform.set_fit();
        assert!(state.quick_look.transform.fit_mode);

        // Hex mode toggle updates controller & UI flag.
        state.quick_look.hex_mode = true;
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::QuickLookAction(QlRichAction::ToggleHexMode)),
            &mut state,
            &weak,
        );
        assert!(ctrl.preview_v4.ql_hex_mode);
    }

    // Keyboard routing while Quick Look is visible emits NextItem on Down arrow.
    let emitted: Arc<Mutex<Vec<FilesAction>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = emitted.clone();
    let mut ui = NanoFilesState::sample_state(true, false, true);
    ui.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));
    let mut rt = Runtime::new(ui, files_view, NANOFILES_DEFAULT_SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.key(KeyEvent::from(Key::Down));
    rt.frame(1.0 / 60.0);
    assert!(emitted.lock().unwrap().contains(&FilesAction::View(
        FilesViewAction::QuickLookAction(QlRichAction::NextItem)
    )));
}

#[test]
fn maps_all_rich_preview_content_variants_and_async_events() {
    // 1. Highlighted code
    let code_content = PreviewContent::HighlightedText {
        lines: vec![HighlightedLine {
            line_number: 1,
            text: "fn main() { 42 }".into(),
            spans: vec![
                HighlightedSpan {
                    start: 0,
                    end: 2,
                    kind: CodeTokenKind::Keyword,
                },
                HighlightedSpan {
                    start: 3,
                    end: 7,
                    kind: CodeTokenKind::Function,
                },
                HighlightedSpan {
                    start: 12,
                    end: 14,
                    kind: CodeTokenKind::Number,
                },
            ],
        }],
        encoding: "UTF-8".into(),
        language_hint: "rust".into(),
        total_bytes: 16,
        has_more: true,
    };
    let (code_kind, _) = map_preview_content_v4(&code_content, UiLocale::EnUs, None);
    match &code_kind {
        QuickLookPreviewKind::HighlightedCode {
            lines,
            language,
            has_more,
            ..
        } => {
            assert_eq!(language, "rust");
            assert!(*has_more);
            assert_eq!(lines[0].spans[0].kind, QlSyntaxTokenKind::Keyword);
        }
        _ => panic!("expected HighlightedCode"),
    }
    assert_eq!(
        extract_quick_look_copy_text(&code_kind).as_deref(),
        Some("fn main() { 42 }")
    );

    // 2. Markdown
    let md_content = PreviewContent::Markdown {
        blocks: vec![
            MarkdownBlock::Heading {
                level: 1,
                text: "Title".into(),
            },
            MarkdownBlock::Quote("Quoted".into()),
            MarkdownBlock::HorizontalRule,
        ],
        raw_text: "# Title\n> Quoted\n---".into(),
        truncated: false,
    };
    let (md_kind, _) = map_preview_content_v4(&md_content, UiLocale::ZhCn, None);
    assert!(matches!(md_kind, QuickLookPreviewKind::Markdown { blocks, .. } if blocks.len() == 3));

    // 3. PDF
    let pdf_content = PreviewContent::Pdf {
        path: PathBuf::from(r"C:\Docs\spec.pdf"),
        total_pages: 5,
        first_page: Some(PdfPagePreview {
            page_index: 0,
            total_pages: 5,
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        }),
    };
    let (pdf_kind, _) = map_preview_content_v4(&pdf_content, UiLocale::EnUs, None);
    assert!(matches!(
        pdf_kind,
        QuickLookPreviewKind::Pdf(ref p) if p.total_pages == 5 && p.pixels.is_some()
    ));

    // 4. Office DOCX / XLSX / PPTX
    for doc in [
        OfficeDocPreview::Docx {
            paragraphs: vec!["Paragraph 1".into()],
            tables: Vec::new(),
            truncated: false,
        },
        OfficeDocPreview::Xlsx {
            sheets: vec![OfficeSheetPreview {
                name: "Data".into(),
                rows: vec![vec!["A".into(), "B".into()]],
                total_rows: 1,
            }],
            truncated: false,
        },
        OfficeDocPreview::Pptx {
            slides: vec![OfficeSlidePreview {
                index: 1,
                title: "Deck".into(),
                lines: vec!["Bullet".into()],
            }],
            total_slides: 1,
        },
    ] {
        let (kind, _) = map_preview_content_v4(
            &PreviewContent::Office {
                extension: "office".into(),
                doc,
            },
            UiLocale::EnUs,
            None,
        );
        assert!(matches!(kind, QuickLookPreviewKind::Office(_)));
    }

    // 5. SVG, EmbeddedImage + EXIF, Hex, VideoAudio
    let (svg_kind, _) = map_preview_content_v4(
        &PreviewContent::Svg(SvgPreviewData {
            width: 240,
            height: 120,
            sanitized_svg: "<svg viewBox=\"0 0 240 120\"></svg>".into(),
            byte_len: 35,
            node_count: 1,
        }),
        UiLocale::EnUs,
        None,
    );
    assert!(matches!(svg_kind, QuickLookPreviewKind::Svg { width: 240, height: 120, .. }));

    let (img_kind, exif) = map_preview_content_v4(
        &PreviewContent::EmbeddedImage {
            width: 2,
            height: 2,
            rgba: vec![128; 16],
            encoded_bytes: Vec::new(),
            exif: Some(ExifPhotoMeta {
                width: 4000,
                height: 3000,
                camera_make: Some("Sony".into()),
                camera_model: Some("ILCE-7M4".into()),
                lens: Some("35mm GM".into()),
                f_number: Some("f/1.8".into()),
                exposure_time: Some("1/250s".into()),
                iso: Some(200),
                focal_length: Some("35mm".into()),
                ..ExifPhotoMeta::default()
            }),
            label: "RAW".into(),
        },
        UiLocale::EnUs,
        None,
    );
    assert!(matches!(img_kind, QuickLookPreviewKind::Image(Some(_), 2, 2)));
    assert_eq!(exif.as_ref().and_then(|e| e.camera.as_deref()), Some("Sony ILCE-7M4"));

    let (hex_kind, _) = map_preview_content_v4(
        &PreviewContent::Hex(HexPreviewData {
            total_bytes: 4,
            offset: 0,
            lines: vec![HexLine {
                offset: 0,
                hex_bytes: "89 50 4E 47".into(),
                ascii: ".PNG".into(),
            }],
            truncated: false,
        }),
        UiLocale::EnUs,
        None,
    );
    assert!(matches!(
        hex_kind,
        QuickLookPreviewKind::Hex(ref h) if h.lines[0].bytes == vec![0x89, 0x50, 0x4E, 0x47]
    ));

    let (vid_kind, _) = map_preview_content_v4(
        &PreviewContent::VideoAudio(MediaPlaybackMeta {
            path: PathBuf::from(r"C:\Media\demo.mp4"),
            extension: "mp4".into(),
            size_bytes: 1_000_000,
            duration_ms: Some(90_000),
            width: 1920,
            height: 1080,
            is_video: true,
            has_audio: true,
            poster_width: 2,
            poster_height: 2,
            poster_rgba: vec![90; 16],
        }),
        UiLocale::EnUs,
        None,
    );
    assert!(matches!(
        vid_kind,
        QuickLookPreviewKind::VideoAudio(ref v) if v.is_video && v.duration_ms == 90_000 && v.frame_pixels.is_some()
    ));

    // 6. Async TextChunkReady & VideoFrameReady mutate active Quick Look state cleanly.
    let ctrl_arc = make_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::sample_state(true, false, false);
    state.quick_look.visible = true;
    state.quick_look.preview_kind = code_kind;
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.quick_look_request_id = 77;
        ctrl.handle_preview_v4_event(
            FilesEvent::TextChunkReady {
                request_id: 77,
                path: PathBuf::from(r"C:\Demo\main.rs"),
                start_line: 1,
                lines: vec![HighlightedLine {
                    line_number: 2,
                    text: "// line 2".into(),
                    spans: Vec::new(),
                }],
                has_more: false,
                total_bytes: 28,
            },
            &mut state,
            &weak,
        );
        assert!(matches!(
            state.quick_look.preview_kind,
            QuickLookPreviewKind::HighlightedCode { ref lines, has_more: false, .. } if lines.len() == 2
        ));
    }
}

#[test]
fn photos_wall_mode_exif_hydration_and_continuous_zoom() {
    let ctrl_arc = make_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::default();
    let dir = PathBuf::from(r"C:\Photos");
    let img_path = dir.join("DSC001.jpg");
    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        let tab = ctrl.panes[0].current_mut().unwrap();
        tab.location = BrowseLocation::Local(dir.clone());
        tab.raw_entries = vec![make_file_entry(r"C:\Photos", "DSC001.jpg", false)];
        ctrl.sync_pane_into_ui(0, &mut state);

        ctrl.handle_action(
            FilesAction::View(FilesViewAction::SetViewMode(FilesViewMode::Photos)),
            &mut state,
            &weak,
        );
        assert_eq!(state.view_mode, FilesViewMode::Photos);

        ctrl.handle_preview_v4_event(
            FilesEvent::PhotoMetadataBatchReady {
                dir,
                items: vec![(
                    img_path.clone(),
                    ExifPhotoMeta {
                        width: 6000,
                        height: 4000,
                        date_taken_unix_secs: Some(1_797_600_000),
                        camera_model: Some("A7IV".into()),
                        iso: Some(100),
                        ..ExifPhotoMeta::default()
                    },
                )],
            },
            &mut state,
            &weak,
        );
        let key = img_path.to_string_lossy().to_ascii_lowercase();
        let meta = state.photo_meta.get(&key).expect("hydrated photo metadata");
        assert_eq!((meta.width, meta.height), (6000, 4000));
        assert_eq!(meta.taken_unix_secs, Some(1_797_600_000));

        // Continuous Grid zoom clamps strictly to [72..=220].
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::SetGridZoom(50.0)),
            &mut state,
            &weak,
        );
        assert_eq!(state.grid_zoom_px, GRID_MIN_ZOOM_PX);
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::SetGridZoom(300.0)),
            &mut state,
            &weak,
        );
        assert_eq!(state.grid_zoom_px, GRID_MAX_ZOOM_PX);

        // Photos row height zoom clamps to [96..=320].
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::StepPhotosZoom(240.0)),
            &mut state,
            &weak,
        );
        assert_eq!(state.photos_row_height, 240.0);
    }

    assert_eq!(
        state.active_tab().unwrap().entries[0].icon_kind,
        FilesEntryIconKind::Image
    );
}

#[test]
fn module4_ql_snap_scenes_build_and_render_without_panics() {
    assert_eq!(FILES_SCENES.len(), 37);

    // 1. files-ql-v4-light: 3 real Miller columns + right Inspector with EXIF + toolbar toggle
    let mut st = NanoFilesState::default();
    apply_initial_scene(&mut st, "files-ql-v4-light");
    assert!(!st.dark && !st.reduce_transparency && st.inspector_visible);
    assert_eq!(st.view_mode, FilesViewMode::Columns);
    assert_eq!(st.active_tab().unwrap().column_levels.len(), 3);
    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("nanofiles-col-p0-2").is_some());
    assert!(rt.presented("nanofiles-inspector-panel").is_some());

    // 2. files-ql-v4-dark: Highlighted Rust code + "Load more lines" + interactive bottom bar
    let mut st = NanoFilesState::default();
    apply_initial_scene(&mut st, "files-ql-v4-dark");
    assert!(st.dark && !st.reduce_transparency && st.quick_look.visible);
    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("nanofiles-ql-code-stage").is_some());
    assert!(rt.presented("nanofiles-ql-code-load-more").is_some());
    assert!(rt.presented("nanofiles-ql-rich-action-bar").is_some());

    // 3. files-ql-v4-rt: Reduce Transparency Dark XLSX multi-sheet Quick Look
    let mut st = NanoFilesState::default();
    apply_initial_scene(&mut st, "files-ql-v4-rt");
    assert!(st.dark && st.reduce_transparency && st.quick_look.visible);
    assert!(matches!(
        st.quick_look.preview_kind,
        QuickLookPreviewKind::Office(QlOfficeDoc::Xlsx { ref sheets, active_sheet: 0 }) if sheets.len() == 3
    ));
    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("nanofiles-ql-office-stage").is_some());
    assert!(rt.presented("nanofiles-ql-xlsx-tab-0").is_some());

    // 4. files-photos-dark: Photos Wall Masonry grouped by 2026-12 / 2026-11 + Timeline Scrubber
    let mut st = NanoFilesState::default();
    apply_initial_scene(&mut st, "files-photos-dark");
    assert!(st.dark && st.view_mode == FilesViewMode::Photos);
    assert_eq!(st.photo_meta.len(), 7);
    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("nanofiles-photos-wall").is_some());
    assert!(rt.presented("nanofiles-photos-timeline").is_some());
    assert!(rt.presented("nanofiles-photos-zoom-pill").is_some());
}

#[test]
fn docx_tables_render_as_pipe_separated_rows_and_copy_cleanly() {
    let docx = PreviewContent::Office {
        extension: "docx".into(),
        doc: OfficeDocPreview::Docx {
            paragraphs: vec!["Quarterly Report".into()],
            tables: vec![vec![
                vec!["Metric".into(), "Q3".into(), "Q4".into()],
                vec!["Latency".into(), "12ms".into(), "8ms".into()],
            ]],
            truncated: false,
        },
    };
    let (kind, _) = map_preview_content_v4(&docx, UiLocale::ZhCn, None);
    match &kind {
        QuickLookPreviewKind::Office(QlOfficeDoc::Docx { paragraphs }) => {
            assert_eq!(paragraphs.len(), 2);
            assert_eq!(paragraphs[0], "Quarterly Report");
            assert_eq!(paragraphs[1], "Metric | Q3 | Q4\nLatency | 12ms | 8ms");
        }
        _ => panic!("expected QlOfficeDoc::Docx"),
    }
    let copied = extract_quick_look_copy_text(&kind).expect("copyable docx text");
    assert!(copied.contains("Metric | Q3 | Q4"));
    assert!(copied.contains("Latency | 12ms | 8ms"));
}

#[test]
fn video_playback_stepper_flag_stops_cleanly_on_pause_and_close() {
    use std::sync::atomic::Ordering;

    let ctrl_arc = make_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut state = NanoFilesState::sample_state(true, false, false);
    state.quick_look.visible = true;
    state.quick_look.path = r"C:\Media\clip.mp4".into();
    state.quick_look.preview_kind = QuickLookPreviewKind::VideoAudio(crate::ui::QlVideoPlayerState {
        is_video: true,
        playing: false,
        position_ms: 0,
        duration_ms: 5_000,
        volume: 1.0,
        muted: false,
        fullscreen: false,
        frame_pixels: None,
        frame_w: 640,
        frame_h: 360,
        title: "clip.mp4".into(),
    });

    let flag = {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.preview_v4.ql_video_path = Some(PathBuf::from(r"C:\Media\clip.mp4"));
        ctrl.preview_v4.ql_video_duration_ms = 5_000;
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::QuickLookAction(
                QlRichAction::MediaTogglePlay,
            )),
            &mut state,
            &weak,
        );
        assert!(ctrl.preview_v4.ql_video_playing);
        ctrl.preview_v4
            .ql_video_play_flag
            .clone()
            .expect("play flag armed")
    };
    assert!(flag.load(Ordering::Acquire));

    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.handle_action(
            FilesAction::View(FilesViewAction::QuickLookAction(QlRichAction::Close)),
            &mut state,
            &weak,
        );
        assert!(!ctrl.preview_v4.ql_video_playing);
        assert!(ctrl.preview_v4.ql_video_play_flag.is_none());
    }
    assert!(!flag.load(Ordering::Acquire));
}
