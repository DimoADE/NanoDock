//! Zero-rebuild GPU WGSL fragment shader for Apple Clock tapered hands + Live clock/shimmer
//! handles for Desktop Widgets (`DesktopWidgetsState`).

use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;

use rune::{Color, ElementShader, Live, ShaderSpec};

use super::skeleton::skeleton_shimmer_alpha;

const CLOCK_HANDS_WGSL: &str = r#"
fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

fn encode_linear_premul(c: vec4<f32>, cov: f32) -> vec4<f32> {
    let a = clamp(c.a * cov, 0.0, 1.0);
    let rgb = select(c.rgb, rune_linear_to_srgb(c.rgb), u_rune.srgb_blend != 0u);
    return vec4<f32>(rgb * a, a);
}

fn blend_over(dst: vec4<f32>, src: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn cov_from_sdf(sd: f32, aa: f32) -> f32 {
    return 1.0 - smoothstep(-aa, aa, sd);
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let hr_ang = rune_param(0u);
    let min_ang = rune_param(1u);
    let sec_ang = rune_param(2u);
    let show_seconds = rune_param(3u);
    let d = rune_param(4u);
    let r = rune_param(5u);
    let hr_tip = rune_param(6u);
    let min_tip = rune_param(7u);
    let hand_col = vec4<f32>(rune_param(8u), rune_param(9u), rune_param(10u), rune_param(11u));
    let second_col = vec4<f32>(rune_param(12u), rune_param(13u), rune_param(14u), rune_param(15u));
    let pivot_col = vec4<f32>(rune_param(16u), rune_param(17u), rune_param(18u), rune_param(19u));

    let p = in.uv * u_rune.size;
    let c = vec2<f32>(d * 0.5, d * 0.5);
    let aa = 0.75 / max(u_rune.scale, 1.0);
    let tail = r * 0.12;

    var out = vec4<f32>(0.0);

    // 1. Hour hand: slim neck + bold capsule blade (seamless union).
    let hr_dir = vec2<f32>(cos(hr_ang), sin(hr_ang));
    let hr_neck_hw = 0.5 * clamp(d * 0.024, 1.4, 2.2);
    let hr_blade_hw = 0.5 * clamp(d * 0.048, 2.4, 4.2);
    let d_hr_neck = sd_segment(p, c - hr_dir * tail, c + hr_dir * (r * 0.22)) - hr_neck_hw;
    let d_hr_blade = sd_segment(p, c + hr_dir * (r * 0.14), c + hr_dir * (r * hr_tip)) - hr_blade_hw;
    let cov_hr = cov_from_sdf(min(d_hr_neck, d_hr_blade), aa);
    if (cov_hr > 0.0) {
        out = blend_over(out, encode_linear_premul(hand_col, cov_hr));
    }

    // 2. Minute hand: slim neck + bold capsule blade (seamless union).
    let min_dir = vec2<f32>(cos(min_ang), sin(min_ang));
    let min_neck_hw = 0.5 * clamp(d * 0.020, 1.2, 1.8);
    let min_blade_hw = 0.5 * clamp(d * 0.032, 1.8, 3.0);
    let d_min_neck = sd_segment(p, c - min_dir * tail, c + min_dir * (r * 0.24)) - min_neck_hw;
    let d_min_blade = sd_segment(p, c + min_dir * (r * 0.16), c + min_dir * (r * min_tip)) - min_blade_hw;
    let cov_min = cov_from_sdf(min(d_min_neck, d_min_blade), aa);
    if (cov_min > 0.0) {
        out = blend_over(out, encode_linear_premul(hand_col, cov_min));
    }

    // 3. Optional sweeping/ticking second hand.
    if (show_seconds > 0.5) {
        let sec_dir = vec2<f32>(cos(sec_ang), sin(sec_ang));
        let sec_tail = r * 0.20;
        let sec_hw = 0.5 * clamp(d * 0.013, 1.0, 1.5);
        let d_sec = sd_segment(p, c - sec_dir * sec_tail, c + sec_dir * (r * 0.85)) - sec_hw;
        let cov_sec = cov_from_sdf(d_sec, aa);
        if (cov_sec > 0.0) {
            out = blend_over(out, encode_linear_premul(second_col, cov_sec));
        }
    }

    // 4. Center pivot outer cap & optional inner second-hand cap.
    let dist_c = length(p - c);
    let pivot_outer_r = clamp(d * 0.046, 2.2, 3.6);
    let cov_po = cov_from_sdf(dist_c - pivot_outer_r, aa);
    if (cov_po > 0.0) {
        out = blend_over(out, encode_linear_premul(pivot_col, cov_po));
    }
    if (show_seconds > 0.5) {
        let pivot_inner_r = clamp(d * 0.024, 1.2, 2.0);
        let cov_pi = cov_from_sdf(dist_c - pivot_inner_r, aa);
        if (cov_pi > 0.0) {
            out = blend_over(out, encode_linear_premul(second_col, cov_pi));
        }
    }

    return out;
}
"#;

fn clock_hands_shader_spec() -> &'static ShaderSpec {
    static SPEC: OnceLock<ShaderSpec> = OnceLock::new();
    SPEC.get_or_init(|| ShaderSpec::new(CLOCK_HANDS_WGSL))
}

