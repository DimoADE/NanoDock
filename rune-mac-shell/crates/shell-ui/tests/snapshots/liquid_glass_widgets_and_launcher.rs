use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Cx, El, Env, Runtime, el};
use shell_ui::colors::srgb_rgba;
use shell_ui::{
    APPS_LAUNCHER_HEIGHT_DIP, APPS_LAUNCHER_WIDTH_DIP, AppsLauncherCategory, AppsLauncherItem,
    AppsLauncherState, GlobalSurfaceStyle, POPOVER_SHADOW_MARGIN_DIP, UiLocale, apps_launcher_view,
};

use crate::helpers::{make_demo_icon_rgba, snapshot_output_dir, write_png};

fn scenic_backdrop(w: f32, h: f32, dark: bool) -> El {
    let (sky_top, sky_bot) = if dark {
        (srgb_rgba(18, 28, 52, 1.0), srgb_rgba(32, 62, 74, 1.0))
    } else {
        (srgb_rgba(92, 162, 232, 1.0), srgb_rgba(154, 206, 174, 1.0))
    };
    let hill_back = if dark {
        srgb_rgba(24, 58, 52, 0.92)
    } else {
        srgb_rgba(86, 152, 92, 0.90)
    };
    let hill_front = if dark {
        srgb_rgba(36, 78, 48, 0.95)
    } else {
        srgb_rgba(118, 178, 72, 0.94)
    };
    let sun = if dark {
        srgb_rgba(220, 146, 86, 0.72)
    } else {
        srgb_rgba(255, 224, 118, 0.88)
    };
    let flower_a = if dark {
        srgb_rgba(232, 92, 138, 0.85)
    } else {
        srgb_rgba(248, 86, 118, 0.92)
    };
    let flower_b = if dark {
        srgb_rgba(88, 176, 255, 0.85)
    } else {
        srgb_rgba(255, 198, 46, 0.94)
    };
    let flower_c = if dark {
        srgb_rgba(156, 116, 255, 0.82)
    } else {
        srgb_rgba(96, 148, 255, 0.88)
    };
    el().absolute(0.0, 0.0)
        .size(w, h)
        .gradient(sky_top, sky_bot)
        .child(
            el().absolute(w * 0.62, h * 0.06)
                .size(160.0, 160.0)
                .radius(80.0)
                .fill(sun),
        )
        .child(
            el().absolute(-w * 0.08, h * 0.42)
                .size(w * 0.78, h * 0.72)
                .radius(h * 0.36)
                .fill(hill_back),
        )
        .child(
            el().absolute(w * 0.28, h * 0.48)
                .size(w * 0.84, h * 0.68)
                .radius(h * 0.34)
                .fill(hill_front),
        )
        .child(
            el().absolute(w * 0.10, h * 0.72)
                .size(42.0, 42.0)
                .radius(21.0)
                .fill(flower_a),
        )
        .child(
            el().absolute(w * 0.22, h * 0.80)
                .size(34.0, 34.0)
                .radius(17.0)
                .fill(flower_b),
        )
        .child(
            el().absolute(w * 0.48, h * 0.76)
                .size(46.0, 46.0)
                .radius(23.0)
                .fill(flower_c),
        )
        .child(
            el().absolute(w * 0.74, h * 0.70)
                .size(38.0, 38.0)
                .radius(19.0)
                .fill(flower_a),
        )
        .child(
            el().absolute(w * 0.86, h * 0.82)
                .size(40.0, 40.0)
                .radius(20.0)
                .fill(flower_b),
        )
        .child(
            el().absolute(w * 0.36, h * 0.20)
                .size(52.0, 52.0)
                .radius(26.0)
                .fill(flower_c),
        )
}

const LAUNCHER_CANVAS: (f32, f32) = (
    APPS_LAUNCHER_WIDTH_DIP + POPOVER_SHADOW_MARGIN_DIP * 2.0,
    APPS_LAUNCHER_HEIGHT_DIP + POPOVER_SHADOW_MARGIN_DIP * 2.0,
);

fn launcher_scene(s: &AppsLauncherState, cx: &mut Cx<AppsLauncherState>) -> El {
    el().size(LAUNCHER_CANVAS.0, LAUNCHER_CANVAS.1)
        .child(scenic_backdrop(LAUNCHER_CANVAS.0, LAUNCHER_CANVAS.1, s.dark))
        .child(apps_launcher_view(s, cx))
}

fn build_demo_launcher_apps() -> Vec<AppsLauncherItem> {
    struct DemoApp(
        &'static str,
        &'static str,
        AppsLauncherCategory,
        [u8; 3],
        [u8; 3],
        bool,
    );
    let specs = [
        DemoApp("recordly", "Recordly", AppsLauncherCategory::Developer, [52, 168, 255], [20, 92, 224], true),
        DemoApp("steam", "Steam", AppsLauncherCategory::Games, [38, 66, 118], [18, 28, 52], false),
        DemoApp("t3code", "T3 Code", AppsLauncherCategory::Developer, [66, 72, 92], [28, 32, 44], false),
        DemoApp("warp", "Warp", AppsLauncherCategory::Developer, [42, 196, 164], [14, 112, 148], false),
        DemoApp("qq", "QQ", AppsLauncherCategory::Social, [58, 178, 255], [22, 118, 232], false),
        DemoApp("idle", "IDLE (Python 3.11)", AppsLauncherCategory::Developer, [242, 202, 74], [62, 126, 204], false),
        DemoApp("explorer", "文件资源管理器", AppsLauncherCategory::System, [248, 194, 58], [222, 142, 24], false),
        DemoApp("wps", "WPS Office", AppsLauncherCategory::Productivity, [244, 78, 92], [198, 36, 62], false),
        DemoApp("music", "汽水音乐", AppsLauncherCategory::Media, [36, 214, 148], [18, 142, 186], false),
        DemoApp("calc", "计算器", AppsLauncherCategory::Utilities, [82, 86, 98], [46, 48, 56], false),
        DemoApp("notes", "备忘录", AppsLauncherCategory::Productivity, [252, 212, 62], [234, 162, 26], false),
        DemoApp("browser", "Safari", AppsLauncherCategory::Productivity, [64, 162, 255], [32, 98, 232], false),
    ];
    specs
        .into_iter()
        .enumerate()
        .map(|(i, a)| {
            AppsLauncherItem::with_straight_rgba(
                a.0,
                a.1,
                a.2,
                96,
                96,
                make_demo_icon_rgba(a.3, a.4, [255, 255, 255], (i % 4) as u8),
            )
            .with_pinned(a.5)
        })
        .collect()
}

