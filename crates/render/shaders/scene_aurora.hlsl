// Northern lights over a still lake.
float curtain(float2 p, float t)
{
    float sway = fbm(float2(p.x * 1.1 + t * 0.05, t * 0.04), 3) * 1.5;
    float line_y = 0.34 + 0.16 * sin(p.x * 1.7 + sway * 3 + t * 0.07);
    float h = line_y - p.y;
    float folds = 0.35 + 0.65 * noise(float2(p.x * 15 + sway * 9, t * 0.22));
    return folds * smoothstep(-0.015, 0.05, h) * exp(-max(h, 0) * 5.2);
}

float3 sky(float2 p, float t, bool stars)
{
    float3 c = lerp(float3(0.004, 0.010, 0.026), float3(0.012, 0.035, 0.05), smoothstep(0, 0.7, p.y));
    if (stars)
    {
        float2 q = p * 95, cell = floor(q);
        float2 r = hash2(cell);
        float s = smoothstep(0.09, 0, length(frac(q) - 0.2 - 0.6 * r)) * step(0.955, hash(cell + 5));
        c += s * (0.35 + 0.3 * sin(t * (0.6 + r.x) + r.y * 40));
    }
    float a = curtain(p, t), b = curtain(p * float2(0.75, 1.15) + float2(4.2, 0.03), t * 0.8 + 30);
    float height = saturate((0.5 - p.y) * 1.9);
    float power = 1 + 1.6 * audio.x;
    c += a * lerp(float3(0.06, 0.85, 0.42), float3(0.38, 0.16, 0.85), height) * 0.62 * power;
    c += b * lerp(float3(0.04, 0.55, 0.62), float3(0.62, 0.12, 0.52), height) * 0.42 * power;
    return c;
}

float4 ps_main(Pixel px) : SV_Target
{
    float aspect = res.x / res.y;
    float2 p = float2((px.uv.x - 0.5) * aspect, px.uv.y);
    p.x += mouse.x * 0.03;
    const float SHORE = 0.68;
    float ridge = SHORE - 0.015 - 0.11 * fbm(float2(p.x * 2.1 + 9 + mouse.x * 0.02, 0), 5);
    float3 c;
    if (p.y < SHORE)
    {
        c = sky(p, time, true);
        c = lerp(c, float3(0.002, 0.005, 0.009), smoothstep(-0.0015, 0.0015, p.y - ridge));
    }
    else
    {
        float d = p.y - SHORE;
        float2 q = float2(p.x, SHORE - d * 1.25);
        q.x += (noise(float2(p.x * 7, d * 130 / (0.12 + d) - time * 0.5)) - 0.5) * 0.09 * (0.15 + d * 2.4);
        c = sky(q, time, false) * 0.62;
        float r2 = SHORE - 0.015 - 0.11 * fbm(float2(q.x * 2.1 + 9 + mouse.x * 0.02, 0), 5);
        c = lerp(c, float3(0.002, 0.005, 0.009), smoothstep(-0.004, 0.004, q.y - r2) * 0.85);
        c += float3(0.02, 0.07, 0.07) * exp(-d * 28);
    }
    return finish(c, px.uv, px.pos.xy);
}
