use std::sync::Arc;

use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Color, Env, Runtime, el, wgpu};

use crate::compositor::{
    OpticalPass, can_reuse_lens_pyramid, rect_contains_rect, shared_cache_for_compositor,
};
use crate::pyramid::{
    MIPS, PyramidPass, STEP, WarmedPyramid, compute_high_water_pyramid_size,
    plan_region_for_rect_in_bounds_with_top,
};
use crate::quality::resolve_quality_tier;
use crate::{
    FigmaBlendMode, LiquidBridgeSpec, LiquidGlassSpec, MARK_LIQUID_GLASS, MacosOpticalElExt,
    OPTICAL_FLAG_LOW_COST_IGPU, OpticalCompositor, OpticalQualityTier, PhysicalOpticalParams,
    precompiled_misses, smooth_k_for_gap_dip,
};

fn px_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn quality_tier_resolution_respects_env_overrides_and_device_types() {
    assert_eq!(OPTICAL_FLAG_LOW_COST_IGPU, 16384);
    assert_eq!(
        resolve_quality_tier(Some("full"), wgpu::DeviceType::IntegratedGpu),
        OpticalQualityTier::Full
    );
    assert_eq!(
        resolve_quality_tier(Some(" FULL "), wgpu::DeviceType::Cpu),
        OpticalQualityTier::Full
    );
    for raw in ["igpu", "low", "integrated", " IGPU ", "Low"] {
        assert_eq!(
            resolve_quality_tier(Some(raw), wgpu::DeviceType::DiscreteGpu),
            OpticalQualityTier::IntegratedGpu,
            "override={raw:?}"
        );
    }
    // Unrecognized override falls back to adapter device type.
    assert_eq!(
        resolve_quality_tier(Some("unknown"), wgpu::DeviceType::DiscreteGpu),
        OpticalQualityTier::Full
    );
    assert_eq!(
        resolve_quality_tier(None, wgpu::DeviceType::DiscreteGpu),
        OpticalQualityTier::Full
    );
    assert_eq!(
        resolve_quality_tier(None, wgpu::DeviceType::Other),
        OpticalQualityTier::Full
    );
    assert_eq!(
        resolve_quality_tier(None, wgpu::DeviceType::IntegratedGpu),
        OpticalQualityTier::IntegratedGpu
    );
    assert_eq!(
        resolve_quality_tier(None, wgpu::DeviceType::Cpu),
        OpticalQualityTier::IntegratedGpu
    );
    assert_eq!(
        resolve_quality_tier(None, wgpu::DeviceType::VirtualGpu),
        OpticalQualityTier::IntegratedGpu
    );

    let mut comp = OpticalCompositor::new();
    assert_eq!(comp.quality_tier(), None);
    assert!(!comp.has_live_lens_frame());
    comp.set_quality_tier(Some(OpticalQualityTier::IntegratedGpu));
    assert_eq!(comp.quality_tier(), Some(OpticalQualityTier::IntegratedGpu));
    comp.set_quality_tier(None);
    assert_eq!(comp.quality_tier(), None);
    comp.set_lens_cache_footprint(Some([10.0, 20.0, 300.0, 80.0]));
    comp.set_lens_cache_footprint(None);
}

