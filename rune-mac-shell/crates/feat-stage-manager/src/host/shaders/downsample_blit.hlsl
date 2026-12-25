cbuffer CropUniforms : register(b0) {
    float4 uv_rect; // (u0, v0, du, dv)
};
Texture2D src_tex : register(t0);
SamplerState src_smp : register(s0);

struct VSOut {
    float4 clip_pos : SV_POSITION;
    float2 uv : TEXCOORD0;
};

VSOut vs_main(uint vid : SV_VertexID) {
    float cx = (vid & 1u) != 0u ? 1.0 : -1.0;
    float cy = (vid & 2u) != 0u ? 1.0 : -1.0;
    float2 t = float2(cx * 0.5 + 0.5, cy * 0.5 + 0.5);
    VSOut o;
    o.clip_pos = float4(cx, -cy, 0.0, 1.0);
    o.uv = uv_rect.xy + t * uv_rect.zw;
    return o;
}

float4 ps_main(VSOut i) : SV_TARGET {
    return src_tex.Sample(src_smp, saturate(i.uv));
}
