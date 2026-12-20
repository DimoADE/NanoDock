use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Cx, El, Env, Runtime, el};
use shell_ui::UiLocale;
use shell_ui::onboarding::{ONBOARDING_SIZE_DIP, OnboardingState, onboarding_view};
use shell_ui::settings_window::{self, PAGE_COMPONENTS, SettingsState};

use crate::helpers::{snapshot_output_dir, wallpaper_backdrop, write_png};

fn welcome_scene(s: &OnboardingState, cx: &mut Cx<OnboardingState>) -> El {
    el().w_full()
        .h_full()
        .child(wallpaper_backdrop())
        .child(
            el().w_full().h_full().center().child(
                el().size(ONBOARDING_SIZE_DIP.0, ONBOARDING_SIZE_DIP.1)
                    .child(onboarding_view(s, cx)),
            ),
        )
}

fn settings_scene(s: &SettingsState, cx: &mut Cx<SettingsState>) -> El {
    el().w_full()
        .h_full()
        .child(wallpaper_backdrop())
        .child(
            el().w_full().h_full().center().child(
                el().size(settings_window::SIZE.0, settings_window::SIZE.1)
                    .child(settings_window::view(s, cx)),
            ),
        )
}

#[test]
fn welcome_splash_and_components_settings_three_appearances() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping onboarding snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    // 1. Borderless "Hello Nano's World" with light-blue mist in dark, light, and RT.
    let w = (ONBOARDING_SIZE_DIP.0 + 40.0) as u32;
    let h = (ONBOARDING_SIZE_DIP.1 + 40.0) as u32;
    let welcome_target = Offscreen::new(&gpu.device, w, h);
    for (name, dark, reduced) in [
        ("welcome_dark", true, false),
        ("welcome_light", false, false),
        ("welcome_rt", true, true),
    ] {
        let mut st = OnboardingState::default();
        st.reset_for_open(UiLocale::ZhCn, dark, reduced, false);
        st.elapsed = 1.25;
        let mut rt = Runtime::new(st, welcome_scene, (w as f32, h as f32), Env::new(dark, 1.0));
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &welcome_target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("onboarding_{name}.png")),
            w,
            h,
            &welcome_target.read(&gpu.device),
        );
    }

    // 2. Settings -> "组件管理" (first-run locked + lock prompt, and normal unlocked) in dark/light/RT.
    let sw = (settings_window::SIZE.0 + 40.0) as u32;
    let sh = (settings_window::SIZE.1 + 40.0) as u32;
    let settings_target = Offscreen::new(&gpu.device, sw, sh);
    for (name, dark, reduced, first_run) in [
        ("components_first_run_dark", true, false, true),
        ("components_first_run_light", false, false, true),
        ("components_first_run_rt", true, true, true),
        ("components_normal_dark", true, false, false),
        ("components_normal_light", false, false, false),
        ("components_normal_rt", true, true, false),
    ] {
        let mut st = SettingsState::default();
        st.data.locale = UiLocale::ZhCn;
        st.data.dark = dark;
        st.data.reduce_transparency = reduced;
        if first_run {
            st.enter_first_run_components();
            st.navigate(0); // Trigger the lock prompt banner for visual verification.
        } else {
            st.page = PAGE_COMPONENTS;
            st.first_run_setup_locked = false;
            st.component_draft.nanoshot = false;
        }
        let mut rt = Runtime::new(
            st,
            settings_scene,
            (sw as f32, sh as f32),
            Env::new(dark, 1.0),
        );
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &settings_target,
            &mut rt,
        );
            write_png(
                &dir.join(format!("settings_{name}.png")),
                sw,
                sh,
                &settings_target.read(&gpu.device),
            );
        }

    // 3. Settings sidebar scrolled to reveal localized Chinese groups ("文件管理器" / "截图工具" / "任务管理器" / "全局文件搜索").
    for (mode, dark, reduced) in [
        ("light", false, false),
        ("dark", true, false),
        ("rt", true, true),
    ] {
        let mut st = SettingsState::default();
        st.data.locale = UiLocale::ZhCn;
        st.data.dark = dark;
        st.data.reduce_transparency = reduced;
        st.page = PAGE_COMPONENTS;
        st.first_run_setup_locked = false;
        let mut rt = Runtime::new(
            st,
            settings_scene,
            (sw as f32, sh as f32),
            Env::new(dark, 1.0),
        );
        rt.frame(0.0);
        // Scroll the sidebar down to expose File Manager / Screenshot Tool / Task Manager / Global File Search.
        rt.update(|_, tx| tx.scroll_to_instant("settings-sidebar-scroll", 0.0, 420.0));
        rt.frame(0.05);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &settings_target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("settings_sidebar_zh_{mode}.png")),
            sw,
            sh,
            &settings_target.read(&gpu.device),
        );
    }
}
