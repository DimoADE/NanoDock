use std::mem::size_of;

use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Color, Env, Runtime, el};

use crate::spec::{SlotFrameUniform, liquid_bridge_wgsl};
use crate::{
    LiquidBridgeSpec, LiquidBridgeUniform, MARK_LIQUID_BRIDGE, MacosOpticalElExt,
    eval_edge_notch_sdf, eval_liquid_bridge_sdf, is_optical_effect_mark, precompiled_misses,
    render_runtime_to_offscreen, smooth_k_for_gap_dip,
};

fn render_bridge_scene<S: 'static>(
    w: u32,
    h: u32,
    scale: f32,
    transparent: bool,
    state: S,
    view: fn(&S, &mut rune::Cx<S>) -> rune::El,
) -> Option<(Vec<u8>, Gpu)> {
    let gpu = Gpu::test_headless()?;
    let mut rt = Runtime::new(
        state,
        view,
        (w as f32 / scale, h as f32 / scale),
        Env::new(false, scale),
    );
    if transparent {
        rt.set_transparent(true);
    }
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, w, h);
    rt.frame(0.0);
    render_runtime_to_offscreen(&mut renderer, &gpu.device, &gpu.queue, &target, &mut rt);
    let rgba = target.read(&gpu.device);
    Some((rgba, gpu))
}

