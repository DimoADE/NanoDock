use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Cx, El, Env, Runtime, el};
use shell_ui::apps_launcher_classic::{ClassicState, Tile, launcher_view};
use shell_ui::{AppsLauncherCategory, AppsLauncherItem, AppsLauncherState};

use crate::helpers::{make_demo_icon_rgba, snapshot_output_dir, wallpaper_backdrop, write_png};

fn scene(s: &AppsLauncherState, cx: &mut Cx<AppsLauncherState>) -> El {
    el().w_full()
        .h_full()
        .child(wallpaper_backdrop())
        .child(launcher_view(s, cx))
}

#[test]
fn classic_launchpad_grid_and_folder_three_appearances() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping Launchpad snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 1280, 800);
    let names = [
        "Calendar",
        "Mail",
        "Maps",
        "Photos",
        "Reminders",
        "Safari",
        "Music",
        "Settings",
        "Preview",
        "Terminal",
        "Weather",
        "Shortcuts",
        "Messages",
        "Pages",
        "Numbers",
        "Keynote",
        "Clip Studio Paint",
        "QuickTime Player",
        "Dictionary",
        "Activity Monitor",
        "Font Book",
        "Console",
        "Books",
        "Podcasts",
        "Calculator",
        "Files",
        "Freeform",
        "Clock",
        "Notes",
        "Contacts",
        "Journal",
        "TextEdit",
        "GarageBand",
        "Stocks",
        "Voice Memos",
        "Camera",
        "TV",
        "Find My",
        "Home",
        "Magnifier",
        "Feedback",
        "Passwords",
        "Tips",
        "News",
        "Chess",
        "Translate",
    ];
    let apps: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let mut app =
                AppsLauncherItem::new(i.to_string(), *name, AppsLauncherCategory::Utilities);
            let seed = (i * 73 % 160) as u8;
            app.set_straight_rgba(
                96,
                96,
                make_demo_icon_rgba(
                    [64 + seed, 205 - seed, 232],
                    [43 + seed, 170 - seed, 160 - seed],
                    [250, 250, 255],
                    i as u8,
                ),
            );
            app
        })
        .collect();
    let mut tiles = vec![
        Tile::Folder {
            name: "实用程序与工具".into(),
            members: apps.iter().take(15).map(|app| app.id.clone()).collect(),
        },
        Tile::Folder {
            name: "全部工具 (滚动)".into(),
            members: apps.iter().take(34).map(|app| app.id.clone()).collect(),
        },
    ];
    tiles.extend(apps.iter().skip(15).map(|app| Tile::App(app.id.clone())));
    for (theme, dark, reduced) in [
        ("dark", true, false),
        ("light", false, false),
        ("rt", true, true),
    ] {
        for (name, folder_idx) in [("grid", None), ("folder", Some(0)), ("folder_scroll", Some(1))] {
            let mut state = AppsLauncherState::default();
            state.dark = dark;
            state.set_reduce_transparency(reduced);
            state.set_all_apps(apps.clone());
            let mut classic = ClassicState::new(7, 5, tiles.clone(), None);
            if let Some(fi) = folder_idx {
                classic.open_folder(fi);
            }
            state.classic = Some(classic);
            state.snap_open_settled();
            let mut rt = Runtime::new(state, scene, (1280.0, 800.0), Env::new(dark, 1.0));
            rt.frame(0.0);
            macos_optical::render_runtime_to_offscreen(
                &mut renderer,
                &gpu.device,
                &gpu.queue,
                &target,
                &mut rt,
            );
            write_png(
                &dir.join(format!("launchpad_{name}_{theme}.png")),
                1280,
                800,
                &target.read(&gpu.device),
            );
        }
    }
}

#[test]
fn add_apps_dialog_and_launchpad_edit_menus_three_appearances() {
    use shell_ui::add_apps_dialog::{AddAppsDialogState, SIZE, view as add_apps_view};
    use std::path::PathBuf;

    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    let (dw, dh) = (SIZE.0 as u32, SIZE.1 as u32);
    let dialog_target = Offscreen::new(&gpu.device, dw, dh);
    for (theme, dark, reduced) in [
        ("dark", true, false),
        ("light", false, false),
        ("rt", true, true),
    ] {
        let mut st = AddAppsDialogState::default();
        st.reset(shell_ui::UiLocale::ZhCn, dark, reduced);
        st.add_paths([
            PathBuf::from(r"C:\Program Files\Demo\Tool.exe"),
            PathBuf::from(r"C:\Users\Me\Desktop\Notes.lnk"),
        ]);
        let mut rt = Runtime::new(st, add_apps_view, SIZE, Env::new(dark, 1.0));
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &dialog_target,
            &mut rt,
        );
        let pixels = dialog_target.read(&gpu.device);
        write_png(
            &dir.join(format!("add_apps_dialog_{theme}.png")),
            dw,
            dh,
            &pixels,
        );
    }

    let lp_target = Offscreen::new(&gpu.device, 1280, 800);
    let apps: Vec<_> = (0..12)
        .map(|i| AppsLauncherItem::new(i.to_string(), format!("App {i}"), AppsLauncherCategory::Utilities))
        .collect();
    let mut tiles = vec![Tile::Folder {
        name: "系统设置".into(),
        members: vec!["0".into(), "1".into()],
    }];
    tiles.extend((2..12).map(|i| Tile::App(i.to_string())));
    for (theme, dark, reduced) in [
        ("dark", true, false),
        ("light", false, false),
        ("rt", true, true),
    ] {
        let mut state = AppsLauncherState::default();
        state.dark = dark;
        state.set_reduce_transparency(reduced);
        state.set_all_apps(apps.clone());
        state.classic = Some(ClassicState::new(7, 5, tiles.clone(), None));
        state.editing = true;
        state.open_tile_context_menu("2", 340.0, 220.0);
        state.toolbar_menu_open = true;
        state.snap_open_settled();
        let mut rt = Runtime::new(state, scene, (1280.0, 800.0), Env::new(dark, 1.0));
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &lp_target,
            &mut rt,
        );
        let pixels = lp_target.read(&gpu.device);
        write_png(
            &dir.join(format!("launchpad_edit_menus_{theme}.png")),
            1280,
            800,
            &pixels,
        );
    }
}

