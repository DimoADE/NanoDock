use super::*;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, precompiled_misses};
use rune::{Color, Cx, Env, Icon, Runtime, col, el, row};

fn maybe_save_qa_png(name: &str, w: u32, h: u32, rgba: &[u8]) {
    if let Ok(dir) = std::env::var("MACOS_KIT_BATCH2_QA_DIR") {
        let path = std::path::PathBuf::from(dir).join(name);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(file) = std::fs::File::create(&path) {
            let writer = std::io::BufWriter::new(file);
            let mut enc = png::Encoder::new(writer, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            if let Ok(mut pw) = enc.write_header() {
                let _ = pw.write_image_data(rgba);
            }
        }
    }
}

#[test]
fn icons_and_21_pointers_preserve_exact_viewboxes_hotspots_and_no_distortion() {
    assert!(MacIcon::ALL.len() >= 48);
    assert_eq!(PointerKind::ALL.len(), 21);

    // 1. All MacIcon entries rasterize non-empty monochrome glyph coverage.
    for (name, ic) in MacIcon::ALL {
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "MacIcon {name} ({}) rasterized empty",
            ic.name
        );
    }

    // Verify XMARK_CIRCLE_FILL cuts out a transparent X in the circle center (evenodd hole).
    let xmk_cov = rune::text::icon_coverage(&MacIcon::XMARK_CIRCLE_FILL, 32);
    let center_idx = 16 * 32 + 16;
    assert!(
        xmk_cov[center_idx] < 64,
        "XMARK_CIRCLE_FILL center should be cut out (transparent X), got alpha {}",
        xmk_cov[center_idx]
    );
    // Verify ring around the center is solid.
    let ring_idx = 6 * 32 + 16;
    assert!(
        xmk_cov[ring_idx] > 200,
        "XMARK_CIRCLE_FILL circle body should be solid, got alpha {}",
        xmk_cov[ring_idx]
    );

    // 2. Verify all 21 PointerKinds have exact native viewBoxes, zero translate/scale hacks,
    //    valid hex colors for Kind::Color, and exact official hotspots.
    let mut ts = rune::text::TextSystem::new(&[], ("sans-serif", "monospace"));
    for ptr in PointerKind::ALL {
        let ic = ptr.icon();
        let svg = ptr.svg();
        let (nw, nh) = ptr.native_size();
        let (hx, hy) = ptr.hotspot();

        let expected_vb = format!("viewBox=\"0 0 {} {}\"", nw as u32, nh as u32);
        assert!(
            svg.contains(&expected_vb),
            "{:?} SVG missing exact `{expected_vb}`",
            ptr
        );
        assert!(
            !ic.body.contains("scale(0.8330)") && !ic.body.contains("transform=\"translate("),
            "{:?} must not contain legacy translate/scale distortion",
            ptr
        );
        assert_eq!(
            ic.view,
            nw.max(nh),
            "{:?} Icon::view must equal max(native_size)",
            ptr
        );
        assert!(
            hx >= 0.0 && hx <= nw && hy >= 0.0 && hy <= nh,
            "{:?} hotspot ({hx}, {hy}) outside native_size ({nw}, {nh})",
            ptr
        );
        assert_eq!(
            ts.icon_kind(ic),
            rune::text::IconKind::Color,
            "{:?} must classify as Rune IconKind::Color so resvg preserves black/white/gradients",
            ptr
        );
        let px = ts
            .color_icon(ic, ic.view.round() as u32 * 2, rune::Color::BLACK, false)
            .unwrap_or_else(|| panic!("{:?} failed to rasterize via resvg", ptr));
        let (pw, ph) = px.size();
        assert!(pw > 0 && ph > 0, "{:?} rasterized to 0×0", ptr);
    }

    // Exact non-square native_size & hotspot assertions.
    assert_eq!(PointerKind::Default.native_size(), (28.0, 29.0));
    assert_eq!(PointerKind::Default.hotspot(), (14.0, 12.982));
    assert_eq!(PointerKind::DefaultWithMenuBadge.native_size(), (30.0, 41.0));
    assert_eq!(PointerKind::DefaultWithMenuBadge.hotspot(), (14.0, 12.982));
    assert_eq!(PointerKind::HandPointing.native_size(), (28.0, 31.0));
    assert_eq!(PointerKind::HandPointing.hotspot(), (14.0, 14.0));
    assert_eq!(PointerKind::Beachball.native_size(), (28.0, 28.0));
    assert_eq!(PointerKind::Beachball.hotspot(), (14.5, 14.5));
    assert_eq!(PointerKind::Cross.hotspot(), (14.5, 14.5));
    assert_eq!(PointerKind::ZoomIn.hotspot(), (15.0, 15.0));
    assert_eq!(PointerKind::ResizeLeft.hotspot(), (14.0, 14.0));
    assert_eq!(PointerKind::ResizeRight.hotspot(), (14.0, 14.0));
    assert_eq!(PointerKind::ResizeUp.hotspot(), (14.0, 14.0));
    assert_eq!(PointerKind::ResizeDown.hotspot(), (14.0, 14.0));

    // Beachball must include all 6 official linearGradients + drop shadow filter.
    let bb = PointerKind::Beachball.icon().body;
    assert_eq!(bb.matches("<linearGradient").count(), 6);
    assert!(bb.contains("filter0_d_2302_7074") && bb.contains("0.4049"));
    for stop in [
        "#FFD305", "#FDCF01", "#52CF30", "#3BBD1C", "#14ADF6", "#1191F4",
        "#CA70E1", "#B452CB", "#FF645D", "#FF4332", "#FBB114", "#FF9508",
    ] {
        assert!(bb.contains(stop), "Beachball missing official stop {stop}");
    }

    // Verify all 21 pointer icons build cleanly into Rune elements.
    fn view(_: &(), _: &mut Cx<()>) -> rune::El {
        let mut r = row();
        for ptr in PointerKind::ALL {
            r = r.child(rune::icon(ptr.icon(), ptr.icon().view));
        }
        r
    }
    let mut rt = Runtime::new((), view, (860.0, 60.0), Env::new(true, 1.5));
    rt.frame(0.0);
    assert!(!rt.instances.is_empty());
}