fn px_at(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn liquid_bridge_mark_and_wgsl_layout_match_rust() {
    assert_eq!(MARK_LIQUID_BRIDGE, 0xFF27_0007);
    assert!(is_optical_effect_mark(MARK_LIQUID_BRIDGE));
    assert!(!is_optical_effect_mark(MARK_LIQUID_BRIDGE + 1));
    assert_eq!(size_of::<LiquidBridgeUniform>(), 144);
    assert_eq!(size_of::<SlotFrameUniform>(), 112);

    #[cfg(not(target_arch = "wasm32"))]
    {
        use rune::wgpu::naga::{
            TypeInner,
            back::pipeline_constants::process_overrides,
            front::wgsl,
            proc::Layouter,
            valid::{Capabilities, ValidationFlags, Validator},
        };

        let src = liquid_bridge_wgsl();
        let module = wgsl::parse_str(src).unwrap_or_else(|e| {
            panic!("liquid_bridge.wgsl parse failed:\n{}", e.emit_to_string(src))
        });
        let info = Validator::new(ValidationFlags::all(), Capabilities::default())
            .validate(&module)
            .unwrap_or_else(|e| panic!("liquid_bridge.wgsl validation failed: {e}"));
        let mut layouter = Layouter::default();
        layouter.update(module.to_ctx()).expect("layout");

        for (name, expected_size) in [("LiquidBridgeUniform", 144usize), ("SlotFrameUniform", 112)]
        {
            let (h, ty) = module
                .types
                .iter()
                .find(|(_, t)| t.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("liquid_bridge.wgsl: missing struct {name}"));
            assert_eq!(layouter[h].size as usize, expected_size, "{name} size");
            if let TypeInner::Struct { span, .. } = &ty.inner {
                assert_eq!(*span as usize, expected_size, "{name} span");
            }
        }
        for ep in &module.entry_points {
            let _ = process_overrides(
                &module,
                &info,
                Some((ep.stage, &ep.name)),
                &Default::default(),
            )
            .unwrap_or_else(|e| panic!("liquid_bridge.wgsl ({}): {e}", ep.name));
        }
    }
}

#[test]
fn smooth_k_curve_and_cpu_sdf_invariants() {
    assert_eq!(smooth_k_for_gap_dip(0.0, true), 0.0);
    assert_eq!(smooth_k_for_gap_dip(20.0, true), 0.0);
    assert_eq!(smooth_k_for_gap_dip(64.0, false), 0.0);
    assert_eq!(smooth_k_for_gap_dip(90.0, false), 0.0);
    assert!((smooth_k_for_gap_dip(0.0, false) - 22.0).abs() < 1e-5);
    assert!((smooth_k_for_gap_dip(32.0, false) - 11.0).abs() < 1e-5);
    assert!(smooth_k_for_gap_dip(10.0, false) > smooth_k_for_gap_dip(32.0, false));

    let rect_a = [40.0, 45.0, 110.0, 44.0];
    let rect_b = [158.0, 45.0, 110.0, 44.0];
    let r = 22.0;

    // Exact k == 0 degeneration equals d_a.min(d_b) everywhere.
    for &(x, y) in &[(95.0, 67.0), (154.0, 67.0), (213.0, 67.0), (154.0, 30.0)] {
        let d_a = eval_liquid_bridge_sdf([x, y], rect_a, r, [0.0; 4], 0.0, 0.0);
        let d_b = eval_liquid_bridge_sdf([x, y], [0.0; 4], 0.0, rect_b, r, 0.0);
        let d_union = eval_liquid_bridge_sdf([x, y], rect_a, r, rect_b, r, 0.0);
        assert!(
            (d_union - d_a.min(d_b)).abs() < 1e-6,
            "k==0 must match exact min(d_a, d_b) at ({x}, {y})"
        );
    }

    // Interior negative, exterior positive, midpoint bridges when k > 2 * half_gap.
    assert!(eval_liquid_bridge_sdf([95.0, 67.0], rect_a, r, rect_b, r, 0.0) < -20.0);
    assert!(eval_liquid_bridge_sdf([213.0, 67.0], rect_a, r, rect_b, r, 0.0) < -20.0);
    assert!(eval_liquid_bridge_sdf([154.0, 67.0], rect_a, r, rect_b, r, 0.0) > 3.5);
    assert!(eval_liquid_bridge_sdf([154.0, 67.0], rect_a, r, rect_b, r, 22.0) < -1.0);
    assert!(eval_liquid_bridge_sdf([10.0, 10.0], rect_a, r, rect_b, r, 22.0) > 20.0);

    // Exact horizontal and vertical symmetry about the bridge midpoint (154, 67).
    for &(dx, dy) in &[(0.0, 5.0), (7.5, 11.0), (25.0, 18.0)] {
        let p_pos = eval_liquid_bridge_sdf([154.0 + dx, 67.0 + dy], rect_a, r, rect_b, r, 22.0);
        let p_neg_x = eval_liquid_bridge_sdf([154.0 - dx, 67.0 + dy], rect_a, r, rect_b, r, 22.0);
        let p_neg_y = eval_liquid_bridge_sdf([154.0 + dx, 67.0 - dy], rect_a, r, rect_b, r, 22.0);
        assert!((p_pos - p_neg_x).abs() < 1e-5, "horizontal symmetry");
        assert!((p_pos - p_neg_y).abs() < 1e-5, "vertical symmetry");
    }

    // Neck continuity along x from pill A center to pill B center when k = 22.
    let mut prev = eval_liquid_bridge_sdf([140.0, 67.0], rect_a, r, rect_b, r, 22.0);
    for step in 1..=28 {
        let x = 140.0 + step as f32;
        let cur = eval_liquid_bridge_sdf([x, 67.0], rect_a, r, rect_b, r, 22.0);
        assert!(cur < 0.0, "neck must stay interior at x={x}, got {cur}");
        assert!(
            (cur - prev).abs() <= 1.05,
            "neck SDF must remain 1-Lipschitz continuous at x={x}: {prev} -> {cur}"
        );
        prev = cur;
    }
}

#[test]
fn liquid_bridge_offscreen_modes_and_neck_connectivity_zero_dxbc_misses() {
    let rect_a = [40.0, 45.0, 110.0, 44.0];
    let rect_b = [158.0, 45.0, 110.0, 44.0];
    let k_bridge = smooth_k_for_gap_dip(8.0, false);
    assert!(k_bridge > 18.0);

    // 1. Liquid Glass Light vs Dark over a colorful backdrop.
    let light_spec = LiquidBridgeSpec::liquid_glass(rect_a, 22.0, rect_b, 22.0, k_bridge, false, false);
    let Some((light_rgba, gpu)) = render_bridge_scene(320, 140, 1.0, false, light_spec, |&spec, _| {
        el().w_full()
            .h_full()
            .fill(Color {
                r: 0.15,
                g: 0.55,
                b: 0.85,
                a: 1.0,
            })
            .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
    }) else {
        return;
    };
    assert_eq!(precompiled_misses(&gpu.device).unwrap_or(0), 0);

    let dark_spec = LiquidBridgeSpec::liquid_glass(rect_a, 22.0, rect_b, 22.0, k_bridge, true, false);
    let (dark_rgba, gpu_dark) = render_bridge_scene(320, 140, 1.0, false, dark_spec, |&spec, _| {
        el().w_full()
            .h_full()
            .fill(Color {
                r: 0.15,
                g: 0.55,
                b: 0.85,
                a: 1.0,
            })
            .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
    })
    .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_dark.device).unwrap_or(0), 0);

    let light_center = px_at(&light_rgba, 320, 95, 67);
    let dark_center = px_at(&dark_rgba, 320, 95, 67);
    let light_luma = u16::from(light_center[0]) + u16::from(light_center[1]) + u16::from(light_center[2]);
    let dark_luma = u16::from(dark_center[0]) + u16::from(dark_center[1]) + u16::from(dark_center[2]);
    assert!(
        light_luma > dark_luma + 120,
        "light glass ({light_center:?}) must be brighter than dark glass ({dark_center:?})"
    );
    assert!(
        light_center[2] > light_center[0] + 15,
        "light glass must transmit/refract blue backdrop, got {light_center:?}"
    );

    // 2. Obsidian OLED over bright white backdrop: deep ink interior + luminous top specular rim.
    let obsidian_spec = LiquidBridgeSpec::obsidian(rect_a, 22.0, rect_b, 22.0, k_bridge, false);
    let (obs_rgba, gpu_obs) = render_bridge_scene(320, 140, 1.0, false, obsidian_spec, |&spec, _| {
        el().w_full()
            .h_full()
            .fill(Color::WHITE)
            .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
    })
    .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_obs.device).unwrap_or(0), 0);

    let obs_center = px_at(&obs_rgba, 320, 95, 67);
    let obs_rim = px_at(&obs_rgba, 320, 95, 45);
    assert!(
        obs_center[0] < 30 && obs_center[1] < 30 && obs_center[2] < 35,
        "obsidian interior must stay deep OLED ink black over white, got {obs_center:?}"
    );
    assert!(
        obs_rim[0] > obs_center[0] + 40,
        "obsidian top rim ({obs_rim:?}) must show crisp specular lift over interior ({obs_center:?})"
    );

    // 3. Reduce Transparency: solid matte fill ignores vivid green backdrop completely.
    let rt_spec = LiquidBridgeSpec::liquid_glass(rect_a, 22.0, rect_b, 22.0, k_bridge, false, true);
    let (rt_rgba, gpu_rt) = render_bridge_scene(320, 140, 1.0, false, rt_spec, |&spec, _| {
        el().w_full()
            .h_full()
            .fill(Color {
                r: 0.0,
                g: 0.95,
                b: 0.05,
                a: 1.0,
            })
            .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
    })
    .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_rt.device).unwrap_or(0), 0);

    let rt_center = px_at(&rt_rgba, 320, 95, 67);
    assert!(
        rt_center[0] > 230 && rt_center[1] > 230 && rt_center[2] > 235,
        "reduce-transparency matte fill must stay neutral light matte over green backdrop, got {rt_center:?}"
    );

    // 4. k == 0 (two separate pills) vs k > 0 (bridged neck strictly filled) on transparent target.
    let sep_spec = LiquidBridgeSpec::obsidian(rect_a, 22.0, rect_b, 22.0, 0.0, true);
    let (sep_rgba, gpu_sep) = render_bridge_scene(320, 140, 1.0, true, sep_spec, |&spec, _| {
        el().w_full()
            .h_full()
            .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
    })
    .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_sep.device).unwrap_or(0), 0);

    let joined_spec = LiquidBridgeSpec::obsidian(rect_a, 22.0, rect_b, 22.0, k_bridge, true);
    let (joined_rgba, gpu_joined) =
        render_bridge_scene(320, 140, 1.0, true, joined_spec, |&spec, _| {
            el().w_full()
                .h_full()
                .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
        })
        .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_joined.device).unwrap_or(0), 0);

    let sep_pill_a = px_at(&sep_rgba, 320, 95, 67);
    let sep_pill_b = px_at(&sep_rgba, 320, 213, 67);
    let sep_mid = px_at(&sep_rgba, 320, 154, 67);
    let joined_mid = px_at(&joined_rgba, 320, 154, 67);
    assert!(sep_pill_a[3] >= 240 && sep_pill_b[3] >= 240);
    assert!(
        sep_mid[3] < 120,
        "k==0 midpoint must remain unfilled between separated pills, got {sep_mid:?}"
    );
    assert!(
        joined_mid[3] >= 240,
        "k>0 bridge neck midpoint must be strictly filled, got {joined_mid:?}"
    );
}

