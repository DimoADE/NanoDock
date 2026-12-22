// GPU 2D Smooth-Min Metaball Liquid Bridge shader (`liquid_bridge.wgsl`).
// Prepended at pipeline build time with read-only `CLIP_WGSL`
// (`sd_rounded`, `clip_alpha_stops`).

struct SlotFrameUniform {
    projection: vec4<f32>,
    rect: vec4<f32>,
    radii: vec4<f32>,
    clip: vec4<f32>,
    fade: vec4<u32>,
    param0: vec4<f32>,
    data: vec4<f32>,
};

struct LiquidBridgeUniform {
    rect_px: vec4<f32>,          // element bounds x, y, w, h (device px)
    rect_a_px: vec4<f32>,        // capsule A x, y, w, h (device px)
    rect_b_px: vec4<f32>,        // capsule B x, y, w, h (device px)
    bridge_geom: vec4<f32>,      // radius_a_px, radius_b_px, smooth_k_px, scale
    pyramid_place: vec4<f32>,    // origin_x, origin_y, extent_w, extent_h (device px)
    viewport_flags: vec4<f32>,   // vw, vh, srgb_blend, encoded flags
    optics: vec4<f32>,           // refract_strength, blur_mix, rim_intensity, presence
    fill_rgba: vec4<f32>,        // straight sRGB tint / matte / obsidian fill RGBA
    rim_rgba: vec4<f32>,         // straight sRGB specular rim RGBA
};

@group(0) @binding(0) var backdrop: texture_2d<f32>;
@group(0) @binding(1) var blurred: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var<uniform> u: LiquidBridgeUniform;
@group(0) @binding(4) var<uniform> frame: SlotFrameUniform;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) clip: vec4<f32>,
    @location(1) @interpolate(flat) fade: vec4<u32>,
};

fn decode_flags(v: f32) -> u32 {
    if (v >= 0.5) {
        return u32(v + 0.5);
    }
    return bitcast<u32>(v);
}

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VOut {
    let pad = max(16.0 * u.bridge_geom.w, 2.0);
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let p = u.rect_px.xy - vec2<f32>(pad) + corner * (u.rect_px.zw + vec2<f32>(pad * 2.0));
    let size_px = frame.projection.zw;
    let local = p - frame.projection.xy;
    var o: VOut;
    o.pos = vec4<f32>(local.x / size_px.x * 2.0 - 1.0, 1.0 - local.y / size_px.y * 2.0, 0.0, 1.0);
    o.clip = frame.clip;
    o.fade = frame.fade;
    return o;
}

// ---------- Color Space & Blending ----------

fn to_srgb_ch(x: f32) -> f32 {
    let c = max(x, 0.0);
    return select(1.055 * pow(c, 1.0 / 2.4) - 0.055, c * 12.92, c <= 0.0031308);
}

fn to_srgb3(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(to_srgb_ch(c.r), to_srgb_ch(c.g), to_srgb_ch(c.b));
}

fn to_lin_ch(x: f32) -> f32 {
    let c = max(x, 0.0);
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}

fn to_lin3(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(to_lin_ch(c.r), to_lin_ch(c.g), to_lin_ch(c.b));
}

fn blend_over_srgba(base: vec4<f32>, cs: vec3<f32>, a_s_in: f32) -> vec4<f32> {
    let a_s = clamp(a_s_in, 0.0, 1.0);
    if (a_s <= 0.0) { return base; }
    let a_b = clamp(base.a, 0.0, 1.0);
    let a_o = a_s + a_b * (1.0 - a_s);
    if (a_o <= 1e-5) { return vec4<f32>(0.0); }
    let pm = a_s * cs + (1.0 - a_s) * a_b * base.rgb;
    return vec4<f32>(clamp(pm / a_o, vec3<f32>(0.0), vec3<f32>(1.0)), a_o);
}

// Fast Abramowitz-Stegun erf (max error < 1.5e-7) for Gaussian drop shadow.
fn erf_fast(x: f32) -> f32 {
    let sgn = select(-1.0, 1.0, x >= 0.0);
    let a = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
    return sgn * y;
}

// ---------- Smooth-Min Metaball SDF ----------