#[test]
fn lens_pyramid_containment_and_high_water_size_avoid_thrashing() {
    let outer = [100.0, 800.0, 600.0, 96.0];
    let inner = [140.0, 804.0, 520.0, 88.0];
    let outside = [90.0, 800.0, 600.0, 96.0];
    assert!(rect_contains_rect(outer, inner));
    assert!(rect_contains_rect(outer, outer));
    assert!(!rect_contains_rect(outer, outside));
    assert!(!rect_contains_rect([0.0, 0.0, 0.0, 10.0], inner));

    let cached = Some((outer, 12.0f32, [0i32, 0], [1920u32, 1080]));
    assert!(can_reuse_lens_pyramid(true, cached, inner, 12.0, [0, 0], [1920, 1080]));
    assert!(!can_reuse_lens_pyramid(false, cached, inner, 12.0, [0, 0], [1920, 1080]));
    assert!(!can_reuse_lens_pyramid(true, cached, outside, 12.0, [0, 0], [1920, 1080]));
    assert!(!can_reuse_lens_pyramid(true, cached, inner, 16.0, [0, 0], [1920, 1080]));
    assert!(!can_reuse_lens_pyramid(true, cached, inner, 12.0, [16, 0], [1920, 1080]));
    assert!(!can_reuse_lens_pyramid(true, cached, inner, 12.0, [0, 0], [1280, 720]));

    // High-water allocation: initial fits tightly, slight shrink stays stable, growth adds headroom,
    // and only a large drop below cap shrinks.
    let initial = compute_high_water_pyramid_size([0, 0], [256, 128], [640, 256]);
    assert_eq!(initial, [256, 128]);
    let minor_shrink = compute_high_water_pyramid_size(initial, [192, 128], [640, 256]);
    assert_eq!(minor_shrink, initial);
    let slight_grow = compute_high_water_pyramid_size(initial, [320, 128], [640, 256]);
    assert_eq!(slight_grow, [320 + STEP, 128]);
    let minor_cap_dip = compute_high_water_pyramid_size(slight_grow, [256, 128], [320, 256]);
    assert_eq!(minor_cap_dip, slight_grow);
    let large_cap_drop =
        compute_high_water_pyramid_size([640, 256], [128, 128], [256, 256]);
    assert_eq!(large_cap_drop, [256, 256]);

    // IntegratedGpu caps pyramid top level 1 mip below Full for huge blur sigmas.
    let full_plan = plan_region_for_rect_in_bounds_with_top(
        [0.0, 0.0, 500.0, 200.0],
        140.0,
        [0.0, 0.0, 1920.0, 1080.0],
        OpticalQualityTier::Full.max_pyramid_top_level(),
    )
    .expect("full plan");
    let igpu_plan = plan_region_for_rect_in_bounds_with_top(
        [0.0, 0.0, 500.0, 200.0],
        140.0,
        [0.0, 0.0, 1920.0, 1080.0],
        OpticalQualityTier::IntegratedGpu.max_pyramid_top_level(),
    )
    .expect("igpu plan");
    assert_eq!(full_plan.levels, MIPS as usize - 1);
    assert_eq!(igpu_plan.levels, MIPS as usize - 2);
}

#[test]
fn pyramid_initial_clear_flag_and_igpu_rgba8_format() {
    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let warmed = Arc::new(WarmedPyramid::new_with_format(
        &gpu.device,
        OpticalQualityTier::IntegratedGpu.pyramid_format(),
    ));
    let mut pass =
        PyramidPass::new_with_tier(&gpu.device, warmed, OpticalQualityTier::IntegratedGpu);
    assert_eq!(pass.texture_format(), wgpu::TextureFormat::Rgba8Unorm);
    assert!(!pass.has_pyramid());
    assert!(!pass.needs_initial_clear());

    let req = [(0u32, [16.0, 16.0, 140.0, 64.0], 10.0, false)];
    pass.prepare(&gpu.device, &gpu.queue, (320, 240), &req);
    assert!(pass.has_pyramid());
    assert!(
        pass.needs_initial_clear(),
        "newly allocated pyramid must request an explicit initial clear"
    );
    let initial_size = pass.pyramid_size();

    let src_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test blur src"),
        size: wgpu::Extent3d {
            width: 320,
            height: 240,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OFFSCREEN_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let src_view = src_tex.create_view(&Default::default());
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("test pyramid initial clear"),
        });
    pass.encode_for(&gpu.device, &mut encoder, &src_view, 0);
    gpu.queue.submit([encoder.finish()]);
    assert!(
        !pass.needs_initial_clear(),
        "initial clear flag must clear after first encode_for"
    );

    // Slightly smaller request keeps exact allocation without recreating or re-arming initial clear.
    let smaller_req = [(0u32, [24.0, 20.0, 110.0, 56.0], 10.0, false)];
    pass.prepare(&gpu.device, &gpu.queue, (320, 240), &smaller_req);
    assert_eq!(pass.pyramid_size(), initial_size);
    assert!(!pass.needs_initial_clear());
}

fn make_lens_texture(gpu: &Gpu, w: u32, h: u32, rgba: [u8; 4]) -> wgpu::TextureView {
    let mut bytes = vec![0u8; (w * h * 4) as usize];
    for px in bytes.as_chunks_mut::<4>().0 {
        *px = rgba;
    }
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test quality lens source"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OFFSCREEN_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    tex.create_view(&Default::default())
}

