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
    /// Kawase blurred backdrop blend factor (`0.85` default; `1.0` for pure Dock-matched frost).
    pub blur_mix: f32,
    /// Optional explicit Kawase frost blur radius in logical points (`<= 0.0` uses the built-in
    /// default: `24.0` for Frosted, `12.0` for Liquid Glass).
    pub frost_radius_override_pt: f32,
    /// Specular rim highlight intensity multiplier (`1.0` default).
    pub rim_intensity: f32,
    /// Pre-tuned straight sRGB tint / matte / obsidian ink fill `[r, g, b, a]`.
    pub fill_rgba: [f32; 4],
    /// Pre-tuned straight sRGB specular rim tint `[r, g, b, a]`.
    pub rim_rgba: [f32; 4],
    /// Edge Notch silhouette mode (`0` = rounded capsule, `1` = Top, `2` = Bottom, `3` = Left,
    /// `4` = Right).
    pub notch_edge: u8,
    /// When `true`, renders using the exact Dock `SurfaceMaterial::dock` 3D Lip Snell-Descartes
    /// optics, W3C Luminosity Tinted / Clear body stack, 8-tap `filtered_lip`, and ambient-
    /// saturated directional clear-coat specular rim (`flags & 256u`).
    pub dock_optics: bool,
    /// Selects Tinted (`true`) vs Clear (`false`) body coating when `dock_optics == true`
    /// (`flags & 512u`).
    pub dock_tinted: bool,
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
            && f32_eq(self.frost_radius_override_pt, other.frost_radius_override_pt)
            && f32_eq(self.rim_intensity, other.rim_intensity)
            && arr_eq(&self.fill_rgba, &other.fill_rgba)
            && arr_eq(&self.rim_rgba, &other.rim_rgba)
            && self.notch_edge == other.notch_edge
            && self.dock_optics == other.dock_optics
            && self.dock_tinted == other.dock_tinted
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
        hash_f32(self.frost_radius_override_pt, state);
        hash_f32(self.rim_intensity, state);
        hash_arr(&self.fill_rgba, state);
        hash_arr(&self.rim_rgba, state);
        self.notch_edge.hash(state);
        self.dock_optics.hash(state);
        self.dock_tinted.hash(state);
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
            frost_radius_override_pt: 0.0,
            rim_intensity: 1.0,
            fill_rgba,
            rim_rgba,
            notch_edge: 0,
            dock_optics: false,
            dock_tinted: false,
        }
    }

    /// Creates a pre-tuned macOS Frosted Glass bridge spec (zero lens refraction, full Kawase
    /// blur, translucent milky/smoked fill, and gentle frosted rim).
    pub fn frosted_glass(
        rect_a_pt: [f32; 4],
        radius_a_pt: f32,
        rect_b_pt: [f32; 4],
        radius_b_pt: f32,
        smooth_k_pt: f32,
        dark_mode: bool,
        reduce_transparency: bool,
    ) -> Self {
        let (fill_rgba, rim_rgba) = match (dark_mode, reduce_transparency) {
            (false, false) => ([0.95, 0.96, 0.99, 0.74], [1.0, 1.0, 1.0, 0.72]),
            (false, true) => ([0.95, 0.96, 0.98, 0.98], [0.12, 0.14, 0.18, 0.26]),
            (true, false) => ([0.14, 0.15, 0.19, 0.74], [1.0, 1.0, 1.0, 0.34]),
            (true, true) => ([0.15, 0.16, 0.20, 0.98], [1.0, 1.0, 1.0, 0.24]),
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
            refract_strength: 0.0,
            blur_mix: if reduce_transparency { 0.0 } else { 1.0 },
            frost_radius_override_pt: 0.0,
            rim_intensity: 0.62,
            fill_rgba,
            rim_rgba,
            notch_edge: 0,
            dock_optics: false,
            dock_tinted: false,
        }
    }

    /// Creates a Classic opaque bridge spec with directional specular rim: deep OLED Obsidian ink
    /// in dark mode or crisp Porcelain in light mode.
    pub fn classic(
        rect_a_pt: [f32; 4],
        radius_a_pt: f32,
        rect_b_pt: [f32; 4],
        radius_b_pt: f32,
        smooth_k_pt: f32,
        dark_mode: bool,
        reduce_transparency: bool,
    ) -> Self {
        let (fill_rgba, rim_rgba) = match (dark_mode, reduce_transparency) {
            (true, false) => ([0.03, 0.03, 0.04, 0.98], [0.92, 0.95, 1.0, 0.52]),
            (true, true) => ([0.03, 0.03, 0.04, 0.98], [1.0, 1.0, 1.0, 0.28]),
            (false, false) => ([0.97, 0.97, 0.99, 0.98], [0.10, 0.12, 0.18, 0.20]),
            (false, true) => ([0.97, 0.97, 0.99, 0.98], [0.10, 0.12, 0.18, 0.28]),
        };
        Self {
            rect_a_pt,
            rect_b_pt,
            radius_a_pt,
            radius_b_pt,
            smooth_k_pt,
            dark_mode,
            obsidian_mode: true,
            reduce_transparency,
            refract_strength: 0.0,
            blur_mix: 0.0,
            frost_radius_override_pt: 0.0,
            rim_intensity: 1.0,
            fill_rgba,
            rim_rgba,
            notch_edge: 0,
            dock_optics: false,
            dock_tinted: false,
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
        Self::classic(
            rect_a_pt,
            radius_a_pt,
            rect_b_pt,
            radius_b_pt,
            smooth_k_pt,
            true,
            reduce_transparency,
        )
    }

    /// Configures a MacBook/iPhone-style concave-eared Edge Notch silhouette on `rect_a_pt`:
    /// `0` = standard rounded capsule, `1` = Top, `2` = Bottom, `3` = Left, `4` = Right.
    #[inline]
    pub const fn with_notch_edge(mut self, edge: u8) -> Self {
        self.notch_edge = if edge <= 4 { edge } else { 0 };
        self
    }

    /// Overrides the straight sRGB surface fill and specular rim RGBA colors (used for custom
    /// NanoIsland skins such as `CreamWarm` and album-tinted `FloatingCloud`).
    #[inline]
    pub const fn with_palette(mut self, fill_rgba: [f32; 4], rim_rgba: [f32; 4]) -> Self {
        self.fill_rgba = fill_rgba;
        self.rim_rgba = rim_rgba;
        self
    }

    /// Enables exact Dock `SurfaceMaterial::dock` physical Liquid Glass optics (3D Lip Snell
    /// refraction, W3C Luminosity Tinted/Clear fill stack, 8-tap `filtered_lip`, and ambient-
    /// saturated directional clear-coat rim) inside `liquid_bridge.wgsl`.
    #[inline]
    pub const fn with_dock_glass_optics(mut self, tinted: bool) -> Self {
        self.dock_optics = true;
        self.dock_tinted = tinted;
        self
    }

    /// Sets an explicit Kawase frost blur radius in logical points (e.g. matching Dock's
    /// `frost_radius_for_blur(blur_percent)`). Values `<= 0.0` or non-finite restore the built-in
    /// default radius.
    #[inline]
    pub fn with_frost_radius_pt(mut self, radius_pt: f32) -> Self {
        self.frost_radius_override_pt = if radius_pt.is_finite() && radius_pt > 0.0 {
            radius_pt
        } else {
            0.0
        };
        self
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
        if !self.needs_pyramid() {
            return 0.0;
        }
        if self.frost_radius_override_pt > 0.0 {
            return self.frost_radius_override_pt;
        }
        if self.refract_strength <= 0.001 && self.blur_mix > 0.9 {
            24.0
        } else {
            12.0
        }
    }

    /// Exterior quad bleed in logical points for the soft SDF drop shadow, concave notch ears,
    /// and edge AA.
    #[inline]
    pub const fn bleed_pt(&self) -> f32 {
        if self.notch_edge != 0 { 22.0 } else { 16.0 }
    }

    /// Encodes this specification into GPU uniform data for `liquid_bridge.wgsl`.
    ///
    /// Note: bit 14 (`OPTICAL_FLAG_LOW_COST_IGPU = 16384`) in `viewport_flags[3]` is reserved for
    /// `OpticalPass` to inject dynamically under [`crate::OpticalQualityTier::IntegratedGpu`].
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
        flags |= u32::from(self.notch_edge.min(4)) << 5;
        if self.dock_optics {
            flags |= 256;
            if self.dock_tinted {
                flags |= 512;
            }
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
    smooth_k_for_gap_dip_with_max(gap_dip, 64.0, reduce_motion)
}

/// Computes the Smooth-Min blend radius (`smooth_k_pt`) using an explicit `max_gap_dip` cutoff
/// (for example `80.0` DIP to stay connected across the 64/80 DIP hysteresis release band).
#[inline]
pub fn smooth_k_for_gap_dip_with_max(
    gap_dip: f32,
    max_gap_dip: f32,
    reduce_motion: bool,
) -> f32 {
    if reduce_motion || !gap_dip.is_finite() || !max_gap_dip.is_finite() || max_gap_dip <= 0.0 {
        return 0.0;
    }
    if gap_dip >= max_gap_dip {
        return 0.0;
    }
    let t = ((max_gap_dip - gap_dip) / max_gap_dip).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    smooth * 22.0
}

#[inline]
fn sd_rounded_centered(px: f32, py: f32, hx: f32, hy: f32, radius_px: f32) -> f32 {
    let r = radius_px.max(0.0).min(hx.min(hy).max(0.0));
    let qx = px.abs() - hx + r;
    let qy = py.abs() - hy + r;
    let out_x = qx.max(0.0);
    let out_y = qy.max(0.0);
    qx.max(qy).min(0.0) + (out_x * out_x + out_y * out_y).sqrt() - r
}

#[inline]
fn sd_rounded_rect(p_px: [f32; 2], rect_px: [f32; 4], radius_px: f32) -> f32 {
    let half_x = rect_px[2] * 0.5;
    let half_y = rect_px[3] * 0.5;
    let cx = rect_px[0] + half_x;
    let cy = rect_px[1] + half_y;
    sd_rounded_centered(p_px[0] - cx, p_px[1] - cy, half_x, half_y, radius_px)
}

/// Exact CPU reference evaluator mirroring `liquid_bridge.wgsl::sd_edge_notch`.
///
/// Evaluates the concave-eared Edge Notch SDF attached to `edge`:
/// `1` = Top, `2` = Bottom, `3` = Left, `4` = Right (`0` or out-of-range falls back to a
/// standard rounded rectangle).
#[inline]
pub fn eval_edge_notch_sdf(
    p_px: [f32; 2],
    rect_px: [f32; 4],
    corner_r_px: f32,
    scale: f32,
    edge: u8,
) -> f32 {
    if edge == 0 || edge > 4 {
        return sd_rounded_rect(p_px, rect_px, corner_r_px);
    }
    let s = scale.max(0.5);
    let hw = rect_px[2] * 0.5;
    let hh = rect_px[3] * 0.5;
    let cx = rect_px[0] + hw;
    let cy = rect_px[1] + hh;
    let dx = p_px[0] - cx;
    let dy = p_px[1] - cy;
    let (lx, ly, hx, hy) = match edge {
        1 => (dx, dy, hw, hh),
        2 => (dx, -dy, hw, hh),
        3 => (dy, dx, hh, hw),
        _ => (dy, -dx, hh, hw),
    };
    let r_out = corner_r_px.max(0.0).min(hx.min(hy).max(0.0));
    let r_ear = (r_out * 0.65)
        .clamp(8.0 * s, 14.0 * s)
        .min(hy * 0.65)
        .max(0.0);
    let d_box = sd_rounded_centered(lx, ly + r_out, hx, hy + r_out, r_out);
    let d_body = d_box.max(-hy - ly);
    if r_ear <= 1e-4 {
        return d_body;
    }
    let y_edge = ly + hy;
    let ax = lx.abs();
    let ear_x = hx + r_ear;
    let d_ears = if ax <= ear_x && y_edge <= r_ear {
        (r_ear - (ax - ear_x).hypot(y_edge - r_ear)).max(-y_edge)
    } else if y_edge < 0.0 {
        (ax - ear_x).max(0.0).hypot(-y_edge)
    } else {
        (ax - ear_x).hypot(y_edge)
    };
    d_body.min(d_ears)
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