#[test]
fn offscreen_gpu_beachball_renders_6_chromatic_petals_and_drop_shadow() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("macos-kit icons GPU test: skipping (no headless adapter)");
        return;
    };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    fn view(_: &(), _: &mut Cx<()>) -> rune::El {
        el().w_full()
            .h_full()
            .child(rune::icon(PointerKind::Beachball.icon(), 56.0))
    }
    let mut rt = Runtime::new((), view, (56.0, 56.0), Env::new(false, 1.0));
    rt.set_transparent(true);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    let target = Offscreen::new(&gpu.device, 56, 56);
    macos_optical::render_runtime_to_offscreen(
        &mut renderer,
        &gpu.device,
        &gpu.queue,
        &target,
        &mut rt,
    );
    let rgba = target.read(&gpu.device);

    // Verify multiple distinct saturated color channels exist (yellow/green/blue/purple/red/orange).
    let mut has_warm = false;
    let mut has_green = false;
    let mut has_blue = false;
    for px in rgba.as_chunks::<4>().0 {
        if px[3] > 180 {
            if px[0] > 200 && px[2] < 100 {
                has_warm = true;
            }
            if px[1] > 170 && px[0] < 120 && px[2] < 100 {
                has_green = true;
            }
            if px[2] > 200 && px[0] < 80 {
                has_blue = true;
            }
        }
    }
    assert!(
        has_warm && has_green && has_blue,
        "Beachball must render saturated warm/green/blue petals (warm={has_warm}, green={has_green}, blue={has_blue})"
    );
    // Circle ends at y=24.5 * 2 = 49px; drop shadow (dy=1, r=2) extends below y=50 with translucent dark alpha.
    let shadow_row = (51 * 56 + 28) * 4;
    assert!(
        rgba[shadow_row + 3] > 5 && rgba[shadow_row + 3] < 160,
        "Beachball drop shadow should be visible below y=49px, got alpha {}",
        rgba[shadow_row + 3]
    );

    // Render an inspectable 21-pointer + control glyph QA contact sheet with hotspot crosshairs!
    fn pointers_sheet_view(_: &(), _: &mut Cx<()>) -> rune::El {
        let mut grid = col().padding(16.0).gap(12.0);
        for chunk in PointerKind::ALL.chunks(7) {
            let mut r = row().gap(12.0);
            for &ptr in chunk {
                let ic = ptr.icon();
                let (hx, hy) = ptr.hotspot();
                // Render each pointer at 2x native point scale with a 1px red crosshair at exact hotspot.
                let s = 2.0_f32;
                let cell = el()
                    .size(88.0, 92.0)
                    .radius(10.0)
                    .fill(crate::tokens::colors::srgb_hex(0xD8DCE4, 1.0))
                    .child(el().absolute(4.0, 4.0).child(rune::icon(ic, ic.view * s)))
                    .child(
                        el().absolute(4.0 + hx * s - 4.0, 4.0 + hy * s - 0.5)
                            .size(8.0, 1.0)
                            .fill(crate::tokens::colors::srgb_hex(0xFF2020, 1.0)),
                    )
                    .child(
                        el().absolute(4.0 + hx * s - 0.5, 4.0 + hy * s - 4.0)
                            .size(1.0, 8.0)
                            .fill(crate::tokens::colors::srgb_hex(0xFF2020, 1.0)),
                    );
                r = r.child(cell);
            }
            grid = grid.child(r);
        }
        let glyphs = row()
            .gap(16.0)
            .child(rune::icon(&MacIcon::CHECKMARK, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::XMARK_CIRCLE_FILL, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::SEARCH, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::CHEVRON_DOWN, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::CHEVRON_UP, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::CHEVRON_RIGHT, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::CHEVRON_LEFT, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::LIST_DISCLOSURE_RIGHT, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::LIST_DISCLOSURE_DOWN, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::LIST_SORT_ASC, 24.0).color(Color::BLACK))
            .child(rune::icon(&MacIcon::LIST_SORT_DESC, 24.0).color(Color::BLACK));
        el().w_full()
            .h_full()
            .fill(crate::tokens::colors::srgb_hex(0xF8F7F4, 1.0))
            .child(grid.child(glyphs))
    }
    let mut sheet_rt = Runtime::new((), pointers_sheet_view, (720.0, 380.0), Env::new(false, 1.5));
    sheet_rt.frame(0.0);
    sheet_rt.frame(1.0 / 60.0);
    let sw = (720.0_f32 * 1.5).round() as u32;
    let sh = (380.0_f32 * 1.5).round() as u32;
    let sheet_target = Offscreen::new(&gpu.device, sw, sh);
    macos_optical::render_runtime_to_offscreen(
        &mut renderer,
        &gpu.device,
        &gpu.queue,
        &sheet_target,
        &mut sheet_rt,
    );
    let sheet_rgba = sheet_target.read(&gpu.device);
    maybe_save_qa_png("pointers_and_glyphs_150.png", sw, sh, &sheet_rgba);

    if let Some(misses) = precompiled_misses(&gpu.device) {
        assert_eq!(misses, 0);
    }
    if let Some(misses) = macos_optical::precompiled_misses(&gpu.device) {
        assert_eq!(misses, 0);
    }
}