#[test]
fn edge_notch_sdf_matches_concave_ears_and_flush_edge_on_all_four_edges() {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let base = LiquidBridgeSpec::obsidian([60.0, 20.0, 180.0, 40.0], 16.0, [0.0; 4], 0.0, 0.0, false);
    assert_eq!(base.notch_edge, 0);
    assert_eq!(base.bleed_pt(), 16.0);
    assert_eq!(base.with_notch_edge(99).notch_edge, 0);

    let top = base.with_notch_edge(1);
    assert_eq!(top.notch_edge, 1);
    assert_eq!(top.bleed_pt(), 22.0);
    assert_ne!(base, top);

    let mut h_base = DefaultHasher::new();
    base.hash(&mut h_base);
    let mut h_top = DefaultHasher::new();
    top.hash(&mut h_top);
    assert_ne!(h_base.finish(), h_top.finish());

    let u = top.to_uniform(
        [0.0, 0.0, 300.0, 100.0],
        1.0,
        1.0,
        [0.0; 4],
        (300, 100),
        true,
        false,
        false,
    );
    let encoded_flags = (u.viewport_flags[3] + 0.5) as u32;
    assert_eq!((encoded_flags >> 5) & 7, 1);

    let to_world = |rect: [f32; 4], edge: u8, lx: f32, ly: f32| -> [f32; 2] {
        let cx = rect[0] + rect[2] * 0.5;
        let cy = rect[1] + rect[3] * 0.5;
        match edge {
            1 => [cx + lx, cy + ly],
            2 => [cx + lx, cy - ly],
            3 => [cx + ly, cy + lx],
            4 => [cx - ly, cy + lx],
            _ => unreachable!(),
        }
    };

    for edge in 1u8..=4 {
        let rect = if edge <= 2 {
            [60.0, 40.0, 180.0, 40.0]
        } else {
            [60.0, 40.0, 40.0, 180.0]
        };
        let (hx, hy) = (90.0f32, 20.0f32);
        let r_out = 16.0f32;
        let r_ear = (r_out * 0.65).clamp(8.0, 14.0).min(hy * 0.65);

        let p_center = to_world(rect, edge, 0.0, 0.0);
        let d_center = eval_edge_notch_sdf(p_center, rect, r_out, 1.0, edge);
        assert!(
            d_center < -15.0,
            "edge={edge}: body interior must be negative, got {d_center}"
        );

        // Concave ear fillets on both sides of the attached edge must be strictly interior.
        for sign in [-1.0f32, 1.0] {
            let p_ear = to_world(rect, edge, sign * (hx + 0.18 * r_ear), -hy + 0.12 * r_ear);
            let d_ear = eval_edge_notch_sdf(p_ear, rect, r_out, 1.0, edge);
            assert!(
                d_ear < -0.5,
                "edge={edge} sign={sign}: concave ear fillet must be interior, got {d_ear}"
            );

            // Cutout circle region beside the ear must be strictly exterior.
            let p_cut = to_world(rect, edge, sign * (hx + 0.65 * r_ear), -hy + 0.65 * r_ear);
            let d_cut = eval_edge_notch_sdf(p_cut, rect, r_out, 1.0, edge);
            assert!(
                d_cut > 1.0,
                "edge={edge} sign={sign}: cutout arc exterior must be positive, got {d_cut}"
            );

            // Outer rounded corner outside radius must be strictly exterior.
            let p_corner = to_world(rect, edge, sign * hx, hy);
            let d_corner = eval_edge_notch_sdf(p_corner, rect, r_out, 1.0, edge);
            assert!(
                d_corner > 1.0,
                "edge={edge} sign={sign}: outer rounded corner must be exterior, got {d_corner}"
            );
        }

        // Points past the flush attached edge must be strictly exterior.
        let p_above = to_world(rect, edge, 0.0, -hy - 2.0);
        let d_above = eval_edge_notch_sdf(p_above, rect, r_out, 1.0, edge);
        assert!(
            d_above > 1.5,
            "edge={edge}: past attached edge must be exterior, got {d_above}"
        );

        // Reflection symmetry across the notch axis.
        let d_pos = eval_edge_notch_sdf(
            to_world(rect, edge, hx + 0.25 * r_ear, -hy + 0.25 * r_ear),
            rect,
            r_out,
            1.0,
            edge,
        );
        let d_neg = eval_edge_notch_sdf(
            to_world(rect, edge, -(hx + 0.25 * r_ear), -hy + 0.25 * r_ear),
            rect,
            r_out,
            1.0,
            edge,
        );
        assert!(
            (d_pos - d_neg).abs() < 1e-5,
            "edge={edge}: ear SDF must be symmetric ({d_pos} vs {d_neg})"
        );
    }
}