#[test]
fn empty_zero_lens_texture_does_not_produce_opaque_black_slab_and_footprint_reuses_pyramid() {
    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let (w, h) = (320u32, 200u32);
    let zero_lens = make_lens_texture(&gpu, w, h, [0, 0, 0, 0]);

    let tinted_spec = LiquidGlassSpec {
        frost_radius: 10.0,
        lip_bezel: true,
        directional_specular_rim: true,
        physical: Some(PhysicalOpticalParams {
            frost_mix: 0.88,
            tint_alpha: 0.08,
            ..PhysicalOpticalParams::default()
        }),
        base_fills: [
            ([0.92, 0.94, 0.98, 0.72], FigmaBlendMode::Normal),
            ([0.0; 4], FigmaBlendMode::Normal),
            ([0.0; 4], FigmaBlendMode::Normal),
        ],
        ..LiquidGlassSpec::default()
    };

    let render_card = |pass: &mut OpticalPass, x: f32, width: f32| -> Vec<u8> {
        let mut rt = Runtime::new(
            (tinted_spec, x, width),
            |&(spec, cx, cw), _| {
                el().w_full().h_full().child(MacosOpticalElExt::liquid_glass(
                    el().absolute(cx, 50.0).size(cw, 80.0).radius(18.0),
                    spec,
                ))
            },
            (w as f32, h as f32),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        for instance in &mut rt.instances {
            if instance.effect_mark() == Some(MARK_LIQUID_GLASS) {
                instance.params[0] = 0.0;
            }
        }
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, w, h);
        renderer.set_fade_stops(rt.fade_stops());
        renderer.prepare(
            &gpu.device,
            &gpu.queue,
            &mut rt.text.atlas,
            &rt.instances,
            (w, h),
        );
        let sites = renderer.effect_sites();
        pass.prepare_sites(&gpu.device, &gpu.queue, &sites, (w, h));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test zero lens draw"),
            });
        if !pass.lens_blur_ready_for_test() {
            pass.encode_lens_pyramid_for_test(&gpu.device, &mut encoder);
        }
        renderer.draw_with_backdrop(&mut encoder, &target.view, [0.0; 4], &mut |phase, site| {
            pass.handle_phase(&gpu.device, phase, site);
        });
        target.copy(&mut encoder);
        renderer.submit(&gpu.queue, encoder);
        pass.end_frame();
        target.read(&gpu.device)
    };

    let cache = shared_cache_for_compositor(&gpu.device);
    let mut pass = OpticalPass::new_with_tier(&gpu.device, cache, OpticalQualityTier::IntegratedGpu);
    pass.set_lens_source_for_test(zero_lens);
    pass.set_lens_cache_footprint(Some([20.0, 30.0, 280.0, 120.0]));

    let rgba_frame1 = render_card(&mut pass, 60.0, 200.0);
    assert_eq!(
        pass.lens_pyramid_format_for_test(),
        Some(wgpu::TextureFormat::Rgba8Unorm)
    );
    assert!(pass.lens_blur_ready_for_test());
    let gen1 = pass.lens_pyramid_generation_for_test();

    // Frame 1 with all-zero lens texture must NOT produce an opaque black block!
    let center = px_at(&rgba_frame1, w, 160, 90);
    let bezel = px_at(&rgba_frame1, w, 65, 90);
    assert!(
        center[0] > 120 && center[1] > 120 && center[2] > 120,
        "tinted desktop glass over empty zero lens must fall back to bright tint instead of black, got center={center:?}"
    );
    assert!(
        bezel[0] > 100 && bezel[1] > 100 && bezel[2] > 100,
        "curved bezel over empty zero lens must not become opaque black, got bezel={bezel:?}"
    );

    // Frame 2: Dock magnifies inside the configured footprint -> 0 re-blur, 0 pyramid rebuild.
    let _rgba_frame2 = render_card(&mut pass, 40.0, 240.0);
    assert!(
        pass.lens_blur_ready_for_test(),
        "expanding within lens_cache_footprint must reuse cached blur without re-blurring"
    );
    assert_eq!(pass.lens_pyramid_generation_for_test(), gen1);
    assert_eq!(precompiled_misses(&gpu.device).unwrap_or(0), 0);
}

