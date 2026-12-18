use macos_kit::MacIcon;
use rune::{Color, Cx, El, Env, Runtime, col};

use crate::colors::monitor_palette;

use super::*;

#[test]
fn geometry_primitives_handle_normal_and_degenerate_inputs() {
    // Catmull-Rom: < 3 points returns input unchanged; >= 3 points clamps Y cleanly.
    let short = [[0.0, 10.0], [10.0, 20.0]];
    assert_eq!(catmull_rom_subdivide(&short, 0.0, 100.0), short);

    let spike = [[0.0, 5.0], [5.0, 50.0], [10.0, 5.0], [15.0, 50.0]];
    let smooth = catmull_rom_subdivide(&spike, 4.0, 52.0);
    assert!(smooth.len() > spike.len());
    assert!(smooth.iter().all(|p| p[1] >= 4.0 && p[1] <= 52.0));

    // Arc & fill points guard NaN / negative radii.
    let arc_full = circle_arc_points(20.0, 20.0, 10.0, 1.0, 64);
    assert!(arc_full.len() >= 65);
    let arc_nan = circle_arc_points(20.0, 20.0, f32::NAN, f32::NAN, 64);
    assert!(arc_nan.iter().all(|p| p[0].is_finite() && p[1].is_finite()));

    let fill_pts = circle_fill_points(10.0, 10.0, 8.0, 32);
    assert_eq!(fill_pts.len(), 32);
    let fill_min = circle_fill_points(10.0, 10.0, -5.0, 2);
    assert_eq!(fill_min.len(), 8);

    // Alpha scaling clamps safely.
    let c = Color::WHITE.alpha(0.5);
    assert!((scale_alpha(c, 0.5).a - 0.25).abs() < 1e-4);
    assert_eq!(scale_alpha(c, f32::NAN).a, 0.0);
    assert_eq!(scale_alpha(c, 10.0).a, 1.0);

    // Series normalization handles empty, NaN, flat zero, and fixed range.
    assert!(normalize_series(&[], None, 1.0).is_empty());
    assert!(normalize_series(&[f32::NAN, f32::INFINITY], None, 1.0).is_empty());
    assert_eq!(normalize_series(&[0.0, 0.0, 0.0], None, 4.0), vec![0.0, 0.0, 0.0]);
    let fixed = normalize_series(&[0.0, 50.0, 100.0, 150.0], Some((0.0, 100.0)), 1.0);
    assert_eq!(fixed, vec![0.0, 0.5, 1.0, 1.0]);
}

