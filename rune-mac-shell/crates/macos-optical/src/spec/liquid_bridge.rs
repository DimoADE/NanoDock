use std::hash::{Hash, Hasher};

use super::hash_eq::{arr_eq, f32_eq, hash_arr, hash_f32};
use super::uniforms::LiquidBridgeUniform;

/// GPU 2D Smooth-Min Metaball Liquid Bridge specification (`liquid_bridge.wgsl`).
///
/// Renders two rounded capsules (`rect_a_pt` and `rect_b_pt`, specified in logical points relative
/// to the effect element origin) joined by a quadratic polynomial Smooth-Min metaball neck of
/// radius `smooth_k_pt`.
#[derive(Clone, Copy, Debug)]
pub struct LiquidBridgeSpec {
    /// Capsule A `[x, y, w, h]` in logical points relative to the effect element origin.
    pub rect_a_pt: [f32; 4],
    /// Capsule B `[x, y, w, h]` in logical points relative to the effect element origin.
    pub rect_b_pt: [f32; 4],
    /// Capsule A corner radius in logical points.
    pub radius_a_pt: f32,
    /// Capsule B corner radius in logical points.
    pub radius_b_pt: f32,
    /// Smooth-Min blend radius in logical points (`<= 0.0` degenerates to exact union).
    pub smooth_k_pt: f32,
    /// Dark appearance flag for glass tinting, drop shadow, and specular rim balance.
    pub dark_mode: bool,
    /// Classic OLED obsidian ink black capsule with crisp luminous specular rim.
    pub obsidian_mode: bool,
    /// Solid matte SDF fill + crisp hairline border with zero backdrop refraction or blur.
    pub reduce_transparency: bool,
    /// Snell bevel refraction strength (`1.0` default).
    pub refract_strength: f32,
    /// Kawase blurred backdrop blend factor (`0.85` default).
    pub blur_mix: f32,
    /// Specular rim highlight intensity multiplier (`1.0` default).
    pub rim_intensity: f32,
    /// Pre-tuned straight sRGB tint / matte / obsidian ink fill `[r, g, b, a]`.
    pub fill_rgba: [f32; 4],
    /// Pre-tuned straight sRGB specular rim tint `[r, g, b, a]`.
    pub rim_rgba: [f32; 4],
}

impl Default for LiquidBridgeSpec {
    fn default() -> Self {
        Self::liquid_glass([0.0; 4], 0.0, [0.0; 4], 0.0, 0.0, false, false)
    }
}

impl PartialEq for LiquidBridgeSpec {
    fn eq(&self, other: &Self) -> bool {
        arr_eq(&self.rect_a_pt, &other.rect_a_pt)
            && arr_eq(&self.rect_b_pt, &other.rect_b_pt)
            && f32_eq(self.radius_a_pt, other.radius_a_pt)
            && f32_eq(self.radius_b_pt, other.radius_b_pt)
            && f32_eq(self.smooth_k_pt, other.smooth_k_pt)
            && self.dark_mode == other.dark_mode
            && self.obsidian_mode == other.obsidian_mode
            && self.reduce_transparency == other.reduce_transparency
            && f32_eq(self.refract_strength, other.refract_strength)
            && f32_eq(self.blur_mix, other.blur_mix)
            && f32_eq(self.rim_intensity, other.rim_intensity)
            && arr_eq(&self.fill_rgba, &other.fill_rgba)
            && arr_eq(&self.rim_rgba, &other.rim_rgba)
    }
}

impl Eq for LiquidBridgeSpec {}

impl Hash for LiquidBridgeSpec {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_arr(&self.rect_a_pt, state);
        hash_arr(&self.rect_b_pt, state);
        hash_f32(self.radius_a_pt, state);
        hash_f32(self.radius_b_pt, state);
        hash_f32(self.smooth_k_pt, state);
        self.dark_mode.hash(state);
        self.obsidian_mode.hash(state);
        self.reduce_transparency.hash(state);
        hash_f32(self.refract_strength, state);
        hash_f32(self.blur_mix, state);
        hash_f32(self.rim_intensity, state);
        hash_arr(&self.fill_rgba, state);
        hash_arr(&self.rim_rgba, state);
    }
}

