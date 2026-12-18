//! Circular GPU vector progress ring primitive with optional center glyph and tabular label.

use rune::{Color, El, Icon, LineCap, Shape, TextStyle, canvas, col, el, icon, text};

use super::geometry::circle_arc_points;

/// Parameters for [`render_progress_ring`].
pub struct ProgressRingParams<'a> {
    /// Progress value in `[0.0, 1.0]` (non-finite clamped safely to `0.0`).
    pub value_01: f32,
    /// Outer ring diameter in DIPs (clamped to `20.0..=400.0`).
    pub diameter_dip: f32,
    /// Ring stroke thickness in DIPs.
    pub stroke_dip: f32,
    /// Active foreground arc color.
    pub fg_color: Color,
    /// Background full-circle track color (alpha already resolved by caller).
    pub track_color: Color,
    /// Foreground color for optional center icon and label.
    pub center_color: Color,
    /// Optional center label rendered with tabular figures (`'tnum' 1`).
    pub center_label: Option<&'a str>,
    /// Optional center SF-style vector icon.
    pub center_icon: Option<&'static Icon>,
}

/// Renders a circular GPU vector progress ring with accessible `progressbar` semantics.
pub fn render_progress_ring(key: &str, params: ProgressRingParams<'_>) -> El {
    let d = if params.diameter_dip.is_finite() {
        params.diameter_dip.clamp(20.0, 400.0)
    } else {
        44.0
    };
    let sw = if params.stroke_dip.is_finite() {
        params.stroke_dip.clamp(2.0, d * 0.28)
    } else {
        (d * 0.12).clamp(2.0, d * 0.28)
    };
    let c = d * 0.5;
    let r = (c - sw * 0.5).max(2.0);
    let clamped = if params.value_01.is_finite() {
        params.value_01.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let track_pts = circle_arc_points(c, c, r, 1.0, 64);
    let mut shape = Shape::new().stroke_with(track_pts, true, sw, LineCap::Round, params.track_color);
    if clamped > 0.01 {
        let arc_pts = circle_arc_points(c, c, r, clamped, 64);
        shape = shape.stroke_with(
            arc_pts,
            clamped >= 0.999,
            sw,
            LineCap::Round,
            params.fg_color,
        );
    }

    let mut root = el()
        .key(key)
        .role("progressbar")
        .a11y_value(format!("{}%", (clamped * 100.0).round()))
        .size(d, d)
        .child(
            canvas(shape)
                .key(format!("{key}-cv"))
                .size(d, d)
                .absolute(0.0, 0.0)
                .a11y_hidden(),
        );

    if params.center_icon.is_some() || params.center_label.is_some() {
        let mut center = col().key(format!("{key}-ctr")).size(d, d).center().gap(1.0);
        if let Some(ic) = params.center_icon {
            let ico_sz = (d * 0.34).clamp(12.0, 22.0);
            center = center.child(icon(ic, ico_sz).color(params.center_color));
        }
        if let Some(lbl) = params.center_label
            && !lbl.is_empty()
        {
            let inner_d = (d - sw * 2.0).max(16.0);
            let (font_sz, weight) = if d >= 72.0 && params.center_icon.is_none() {
                ((inner_d * 0.235).clamp(14.5, 19.0), 700.0)
            } else {
                ((inner_d * 0.225).clamp(10.5, 13.5), 600.0)
            };
            center = center.child(
                text(lbl.to_string())
                    .key(format!("{key}-lbl"))
                    .font(TextStyle::new(font_sz, weight).features("'tnum' 1"))
                    .color(params.center_color),
            );
        }
        root = root.child(center);
    }
    root
}