#[test]
fn all_chart_primitives_build_and_layout_without_panic_across_edge_inputs() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        let pal = monitor_palette(true, false);

        // Edge cases: empty, single point, all zeros, NaN/Inf.
        let sp_empty = render_sparkline("sp-empty", &[], 40.0, SparklineStyle::new(pal.cpu_total));
        let sp_single = render_sparkline(
            "sp-single",
            &[42.0],
            f32::NAN,
            SparklineStyle::new(pal.cpu_total),
        );
        let sp_nan = render_sparkline(
            "sp-nan",
            &[f32::NAN, 0.0, 0.0, f32::INFINITY, 25.0, 80.0],
            48.0,
            SparklineStyle::new(pal.cpu_total)
                .grid(pal.chart_grid, 3)
                .fixed_range(Some((0.0, 100.0))),
        );
        let sp_reduce = render_sparkline(
            "sp-rm",
            &[10.0, 35.0, 20.0, 75.0],
            44.0,
            SparklineStyle::new(pal.gpu_primary).reduce_motion(true),
        );

        let dual_empty = render_dual_sparkline(
            "dual-empty",
            &[],
            &[f32::NAN],
            60.0,
            DualSparklineSpec::new(pal.cpu_total, pal.cpu_kernel),
        );
        let dual_ok = render_dual_sparkline(
            "dual-ok",
            &[12.0, 34.0, 62.0, 48.0, 71.0],
            &[4.0, 8.0, 19.0, 12.0, 22.0],
            68.0,
            DualSparklineSpec::new(pal.cpu_total, pal.cpu_kernel)
                .grid(pal.chart_grid, 3)
                .fixed_range(Some((0.0, 100.0))),
        );

        let ring_ok = render_progress_ring(
            "ring-ok",
            ProgressRingParams {
                value_01: 0.72,
                diameter_dip: 64.0,
                stroke_dip: 6.0,
                fg_color: pal.mem_pressure_green,
                track_color: pal.chart_track,
                center_color: pal.text_primary,
                center_label: Some("72%"),
                center_icon: Some(&MacIcon::CPU_CHIP),
            },
        );
        let ring_nan = render_progress_ring(
            "ring-nan",
            ProgressRingParams {
                value_01: f32::NAN,
                diameter_dip: f32::NAN,
                stroke_dip: f32::NAN,
                fg_color: pal.cpu_total,
                track_color: pal.chart_track,
                center_color: pal.text_primary,
                center_label: None,
                center_icon: None,
            },
        );

        let lin_zero = render_linear_gauge("lin-0", 0.0, 6.0, pal.cpu_total, pal.chart_track);
        let lin_nan =
            render_linear_gauge("lin-nan", f32::NAN, f32::NAN, pal.cpu_total, pal.chart_track);
        let seg_empty = render_segmented_pressure_bar("seg-empty", &[], 8.0, pal.chart_track);
        let seg_ok = render_segmented_pressure_bar(
            "seg-ok",
            &[
                (0.45, pal.mem_used),
                (0.22, pal.mem_cached),
                (0.10, pal.mem_compressed),
            ],
            8.0,
            pal.chart_track,
        );
        let seg_overflow = render_segmented_pressure_bar(
            "seg-over",
            &[(0.8, pal.mem_used), (0.6, pal.mem_cached), (f32::NAN, pal.mem_compressed)],
            8.0,
            pal.chart_track,
        );

        let cores_empty =
            render_core_load_bars("cores-empty", &[], 40.0, pal.chart_track, pal.cpu_bottleneck_amber);
        let core_items = [
            CoreBarItem {
                load_01: 0.96,
                is_efficiency: false,
                is_bottleneck: true,
                fill_color: pal.cpu_p_core,
            },
            CoreBarItem {
                load_01: 0.42,
                is_efficiency: false,
                is_bottleneck: false,
                fill_color: pal.cpu_p_core,
            },
            CoreBarItem {
                load_01: 0.18,
                is_efficiency: true,
                is_bottleneck: false,
                fill_color: pal.cpu_e_core,
            },
            CoreBarItem {
                load_01: f32::NAN,
                is_efficiency: true,
                is_bottleneck: false,
                fill_color: pal.cpu_e_core,
            },
        ];
        let cores_ok = render_core_load_bars(
            "cores-ok",
            &core_items,
            44.0,
            pal.chart_track,
            pal.cpu_bottleneck_amber,
        );

        let bar_empty = render_bar_chart(
            "bar-empty",
            &[],
            &[],
            48.0,
            pal.cpu_total,
            pal.chart_track,
            pal.text_secondary,
        );
        let bar_ok = render_bar_chart(
            "bar-ok",
            &[10.0, 25.0, f32::NAN, 40.0],
            &["M".into(), "T".into(), "W".into(), "T".into()],
            48.0,
            pal.gpu_primary,
            pal.chart_track,
            pal.text_secondary,
        );

        col()
            .w(320.0)
            .gap(6.0)
            .child(sp_empty)
            .child(sp_single)
            .child(sp_nan)
            .child(sp_reduce)
            .child(dual_empty)
            .child(dual_ok)
            .child(ring_ok)
            .child(ring_nan)
            .child(lin_zero)
            .child(lin_nan)
            .child(seg_empty)
            .child(seg_ok)
            .child(seg_overflow)
            .child(cores_empty)
            .child(cores_ok)
            .child(bar_empty)
            .child(bar_ok)
    }

    let mut rt = Runtime::new((), view, (360.0, 1000.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("sp-nan").is_some());
    assert!(rt.presented("dual-ok").is_some());
    assert!(rt.presented("ring-ok").is_some());
    assert!(rt.presented("seg-ok").is_some());
    assert!(rt.presented("cores-ok").is_some());
    assert!(rt.presented("bar-ok").is_some());

    // Also verify light & reduce_transparency monitor palettes produce opaque card surfaces.
    let light_rt = monitor_palette(false, true);
    let dark_rt = monitor_palette(true, true);
    assert!(light_rt.card_fill.a >= 0.95);
    assert!(dark_rt.card_fill.a >= 0.95);
}
