use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime, el};

use crate::compositor::{
    OpticalPass, resolve_lens_frame_subrect, shared_cache_for_compositor,
    shift_desktop_lens_uniforms,
};
use crate::pyramid::plan_region_for_rect_in_bounds;
use crate::spec::SlotFrameUniform;
use crate::{
    FigmaBlendMode, LensSubrectPx, LiquidGlassSpec, MARK_LIQUID_GLASS, MacosOpticalElExt,
    PhysicalOpticalParams, hwnd_lens_subrect_px, precompiled_misses, set_hwnd_lens_subrect_px,
};

fn px_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn lens_subrect_resolution_and_coordinate_shift_preserve_screen_and_uv_mapping() {
    // 1. Sub-rect matching & stale-frame rejection.
    let reg = LensSubrectPx {
        origin_px: [3200, 64],
        size_px: [640, 720],
    };
    assert_eq!(
        resolve_lens_frame_subrect([640, 720], (3840, 2160), Some(reg)),
        Some(reg)
    );
    // Full-screen frame falls back to [0, 0] even if a sub-rect was registered.
    assert_eq!(
        resolve_lens_frame_subrect([3840, 2160], (3840, 2160), Some(reg)),
        Some(LensSubrectPx {
            origin_px: [0, 0],
            size_px: [3840, 2160],
        })
    );
    // Stale mismatched size is rejected.
    assert_eq!(
        resolve_lens_frame_subrect([500, 500], (3840, 2160), Some(reg)),
        None
    );

    // 2. HWND registry set / lookup / clear round-trip.
    let fake_hwnd = 0x7777_1234isize;
    set_hwnd_lens_subrect_px(fake_hwnd, Some(reg));
    assert_eq!(hwnd_lens_subrect_px(fake_hwnd), Some(reg));
    set_hwnd_lens_subrect_px(fake_hwnd, None);
    assert_eq!(hwnd_lens_subrect_px(fake_hwnd), None);

    // 3. Coordinate-frame shift invariants (vertex local pos, clip distance, pyramid UV, lens UV).
    let mut slot_u = SlotFrameUniform {
        projection: [0.0, 0.0, 3840.0, 2160.0],
        rect: [3300.0, 140.0, 400.0, 500.0],
        radii: [24.0; 4],
        clip: [3250.0, 100.0, 3800.0, 700.0],
        fade: [0; 4],
        param0: [1.0, 0.0, 0.0, 0.0],
        data: [0.0; 4],
    };
    let pyr_place = [3264.0, 96.0, 512.0, 640.0];
    let orig_rect = slot_u.rect;
    let (shifted_rect, shifted_pyr, eff_vp) = shift_desktop_lens_uniforms(
        &mut slot_u,
        orig_rect,
        pyr_place,
        reg.origin_px,
        reg.size_px,
        (3840, 2160),
    );
    assert_eq!(eff_vp, (640, 720));
    // Vertex shader computes `local = p - projection.xy`: must stay identical to screen `(3300, 140)`.
    assert_eq!(shifted_rect[0] - slot_u.projection[0], 3300.0);
    assert_eq!(shifted_rect[1] - slot_u.projection[1], 140.0);
    // Fragment shader computes `p = in.pos.xy + projection.xy = p_win - origin`.
    let p_win = [3500.0f32, 390.0f32];
    let p_frag = [p_win[0] + slot_u.projection[0], p_win[1] + slot_u.projection[1]];
    assert_eq!(p_frag, [300.0, 326.0]);
    // Direct lens UV `p_frag / eff_vp` equals `(p_win - origin) / subrect_size`.
    let lens_uv = [p_frag[0] / eff_vp.0 as f32, p_frag[1] / eff_vp.1 as f32];
    assert!((lens_uv[0] - (3500.0 - 3200.0) / 640.0).abs() < 1e-6);
    assert!((lens_uv[1] - (390.0 - 64.0) / 720.0).abs() < 1e-6);
    // Pyramid UV `(p_frag - shifted_pyr.xy) / shifted_pyr.zw` matches unshifted `(p_win - pyr.xy) / pyr.zw`.
    let pyr_uv_shifted = [
        (p_frag[0] - shifted_pyr[0]) / shifted_pyr[2],
        (p_frag[1] - shifted_pyr[1]) / shifted_pyr[3],
    ];
    let pyr_uv_orig = [
        (p_win[0] - pyr_place[0]) / pyr_place[2],
        (p_win[1] - pyr_place[1]) / pyr_place[3],
    ];
    assert!((pyr_uv_shifted[0] - pyr_uv_orig[0]).abs() < 1e-6);
    assert!((pyr_uv_shifted[1] - pyr_uv_orig[1]).abs() < 1e-6);

    // 4. Pyramid region planning inside cropped sub-rect bounds clamps tightly to sub-rect.
    let plan = plan_region_for_rect_in_bounds(
        [3300.0, 140.0, 400.0, 500.0],
        11.0,
        [3200.0, 64.0, 3840.0, 784.0],
    )
    .expect("in-bounds desktop lens must produce a pyramid plan");
    assert!(plan.region[0] >= 3200.0 && plan.region[1] >= 64.0);
    assert!(plan.region[2] <= 3840.0 && plan.region[3] <= 784.0);
    assert!(plan.size[0] <= 384 && plan.size[1] <= 448);
}