fn sd_pill(p: vec2<f32>, rect: vec4<f32>, radius_px: f32) -> f32 {
    let half = rect.zw * 0.5;
    let center = rect.xy + half;
    let r = min(max(radius_px, 0.0), min(half.x, half.y));
    return sd_rounded(p - center, half, vec4<f32>(r));
}

fn bridge_sdf(p: vec2<f32>) -> f32 {
    let a_valid = u.rect_a_px.z > 0.0 && u.rect_a_px.w > 0.0;
    let b_valid = u.rect_b_px.z > 0.0 && u.rect_b_px.w > 0.0;
    if (!a_valid && !b_valid) {
        return 1e6;
    }
    if (a_valid && !b_valid) {
        return sd_pill(p, u.rect_a_px, u.bridge_geom.x);
    }
    if (!a_valid && b_valid) {
        return sd_pill(p, u.rect_b_px, u.bridge_geom.y);
    }
    let d_a = sd_pill(p, u.rect_a_px, u.bridge_geom.x);
    let d_b = sd_pill(p, u.rect_b_px, u.bridge_geom.y);
    let k = u.bridge_geom.z;
    if (k <= 1e-4) {
        return min(d_a, d_b);
    }
    let h = max(k - abs(d_a - d_b), 0.0) / k;
    return min(d_a, d_b) - h * h * k * 0.25;
}

fn bridge_sdf_normal(p: vec2<f32>) -> vec2<f32> {
    let e = 0.5;
    let gx = bridge_sdf(p + vec2<f32>(e, 0.0)) - bridge_sdf(p - vec2<f32>(e, 0.0));
    let gy = bridge_sdf(p + vec2<f32>(0.0, e)) - bridge_sdf(p - vec2<f32>(0.0, e));
    let g_len = length(vec2<f32>(gx, gy));
    return select(vec2<f32>(0.0, -1.0), vec2<f32>(gx, gy) / g_len, g_len > 1e-5);
}

fn smooth_inner_ring(d: f32, width: f32) -> f32 {
    let outer = smoothstep(0.55, -0.55, d);
    let inner = smoothstep(-width + 0.55, -width - 0.55, d);
    return clamp(outer - inner, 0.0, 1.0);
}

// ---------- Snell Refraction & Backdrop Sampling ----------

fn snell_edge_factor(u_bevel: f32, ior: f32) -> f32 {
    if (u_bevel >= 0.999) { return 0.0; }
    let inv_ior = 1.0 / max(ior, 1.01);
    let x_r = 1.0 - u_bevel;
    let theta_i = asin(clamp(x_r * x_r, 0.0, 0.992));
    let theta_t = asin(clamp(sin(theta_i) * inv_ior, -0.995, 0.995));
    return max(tan(theta_i - theta_t), 0.0);
}

