//! GPU vector chart & clock primitives (`ProgressRing`, `LinearGauge`, `Sparkline`, `BarChart`,
//! and `AnalogClock`) for `shell-ui` desktop widgets.
//!
//! All four data-visualization primitives delegate to the shared [`crate::charts`] module while
//! preserving widget-specific semantic color resolution and exact desktop widget visual parity.

use std::f32::consts::FRAC_PI_2;

use rune::{Color, El, LineCap, Shape, TextStyle, canvas, col, el, text};
use shell_widget_ir::{SemanticRole, SfSymbol, WidgetRenderMode};

use crate::charts::{
    ProgressRingParams, SparklineStyle, circle_arc_points, circle_fill_points, scale_alpha,
};
use crate::colors::widget_clock_dial_styled_colors;

use super::mode_color::{ResolvedWidgetPalette, resolve_role_color};
use super::symbols::icon_for_sf_symbol;

pub(super) struct ProgressRingSpec<'a> {
    pub value_01: f32,
    pub diameter_dip: f32,
    pub stroke_dip: f32,
    pub role: SemanticRole,
    pub center_label: Option<&'a str>,
    pub center_icon: Option<SfSymbol>,
}

pub(super) fn render_progress_ring(
    key: &str,
    spec: ProgressRingSpec<'_>,
    palette: &ResolvedWidgetPalette,
    dark: bool,
) -> El {
    let track_col = resolve_role_color(palette, SemanticRole::PlatterFill, dark);
    let fg_col = resolve_role_color(palette, spec.role, dark);
    let track_alpha = if palette.mode == WidgetRenderMode::Vibrant {
        0.85
    } else {
        0.65
    };
    let ink = resolve_role_color(palette, SemanticRole::Primary, dark);
    crate::charts::render_progress_ring(
        key,
        ProgressRingParams {
            value_01: spec.value_01,
            diameter_dip: spec.diameter_dip,
            stroke_dip: spec.stroke_dip,
            fg_color: fg_col,
            track_color: scale_alpha(track_col, track_alpha),
            center_color: ink,
            center_label: spec.center_label,
            center_icon: spec.center_icon.map(icon_for_sf_symbol),
        },
    )
}

pub(super) fn render_linear_gauge(
    key: &str,
    value_01: f32,
    height_dip: f32,
    role: SemanticRole,
    palette: &ResolvedWidgetPalette,
    dark: bool,
) -> El {
    let track_col = resolve_role_color(palette, SemanticRole::PlatterFill, dark);
    let fill_col = resolve_role_color(palette, role, dark);
    let track_bg = if palette.mode == WidgetRenderMode::Vibrant {
        track_col
    } else {
        scale_alpha(track_col, 0.72)
    };
    crate::charts::render_linear_gauge(key, value_01, height_dip, fill_col, track_bg)
}

pub(super) fn render_sparkline(
    key: &str,
    points: &[f32],
    height_dip: f32,
    role: SemanticRole,
    show_area: bool,
    palette: &ResolvedWidgetPalette,
    dark: bool,
) -> El {
    let h = if height_dip.is_finite() {
        height_dip.clamp(16.0, 88.0)
    } else {
        36.0
    };
    let line_col = resolve_role_color(palette, role, dark);
    let guide_col = scale_alpha(
        resolve_role_color(palette, SemanticRole::Tertiary, dark),
        0.16,
    );
    let style = SparklineStyle::new(line_col)
        .area_alpha(show_area.then_some(0.16))
        .grid(guide_col, 1)
        .stroke_width(2.1)
        .min_span(4.0);
    crate::charts::render_sparkline(key, points, h, style)
}

pub(super) fn render_bar_chart(
    key: &str,
    values: &[f32],
    labels: &[String],
    height_dip: f32,
    role: SemanticRole,
    palette: &ResolvedWidgetPalette,
    dark: bool,
) -> El {
    let h = if height_dip.is_finite() {
        height_dip.clamp(20.0, 96.0)
    } else {
        48.0
    };
    let bar_col = resolve_role_color(palette, role, dark);
    let track_col = resolve_role_color(palette, SemanticRole::PlatterFill, dark);
    let label_role = if role == SemanticRole::OnColor {
        SemanticRole::OnColor
    } else {
        SemanticRole::Secondary
    };
    let label_col = resolve_role_color(palette, label_role, dark);
    crate::charts::render_bar_chart(key, values, labels, h, bar_col, track_col, label_col)
}

pub(super) struct AnalogClockSpec<'a> {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub diameter_dip: f32,
    pub show_seconds: bool,
    pub dial_style: &'a str,
    pub sweep_seconds: bool,
    pub live: bool,
    pub live_secs_of_day: Option<f64>,
    pub live_hands: Option<&'a super::clock_shader::LiveClockHands>,
}

