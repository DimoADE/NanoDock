//! Pure-vector GPU artwork for the NodeLane-aligned Weather Island:
//! - Atmospheric full-card sky backdrop (gradient sky, dual layered mountain silhouettes,
//!   diagonal rain streaks / snowflakes / solar glow / crescent moon & stars / lightning / fog)
//! - 64x64 multicolor weather icons matching NodeLane's geometry (layered cloud + sky-blue rain,
//!   golden sun + rays, dual-arc ice crescent moon, golden bolt, snow dots, fog bars)
//! - Horizontal 3-stop gradient temperature range bar with dark-ringed white indicator dot
//! - Quadratic-Bezier daylight arc with live solar position glow.
//!
//! Zero raster images (`Gate 24` compliant), zero `unsafe`, zero inline color literals.

use std::f32::consts::{FRAC_PI_4, PI, TAU};

use rune::{Color, El, LineCap, Shape, Spring, canvas, el};
use shell_ui::colors::{WeatherIslandPalette, WeatherSkyScene};

fn circle_pts(cx: f32, cy: f32, r: f32, steps: usize) -> Vec<[f32; 2]> {
    (0..steps)
        .map(|i| {
            let a = (i as f32 / steps as f32) * TAU;
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}

fn rect_pts(x: f32, y: f32, w: f32, h: f32) -> Vec<[f32; 2]> {
    vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn crescent_moon_pts(cx: f32, cy: f32, r: f32) -> Vec<[f32; 2]> {
    let mut pts = Vec::with_capacity(42);
    let angle = -FRAC_PI_4;
    let half = (0.6_f32 / 2.0_f32.sqrt()).acos();
    let mut push_arc = |ox: f32, oy: f32, from: f32, to: f32| {
        for i in 0..=19 {
            let a = from + (to - from) * (i as f32 / 20.0);
            pts.push([ox + r * a.cos(), oy + r * a.sin()]);
        }
    };
    push_arc(cx, cy, angle + half, angle + TAU - half);
    push_arc(
        cx + r * 0.6,
        cy - r * 0.6,
        angle + PI + half,
        angle + PI - half,
    );
    pts
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let f = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * f,
        g: a.g + (b.g - a.g) * f,
        b: a.b + (b.b - a.b) * f,
        a: a.a + (b.a - a.a) * f,
    }
}

/// Deterministic LCG matching NodeLane's seeded star / raindrop / snowflake placement.
struct SeededRng(u64);

impl SeededRng {
    fn next_range(&mut self, bound: u32) -> f32 {
        self.0 = (self.0.wrapping_mul(48_271)) % 2_147_483_647;
        (self.0 % u64::from(bound.max(1))) as f32
    }
}

fn push_soft_glow(mut shape: Shape, cx: f32, cy: f32, max_r: f32, tint: Color) -> Shape {
    for (frac, weight) in [
        (1.00_f32, 0.14_f32),
        (0.76, 0.18),
        (0.56, 0.22),
        (0.38, 0.26),
        (0.22, 0.30),
    ] {
        shape = shape.fill(
            circle_pts(cx, cy, max_r * frac, 28),
            tint.alpha((tint.a * weight).clamp(0.0, 1.0)),
        );
    }
    shape
}

fn draw_sky_celestial_and_haze(
    mut shape: Shape,
    rng: &mut SeededRng,
    scene: WeatherSkyScene,
    is_day: bool,
    pal: &WeatherIslandPalette,
) -> Shape {
    // 1. Celestial glow / stars / lightning behind mountains (soft concentric radial falloff).
    match scene {
        WeatherSkyScene::Clear | WeatherSkyScene::Cloud => {
            if !is_day {
                for i in 0..38 {
                    let sx = rng.next_range(480);
                    let sy = rng.next_range(130);
                    let sr = if i % 4 == 0 { 1.1 } else { 0.65 };
                    shape = shape.fill(circle_pts(sx, sy, sr, 8), pal.star_tint);
                }
                shape = push_soft_glow(shape, 236.0, 26.0, 74.0, pal.moon_glow_core);
                shape = shape.fill(crescent_moon_pts(236.0, 26.0, 10.5), pal.ice);
            } else {
                shape = push_soft_glow(shape, 236.0, 18.0, 128.0, pal.sun_glow_outer);
                shape = push_soft_glow(shape, 236.0, 18.0, 58.0, pal.sun_glow_core);
            }
        }
        WeatherSkyScene::Storm => {
            shape = push_soft_glow(shape, 272.0, 62.0, 118.0, pal.storm_glow).fill(
                vec![
                    [295.0, 0.0],
                    [250.0, 59.0],
                    [270.0, 53.0],
                    [232.0, 108.0],
                    [283.0, 44.0],
                    [263.0, 50.0],
                    [303.0, 0.0],
                ],
                pal.lightning_tint,
            );
        }
        _ => {}
    }

    // 2. Soft feathered atmospheric haze clouds (gentle radial layers instead of hard discs).
    let cloud_count = if scene == WeatherSkyScene::Clear { 3 } else { 5 };
    for _ in 0..cloud_count {
        let cx = 72.0 + rng.next_range(336);
        let cy = 28.0 + rng.next_range(108);
        let r = 38.0 + rng.next_range(30);
        let soft = pal.haze_tint.alpha((pal.haze_tint.a * 0.45).clamp(0.0, 1.0));
        shape = shape
            .fill(circle_pts(cx, cy, r, 24), soft)
            .fill(circle_pts(cx, cy, r * 0.65, 20), soft)
            .fill(circle_pts(cx - 26.0, cy + 10.0, r * 0.72, 20), soft)
            .fill(circle_pts(cx + 26.0, cy + 10.0, r * 0.72, 20), soft);
    }
    shape
}

/// Renders the full-bleed atmospheric sky backdrop (sky gradient, distant mountain silhouettes,
/// weather precipitation/celestial cues, and legibility vignette).
pub(crate) fn render_weather_sky_backdrop(
    scene: WeatherSkyScene,
    is_day: bool,
    reduce_transparency: bool,
    pal: &WeatherIslandPalette,
) -> El {
    let base = el()
        .key("nw-sky-grad")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .gradient(pal.sky_top, pal.sky_bottom)
        .motion(Spring::NONE)
        .inert();

    if reduce_transparency {
        return el()
            .key("nw-sky-backdrop")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .motion(Spring::NONE)
            .inert()
            .child(base);
    }

    let mut rng = SeededRng(1583);
    let mut shape = draw_sky_celestial_and_haze(
        Shape::new().view_box(480.0, 268.0),
        &mut rng,
        scene,
        is_day,
        pal,
    );

    // 3. Dual layered dark mountain silhouettes across the lower horizon.
    shape = shape
        .fill(
            vec![
                [0.0, 192.0],
                [62.0, 138.0],
                [128.0, 182.0],
                [177.0, 156.0],
                [245.0, 185.0],
                [325.0, 132.0],
                [357.0, 150.0],
                [404.0, 123.0],
                [480.0, 170.0],
                [480.0, 268.0],
                [0.0, 268.0],
            ],
            pal.mountain_far,
        )
        .fill(
            vec![
                [0.0, 168.0],
                [73.0, 203.0],
                [133.0, 194.0],
                [212.0, 218.0],
                [283.0, 183.0],
                [370.0, 200.0],
                [480.0, 165.0],
                [480.0, 268.0],
                [0.0, 268.0],
            ],
            pal.mountain_near,
        );

    // 4. Precipitation or fog bands.
    match scene {
        WeatherSkyScene::Rain | WeatherSkyScene::Storm => {
            for i in 0..76 {
                let x = 10.0 + rng.next_range(464);
                let y = 4.0 + rng.next_range(256);
                let len = 10.0 + rng.next_range(14);
                let w = if i % 2 == 0 { 0.85 } else { 1.15 };
                let col = if i % 3 == 0 {
                    pal.rain_bright
                } else {
                    pal.rain_soft
                };
                shape = shape.line([x, y], [x - 4.5, y + len], w, LineCap::Round, col);
            }
        }
        WeatherSkyScene::Snow => {
            for i in 0..64 {
                let x = 10.0 + rng.next_range(464);
                let y = 4.0 + rng.next_range(256);
                let r = 0.9 + rng.next_range(15) * 0.1;
                let col = if i % 3 == 0 {
                    pal.snow_bright
                } else {
                    pal.snow_soft
                };
                shape = shape.fill(circle_pts(x, y, r, 8), col);
            }
        }
        WeatherSkyScene::Fog => {
            for _ in 0..12 {
                let x = rng.next_range(300);
                let y = 26.0 + rng.next_range(190);
                let h = 3.0 + rng.next_range(7);
                shape = shape.line([x, y], [x + 170.0, y], h, LineCap::Round, pal.fog_band);
            }
        }
        _ => {}
    }

    el().key("nw-sky-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .motion(Spring::NONE)
        .inert()
        .child(base)
        .child(
            canvas(shape)
                .key("nw-sky-scene-canvas")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .a11y_hidden(),
        )
}

/// Renders a NodeLane-matched 64x64 multicolor pure-vector weather icon scaled to `size_dip`.
pub(crate) fn render_weather_icon(
    key: String,
    scene: WeatherSkyScene,
    is_day: bool,
    size_dip: f32,
    pal: &WeatherIslandPalette,
) -> El {
    let mut shape = Shape::new().view_box(64.0, 64.0);

    if matches!(scene, WeatherSkyScene::Clear | WeatherSkyScene::Cloud) {
        let (cx, cy, r) = if scene == WeatherSkyScene::Clear {
            (32.0, 32.0, 17.5)
        } else {
            (22.0, 21.0, 11.5)
        };
        if is_day {
            for i in 0..8 {
                let a = (i as f32) * FRAC_PI_4;
                let (dx, dy) = (a.cos(), a.sin());
                shape = shape.line(
                    [cx + (r + 3.5) * dx, cy + (r + 3.5) * dy],
                    [cx + (r + 8.5) * dx, cy + (r + 8.5) * dy],
                    3.2,
                    LineCap::Round,
                    pal.gold,
                );
            }
            // Layered sun disc (warm amber base + bright butter-yellow upper highlight).
            shape = shape
                .fill(circle_pts(cx, cy, r, 22), pal.sun_bottom)
                .fill(circle_pts(cx - r * 0.10, cy - r * 0.14, r * 0.80, 20), pal.sun_top);
        } else {
            shape = shape
                .fill(crescent_moon_pts(cx, cy, r + 2.5), pal.ice)
                .fill(circle_pts(cx + 10.0, cy - 9.0, 2.5, 10), pal.ice);
        }
        if scene == WeatherSkyScene::Clear {
            return canvas(shape)
                .key(key)
                .size(size_dip, size_dip)
                .shrink_by(0.0)
                .a11y_hidden();
        }
    }

    let y = match scene {
        WeatherSkyScene::Cloud => 46.0,
        WeatherSkyScene::Overcast => 42.0,
        _ => 36.0,
    };

    // Soft vertical-shaded puffy cloud built from bottom-to-top layered circles.
    shape = shape
        .fill(circle_pts(18.0, y - 2.5, 12.2, 18), pal.cloud_bottom)
        .fill(circle_pts(34.0, y - 9.5, 17.2, 22), pal.cloud_bottom)
        .fill(circle_pts(49.0, y - 1.5, 11.2, 18), pal.cloud_bottom)
        .fill(rect_pts(18.0, y - 4.5, 31.0, 14.0), pal.cloud_bottom)
        .fill(circle_pts(18.0, y - 4.2, 11.4, 18), pal.cloud_mid)
        .fill(circle_pts(34.0, y - 11.0, 16.4, 22), pal.cloud_mid)
        .fill(circle_pts(49.0, y - 3.2, 10.4, 18), pal.cloud_mid)
        .fill(rect_pts(18.0, y - 6.0, 31.0, 11.5), pal.cloud_mid)
        .fill(circle_pts(18.5, y - 5.6, 9.6, 16), pal.cloud_top)
        .fill(circle_pts(34.0, y - 12.6, 14.2, 20), pal.cloud_top)
        .fill(circle_pts(48.5, y - 4.6, 8.6, 16), pal.cloud_top);

    match scene {
        WeatherSkyScene::Storm => {
            shape = shape.fill(
                vec![
                    [32.0, 37.0],
                    [23.0, 51.0],
                    [32.0, 51.0],
                    [28.0, 62.0],
                    [43.0, 45.0],
                    [35.0, 45.0],
                    [41.0, 37.0],
                ],
                pal.gold,
            );
        }
        WeatherSkyScene::Fog => {
            shape = shape
                .line([12.0, 50.0], [44.0, 50.0], 4.0, LineCap::Round, pal.ice)
                .line([20.0, 57.0], [52.0, 57.0], 4.0, LineCap::Round, pal.ice);
        }
        WeatherSkyScene::Snow => {
            for (x, sy) in [(20.0, 52.5), (34.0, 57.0), (48.0, 52.5)] {
                shape = shape.fill(circle_pts(x, sy, 3.5, 12), pal.ice);
            }
        }
        WeatherSkyScene::Rain => {
            for x in [20.0_f32, 34.0, 48.0] {
                shape = shape.line([x, 48.0], [x - 4.0, 59.0], 4.2, LineCap::Round, pal.sky_blue);
            }
        }
        _ => {}
    }

    canvas(shape)
        .key(key)
        .size(size_dip, size_dip)
        .shrink_by(0.0)
        .a11y_hidden()
}

/// Renders NodeLane's horizontal low-to-high temperature range bar (`#85D9FF -> #D9F2FF -> #FFD479`)
/// with a dark-ringed white dot pinned at `pos_01`.
pub(crate) fn render_horizontal_temp_range_bar(
    key: &'static str,
    pos_01: f32,
    width_dip: f32,
    pal: &WeatherIslandPalette,
) -> El {
    let vb_w = 100.0_f32;
    let vb_h = 12.0_f32;
    let cy = 6.0_f32;
    let pad = 5.0_f32;
    let span = vb_w - pad * 2.0;

    let mut shape = Shape::new().view_box(vb_w, vb_h);
    let segs = 12usize;
    for i in 0..segs {
        let t0 = i as f32 / segs as f32;
        let t1 = (i + 1) as f32 / segs as f32;
        let tm = (t0 + t1) * 0.5;
        let col = if tm < 0.5 {
            lerp_color(pal.sky_blue, pal.ice, tm * 2.0)
        } else {
            lerp_color(pal.ice, pal.gold, (tm - 0.5) * 2.0)
        };
        shape = shape.line(
            [pad + t0 * span, cy],
            [pad + t1 * span, cy],
            4.2,
            LineCap::Round,
            col,
        );
    }

    let cx = pad + pos_01.clamp(0.0, 1.0) * span;
    shape = shape
        .fill(circle_pts(cx, cy, 4.7, 16), pal.range_ring)
        .fill(circle_pts(cx, cy, 3.1, 16), pal.text_primary);

    canvas(shape)
        .key(key)
        .size(width_dip, 12.0)
        .a11y_hidden()
}

/// Renders NodeLane's quadratic-Bezier daylight arc with horizon line, sunrise/sunset gold anchors,
/// and glowing sun disc when `progress_01` is within `[0.0, 1.0]`.
pub(crate) fn render_daylight_arc(
    key: &'static str,
    progress_01: Option<f32>,
    pal: &WeatherIslandPalette,
) -> El {
    let mut shape = Shape::new()
        .view_box(420.0, 46.0)
        .line([18.0, 39.0], [402.0, 39.0], 1.0, LineCap::Round, pal.arc_horizon);

    // Quadratic Bezier from (48, 39) -> control (210, -22) -> (372, 39).
    let pts: Vec<[f32; 2]> = (0..=28)
        .map(|i| {
            let t = i as f32 / 28.0;
            let x = 48.0 + 324.0 * t;
            let y = 39.0 - 122.0 * t * (1.0 - t);
            [x, y]
        })
        .collect();
    shape = shape
        .stroke_with(pts, false, 2.0, LineCap::Round, pal.arc_stroke)
        .fill(circle_pts(48.0, 39.0, 2.8, 12), pal.gold)
        .fill(circle_pts(372.0, 39.0, 2.8, 12), pal.gold);

    if let Some(t) = progress_01.filter(|v| v.is_finite() && (0.0..=1.0).contains(v)) {
        let sx = 48.0 + 324.0 * t;
        let sy = 39.0 - 122.0 * t * (1.0 - t);
        shape = shape
            .fill(circle_pts(sx, sy, 8.0, 16), pal.arc_sun_halo)
            .fill(circle_pts(sx, sy, 4.6, 16), pal.gold);
    }

    canvas(shape)
        .key(key)
        .w_full()
        .h(42.0)
        .a11y_hidden()
}
