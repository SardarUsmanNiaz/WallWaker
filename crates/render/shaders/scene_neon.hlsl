// City lights out of focus behind a wet street.
float3 lights(float2 p, float t)
{
    float3 sum = 0;
    [unroll] for (int i = 0; i < 4; i++)
    {
        float scale = 2.6 + i * 1.5;
        float2 q = p * scale + float2(i * 9.1 + t * 0.012 * (i + 1) + mouse.x * 0.05 * (4 - i), i * 4.7);
        float2 cell = floor(q);
        float2 side = frac(q) < 0.5 ? -1 : 1;
        [unroll] for (int k = 0; k < 4; k++)
        {
            float2 id = cell + float2(k & 1, k >> 1) * side;
            float2 r = hash2(id + i * 19);
            float d = length(q - id - 0.5 - (r - 0.5) * 0.6);
            float size = lerp(0.20, 0.42, r.x);
            float disc = smoothstep(size, size - 0.05, d) * (0.55 + 0.45 * smoothstep(size * 0.6, size, d));
            float hue = hash(id + 3 + i);
            float3 col = hue < 0.34 ? float3(1, 0.10, 0.36) : hue < 0.62 ? float3(0.08, 0.55, 1) : hue < 0.84 ? float3(1, 0.42, 0.10) : float3(0.36, 0.12, 1);
            float beat = 0.7 + 0.3 * sin(t * (0.3 + r.y) + r.x * 40) + audio.x * 1.4 * step(0.5, r.y);
            sum += disc * col * beat * step(hash(id + 6.6 + i * 3), 0.55);
        }
    }
    return sum * 0.15;
}

float4 ps_main(Pixel px) : SV_Target
{
    float2 p = float2((px.uv.x - 0.5) * res.x / res.y, px.uv.y);
    const float STREET = 0.62;
    float3 c = lerp(float3(0.006, 0.006, 0.020), float3(0.035, 0.012, 0.055), smoothstep(0, STREET, p.y));
    if (p.y < STREET)
        c += lights(p, time) * smoothstep(-0.05, 0.25, p.y) * smoothstep(STREET, STREET - 0.05, p.y);
    else
    {
        float d = p.y - STREET;
        float ripple = noise(float2(p.x * 26, d * 90 / (0.1 + d * 2) - time * 0.35)) - 0.5;
        float2 q = float2(p.x + ripple * 0.05, STREET - 0.04 - d * 0.75);
        float3 r = 0;
        [unroll] for (int i = 0; i < 5; i++) // smear upwards like wet asphalt
            r += lights(q + float2(ripple * 0.02 * i, -i * 0.035), time);
        c += r * 0.2 * (0.75 + ripple) * exp(-d * 1.3) * 1.25;
    }
    float2 q = float2(p.x * 62 + p.y * 4, 0);
    float col = floor(q.x), y = p.y * 1.6 - time * (1.3 + 0.5 * hash1(col)) + hash1(col + 9) * 20;
    float drop = smoothstep(0.7, 0.97, frac(y)) * smoothstep(1, 0.985, frac(y)) * step(hash(float2(col, floor(y))), 0.3);
    c += drop * smoothstep(0.12, 0, abs(frac(q.x) - 0.5)) * float3(0.16, 0.15, 0.26);
    return finish(c, px.uv, px.pos.xy);
}
