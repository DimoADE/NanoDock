//! Linear gauge, multi-segment memory pressure bar, and per-core CPU micro-bar chart primitives.

use rune::{Color, El, Shape, canvas, el, row};

/// Renders a rounded horizontal linear progress gauge (`0.0..=1.0`).
pub fn render_linear_gauge(
    key: &str,
    value_01: f32,
    height_dip: f32,
    fill_color: Color,
    track_color: Color,
) -> El {
    let h = if height_dip.is_finite() {
        height_dip.clamp(4.0, 14.0)
    } else {
        6.0
    };
    let rad = h * 0.5;
    let clamped = if value_01.is_finite() {
        value_01.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let base = row()
        .key(key)
        .w_full()
        .h(h)
        .radius(rad)
        .continuous_corners()
        .fill(track_color)
        .clip_rounded(rad);

    if clamped <= 0.005 {
        return base;
    }
    let fill_grow = clamped.clamp(0.04, 1.0);
    base.child(
        el().h(h)
            .grow(fill_grow)
            .radius(rad)
            .continuous_corners()
            .fill(fill_color),
    )
    .child(el().h(h).grow((1.0 - fill_grow).max(0.001)))
}

/// Renders a multi-segment horizontal pressure bar (e.g., Memory Active / Cached / Compressed
/// over Free track).
///
/// Each `(fraction_01, color)` entry is sanitized against negative/non-finite values. When the
/// sum of segments exceeds `1.0`, segments are normalized proportionally; otherwise the
/// remainder stays visible as the neutral `track_color`.
pub fn render_segmented_pressure_bar(
    key: &str,
    segments: &[(f32, Color)],
    height_dip: f32,
    track_color: Color,
) -> El {
    let h = if height_dip.is_finite() {
        height_dip.clamp(4.0, 18.0)
    } else {
        8.0
    };
    let rad = h * 0.5;

    let clean: Vec<(f32, Color)> = segments
        .iter()
        .filter_map(|&(v, c)| (v.is_finite() && v > 0.001).then_some((v, c)))
        .collect();

    let mut bar = row()
        .key(key)
        .w_full()
        .h(h)
        .gap(1.0)
        .radius(rad)
        .continuous_corners()
        .fill(track_color)
        .clip_rounded(rad);

    if clean.is_empty() {
        return bar;
    }

    let sum: f32 = clean.iter().map(|(v, _)| *v).sum();
    let scale = if sum > 1.0 { 1.0 / sum } else { 1.0 };
    let mut used = 0.0_f32;
    for (idx, (raw_v, col)) in clean.into_iter().enumerate() {
        let frac = (raw_v * scale).clamp(0.0, 1.0);
        if frac <= 0.002 {
            continue;
        }
        used += frac;
        bar = bar.child(el().key(format!("{key}-seg-{idx}")).h(h).grow(frac).fill(col));
    }
    let remainder = (1.0 - used).max(0.0);
    if remainder > 0.005 {
        bar = bar.child(el().h(h).grow(remainder));
    }
    bar
}

/// Per-logical-core load descriptor for [`render_core_load_bars`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoreBarItem {
    /// Core utilization in `[0.0, 1.0]`.
    pub load_01: f32,
    /// `true` for Efficiency cores (E-Core), `false` for Performance/Standard cores.
    pub is_efficiency: bool,
    /// `true` when this core represents the active single-core bottleneck peak.
    pub is_bottleneck: bool,
    /// Base fill color for this core (overridden by `highlight_amber` when `is_bottleneck`).
    pub fill_color: Color,
}

/// Renders a compact GPU-batched vertical micro-bar array for per-core CPU utilization (P-Core
/// and E-Core loads with amber single-core bottleneck highlighting).
pub fn render_core_load_bars(
    key: &str,
    loads: &[CoreBarItem],
    height_dip: f32,
    track_color: Color,
    highlight_amber: Color,
) -> El {
    let h = if height_dip.is_finite() {
        height_dip.clamp(20.0, 120.0)
    } else {
        44.0
    };
    if loads.is_empty() {
        return el().key(key).w_full().h(h);
    }

    let count = loads.len();
    let vb_w = 240.0_f32;
    let vb_h = h;
    let gap = if count > 32 { 1.5_f32 } else { 3.0_f32 };
    let total_gap = gap * (count.saturating_sub(1) as f32);
    let bar_w = ((vb_w - total_gap) / (count as f32)).max(2.0);
    let e_marker_h = 2.0_f32;
    let usable_h = (vb_h - e_marker_h - 2.0).max(8.0);

    let mut shape = Shape::new().view_box(vb_w, vb_h);
    for (i, item) in loads.iter().enumerate() {
        let x0 = (i as f32) * (bar_w + gap);
        let x1 = (x0 + bar_w).min(vb_w);
        let track_poly = [[x0, 0.0], [x1, 0.0], [x1, usable_h], [x0, usable_h]];
        shape = shape.fill(track_poly, track_color);

        let load = if item.load_01.is_finite() {
            item.load_01.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if load > 0.01 {
            let fill_h = (usable_h * load).max(2.5);
            let y0 = (usable_h - fill_h).max(0.0);
            let bar_col = if item.is_bottleneck {
                highlight_amber
            } else {
                item.fill_color
            };
            let fill_poly = [[x0, y0], [x1, y0], [x1, usable_h], [x0, usable_h]];
            shape = shape.fill(fill_poly, bar_col);
        }

        if item.is_efficiency {
            let my0 = usable_h + 1.5;
            let my1 = (my0 + e_marker_h).min(vb_h);
            let marker = [[x0, my0], [x1, my0], [x1, my1], [x0, my1]];
            shape = shape.fill(marker, item.fill_color.alpha((item.fill_color.a * 0.65).clamp(0.0, 1.0)));
        }
    }

    canvas(shape).key(key).w_full().h(h).a11y_hidden()
}
