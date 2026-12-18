//! Single-series and dual-series GPU vector sparklines with optional area fill, horizontal
//! reference gridlines, fixed value range, and `reduce_motion` polyline fallback.

use rune::{Color, El, LineCap, Shape, canvas, el};

use super::geometry::{catmull_rom_subdivide, normalize_series, resolve_series_range, scale_alpha};

/// Visual configuration for [`render_sparkline`].
#[derive(Clone, Copy, Debug)]
pub struct SparklineStyle {
    /// Stroke color for the primary data line.
    pub line_color: Color,
    /// Optional area-fill alpha multiplier relative to `line_color` (`None` disables area fill).
    pub area_alpha: Option<f32>,
    /// Optional color for horizontal background reference gridlines.
    pub grid_color: Option<Color>,
    /// Number of evenly spaced horizontal reference gridlines (`0` disables gridlines; `1` draws
    /// a center line at 50%; `3` draws 25%/50%/75%).
    pub grid_lines: usize,
    /// Stroke width in virtual canvas DIPs (default `2.0`).
    pub stroke_width: f32,
    /// When `true`, renders crisp straight polylines instead of Catmull-Rom curves.
    pub reduce_motion: bool,
    /// Optional fixed `(min, max)` value domain (e.g. `Some((0.0, 100.0))` for percentages).
    pub fixed_range: Option<(f32, f32)>,
    /// Minimum auto-scale span floor to prevent flat-line jitter (default `4.0`).
    pub min_span: f32,
}

impl SparklineStyle {
    /// Creates a clean default sparkline style for `line_color`.
    pub fn new(line_color: Color) -> Self {
        Self {
            line_color,
            area_alpha: Some(0.16),
            grid_color: None,
            grid_lines: 0,
            stroke_width: 2.0,
            reduce_motion: false,
            fixed_range: None,
            min_span: 4.0,
        }
    }

    pub fn area_alpha(mut self, alpha: Option<f32>) -> Self {
        self.area_alpha = alpha;
        self
    }

    pub fn grid(mut self, color: Color, lines: usize) -> Self {
        self.grid_color = Some(color);
        self.grid_lines = lines;
        self
    }

    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width;
        self
    }

    pub fn reduce_motion(mut self, reduce: bool) -> Self {
        self.reduce_motion = reduce;
        self
    }

    pub fn fixed_range(mut self, range: Option<(f32, f32)>) -> Self {
        self.fixed_range = range;
        self
    }

    pub fn min_span(mut self, span: f32) -> Self {
        self.min_span = span;
        self
    }
}

/// Visual configuration for [`render_dual_sparkline`] (e.g., CPU Total + Kernel, Disk Read + Write,
/// Network Down + Up).
#[derive(Clone, Copy, Debug)]
pub struct DualSparklineSpec {
    pub primary_color: Color,
    pub secondary_color: Color,
    /// Area-fill opacity factor for the primary series (`0.0` disables fill).
    pub primary_area_alpha: f32,
    /// Area-fill opacity factor for the secondary series (`0.0` disables fill).
    pub secondary_area_alpha: f32,
    pub grid_color: Option<Color>,
    pub grid_lines: usize,
    pub stroke_width: f32,
    pub reduce_motion: bool,
    pub fixed_range: Option<(f32, f32)>,
    pub min_span: f32,
}

impl DualSparklineSpec {
    pub fn new(primary_color: Color, secondary_color: Color) -> Self {
        Self {
            primary_color,
            secondary_color,
            primary_area_alpha: 0.16,
            secondary_area_alpha: 0.08,
            grid_color: None,
            grid_lines: 3,
            stroke_width: 1.9,
            reduce_motion: false,
            fixed_range: None,
            min_span: 1.0,
        }
    }

    pub fn grid(mut self, color: Color, lines: usize) -> Self {
        self.grid_color = Some(color);
        self.grid_lines = lines;
        self
    }

    pub fn fixed_range(mut self, range: Option<(f32, f32)>) -> Self {
        self.fixed_range = range;
        self
    }

    pub fn reduce_motion(mut self, reduce: bool) -> Self {
        self.reduce_motion = reduce;
        self
    }

    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width;
        self
    }

    pub fn min_span(mut self, span: f32) -> Self {
        self.min_span = span;
        self
    }
}

/// Renders a single-series GPU vector sparkline inside a responsive full-width canvas.
pub fn render_sparkline(key: &str, points: &[f32], height_dip: f32, style: SparklineStyle) -> El {
    let h = sanitize_height(height_dip, 36.0);
    let vb_w = 160.0_f32;
    let vb_h = h.max(20.0);
    let pad_y = 4.0_f32;

    let norm = normalize_series(points, style.fixed_range, style.min_span);
    if norm.len() < 2 {
        return el().key(key).w_full().h(h);
    }

    let anchors = normalized_to_anchors(&norm, vb_w, vb_h, pad_y);
    let curve = if style.reduce_motion {
        anchors
    } else {
        catmull_rom_subdivide(&anchors, pad_y, vb_h - pad_y)
    };

    let mut shape = draw_grid_lines(
        Shape::new().view_box(vb_w, vb_h),
        vb_w,
        vb_h,
        style.grid_color,
        style.grid_lines,
    );
    if let Some(alpha) = style.area_alpha
        && alpha.is_finite()
        && alpha > 0.0
    {
        shape = fill_series_area(shape, &curve, vb_w, vb_h, scale_alpha(style.line_color, alpha));
    }
    let sw = sanitize_stroke(style.stroke_width, 2.0);
    shape = shape.stroke_with(curve, false, sw, LineCap::Round, style.line_color);

    canvas(shape).key(key).w_full().h(h).a11y_hidden()
}

