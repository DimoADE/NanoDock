use macos_kit::ControlSize;

use super::*;

#[test]
fn b1_ior_one_air_identity_gpu_offscreen_mae() {
    // GPU offscreen Pass 1 vs Pass 2 interior MAE strictly < 1.0 / 255.0 (0..255 LSB).
    for profile in [SurfaceProfile::ConvexSquircle, SurfaceProfile::Lip] {
        let mae_lsb = measure_air_identity_gpu_mae(profile)
            .expect("offscreen wgpu optical pipeline should initialize cleanly");
        assert!(
            mae_lsb < 1.0,
            "B1 GPU air identity MAE violated for {profile:?}: MAE = {mae_lsb:.4} LSB (must be < 1.0)"
        );
    }
}

#[test]
fn d3_reduce_transparency_gpu_opaque_matte_degradation() {
    // D3 Reduce Transparency: GPU output turns into opaque high-contrast matte (>= 0.95)
    let req = LabRenderRequest {
        specimen: LabSpecimenKind::Switch,
        backdrop: LabBackdropKind::DiagonalStripesRuler,
        optical: ComponentTuningSpec::official_preset(
            LabSpecimenKind::Switch,
            ControlSize::Medium,
        )
        .optical,
        reduce_transparency: true,
        dark_mode: true,
        ..LabRenderRequest::default()
    };
    let out = render_lab_stage_and_loupe(&req).expect("reduce_transparency GPU pass ok");
    let cx = out.lens_center_dip[0].round() as u32;
    let cy = out.lens_center_dip[1].round() as u32;
    let idx = ((cy * out.stage_w + cx) * 4) as usize;
    assert!(
        out.stage_rgba[idx + 3] >= 245,
        "D3 Reduce Transparency center pixel alpha must be opaque (>= 0.95), got {}",
        out.stage_rgba[idx + 3]
    );
    // Verify crosshair uv shift is strictly zero under Reduce Transparency
    assert_eq!(out.crosshair_uv_shift_px, [0.0, 0.0]);
}

#[test]
fn optical_gpu_release_and_reinit_preserves_pixel_output() {
    let req = LabRenderRequest::default();
    let out1 = render_lab_stage_and_loupe(&req).expect("initial offscreen optical render ok");
    let stage_before = out1.stage_rgba.clone();
    let loupe_before = out1.loupe_rgba.clone();

    release_lab_gpu_resources();

    let out2 = render_lab_stage_and_loupe(&req).expect("re-initialized optical render ok");
    assert_eq!(out2.stage_rgba, stage_before);
    assert_eq!(out2.loupe_rgba, loupe_before);
}

#[test]
fn multipass_blur_melts_stripes_input_preset_is_smoked_and_invalidate_clears_backdrops() {
    // 1. Verify Input (`TextField`) & `SearchField` presets default to Frost >= 12px & Tint >= 0.58.
    let tf_preset = ComponentTuningSpec::official_preset(
        LabSpecimenKind::TextField,
        ControlSize::Medium,
    );
    assert!(
        tf_preset.optical.frost_blur_dip >= 12.0,
        "Input preset frost_blur_dip must be >= 12.0, got {}",
        tf_preset.optical.frost_blur_dip
    );
    assert!(
        tf_preset.optical.frost_mix >= 0.99,
        "Input preset frost_mix must be 1.0, got {}",
        tf_preset.optical.frost_mix
    );
    assert!(
        tf_preset.optical.tint_alpha >= 0.58,
        "Input preset tint_alpha must be >= 0.58, got {}",
        tf_preset.optical.tint_alpha
    );

    // 2. Verify genuine multi-pass blur melts high-contrast 8px checkerboard at 28/36/42px sigma
    //    (zero 4px/20-tap cap, 0% sharp stripe bleed-through).
    let measure_center_ripple = |sigma_dip: f32, frost_mix: f32| -> u8 {
        let req = LabRenderRequest {
            specimen: LabSpecimenKind::FreeLens,
            backdrop: LabBackdropKind::FineCheckerboard,
            optical: OpticalTuning {
                profile: SurfaceProfile::ConvexSquircle,
                bezel_width_px: 3.0,
                glass_thickness_px: 4.0,
                ior: 1.0,
                dispersion: 0.0,
                lip_mix: 0.0,
                frost_blur_dip: sigma_dip,
                frost_mix,
                tint_alpha: 0.0,
                squircle_n: 4.0,
                light_angle_deg: -45.0,
                specular_opacity: 0.0,
                specular_falloff: 5.0,
                specular_saturation: 1.0,
                opposite_rim_gain: 0.0,
            },
            debug_view: ShaderDebugView::FinalComposite,
            dark_mode: true,
            reduce_transparency: false,
            active_presence: 1.0,
            scale: 1,
            ..LabRenderRequest::default()
        };
        let out = render_lab_stage_and_loupe(&req).expect("multi-pass blur render ok");
        let mut min_l = 255u8;
        let mut max_l = 0u8;
        for y in 160..200 {
            for x in 150..210 {
                let idx = ((y * out.stage_w + x) * 4) as usize;
                let luma = ((u16::from(out.stage_rgba[idx]) * 54
                    + u16::from(out.stage_rgba[idx + 1]) * 183
                    + u16::from(out.stage_rgba[idx + 2]) * 19)
                    >> 8) as u8;
                min_l = min_l.min(luma);
                max_l = max_l.max(luma);
            }
        }
        max_l.saturating_sub(min_l)
    };

    let sharp_ripple = measure_center_ripple(0.0, 0.0);
    assert!(
        sharp_ripple >= 160,
        "unblurred 8px checkerboard must have high contrast (>= 160), got {sharp_ripple}"
    );
    for &sigma in &[28.0_f32, 36.0, 42.0] {
        let melted_ripple = measure_center_ripple(sigma, 1.0);
        assert!(
            melted_ripple <= 4,
            "multi-pass blur at sigma={sigma}px failed to melt checkerboard: ripple={melted_ripple}"
        );
    }

    // 3. Verify `TextField` preset renders dark smoked frosted glass over bright rainbow stripes
    //    with WCAG AA (>= 4.5:1) dark background luminance for white text.
    let tf_req = LabRenderRequest {
        specimen: LabSpecimenKind::TextField,
        backdrop: LabBackdropKind::DiagonalStripesRuler,
        optical: tf_preset.optical,
        dark_mode: true,
        active_presence: 1.0,
        scale: 1,
        ..LabRenderRequest::default()
    };
    let tf_out = render_lab_stage_and_loupe(&tf_req).expect("TextField GPU render ok");
    let mut tf_max_luma = 0u8;
    for y in 172..188 {
        for x in 100..260 {
            let idx = ((y * tf_out.stage_w + x) * 4) as usize;
            let luma = ((u16::from(tf_out.stage_rgba[idx]) * 54
                + u16::from(tf_out.stage_rgba[idx + 1]) * 183
                + u16::from(tf_out.stage_rgba[idx + 2]) * 19)
                >> 8) as u8;
            tf_max_luma = tf_max_luma.max(luma);
        }
    }
    assert!(
        tf_max_luma <= 112,
        "Dark Input preset over rainbow stripes must stay smoked for >=4.5:1 white text contrast (max_luma={tf_max_luma})"
    );

    // 4. Verify `invalidate_optical_backdrop_caches` bumps epoch and clears cached scenes cleanly.
    let epoch_before = macos_kit::optical::backdrop_cache_epoch();
    let epoch_after = invalidate_optical_backdrop_caches(true);
    assert!(epoch_after > epoch_before);
    let dark_split = LabRenderRequest {
        specimen: LabSpecimenKind::FreeLens,
        backdrop: LabBackdropKind::SplitLightDark,
        optical: OpticalTuning {
            ior: 1.0,
            frost_blur_dip: 0.0,
            frost_mix: 0.0,
            tint_alpha: 0.0,
            specular_opacity: 0.0,
            ..OpticalTuning::default()
        },
        dark_mode: true,
        ..LabRenderRequest::default()
    };
    let out_after = render_lab_stage_and_loupe(&dark_split).expect("post-invalidate render ok");
    assert_eq!(out_after.stage_w, LAB_STAGE_DIP);
}