#[test]
fn edge_notch_renders_obsidian_and_liquid_glass_with_zero_dxbc_misses() {
    let rect_a = [60.0, 20.0, 180.0, 40.0];
    let obs_spec = LiquidBridgeSpec::obsidian(rect_a, 16.0, [0.0; 4], 0.0, 0.0, false)
        .with_notch_edge(1);
    let Some((obs_rgba, gpu_obs)) =
        render_bridge_scene(300, 100, 1.0, true, obs_spec, |&spec, _| {
            el().w_full()
                .h_full()
                .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
        })
    else {
        return;
    };
    assert_eq!(precompiled_misses(&gpu_obs.device).unwrap_or(0), 0);

    let body = px_at(&obs_rgba, 300, 150, 40);
    let left_ear = px_at(&obs_rgba, 300, 58, 21);
    let right_ear = px_at(&obs_rgba, 300, 241, 21);
    let left_cutout = px_at(&obs_rgba, 300, 52, 28);
    let right_cutout = px_at(&obs_rgba, 300, 247, 28);
    let above_edge = px_at(&obs_rgba, 300, 150, 16);

    assert!(
        body[3] >= 240 && body[0] < 30 && body[1] < 30 && body[2] < 35,
        "obsidian notch interior must be deep ink filled, got {body:?}"
    );
    assert!(
        left_ear[3] >= 230 && right_ear[3] >= 230,
        "obsidian concave ears must be filled: left={left_ear:?}, right={right_ear:?}"
    );
    assert!(
        left_cutout[3] < 80 && right_cutout[3] < 80,
        "obsidian cutout arc exterior must remain transparent: left={left_cutout:?}, right={right_cutout:?}"
    );
    assert_eq!(
        above_edge[3], 0,
        "above flush top edge must have zero fill and zero shadow leak, got {above_edge:?}"
    );

    // Liquid Glass mode (light) on transparent target: ears filled, cutout transparent, zero misses.
    let glass_spec =
        LiquidBridgeSpec::liquid_glass(rect_a, 16.0, [0.0; 4], 0.0, 0.0, false, false)
            .with_notch_edge(1);
    let (glass_rgba, gpu_glass) =
        render_bridge_scene(300, 100, 1.0, true, glass_spec, |&spec, _| {
            el().w_full()
                .h_full()
                .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
        })
        .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_glass.device).unwrap_or(0), 0);

    let g_body = px_at(&glass_rgba, 300, 150, 40);
    let g_left_ear = px_at(&glass_rgba, 300, 58, 21);
    let g_right_ear = px_at(&glass_rgba, 300, 241, 21);
    let g_left_cutout = px_at(&glass_rgba, 300, 52, 28);
    let g_above_edge = px_at(&glass_rgba, 300, 150, 16);

    assert!(
        g_body[3] >= 90 && g_left_ear[3] >= 90 && g_right_ear[3] >= 90,
        "liquid glass notch body and concave ears must be filled: body={g_body:?}, left={g_left_ear:?}, right={g_right_ear:?}"
    );
    assert!(
        g_left_cutout[3] < 40,
        "liquid glass cutout arc exterior must stay transparent, got {g_left_cutout:?}"
    );
    assert_eq!(
        g_above_edge[3], 0,
        "liquid glass must not leak shadow past flush attached edge, got {g_above_edge:?}"
    );
}

