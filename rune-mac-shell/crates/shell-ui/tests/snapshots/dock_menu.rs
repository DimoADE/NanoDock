use crate::helpers::{snapshot_output_dir, write_png};
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};
use shell_ui::i18n::dock_menu::DockMenuEdit;
use shell_ui::settings_window::{Change, Label, SIZE, SettingsState, dock_menu_controls, view};
use std::sync::{Arc, Mutex};

#[test]
fn dock_menu_editor_navigation_actions_and_appearances() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let mut state = SettingsState {
        on_change: Some(Arc::new(move |change| sink.lock().unwrap().push(change))),
        ..Default::default()
    };
    state.data.pages[16] = dock_menu_controls(state.data.locale, &[]);
    let mut editor = Runtime::new(state, view, SIZE, Env::new(true, 1.0));
    editor.frame(0.0);
    for key in [
        "settings-tab-16",
        "dock-menu-apps:open-MoveDown",
        "dock-menu-apps:open-enabled",
        "settings-RestoreDockMenu-0",
    ] {
        let (x, y) = editor.find(key).unwrap_or_else(|| panic!("missing {key}"));
        editor.pointer_down(x, y);
        editor.pointer_up(x, y);
        editor.frame(1.0 / 60.0);
    }
    assert!(matches!(events.lock().unwrap().as_slice(), [
        Change::EditDockMenu("apps:open", DockMenuEdit::Down),
        Change::EditDockMenu("apps:open", DockMenuEdit::Visible(false)),
        Change::Command(Label::RestoreDockMenu),
    ]));

    let Some(gpu) = Gpu::test_headless() else { return };
    let out = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    for (name, dark, reduced) in [
        ("light", false, false), ("dark", true, false), ("reduced", true, true),
    ] {
        let mut state = SettingsState { page: 16, ..Default::default() };
        state.data.dark = dark;
        state.data.reduce_transparency = reduced;
        state.data.pages[16] = dock_menu_controls(state.data.locale, &[]);
        let mut panel = Runtime::new(state, view, SIZE, Env::new(dark, 1.0));
        panel.frame(0.0);
        let (w, h) = (SIZE.0 as u32, SIZE.1 as u32);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer, &gpu.device, &gpu.queue, &target, &mut panel,
        );
        write_png(&out.join(format!("dock_menu_{name}.png")), w, h, &target.read(&gpu.device));
        panel.update(|_, tx| tx.scroll_to_bottom_instant("settings-page-16"));
        panel.frame(1. / 60.);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer, &gpu.device, &gpu.queue, &target, &mut panel,
        );
        write_png(
            &out.join(format!("settings_bottom_{name}.png")),
            w,
            h,
            &target.read(&gpu.device),
        );
    }
}

#[test]
fn settings_sidebar_scrolls_behind_the_fixed_search_field() {
    let gpu = Gpu::test_headless();
    let mut renderer = gpu
        .as_ref()
        .map(|g| Renderer::new(&g.device, OFFSCREEN_FORMAT));
    let out = snapshot_output_dir("shell-ui-snapshots");
    for (name, dark, reduced, tiled) in [
        ("light", false, false, false),
        ("dark", true, false, false),
        ("reduced", false, true, false),
        ("tiled", false, false, true),
    ] {
        let mut state = SettingsState {
            page: 1,
            ..Default::default()
        };
        state.data.locale = shell_ui::UiLocale::ZhCn;
        state.data.pages[1] = vec![
            (Label::Size, shell_ui::settings_window::Control::Step(48, 16, 128, 2)),
            (Label::Hide, shell_ui::settings_window::Control::Switch(true)),
        ];
        state.data.dark = dark;
        state.data.reduce_transparency = reduced;
        state.data.tiled_sidebar = tiled;
        let mut rt = Runtime::new(state, view, (880., 480.), Env::new(dark, 1.75));
        rt.frame(0.);
        let search = rt.find("settings-search").unwrap();
        let offset = rt.find("settings-tab-9").unwrap().1 - search.1;
        rt.update(move |_, tx| tx.scroll_to_instant("settings-sidebar-scroll", 0., offset));
        rt.frame(1. / 60.);
        rt.frame(1. / 60.);
        assert_eq!(rt.find("settings-search"), Some(search));
        let covered = rt.find("settings-tab-9").unwrap();
        assert!((covered.1 - search.1).abs() < 1.);
        if let (Some(gpu), Some(renderer)) = (&gpu, &mut renderer) {
            let target = Offscreen::new(&gpu.device, 1540, 840);
            macos_optical::render_runtime_to_offscreen(
                renderer,
                &gpu.device,
                &gpu.queue,
                &target,
                &mut rt,
            );
            write_png(
                &out.join(format!("settings_sidebar_{name}.png")),
                target.width,
                target.height,
                &target.read(&gpu.device),
            );
        }
        for (key, expected_page) in [
            ("settings-tab-0", 1),
            ("settings-tab-9-icon", 1),
            ("settings-search", 1),
            ("settings-tab-10", 10),
        ] {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
            assert_eq!(rt.state.page, expected_page, "{name} {key}");
        }
    }
}

#[test]
fn settings_scroll_independently_and_reveal_a_search_hit() {
    use shell_ui::settings_window::Control;
    let mut state = SettingsState::default();
    state.data.pages[0] = vec![(Label::Animations, Control::Switch(true)); 20];
    state.data.pages[1] = vec![(Label::Size, Control::Switch(true)); 18];
    state.data.pages[1].push((Label::DockBlur, Control::Step(50, 0, 100, 1)));
    let mut rt = Runtime::new(state, view, (880., 480.), Env::new(true, 1.0));
    rt.frame(0.);
    for key in ["settings-sidebar-scroll", "settings-page-0"] {
        let bounds = rt.presented(key).unwrap().0;
        assert!(bounds[1] + bounds[3] <= 480.1, "{key} {bounds:?}");
        assert!(rt.scroll_max_f64(key).unwrap().1 > 0., "{key} {bounds:?}");
        let (x, y) = rt.find(key).unwrap();
        rt.wheel(x, y, -200.);
        for _ in 0..20 {
            rt.frame(1. / 60.);
        }
        assert!(rt.scroll_offset_f64(key).unwrap().1 > 0., "{key}");
    }
    rt.update(|s, _| {
        s.query = rune::TextEdit::new(Label::DockBlur.text(s.data.locale));
    });
    rt.frame(1. / 60.);
    let (x, y) = rt.find("settings-hit-1-18").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.state.page, 1);
    assert!(rt.state.query.text.is_empty());
    assert!(rt.scroll_offset_f64("settings-page-1").unwrap().1 > 0.);
    let rect = rt.presented("settings-DockBlur-18").unwrap().0;
    assert!(rect[1] + rect[3] <= 480.1, "{rect:?}");

    rt.update(|_, tx| tx.scroll_to_bottom_instant("settings-page-1"));
    rt.frame(1. / 60.);
    let form = rt.presented("settings-form-1").unwrap().0;
    let bottom_gap = 480. - form[1] - form[3];
    assert!((bottom_gap - 22.).abs() < 1., "bottom gap: {bottom_gap}");
}
