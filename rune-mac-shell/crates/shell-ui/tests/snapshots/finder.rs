use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};
use shell_ui::menubar::StatusCapsules;
use shell_ui::{
    ControlCenterState, MENUBAR_HEIGHT_DIP, MenuBarBackdropMode, MenuBarState, MenuBarTriggerKind,
    PopoverCallbacks, PopoverContent, PopoverState, compute_popover_size_dip, menubar_view,
    popover_view,
};

use crate::helpers::{snapshot_output_dir, write_png};

#[test]
fn finder_and_control_snapshots() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("shell-ui: no GPU adapter for Finder and Control Center snapshots");
        return;
    };
    let out = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let scale = 2.0;
    for (name, dark, reduced) in [
        ("dark", true, false),
        ("light", false, false),
        ("reduced", true, true),
    ] {
        let state = MenuBarState {
            active_app_name: "Notes".into(),
            active_trigger: Some(MenuBarTriggerKind::Application {
                index: 0,
                overflow: false,
            }),
            application_menus: ["文件", "编辑", "格式", "显示", "帮助"]
                .map(String::from)
                .to_vec(),
            status_capsules: StatusCapsules {
                network: Some("↓2.5 MiB/s ↑38 KiB/s".into()),
                cpu: Some(12),
                memory: Some(48),
                temperature: Some(42),
                temperature_unavailable: false,
                ime: Some("中".into()),
                lyrics: Some("今晚的星光".into()),
            },
            clock_text: "11月26日 周四 10:31".into(),
            backdrop_mode: MenuBarBackdropMode::FrostedBar,
            dark,
            reduce_transparency: reduced,
            ..Default::default()
        };
        let size = (1440.0, MENUBAR_HEIGHT_DIP);
        let mut bar = Runtime::new(state, menubar_view, size, Env::new(dark, scale));
        bar.frame(0.0);
        bar.frame(1.0 / 60.0);
        let (w, h) = ((size.0 * scale) as u32, (size.1 * scale) as u32);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut bar,
        );
        write_png(
            &out.join(format!("finder_{name}.png")),
            w,
            h,
            &target.read(&gpu.device),
        );

        for (kind, tinted, editing) in [
            ("clear", false, false),
            ("tinted", true, false),
            ("editor", false, true),
        ] {
            let cc = ControlCenterState {
                volume_percent: 62,
                brightness_percent: Some(78),
                night_light_enabled: Some(true),
                media_title: Some("Moonlight".into()),
                media_artist: Some("Studio Sessions".into()),
                glass_tinted: tinted,
                editing_controls: editing,
                cpu_percent: 12,
                memory_percent: 48,
                ..Default::default()
            };
            let content = PopoverContent::ControlCenter(cc);
            let size = compute_popover_size_dip(&content);
            let mut state = PopoverState::new(content.clone(), PopoverCallbacks::default());
            state.open(content);
            state.dark = dark;
            state.set_reduce_transparency(reduced);
            state.snap_open_settled();
            let mut panel = Runtime::new(state, popover_view, size, Env::new(dark, scale));
            panel.set_transparent(true);
            panel.frame(0.0);
            panel.frame(1.0 / 60.0);
            let (w, h) = ((size.0 * scale) as u32, (size.1 * scale) as u32);
            let target = Offscreen::new(&gpu.device, w, h);
            macos_optical::render_runtime_to_offscreen(
                &mut renderer,
                &gpu.device,
                &gpu.queue,
                &target,
                &mut panel,
            );
            let pixels = target.read(&gpu.device);
            write_png(
                &out.join(format!("control_{kind}_{name}.png")),
                w,
                h,
                &pixels,
            );
            assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 128));
            let alpha = |x: usize, y: usize| pixels[(y * w as usize + x) * 4 + 3];
            assert!(alpha(3, 3) <= 4, "only the soft card shadow may reach the corner");
            let mask = alpha(w as usize / 2, (5.0 * scale) as usize);
            if reduced {
                assert_eq!(mask, 255);
            } else {
                assert!(mask < 40, "desktop mist must not be baked into the popover: {mask}");
            }
        }
    }
}