#[test]
fn frosted_glass_and_classic_spec_parameters_and_frost_radius() {
    let rect_a = [40.0, 45.0, 110.0, 44.0];
    let rect_b = [158.0, 45.0, 110.0, 44.0];

    let lg = LiquidBridgeSpec::liquid_glass(rect_a, 22.0, rect_b, 22.0, 18.0, false, false);
    assert_eq!(lg.frost_radius_pt(), 12.0);
    assert!(lg.needs_backdrop() && lg.needs_pyramid());
    let lg_custom = lg.with_frost_radius_pt(9.6);
    assert!((lg_custom.frost_radius_pt() - 9.6).abs() < 1e-5);
    assert_ne!(lg_custom, lg);
    assert_eq!(lg_custom.with_frost_radius_pt(0.0).frost_radius_pt(), 12.0);
    assert_eq!(lg_custom.with_frost_radius_pt(f32::NAN).frost_radius_pt(), 12.0);
    let lg_rt_custom =
        LiquidBridgeSpec::liquid_glass(rect_a, 22.0, rect_b, 22.0, 18.0, false, true)
            .with_frost_radius_pt(9.6);
    assert_eq!(lg_rt_custom.frost_radius_pt(), 0.0);
    let lg_dock_tinted = lg_custom.with_dock_glass_optics(true);
    let lg_dock_clear = lg_custom.with_dock_glass_optics(false);
    assert!(lg_dock_tinted.dock_optics && lg_dock_tinted.dock_tinted);
    assert!(lg_dock_clear.dock_optics && !lg_dock_clear.dock_tinted);
    assert_ne!(lg_dock_tinted, lg_dock_clear);

    let fg_light = LiquidBridgeSpec::frosted_glass(rect_a, 22.0, rect_b, 22.0, 18.0, false, false);
    let fg_dark = LiquidBridgeSpec::frosted_glass(rect_a, 22.0, rect_b, 22.0, 18.0, true, false);
    let fg_rt = LiquidBridgeSpec::frosted_glass(rect_a, 22.0, rect_b, 22.0, 18.0, false, true);
    assert_eq!(fg_light.refract_strength, 0.0);
    assert_eq!(fg_light.blur_mix, 1.0);
    assert_eq!(fg_light.rim_intensity, 0.62);
    assert!(!fg_light.obsidian_mode && fg_light.needs_backdrop() && fg_light.needs_pyramid());
    assert_eq!(fg_light.frost_radius_pt(), 24.0);
    assert_eq!(fg_dark.frost_radius_pt(), 24.0);
    assert_eq!(fg_rt.blur_mix, 0.0);
    assert!(!fg_rt.needs_backdrop() && !fg_rt.needs_pyramid());
    assert_eq!(fg_rt.frost_radius_pt(), 0.0);

    let cl_light = LiquidBridgeSpec::classic(rect_a, 22.0, rect_b, 22.0, 18.0, false, false);
    let cl_dark = LiquidBridgeSpec::classic(rect_a, 22.0, rect_b, 22.0, 18.0, true, false);
    let obs = LiquidBridgeSpec::obsidian(rect_a, 22.0, rect_b, 22.0, 18.0, false);
    let obs_rt = LiquidBridgeSpec::obsidian(rect_a, 22.0, rect_b, 22.0, 18.0, true);
    assert_eq!(cl_dark, obs);
    assert_eq!(
        LiquidBridgeSpec::classic(rect_a, 22.0, rect_b, 22.0, 18.0, true, true),
        obs_rt
    );
    assert!(cl_light.obsidian_mode && !cl_light.dark_mode);
    assert!(!cl_light.needs_backdrop() && !cl_light.needs_pyramid());
    assert_eq!(cl_light.frost_radius_pt(), 0.0);
    assert!(cl_light.fill_rgba[0] > 0.95 && cl_dark.fill_rgba[0] < 0.05);
}

