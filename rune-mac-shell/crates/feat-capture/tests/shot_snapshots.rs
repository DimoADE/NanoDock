//! Offscreen GPU visual snapshot regressions for `feat-capture` (NanoShot History rail across
//! Liquid Glass / Frosted / Reduce Transparency, floating scroll-stitch toolbar, and
//! `CaptureFeature` SettingsContributor pages across Light / Dark / Reduce Transparency).

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use feat_capture::feature::{
    CAPTURE_SETTINGS_PAGE_GENERAL, CAPTURE_SETTINGS_PAGE_RECORDING, CaptureFeature,
};
use feat_capture::ui::{
    HISTORY_RAIL_WIDTH_DIP, STITCH_TOOLBAR_WIN_H_DIP, STITCH_TOOLBAR_WIN_W_DIP,
    ShotHistoryItemView, ShotHistoryState, ShotStitchToolbarState, shot_history_view,
    shot_stitch_toolbar_view,
};
use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use nano_shell_api::{SettingsContributor, SettingsRenderCtx};
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Cx, El, Env, Pixels, Runtime, el};
use shell_ui::GlobalSurfaceStyle;
use shell_ui::colors::srgb_rgba;

const SHOT_HISTORY_CANVAS: (f32, f32) = (HISTORY_RAIL_WIDTH_DIP + 48.0, 560.0);

fn snapshot_output_dir(subdir: &str) -> PathBuf {
    std::env::var("FEAT_CAPTURE_SNAPSHOT_DIR")
        .or_else(|_| std::env::var("SHELL_UI_SNAPSHOT_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::temp_dir()
                .join("windowsex-test-artifacts")
                .join(subdir)
        })
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create snapshot output dir");
    }
    let file = File::create(path).expect("create png file");
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().expect("write png header");
    png_writer.write_image_data(rgba).expect("write png pixels");
}