#[test]
fn sun_and_moon_share_24x24_canvas_and_match_rasterized_bbox_center() {
    assert_eq!(MacIcon::SUN.view, 24.0);
    assert_eq!(MacIcon::MOON.view, 24.0);

    let bbox_center = |ic: &Icon, side: u32| -> (f32, f32, u32, u32) {
        let cov = rune::text::icon_coverage(ic, side);
        let (mut min_x, mut max_x) = (side, 0u32);
        let (mut min_y, mut max_y) = (side, 0u32);
        for y in 0..side {
            for x in 0..side {
                if cov[(y * side + x) as usize] >= 32 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(min_x <= max_x && min_y <= max_y, "{} rasterized empty", ic.name);
        let cx = (min_x as f32 + max_x as f32 + 1.0) * 0.5;
        let cy = (min_y as f32 + max_y as f32 + 1.0) * 0.5;
        (cx, cy, max_x - min_x + 1, max_y - min_y + 1)
    };

    for side in [24u32, 32u32] {
        let half = side as f32 * 0.5;
        let (sun_cx, sun_cy, sun_w, sun_h) = bbox_center(&MacIcon::SUN, side);
        let (moon_cx, moon_cy, moon_w, moon_h) = bbox_center(&MacIcon::MOON, side);
        assert!(
            (sun_cx - half).abs() <= 0.5 && (sun_cy - half).abs() <= 0.5,
            "SUN @ {side}px off-center: ({sun_cx}, {sun_cy}) vs ({half}, {half})"
        );
        assert!(
            (moon_cx - half).abs() <= 0.5 && (moon_cy - half).abs() <= 0.5,
            "MOON @ {side}px off-center: ({moon_cx}, {moon_cy}) vs ({half}, {half})"
        );
        assert!(
            (sun_cx - moon_cx).abs() <= 0.5 && (sun_cy - moon_cy).abs() <= 0.5,
            "SUN ({sun_cx}, {sun_cy}) vs MOON ({moon_cx}, {moon_cy}) center mismatch @ {side}px"
        );
        assert_eq!(moon_w, moon_h, "MOON must have symmetric square bbox @ {side}px");
        assert_eq!(sun_w, sun_h, "SUN must have symmetric square bbox @ {side}px");
    }
}

#[test]
fn monitor_icons_registered_in_all_and_rasterize_cleanly() {
    let expected: [(&str, &Icon); 12] = [
        ("mac-cpu-chip", &MacIcon::CPU_CHIP),
        ("mac-memory-chip", &MacIcon::MEMORY_CHIP),
        ("mac-gpu-card", &MacIcon::GPU_CARD),
        ("mac-internal-drive", &MacIcon::INTERNAL_DRIVE),
        ("mac-network-wave", &MacIcon::NETWORK_WAVE),
        ("mac-port-plug", &MacIcon::PORT_PLUG),
        ("mac-gauge-speed", &MacIcon::GAUGE_SPEED),
        ("mac-info-circle", &MacIcon::INFO_CIRCLE),
        ("mac-xmark-octagon", &MacIcon::XMARK_OCTAGON),
        ("mac-bolt-eco", &MacIcon::BOLT_ECO),
        ("mac-tree-hierarchy", &MacIcon::TREE_HIERARCHY),
        ("mac-pause-circle", &MacIcon::PAUSE_CIRCLE),
    ];
    for (expected_name, ic) in expected {
        assert_eq!(ic.name, expected_name);
        assert!((ic.view - 16.0).abs() < 1e-4, "{} must use view 16.0", ic.name);
        assert!(
            MacIcon::ALL.iter().any(|(_, entry)| entry.name == expected_name),
            "{expected_name} must be registered in MacIcon::ALL"
        );
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "Monitor icon {expected_name} rasterized empty at 24px"
        );
    }
}

#[test]
fn nanoshot_18_icons_are_registered_monochrome_and_rasterize_cleanly() {
    let expected: [(&str, &Icon); 19] = [
        ("mac-rectangle", &MacIcon::RECTANGLE),
        ("mac-circle", &MacIcon::CIRCLE),
        ("mac-arrow-up-right", &MacIcon::ARROW_UP_RIGHT),
        ("mac-pencil", &MacIcon::PENCIL),
        ("mac-line-diagonal", &MacIcon::LINE_DIAGONAL),
        ("mac-number-circle", &MacIcon::NUMBER_CIRCLE),
        ("mac-textformat", &MacIcon::TEXTFORMAT),
        ("mac-highlighter", &MacIcon::HIGHLIGHTER),
        ("mac-spotlight-sun", &MacIcon::SPOTLIGHT_SUN),
        ("mac-mosaic-grid", &MacIcon::MOSAIC_GRID),
        ("mac-redact-fill", &MacIcon::REDACT_FILL),
        ("mac-loupe-magnify", &MacIcon::LOUPE_MAGNIFY),
        ("mac-undo", &MacIcon::UNDO),
        ("mac-redo", &MacIcon::REDO),
        ("mac-ocr-text-viewfinder", &MacIcon::OCR_TEXT_VIEWFINDER),
        ("mac-pin", &MacIcon::PIN),
        ("mac-floppy-save", &MacIcon::FLOPPY_SAVE),
        ("mac-history-clock", &MacIcon::HISTORY_CLOCK),
        ("mac-ellipsis-vertical", &MacIcon::ELLIPSIS_VERTICAL),
    ];

    assert_eq!(MacIcon::ALL.len(), 129);

    let mut seen_names = std::collections::HashSet::new();
    for (label, ic) in MacIcon::ALL {
        assert!(
            seen_names.insert(ic.name),
            "duplicate MacIcon name `{}` on label `{label}`",
            ic.name
        );
    }

    let mut ts = rune::text::TextSystem::new(&[], ("sans-serif", "monospace"));
    for (expected_name, ic) in expected {
        assert_eq!(ic.name, expected_name);
        assert_eq!(ic.view, 16.0, "{expected_name} must use unified view: 16.0");
        assert!(
            MacIcon::ALL.iter().any(|(_, entry)| entry.name == expected_name),
            "{expected_name} must be registered in MacIcon::ALL"
        );
        assert_eq!(
            ts.icon_kind(ic),
            rune::text::IconKind::Mono,
            "{expected_name} must classify as monochrome (currentColor)"
        );

        let cov = rune::text::icon_coverage(ic, 24);
        let non_zero = cov.iter().filter(|&&a| a > 0).count();
        assert!(
            non_zero > 0,
            "{expected_name} failed to rasterize at 24px (coverage was empty)"
        );
    }
}

#[test]
fn nanofiles_19_vector_icons_are_16pt_current_color_unique_and_rasterize() {
    let nanofiles_icons: &[(&str, &Icon)] = &[
        ("TERMINAL", &MacIcon::TERMINAL),
        ("VIEW_GRID", &MacIcon::VIEW_GRID),
        ("VIEW_LIST", &MacIcon::VIEW_LIST),
        ("VIEW_COLUMNS", &MacIcon::VIEW_COLUMNS),
        ("ELLIPSIS_CIRCLE", &MacIcon::ELLIPSIS_CIRCLE),
        ("ARROW_UP_ARROW_DOWN", &MacIcon::ARROW_UP_ARROW_DOWN),
        ("SIDEBAR_RIGHT", &MacIcon::SIDEBAR_RIGHT),
        ("SPLIT_PANES", &MacIcon::SPLIT_PANES),
        ("DESKTOP", &MacIcon::DESKTOP),
        ("DOWNLOAD_CIRCLE", &MacIcon::DOWNLOAD_CIRCLE),
        ("HOME", &MacIcon::HOME),
        ("FILM", &MacIcon::FILM),
        ("MUSIC_NOTE", &MacIcon::MUSIC_NOTE),
        ("PHOTO", &MacIcon::PHOTO),
        ("APP_GRID", &MacIcon::APP_GRID),
        ("CLOUD", &MacIcon::CLOUD),
        ("HARD_DRIVE", &MacIcon::HARD_DRIVE),
        ("NETWORK_SERVER", &MacIcon::NETWORK_SERVER),
        ("ARCHIVE_BOX", &MacIcon::ARCHIVE_BOX),
    ];
    assert_eq!(nanofiles_icons.len(), 19);
    assert_eq!(MacIcon::ALL.len(), 129);

    let mut seen_names = std::collections::HashSet::new();
    for (_, ic) in MacIcon::ALL {
        assert!(
            seen_names.insert(ic.name),
            "duplicate MacIcon name `{}` in MacIcon::ALL",
            ic.name
        );
    }

    for (const_name, ic) in nanofiles_icons {
        assert_eq!(ic.view, 16.0, "{const_name} must use 16.0 viewBox");
        assert!(
            ic.body.contains("currentColor"),
            "{const_name} must use currentColor for Light/Dark adaptation"
        );
        assert!(
            MacIcon::ALL.iter().any(|(_, entry)| entry.name == ic.name),
            "{const_name} ({}) must be registered in MacIcon::ALL",
            ic.name
        );
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "{const_name} ({}) rasterized empty",
            ic.name
        );
    }
}