/// Renders a dual-series GPU vector sparkline sharing a unified vertical domain.
pub fn render_dual_sparkline(
    key: &str,
    primary: &[f32],
    secondary: &[f32],
    height_dip: f32,
    spec: DualSparklineSpec,
) -> El {
    let h = sanitize_height(height_dip, 64.0);
    let vb_w = 240.0_f32;
    let vb_h = h.max(20.0);
    let pad_y = 4.0_f32;

    let clean_primary: Vec<f32> = primary.iter().copied().filter(|v| v.is_finite()).collect();
    let clean_secondary: Vec<f32> = secondary.iter().copied().filter(|v| v.is_finite()).collect();
    if clean_primary.len() < 2 && clean_secondary.len() < 2 {
        return el().key(key).w_full().h(h);
    }

    let mut combined = Vec::with_capacity(clean_primary.len() + clean_secondary.len());
    combined.extend_from_slice(&clean_primary);
    combined.extend_from_slice(&clean_secondary);
    let (min_v, span, span_finite) = resolve_series_range(&combined, spec.fixed_range, spec.min_span);

    let mut shape = draw_grid_lines(
        Shape::new().view_box(vb_w, vb_h),
        vb_w,
        vb_h,
        spec.grid_color,
        spec.grid_lines,
    );
    let sw = sanitize_stroke(spec.stroke_width, 1.9);

    if clean_secondary.len() >= 2 {
        let sec_norm = map_with_range(&clean_secondary, min_v, span, span_finite);
        let sec_curve = build_curve(&sec_norm, vb_w, vb_h, pad_y, spec.reduce_motion);
        if spec.secondary_area_alpha.is_finite() && spec.secondary_area_alpha > 0.0 {
            shape = fill_series_area(
                shape,
                &sec_curve,
                vb_w,
                vb_h,
                scale_alpha(spec.secondary_color, spec.secondary_area_alpha),
            );
        }
        shape = shape.stroke_with(
            sec_curve,
            false,
            (sw * 0.88).max(1.2),
            LineCap::Round,
            spec.secondary_color,
        );
    }

    if clean_primary.len() >= 2 {
        let pri_norm = map_with_range(&clean_primary, min_v, span, span_finite);
        let pri_curve = build_curve(&pri_norm, vb_w, vb_h, pad_y, spec.reduce_motion);
        if spec.primary_area_alpha.is_finite() && spec.primary_area_alpha > 0.0 {
            shape = fill_series_area(
                shape,
                &pri_curve,
                vb_w,
                vb_h,
                scale_alpha(spec.primary_color, spec.primary_area_alpha),
            );
        }
        shape = shape.stroke_with(pri_curve, false, sw, LineCap::Round, spec.primary_color);
    }

    canvas(shape).key(key).w_full().h(h).a11y_hidden()
}

fn sanitize_height(height_dip: f32, fallback: f32) -> f32 {
    if height_dip.is_finite() {
        height_dip.clamp(16.0, 240.0)
    } else {
        fallback
    }
}

fn sanitize_stroke(width: f32, fallback: f32) -> f32 {
    if width.is_finite() {
        width.clamp(0.75, 6.0)
    } else {
        fallback
    }
}

fn map_with_range(values: &[f32], min_v: f32, span: f32, span_finite: bool) -> Vec<f32> {
    values
        .iter()
        .map(|&v| {
            if !span_finite {
                return 0.5;
            }
            let r = (v - min_v) / span;
            if r.is_finite() { r.clamp(0.0, 1.0) } else { 0.5 }
        })
        .collect()
}

fn normalized_to_anchors(norm: &[f32], vb_w: f32, vb_h: f32, pad_y: f32) -> Vec<[f32; 2]> {
    let denom = (norm.len() - 1) as f32;
    let usable_h = (vb_h - pad_y * 2.0).max(1.0);
    norm.iter()
        .enumerate()
        .map(|(i, &n)| {
            let x = (i as f32 / denom) * (vb_w - 3.0) + 1.5;
            let y = vb_h - pad_y - n * usable_h;
            [x, y]
        })
        .collect()
}

fn build_curve(
    norm: &[f32],
    vb_w: f32,
    vb_h: f32,
    pad_y: f32,
    reduce_motion: bool,
) -> Vec<[f32; 2]> {
    let anchors = normalized_to_anchors(norm, vb_w, vb_h, pad_y);
    if reduce_motion {
        anchors
    } else {
        catmull_rom_subdivide(&anchors, pad_y, vb_h - pad_y)
    }
}

fn draw_grid_lines(
    mut shape: Shape,
    vb_w: f32,
    vb_h: f32,
    grid_color: Option<Color>,
    grid_lines: usize,
) -> Shape {
    let Some(col) = grid_color else {
        return shape;
    };
    let count = grid_lines.min(8);
    if count == 0 || col.a <= 0.0 {
        return shape;
    }
    let denom = (count + 1) as f32;
    for i in 1..=count {
        let y = vb_h * (i as f32 / denom);
        shape = shape.line([1.5, y], [vb_w - 1.5, y], 0.75, LineCap::Round, col);
    }
    shape
}

fn fill_series_area(
    shape: Shape,
    curve: &[[f32; 2]],
    vb_w: f32,
    vb_h: f32,
    fill_color: Color,
) -> Shape {
    if curve.len() < 2 || fill_color.a <= 0.0 {
        return shape;
    }
    let mut poly = Vec::with_capacity(curve.len() + 2);
    poly.extend_from_slice(curve);
    poly.push([vb_w - 1.5, vb_h]);
    poly.push([1.5, vb_h]);
    shape.fill(poly, fill_color)
}