#[test]
fn frosted_glass_and_classic_render_light_and_dark_with_zero_dxbc_misses() {
    let rect_a = [40.0, 45.0, 110.0, 44.0];
    let rect_b = [158.0, 45.0, 110.0, 44.0];
    let k = smooth_k_for_gap_dip(8.0, false);

    let fg_light = LiquidBridgeSpec::frosted_glass(rect_a, 22.0, rect_b, 22.0, k, false, false);
    let Some((fg_light_rgba, gpu_fgl)) =
        render_bridge_scene(320, 140, 1.0, false, fg_light, |&spec, _| {
            el().w_full()
                .h_full()
                .fill(Color { r: 0.15, g: 0.55, b: 0.85, a: 1.0 })
                .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
        })
    else {
        return;
    };
    assert_eq!(precompiled_misses(&gpu_fgl.device).unwrap_or(0), 0);

    let fg_dark = LiquidBridgeSpec::frosted_glass(rect_a, 22.0, rect_b, 22.0, k, true, false);
    let (fg_dark_rgba, gpu_fgd) =
        render_bridge_scene(320, 140, 1.0, false, fg_dark, |&spec, _| {
            el().w_full()
                .h_full()
                .fill(Color { r: 0.15, g: 0.55, b: 0.85, a: 1.0 })
                .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
        })
        .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_fgd.device).unwrap_or(0), 0);

    let fgl_c = px_at(&fg_light_rgba, 320, 95, 67);
    let fgd_c = px_at(&fg_dark_rgba, 320, 95, 67);
    let fgl_luma = u16::from(fgl_c[0]) + u16::from(fgl_c[1]) + u16::from(fgl_c[2]);
    let fgd_luma = u16::from(fgd_c[0]) + u16::from(fgd_c[1]) + u16::from(fgd_c[2]);
    assert!(
        fgl_luma > fgd_luma + 250,
        "frosted light ({fgl_c:?}) must be brighter than frosted dark ({fgd_c:?})"
    );
    assert!(
        fgl_c[2] > fgl_c[0] + 10 && fgd_c[2] > fgd_c[0] + 10,
        "frosted glass must transmit blurred blue backdrop: light={fgl_c:?}, dark={fgd_c:?}"
    );

    let cl_light = LiquidBridgeSpec::classic(rect_a, 22.0, rect_b, 22.0, k, false, false);
    let (cl_light_rgba, gpu_cll) =
        render_bridge_scene(320, 140, 1.0, false, cl_light, |&spec, _| {
            el().w_full()
                .h_full()
                .fill(Color { r: 0.05, g: 0.85, b: 0.15, a: 1.0 })
                .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
        })
        .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_cll.device).unwrap_or(0), 0);

    let cl_dark = LiquidBridgeSpec::classic(rect_a, 22.0, rect_b, 22.0, k, true, false);
    let (cl_dark_rgba, gpu_cld) =
        render_bridge_scene(320, 140, 1.0, false, cl_dark, |&spec, _| {
            el().w_full()
                .h_full()
                .fill(Color::WHITE)
                .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), spec))
        })
        .expect("headless GPU available");
    assert_eq!(precompiled_misses(&gpu_cld.device).unwrap_or(0), 0);

    let cll_c = px_at(&cl_light_rgba, 320, 95, 67);
    let cld_c = px_at(&cl_dark_rgba, 320, 95, 67);
    assert!(
        cll_c[0] > 235 && cll_c[1] > 235 && cll_c[2] > 240,
        "classic light porcelain must stay crisp opaque white over green backdrop, got {cll_c:?}"
    );
    assert!(
        cld_c[0] < 30 && cld_c[1] < 30 && cld_c[2] < 35,
        "classic dark obsidian must stay deep OLED ink over white backdrop, got {cld_c:?}"
    );
}

