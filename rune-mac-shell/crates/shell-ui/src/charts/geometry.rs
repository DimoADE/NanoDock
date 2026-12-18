//! Pure math and geometry helpers for GPU vector charts (`Shape` paths, arc tessellation,
//! Catmull-Rom smoothing, alpha scaling, and safe series normalization).

use std::f32::consts::{FRAC_PI_2, TAU};

use rune::Color;

/// Subdivides a polyline using centripetal-like uniform Catmull-Rom interpolation while
/// clamping `y` within `[min_y, max_y]` so curves never overshoot the chart canvas bounds.
pub fn catmull_rom_subdivide(pts: &[[f32; 2]], min_y: f32, max_y: f32) -> Vec<[f32; 2]> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let (lo_y, hi_y) = if min_y.is_finite() && max_y.is_finite() {
        if min_y <= max_y {
            (min_y, max_y)
        } else {
            (max_y, min_y)
        }
    } else {
        (f32::NEG_INFINITY, f32::INFINITY)
    };
    let steps = 4usize;
    let n = pts.len();
    let mut out = Vec::with_capacity((n - 1) * steps + 1);
    for i in 0..(n - 1) {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(n - 1)];
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5
                * ((2.0 * p1[0])
                    + (-p0[0] + p2[0]) * t
                    + (2.0 * p0[0] - 5.0 * p1[0] + 4.0 * p2[0] - p3[0]) * t2
                    + (-p0[0] + 3.0 * p1[0] - 3.0 * p2[0] + p3[0]) * t3);
            let y = 0.5
                * ((2.0 * p1[1])
                    + (-p0[1] + p2[1]) * t
                    + (2.0 * p0[1] - 5.0 * p1[1] + 4.0 * p2[1] - p3[1]) * t2
                    + (-p0[1] + 3.0 * p1[1] - 3.0 * p2[1] + p3[1]) * t3);
            out.push([x, y.clamp(lo_y, hi_y)]);
        }
    }
    if let Some(&last) = pts.last() {
        out.push(last);
    }
    out
}

/// Generates clockwise circular arc vertices starting at 12 o'clock (`-PI/2`).
pub fn circle_arc_points(
    cx: f32,
    cy: f32,
    r: f32,
    fraction: f32,
    base_steps: usize,
) -> Vec<[f32; 2]> {
    let clamped = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let safe_r = if r.is_finite() { r.max(0.0) } else { 0.0 };
    let steps = ((clamped * (base_steps.max(4) as f32)).ceil() as usize).max(4);
    let sweep = clamped * TAU;
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let a = -FRAC_PI_2 + sweep * t;
            [cx + safe_r * a.cos(), cy + safe_r * a.sin()]
        })
        .collect()
}

/// Generates a closed regular polygon approximating a filled circle centered at `(cx, cy)`.
pub fn circle_fill_points(cx: f32, cy: f32, r: f32, steps: usize) -> Vec<[f32; 2]> {
    let safe_r = if r.is_finite() { r.max(0.0) } else { 0.0 };
    let n = steps.max(8);
    (0..n)
        .map(|i| {
            let a = (i as f32 / n as f32) * TAU - FRAC_PI_2;
            [cx + safe_r * a.cos(), cy + safe_r * a.sin()]
        })
        .collect()
}

/// Scales a [`Color`]'s existing alpha channel by `factor`, clamped to `[0.0, 1.0]`.
#[inline]
pub fn scale_alpha(c: Color, factor: f32) -> Color {
    let f = if factor.is_finite() {
        factor.max(0.0)
    } else {
        0.0
    };
    c.alpha((c.a * f).clamp(0.0, 1.0))
}

/// Normalizes finite values in `values` into `[0.0, 1.0]`.
///
/// Non-finite entries (`NaN`, `±Inf`) are filtered out. When `fixed_range` is `Some((lo, hi))`
/// with finite `hi > lo`, values are mapped linearly against `[lo, hi]`; otherwise the range
/// is inferred from `(min, max)` with a minimum span floor `min_span`.
pub fn normalize_series(
    values: &[f32],
    fixed_range: Option<(f32, f32)>,
    min_span: f32,
) -> Vec<f32> {
    let clean: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if clean.is_empty() {
        return Vec::new();
    }
    let safe_floor = if min_span.is_finite() && min_span > 1e-6 {
        min_span
    } else {
        1e-6
    };
    let (min_v, span, span_finite) = resolve_series_range(&clean, fixed_range, safe_floor);
    clean
        .into_iter()
        .map(|v| {
            if !span_finite {
                return 0.5;
            }
            let ratio = (v - min_v) / span;
            if ratio.is_finite() {
                ratio.clamp(0.0, 1.0)
            } else {
                0.5
            }
        })
        .collect()
}

/// Resolves `(min_value, span, is_raw_span_finite)` across one or more series slices.
pub(crate) fn resolve_series_range(
    clean_values: &[f32],
    fixed_range: Option<(f32, f32)>,
    min_span: f32,
) -> (f32, f32, bool) {
    if let Some((lo, hi)) = fixed_range
        && lo.is_finite()
        && hi.is_finite()
        && hi > lo
    {
        return (lo, (hi - lo).max(1e-6), true);
    }
    let min_v = clean_values
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);
    let max_v = clean_values
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    if !min_v.is_finite() || !max_v.is_finite() {
        return (0.0, min_span.max(1e-6), false);
    }
    let raw_span = max_v - min_v;
    if raw_span.is_finite() {
        (min_v, raw_span.max(min_span.max(1e-6)), true)
    } else {
        (min_v, min_span.max(1e-6), false)
    }
}