/// Converts `(hour_f, minute_f, second_f)` into `(hr_rad, min_rad, sec_rad)` where `-PI/2` is 12 o'clock.
#[inline]
pub(super) fn clock_hand_radians(hr_f: f32, min_f: f32, sec_f: f32) -> (f32, f32, f32) {
    let hr_ang = (hr_f / 12.0) * TAU - FRAC_PI_2;
    let min_ang = (min_f / 60.0) * TAU - FRAC_PI_2;
    let sec_ang = (sec_f / 60.0) * TAU - FRAC_PI_2;
    (hr_ang, min_ang, sec_ang)
}

/// Converts seconds-of-day into `(hr_rad, min_rad, sec_rad)` for sweep or discrete-second clocks.
#[inline]
pub(super) fn clock_hand_radians_from_sod(sod: f64, sweep_seconds: bool) -> (f32, f32, f32) {
    let raw_sec = sod.rem_euclid(60.0) as f32;
    let sec_f = if sweep_seconds {
        raw_sec
    } else {
        raw_sec.floor()
    };
    let min_f = (sod / 60.0).rem_euclid(60.0) as f32;
    let hr_f = (sod.rem_euclid(43_200.0) / 3600.0) as f32;
    clock_hand_radians(hr_f, min_f, sec_f)
}

/// Live atomic hand-angle handles shared by all live desktop analog clocks so 60/120fps sweeping
/// never rebuilds the desktop widget view tree or re-triangulates the static dial.
#[derive(Clone, Debug)]
pub(crate) struct LiveClockHands {
    pub(crate) hour_rad: Live<f32>,
    pub(crate) minute_rad: Live<f32>,
    pub(crate) second_rad: Live<f32>,
}

impl Default for LiveClockHands {
    fn default() -> Self {
        Self {
            hour_rad: Live::new(-FRAC_PI_2),
            minute_rad: Live::new(-FRAC_PI_2),
            second_rad: Live::new(-FRAC_PI_2),
        }
    }
}

impl LiveClockHands {
    pub(crate) fn update_from_sod(&self, sod: f64, sweep_seconds: bool) {
        if !sod.is_finite() {
            return;
        }
        let (hr, min, sec) = clock_hand_radians_from_sod(sod, sweep_seconds);
        self.hour_rad.snap(hr);
        self.minute_rad.snap(min);
        self.second_rad.snap(sec);
    }

    pub(crate) fn snap_angles(&self, hr_rad: f32, min_rad: f32, sec_rad: f32) {
        self.hour_rad.snap(hr_rad);
        self.minute_rad.snap(min_rad);
        self.second_rad.snap(sec_rad);
    }
}

/// Four-phase `Live<f32>` opacity wave driving desktop widget skeleton shimmer with zero rebuilds.
#[derive(Clone, Debug)]
pub(crate) struct LiveSkeletonShimmer {
    pub(crate) phases: [Live<f32>; 4],
}

impl Default for LiveSkeletonShimmer {
    fn default() -> Self {
        Self {
            phases: [
                Live::new(0.78),
                Live::new(0.78),
                Live::new(0.78),
                Live::new(0.78),
            ],
        }
    }
}

impl LiveSkeletonShimmer {
    pub(crate) fn update(&self, now_s: f64, reduce_motion: bool) {
        const PHASE_OFFSETS: [f32; 4] = [0.0, 0.35, 0.70, 1.05];
        for (live, phase) in self.phases.iter().zip(PHASE_OFFSETS) {
            live.snap(skeleton_shimmer_alpha(now_s, phase, reduce_motion));
        }
    }
}

/// Builds the GPU `ElementShader` drawing Apple Clock hands over the static dial canvas.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_clock_hands_shader(
    d: f32,
    r: f32,
    show_seconds: bool,
    static_angles: (f32, f32, f32),
    live_hands: Option<&LiveClockHands>,
    hand_col: Color,
    second_col: Color,
    pivot_col: Color,
) -> ElementShader {
    let has_numerals = d >= 74.0;
    let hr_tip = if has_numerals { 0.38 } else { 0.52 };
    let min_tip = if has_numerals { 0.52 } else { 0.78 };

    let base = ElementShader::new(clock_hands_shader_spec());
    let with_angles = if let Some(live) = live_hands {
        base.live_f32(&live.hour_rad)
            .live_f32(&live.minute_rad)
            .live_f32(&live.second_rad)
    } else {
        base.uniform_f32(static_angles.0)
            .uniform_f32(static_angles.1)
            .uniform_f32(static_angles.2)
    };

    with_angles
        .uniform_f32(if show_seconds { 1.0 } else { 0.0 })
        .uniform_f32(d)
        .uniform_f32(r)
        .uniform_f32(hr_tip)
        .uniform_f32(min_tip)
        .uniform_color(hand_col)
        .uniform_color(second_col)
        .uniform_color(pivot_col)
}