#[test]
fn nanoarchive_6_vector_icons_are_registered_and_rasterize_cleanly() {
    let archive_icons: &[(&str, &Icon)] = &[
        ("ARCHIVE_EXTRACT", &MacIcon::ARCHIVE_EXTRACT),
        ("ARCHIVE_COMPRESS", &MacIcon::ARCHIVE_COMPRESS),
        ("GLOBE_CODEPAGE", &MacIcon::GLOBE_CODEPAGE),
        ("SHIELD_CHECK", &MacIcon::SHIELD_CHECK),
        ("SPLIT_VOLUMES", &MacIcon::SPLIT_VOLUMES),
        ("KEY_VAULT", &MacIcon::KEY_VAULT),
    ];
    assert_eq!(archive_icons.len(), 6);
    assert_eq!(MacIcon::ALL.len(), 129);

    for (const_name, ic) in archive_icons {
        assert_eq!(ic.view, 16.0, "{const_name} must use 16.0 viewBox");
        assert!(
            ic.body.contains("currentColor"),
            "{const_name} must use currentColor"
        );
        assert!(
            MacIcon::ALL.iter().any(|(_, entry)| entry.name == ic.name),
            "{const_name} must be registered in MacIcon::ALL"
        );
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "{const_name} rasterized empty"
        );
    }
}

