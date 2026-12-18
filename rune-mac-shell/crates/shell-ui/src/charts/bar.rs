//! Vertical capsule bar chart primitive with optional bottom labels.

use rune::{Color, El, TextStyle, col, el, row, text};

use super::geometry::scale_alpha;

/// Renders a vertical rounded-capsule bar chart with proportional baseline scaling and optional
/// per-bar labels.
pub fn render_bar_chart(
    key: &str,
    values: &[f32],
    labels: &[String],
    height_dip: f32,
    fill_color: Color,
    track_color: Color,
    label_color: Color,
) -> El {
    let h = if height_dip.is_finite() {
        height_dip.clamp(20.0, 140.0)
    } else {
        48.0
    };

    let finite_vals: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if finite_vals.is_empty() {
        return row().key(key).w_full().h(h);
    }

    let min_v = finite_vals.iter().copied().fold(f32::INFINITY, f32::min);
    let max_v = finite_vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let raw_span = max_v - min_v;
    let span = if raw_span.is_finite() {
        raw_span.max(0.001)
    } else {
        1.0
    };
    let baseline = if (min_v - span * 0.30).is_finite() {
        (min_v - span * 0.30).max(0.0)
    } else {
        0.0
    };
    let raw_range = max_v - baseline;
    let range = if raw_range.is_finite() && raw_range > 0.001 {
        raw_range
    } else {
        1.0
    };

    let mut bars = row().key(key).w_full().gap(4.0).items_end();
    for (idx, val) in values.iter().enumerate() {
        let safe_val = if val.is_finite() { *val } else { baseline };
        let ratio = (safe_val - baseline) / range;
        let norm = if ratio.is_finite() {
            ratio.clamp(0.18, 1.0)
        } else {
            0.18
        };
        let fill_h = (h * norm).max(6.0);
        let bar_w = 10.0_f32;
        let bar_r = bar_w * 0.5;
        let mut item = col().grow(1.0).gap(3.0).items_center();
        item = item.child(
            col()
                .w(bar_w)
                .h(h)
                .radius(bar_r)
                .continuous_corners()
                .fill(scale_alpha(track_color, 0.32))
                .items_stretch()
                .child(el().grow(1.0))
                .child(
                    el().w(bar_w)
                        .h(fill_h)
                        .radius(bar_r)
                        .continuous_corners()
                        .fill(fill_color),
                ),
        );
        if let Some(lbl) = labels.get(idx)
            && !lbl.is_empty()
        {
            item = item.child(
                text(lbl.clone())
                    .key(format!("{key}-b{idx}"))
                    .font(TextStyle::new(11.0, 500.0))
                    .color(label_color)
                    .truncate(),
            );
        }
        bars = bars.child(item);
    }
    bars
}
