use super::helpers::{build_dock_items_for_probe, save_png};
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Color, Cx, El, Env, Runtime, el};
use shell_ui::{DOCK_WINDOW_HEIGHT_DIP, DockCallbacks, DockState, dock_view};

#[test]
fn dock_screenshot_switch_is_visible_and_dispatches_the_new_value() {
    use shell_ui::settings_window::{Change, Control, Label, SIZE, SettingsState, view};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    let Some(gpu) = Gpu::test_headless() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, SIZE.0 as u32, SIZE.1 as u32);
    for (name, dark, reduced, enabled) in [
        ("light", false, false, true),
        ("dark", true, false, false),
        ("reduced", false, true, true),
    ] {
        let value = Arc::new(AtomicU32::new(2));
        let changed = value.clone();
        let mut state = SettingsState {
            page: 1,
            on_change: Some(Arc::new(move |change| {
                if let Change::Set(Label::AllowScreenshots, new) = change {
                    changed.store(new, Ordering::Relaxed);
                }
            })),
            ..Default::default()
        };
        state.data.locale = shell_ui::UiLocale::ZhCn;
        state.data.dark = dark;
        state.data.reduce_transparency = reduced;
        state.data.pages[1] = vec![
            (Label::Position, Control::Choice(1, vec!["左侧", "底部", "右侧"])),
            (Label::Size, Control::Step(44, 32, 72, 2)),
            (Label::Zoom, Control::Step(148, 100, 200, 2)),
            (Label::Hide, Control::Switch(false)),
            (Label::Dodge, Control::Switch(true)),
            (Label::AllowScreenshots, Control::Switch(enabled)),
            (Label::Follow, Control::Switch(true)),
        ];
        let mut rt = Runtime::new(state, view, SIZE, Env::new(dark, 1.0));
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer, &gpu.device, &gpu.queue, &target, &mut rt,
        );
        save_png(&format!("screenshot-switch-{name}.png"), target.width, target.height, &target.read(&gpu.device));
        let (x, y) = rt.find("settings-AllowScreenshots-5-switch").unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert_eq!(value.load(Ordering::Relaxed), u32::from(!enabled));
    }
}

#[test]
fn dock_coating_stays_neutral_on_a_white_window() {
    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let window = (560., DOCK_WINDOW_HEIGHT_DIP);
    let (w, h) = (1120, (window.1 * 2.) as u32);
    let target = Offscreen::new(&gpu.device, w, h);
    for (name, dark, reduced) in [
        ("light", false, false),
        ("dark", true, false),
        ("reduced", true, true),
    ] {
        let mut dock = DockState::new(
            build_dock_items_for_probe(),
            DockCallbacks::default(),
            window,
        );
        dock.set_pixel_scale(2.);
        dock.dark = dark;
        dock.set_reduce_transparency(reduced);
        let mut rt = Runtime::new(dock, dock_view, window, Env::new(dark, 2.));
        rt.set_transparent(true);
        rt.frame(0.);
        let pill = rt.state.current_resting_bounds();
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        let pixels = target.read(&gpu.device);
        // Rune's premultiplied coating sits above DWM. Test the full six-DIP
        // top edge over a neutral surface, away from the rounded ends.
        let top = (pill.y * 2.).round() as usize;
        let left = (pill.x * 2.).round() as usize;
        let right = ((pill.x + pill.width) * 2.).round() as usize;
        for y in top..top + 12 {
            for x in left + 48..right - 48 {
                let index = (y * w as usize + x) * 4;
                let rgba = &pixels[index..index + 4];
                assert!(
                    rgba[2].saturating_sub(rgba[0]) <= 10,
                    "{name} at {x},{y}: {rgba:?}"
                );
            }
        }
        let mut composited = pixels;
        let background = if dark { 38u16 } else { 255 };
        for pixel in composited.as_chunks_mut::<4>().0 {
            let base = (255 - u16::from(pixel[3])) * background / 255;
            for channel in &mut pixel[..3] {
                *channel = channel.saturating_add(base as u8);
            }
            pixel[3] = 255;
        }
        save_png(&format!("dock-neutral-{name}.png"), w, h, &composited);
    }
}

#[test]
fn switch_lens_pulls_same_canvas_contrast_into_both_dock_edges() {
    fn view(state: &DockState, cx: &mut Cx<DockState>) -> El {
        let pill = state.current_resting_bounds();
        let stripe = el()
            .absolute(pill.x + 60.0, pill.y + 5.0)
            .size(100.0, pill.height - 10.0)
            .fill(Color::BLACK);
        el()
            .size(560.0, DOCK_WINDOW_HEIGHT_DIP)
            .fill(Color::WHITE)
            .child(stripe)
            .child(dock_view(state, cx))
    }

    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let window = (560.0, DOCK_WINDOW_HEIGHT_DIP);
    let mut dock = DockState::new(build_dock_items_for_probe(), DockCallbacks::default(), window);
    dock.set_pixel_scale(2.0);
    dock.dark = false;
    let mut rt = Runtime::new(dock, view, window, Env::new(false, 2.0));
    rt.frame(0.0);
    let pill = rt.state.current_resting_bounds();
    let (w, h) = (1120, (window.1 * 2.0) as u32);
    let target = Offscreen::new(&gpu.device, w, h);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    macos_optical::render_runtime_to_offscreen(
        &mut renderer, &gpu.device, &gpu.queue, &target, &mut rt,
    );
    let pixels = target.read(&gpu.device);
    save_png("dock-same-canvas-contrast.png", w, h, &pixels);
    let green = |x: f32, y: f32| {
        let col = ((pill.x + x) * 2.0).round() as usize;
        let row = ((pill.y + y) * 2.0).round() as usize;
        pixels[(row * w as usize + col) * 4 + 1]
    };
    // The first five DIP of the source are white. A clear rim alone cannot pull
    // the black stripe into this band. Compare with unmarked glass on the same row.
    for y in [1.0, pill.height - 1.5] {
        let contrast = green(180.0, y).saturating_sub(green(110.0, y));
        assert!(contrast > 80, "missing refraction at y={y}, contrast={contrast}");
    }
}