#[test]
fn nanosearch_4_icons_are_registered_monochrome_and_rasterize_cleanly() {
    let expected: [(&str, &Icon); 4] = [
        ("mac-bolt-circle", &MacIcon::BOLT_CIRCLE),
        ("mac-regex", &MacIcon::REGEX),
        ("mac-case-sensitive", &MacIcon::CASE_SENSITIVE),
        ("mac-question-circle", &MacIcon::QUESTION_CIRCLE),
    ];
    let mut ts = rune::text::TextSystem::new(&[], ("sans-serif", "monospace"));
    for (expected_name, ic) in expected {
        assert_eq!(ic.name, expected_name);
        assert_eq!(ic.view, 16.0, "{expected_name} must use 16.0 viewBox");
        assert!(
            MacIcon::ALL.iter().any(|(_, entry)| entry.name == expected_name),
            "{expected_name} must be registered in MacIcon::ALL"
        );
        assert_eq!(
            ts.icon_kind(ic),
            rune::text::IconKind::Mono,
            "{expected_name} must classify as monochrome (currentColor)"
        );
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "{expected_name} rasterized empty at 24px"
        );
    }
}

#[test]
fn nanoappmanager_10_icons_are_registered_monochrome_and_rasterize_cleanly() {
    let expected: [(&str, &Icon); 10] = [
        ("mac-app-badge", &MacIcon::APP_BADGE),
        ("mac-filter-funnel", &MacIcon::FILTER_FUNNEL),
        ("mac-broom-clean", &MacIcon::BROOM_CLEAN),
        ("mac-arrow-move-disk", &MacIcon::ARROW_MOVE_DISK),
        ("mac-shield-privacy", &MacIcon::SHIELD_PRIVACY),
        ("mac-camera-video", &MacIcon::CAMERA_VIDEO),
        ("mac-mic-privacy", &MacIcon::MIC_PRIVACY),
        ("mac-arrow-counterclockwise", &MacIcon::ARROW_COUNTERCLOCKWISE),
        ("mac-rocket-startup", &MacIcon::ROCKET_STARTUP),
        ("mac-wifi-slash", &MacIcon::WIFI_SLASH),
    ];
    let mut ts = rune::text::TextSystem::new(&[], ("sans-serif", "monospace"));
    for (expected_name, ic) in expected {
        assert_eq!(ic.name, expected_name);
        assert_eq!(ic.view, 16.0, "{expected_name} must use 16.0 viewBox");
        assert!(
            MacIcon::ALL.iter().any(|(_, entry)| entry.name == expected_name),
            "{expected_name} must be registered in MacIcon::ALL"
        );
        assert_eq!(
            ts.icon_kind(ic),
            rune::text::IconKind::Mono,
            "{expected_name} must classify as monochrome (currentColor)"
        );
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "{expected_name} rasterized empty at 24px"
        );
    }
}

