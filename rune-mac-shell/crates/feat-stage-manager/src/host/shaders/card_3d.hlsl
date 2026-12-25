cbuffer CardUniforms : register(b0) {
    float4 view_persp;       // (view_w, view_h, perspective_d, edge_sign)
    float4 pivot_trans;      // (pivot_x, pivot_y, group_tx, group_ty)
    float4 scale_rot_margin; // (group_scale, rot_y_rad, shadow_margin, corner_radius)
    float4 card_center_mode; // (cx_world, cy_world, cz, is_badge)
    float4 card_size_look;   // (card_w, card_h, dim_alpha, border_alpha)
    float4 alpha_flags;      // (shadow_alpha, opacity, has_thumb, dark_mode)
    float4 extra_flags;      // (reduce_transparency, direct_quad, unused, unused)
};
Texture2D win_tex : register(t0);
SamplerState win_smp : register(s0);

struct VSOut {
    float4 clip_pos : SV_POSITION;
    float2 local_pos : TEXCOORD0;
    float2 uv : TEXCOORD1;
};

VSOut vs_main(uint vid : SV_VertexID) {
    float cx = (vid & 1u) != 0u ? 1.0 : -1.0;
    float cy = (vid & 2u) != 0u ? 1.0 : -1.0;
    float2 card_size = card_size_look.xy;
    float2 half_card = card_size * 0.5;
    float margin = scale_rot_margin.z;
    float2 expanded_half = half_card + float2(margin, margin);
    float2 local_pos = float2(cx * expanded_half.x, cy * expanded_half.y);

    float g_scale = scale_rot_margin.x;
    float3 rel = float3(
        (card_center_mode.x + local_pos.x - pivot_trans.x) * g_scale,
        (card_center_mode.y + local_pos.y - pivot_trans.y) * g_scale,
        card_center_mode.z * g_scale
    );

    float c = cos(scale_rot_margin.y);
    float s = sin(scale_rot_margin.y);
    float x_rot = rel.x * c + rel.z * s;
    float y_rot = rel.y;
    float z_rot = -rel.x * s + rel.z * c;

    float persp = max(view_persp.z, 60.0);
    float w_p = max(0.18, 1.0 - z_rot / persp);
    float x_scr_w = (pivot_trans.x + pivot_trans.z) * w_p + x_rot;
    float y_scr_w = (pivot_trans.y + pivot_trans.w) * w_p + y_rot;

    float vw = max(view_persp.x, 1.0);
    float vh = max(view_persp.y, 1.0);

    VSOut o;
    o.clip_pos = float4(
        (x_scr_w / vw) * 2.0 - w_p,
        w_p - (y_scr_w / vh) * 2.0,
        0.5 * w_p,
        w_p
    );
    o.local_pos = local_pos;
    o.uv = (local_pos + half_card) / max(card_size, float2(1.0, 1.0));
    return o;
}

float sd_rounded_box(float2 p, float2 b, float r) {
    float rad = min(r, min(b.x, b.y));
    float2 q = abs(p) - b + float2(rad, rad);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - rad;
}