impl LiquidBridgeSpec {
    /// Creates a pre-tuned macOS 27 Liquid Glass bridge spec for light or dark appearance.
    pub fn liquid_glass(
        rect_a_pt: [f32; 4],
        radius_a_pt: f32,
        rect_b_pt: [f32; 4],
        radius_b_pt: f32,
        smooth_k_pt: f32,
        dark_mode: bool,
        reduce_transparency: bool,
    ) -> Self {
        let (fill_rgba, rim_rgba) = match (dark_mode, reduce_transparency) {
            (false, false) => ([0.96, 0.97, 0.99, 0.42], [1.0, 1.0, 1.0, 0.82]),
            (false, true) => ([0.95, 0.95, 0.97, 0.98], [0.12, 0.14, 0.18, 0.28]),
            (true, false) => ([0.10, 0.11, 0.14, 0.56], [0.96, 0.98, 1.0, 0.72]),
            (true, true) => ([0.14, 0.15, 0.18, 0.98], [1.0, 1.0, 1.0, 0.24]),
        };
        Self {
            rect_a_pt,
            rect_b_pt,
            radius_a_pt,
            radius_b_pt,
            smooth_k_pt,
            dark_mode,
            obsidian_mode: false,
            reduce_transparency,
            refract_strength: if reduce_transparency { 0.0 } else { 1.0 },
            blur_mix: if reduce_transparency { 0.0 } else { 0.85 },
            rim_intensity: 1.0,
            fill_rgba,
            rim_rgba,
        }
    }

    /// Creates a classic OLED Obsidian ink black bridge spec with a luminous specular rim.
    pub fn obsidian(
        rect_a_pt: [f32; 4],
        radius_a_pt: f32,
        rect_b_pt: [f32; 4],
        radius_b_pt: f32,
        smooth_k_pt: f32,
        reduce_transparency: bool,
    ) -> Self {
        Self {
            rect_a_pt,
            rect_b_pt,
            radius_a_pt,
            radius_b_pt,
            smooth_k_pt,
            dark_mode: true,
            obsidian_mode: true,
            reduce_transparency,
            refract_strength: 0.0,
            blur_mix: 0.0,
            rim_intensity: 1.0,
            fill_rgba: [0.03, 0.03, 0.04, 0.98],
            rim_rgba: if reduce_transparency {
                [1.0, 1.0, 1.0, 0.28]
            } else {
                [0.92, 0.95, 1.0, 0.52]
            },
        }
    }

    /// Whether this bridge samples the live backdrop texture (`false` for Reduce Transparency and
    /// Obsidian OLED modes).
    #[inline]
    pub const fn needs_backdrop(&self) -> bool {
        !self.reduce_transparency && !self.obsidian_mode
    }

    /// Whether this bridge requires the Kawase dual-filter blur pyramid.
    #[inline]
    pub fn needs_pyramid(&self) -> bool {
        self.needs_backdrop() && self.blur_mix > 0.001
    }

    /// Nominal frost blur radius in logical points when the Kawase pyramid is active.
    #[inline]
    pub fn frost_radius_pt(&self) -> f32 {
        if self.needs_pyramid() { 14.0 } else { 0.0 }
    }

    /// Exterior quad bleed in logical points for the soft SDF drop shadow and edge AA.
    #[inline]
    pub const fn bleed_pt(&self) -> f32 {
        16.0
    }