fn make_demo_icon_rgba(top: [u8; 3], bottom: [u8; 3], accent: [u8; 3], glyph_kind: u8) -> Vec<u8> {
    let size = 96usize;
    let mut buf = vec![0u8; size * size * 4];
    let half = (size as f32) * 0.5;
    let r = 22.0_f32;
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5 - half;
            let fy = y as f32 + 0.5 - half;
            let qx = (fx.abs() - (half - 2.0 - r)).max(0.0);
            let qy = (fy.abs() - (half - 2.0 - r)).max(0.0);
            let d = (qx.powi(4) + qy.powi(4)).powf(0.25) - r;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let ty = y as f32 / (size - 1) as f32;
            let mut cr = top[0] as f32 * (1.0 - ty) + bottom[0] as f32 * ty;
            let mut cg = top[1] as f32 * (1.0 - ty) + bottom[1] as f32 * ty;
            let mut cb = top[2] as f32 * (1.0 - ty) + bottom[2] as f32 * ty;

            let nx = fx / half;
            let ny = fy / half;
            let dist = (nx * nx + ny * ny).sqrt();
            let in_emblem = match glyph_kind % 4 {
                0 => dist < 0.44 && dist > 0.24,
                1 => nx.abs() < 0.38 && ny.abs() < 0.28,
                2 => (nx + ny).abs() < 0.26 && dist < 0.52,
                _ => dist < 0.38 || (nx.abs() < 0.14 && ny < 0.48),
            };
            if in_emblem {
                cr = cr * 0.15 + accent[0] as f32 * 0.85;
                cg = cg * 0.15 + accent[1] as f32 * 0.85;
                cb = cb * 0.15 + accent[2] as f32 * 0.85;
            }

            let idx = (y * size + x) * 4;
            buf[idx] = cr.round().clamp(0.0, 255.0) as u8;
            buf[idx + 1] = cg.round().clamp(0.0, 255.0) as u8;
            buf[idx + 2] = cb.round().clamp(0.0, 255.0) as u8;
            buf[idx + 3] = (cov * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    buf
}

fn scenic_backdrop(w: f32, h: f32, dark: bool) -> El {
    let stops = if dark {
        [
            (0.0, srgb_rgba(14, 24, 48, 1.0)),
            (0.36, srgb_rgba(32, 46, 86, 1.0)),
            (0.72, srgb_rgba(88, 42, 92, 1.0)),
            (1.0, srgb_rgba(24, 30, 52, 1.0)),
        ]
    } else {
        [
            (0.0, srgb_rgba(116, 178, 246, 1.0)),
            (0.40, srgb_rgba(164, 206, 248, 1.0)),
            (0.74, srgb_rgba(244, 186, 152, 1.0)),
            (1.0, srgb_rgba(226, 236, 248, 1.0)),
        ]
    };
    el().size(w, h)
        .linear_gradient(1.15, stops)
        .child(
            el().absolute(w * 0.12, h * 0.14)
                .size(w * 0.65, h * 0.34)
                .radius(96.0)
                .fill(if dark {
                    srgb_rgba(72, 168, 255, 0.28)
                } else {
                    srgb_rgba(255, 255, 255, 0.42)
                }),
        )
        .child(
            el().absolute(w * 0.24, h * 0.56)
                .size(w * 0.68, h * 0.32)
                .radius(88.0)
                .fill(if dark {
                    srgb_rgba(255, 134, 96, 0.24)
                } else {
                    srgb_rgba(255, 194, 118, 0.34)
                }),
        )
}

fn shot_history_scene(s: &ShotHistoryState, _cx: &mut Cx<ShotHistoryState>) -> El {
    el().size(SHOT_HISTORY_CANVAS.0, SHOT_HISTORY_CANVAS.1)
        .child(scenic_backdrop(
            SHOT_HISTORY_CANVAS.0,
            SHOT_HISTORY_CANVAS.1,
            s.theme_dark,
        ))
        .child(
            el().absolute(24.0, 24.0)
                .size(HISTORY_RAIL_WIDTH_DIP, SHOT_HISTORY_CANVAS.1 - 48.0)
                .child(shot_history_view(s)),
        )
}

#[test]
fn shot_history_liquid_glass_snapshots() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping shot history Liquid Glass snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("feat-capture-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let scale = 1.5_f32;
    let (pw, ph) = (
        (SHOT_HISTORY_CANVAS.0 * scale) as u32,
        (SHOT_HISTORY_CANVAS.1 * scale) as u32,
    );
    let target = Offscreen::new(&gpu.device, pw, ph);

    let thumb_a = Pixels::from_rgba(
        96,
        96,
        make_demo_icon_rgba([38, 42, 54], [20, 24, 34], [96, 178, 255], 0),
    );
    let thumb_b = Pixels::from_rgba(
        96,
        96,
        make_demo_icon_rgba([92, 168, 232], [58, 128, 86], [255, 214, 102], 2),
    );
    let thumb_c = Pixels::from_rgba(
        96,
        96,
        make_demo_icon_rgba([236, 242, 250], [210, 222, 240], [52, 120, 246], 1),
    );

    let items = vec![
        ShotHistoryItemView {
            id: "hist-1".into(),
            source_app: "Dimo".into(),
            timestamp_label: "刚刚".into(),
            resolution_label: "1282 × 114".into(),
            thumbnail: Some(thumb_a),
            ..ShotHistoryItemView::default()
        },
        ShotHistoryItemView {
            id: "hist-2".into(),
            source_app: "桌面区域".into(),
            timestamp_label: "17 小时前".into(),
            resolution_label: "1929 × 263".into(),
            thumbnail: Some(thumb_b.clone()),
            annotated_children: vec![ShotHistoryItemView {
                id: "hist-2-ann".into(),
                parent_id: Some("hist-2".into()),
                source_app: "桌面区域".into(),
                timestamp_label: "16 小时前".into(),
                resolution_label: "1929 × 263".into(),
                annotation_count: 2,
                is_annotated_image: true,
                thumbnail: Some(thumb_b),
                ..ShotHistoryItemView::default()
            }],
            ..ShotHistoryItemView::default()
        },
        ShotHistoryItemView {
            id: "hist-3".into(),
            source_app: "微信".into(),
            timestamp_label: "1 天前".into(),
            resolution_label: "1521 × 1060".into(),
            thumbnail: Some(thumb_c),
            ..ShotHistoryItemView::default()
        },
    ];

    for (tag, dark, reduced, frosted) in [
        ("liquid_glass_light", false, false, false),
        ("liquid_glass_dark", true, false, false),
        ("reduce_transparency", false, true, false),
        ("frosted_dark", true, false, true),
    ] {
        let mut st = ShotHistoryState {
            items: items.clone(),
            hovered_id: Some("hist-1".into()),
            panel_width_dip: HISTORY_RAIL_WIDTH_DIP,
            panel_height_dip: SHOT_HISTORY_CANVAS.1 - 48.0,
            theme_dark: dark,
            reduce_transparency: reduced,
            dpi_scale: scale,
            use_external_backdrop: false,
            locale: UiLocale::ZhCn,
            ..ShotHistoryState::default()
        };
        st.set_surface_style(GlobalSurfaceStyle::from_flags(frosted, true, 25));

        let mut rt = Runtime::new(st, shot_history_scene, SHOT_HISTORY_CANVAS, Env::new(dark, scale));
        rt.frame(0.0);
        rt.frame(0.05);
        let has_liquid_glass = rt
            .effect_slots()
            .any(|slot| slot.mark == macos_optical::MARK_LIQUID_GLASS);
        let expect_optical = !frosted && !reduced;
        assert_eq!(
            has_liquid_glass, expect_optical,
            "shot history {tag}: expected MARK_LIQUID_GLASS={expect_optical}, got {has_liquid_glass}"
        );
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("shot_history_{tag}.png")),
            pw,
            ph,
            &target.read(&gpu.device),
        );
    }
}