#[test]
fn nanoisland_8_icons_are_registered_monochrome_and_rasterize_cleanly() {
    let expected: [(&str, &Icon); 8] = [
        ("mac-island-pill", &MacIcon::ISLAND_PILL),
        ("mac-detach-float", &MacIcon::DETACH_FLOAT),
        ("mac-merge-back", &MacIcon::MERGE_BACK),
        ("mac-waveform-music", &MacIcon::WAVEFORM_MUSIC),
        ("mac-timer-ring", &MacIcon::TIMER_RING),
        ("mac-lyrics-quote", &MacIcon::LYRICS_QUOTE),
        ("mac-speed-arrow-up-down", &MacIcon::SPEED_ARROW_UP_DOWN),
        ("mac-store-bag", &MacIcon::STORE_BAG),
    ];
    assert_eq!(ISLAND_ICONS.len(), 22);
    assert_eq!(MacIcon::ALL.len(), 129);

    let mut ts = rune::text::TextSystem::new(&[], ("sans-serif", "monospace"));
    for (_, ic) in ISLAND_ICONS {
        assert_eq!(ic.view, 24.0, "{} must use 24.0 viewBox", ic.name);
        assert!(
            ic.body.contains("currentColor"),
            "{} must use currentColor",
            ic.name
        );
        assert!(
            !ic.body.contains("<image"),
            "{} must not embed raster images",
            ic.name
        );
        assert_eq!(
            ts.icon_kind(ic),
            rune::text::IconKind::Mono,
            "{} must classify as monochrome (currentColor)",
            ic.name
        );
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "{} rasterized empty at 24px",
            ic.name
        );
    }
    for (expected_name, ic) in expected {
        assert_eq!(ic.name, expected_name);
        assert_eq!(ic.view, 24.0, "{expected_name} must use 24.0 viewBox");
        assert!(
            ic.body.contains("currentColor"),
            "{expected_name} must use currentColor"
        );
        assert!(
            !ic.body.contains("<image"),
            "{expected_name} must not embed raster images"
        );
        assert!(
            ISLAND_ICONS.iter().any(|(_, entry)| entry.name == expected_name),
            "{expected_name} must be listed in ISLAND_ICONS"
        );
        assert!(
            MacIcon::ALL.iter().any(|(_, entry)| entry.name == expected_name),
            "{expected_name} must be registered in MacIcon::ALL"
        );
        assert_eq!(
            ts.icon_kind(ic),
            rune::text::IconKind::Mono,
            "{expected_name} must classify as monochrome (currentColor)"
        );
        let cov = rune::text::icon_coverage(ic, 24);
        assert!(
            cov.iter().any(|&a| a > 0),
            "{expected_name} rasterized empty at 24px"
        );
    }
}
