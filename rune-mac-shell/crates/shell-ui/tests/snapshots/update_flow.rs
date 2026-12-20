use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Cx, El, Env, Runtime, el};
use shell_ui::toast_banner::{ToastBannerInput, ToastBannerState, toast_banner_view};
use shell_ui::update_prompt::{
    UPDATE_PROMPT_SIZE_DIP, UpdatePromptState, nanodock_brand_icon_rgba, update_prompt_view,
};
use shell_ui::{POPOVER_SHADOW_MARGIN_DIP, TOAST_BANNER_WIDTH_DIP, UiLocale};

use crate::helpers::{snapshot_output_dir, wallpaper_backdrop, write_png};

fn toast_desktop_scene(s: &ToastBannerState, cx: &mut Cx<ToastBannerState>) -> El {
    let canvas_w = TOAST_BANNER_WIDTH_DIP + POPOVER_SHADOW_MARGIN_DIP * 2.0;
    let canvas_h = 180.0;
    el().w_full()
        .h_full()
        .child(wallpaper_backdrop())
        .child(
            el().pin(None, Some(16.0), Some(16.0), None)
                .size(canvas_w, canvas_h)
                .child(toast_banner_view(s, cx)),
        )
}

fn update_prompt_scene(s: &UpdatePromptState, cx: &mut Cx<UpdatePromptState>) -> El {
    el().w_full()
        .h_full()
        .child(wallpaper_backdrop())
        .child(
            el().w_full().h_full().center().child(
                el().size(UPDATE_PROMPT_SIZE_DIP.0, UPDATE_PROMPT_SIZE_DIP.1)
                    .child(update_prompt_view(s, cx)),
            ),
        )
}

#[test]
fn update_reminder_dialog_and_completion_toast_three_appearances() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping update_flow snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    // 1. Top-right update reminder & completion toast cards (Light / Dark / Reduce Transparency).
    let tw = 560u32;
    let th = 220u32;
    let toast_target = Offscreen::new(&gpu.device, tw, th);
    let brand_icon = Some(nanodock_brand_icon_rgba());
    for (kind, title, body, tag) in [
        (
            "available",
            "发现 NanoDock 新版本 v0.2.0",
            "点击查看版本更新公告并选择立即更新",
            "nanodock-update-available",
        ),
        (
            "completed",
            "NanoDock已更新至v0.2.0",
            "更新已完成，当前已运行最新版本",
            "nanodock-update-completed",
        ),
    ] {
        for (mode, dark, reduced) in [
            ("light", false, false),
            ("dark", true, false),
            ("rt", true, true),
        ] {
            let mut st = ToastBannerState::default();
            st.set_locale(UiLocale::ZhCn);
            st.set_dark(dark);
            st.set_reduce_transparency(reduced);
            st.set_now_unix_secs(1_766_200_000);
            let input = ToastBannerInput::new(
                0x5200_0001,
                "rune.nanodock.updater",
                "NanoDock",
                title,
                body,
            )
            .with_tag(tag)
            .with_arrival_time(1_766_200_000)
            .with_icon_rgba(brand_icon.clone());
            let _ = st.push_or_update(input);
            st.snap_all_active();

            let mut rt = Runtime::new(
                st,
                toast_desktop_scene,
                (tw as f32, th as f32),
                Env::new(dark, 1.0),
            );
            rt.frame(0.0);
            macos_optical::render_runtime_to_offscreen(
                &mut renderer,
                &gpu.device,
                &gpu.queue,
                &toast_target,
                &mut rt,
            );
            write_png(
                &dir.join(format!("update_toast_{kind}_{mode}.png")),
                tw,
                th,
                &toast_target.read(&gpu.device),
            );
        }
    }

    // 2. Centered update announcement modal (Light / Dark / Reduce Transparency).
    let pw = (UPDATE_PROMPT_SIZE_DIP.0 + 40.0) as u32;
    let ph = (UPDATE_PROMPT_SIZE_DIP.1 + 40.0) as u32;
    let prompt_target = Offscreen::new(&gpu.device, pw, ph);
    for (mode, dark, reduced) in [
        ("light", false, false),
        ("dark", true, false),
        ("rt", true, true),
    ] {
        let st = UpdatePromptState::sample(UiLocale::ZhCn, dark, reduced);
        let mut rt = Runtime::new(
            st,
            update_prompt_scene,
            (pw as f32, ph as f32),
            Env::new(dark, 1.0),
        );
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &prompt_target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("update_prompt_{mode}.png")),
            pw,
            ph,
            &prompt_target.read(&gpu.device),
        );
    }
}