#[test]
fn start_menu_floating_three_appearances() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping Start Menu snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let w = (shell_ui::APPS_LAUNCHER_WIDTH_DIP + 40.0) as u32;
    let h = (shell_ui::APPS_LAUNCHER_HEIGHT_DIP + 40.0) as u32;
    let target = Offscreen::new(&gpu.device, w, h);

    let names = [
        ("NanoFiles", AppsLauncherCategory::Utilities),
        ("NanoMonitor", AppsLauncherCategory::System),
        ("NanoSearch", AppsLauncherCategory::Utilities),
        ("NanoShot", AppsLauncherCategory::Media),
        ("NanoArchive", AppsLauncherCategory::Utilities),
        ("NanoAppManager", AppsLauncherCategory::System),
        ("VS Code", AppsLauncherCategory::Developer),
        ("Terminal", AppsLauncherCategory::Developer),
        ("Browser", AppsLauncherCategory::Productivity),
        ("Notes", AppsLauncherCategory::Productivity),
        ("Music", AppsLauncherCategory::Media),
        ("Chat", AppsLauncherCategory::Social),
        ("Steam", AppsLauncherCategory::Games),
        ("Calculator", AppsLauncherCategory::Utilities),
        ("Calendar", AppsLauncherCategory::Productivity),
        ("Photos", AppsLauncherCategory::Media),
        ("Settings", AppsLauncherCategory::System),
        ("Mail", AppsLauncherCategory::Social),
    ];
    let apps: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, (name, cat))| {
            let mut app = AppsLauncherItem::new(format!("app-{i}"), *name, *cat);
            let seed = (i * 53 % 150) as u8;
            app.set_straight_rgba(
                96,
                96,
                make_demo_icon_rgba(
                    [56 + seed, 195 - seed / 2, 238],
                    [38 + seed / 2, 150 - seed / 2, 200 - seed / 3],
                    [250, 252, 255],
                    i as u8,
                ),
            );
            app
        })
        .collect();
    let recents = apps.iter().take(6).cloned().collect::<Vec<_>>();
    let tiles: Vec<Tile> = apps.iter().map(|a| Tile::App(a.id.clone())).collect();

    let demo_avatar = {
        let mut rgba = make_demo_icon_rgba([62, 134, 245], [244, 152, 92], [255, 250, 240], 1);
        for y in 0..96usize {
            let dy = y as f32 - 47.5;
            for x in 0..96usize {
                let dx = x as f32 - 47.5;
                let cov = (47.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                let a = &mut rgba[(y * 96 + x) * 4 + 3];
                *a = ((*a as f32) * cov).round() as u8;
            }
        }
        rune::Pixels::from_rgba(96, 96, rgba)
    };

    for (theme, dark, reduced, power_open, with_avatar) in [
        ("dark", true, false, false, true),
        ("light", false, false, false, true),
        ("rt", true, true, false, true),
        ("power_dark", true, false, true, false),
    ] {
        let mut state = AppsLauncherState::default();
        state.set_locale(shell_ui::UiLocale::ZhCn);
        state.dark = dark;
        state.set_reduce_transparency(reduced);
        state.set_shadow_margin_dip(20.0);
        state.user_name = "Xiricth Sayers".to_owned();
        state.user_avatar = with_avatar.then(|| demo_avatar.clone());
        state.show_shortcut = true;
        state.set_all_apps(apps.clone());
        state.set_recent_apps(recents.clone());
        state.set_floating_layout(tiles.clone(), None);
        state.power_menu_open = power_open;
        state.snap_open_settled();

        let mut rt = Runtime::new(state, scene, (w as f32, h as f32), Env::new(dark, 1.0));
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("start_menu_{theme}.png")),
            w,
            h,
            &target.read(&gpu.device),
        );
    }
}
