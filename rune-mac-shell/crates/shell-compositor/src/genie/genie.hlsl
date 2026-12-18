cbuffer C : register(b0) {
    float2 size;
    float alpha;
    float radius;
    float2 win;
    float sigma;
    float shadow;
    float drop_y;
    float2 pad;
    // 1.0 during the Path B restore hold: live WGC pixels are composited OVER the opaque
    // pre-minimize snapshot (standard premultiplied "over": s.rgb + under * (1 - s.a)), so a
    // ~0.70-alpha HostBackdrop / Acrylic window never shows bare wallpaper through the cover.
    float underlay_mix;
};
struct VSIn {
    float2 pos : POSITION;
    float2 uv  : TEXCOORD;
};
struct PSIn {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD;
};
PSIn vs(VSIn v) {
    PSIn o;
    o.pos = float4(v.pos.x / size.x * 2.0 - 1.0, 1.0 - v.pos.y / size.y * 2.0, 0.0, 1.0);
    o.uv = v.uv;
    return o;
}
Texture2D tex : register(t0);
Texture2D underlay_tex : register(t1);
SamplerState smp : register(s0);
float sd_round_box(float2 p, float2 half_extents, float r) {
    float2 q = abs(p) - half_extents + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
float4 ps(PSIn p) : SV_TARGET {
    float2 px = p.uv * win;
    float2 half_extents = win * 0.5;
    float d = sd_round_box(px - half_extents, half_extents, radius);
    float inside = saturate(0.5 - d / max(fwidth(d), 1e-4));
    float4 s = tex.Sample(smp, saturate(p.uv));
    float3 color = s.rgb;
    float src_a = s.a;
    [branch]
    if (underlay_mix > 0.0) {
        float4 under = underlay_tex.Sample(smp, saturate(p.uv));
        float under_w = (1.0 - s.a) * underlay_mix;
        color = s.rgb + under.rgb * under_w;
        src_a = saturate(s.a + under.a * under_w);
    }
    float sh = 0.0;
    if (shadow > 0.0) {
        float ds = sd_round_box(px - half_extents - float2(0.0, drop_y), half_extents, radius);
        sh = shadow * (0.5 - 0.5 * tanh(0.8 * ds / sigma));
    }
    return float4(color * inside, src_a * inside + (1.0 - inside) * sh) * alpha;
}