fn sample_backdrop_srgba(p_px: vec2<f32>, use_blur: bool, desktop_lens: bool) -> vec4<f32> {
    var raw: vec4<f32>;
    if (use_blur) {
        let uv = clamp((p_px - u.pyramid_place.xy) / max(u.pyramid_place.zw, vec2<f32>(1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
        raw = textureSampleLevel(blurred, smp, uv, 0.0);
    } else {
        let uv = clamp(p_px / max(u.viewport_flags.xy, vec2<f32>(1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
        raw = textureSampleLevel(backdrop, smp, uv, 0.0);
    }
    let a = clamp(raw.a, 0.0, 1.0);
    let straight = select(vec3<f32>(0.0), clamp(raw.rgb / max(a, 1e-5), vec3<f32>(0.0), vec3<f32>(1.0)), a > 1e-5);
    let is_srgb = (u.viewport_flags.z > 0.5) || desktop_lens;
    let srgb = select(to_srgb3(straight), straight, is_srgb);
    return vec4<f32>(srgb, a);
}

@fragment
fn fs(in: VOut) -> @location(0) vec4<f32> {
    let p = in.pos.xy + frame.projection.xy;
    let clip_a = clip_alpha_stops(p, in.clip, in.fade, frame.param0.zw);
    if (clip_a <= 0.0) { discard; }

    let s = max(u.bridge_geom.w, 0.5);
    let flags = decode_flags(u.viewport_flags.w);
    let reduce_trans = (flags & 1u) != 0u;
    let dark_mode = (flags & 2u) != 0u;
    let obsidian_mode = (flags & 4u) != 0u;
    let has_blur = (flags & 8u) != 0u;
    let desktop_lens = (flags & 16u) != 0u;
    let pres = clamp(u.optics.w, 0.0, 1.0);

    let d = bridge_sdf(p);
    let cov = smoothstep(0.70, -0.70, d) * pres;

    // Subtle soft drop shadow outside the continuous SDF contour.
    let shadow_off = vec2<f32>(0.0, select(3.5, 4.0, obsidian_mode) * s);
    let ds = bridge_sdf(p - shadow_off);
    let amb_sig = select(5.0, 6.0, obsidian_mode) * s;
    let amb_gain = select(select(0.14, 0.30, dark_mode), 0.34, obsidian_mode);
    let amb = 0.5 * (1.0 - erf_fast(ds / (1.41421356 * amb_sig))) * amb_gain;
    let dc = bridge_sdf(p - vec2<f32>(0.0, 1.25 * s));
    let contact_gain = select(select(0.06, 0.14, dark_mode), 0.16, obsidian_mode);
    let contact = 0.5 * (1.0 - erf_fast(dc / (1.41421356 * (2.0 * s)))) * contact_gain;
    let shadow_a = clamp((amb + contact * (1.0 - amb)) * pres, 0.0, 1.0) * (1.0 - cov);

    if (cov <= 0.0) {
        if (shadow_a > 0.002) {
            return vec4<f32>(0.0, 0.0, 0.0, shadow_a * clip_a);
        }
        discard;
    }

    // Path 1: Reduce Transparency — solid matte SDF fill + crisp hairline border, zero sampling.
    if (reduce_trans) {
        var matte = u.fill_rgba.rgb;
        let matte_a = max(u.fill_rgba.a, 0.96);
        let ring = smooth_inner_ring(d, 1.0 * s);
        let rim_a = clamp(u.rim_rgba.a * u.optics.z * ring, 0.0, 1.0);
        matte = mix(matte, u.rim_rgba.rgb, rim_a);
        let out_rgb = select(to_lin3(matte), matte, u.viewport_flags.z > 0.5);
        let a = matte_a * cov;
        return vec4<f32>(out_rgb * a * clip_a, (a + shadow_a) * clip_a);
    }

    let n_out = bridge_sdf_normal(p);
    let h_in = max(-d, 0.0);
    let l_dir = normalize(vec2<f32>(-0.35, -0.94));
    let primary_lobe = pow(max(dot(n_out, l_dir), 0.0), 2.4);
    let opposite_lobe = 0.38 * pow(max(dot(n_out, -l_dir), 0.0), 3.0);
    let rim_scale = clamp(u.optics.z, 0.0, 2.0);

    // Path 2: Obsidian OLED — deep ink capsule + crisp luminous directional specular rim.
    if (obsidian_mode) {
        var col = vec4<f32>(u.fill_rgba.rgb, clamp(u.fill_rgba.a, 0.92, 1.0));
        let hairline = smooth_inner_ring(d, 1.0 * s);
        let soft_rim = exp(-pow(h_in / max(2.6 * s, 1.0), 2.0));
        let rim_w = clamp(
            (hairline * (0.34 + 0.66 * (primary_lobe + opposite_lobe)) + soft_rim * 0.14 * primary_lobe)
                * u.rim_rgba.a
                * rim_scale,
            0.0,
            1.0,
        );
        col = blend_over_srgba(col, u.rim_rgba.rgb, rim_w);
        let out_rgb = select(to_lin3(col.rgb), col.rgb, u.viewport_flags.z > 0.5);
        let a = col.a * cov;
        return vec4<f32>(out_rgb * a * clip_a, (a + shadow_a) * clip_a);
    }

    // Path 3: Liquid Glass — Snell bevel refraction + Kawase blur + directional specular rim.
    let min_a = select(1e6, min(u.rect_a_px.z, u.rect_a_px.w) * 0.5, u.rect_a_px.z > 0.0 && u.rect_a_px.w > 0.0);
    let min_b = select(1e6, min(u.rect_b_px.z, u.rect_b_px.w) * 0.5, u.rect_b_px.z > 0.0 && u.rect_b_px.w > 0.0);
    let half_min = max(min(min_a, min_b), 4.0 * s);
    let bevel_px = clamp(10.0 * s, 4.0 * s, max(half_min * 0.62, 2.0));
    let u_bevel = clamp(h_in / max(bevel_px, 1.0), 0.0, 1.0);
    let refr_strength = clamp(u.optics.x, 0.0, 2.0);
    let ior = 1.0 + 0.52 * refr_strength;
    let raw_edge = snell_edge_factor(u_bevel, ior);
    let shift = clamp(raw_edge * 1.25, 0.0, 1.15) * (6.5 * s * refr_strength) * pres;

    let disp_r = 1.0 + 0.14 * refr_strength;
    let disp_b = max(1.0 - 0.14 * refr_strength, 0.5);
    let p_r = p - n_out * (shift * disp_r);
    let p_g = p - n_out * shift;
    let p_b = p - n_out * (shift * disp_b);

    let use_blur = has_blur && u.optics.y > 0.001;
    var glass: vec4<f32>;
    if (u_bevel >= 0.999) {
        let base_s = sample_backdrop_srgba(p, false, desktop_lens);
        if (use_blur) {
            let blur_s = sample_backdrop_srgba(p, true, desktop_lens);
            glass = mix(base_s, blur_s, clamp(u.optics.y, 0.0, 1.0));
        } else {
            glass = base_s;
        }
    } else if (use_blur) {
        let sr = sample_backdrop_srgba(p_r, false, desktop_lens);
        let sg = sample_backdrop_srgba(p_g, false, desktop_lens);
        let sb = sample_backdrop_srgba(p_b, false, desktop_lens);
        let br = sample_backdrop_srgba(p_r, true, desktop_lens);
        let bg = sample_backdrop_srgba(p_g, true, desktop_lens);
        let bb = sample_backdrop_srgba(p_b, true, desktop_lens);
        let sharp_col = vec4<f32>(sr.r, sg.g, sb.b, sg.a);
        let blur_col = vec4<f32>(br.r, bg.g, bb.b, bg.a);
        let eff_blur = clamp(u.optics.y * mix(0.35, 1.0, smoothstep(0.0, 0.55, u_bevel)), 0.0, 1.0);
        glass = mix(sharp_col, blur_col, eff_blur);
    } else {
        let sr = sample_backdrop_srgba(p_r, false, desktop_lens);
        let sg = sample_backdrop_srgba(p_g, false, desktop_lens);
        let sb = sample_backdrop_srgba(p_b, false, desktop_lens);
        glass = vec4<f32>(sr.r, sg.g, sb.b, sg.a);
    }

    // Subtle vibrancy lift so glass stays luminous over rich backdrops.
    let luma = dot(glass.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat_gain = select(1.14, 1.18, dark_mode);
    glass = vec4<f32>(clamp(mix(vec3<f32>(luma), glass.rgb, sat_gain), vec3<f32>(0.0), vec3<f32>(1.0)), glass.a);

    // Apply tuned glass tint fill.
    glass = blend_over_srgba(glass, u.fill_rgba.rgb, u.fill_rgba.a);

    // Fresnel grazing glow + directional specular rim along the continuous metaball boundary.
    let fres_band = pow(clamp(1.0 - u_bevel, 0.0, 1.0), 3.4);
    let inner_ring = smooth_inner_ring(d, 0.9 * s);
    let rim_w = clamp(
        (inner_ring * (0.28 + 0.72 * (primary_lobe + opposite_lobe)) + fres_band * (0.12 + 0.34 * primary_lobe))
            * u.rim_rgba.a
            * rim_scale,
        0.0,
        0.92,
    );
    glass = blend_over_srgba(glass, u.rim_rgba.rgb, rim_w);

    // Subtle crisp edge separation on light glass over bright surfaces.
    if (!dark_mode) {
        let edge_def = smooth_inner_ring(d, 0.55 * s) * 0.09 * rim_scale;
        glass = vec4<f32>(max(glass.rgb - vec3<f32>(edge_def), vec3<f32>(0.0)), glass.a);
    }

    let out_rgb = select(to_lin3(glass.rgb), glass.rgb, u.viewport_flags.z > 0.5);
    let glass_a = glass.a * cov;
    return vec4<f32>(out_rgb * glass_a * clip_a, (glass_a + shadow_a) * clip_a);
}
