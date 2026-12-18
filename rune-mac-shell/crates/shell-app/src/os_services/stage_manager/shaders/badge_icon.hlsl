cbuffer BadgeGroupUniforms : register(b0) {
    float4 view_persp;  // (view_w, view_h, perspective_d, edge_sign)
    float4 pivot_trans; // (pivot_x, pivot_y, group_tx, group_ty)
    float4 scale_rot;   // (group_scale, rot_y_rad, 0.0, 0.0)
};
struct BadgeInstance {
    float4 center_and_size; // (cx_world, cy_world, cz, size_dip)
    float4 icon_params;     // (slice_idx, opacity, pad_ratio, unused)
};
StructuredBuffer<BadgeInstance> instances : register(t0);
Texture2DArray icon_array : register(t1);
SamplerState icon_smp : register(s0);

struct VSOut {
    float4 clip_pos : SV_POSITION;
    float2 uv : TEXCOORD0;
    nointerpolation uint slice_idx : TEXCOORD1;
    nointerpolation float opacity : TEXCOORD2;
};

VSOut vs_main(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    BadgeInstance inst = instances[iid];
    float cx_corner = (vid & 1u) != 0u ? 1.0 : -1.0;
    float cy_corner = (vid & 2u) != 0u ? 1.0 : -1.0;

    float size_dip = inst.center_and_size.w;
    float pad = inst.icon_params.z;
    float half_expanded = 0.5 * size_dip * (1.0 + 2.0 * pad);
    float2 local_xy = float2(cx_corner * half_expanded, cy_corner * half_expanded);

    float g_scale = scale_rot.x;
    float3 rel = float3(
        (inst.center_and_size.x + local_xy.x - pivot_trans.x) * g_scale,
        (inst.center_and_size.y + local_xy.y - pivot_trans.y) * g_scale,
        inst.center_and_size.z * g_scale
    );

    float c = cos(scale_rot.y);
    float s = sin(scale_rot.y);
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
    o.uv = float2(0.5 + cx_corner * (0.5 + pad), 0.5 + cy_corner * (0.5 + pad));
    o.slice_idx = (uint)max(inst.icon_params.x, 0.0);
    o.opacity = inst.icon_params.y;
    return o;
}

float4 ps_main(VSOut i) : SV_TARGET {
    float2 clamped_uv = clamp(i.uv, 0.0, 1.0);
    float4 main_sample = icon_array.Sample(icon_smp, float3(clamped_uv, (float)i.slice_idx));

    float2 sh_uv = i.uv - float2(0.0, 0.06);
    float2 clamped_sh_uv = clamp(sh_uv, 0.0, 1.0);
    float4 sh_sample = icon_array.SampleLevel(icon_smp, float3(clamped_sh_uv, (float)i.slice_idx), 2.2);

    float2 main_in = step(0.0, i.uv) * step(i.uv, 1.0);
    float main_mask = main_in.x * main_in.y;

    float2 sh_in = step(0.0, sh_uv) * step(sh_uv, 1.0);
    float sh_bounds_mask = sh_in.x * sh_in.y;

    float raw_sh_a = sh_sample.a * sh_bounds_mask * 0.45 * i.opacity;
    float clean_sh_a = raw_sh_a * smoothstep(0.012, 0.06, raw_sh_a);

    float4 main_pm = main_sample * (main_mask * i.opacity);
    float out_a = main_pm.a + clean_sh_a * (1.0 - main_pm.a);
    return float4(main_pm.rgb, out_a);
}
