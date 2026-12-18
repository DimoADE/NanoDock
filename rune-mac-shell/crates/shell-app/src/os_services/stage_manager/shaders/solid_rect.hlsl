cbuffer SolidUniforms : register(b0) {
    float4 rect_dip;     // (x, y, w, h)
    float4 view_radius;  // (view_w_dip, view_h_dip, radius_dip, unused)
    float4 color_rgba;   // straight (r, g, b, a)
};

struct VSOut {
    float4 clip_pos : SV_POSITION;
    float2 local_pos : TEXCOORD0;
};

VSOut vs_main(uint vid : SV_VertexID) {
    float cx = (vid & 1u) != 0u ? 1.0 : -1.0;
    float cy = (vid & 2u) != 0u ? 1.0 : -1.0;
    float2 half_sz = rect_dip.zw * 0.5;
    float2 center = rect_dip.xy + half_sz;
    float2 pos = center + float2(cx * half_sz.x, cy * half_sz.y);
    float vw = max(view_radius.x, 1.0);
    float vh = max(view_radius.y, 1.0);
    VSOut o;
    o.clip_pos = float4(2.0 * pos.x / vw - 1.0, 1.0 - 2.0 * pos.y / vh, 0.0, 1.0);
    o.local_pos = float2(cx * half_sz.x, cy * half_sz.y);
    return o;
}

float sd_rounded_box(float2 p, float2 b, float r) {
    float rad = min(r, min(b.x, b.y));
    float2 q = abs(p) - b + float2(rad, rad);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - rad;
}

float4 ps_main(VSOut i) : SV_TARGET {
    float r = view_radius.z;
    float a = color_rgba.a;
    if (r > 0.05) {
        float d = sd_rounded_box(i.local_pos, rect_dip.zw * 0.5, r);
        float aa = max(fwidth(d), 0.001);
        a *= 1.0 - smoothstep(-aa * 0.5, aa * 0.5, d);
    }
    return float4(color_rgba.rgb * a, a);
}