#[test]
fn snapshot_stitch_toolbar_modes() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping stitch toolbar snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("feat-capture-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    for (tag, dark, reduced) in [
        ("light", false, false),
        ("dark", true, false),
        ("rt", true, true),
    ] {
        let (sw, sh) = (
            STITCH_TOOLBAR_WIN_W_DIP as u32,
            STITCH_TOOLBAR_WIN_H_DIP as u32,
        );
        let st = ShotStitchToolbarState {
            theme_dark: dark,
            reduce_transparency: reduced,
            locale: UiLocale::ZhCn,
            tooltip_below: true,
            hovered_button: Some(3),
            ..ShotStitchToolbarState::default()
        };
        let mut rt = Runtime::new(
            st,
            |s, _| shot_stitch_toolbar_view(s),
            (STITCH_TOOLBAR_WIN_W_DIP, STITCH_TOOLBAR_WIN_H_DIP),
            Env::new(dark, 1.0),
        );
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, sw, sh);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("stitch_toolbar_{tag}.png")),
            sw,
            sh,
            &target.read(&gpu.device),
        );
    }
}

#[test]
fn snapshot_capture_settings_pages_modes() {
    struct SettingsSnapshotState {
        feature: Arc<CaptureFeature>,
        page_id: &'static str,
        ctx: SettingsRenderCtx,
        width: f32,
        height: f32,
        dark: bool,
    }

    fn settings_snapshot_view(
        s: &SettingsSnapshotState,
        _cx: &mut Cx<SettingsSnapshotState>,
    ) -> El {
        let bg = if s.dark {
            srgb_rgba(26, 28, 34, 1.0)
        } else {
            srgb_rgba(244, 245, 248, 1.0)
        };
        el().size(s.width, s.height)
            .fill(bg)
            .child(s.feature.render_page(s.page_id, &s.ctx))
    }

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping capture settings snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("feat-capture-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let feature = Arc::new(CaptureFeature::detached());
    let settings = Arc::new(ShellSettings::default());
    let (w, h) = (580u32, 460u32);
    let target = Offscreen::new(&gpu.device, w, h);

    for (page_tag, page_id) in [
        ("general", CAPTURE_SETTINGS_PAGE_GENERAL),
        ("recording", CAPTURE_SETTINGS_PAGE_RECORDING),
    ] {
        for (mode_tag, dark, reduced) in [
            ("light", false, false),
            ("dark", true, false),
            ("rt", true, true),
        ] {
            let ctx = SettingsRenderCtx::new(
                Arc::clone(&settings),
                UiLocale::ZhCn,
                dark,
                reduced,
                false,
                w as f32,
            );
            let state = SettingsSnapshotState {
                feature: Arc::clone(&feature),
                page_id,
                ctx,
                width: w as f32,
                height: h as f32,
                dark,
            };
            let mut rt = Runtime::new(
                state,
                settings_snapshot_view,
                (w as f32, h as f32),
                Env::new(dark, 1.0),
            );
            rt.frame(0.0);
            macos_optical::render_runtime_to_offscreen(
                &mut renderer,
                &gpu.device,
                &gpu.queue,
                &target,
                &mut rt,
            );
            write_png(
                &dir.join(format!("capture_settings_{page_tag}_{mode_tag}.png")),
                w,
                h,
                &target.read(&gpu.device),
            );
        }
    }
}
