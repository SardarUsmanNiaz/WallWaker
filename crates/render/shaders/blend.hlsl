// Fades the previous wallpaper out over the new one.
Texture2D<float3> previous : register(t0);
SamplerState smp : register(s0);

float4 ps_main(Pixel px) : SV_Target
{
    return float4(previous.SampleLevel(smp, px.uv, 0), fade);
}
