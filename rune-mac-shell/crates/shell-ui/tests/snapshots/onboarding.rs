use std::path::PathBuf;

use image::imageops::{FilterType, resize};
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Cx, El, Env, Pixels, Runtime, el};
use shell_ui::UiLocale;
use shell_ui::onboarding::{
    ONBOARDING_SIZE_DIP, OnboardingComponent, OnboardingPhase, OnboardingPreviewFrame,
    OnboardingSelection, OnboardingState, onboarding_view,
};

use crate::helpers::{snapshot_output_dir, wallpaper_backdrop, write_png};

fn scene(s: &OnboardingState, cx: &mut Cx<OnboardingState>) -> El {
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

fn load_repo_preview(comp: OnboardingComponent) -> Vec<OnboardingPreviewFrame> {
    let images_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("src")
        .join("images");
    let path = images_dir.join(comp.preview_filename());
    let Ok(dyn_img) = image::open(&path) else {
        return Vec::new();
    };
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let pixels = if w > 960 && h > 0 {
        let nw = 960;
        let nh = ((h as f64 * (960.0 / w as f64)).round() as u32).max(1);
        let scaled = resize(&rgba, nw, nh, FilterType::Triangle);
        Pixels::from_rgba(nw, nh, scaled.into_raw())
    } else {
        Pixels::from_rgba(w, h, rgba.into_raw())
    };
    vec![OnboardingPreviewFrame {
        pixels,
        duration_ms: 0,
    }]
}

#[test]
fn onboarding_wizard_three_appearances_and_all_seven_demos() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping onboarding snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let w = (ONBOARDING_SIZE_DIP.0 + 40.0) as u32;
    let h = (ONBOARDING_SIZE_DIP.1 + 40.0) as u32;
    let target = Offscreen::new(&gpu.device, w, h);

    for (name, dark, reduced, comp, phase) in [
        ("dark", true, false, OnboardingComponent::NanoDock, OnboardingPhase::Setup),
        ("light", false, false, OnboardingComponent::NanoFiles, OnboardingPhase::Setup),
        ("rt", true, true, OnboardingComponent::NanoMonitor, OnboardingPhase::Setup),
        ("shot_dark", true, false, OnboardingComponent::NanoShot, OnboardingPhase::Setup),
        ("archive_dark", true, false, OnboardingComponent::NanoArchive, OnboardingPhase::Setup),
        ("appmgr_dark", true, false, OnboardingComponent::NanoAppManager, OnboardingPhase::Setup),
        ("welcome_dark", true, false, OnboardingComponent::NanoDock, OnboardingPhase::Welcome { elapsed: 1.15 }),
        ("welcome_light", false, false, OnboardingComponent::NanoDock, OnboardingPhase::Welcome { elapsed: 1.15 }),
    ] {
        let mut st = OnboardingState::default();
        st.reset_for_open(
            UiLocale::ZhCn,
            dark,
            reduced,
            false,
            OnboardingSelection::all_enabled(),
        );
        st.selected = comp;
        st.phase = phase;
        if matches!(phase, OnboardingPhase::Setup) {
            st.set_preview_frames(comp, load_repo_preview(comp));
        }
        let mut rt = Runtime::new(st, scene, (w as f32, h as f32), Env::new(dark, 1.0));
        rt.frame(0.0);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("onboarding_{name}.png")),
            w,
            h,
            &target.read(&gpu.device),
        );
    }
}