pub(super) fn render_analog_clock(
    key: &str,
    spec: AnalogClockSpec<'_>,
    palette: &ResolvedWidgetPalette,
    dark: bool,
) -> El {
    let d = if spec.diameter_dip.is_finite() {
        spec.diameter_dip.clamp(36.0, 400.0)
    } else {
        108.0
    };
    let c = d * 0.5;
    let r = (c - 2.0).max(8.0);
    let is_vibrant = palette.mode == WidgetRenderMode::Vibrant;
    let (dial_fill, dial_rim, num_col, tick_major, tick_minor, hand_col, second_col, pivot_col) =
        widget_clock_dial_styled_colors(spec.dial_style, dark, is_vibrant);

    let (hr_f, min_f, sec_f) = resolve_clock_angles(&spec);
    let static_angles = super::clock_shader::clock_hand_radians(hr_f, min_f, sec_f);
    if let Some(live) = spec.live_hands {
        live.snap_angles(static_angles.0, static_angles.1, static_angles.2);
    }

    // Static dial plate + 60 perimeter ticks (never re-triangulated on live clock hand ticks).
    let dial_shape = build_clock_dial_shape(d, c, r, (dial_fill, dial_rim, tick_major, tick_minor));

    // GPU WGSL fragment shader draws tapered hour/minute/second hands + center pivot via Live<f32>.
    let hands_shader = super::clock_shader::build_clock_hands_shader(
        d,
        r,
        spec.show_seconds,
        static_angles,
        spec.live_hands,
        hand_col,
        second_col,
        pivot_col,
    );

    let mut container = el()
        .key(key)
        .size(d, d)
        .role("img")
        .label(format!("Analog clock {:02}:{:02}", spec.hour, spec.minute))
        .child(
            canvas(dial_shape)
                .key(format!("{key}-cv"))
                .size(d, d)
                .absolute(0.0, 0.0)
                .a11y_hidden(),
        );

    if d >= 74.0 {
        let num_r = r * 0.65;
        let num_font = (d * 0.112).clamp(10.0, 13.5);
        let box_sz = (num_font * 1.65).ceil();
        for num in 1u8..=12 {
            let ang = (f32::from(num) / 12.0) * std::f32::consts::TAU - FRAC_PI_2;
            let nx = c + num_r * ang.cos() - box_sz * 0.5;
            let ny = c + num_r * ang.sin() - box_sz * 0.5;
            container = container.child(
                col()
                    .key(format!("{key}-chrome-num-{num}"))
                    .absolute(nx, ny)
                    .size(box_sz, box_sz)
                    .center()
                    .a11y_hidden()
                    .child(
                        text(num.to_string())
                            .font(TextStyle::new(num_font, 650.0).features("'tnum' 1"))
                            .color(num_col),
                    ),
            );
        }
    }

    container.child(
        el().key(format!("{key}-hands"))
            .size(d, d)
            .absolute(0.0, 0.0)
            .shader(hands_shader)
            .a11y_hidden(),
    )
}

fn resolve_clock_angles(spec: &AnalogClockSpec<'_>) -> (f32, f32, f32) {
    if spec.live
        && let Some(sod) = spec.live_secs_of_day.filter(|v| v.is_finite())
    {
        let raw_sec = sod.rem_euclid(60.0) as f32;
        let sec_f = if spec.sweep_seconds {
            raw_sec
        } else {
            raw_sec.floor()
        };
        let min_f = (sod / 60.0).rem_euclid(60.0) as f32;
        let hr_f = (sod.rem_euclid(43200.0) / 3600.0) as f32;
        return (hr_f, min_f, sec_f);
    }
    let sec_f = f32::from(spec.second % 60);
    let min_f = f32::from(spec.minute % 60) + sec_f / 60.0;
    let hr_f = f32::from(spec.hour % 12) + min_f / 60.0;
    (hr_f, min_f, sec_f)
}

fn build_clock_dial_shape(
    d: f32,
    c: f32,
    r: f32,
    cols: (Color, Color, Color, Color),
) -> Shape {
    let (dial_fill, dial_rim, tick_major, tick_minor) = cols;
    let fill_pts = circle_fill_points(c, c, r, 64);
    let rim_pts = circle_arc_points(c, c, r, 1.0, 64);
    let mut shape = Shape::new()
        .fill(fill_pts, dial_fill)
        .stroke_with(rim_pts, true, 1.1, LineCap::Round, dial_rim);

    // 60 crisp minute/hour tick marks around perimeter (Apple Watch / macOS Clock craft).
    for tick in 0..60 {
        let ang = (tick as f32) * (std::f32::consts::TAU / 60.0) - FRAC_PI_2;
        let major = tick % 5 == 0;
        let cardinal = tick % 15 == 0;
        let inner = if cardinal {
            r * 0.865
        } else if major {
            r * 0.88
        } else {
            r * 0.91
        };
        let outer = r * 0.95;
        let tick_w = if cardinal {
            (d * 0.022).clamp(1.3, 2.2)
        } else if major {
            (d * 0.016).clamp(1.0, 1.6)
        } else {
            (d * 0.008).clamp(0.7, 1.0)
        };
        shape = shape.line(
            [c + inner * ang.cos(), c + inner * ang.sin()],
            [c + outer * ang.cos(), c + outer * ang.sin()],
            tick_w,
            LineCap::Round,
            if major { tick_major } else { tick_minor },
        );
    }

    shape
}