#[test]
fn desktop_widgets_and_floating_launcher_liquid_glass_snapshots() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping Liquid Glass launcher snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let scale = 1.5_f32;

    let apps = build_demo_launcher_apps();
    let recents = apps.iter().take(6).cloned().collect::<Vec<_>>();
    let mut floating_tiles = vec![shell_ui::apps_launcher_classic::Tile::Folder {
        name: "开发与效率".into(),
        members: apps.iter().take(8).map(|a| a.id.clone()).collect(),
    }];
    floating_tiles.extend(
        apps.iter()
            .skip(1)
            .map(|a| shell_ui::apps_launcher_classic::Tile::App(a.id.clone())),
    );
    let (lpw, lph) = ((LAUNCHER_CANVAS.0 * scale) as u32, (LAUNCHER_CANVAS.1 * scale) as u32);
    let l_target = Offscreen::new(&gpu.device, lpw, lph);
    for (tag, dark, reduced, frosted) in [
        ("liquid_glass_light", false, false, false),
        ("liquid_glass_dark", true, false, false),
        ("reduce_transparency", false, true, false),
        ("frosted_light", false, false, true),
    ] {
        let mut st = AppsLauncherState::default();
        st.set_locale(UiLocale::ZhCn);
        st.dark = dark;
        st.set_reduce_transparency(reduced);
        st.set_surface_style(GlobalSurfaceStyle::from_flags(frosted, true, 100));
        st.set_shadow_margin_dip(POPOVER_SHADOW_MARGIN_DIP);
        st.set_floating_layout(floating_tiles.clone(), None);
        st.set_all_apps(apps.clone());
        st.set_recent_apps(recents.clone());
        st.snap_open_settled();

        let mut rt = Runtime::new(st, launcher_scene, LAUNCHER_CANVAS, Env::new(dark, scale));
        rt.frame(0.0);
        rt.frame(0.05);
        let has_liquid_glass = rt
            .effect_slots()
            .any(|slot| slot.mark == macos_optical::MARK_LIQUID_GLASS);
        let expect_optical = !frosted && !reduced;
        assert_eq!(
            has_liquid_glass, expect_optical,
            "floating launcher {tag}: expected MARK_LIQUID_GLASS={expect_optical}, got {has_liquid_glass}"
        );
        assert!(
            rt.presented("apps-recent-pinned-dot-recordly").is_none()
                && rt.presented("flt-pinned-dot-recordly").is_none()
                && rt.presented("flt-fold-pinned-dot-recordly").is_none(),
            "blue pin badge dot should not be rendered on launcher icons"
        );
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &l_target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("floating_launcher_{tag}.png")),
            lpw,
            lph,
            &l_target.read(&gpu.device),
        );
    }

    let mut folder_st = AppsLauncherState::default();
    folder_st.set_locale(UiLocale::ZhCn);
    folder_st.dark = false;
    folder_st.set_surface_style(GlobalSurfaceStyle::from_flags(false, true, 100));
    folder_st.set_shadow_margin_dip(POPOVER_SHADOW_MARGIN_DIP);
    folder_st.set_floating_layout(floating_tiles, None);
    folder_st.set_all_apps(apps);
    folder_st.set_recent_apps(recents);
    folder_st.floating_folder = Some(0);
    folder_st.floating_folder_title.text = "开发与效率".into();
    folder_st.snap_open_settled();
    let mut folder_rt = Runtime::new(
        folder_st,
        launcher_scene,
        LAUNCHER_CANVAS,
        Env::new(false, scale),
    );
    folder_rt.frame(0.0);
    folder_rt.frame(0.05);
    let (panel_rect, _) = folder_rt
        .presented("flt-folder-panel")
        .expect("floating folder panel presented");
    for id in [
        "recordly", "steam", "t3code", "warp", "qq", "idle", "explorer", "wps",
    ] {
        let key = format!("flt-in-fold-img-{id}");
        let (icon_rect, _) = folder_rt
            .presented(&key)
            .unwrap_or_else(|| panic!("folder member icon {key} presented"));
        assert!(
            icon_rect[0] >= panel_rect[0] - 0.5
                && icon_rect[0] + icon_rect[2] <= panel_rect[0] + panel_rect[2] + 0.5
                && icon_rect[1] >= panel_rect[1] - 0.5
                && icon_rect[1] + icon_rect[3] <= panel_rect[1] + panel_rect[3] + 0.5,
            "folder icon {key} ({icon_rect:?}) overflowed folder panel ({panel_rect:?})"
        );
    }
    macos_optical::render_runtime_to_offscreen(
        &mut renderer,
        &gpu.device,
        &gpu.queue,
        &l_target,
        &mut folder_rt,
    );
    write_png(
        &dir.join("floating_launcher_folder_open_light.png"),
        lpw,
        lph,
        &l_target.read(&gpu.device),
    );
}
