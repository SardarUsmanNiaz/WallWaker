// Drifting through a nebula.
float3 star_layer(float2 p, float scale, float seed)
{
    float2 q = p * scale, cell = floor(q), r = hash2(cell + seed);
    float d = length(frac(q) - 0.2 - 0.6 * r);
    float m = pow(hash(cell + seed + 7), 14);
    float s = m * (0.0016 / (d * d + 0.0009)) * smoothstep(0.3, 0.05, d);
    s *= 0.75 + 0.25 * sin(time * (0.5 + r.x * 1.4) + r.y * 60);
    return s * lerp(float3(1, 0.72, 0.5), float3(0.6, 0.78, 1), r.y);
}

float4 ps_main(Pixel px) : SV_Target
{
    float2 p = (px.uv - 0.5) * float2(res.x / res.y, 1);
    float t = time * 0.006;
    float2 view = float2(t, t * 0.35) + mouse * 0.012;
    float2 n = p * 1.35 + view * 1.6;
    float2 warp = float2(fbm(n + 3.1, 4), fbm(n * 1.1 + 8.7, 4));
    float cloud = fbm(n * 1.5 + warp * 1.9, 5), dust = fbm(n * 2.4 - warp * 1.3 + 20, 5);
    float glow = smoothstep(0.36, 0.86, cloud) * (1 + 1.3 * audio.x);
    float3 c = float3(0.002, 0.003, 0.009);
    c += glow * lerp(float3(0.045, 0.10, 0.36), float3(0.62, 0.12, 0.30), smoothstep(0.32, 0.68, warp.x));
    c += pow(glow, 3) * float3(0.95, 0.50, 0.30) * 0.75;
    c *= 1 - 0.88 * smoothstep(0.42, 0.72, dust);
    c += star_layer(p + view * 0.6, 26, 1) * 0.7 + star_layer(p + view * 1.3, 15, 2) + star_layer(p + view * 2.6, 7, 3) * 1.7;
    return finish(c, px.uv, px.pos.xy);
}
