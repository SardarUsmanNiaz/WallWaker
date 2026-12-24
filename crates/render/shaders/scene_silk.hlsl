// Slow folds of coloured cloth.
float4 ps_main(Pixel px) : SV_Target
{
    float aspect = res.x / res.y;
    float2 p = (px.uv - 0.5) * float2(aspect, 1) * 1.25;
    p += mouse * 0.035;
    float t = time * 0.075;
    float2 q = p;
    [unroll] for (int i = 1; i < 5; i++)
    {
        q.x += 0.42 / i * sin(i * 1.7 * q.y + t * 1.7 + i * 1.3);
        q.y += 0.36 / i * cos(i * 1.4 * q.x - t * 1.3 + i * 2.1);
    }
    float fold = sin(q.x * 2.6 + q.y * 1.9);
    float sheen = pow(saturate(1 - abs(fold)), 3);
    float shade = 0.5 + 0.5 * sin(q.y * 2.3 - q.x + 0.8);
    float3 deep = float3(0.020, 0.012, 0.065), mid = float3(0.21, 0.045, 0.30), hot = float3(0.92, 0.27, 0.22);
    float3 c = lerp(deep, mid, smoothstep(0.1, 0.9, shade));
    c = lerp(c, hot, smoothstep(0.35, 1.0, fold * 0.5 + 0.5) * smoothstep(0.35, 0.95, 1 - shade) * 0.8);
    c += lerp(hot, tint, 0.6) * sheen * 0.11 * (1 + 2.5 * audio.x);
    c *= 0.72 + 0.5 * smoothstep(-0.9, 0.7, fold);
    return finish(c, px.uv, px.pos.xy);
}