#[test]
fn edge_notch_sdf_is_monotonic_outside_concave_ear_center_without_bridge_holes() {
    let rect = [60.0, 0.0, 180.0, 40.0];
    let corner_r = 16.0;
    let r_ear = (corner_r * 0.65_f32).clamp(8.0, 14.0).min(20.0 * 0.65);
    let ear_center = [rect[0] + rect[2] + r_ear, rect[1] + r_ear];

    let d_at_c = eval_edge_notch_sdf(ear_center, rect, corner_r, 1.0, 1);
    assert!(
        (d_at_c - r_ear).abs() < 1e-4,
        "distance at concave ear center C must equal r_ear ({r_ear}), got {d_at_c}"
    );

    // Moving strictly outward from C along +X or (+X, +Y) must never dip below r_ear
    // (previously CSG max(d_flange, d_cutout) dropped to r_ear/2 and punched circular holes).
    let mut prev_x = d_at_c;
    for step in 1..=20 {
        let t = step as f32;
        let dx = eval_edge_notch_sdf([ear_center[0] + t, ear_center[1]], rect, corner_r, 1.0, 1);
        let dxy = eval_edge_notch_sdf(
            [ear_center[0] + t, ear_center[1] + t],
            rect,
            corner_r,
            1.0,
            1,
        );
        assert!(
            dx >= prev_x - 1e-4,
            "SDF must be non-decreasing moving right from C at t={t}: {prev_x} -> {dx}"
        );
        assert!(
            dxy >= d_at_c - 1e-4,
            "SDF must never dip below r_ear moving diagonally outward from C at t={t}: {dxy}"
        );
        prev_x = dx;
    }

    // Offscreen GPU check: EdgeNotch bridged to a nearby detached pill below-right must not
    // punch a bright circular hole at the concave ear center C.
    let rect_b = [215.0, 28.0, 160.0, 74.0];
    let spec = LiquidBridgeSpec::obsidian(rect, corner_r, rect_b, 20.0, 56.0, false)
        .with_notch_edge(1);
    let Some((rgba, gpu)) = render_bridge_scene(420, 130, 1.0, false, spec, |&s, _| {
        el().w_full()
            .h_full()
            .fill(Color::WHITE)
            .child(MacosOpticalElExt::liquid_bridge(el().w_full().h_full(), s))
    }) else {
        return;
    };
    assert_eq!(precompiled_misses(&gpu.device).unwrap_or(0), 0);

    // Check horizontally across the concave ear center C: if pixels on both sides of C are dark
    // filled bridge liquid, C itself must not be a bright isolated hole.
    let cx = ear_center[0].round() as u32;
    let cy = ear_center[1].round() as u32;
    let at_c = px_at(&rgba, 420, cx, cy);
    let outer_ring = px_at(&rgba, 420, cx + 6, cy);
    let luma = |p: [u8; 4]| u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]);
    assert!(
        luma(at_c) <= luma(outer_ring) + 10,
        "concave ear center ({at_c:?}) must not be brighter than outer pixel ({outer_ring:?})"
    );
}