float4 ps_main(VSOut i) : SV_TARGET {
    float is_badge = card_center_mode.w;
    float opacity = alpha_flags.y;
    if (is_badge >= 0.5) {
        float2 uv = i.uv;
        float in_b = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
        float4 icon_col = win_tex.Sample(win_smp, clamp(uv, 0.002, 0.998)) * in_b;
        if (extra_flags.y >= 0.5) {
            return icon_col * opacity;
        }
        float2 sh_uv = uv - float2(0.0, 0.08);
        float sh_in = step(0.0, sh_uv.x) * step(sh_uv.x, 1.0) * step(0.0, sh_uv.y) * step(sh_uv.y, 1.0);
        float sh_a = win_tex.SampleLevel(win_smp, clamp(sh_uv, 0.002, 0.998), 2.2).a * sh_in * 0.48;
        float4 fg = icon_col;
        float4 sh = float4(0.0, 0.0, 0.0, sh_a);
        return (fg + sh * (1.0 - fg.a)) * opacity;
    }

    float2 card_size = card_size_look.xy;
    float2 half_card = card_size * 0.5;
    float radius = scale_rot_margin.w;
    float dist = sd_rounded_box(i.local_pos, half_card, radius);
    float aa = max(fwidth(dist), 0.001);
    float hard_mask = 1.0 - smoothstep(-aa * 0.55, aa * 0.55, dist);

    float shadow_dist = sd_rounded_box(i.local_pos - float2(0.0, 5.0), half_card, radius + 2.0);
    float margin = max(scale_rot_margin.z, 8.0);
    float apron_fade = 1.0 - smoothstep(margin - 7.0, margin - 1.0, max(dist, 0.0));
    float shadow_alpha = alpha_flags.x;
    float shadow_raw = exp(-max(shadow_dist, 0.0) * 0.145) * shadow_alpha * apron_fade;
    float shadow_a = shadow_raw < 0.008 ? 0.0 : shadow_raw;

    float2 clamped_uv = clamp(i.uv, 0.0, 1.0);
    float4 tex_col = win_tex.Sample(win_smp, clamped_uv);

    float grad_y = saturate(i.local_pos.y / max(card_size.y, 1.0) + 0.5);
    float dark_mode = step(0.5, alpha_flags.w);
    float reduce_tp = saturate(extra_flags.x);
    float3 glass_top = lerp(
        lerp(float3(0.92, 0.94, 0.98), float3(0.95, 0.96, 0.98), reduce_tp),
        lerp(float3(0.24, 0.27, 0.34), float3(0.21, 0.23, 0.29), reduce_tp),
        dark_mode
    );
    float3 glass_bot = lerp(
        lerp(float3(0.82, 0.85, 0.91), float3(0.88, 0.90, 0.93), reduce_tp),
        lerp(float3(0.15, 0.17, 0.23), float3(0.16, 0.18, 0.23), reduce_tp),
        dark_mode
    );
    float3 glass_fallback = lerp(glass_top, glass_bot, grad_y);

    float has_thumb = step(0.5, alpha_flags.z);
    float3 thumb_rgb = tex_col.rgb + glass_fallback * (1.0 - tex_col.a);
    float3 rgb = lerp(glass_fallback, thumb_rgb, has_thumb);
    rgb = lerp(rgb, float3(0.02, 0.03, 0.06), saturate(card_size_look.z));

    float rt_alpha = lerp(lerp(0.88, 0.98, reduce_tp), 1.0, has_thumb);
    float card_mask = hard_mask * rt_alpha;
    float inner_band = smoothstep(-aa * 2.1, -aa * 0.75, dist)
        * (1.0 - smoothstep(-aa * 0.75, 0.0, dist))
        * card_mask;
    float outer_hairline = smoothstep(-aa * 1.15, -aa * 0.15, dist) * card_mask;
    float edge_sign = view_persp.w;
    float border_alpha = max(card_size_look.w, reduce_tp * 0.72);
    float light_dir = clamp(
        0.68 - 0.35 * (i.local_pos.y / max(half_card.y, 1.0))
            - 0.15 * edge_sign * (i.local_pos.x / max(half_card.x, 1.0)),
        0.18,
        1.0
    );
    float spec_weight = inner_band * border_alpha * light_dir * lerp(0.55, 1.0, dark_mode);
    rgb = lerp(rgb, float3(1.0, 1.0, 1.0), spec_weight);
    float dark_rim_weight = outer_hairline * lerp(0.28 + 0.14 * reduce_tp, 0.18 * reduce_tp, dark_mode);
    rgb = lerp(rgb, float3(0.11, 0.14, 0.20), saturate(dark_rim_weight));

    float4 card_premul = float4(rgb * card_mask, card_mask);
    float4 shadow_premul = float4(0.0, 0.0, 0.0, shadow_a) * (1.0 - hard_mask);
    return (card_premul + shadow_premul) * opacity;
}
