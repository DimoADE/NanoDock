use std::mem::size_of;

use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Color, Env, Runtime, el};

use crate::spec::{SlotFrameUniform, liquid_bridge_wgsl};
use crate::{
    LiquidBridgeSpec, LiquidBridgeUniform, MARK_LIQUID_BRIDGE, MacosOpticalElExt,
    eval_liquid_bridge_sdf, is_optical_effect_mark, precompiled_misses,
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