    /// Encodes this specification into GPU uniform data for `liquid_bridge.wgsl`.
    #[inline]
    pub fn to_uniform(
        &self,
        rect_px: [f32; 4],
        scale: f32,
        presence: f32,
        pyramid_place: [f32; 4],
        viewport_px: (u32, u32),
        srgb_blend: bool,
        has_pyramid: bool,
        desktop_lens: bool,
    ) -> LiquidBridgeUniform {
        let s = scale.max(0.5);
        let rect_a_px = [
            rect_px[0] + self.rect_a_pt[0] * s,
            rect_px[1] + self.rect_a_pt[1] * s,
            self.rect_a_pt[2].max(0.0) * s,
            self.rect_a_pt[3].max(0.0) * s,
        ];
        let rect_b_px = [
            rect_px[0] + self.rect_b_pt[0] * s,
            rect_px[1] + self.rect_b_pt[1] * s,
            self.rect_b_pt[2].max(0.0) * s,
            self.rect_b_pt[3].max(0.0) * s,
        ];
        let mut flags: u32 = 0;
        if self.reduce_transparency {
            flags |= 1;
        }
        if self.dark_mode {
            flags |= 2;
        }
        if self.obsidian_mode {
            flags |= 4;
        }
        if has_pyramid && self.needs_pyramid() {
            flags |= 8;
        }
        if desktop_lens {
            flags |= 16;
        }
        LiquidBridgeUniform {
            rect_px,
            rect_a_px,
            rect_b_px,
            bridge_geom: [
                self.radius_a_pt.max(0.0) * s,
                self.radius_b_pt.max(0.0) * s,
                self.smooth_k_pt.max(0.0) * s,
                s,
            ],
            pyramid_place,
            viewport_flags: [
                viewport_px.0.max(1) as f32,
                viewport_px.1.max(1) as f32,
                if srgb_blend { 1.0 } else { 0.0 },
                flags as f32,
            ],
            optics: [
                self.refract_strength.clamp(0.0, 2.0),
                self.blur_mix.clamp(0.0, 1.0),
                self.rim_intensity.clamp(0.0, 2.0),
                presence.clamp(0.0, 1.0),
            ],
            fill_rgba: self.fill_rgba,
            rim_rgba: self.rim_rgba,
        }
    }
}

/// Computes the Smooth-Min blend radius (`smooth_k_pt`) from an edge-to-edge gap in DIP.
///
/// Returns `0.0` when `reduce_motion` is enabled or `gap_dip >= 64.0`, and smoothly ramps up via
/// cubic smoothstep to `22.0` pt as `gap_dip -> 0.0`.
#[inline]
pub fn smooth_k_for_gap_dip(gap_dip: f32, reduce_motion: bool) -> f32 {
    if reduce_motion || !gap_dip.is_finite() || gap_dip >= 64.0 {
        return 0.0;
    }
    let t = ((64.0 - gap_dip) / 64.0).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    smooth * 22.0
}

#[inline]
fn sd_rounded_rect(p_px: [f32; 2], rect_px: [f32; 4], radius_px: f32) -> f32 {
    let half_x = rect_px[2] * 0.5;
    let half_y = rect_px[3] * 0.5;
    let cx = rect_px[0] + half_x;
    let cy = rect_px[1] + half_y;
    let r = radius_px.max(0.0).min(half_x.min(half_y));
    let qx = (p_px[0] - cx).abs() - half_x + r;
    let qy = (p_px[1] - cy).abs() - half_y + r;
    let out_x = qx.max(0.0);
    let out_y = qy.max(0.0);
    qx.max(qy).min(0.0) + (out_x * out_x + out_y * out_y).sqrt() - r
}

/// Exact CPU reference evaluator mirroring `liquid_bridge.wgsl::bridge_sdf`.
///
/// - When `smooth_k_px <= 1e-4`, degenerates to exact union `d_a.min(d_b)` with zero distortion.
/// - When `smooth_k_px > 1e-4`, applies quadratic polynomial Smooth-Min:
///   `h = ((k - (d_a - d_b).abs()).max(0.0)) / k`,
///   `d = d_a.min(d_b) - h * h * k * 0.25`.
#[inline]
pub fn eval_liquid_bridge_sdf(
    p_px: [f32; 2],
    rect_a_px: [f32; 4],
    radius_a_px: f32,
    rect_b_px: [f32; 4],
    radius_b_px: f32,
    smooth_k_px: f32,
) -> f32 {
    let a_valid = rect_a_px[2] > 0.0 && rect_a_px[3] > 0.0;
    let b_valid = rect_b_px[2] > 0.0 && rect_b_px[3] > 0.0;
    match (a_valid, b_valid) {
        (false, false) => 1e6,
        (true, false) => sd_rounded_rect(p_px, rect_a_px, radius_a_px),
        (false, true) => sd_rounded_rect(p_px, rect_b_px, radius_b_px),
        (true, true) => {
            let d_a = sd_rounded_rect(p_px, rect_a_px, radius_a_px);
            let d_b = sd_rounded_rect(p_px, rect_b_px, radius_b_px);
            if smooth_k_px <= 1e-4 {
                d_a.min(d_b)
            } else {
                let h = ((smooth_k_px - (d_a - d_b).abs()).max(0.0)) / smooth_k_px;
                d_a.min(d_b) - h * h * smooth_k_px * 0.25
            }
        }
    }
}