#[test]
fn cropped_subrect_lens_source_renders_identical_color_with_zero_dxbc_misses() {
    use rune::wgpu;

    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let (w, h) = (320u32, 240u32);
    let origin = [140i32, 60i32];
    let sub_size = [160u32, 140u32];

    let mut sub_bytes = vec![0u8; (sub_size[0] * sub_size[1] * 4) as usize];
    for px in sub_bytes.as_chunks_mut::<4>().0 {
        *px = [240, 140, 40, 255];
    }
    let lens_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test cropped lens source"),
        size: wgpu::Extent3d {
            width: sub_size[0],
            height: sub_size[1],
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
            texture: &lens_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &sub_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(sub_size[0] * 4),
            rows_per_image: Some(sub_size[1]),
        },
        wgpu::Extent3d {
            width: sub_size[0],
            height: sub_size[1],
            depth_or_array_layers: 1,
        },
    );
    let lens_view = lens_tex.create_view(&Default::default());

    let card_spec = LiquidGlassSpec {
        frost_radius: 10.0,
        lip_bezel: true,
        physical: Some(PhysicalOpticalParams::default()),
        base_fills: [
            ([0.0, 0.0, 0.0, 0.0], FigmaBlendMode::Normal),
            ([0.0; 4], FigmaBlendMode::Normal),
            ([0.0; 4], FigmaBlendMode::Normal),
        ],
        ..LiquidGlassSpec::default()
    };

    let mut rt = Runtime::new(
        card_spec,
        |&spec, _| {
            el().w_full().h_full().child(MacosOpticalElExt::liquid_glass(
                el().absolute(170.0, 85.0).size(100.0, 90.0).radius(16.0),
                spec,
            ))
        },
        (w as f32, h as f32),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    for instance in &mut rt.instances {
        if instance.effect_mark() == Some(MARK_LIQUID_GLASS) {
            instance.params[0] = 0.0;
        }
    }

    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, w, h);
    let cache = shared_cache_for_compositor(&gpu.device);
    let mut pass = OpticalPass::new(&gpu.device, cache);
    pass.set_lens_source_subrect_for_test(lens_view, origin, sub_size);

    renderer.set_fade_stops(rt.fade_stops());
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (w, h));
    let sites = renderer.effect_sites();
    assert_eq!(sites.len(), 1);
    pass.prepare_sites(&gpu.device, &gpu.queue, &sites, (w, h));

    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("test cropped lens draw"),
        });
    pass.encode_lens_pyramid_for_test(&gpu.device, &mut encoder);
    renderer.draw_with_backdrop(&mut encoder, &target.view, [0.0; 4], &mut |phase, site| {
        pass.handle_phase(&gpu.device, phase, site);
    });
    target.copy(&mut encoder);
    renderer.submit(&gpu.queue, encoder);
    pass.end_frame();

    assert_eq!(precompiled_misses(&gpu.device).unwrap_or(0), 0);
    let rgba = target.read(&gpu.device);
    let center = px_at(&rgba, w, 220, 130);
    assert!(
        center[0] > 150
            && center[1] > 85
            && center[2] < 80
            && center[0] > center[1]
            && center[1] > center[2] * 2
            && center[3] >= 150,
        "cropped sub-rect desktop lens center must sample warm orange translucent glass, got {center:?}"
    );
    let outside = px_at(&rgba, w, 20, 20);
    assert_eq!(outside[3], 0, "pixels outside cropped card must remain transparent");
}