#[test]
fn presence_continuity_near_zero_and_shadow_threshold_within_one_lsb() {
    let max_channel_diff = |a: &[u8], b: &[u8]| -> u8 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b.iter())
            .map(|(&x, &y)| x.abs_diff(y))
            .max()
            .unwrap_or(0)
    };

    // Verify continuous zero-pop degradation across both rest-knob specimens (`Switch`) and
    // pure-glass specimens (`GlassButton`, `Popover12Way` with drop shadow + outer dark ring)
    // in both dark and light modes over high-contrast backdrops.
    let cases = [
        (LabSpecimenKind::Switch, LabBackdropKind::FineCheckerboard, true),
        (LabSpecimenKind::Switch, LabBackdropKind::DiagonalStripesRuler, false),
        (LabSpecimenKind::GlassButton, LabBackdropKind::FineCheckerboard, true),
        (LabSpecimenKind::GlassButton, LabBackdropKind::DiagonalStripesRuler, false),
        (LabSpecimenKind::Popover12Way, LabBackdropKind::FineCheckerboard, true),
        (LabSpecimenKind::Popover12Way, LabBackdropKind::DiagonalStripesRuler, false),
    ];

    for (specimen, backdrop, dark_mode) in cases {
        let preset = ComponentTuningSpec::official_preset(specimen, ControlSize::Medium);
        let make_req = |presence: f32| LabRenderRequest {
            specimen,
            backdrop,
            optical: preset.optical,
            debug_view: ShaderDebugView::FinalComposite,
            dark_mode,
            reduce_transparency: false,
            active_presence: presence,
            scale: 1,
            ..LabRenderRequest::default()
        };

        let out_zero = render_lab_stage_and_loupe(&make_req(0.000))
            .expect("GPU render at presence=0.000 ok");
        let out_tiny = render_lab_stage_and_loupe(&make_req(0.002))
            .expect("GPU render at presence=0.002 ok");
        let diff_zero = max_channel_diff(&out_zero.stage_rgba, &out_tiny.stage_rgba);
        assert!(
            diff_zero <= 1,
            "presence=0.002 vs 0.000 discontinuity for {specimen:?} (dark={dark_mode}): max_diff={diff_zero} LSB (must be <= 1)"
        );

        // Also verify zero pop across the legacy `0.01` drop-shadow / outer-ring branch.
        let out_below = render_lab_stage_and_loupe(&make_req(0.009))
            .expect("GPU render at presence=0.009 ok");
        let out_above = render_lab_stage_and_loupe(&make_req(0.011))
            .expect("GPU render at presence=0.011 ok");
        let diff_shadow = max_channel_diff(&out_below.stage_rgba, &out_above.stage_rgba);
        assert!(
            diff_shadow <= 1,
            "presence=0.011 vs 0.009 shadow/ring pop for {specimen:?} (dark={dark_mode}): max_diff={diff_shadow} LSB (must be <= 1)"
        );
    }
}
