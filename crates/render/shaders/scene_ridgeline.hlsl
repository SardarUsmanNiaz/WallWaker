// Layered hills in haze, with a low sun.
float4 ps_main(Pixel px) : SV_Target
{
    float aspect = res.x / res.y;
    float2 p = float2((px.uv.x - 0.5) * aspect, px.uv.y);
    float2 sun_at = float2(0.30 - mouse.x * 0.006, 0.40 - mouse.y * 0.004);
    float d = length(p - sun_at);
    float3 high = float3(0.055, 0.085, 0.22), low = float3(0.95, 0.42, 0.22);
    float3 haze = lerp(low, float3(0.92, 0.60, 0.42), 0.35);
    float3 c = lerp(high, low, smoothstep(0.0, 0.62, p.y));
    c += float3(1, 0.62, 0.32) * (exp(-d * 4.5) * 0.55 + exp(-d * 16) * 0.5) * (1 + 0.8 * audio.x);
    c = lerp(c, float3(1.25, 1.05, 0.80), smoothstep(0.062, 0.058, d));
    float cirrus = fbm(float2(p.x * 1.5 + time * 0.012, p.y * 9), 4);
    c = lerp(c, haze * 1.05, smoothstep(0.48, 0.85, cirrus) * 0.4 * smoothstep(0.62, 0.1, p.y));
    [unroll] for (int i = 0; i < 6; i++)
    {
        float n = i / 5.0;
        float x = p.x * lerp(1.4, 2.5, n) + mouse.x * lerp(0.012, 0.12, n) + i * 13.7 + time * 0.0025 * (i + 1);
        float top = lerp(0.50, 0.93, n) - lerp(0.16, 0.20, n) * fbm(float2(x, i * 3.3), 6) + mouse.y * 0.018 * n;
        float inside = smoothstep(-0.0012, 0.0012, p.y - top);
        float3 hill = lerp(haze * 0.62, float3(0.010, 0.014, 0.034), pow(n, 0.62));
        float mist = fbm(float2(p.x * 1.8 - time * 0.02 * (1 + n), p.y * 5 + i * 9), 4);
        hill = lerp(hill, haze * lerp(0.85, 0.22, n), smoothstep(0.0, 0.17, p.y - top) * smoothstep(0.25, 0.75, mist) * 0.75);
        c = lerp(c, hill, inside);
    }
    return finish(c, px.uv, px.pos.xy);
}