#[test]
fn igpu_low_cost_refraction_renders_clean_desktop_and_mist_glass_with_zero_dxbc_misses() {
    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let (w, h) = (320u32, 200u32);
    let warm_lens = make_lens_texture(&gpu, w, h, [235, 160, 70, 255]);

    for (tier, expected_fmt) in [
        (OpticalQualityTier::Full, wgpu::TextureFormat::Rgba16Float),
        (
            OpticalQualityTier::IntegratedGpu,
            wgpu::TextureFormat::Rgba8Unorm,
        ),
    ] {
        let cache = shared_cache_for_compositor(&gpu.device);
        let mut pass = OpticalPass::new_with_tier(&gpu.device, cache, tier);
        pass.set_lens_source_for_test(warm_lens.clone());

        let spec = LiquidGlassSpec {
            frost_radius: 10.0,
            lip_bezel: true,
            directional_specular_rim: true,
            physical: Some(PhysicalOpticalParams {
                frost_mix: 0.88,
                tint_alpha: 0.04,
                ..PhysicalOpticalParams::default()
            }),
            base_fills: [
                ([0.95, 0.96, 0.98, 0.35], FigmaBlendMode::Normal),
                ([0.0; 4], FigmaBlendMode::Normal),
                ([0.0; 4], FigmaBlendMode::Normal),
            ],
            ..LiquidGlassSpec::default()
        };

        let mut rt = Runtime::new(
            spec,
            |&spec, _| {
                el().w_full().h_full().child(MacosOpticalElExt::liquid_glass(
                    el().absolute(50.0, 40.0).size(220.0, 110.0).radius(20.0),
                    spec,
                ))
            },
            (w as f32, h as f32),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        for instance in &mut rt.instances {
            if instance.effect_mark() == Some(MARK_LIQUID_GLASS) {
                instance.params[0] = 0.0;
            }
        }
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, w, h);
        renderer.set_fade_stops(rt.fade_stops());
        renderer.prepare(
            &gpu.device,
            &gpu.queue,
            &mut rt.text.atlas,
            &rt.instances,
            (w, h),
        );
        let sites = renderer.effect_sites();
        pass.prepare_sites(&gpu.device, &gpu.queue, &sites, (w, h));
        assert_eq!(pass.lens_pyramid_format_for_test(), Some(expected_fmt));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test igpu tier draw"),
            });
        pass.encode_lens_pyramid_for_test(&gpu.device, &mut encoder);
        renderer.draw_with_backdrop(&mut encoder, &target.view, [0.0; 4], &mut |phase, site| {
            pass.handle_phase(&gpu.device, phase, site);
        });
        target.copy(&mut encoder);
        renderer.submit(&gpu.queue, encoder);
        pass.end_frame();

        let rgba = target.read(&gpu.device);
        let center = px_at(&rgba, w, 160, 95);
        let bezel = px_at(&rgba, w, 54, 95);
        assert!(
            center[0] > 180 && center[1] > 130 && center[3] >= 250,
            "tier={tier:?} center must remain warm opaque tinted glass, got {center:?}"
        );
        assert!(
            bezel[0] > 150 && bezel[1] > 110 && bezel[3] >= 230,
            "tier={tier:?} bezel must render smoothly without black artifacts, got {bezel:?}"
        );
    }
    assert_eq!(precompiled_misses(&gpu.device).unwrap_or(0), 0);
}

#[test]
fn igpu_low_cost_legacy_liquid_glass_sets_flag_and_renders_cleanly() {
    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let (w, h) = (240u32, 140u32);
    let legacy_spec = LiquidGlassSpec {
        frost_radius: 14.0,
        refraction: 0.85,
        depth: 22.0,
        dispersion: 0.15,
        light_intensity: 0.45,
        physical: None,
        ..LiquidGlassSpec::default()
    };

    for tier in [OpticalQualityTier::Full, OpticalQualityTier::IntegratedGpu] {
        let cache = shared_cache_for_compositor(&gpu.device);
        let mut pass = OpticalPass::new_with_tier(&gpu.device, cache, tier);
        let mut rt = Runtime::new(
            legacy_spec,
            |&spec, _| {
                el().w_full()
                    .h_full()
                    .fill(Color {
                        r: 0.20,
                        g: 0.60,
                        b: 0.90,
                        a: 1.0,
                    })
                    .child(MacosOpticalElExt::liquid_glass(
                        el().absolute(30.0, 24.0).size(180.0, 92.0).radius(18.0),
                        spec,
                    ))
            },
            (w as f32, h as f32),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, w, h);
        renderer.set_fade_stops(rt.fade_stops());
        renderer.prepare(
            &gpu.device,
            &gpu.queue,
            &mut rt.text.atlas,
            &rt.instances,
            (w, h),
        );
        let sites = renderer.effect_sites();
        pass.prepare_sites(&gpu.device, &gpu.queue, &sites, (w, h));
        let flags = pass.prepared_lg_flags_for_test();
        assert_eq!(flags.len(), 1);
        assert_eq!(
            (flags[0] & OPTICAL_FLAG_LOW_COST_IGPU) != 0,
            tier == OpticalQualityTier::IntegratedGpu,
            "legacy LiquidGlass must toggle OPTICAL_FLAG_LOW_COST_IGPU according to tier={tier:?}"
        );

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test legacy igpu draw"),
            });
        renderer.draw_with_backdrop(&mut encoder, &target.view, [0.0; 4], &mut |phase, site| {
            pass.handle_phase(&gpu.device, phase, site);
        });
        target.copy(&mut encoder);
        renderer.submit(&gpu.queue, encoder);
        pass.end_frame();

        let rgba = target.read(&gpu.device);
        let center = px_at(&rgba, w, 120, 70);
        let bezel = px_at(&rgba, w, 34, 70);
        assert!(
            center[2] > center[0] + 20 && center[3] >= 250,
            "tier={tier:?} legacy glass center must transmit blue backdrop, got {center:?}"
        );
        assert!(
            bezel[2] > 120 && bezel[3] >= 240,
            "tier={tier:?} legacy glass bezel must render cleanly, got {bezel:?}"
        );
    }
    assert_eq!(precompiled_misses(&gpu.device).unwrap_or(0), 0);
}

#[test]
fn igpu_low_cost_liquid_bridge_sets_flag_and_renders_glass_and_frosted_cleanly() {
    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let (w, h) = (320u32, 140u32);
    let rect_a = [40.0, 45.0, 110.0, 44.0];
    let rect_b = [158.0, 45.0, 110.0, 44.0];
    let k = smooth_k_for_gap_dip(8.0, false);

    for (label, spec) in [
        (
            "liquid_glass",
            LiquidBridgeSpec::liquid_glass(rect_a, 22.0, rect_b, 22.0, k, false, false),
        ),
        (
            "frosted_glass",
            LiquidBridgeSpec::frosted_glass(rect_a, 22.0, rect_b, 22.0, k, false, false),
        ),
    ] {
        for tier in [OpticalQualityTier::Full, OpticalQualityTier::IntegratedGpu] {
            let cache = shared_cache_for_compositor(&gpu.device);
            let mut pass = OpticalPass::new_with_tier(&gpu.device, cache, tier);
            let mut rt = Runtime::new(
                spec,
                |&spec, _| {
                    el().w_full()
                        .h_full()
                        .fill(Color {
                            r: 0.15,
                            g: 0.55,
                            b: 0.85,
                            a: 1.0,
                        })
                        .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
                },
                (w as f32, h as f32),
                Env::new(false, 1.0),
            );
            rt.frame(0.0);
            let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
            let target = Offscreen::new(&gpu.device, w, h);
            renderer.set_fade_stops(rt.fade_stops());
            renderer.prepare(
                &gpu.device,
                &gpu.queue,
                &mut rt.text.atlas,
                &rt.instances,
                (w, h),
            );
            let sites = renderer.effect_sites();
            pass.prepare_sites(&gpu.device, &gpu.queue, &sites, (w, h));
            let flags = pass.prepared_lb_flags_for_test();
            assert_eq!(flags.len(), 1);
            assert_eq!(
                (flags[0] & OPTICAL_FLAG_LOW_COST_IGPU) != 0,
                tier == OpticalQualityTier::IntegratedGpu,
                "{label} LiquidBridge must toggle OPTICAL_FLAG_LOW_COST_IGPU for tier={tier:?}"
            );

            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("test bridge igpu draw"),
                });
            renderer.draw_with_backdrop(
                &mut encoder,
                &target.view,
                [0.0; 4],
                &mut |phase, site| {
                    pass.handle_phase(&gpu.device, phase, site);
                },
            );
            target.copy(&mut encoder);
            renderer.submit(&gpu.queue, encoder);
            pass.end_frame();

            let rgba = target.read(&gpu.device);
            let pill_a = px_at(&rgba, w, 95, 67);
            let neck = px_at(&rgba, w, 154, 67);
            assert!(
                pill_a[2] > pill_a[0] + 8 && pill_a[3] >= 250,
                "{label} tier={tier:?} pill must transmit blue backdrop, got {pill_a:?}"
            );
            assert!(
                neck[3] >= 250,
                "{label} tier={tier:?} bridge neck must stay filled, got {neck:?}"
            );
        }
    }
    assert_eq!(precompiled_misses(&gpu.device).unwrap_or(0), 0);
}
